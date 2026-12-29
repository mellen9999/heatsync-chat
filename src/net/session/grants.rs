// the send-only sign-ins (no heatsync account) as the session task runs them: the browser step, signing out, the
// twitch check, and what irc and kick sends take from them. device.rs keeps the sign-ins themselves
use std::time::Duration;

use tokio::time::Instant;

use super::{DevWaiting, State, retry_in};
use crate::i18n::{f, t};
use crate::model::message::Platform;
use crate::net::NetEvent;
use crate::net::auth::{self, Provider};
use crate::net::device::{self, Fresh, Keep};
use crate::net::devtools::Via;
use crate::net::grant::{self, Valid};
use crate::net::import;
use crate::net::irc::{self, Creds};
use crate::net::standing::Sendable;

impl State {
  pub(super) fn keep_of(&self, p: Platform) -> Option<&Keep> {
    self.keep(p)
  }

  pub(super) fn keep(&self, p: Platform) -> Option<&Keep> {
    match p {
      Platform::Twitch => Some(&self.twitch_g),
      Platform::Kick => Some(&self.kick_g),
      Platform::Youtube => None,
    }
  }

  // a sign-in only to send: the browser step, off to the side like the heatsync one. youtube has none. it always asks
  // for everything this login can do (auth::device_url), so it is the one login: whoever pressed for it, and
  // whatever was missing, nobody is sent through the browser a second time for another permission.
  // `follows`: the person pressed "import my follows", so the import runs by itself when the login lands (device_done)
  pub(super) fn start_device(&mut self, provider: Provider, follows: bool) {
    self.sign_in_for(provider, follows, false);
  }

  // the went-live rows need twitch's follows permission, which an older sign-in lacks: the one login again, nothing
  // imported
  pub(super) fn start_follow_rows(&mut self) {
    self.sign_in_for(Provider::Twitch, true, true);
  }

  // the went-live rows for this device's follows (followrows.rs), with the token file as the answer to "is there a
  // heatsync login". it polls only when there is none and a twitch sign-in is held
  pub(super) fn follow_rows(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
    let rows = crate::net::followrows::Rows::new(
      self.sealed.clone(),
      self.twitch_g.clone(),
      Default::default(),
      Default::default(),
      || crate::store::read(super::TOKEN).is_some_and(|t| auth::valid_token(t.trim())),
    );
    crate::net::followrows::run(rows, self.hs.clone(), self.rows_wake.clone(), self.out.clone())
  }

  // whispers heard from twitch itself with this device's sign-in (devwhispers.rs): open only when there is no heatsync
  // login (the token file) and a twitch sign-in holds the whispers permission
  pub(super) fn device_whispers(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
    let reader = crate::net::devwhispers::Reader::new(
      self.sealed.clone(),
      self.twitch_g.clone(),
      Default::default(),
      Default::default(),
      || crate::store::read(super::TOKEN).is_some_and(|t| auth::valid_token(t.trim())),
    );
    crate::net::devwhispers::run(reader, self.whisper_wake.clone(), self.out.clone())
  }

  // who does a mod call: the account if there is one, else this machine's twitch sign-in
  pub(super) fn via(&self) -> Option<Via> {
    let account = self.token.clone().map(Via::Account);
    account.or_else(|| self.twitch_g.has().then(|| Via::Device(self.twitch_g.clone())))
  }

  fn sign_in_for(&mut self, provider: Provider, follows: bool, rows: bool) {
    if provider.platform().is_none() {
      return self.out.status(device::youtube_words());
    }
    self.cancel_login("");
    self.out.status(f("net1.grant.finish", &[("platform", provider.name())]));
    eprintln!("sign-in: opening the browser");
    let http = self.sealed.clone();
    let task = tokio::spawn(async move { auth::device_login(&http, provider).await });
    self.dev = Some(DevWaiting { provider, follows, rows, task });
    self.out.send(NetEvent::LoginWait(true));
  }

