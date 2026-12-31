// the sign-in kept for one platform when there is no heatsync account behind it (see grant.rs): who it is, whether it
// is usable, and the one place it is renewed. a kick send and the twitch check both ask `fresh`, and the renewal
// runs under one lock: a refresh token is good once, so two at a time would lose the grant to the second
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

use super::grant::{self, Grant, Renewed};
use super::standing::{Sendable, Standing};
use super::{NetEvent, Out};
use crate::i18n::{f, t};
use crate::model::message::Platform;
use crate::util::time::now_ms;

const RENEW_EVERY: Duration = Duration::from_secs(60);

// what asking for a usable token came to
#[derive(Debug, PartialEq)]
pub enum Fresh {
  // good for a send now
  Token(Grant),
  // there is none: never signed in, or signed out meanwhile
  None,
  // the platform refused the renewal for good: the grant is gone (and the person has been told)
  Gone,
  // the token is spent and the renewal could not be asked: the plain reason, nothing is lost
  Offline(String),
}

#[derive(Clone)]
pub struct Keep {
  p: Platform,
  cell: Arc<Mutex<Option<Grant>>>,
  // the same answer without waiting on the lock, for the loop that decides what to do next
  have: Arc<AtomicBool>,
  // when the last renewal landed: a token is never renewed twice inside a minute, whatever the clock says
  renewed: Arc<std::sync::Mutex<Option<Instant>>>,
  // the renewal carries the refresh token: this client follows no redirect (http::sealed_client)
  sealed: reqwest::Client,
  out: Out,
  standing: Standing,
}

impl Keep {
  // what is on disk, as the app starts. a twitch grant is "checking" until its token is known good (the session
  // task checks it and then says "ready"); kick's is renewed by the send that needs it
  pub fn load(p: Platform, sealed: reqwest::Client, out: Out, standing: Standing) -> Keep {
    let g = grant::load(p);
    let k = Keep {
      p,
      have: Arc::new(AtomicBool::new(g.is_some())),
      cell: Arc::new(Mutex::new(g.clone())),
      renewed: Arc::default(),
      sealed,
      out,
      standing,
    };
    if let Some(g) = &g {
      k.standing.set_sendable(p, if p == Platform::Twitch { Sendable::Checking } else { Sendable::Ready });
      k.out.send(NetEvent::Grant(p, Some(g.login.as_str().into())));
    }
    k
  }

  pub fn has(&self) -> bool {
    self.have.load(Ordering::Relaxed)
  }

  // a new sign-in: on disk first, then in use. false = it could not be saved (it works until the app closes)
  pub async fn put(&self, g: Grant) -> bool {
    let saved = grant::save(self.p, &g).map_err(|e| eprintln!("saving the {} sign-in: {e}", self.p.name())).is_ok();
    self.out.send(NetEvent::Grant(self.p, Some(g.login.as_str().into())));
    *self.cell.lock().await = Some(g);
    *self.renewed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    self.have.store(true, Ordering::Relaxed);
    // twitch waits for its first check, kick may send at once
    self.standing.set_sendable(self.p, if self.p == Platform::Twitch { Sendable::Checking } else { Sendable::Ready });
    saved
  }

  // who is signed in: (the platform's id, the name), without touching the grant
  pub async fn person(&self) -> Option<(String, String)> {
    self.cell.lock().await.as_ref().map(|g| (g.user_id.clone(), g.login.clone()))
  }

  // signing out: gone from disk and memory. the token itself is handed back so twitch can revoke it
  pub async fn take(&self) -> Option<Grant> {
    let g = self.cell.lock().await.take();
    self.gone();
    g
  }

  fn gone(&self) {
    grant::forget(self.p);
    self.have.store(false, Ordering::Relaxed);
    self.standing.set_sendable(self.p, Sendable::No);
    self.out.send(NetEvent::Grant(self.p, None));
  }

  // the twitch token is checked and in use
  pub fn ready(&self) {
    self.standing.set_sendable(self.p, Sendable::Ready);
  }

  // a token good for a send. `refused` = the token a platform just turned down: it is renewed whatever its clock
  // says, unless someone already replaced it
  pub async fn fresh(&self, refused: Option<&str>) -> Fresh {
    self.fresh_at(super::ORIGIN, refused).await
  }

