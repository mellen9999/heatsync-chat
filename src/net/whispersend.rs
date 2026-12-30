// a whisper sent with no heatsync login: straight from this machine to twitch's helix with the sign-in made to send
// (device.rs). heatsync is not in the path and keeps nothing; twitch decides who may be whispered and its own answer
// is what is said back. the sign-in made by the one login holds the whispers permission; an older one does not, and
// the send touches nothing and says `Fail::Scope` (the one ctrl-l ask, app/devtools.rs)
use serde_json::{Value, json};
use std::time::Duration;

use super::device::Keep;
use super::devmod::{self, Hosts};
use super::http;
use super::modact::Fail as ModFail;
use crate::i18n::{f, t};
use crate::model::ident;
use crate::model::message::Platform;
use crate::model::whisper::{Fail, Via, Who};
use crate::ui::theme;

const MANAGE: &str = "user:manage:whispers";
const MAX_REPLY: usize = 16 << 10;
const TIMEOUT: Duration = Duration::from_secs(12);

fn not_found(login: &str) -> Fail {
  Fail::Other(f("net1.social.user_not_found", &[("login", login)]).into())
}

// helix's refusals in plain words (its own sentence when it gave one, ours when it did not)
fn refusal(code: u16, v: &Value, login: &str) -> Fail {
  let said = v.get("message").and_then(Value::as_str).unwrap_or("");
  if code == 401 && said.to_lowercase().contains("scope") {
    return Fail::Scope;
  }
  match code {
    404 => not_found(login),
    429 => Fail::Other(t("net2.http.slow_bit").into()),
    _ => match http::server_words(said) {
      w if w.is_empty() => Fail::Other(http::plain_status(code).into()),
      w => Fail::Other(w.into()),
    },
  }
}

async fn answer(req: reqwest::RequestBuilder) -> Result<(u16, Value), Fail> {
  let r = req.timeout(TIMEOUT).send().await.map_err(|e| Fail::Other(http::offline("twitch", e).into()))?;
  let code = r.status().as_u16();
  Ok((code, http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null)))
}

// the mod side's failure type says only `Other` for a token or a check that could not be had
fn plain(why: ModFail) -> Fail {
  match why {
    ModFail::Other(w) => Fail::Other(w.into()),
    _ => Fail::Other(super::device::turned_down(Platform::Twitch).into()),
  }
}

fn digits(i: &str) -> bool {
  (1..=20).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_digit())
}

// one whisper. `id` is theirs when a row already named it, else one helix lookup finds it
pub async fn send(
  http: &reqwest::Client,
  h: Hosts<'_>,
  keep: &Keep,
  login: &str,
  id: Option<Box<str>>,
  text: &str,
) -> Result<Who, Fail> {
  let flat = plain;
  let (mut tok, mut known) = (devmod::token(keep, &h, Platform::Twitch, None).await.map_err(flat)?, None);
  // one renewal if twitch calls the token dead
  for _ in 0..2 {
    match devmod::facts(http, &h, &tok).await.map_err(flat)? {
      Some(k) => {
        known = Some(k);
        break;
      }
      None => {
        let again = devmod::token(keep, &h, Platform::Twitch, Some(&tok)).await.map_err(flat)?;
        if again == tok {
          break;
        }
        tok = again;
      }
    }
  }
  let Some(me) = known else { return Err(Fail::Other(super::device::turned_down(Platform::Twitch).into())) };
  if !me.scopes.iter().any(|s| s == MANAGE) {
    return Err(Fail::Scope);
  }
  let login = login.to_lowercase();
  if !ident::twitch_room(&login) {
    return Err(not_found(&login));
  }
  let with = |r: reqwest::RequestBuilder| r.bearer_auth(&tok).header("client-id", &me.client_id);
  let (id, name): (Box<str>, Box<str>) = match id.filter(|i| digits(i)) {
    Some(id) => (id, login.as_str().into()),
    None => {
      let (code, v) = answer(with(http.get(format!("{}/users?login={login}", h.helix)))).await?;
      if code != 200 {
        return Err(refusal(code, &v, &login));
      }
      let Some(id) = v.pointer("/data/0/id").and_then(Value::as_str).filter(|i| digits(i)) else {
        return Err(not_found(&login));
      };
      let shown = v.pointer("/data/0/display_name").and_then(Value::as_str).unwrap_or(&login);
      (id.into(), crate::util::blank(shown).take(100).collect::<String>().into())
    }
  };
  let url = format!("{}/whispers?from_user_id={}&to_user_id={id}", h.helix, me.user_id);
  let req =
    with(http.post(url)).header("content-type", "application/json").body(json!({ "message": text }).to_string());
  let (code, v) = answer(req).await?;
  if code != 204 {
    return Err(refusal(code, &v, &login));
  }
  Ok(Who { via: Via::Twitch, id, login: login.into(), name, color: theme::fg() })
}