  // the browser came back: keep the grant (on disk first), and twitch is checked and put on irc at once
  pub(super) async fn device_done(&mut self, res: Result<grant::Grant, String>) {
    let Some(w) = self.dev.take() else { return };
    self.out.send(NetEvent::LoginWait(false));
    let (Some(p), Ok(g)) = (w.provider.platform(), &res) else {
      if let Err(e) = res {
        eprintln!("sign-in failed: {e}");
        self.out.status(f("net1.session.login_failed", &[("why", &e)]));
      }
      return self.device_failed(&w);
    };
    // a login that grows a held one is the same person's: someone else's is ended at the platform and the held one
    // is left exactly as it was (switching people is signing out first)
    if let Some(keep) = self.keep(p)
      && let Some(held) = keep.person().await
      && !same_person(&held, g)
    {
      let ended = grant::revoke(&self.sealed, p, g, &self.ends).await;
      eprintln!("sign-in: another person's login, ended at the platform: {ended}");
      self.out.status(f("net1.grant.someone_else", &[("old", &held.1), ("new", &g.login), ("platform", p.name())]));
      return self.device_failed(&w);
    }
    let Some(keep) = self.keep(p).cloned() else { return };
    if !keep.put(g.clone()).await {
      self.out.status(t("net1.session.not_saved"));
    }
    keep.welcome(g);
    if p == Platform::Twitch {
      self.grant_fails = 0;
      self.grant_refused = None;
      self.grant_refused_at = None;
      self.grant_next = Some(Instant::now());
    }
    self.out.send(NetEvent::DeviceAsk { platform: p, ok: true });
    // the went-live rows look at the new sign-in's permissions at once
    if p == Platform::Twitch {
      self.rows_wake.notify_one();
      self.whisper_wake.notify_one();
    }
    // "import my follows": the login that can read them is in; read them with it (the app has nothing to press again)
    if w.follows && !w.rows {
      tokio::spawn(import::run(self.http.clone(), None, keep, self.out.clone()));
    }
  }

  // the login did not land (a "no", a timeout, a closed window, or someone else's): the app hears it, the import
  // screen goes back to its question, and the old sign-in is untouched
  fn device_failed(&self, w: &DevWaiting) {
    if let Some(platform) = w.provider.platform() {
      self.out.send(NetEvent::DeviceAsk { platform, ok: false });
    }
    if w.follows && !w.rows {
      self.out.send(NetEvent::Import(Err(import::Fail::Scope)));
    }
  }

  // sign out of sending on a platform: gone at once for sends, then off disk, and the sign-in ended at the platform
  pub(super) fn device_out(&mut self, p: Platform) {
    let Some(keep) = self.keep(p).cloned() else { return };
    let was_irc = p == Platform::Twitch && std::mem::take(&mut self.irc_grant);
    if p == Platform::Twitch {
      self.grant_next = None;
    }
    self.standing.set_sendable(p, Sendable::No);
    if was_irc {
      self.irc_as = None;
      let _ = self.irc.send(irc::Cmd::Login(None));
    }
    let (http, ends) = (self.sealed.clone(), self.ends.clone());
    let whispers = self.whisper_wake.clone();
    tokio::spawn(async move {
      let taken = keep.take().await;
      // the device's whispers socket closes now, not at its next look
      whispers.notify_one();
      if let Some(g) = taken {
        // the platform is asked to end it there too; one that would not (or could not be reached) is said plainly:
        // the sign-in is gone here either way, and the person knows where to end it
        let ended = grant::revoke(&http, p, &g, &ends).await;
        keep.said_out(ended);
      }
    });
  }

  // twitch turned the token irc was given down. true = it was a send-only sign-in's, which is handled here: renewed
  // once; refused again straight after, it is left alone until the next hourly check (a renewal that does not help
  // would only loop) and the person is told. the sign-in itself stays: only heatsync saying the platform refused the
  // refresh token ends one
  pub(super) fn grant_refused_by_twitch(&mut self, bad: &str) -> bool {
    if !self.irc_grant || self.irc_as.as_ref().is_none_or(|(t, _)| t != bad) {
      return false;
    }
    let again = self.grant_refused_at.is_some_and(|at| at.elapsed() < Duration::from_secs(120));
    self.grant_refused_at = Some(Instant::now());
    self.irc_as = None;
    self.irc_grant = false;
    self.grant_next = None;
    if again {
      self.out.status(device::turned_down(Platform::Twitch));
      self.standing.set_sendable(Platform::Twitch, Sendable::No);
      self.grant_next = Some(Instant::now() + grant::VALIDATE_EVERY);
    } else {
      self.standing.set_sendable(Platform::Twitch, Sendable::Checking);
      self.grant_refused = Some(bad.to_owned());
      self.grant_next = Some(Instant::now());
    }
    true
  }

