// a kick line sent straight to kick's public api with the sign-in made only to send (net::device), for a person
// with no heatsync account: heatsync is not in the path, so nothing of the line goes through it. the line comes back
// through the relay like everyone's. same rule as kicksend.rs about a second try: only when it provably never landed
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::ORIGIN;
use super::device::{self, Fresh, Keep};
use super::http::{self, Refused};
use super::kicksend::{BACKOFF, Go, refusal, retrying};
use crate::i18n::t;
use crate::model::ident;
use crate::model::message::Platform;

const API: &str = "https://api.kick.com/public/v1";
const MAX_REPLY: usize = 16 << 10;
// kick's own words, cut: only the first screenful of a refusal is ever read
const MAX_REFUSAL: usize = 1 << 10;
const TIMEOUT: Duration = Duration::from_secs(12);
// slugs resolved this run (a channel's id never changes); a bound, not a tuning
const MAX_IDS: usize = 256;

static IDS: Mutex<Option<HashMap<Box<str>, u64>>> = Mutex::new(None);

fn known(slug: &str) -> Option<u64> {
  IDS.lock().unwrap_or_else(PoisonError::into_inner).as_ref()?.get(slug).copied()
}

fn learn(slug: &str, id: u64) {
  let mut g = IDS.lock().unwrap_or_else(PoisonError::into_inner);
  let m = g.get_or_insert_with(HashMap::new);
  if m.len() >= MAX_IDS {
    m.clear();
  }
  m.insert(slug.into(), id);
}

pub async fn send(
  http: &reqwest::Client,
  keep: &Keep,
  chan: &str,
  text: &str,
  reply: Option<&str>,
) -> Result<(), Refused> {
  send_at(http, API, ORIGIN, keep, chan, text, reply).await
}

async fn send_at(
  http: &reqwest::Client,
  api: &str,
  heat: &str,
  keep: &Keep,
  chan: &str,
  text: &str,
  reply: Option<&str>,
) -> Result<(), Refused> {
  if !ident::kick_slug(chan) {
    return Err(Refused { why: http::plain_status(400), unsent: true, link: false });
  }
  retrying(&BACKOFF, || once(http, api, heat, keep, chan, text, reply)).await
}

fn needs_sign_in() -> (Refused, bool) {
  (Refused { why: device::dropped(Platform::Kick), unsent: true, link: true }, false)
}

// one go. a 401 never landed, so it is renewed and tried once more; a second one means kick will not take this
// sign-in right now (a permission it lacks, kick having a moment, or it was ended on kick's side). nothing is dropped
// for that: only heatsync saying the platform refused the refresh token ends a sign-in (device.rs). the person is
// told it was not sent and can try again or sign in again
async fn once(
  http: &reqwest::Client,
  api: &str,
  heat: &str,
  keep: &Keep,
  chan: &str,
  text: &str,
  reply: Option<&str>,
) -> Go {
  let mut bad: Option<String> = None;
  for _ in 0..2 {
    let g = match keep.fresh_at(heat, bad.as_deref()).await {
      Fresh::Token(g) => g,
      Fresh::None | Fresh::Gone => return Err(needs_sign_in()),
      Fresh::Offline(why) => return Err((Refused { why, unsent: true, link: false }, false)),
    };
    // the token kick just turned down is still the one held: there was no renewal to try (no refresh token)
    if bad.as_deref() == Some(g.access.as_str()) {
      break;
    }
    match attempt(http, api, &g.access, chan, text, reply).await {
      Attempt::Landed => return Ok(()),
      Attempt::Unauthorized => bad = Some(g.access),
      Attempt::Failed(go) => return Err(go),
    }
  }
  Err((Refused { why: device::turned_down(Platform::Kick), unsent: true, link: false }, false))
}

enum Attempt {
  Landed,
  Unauthorized,
  Failed((Refused, bool)),
}

// a request that did not get an answer: never connected = nothing sent (a second go may help); any other
// failure (a reset or a timeout part way) may have landed
fn unreachable(e: &reqwest::Error) -> (Refused, bool) {
  let never = e.is_connect();
  (Refused { why: http::offline("kick", e), unsent: never, link: false }, never)
}