  pub(super) async fn fresh_at(&self, origin: &str, refused: Option<&str>) -> Fresh {
    let mut cell = self.cell.lock().await;
    let Some(g) = cell.clone() else { return Fresh::None };
    let force = refused.is_some_and(|r| r == g.access);
    if !force && !grant::due(&g, now_ms()) {
      return Fresh::Token(g);
    }
    // one renewal a minute at most: a clock far ahead of the platform's would call the new token due at once, and
    // the loop would spend a refresh token a minute until heatsync turned the address away
    if self.just_renewed() {
      return Fresh::Token(g);
    }
    // no refresh token to renew with: the token is used while it lives (a platform turning it down is its own
    // word, not the end of the sign-in), then it is a sign-in again
    let renewed = if g.refresh.is_empty() {
      if g.expires > now_ms() {
        return Fresh::Token(g);
      }
      Renewed::Refused
    } else {
      grant::renew(&self.sealed, origin, self.p, &g).await
    };
    match renewed {
      Renewed::Ok(n) => {
        *self.renewed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(crate::util::clock::now());
        self.keep_renewed(|| grant::save(self.p, &n));
        *cell = Some(n.clone());
        Fresh::Token(n)
      }
      Renewed::Refused => {
        *cell = None;
        self.gone();
        self.out.status(f("net1.grant.dropped", &[("platform", self.p.name())]));
        Fresh::Gone
      }
      // still inside its life, and not turned down: go on with it
      Renewed::Failed(_) if !force && g.expires > now_ms() => Fresh::Token(g),
      Renewed::Failed(why) => Fresh::Offline(why),
    }
  }

  fn just_renewed(&self) -> bool {
    let at = *self.renewed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    at.is_some_and(|at| crate::util::clock::now().saturating_duration_since(at) < RENEW_EVERY)
  }

  // a renewed pair goes to disk: tried twice, and the person is told when it still did not land. the refresh token
  // the platform just handed out is the only good one, and the next start would meet the spent one on disk (a
  // sign-in again, with no word before). it keeps working in memory meanwhile
  fn keep_renewed(&self, save: impl Fn() -> Result<(), String>) {
    if let Err(e) = save().or_else(|_| save()) {
      eprintln!("saving the renewed {} sign-in: {e}", self.p.name());
      self.out.status(t("net1.session.not_saved"));
    }
  }

  // "sending as alice on twitch, no account", said once a sign-in lands
  pub fn welcome(&self, g: &Grant) {
    self.out.status(f("net1.grant.signed_in", &[("name", &g.login), ("platform", self.p.name())]));
  }

  // signed out here. `ended` = the platform took the revoke; if not, it is said plainly that only this machine let go
  pub fn said_out(&self, ended: bool) {
    let key = if ended { "net1.grant.signed_out" } else { "net1.grant.out_here_only" };
    self.out.status(f(key, &[("platform", self.p.name())]));
  }
}

// the person-facing reason a send finds no sign-in to use
pub fn dropped(p: Platform) -> String {
  f("net1.grant.dropped", &[("platform", p.name())])
}

// the platform would not take a send on this sign-in just now: the sign-in is kept, nothing was sent
pub fn turned_down(p: Platform) -> String {
  f("net1.grant.turned_down", &[("platform", p.name())])
}

pub fn youtube_words() -> &'static str {
  t("net1.grant.youtube")
}

#[cfg(test)]
pub(super) mod testkit {
  use super::*;
  use std::sync::mpsc::Receiver;

  pub(crate) fn grant(access: &str, expires: i64) -> Grant {
    Grant {
      access: access.into(),
      refresh: "refresh-token-1".into(),
      expires,
      login: "me_dev".into(),
      user_id: "7".into(),
    }
  }

  pub(crate) fn keep(p: Platform, g: Option<Grant>) -> (Keep, Receiver<NetEvent>, Standing) {
    let (tx, rx) = std::sync::mpsc::channel();
    let standing = Standing::default();
    let k = Keep {
      p,
      have: Arc::new(AtomicBool::new(g.is_some())),
      cell: Arc::new(Mutex::new(g)),
      renewed: Arc::default(),
      sealed: crate::net::http::sealed_builder().build().unwrap(),
      out: Out::Pipe(tx),
      standing: standing.clone(),
    };
    (k, rx, standing)
  }
}