  // with no heatsync login (or one without twitch), irc runs on the send-only sign-in, if there is one
  pub(super) fn back_to_grant(&mut self) {
    if self.twitch_g.has() {
      self.grant_next = Some(Instant::now());
    }
  }

  // irc takes the sign-in's token: a new login, or (same name) just the renewed token for the next connect
  fn grant_irc(&mut self, g: &grant::Grant) {
    let now = Some((g.access.clone(), g.login.clone()));
    if self.irc_as == now {
      return;
    }
    let same = self.irc_grant && self.irc_as.as_ref().is_some_and(|(_, n)| *n == g.login);
    self.irc_as = now;
    self.irc_grant = true;
    let _ = self.irc.send(if same {
      irc::Cmd::Renew(g.access.clone())
    } else {
      irc::Cmd::Login(Some(Creds { token: g.access.clone(), nick: g.login.clone() }))
    });
  }

  fn grant_off(&mut self) {
    if std::mem::take(&mut self.irc_grant) {
      self.irc_as = None;
      let _ = self.irc.send(irc::Cmd::Login(None));
    }
  }

  // the twitch sign-in's turn: renew it when it is near its end, ask twitch whether it still stands (at start and
  // hourly: twitch's rule), and give irc the token when no heatsync login is carrying chat
  pub(super) async fn grant_tick(&mut self) {
    let keep = self.twitch_g.clone();
    let refused = self.grant_refused.take();
    let held = match keep.fresh(refused.as_deref()).await {
      Fresh::Token(g) => g,
      Fresh::None | Fresh::Gone => return self.grant_off_and_settle(),
      Fresh::Offline(why) => return self.grant_retry(&why),
    };
    let g = match grant::validate_twitch(&self.sealed, &held.access).await {
      Valid::No => match keep.fresh(Some(&held.access)).await {
        Fresh::Token(g) => g,
        Fresh::None | Fresh::Gone => return self.grant_off_and_settle(),
        Fresh::Offline(why) => return self.grant_retry(&why),
      },
      Valid::Yes | Valid::Unknown => held,
    };
    self.grant_fails = 0;
    // a heatsync session that carries twitch chat keeps it; this sign-in is only kept fresh meanwhile
    if self.token.is_none() || self.twitch_unlinked {
      self.grant_irc(&g);
    }
    keep.ready();
    let end = Duration::from_millis((g.expires - crate::util::time::now_ms() - 5 * 60_000).max(60_000) as u64);
    self.grant_next = Some(Instant::now() + end.min(grant::VALIDATE_EVERY));
  }

  // the sign-in is gone: irc is anonymous again unless a heatsync login has chat, and the boot answer is given
  fn grant_off_and_settle(&mut self) {
    self.grant_off();
    self.grant_next = None;
    if self.token.is_none() {
      self.settle();
    }
  }

  fn grant_retry(&mut self, why: &str) {
    self.grant_fails = self.grant_fails.saturating_add(1);
    let wait = retry_in(self.grant_fails);
    crate::net::retrying(&self.out, why, self.grant_fails, wait);
    self.grant_next = Some(Instant::now() + wait);
    if self.irc_as.is_none() {
      self.settle();
    }
  }
}

// is this new login the held one's person? by the platform's own id, else by name when one side has none. a held
// sign-in is only ever replaced by the same person's
fn same_person(held: &(String, String), new: &grant::Grant) -> bool {
  if held.0.is_empty() || new.user_id.is_empty() {
    held.1.eq_ignore_ascii_case(&new.login)
  } else {
    held.0 == new.user_id
  }
}

#[cfg(test)]
mod tests {
  use super::same_person;

  use super::super::tests::{rig, said};
  use super::super::*;
  use crate::net::standing::{Sendable, Why};
  use crate::util::time::now_ms;

  fn tok(access: &str) -> grant::Grant {
    grant::Grant {
      access: access.into(),
      refresh: "refresh-token-1".into(),
      expires: now_ms() + 3_600_000,
      login: "me_dev".into(),
      user_id: "7".into(),
    }
  }