async fn attempt(
  client: &reqwest::Client,
  api: &str,
  token: &str,
  chan: &str,
  text: &str,
  reply: Option<&str>,
) -> Attempt {
  let id = match known(chan) {
    Some(id) => id,
    None => match resolve(client, api, token, chan).await {
      Ok(id) => id,
      Err(a) => return a,
    },
  };
  let r = match client
    .post(format!("{api}/chat"))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .timeout(TIMEOUT)
    .body(body(id, text, reply).to_string())
    .send()
    .await
  {
    Ok(r) => r,
    Err(e) => return Attempt::Failed(unreachable(&e)),
  };
  let code = r.status().as_u16();
  if code == 401 {
    return Attempt::Unauthorized;
  }
  let raw = http::read(r, if code < 300 { MAX_REPLY } else { MAX_REFUSAL }).await.unwrap_or_default();
  let raw = String::from_utf8_lossy(&raw);
  if (200..300).contains(&code) {
    // kick says in its own answer when it took the line
    let sent =
      serde_json::from_str::<Value>(&raw).ok().and_then(|v| v.pointer("/data/is_sent").and_then(Value::as_bool));
    return if sent == Some(false) {
      Attempt::Failed((Refused { why: http::plain_status(400), unsent: true, link: false }, false))
    } else {
      Attempt::Landed
    };
  }
  Attempt::Failed(turned_down(code, &raw))
}

// kick's answer to a line it did not take: what to tell, and whether a second go could help
fn turned_down(code: u16, raw: &str) -> (Refused, bool) {
  if code == 429 {
    return (Refused { why: t("net1.slow_down").into(), unsent: true, link: false }, false);
  }
  // a 4xx is kick turning the line down: not in chat. a 5xx may be
  if !(400..500).contains(&code) {
    return (Refused { why: http::plain_status(code), unsent: false, link: false }, false);
  }
  let (why, room_rule) = refusal(code, raw);
  (Refused { why, unsent: true, link: false }, !room_rule)
}

// slug → kick's numeric id for the channel (the send api asks for the id)
async fn resolve(client: &reqwest::Client, api: &str, token: &str, slug: &str) -> Result<u64, Attempt> {
  let r = client
    .get(format!("{api}/channels?slug={}", crate::util::path_seg(slug)))
    .bearer_auth(token)
    .timeout(TIMEOUT)
    .send()
    .await
    .map_err(|e| Attempt::Failed(unreachable(&e)))?;
  let code = r.status().as_u16();
  if code == 401 {
    return Err(Attempt::Unauthorized);
  }
  if !r.status().is_success() {
    return Err(Attempt::Failed((Refused { why: http::plain_status(code), unsent: true, link: false }, code >= 500)));
  }
  let v = http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null);
  match broadcaster(&v) {
    Some(id) => {
      learn(slug, id);
      Ok(id)
    }
    None => Err(Attempt::Failed((Refused { why: http::server_words("not found"), unsent: true, link: false }, false))),
  }
}

// `{ data: [{ broadcaster_user_id }] }` (or the one object)
pub(super) fn broadcaster(v: &Value) -> Option<u64> {
  let d = v.get("data")?;
  let one = if d.is_array() { d.get(0)? } else { d };
  one.get("broadcaster_user_id").and_then(Value::as_u64)
}