// one send, said back to the app the way a heatsync one is
pub async fn run(
  http: reqwest::Client,
  keep: Keep,
  key: u64,
  login: Box<str>,
  id: Option<Box<str>>,
  text: String,
  out: super::Out,
) {
  let res = send(&http, devmod::LIVE, &keep, &login, id, &text).await;
  out.send(super::NetEvent::WhisperSent { key, res });
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::device::testkit::{grant, keep};
  use crate::util::time::now_ms;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  // a local server answering each connection in turn with the next scripted (status, body); every request is handed back
  async fn script(answers: Vec<(&'static str, &'static str)>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let task = tokio::spawn(async move {
      let mut seen = Vec::new();
      for (status, body) in answers {
        let (mut s, _) = l.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut n = 0;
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

  const DEAD: &str = "http://127.0.0.1:1";
  const CAN: &str =
    r#"{"client_id":"APPID123456","login":"me_dev","user_id":"77","scopes":["chat:read","user:manage:whispers"]}"#;
  const CANT: &str =
    r#"{"client_id":"APPID123456","login":"me_dev","user_id":"77","scopes":["chat:read","user:read:follows"]}"#;

  fn rig() -> (reqwest::Client, Keep) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (k, rx, _) = keep(Platform::Twitch, Some(grant("dev-token-1", now_ms() + 3_600_000)));
    std::mem::forget(rx);
    (reqwest::Client::new(), k)
  }

  fn hosts<'a>(helix: &'a str, id: &'a str) -> Hosts<'a> {
    Hosts { helix, kick: DEAD, twitch_id: id, kick_id: DEAD, heat: DEAD }
  }

  #[tokio::test]
  async fn a_whisper_goes_to_twitch_with_the_device_token_and_nothing_else_is_asked() {
    let (c, k) = rig();
    let (id, check) = script(vec![("200 OK", CAN)]).await;
    let (helix, calls) = script(vec![
      ("200 OK", r#"{"data":[{"id":"4242","login":"alice","display_name":"Alice"}]}"#),
      ("204 No Content", ""),
    ])
    .await;
    let who = send(&c, hosts(&helix, &id), &k, "Alice", None, "hello there").await.unwrap();
    assert_eq!((&*who.id, &*who.login, &*who.name), ("4242", "alice", "Alice"));
    let seen = calls.await.unwrap();
    assert!(seen[0].starts_with("GET /users?login=alice "), "{}", seen[0]);
    assert!(seen[1].starts_with("POST /whispers?from_user_id=77&to_user_id=4242 "), "{}", seen[1]);
    assert!(seen[1].to_lowercase().contains("authorization: bearer dev-token-1") && seen[1].contains("APPID123456"));
    assert!(seen[1].ends_with(r#"{"message":"hello there"}"#));
    assert!(check.await.unwrap()[0].to_lowercase().contains("authorization: oauth dev-token-1"));
  }

  #[tokio::test]
  async fn a_known_id_skips_the_lookup() {
    let (c, k) = rig();
    let (id, _) = script(vec![("200 OK", CAN)]).await;
    let (helix, calls) = script(vec![("204 No Content", "")]).await;
    send(&c, hosts(&helix, &id), &k, "alice", Some("4242".into()), "hi").await.unwrap();
    assert_eq!(calls.await.unwrap().len(), 1);
  }

  // a sign-in made before whispers were asked for: nothing is sent, the one ctrl-l ask is named
  #[tokio::test]
  async fn a_sign_in_without_the_whispers_permission_touches_nothing() {
    let (c, k) = rig();
    let (id, _) = script(vec![("200 OK", CANT)]).await;
    let r = send(&c, hosts(DEAD, &id), &k, "alice", Some("4242".into()), "hi").await;
    assert_eq!(r.unwrap_err(), Fail::Scope);
  }

  #[tokio::test]
  async fn twitchs_refusals_are_said_in_plain_words() {
    for (status, body, want) in [
      ("401 Unauthorized", r#"{"message":"Missing scope: user:manage:whispers"}"#, Some(Fail::Scope)),
      ("404 Not Found", r#"{}"#, None),
      ("429 Too Many Requests", r#"{}"#, None),
    ] {
      let (c, k) = rig();
      let (id, _) = script(vec![("200 OK", CAN)]).await;
      let (helix, _) = script(vec![(status, body)]).await;
      let e = send(&c, hosts(&helix, &id), &k, "alice", Some("4242".into()), "hi").await.unwrap_err();
      if let Some(w) = want {
        assert_eq!(e, w);
      } else {
        assert!(matches!(e, Fail::Other(ref s) if !s.is_empty()), "{status}");
      }
    }
  }

  #[tokio::test]
  async fn a_name_twitch_could_not_hold_is_not_asked_about() {
    let (c, k) = rig();
    let (id, _) = script(vec![("200 OK", CAN)]).await;
    let e = send(&c, hosts(DEAD, &id), &k, "no spaces/../here", None, "hi").await.unwrap_err();
    assert!(matches!(e, Fail::Other(_)));
  }
}