  fn irc_cmds(irc: &mut UnboundedReceiver<irc::Cmd>) -> Vec<String> {
    std::iter::from_fn(|| irc.try_recv().ok())
      .map(|c| match c {
        irc::Cmd::Login(Some(c)) => format!("login {} {}", c.nick, c.token),
        irc::Cmd::Login(None) => "anon".into(),
        irc::Cmd::Renew(t) => format!("renew {t}"),
        _ => "?".into(),
      })
      .collect()
  }

  // a sign-in made only to send runs twitch chat: a login, then only the new token while the name is the same
  // (no reconnect an hour into a chat), and a different name is a new login
  #[tokio::test]
  async fn a_send_only_twitch_sign_in_logs_irc_in_and_a_renewal_only_swaps_the_token() {
    let (mut st, _out, mut irc) = rig();
    st.token = None;
    st.grant_irc(&tok("access-token-1"));
    st.grant_irc(&tok("access-token-1"));
    st.grant_irc(&tok("access-token-2"));
    assert_eq!(irc_cmds(&mut irc), ["login me_dev access-token-1", "renew access-token-2"]);
    assert!(st.irc_grant);
    let other = grant::Grant { login: "other".into(), ..tok("access-token-3") };
    st.grant_irc(&other);
    assert_eq!(irc_cmds(&mut irc), ["login other access-token-3"]);
    st.grant_off();
    assert_eq!(irc_cmds(&mut irc), ["anon"]);
    assert!(!st.irc_grant && st.irc_as.is_none());
  }

  // twitch turning the sign-in's token down: renewed once and asked about again; refused again straight after, it is
  // left for an hour (a renewal that cannot help must not loop) but kept, and a refusal of a heatsync token is not
  // its business
  #[tokio::test]
  async fn twitch_refusing_a_send_only_token_renews_once_then_waits_an_hour_and_keeps_the_sign_in() {
    let (mut st, out, mut irc) = rig();
    st.token = None;
    st.standing.set(Who::Out);
    st.twitch_g.put(tok("access-token-1")).await;
    st.grant_irc(&tok("access-token-1"));
    irc_cmds(&mut irc);
    assert!(!st.grant_refused_by_twitch("some-heatsync-token"), "not ours");
    assert!(st.grant_refused_by_twitch("access-token-1"));
    assert_eq!(st.grant_refused.as_deref(), Some("access-token-1"));
    assert!(st.grant_next.is_some() && !st.irc_grant && st.irc_as.is_none());
    assert_eq!(st.standing.sendable(Platform::Twitch), Sendable::Checking);
    // the renewed token goes in, and twitch refuses that too
    st.grant_irc(&tok("access-token-2"));
    assert!(st.grant_refused_by_twitch("access-token-2"));
    assert!(st.irc_as.is_none() && !st.irc_grant);
    assert!(st.grant_next.is_some_and(|at| at > Instant::now() + Duration::from_secs(3000)), "asked again in an hour");
    assert!(st.twitch_g.has() && grant::load(Platform::Twitch).is_some(), "the sign-in stays, on disk too");
    assert!(said(&out).iter().any(|s| s.contains("would not take") && s.contains("twitch")), "and the person is told");
    assert_eq!(st.standing.hold(Platform::Twitch), Some(Why::Out), "nothing sends meanwhile");
  }

  // nowhere to ask: no test sends a token to a real platform
  fn dead() -> grant::Ends {
    grant::Ends { twitch: "http://127.0.0.1:1".into(), kick: "http://127.0.0.1:1".into() }
  }