// the chat post body; a reply adds the parent's id
fn body(id: u64, text: &str, reply: Option<&str>) -> Value {
  let mut b = json!({ "content": text, "type": "user", "broadcaster_user_id": id });
  if let Some(r) = reply.filter(|r| !r.is_empty()) {
    b["reply_to_message_id"] = json!(r);
  }
  b
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::device::testkit::{grant, keep};
  use crate::util::time::now_ms;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  // a local server that answers each connection in turn with the next scripted (status, body), and hands back
  // every request it was sent
  async fn script(answers: Vec<(&'static str, &'static str)>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let task = tokio::spawn(async move {
      let mut seen = Vec::new();
      for (status, body) in answers {
        let (mut s, _) = l.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut n = 0;
        // headers, then the body the content-length promises
        loop {
          n += s.read(&mut buf[n..]).await.unwrap();
          let head = String::from_utf8_lossy(&buf[..n]).into_owned();
          let want = head
            .to_lowercase()
            .split("content-length: ")
            .nth(1)
            .and_then(|r| r.split("\r\n").next().and_then(|x| x.parse::<usize>().ok()))
            .unwrap_or(0);
          if let Some(at) = head.find("\r\n\r\n")
            && n >= at + 4 + want
          {
            break;
          }
        }
        seen.push(String::from_utf8_lossy(&buf[..n]).into_owned());
        let reply = format!(
          "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
          body.len()
        );
        let _ = s.write_all(reply.as_bytes()).await;
      }
      seen
    });
    (origin, task)
  }

  fn rig() -> (reqwest::Client, Keep) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (k, rx, _) = keep(Platform::Kick, Some(grant("kick-access-1", now_ms() + 3_600_000)));
    std::mem::forget(rx);
    (reqwest::Client::new(), k)
  }

  const CHANNEL: &str = r#"{"data":[{"broadcaster_user_id":4242,"slug":"xqc"}]}"#;
  const SENT: &str = r#"{"data":{"is_sent":true,"message_id":"m1"},"message":"OK"}"#;

  #[tokio::test]
  async fn a_line_goes_to_kick_with_the_channels_id_the_text_the_reply_and_the_bearer() {
    let (c, k) = rig();
    let (api, seen) = script(vec![("200 OK", CHANNEL), ("200 OK", SENT)]).await;
    send_at(&c, &api, "http://127.0.0.1:1", &k, "kd-one", "gg ez", Some("parent-1")).await.unwrap();
    let seen = seen.await.unwrap();
    assert!(seen[0].starts_with("GET /channels?slug=kd-one "), "{}", seen[0]);
    assert!(seen[0].to_lowercase().contains("authorization: bearer kick-access-1"));
    assert!(seen[1].starts_with("POST /chat "), "{}", seen[1]);
    let sent: Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
      sent,
      json!({ "content": "gg ez", "type": "user", "broadcaster_user_id": 4242, "reply_to_message_id": "parent-1" })
    );
    // the channel is known now: the next line is one request
    let (api, seen) = script(vec![("200 OK", SENT)]).await;
    send_at(&c, &api, "http://127.0.0.1:1", &k, "kd-one", "again", None).await.unwrap();
    let seen = seen.await.unwrap();
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].contains("reply_to_message_id"), "a plain line carries no reply");
  }

  #[tokio::test]
  async fn a_401_renews_the_token_and_the_line_goes_once_more_with_the_new_one() {
    let (c, k) = rig();
    learn("kd-two", 9);
    let renewed =
      r#"{"access_token":"kick-access-2","refresh_token":"refresh-token-2","expires_at":"2099-01-01T00:00:00Z"}"#;
    let (heat, renew) = script(vec![("200 OK", renewed)]).await;
    let (api, seen) = script(vec![("401 Unauthorized", "{}"), ("200 OK", SENT)]).await;
    send_at(&c, &api, &heat, &k, "kd-two", "hi", None).await.unwrap();
    let seen = seen.await.unwrap();
    assert!(
      seen[0].to_lowercase().contains("bearer kick-access-1")
        && seen[1].to_lowercase().contains("bearer kick-access-2")
    );
    assert!(renew.await.unwrap()[0].starts_with("POST /api/cli/platform/refresh "));
  }

  // kick answering 401 twice (even right after a renewal that worked) is kick having a moment, a scope it lacks or
  // a login ended there: the person is told it was not sent, and the sign-in stays (only a refused refresh ends it)
  #[tokio::test]
  async fn a_sign_in_kick_keeps_refusing_is_kept_and_the_person_told_it_was_not_sent() {
    let (c, k) = rig();
    learn("kd-three", 9);
    let renewed =
      r#"{"access_token":"kick-access-2","refresh_token":"refresh-token-2","expires_at":"2099-01-01T00:00:00Z"}"#;
    let (heat, _) = script(vec![("200 OK", renewed)]).await;
    let (api, _) = script(vec![("401 Unauthorized", "{}"), ("401 Unauthorized", "{}")]).await;
    let r = send_at(&c, &api, &heat, &k, "kd-three", "hi", None).await.unwrap_err();
    assert!(r.unsent && !r.link, "never landed, and nothing is asked of the person but a retry: {r:?}");
    assert_eq!(r.why, device::turned_down(Platform::Kick));
    assert!(k.has(), "the sign-in stays");
    assert_eq!(
      crate::net::grant::load(Platform::Kick).map(|g| g.access),
      Some("kick-access-2".into()),
      "with the renewed token"
    );
  }

  // a 429, a 5xx and a line that timed out are never a reason to lose the sign-in
  #[tokio::test]
  async fn kick_being_slow_or_down_never_costs_the_sign_in() {
    for (n, (code, body)) in
      [("429 Too Many Requests", ""), ("503 Service Unavailable", ""), ("502 Bad Gateway", "")].into_iter().enumerate()
    {
      let (c, k) = rig();
      let slug = format!("kd-slow-{n}");
      learn(&slug, 9);
      let (api, _) = script(vec![(code, body)]).await;
      let r = send_at(&c, &api, "http://127.0.0.1:1", &k, &slug, "hi", None).await.unwrap_err();
      assert!(!r.link, "{code}: {r:?}");
      assert!(k.has(), "{code}: the sign-in stays");
    }
  }

  // a sign-in with no refresh token has nothing to renew: kick's 401 is one try, said plainly, and it is kept
  // while its token lives
  #[tokio::test]
  async fn a_401_on_a_sign_in_with_no_refresh_token_is_one_try_and_a_kept_sign_in() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut g = grant("kick-access-1", now_ms() + 3_600_000);
    g.refresh = String::new();
    let (k, rx, _) = keep(Platform::Kick, Some(g));
    std::mem::forget(rx);
    let c = reqwest::Client::new();
    learn("kd-norefresh", 9);
    let (api, seen) = script(vec![("401 Unauthorized", "{}"), ("200 OK", SENT)]).await;
    let r = send_at(&c, &api, "http://127.0.0.1:1", &k, "kd-norefresh", "hi", None).await.unwrap_err();
    assert!(r.unsent && !r.link && k.has(), "{r:?}");
    drop(seen);
  }

  #[test]
  fn kicks_answers_follow_the_same_rule_as_heatsyncs_for_a_second_try() {
    // a 4xx never landed and may pass on a second go, unless it is the room's rule
    let (r, again) = turned_down(400, r#"{"message":"Message contains invalid characters."}"#);
    assert!(r.unsent && again, "{r:?}");
    assert_eq!(r.why, "message contains invalid characters (400)");
    let (r, again) = turned_down(403, r#"{"message":"Only followers can chat"}"#);
    assert!(r.unsent && !again, "a room's rule is not tried again: {r:?}");
    let (r, again) = turned_down(400, "Links are not allowed in this chatroom");
    assert!(r.unsent && !again && r.why == "links are off in this chat", "{r:?}");
    // too fast: a plain word and no second go; a 5xx may be in chat, never posted twice
    let (r, again) = turned_down(429, "");
    assert!(r.unsent && !again && r.why == t("net1.slow_down"));
    let (r, again) = turned_down(502, "<html>bad gateway</html>");
    assert!(!r.unsent && !again && !r.why.contains('<'), "{r:?}");
    // kick's raw body never reaches the screen
    let (r, _) = turned_down(400, "<html>teapot</html>");
    assert_eq!(r.why, http::plain_status(400));
  }

  #[tokio::test]
  async fn kick_saying_it_did_not_take_the_line_is_a_line_that_never_landed() {
    let (c, k) = rig();
    learn("kd-four", 9);
    let (api, _) = script(vec![("200 OK", r#"{"data":{"is_sent":false}}"#)]).await;
    let r = send_at(&c, &api, "http://127.0.0.1:1", &k, "kd-four", "hi", None).await.unwrap_err();
    assert!(r.unsent);
  }

  #[tokio::test]
  async fn a_server_that_cannot_be_reached_never_got_the_line_and_a_bad_channel_is_refused_before_any_request() {
    let (c, k) = rig();
    learn("kd-five", 9);
    // nothing listens: connect fails, which is provably unsent (and is tried three times, quickly refused)
    let r = send_at(&c, "http://127.0.0.1:1", "http://127.0.0.1:1", &k, "kd-five", "hi", None).await.unwrap_err();
    assert!(r.unsent && !r.link);
    let r = send_at(&c, "http://127.0.0.1:1", "http://127.0.0.1:1", &k, "no spaces/../allowed", "hi", None)
      .await
      .unwrap_err();
    assert!(r.unsent);
  }

  #[test]
  fn the_channel_answer_reads_as_an_id_in_either_shape() {
    assert_eq!(broadcaster(&serde_json::from_str(CHANNEL).unwrap()), Some(4242));
    assert_eq!(broadcaster(&json!({"data": {"broadcaster_user_id": 5}})), Some(5));
    assert_eq!(broadcaster(&json!({"data": []})), None);
    assert_eq!(broadcaster(&json!({"data": [{"broadcaster_user_id": "x"}]})), None);
  }
}