#[cfg(test)]
mod tests {
  use super::testkit::{grant, keep};
  use super::*;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  #[tokio::test]
  async fn a_token_with_time_left_is_used_as_it_is_and_nothing_is_asked() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (k, _rx, _) = keep(Platform::Kick, Some(grant("access-token-1", now_ms() + 3_600_000)));
    // no server to ask: a renewal would fail the test
    assert!(matches!(k.fresh(None).await, Fresh::Token(g) if g.access == "access-token-1"));
    let (k, _rx, _) = keep(Platform::Kick, None);
    assert_eq!(k.fresh(None).await, Fresh::None);
  }

  // a one-shot local heatsync answering `status` with `body`: its origin
  async fn serve(status: &'static str, body: &'static str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let reply = format!(
      "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
      body.len()
    );
    tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut b = [0u8; 2048];
      let _ = s.read(&mut b).await;
      let _ = s.write_all(reply.as_bytes()).await;
    });
    origin
  }

  const RENEWED: &str =
    r#"{"access_token":"access-token-2","refresh_token":"refresh-token-2","expires_at":"2099-01-01T00:00:00Z"}"#;

  // the platform just turned a token down: it is renewed whatever the clock says, and not again for a token
  // somebody already replaced (two sends fail on one expiry: one renewal, never a lost grant)
  #[tokio::test]
  async fn a_refused_token_is_renewed_even_with_time_left_but_only_if_it_is_still_the_one_held() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (k, _rx, _) = keep(Platform::Kick, Some(grant("access-token-1", now_ms() + 3_600_000)));
    // not the token held: nothing is asked (no server to ask), the held one is used
    let o = "http://127.0.0.1:1";
    assert!(matches!(k.fresh_at(o, Some("access-token-0")).await, Fresh::Token(g) if g.access == "access-token-1"));
    let o = serve("200 OK", RENEWED).await;
    assert!(matches!(k.fresh_at(&o, Some("access-token-1")).await, Fresh::Token(g) if g.access == "access-token-2"));
    assert_eq!(
      grant::load(Platform::Kick).map(|g| g.refresh),
      Some("refresh-token-2".into()),
      "the new pair is on disk"
    );
    // the late second failure of the old token finds the new one in place and asks nothing
    assert!(
      matches!(k.fresh_at("http://127.0.0.1:1", Some("access-token-1")).await, Fresh::Token(g) if g.access == "access-token-2")
    );
  }

  #[tokio::test]
  async fn a_token_at_its_end_is_renewed_and_one_the_platform_refuses_ends_the_sign_in_with_a_word() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (k, rx, standing) = keep(Platform::Twitch, Some(grant("access-token-1", 1)));
    standing.set(super::super::standing::Who::Out);
    standing.set_sendable(Platform::Twitch, Sendable::Ready);
    // heatsync unreachable and the token spent: nothing is lost, the person is told why
    assert!(matches!(k.fresh_at("http://127.0.0.1:1", None).await, Fresh::Offline(_)));
    assert!(k.has());
    let o = serve("401 Unauthorized", r#"{"error_code":"refresh_refused"}"#).await;
    assert_eq!(k.fresh_at(&o, None).await, Fresh::Gone);
    assert!(!k.has() && grant::load(Platform::Twitch).is_none(), "gone from memory and disk");
    assert_eq!(standing.hold(Platform::Twitch), Some(super::super::standing::Why::Out));
    let seen: Vec<NetEvent> = rx.try_iter().collect();
    assert!(seen.iter().any(|e| matches!(e, NetEvent::Grant(Platform::Twitch, None))));
    assert!(seen.iter().any(|e| matches!(e, NetEvent::Status(s) if s.contains("sign in again"))), "told plainly");
    assert_eq!(k.fresh_at("http://127.0.0.1:1", None).await, Fresh::None);
  }

  // no refresh token: used while it lives (nothing asked), then the sign-in is over with a word
  #[tokio::test]
  async fn a_token_with_no_refresh_is_used_until_it_ends_and_then_it_is_a_sign_in_again() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut live = grant("access-token-1", now_ms() + 60_000);
    live.refresh = String::new();
    let (k, rx, _) = keep(Platform::Kick, Some(live.clone()));
    // inside the early window but alive: still the token, and heatsync is never asked (the origin is dead)
    assert_eq!(k.fresh_at("http://127.0.0.1:1", None).await, Fresh::Token(live.clone()));
    // spent: gone, told plainly
    live.expires = 1;
    let (k, rx2, _) = keep(Platform::Kick, Some(live));
    assert_eq!(k.fresh_at("http://127.0.0.1:1", None).await, Fresh::Gone);
    assert!(rx2.try_iter().any(|e| matches!(e, NetEvent::Status(s) if s.contains("sign in again"))));
    drop(rx);
  }

  // the platform turning a token down is its own word: with no refresh token there is nothing to renew, and a
  // token that still lives stays the sign-in
  #[tokio::test]
  async fn a_token_the_platform_turned_down_but_with_no_refresh_token_is_kept_while_it_lives() {
    let mut live = grant("access-token-1", now_ms() + 3_600_000);
    live.refresh = String::new();
    let (k, _rx, _) = keep(Platform::Kick, Some(live.clone()));
    assert_eq!(k.fresh_at("http://127.0.0.1:1", Some("access-token-1")).await, Fresh::Token(live));
    assert!(k.has());
  }

  // heatsync answering something other than a refusal (a 5xx, a 429, a bare 401) is never the end of a sign-in,
  // even when the platform has just turned the token down
  #[tokio::test]
  async fn a_renewal_that_heatsync_could_not_answer_never_drops_the_sign_in() {
    let (k, _rx, _) = keep(Platform::Kick, Some(grant("access-token-1", now_ms() + 3_600_000)));
    for (code, body) in [
      ("401 Unauthorized", "{}"),
      ("429 Too Many Requests", "{}"),
      ("502 Bad Gateway", r#"{"error_code":"upstream"}"#),
      ("503 Service Unavailable", ""),
    ] {
      let o = serve(code, body).await;
      assert!(matches!(k.fresh_at(&o, Some("access-token-1")).await, Fresh::Offline(_)), "{code}");
      assert!(k.has(), "{code}: kept");
    }
  }

  // a renewed pair that will not save is tried again once; if it still will not, the person is told, because the
  // next start would find the spent refresh token on disk
  #[test]
  fn a_renewal_that_cannot_be_saved_is_tried_twice_and_then_said_in_the_ui() {
    use std::cell::Cell;
    let (k, rx, _) = keep(Platform::Kick, None);
    let tries = Cell::new(0);
    k.keep_renewed(|| {
      tries.set(tries.get() + 1);
      if tries.get() == 1 { Err("disk busy".into()) } else { Ok(()) }
    });
    assert_eq!(tries.get(), 2);
    assert!(rx.try_iter().all(|e| !matches!(e, NetEvent::Status(_))), "the second try landed: nothing to say");
    tries.set(0);
    k.keep_renewed(|| {
      tries.set(tries.get() + 1);
      Err("disk full".into())
    });
    assert_eq!(tries.get(), 2, "once more, not a loop");
    assert!(
      rx.try_iter().any(|e| matches!(e, NetEvent::Status(s) if s == t("net1.session.not_saved"))),
      "told in the ui"
    );
    tries.set(0);
    k.keep_renewed(|| {
      tries.set(tries.get() + 1);
      Ok(())
    });
    assert_eq!(tries.get(), 1, "a save that worked is not repeated");
  }

  // a clock far ahead of the platform's calls every token due: one renewal a minute, then the token in hand is
  // used (a spent refresh token a minute would only end at heatsync's rate limit)
  #[tokio::test]
  async fn a_token_that_looks_due_by_a_wrong_clock_is_renewed_once_a_minute_at_most() {
    let (k, _rx, _) = keep(Platform::Kick, Some(grant("access-token-1", 1)));
    let o = serve(
      "200 OK",
      r#"{"access_token":"access-token-2","refresh_token":"refresh-token-2","expires_at":"2001-01-01T00:00:00Z"}"#,
    )
    .await;
    assert!(matches!(k.fresh_at(&o, None).await, Fresh::Token(g) if g.access == "access-token-2"));
    // due again by the clock, at once: no second request (the origin is dead), the new token is used
    for _ in 0..3 {
      assert!(matches!(k.fresh_at("http://127.0.0.1:1", None).await, Fresh::Token(g) if g.access == "access-token-2"));
    }
    // a minute on, it is asked again
    crate::util::clock::age_by(RENEW_EVERY + Duration::from_secs(1));
    assert!(matches!(k.fresh_at("http://127.0.0.1:1", None).await, Fresh::Offline(_)));
  }

  #[test]
  fn signing_out_says_whether_the_platform_ended_it_too() {
    let (k, rx, _) = keep(Platform::Twitch, None);
    k.said_out(true);
    k.said_out(false);
    let said: Vec<String> =
      rx.try_iter().filter_map(|e| if let NetEvent::Status(s) = e { Some(s) } else { None }).collect();
    assert_eq!(said[0], "no longer sending on twitch");
    assert!(said[1].contains("here only") && said[1].contains("twitch"), "{}", said[1]);
  }

  #[tokio::test]
  async fn a_new_sign_in_is_on_disk_and_announced() {
    let (k, rx, standing) = keep(Platform::Kick, None);
    assert!(k.put(grant("access-token-1", now_ms() + 3_600_000)).await);
    assert_eq!(grant::load(Platform::Kick).map(|g| g.access), Some("access-token-1".into()));
    assert!(k.has());
    assert_eq!(standing.sendable(Platform::Kick), Sendable::Ready, "kick may send at once");
    assert!(rx.try_iter().any(|e| matches!(e, NetEvent::Grant(Platform::Kick, Some(l)) if &*l == "me_dev")));
    let (t, _, standing) = keep(Platform::Twitch, None);
    t.put(grant("access-token-1", now_ms() + 3_600_000)).await;
    assert_eq!(standing.sendable(Platform::Twitch), Sendable::Checking, "twitch waits for its first check");
    t.ready();
    assert_eq!(standing.sendable(Platform::Twitch), Sendable::Ready);
  }
}