  async fn said_after(out: &std::sync::mpsc::Receiver<NetEvent>, n: usize) -> Vec<String> {
    for _ in 0..1000 {
      let seen = said(out);
      if seen.len() >= n {
        return seen;
      }
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
    said(out)
  }

  // signing out of kick ends the login at kick too (through heatsync); anything but a yes still lets go here and
  // says in plain words that it was only removed here
  #[tokio::test]
  async fn signing_out_of_kick_ends_it_at_kick_and_says_so_plainly_when_kick_would_not() {
    let (mut st, out, _irc) = rig();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    // heatsync: a yes, then a route that is not there yet, then a failure at kick, then silence
    let heatsync = tokio::spawn(async move {
      let mut held = Vec::new();
      for status in [Some("200 OK"), Some("404 Not Found"), Some("502 Bad Gateway"), None] {
        let (mut s, _) = l.accept().await.unwrap();
        let mut b = vec![0u8; 4096];
        let _ = tokio::io::AsyncReadExt::read(&mut s, &mut b).await.unwrap();
        match status {
          Some(status) => {
            let reply = format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            let _ = tokio::io::AsyncWriteExt::write_all(&mut s, reply.as_bytes()).await;
          }
          None => held.push(s),
        }
      }
      // the silent one stays open until the test ends
      std::future::pending::<()>().await;
      drop(held);
    });
    st.ends = grant::Ends { twitch: base.clone(), kick: base };
    st.kick_g.put(tok("kick-access-1")).await;
    st.device_out(Platform::Kick);
    let said = said_after(&out, 1).await;
    assert_eq!(said, ["no longer sending on kick"]);
    // not there yet, a failure and no answer at all (the one try is given up on): gone here, and said
    for n in 2..=4 {
      st.kick_g.put(tok(&format!("kick-access-{n}"))).await;
      st.device_out(Platform::Kick);
      // the last one waits out the call's own time limit
      let mut said = Vec::new();
      for _ in 0..3 {
        said = said_after(&out, 1).await;
        if !said.is_empty() {
          break;
        }
      }
      assert_eq!(said.len(), 1, "{n}");
      assert!(said[0].contains("here only") && said[0].contains("kick"), "{said:?}");
      assert!(!st.kick_g.has() && grant::load(Platform::Kick).is_none(), "gone here all the same");
    }
    heatsync.abort();
  }

  // the heatsync login going away hands twitch chat back to the sign-in made to send; logging out of
  // sending hands it back to anonymous reading and takes the name off
  #[tokio::test]
  async fn logging_out_of_heatsync_falls_back_to_the_send_only_sign_in_and_signing_out_of_it_reads_anonymously() {
    let (mut st, _out, mut irc) = rig();
    st.ends = dead();
    st.twitch_g.put(tok("access-token-1")).await;
    st.forget("bye");
    assert!(st.grant_next.is_some(), "twitch is checked and put on irc again");
    st.grant_next = None;
    st.grant_irc(&tok("access-token-1"));
    irc_cmds(&mut irc);
    st.device_out(Platform::Twitch);
    assert_eq!(irc_cmds(&mut irc), ["anon"]);
    assert!(st.grant_next.is_none() && !st.irc_grant);
    assert_eq!(st.standing.sendable(Platform::Twitch), Sendable::No);
  }

  #[tokio::test]
  async fn a_failed_send_only_sign_in_says_why_and_youtube_says_it_needs_a_heatsync_login() {
    let (mut st, out, _irc) = rig();
    st.dev = Some(DevWaiting {
      provider: Provider::Kick,
      follows: false,
      rows: false,
      task: tokio::spawn(std::future::pending()),
    });
    st.device_done(Err("login timed out".into())).await;
    assert_eq!(said(&out), ["couldn't log in: login timed out"]);
    assert!(st.dev.is_none() && !st.kick_g.has());
    st.start_device(Provider::Youtube, false);
    assert_eq!(said(&out), [t("net1.grant.youtube")]);
    assert!(st.dev.is_none());
  }

  #[tokio::test]
  async fn a_finished_send_only_sign_in_is_kept_announced_and_twitch_is_checked_at_once() {
    let (mut st, out, _irc) = rig();
    st.dev = Some(DevWaiting {
      provider: Provider::Twitch,
      follows: false,
      rows: false,
      task: tokio::spawn(std::future::pending()),
    });
    st.device_done(Ok(tok("access-token-1"))).await;
    assert!(st.twitch_g.has() && st.grant_next.is_some());
    assert!(said(&out).contains(&"sending as me_dev on twitch, no account".to_string()));
    assert_eq!(grant::load(Platform::Twitch).map(|g| g.login), Some("me_dev".into()));
    // a sign-in waiting on the browser is cancelled like the heatsync one
    st.dev = Some(DevWaiting {
      provider: Provider::Kick,
      follows: false,
      rows: false,
      task: tokio::spawn(std::future::pending()),
    });
    st.cancel_login("");
    assert!(st.dev.is_none());
  }

  // the follows permission asked only for the went-live rows: the sign-in is kept and the poll is woken at once, and
  // nothing is imported, in a "yes" or a "no"
  #[tokio::test]
  async fn the_follows_permission_for_the_rows_wakes_the_poll_and_imports_nothing() {
    let (mut st, out, _irc) = rig();
    let waiting = |st: &mut State| {
      st.dev = Some(DevWaiting {
        provider: Provider::Twitch,
        follows: true,
        rows: true,
        task: tokio::spawn(std::future::pending()),
      });
    };
    waiting(&mut st);
    st.device_done(Err("closed".into())).await;
    waiting(&mut st);
    st.device_done(Ok(tok("access-token-1"))).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(st.twitch_g.has());
    assert!(
      tokio::time::timeout(Duration::from_millis(50), st.rows_wake.notified()).await.is_ok(),
      "the went-live read looks again at once"
    );
    assert!(!out.try_iter().any(|e| matches!(e, NetEvent::Import(_))), "no import screen is touched");
  }

  fn waiting(st: &mut State) {
    st.dev = Some(DevWaiting {
      provider: Provider::Twitch,
      follows: true,
      rows: false,
      task: tokio::spawn(std::future::pending()),
    });
  }

  #[test]
  fn the_same_person_is_told_by_the_platforms_id_else_by_name() {
    let held = |id: &str, name: &str| (id.to_string(), name.to_string());
    assert!(same_person(&held("7", "me_dev"), &tok("a")));
    assert!(!same_person(&held("8", "me_dev"), &tok("a")), "another id is another person, whatever the name");
    assert!(same_person(&held("", "ME_dev"), &tok("a")), "no id on one side: the name decides, any case");
    assert!(!same_person(&held("", "other"), &tok("a")));
  }

  // a login that grows a held one (the one login asking for everything) replaces it: same person, on disk and in use
  #[tokio::test]
  async fn the_same_persons_bigger_login_replaces_the_held_one() {
    let (mut st, out, _irc) = rig();
    st.ends = dead();
    st.twitch_g.put(tok("access-token-1")).await;
    waiting(&mut st);
    st.device_done(Ok(tok("access-token-2"))).await;
    assert_eq!(grant::load(Platform::Twitch).map(|g| g.access), Some("access-token-2".into()));
    assert!(out.try_iter().any(|e| matches!(e, NetEvent::DeviceAsk { ok: true, .. })));
  }

  // someone else's login never replaces the held one: it is ended at the platform, the held one is untouched, and the
  // person is told how to switch
  #[tokio::test]
  async fn another_persons_login_never_replaces_the_held_one() {
    let (mut st, out, _irc) = rig();
    st.ends = dead();
    st.twitch_g.put(tok("access-token-1")).await;
    waiting(&mut st);
    let other = grant::Grant { login: "other".into(), user_id: "9".into(), ..tok("access-token-2") };
    st.device_done(Ok(other)).await;
    assert_eq!(grant::load(Platform::Twitch).map(|g| g.access), Some("access-token-1".into()), "the held one stays");
    assert!(st.twitch_g.has());
    let events: Vec<NetEvent> = out.try_iter().collect();
    assert!(events.iter().any(|e| matches!(e, NetEvent::DeviceAsk { ok: false, .. })));
    assert!(
      events.iter().any(|e| matches!(e, NetEvent::Import(Err(_)))),
      "the import screen goes back to its question"
    );
    let said: Vec<String> =
      events.iter().filter_map(|e| if let NetEvent::Status(s) = e { Some(s.to_string()) } else { None }).collect();
    assert!(said.iter().any(|s| s.contains("other") && s.contains("me_dev")), "{said:?}");
  }

  // a login nobody finished ("no", closed window, timed out) says so to the app, which does not ask again this run
  #[tokio::test]
  async fn a_login_that_did_not_land_tells_the_app() {
    let (mut st, out, _irc) = rig();
    waiting(&mut st);
    st.device_done(Err("closed".into())).await;
    assert!(out.try_iter().any(|e| matches!(e, NetEvent::DeviceAsk { ok: false, .. })));
    waiting(&mut st);
    st.cancel_login("");
    assert!(out.try_iter().any(|e| matches!(e, NetEvent::DeviceAsk { ok: false, .. })));
  }
}
