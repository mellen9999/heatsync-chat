// a sign-in for sending with no heatsync account: the platform's own token for this person, kept on this machine
// only (the config folder, owner-only like the login). heatsync hands it over once, at the end of the browser step,
// and keeps nothing. refreshing and the twitch check go through here; sending reads the token from here.
// one file per platform (`grant-twitch`, `grant-kick`), written whole and atomically (store::write_secret)
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

use super::http;
use crate::model::ident;
use crate::model::message::Platform;
use crate::store;

const MAX_REPLY: usize = 64 << 10;
// a life longer than this is not believed (400 days)
const MAX_LIFE_S: u64 = 400 * 86_400;
// a token this close to its end is renewed first: a send never meets one that dies on the way
const EARLY_MS: i64 = 5 * 60_000;
// heatsync's public twitch app id (it is in every sign-in address): twitch's revoke asks for it. the fallback only,
// for a token twitch has already turned away at validate; the real answer is twitch's own (twitch_app)
pub(crate) const TWITCH_APP: &str = "sg83a8lhh4pqoas0u9runkijxmz2ds";
pub(crate) const TWITCH_ID: &str = "https://id.twitch.tv/oauth2";
// twitch asks every app that holds a token to check it at start and then hourly
pub const VALIDATE_EVERY: Duration = Duration::from_secs(3600);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
  pub access: String,
  pub refresh: String,
  // unix ms; 0 = unknown, which reads as due
  pub expires: i64,
  // the platform's own name for the person (lowercase for twitch irc)
  pub login: String,
  pub user_id: String,
}

// the token is a secret: a log line or a `{:?}` never carries it
impl std::fmt::Debug for Grant {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("Grant").field("login", &self.login).field("expires", &self.expires).finish_non_exhaustive()
  }
}

// the file a platform's grant lives in; youtube has none (it sends only through a heatsync login)
pub fn file(p: Platform) -> Option<&'static str> {
  match p {
    Platform::Twitch => Some("grant-twitch"),
    Platform::Kick => Some("grant-kick"),
    Platform::Youtube => None,
  }
}

fn token_ok(t: &str) -> bool {
  (8..=2048).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~+/=".contains(&b))
}

fn login_ok(p: Platform, l: &str) -> bool {
  match p {
    Platform::Twitch => ident::twitch_room(l),
    _ => (1..=64).contains(&l.len()) && !l.chars().any(|c| c.is_control() || c.is_whitespace()),
  }
}

// a platform's id as the server writes it, a number or a string of digits
fn id_of(v: Option<&Value>) -> Option<String> {
  let s = match v? {
    Value::Number(n) => n.as_u64()?.to_string(),
    Value::String(s) => s.clone(),
    _ => return None,
  };
  (!s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
}

// the end of a token, as unix ms. `expires_in` (seconds from now, beside `expires_at`) is counted from the moment the
// answer arrived, so a clock that is wrong makes no difference to it; without it (or with nonsense) the server's
// absolute `expires_at` is the fallback
fn expiry(v: &Value, now: i64) -> Option<i64> {
  let left = v.get("expires_in").and_then(Value::as_u64).filter(|s| (1..=MAX_LIFE_S).contains(s));
  match left {
    Some(s) => Some(now.saturating_add(s as i64 * 1000)),
    None => crate::util::time::parse_iso(v.get("expires_at")?.as_str()?),
  }
}

// `{ grant: { platform, access_token, refresh_token, expires_at, login, user_id } }`: the answer to the one-time
// code of a device sign-in. anything that is not exactly this is no grant
pub fn parse_grant(p: Platform, v: &Value) -> Option<Grant> {
  file(p)?;
  let g = v.get("grant")?;
  if g.get("platform")?.as_str()? != p.name() {
    return None;
  }
  let s = |k: &str| g.get(k).and_then(Value::as_str);
  let login = s("login")?.to_lowercase();
  let grant = Grant {
    access: s("access_token").filter(|t| token_ok(t))?.to_owned(),
    // a platform that gives no refresh token sends '': the sign-in lasts until it expires, then it is asked for again
    refresh: s("refresh_token").filter(|t| t.is_empty() || token_ok(t))?.to_owned(),
    expires: expiry(g, crate::util::time::now_ms())?,
    user_id: id_of(g.get("user_id"))?,
    login: login_ok(p, &login).then_some(login)?,
  };
  Some(grant)
}

// the answer of a refresh: new tokens for the same person. a refresh token left out stays the old one
fn parse_refresh(old: &Grant, v: &Value) -> Option<Grant> {
  let s = |k: &str| v.get(k).and_then(Value::as_str);
  Some(Grant {
    access: s("access_token").filter(|t| token_ok(t))?.to_owned(),
    refresh: s("refresh_token").filter(|t| token_ok(t)).unwrap_or(&old.refresh).to_owned(),
    expires: expiry(v, crate::util::time::now_ms())?,
    login: old.login.clone(),
    user_id: old.user_id.clone(),
  })
}

// is it time to renew this token?
pub fn due(g: &Grant, now: i64) -> bool {
  g.expires <= now.saturating_add(EARLY_MS)
}

// the grant on disk; a file that does not read as one is gone as far as we are concerned
pub fn load(p: Platform) -> Option<Grant> {
  let g: Grant = serde_json::from_str(&store::read_capped(file(p)?, 16 << 10)?).ok()?;
  (token_ok(&g.access) && (g.refresh.is_empty() || token_ok(&g.refresh)) && login_ok(p, &g.login)).then_some(g)
}

pub fn save(p: Platform, g: &Grant) -> Result<(), String> {
  let name = file(p).ok_or("no grant")?;
  store::write_secret(name, &serde_json::to_string(g).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

pub fn forget(p: Platform) {
  if let Some(n) = file(p) {
    store::remove(n);
  }
}

// what a renewal came to
#[derive(Debug, PartialEq)]
pub enum Renewed {
  Ok(Grant),
  // the platform refused the refresh token for good: the grant is dead, sign in again
  Refused,
  // no answer, or one that is not an answer: nothing is lost, ask again later
  Failed(String),
}

pub async fn renew(client: &reqwest::Client, origin: &str, p: Platform, g: &Grant) -> Renewed {
  let sent = client
    .post(format!("{origin}/api/cli/platform/refresh"))
    .header("content-type", "application/json")
    .timeout(Duration::from_secs(15))
    .body(json!({ "platform": p.name(), "refresh_token": g.refresh }).to_string())
    .send()
    .await;
  let r = match sent {
    Ok(r) => r,
    Err(e) => return Renewed::Failed(http::offline("heatsync", e)),
  };
  let status = r.status().as_u16();
  let v = http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null);
  verdict(status, &v, g)
}

fn verdict(status: u16, v: &Value, old: &Grant) -> Renewed {
  if status == 401 && v.get("error_code").and_then(Value::as_str) == Some("refresh_refused") {
    return Renewed::Refused;
  }
  match parse_refresh(old, v) {
    Some(g) if (200..300).contains(&status) => Renewed::Ok(g),
    _ => Renewed::Failed(http::plain_status(status)),
  }
}

// twitch's own word on a token
#[derive(Debug, PartialEq)]
pub enum Valid {
  Yes,
  // twitch says it is no good (expired, or revoked on twitch's side)
  No,
  // could not ask: say nothing, ask again at the next hour
  Unknown,
}

pub async fn validate_twitch(client: &reqwest::Client, token: &str) -> Valid {
  let sent = client
    .get(format!("{TWITCH_ID}/validate"))
    .header("authorization", format!("OAuth {token}"))
    .timeout(Duration::from_secs(10))
    .send()
    .await;
  match sent.map(|r| r.status().as_u16()) {
    Ok(200) => Valid::Yes,
    Ok(401) => Valid::No,
    Ok(_) | Err(_) => Valid::Unknown,
  }
}

// what twitch says a token is: the app it was made for and what it may do (the follows import reads both). Err = twitch
// turned the token down (No) or did not answer (Unknown)
pub struct Known {
  pub app: String,
  pub scopes: Vec<String>,
}

// the twenty permissions the one twitch login asks for (the server's TWITCH_DEVICE_ALL_SCOPES): chat, the follows read,
// the mod permissions, whispers, and each of the ten tools'
pub fn twitch_union() -> Vec<&'static str> {
  let mut all = vec![
    "chat:read",
    "chat:edit",
    "user:read:emotes",
    "user:read:follows",
    "moderator:manage:banned_users",
    "moderator:manage:chat_messages",
    "user:read:moderated_channels",
    "user:manage:whispers",
  ];
  all.extend(super::devtools::Tool::ALL.into_iter().flat_map(|t| t.scopes().iter().copied()));
  all
}

// does a sign-in hold less than the one login asks for? (an older one: the person is asked once, in the browser)
pub fn lacks_union(held: &[String]) -> bool {
  twitch_union().iter().any(|s| !held.iter().any(|h| h == s))
}

pub async fn twitch_known(client: &reqwest::Client, token: &str) -> Result<Known, Valid> {
  twitch_known_at(client, TWITCH_ID, token).await
}

// the same, at a given base (the tests' own server)
pub async fn twitch_known_at(client: &reqwest::Client, base: &str, token: &str) -> Result<Known, Valid> {
  let r = client
    .get(format!("{base}/validate"))
    .header("authorization", format!("OAuth {token}"))
    .timeout(Duration::from_secs(10))
    .send()
    .await
    .map_err(|_| Valid::Unknown)?;
  match r.status().as_u16() {
    200 => {}
    401 => return Err(Valid::No),
    _ => return Err(Valid::Unknown),
  }
  let v = http::read_json(r, MAX_REPLY).await.map_err(|_| Valid::Unknown)?;
  let app = v.get("client_id").and_then(|i| i.as_str()).filter(|i| app_id_ok(i)).ok_or(Valid::Unknown)?;
  let scopes = v
    .get("scopes")
    .and_then(|s| s.as_array())
    .map(|a| a.iter().filter_map(|s| s.as_str()).filter(|s| s.len() <= 64).map(str::to_owned).collect())
    .unwrap_or_default();
  Ok(Known { app: app.to_owned(), scopes })
}

// twitch's app id, from twitch itself: the validate answer names the app the token was made for. what revoke
// asks for, so a change of the app's id (or a rotated one) needs no release. none = not answered (an expired token
// is turned away there)
async fn twitch_app(client: &reqwest::Client, base: &str, token: &str) -> Option<String> {
  let r = client
    .get(format!("{base}/validate"))
    .header("authorization", format!("OAuth {token}"))
    .timeout(Duration::from_secs(10))
    .send()
    .await
    .ok()?;
  if r.status().as_u16() != 200 {
    return None;
  }
  let v = http::read_json(r, MAX_REPLY).await.ok()?;
  let id = v.get("client_id")?.as_str()?;
  app_id_ok(id).then(|| id.to_owned())
}

fn app_id_ok(id: &str) -> bool {
  (10..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

const FORM: &str = "application/x-www-form-urlencoded";

// an `application/x-www-form-urlencoded` body (a token may carry characters that need escaping)
fn form(pairs: &[(&str, &str)]) -> String {
  let Ok(mut u) = reqwest::Url::parse("http://form.invalid/") else { return String::new() };
  u.query_pairs_mut().extend_pairs(pairs);
  u.query().unwrap_or_default().to_owned()
}

// one revoke call: did the platform take it (a 2xx)? the reason goes to the log, never the token
async fn revoke_call(client: &reqwest::Client, url: &str, kind: &str, body: String, what: &str) -> bool {
  let sent = client.post(url).header("content-type", kind).timeout(Duration::from_secs(10)).body(body).send().await;
  match sent {
    Ok(r) if r.status().is_success() => true,
    Ok(r) => {
      eprintln!("{what} revoke: http {}", r.status().as_u16());
      false
    }
    Err(e) => {
      http::offline(what, e.without_url());
      false
    }
  }
}

// signing out of twitch ends the sign-in there too, so a copy that leaked is no use. the refresh token goes first
// (it is what could make new ones) and its answer is the one that counts; the access token is asked after, best
// effort (it ends on its own). true = twitch took it. false = the person is told to end it at twitch
// signing out ends the sign-in at the platform: true = the platform took it, false = it did not (or could not be
// reached) and the person is told to end it there. youtube has no sign-in of this kind
pub async fn revoke(client: &reqwest::Client, p: Platform, g: &Grant, ends: &Ends) -> bool {
  match p {
    Platform::Twitch => revoke_twitch_at(client, &ends.twitch, g).await,
    Platform::Kick => revoke_kick_at(client, &ends.kick, g).await,
    Platform::Youtube => false,
  }
}

// where each platform's token calls go (a seam for tests; the real addresses otherwise). kick's is heatsync: kick
// only ends a sign-in for the app's secret, which heatsync holds
#[derive(Clone)]
pub struct Ends {
  pub twitch: String,
  pub kick: String,
}

impl Default for Ends {
  fn default() -> Ends {
    Ends { twitch: TWITCH_ID.into(), kick: super::ORIGIN.into() }
  }
}

// kick's sign-in is ended by heatsync for us: one call with the refresh token (the access token when there is
// none), since ending either ends both at kick. anything but a yes (not there yet, busy, no answer) is false, and
// the sign-in is gone from this machine all the same
async fn revoke_kick_at(client: &reqwest::Client, origin: &str, g: &Grant) -> bool {
  let (token, hint) = if g.refresh.is_empty() { (&g.access, "access_token") } else { (&g.refresh, "refresh_token") };
  let body = json!({ "platform": "kick", "token": token, "token_type_hint": hint }).to_string();
  revoke_call(client, &format!("{origin}/api/cli/platform/revoke"), "application/json", body, "kick").await
}

async fn revoke_twitch_at(client: &reqwest::Client, base: &str, g: &Grant) -> bool {
  let app = twitch_app(client, base, &g.access).await.unwrap_or_else(|| TWITCH_APP.to_owned());
  let url = format!("{base}/revoke");
  let mut ended = None;
  for token in [g.refresh.as_str(), g.access.as_str()].into_iter().filter(|t| !t.is_empty()) {
    let ok = revoke_call(client, &url, FORM, form(&[("client_id", &app), ("token", token)]), "twitch").await;
    ended.get_or_insert(ok);
  }
  ended.unwrap_or(false)
}

#[cfg(test)]
mod tests {
  use super::*;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  fn good(p: &str) -> Value {
    json!({ "grant": { "platform": p, "access_token": "access-token-aa", "refresh_token": "refresh-token-aa",
      "expires_at": "2026-12-11T20:00:00.000Z", "login": "Me_dev_TV", "user_id": 12345 } })
  }

  fn held() -> Grant {
    parse_grant(Platform::Twitch, &good("twitch")).unwrap()
  }

  #[test]
  fn a_grant_reads_as_exactly_the_contract_and_nothing_looser() {
    let g = held();
    assert_eq!((g.login.as_str(), g.user_id.as_str()), ("me_dev_tv", "12345"), "irc wants the lowercase login");
    assert_eq!(g.expires, crate::util::time::parse_iso("2026-12-11T20:00:00.000Z").unwrap());
    // a string id reads the same
    let mut v = good("twitch");
    v["grant"]["user_id"] = json!("12345");
    assert_eq!(parse_grant(Platform::Twitch, &v), Some(g));
    // the other platform's grant is no grant for this one
    assert!(parse_grant(Platform::Kick, &good("twitch")).is_none());
    assert!(parse_grant(Platform::Youtube, &good("youtube")).is_none(), "youtube has no grant");
    for (k, bad) in [
      ("access_token", json!("has space!!")),
      ("access_token", json!("short")),
      ("refresh_token", json!(7)),
      ("expires_at", json!("tomorrow")),
      ("login", json!("Bad Name")),
      ("user_id", json!("12x")),
    ] {
      let mut v = good("twitch");
      v["grant"][k] = bad.clone();
      assert!(parse_grant(Platform::Twitch, &v).is_none(), "{k}: {bad}");
    }
    assert!(parse_grant(Platform::Twitch, &json!({ "token": "a.b.c" })).is_none(), "a plain login is no grant");
    assert!(parse_grant(Platform::Kick, &good("kick")).is_some());
  }

  #[test]
  fn the_token_never_reaches_a_debug_line() {
    let said = format!("{:?}", held());
    assert!(!said.contains("access-token-aa") && !said.contains("refresh-token-aa"), "{said}");
  }

  #[test]
  fn a_token_is_renewed_five_minutes_before_it_ends() {
    let g = held();
    assert!(!due(&g, g.expires - EARLY_MS - 1));
    assert!(due(&g, g.expires - EARLY_MS));
    assert!(due(&g, g.expires + 1));
    assert!(due(&Grant { expires: 0, ..g }, 1), "an unknown end is due");
  }

  #[test]
  fn a_refresh_keeps_the_person_and_may_keep_the_old_refresh_token() {
    let old = held();
    let v = json!({ "access_token": "newaccess1234", "refresh_token": "newrefresh1234", "expires_at": "2026-12-11T23:00:00Z" });
    let n = parse_refresh(&old, &v).unwrap();
    assert_eq!((n.login.as_str(), n.user_id.as_str(), n.access.as_str()), ("me_dev_tv", "12345", "newaccess1234"));
    assert_eq!(n.refresh, "newrefresh1234");
    let v = json!({ "access_token": "newaccess1234", "expires_at": "2026-12-11T23:00:00Z" });
    assert_eq!(parse_refresh(&old, &v).unwrap().refresh, old.refresh);
    assert!(parse_refresh(&old, &json!({ "access_token": "newaccess1234" })).is_none(), "no end, no refresh");
  }

  // the end is counted from the answer's arrival when the server says how long is left: a clock that is wrong
  // (ahead or behind) must not make a fresh token look spent, nor a spent one fresh
  #[test]
  fn a_token_lasts_from_when_the_answer_arrived_not_from_the_servers_clock() {
    let now = 1_000_000_000_000;
    let at = "2026-12-11T20:00:00.000Z";
    let end = crate::util::time::parse_iso(at).unwrap();
    assert_eq!(expiry(&json!({ "expires_at": at }), now), Some(end), "no expires_in: the absolute time");
    assert_eq!(expiry(&json!({ "expires_at": at, "expires_in": 3600 }), now), Some(now + 3_600_000));
    assert_eq!(expiry(&json!({ "expires_in": 3600 }), now), Some(now + 3_600_000), "and it needs no expires_at");
    for bad in [json!(0), json!(-5), json!("3600"), json!(null), json!(1.5), json!(MAX_LIFE_S + 1)] {
      assert_eq!(expiry(&json!({ "expires_at": at, "expires_in": bad }), now), Some(end), "{bad}");
    }
    assert_eq!(expiry(&json!({ "expires_in": 0 }), now), None, "nothing to go on is no answer");
    // a grant and a refresh read it the same way, whatever the local clock says about the server's date
    let mut v = good("twitch");
    v["grant"]["expires_at"] = json!("2001-01-01T00:00:00Z");
    v["grant"]["expires_in"] = json!(14_400);
    let g = parse_grant(Platform::Twitch, &v).unwrap();
    assert!(!due(&g, crate::util::time::now_ms()), "a fresh grant on a clock that thinks it is 2001's end");
    let old = held();
    let r = json!({ "access_token": "newaccess1234", "expires_at": "2001-01-01T00:00:00Z", "expires_in": 3600 });
    assert!(!due(&parse_refresh(&old, &r).unwrap(), crate::util::time::now_ms()));
  }

  // a platform with no refresh token sends '': the grant is whole, and survives the disk
  #[test]
  fn a_grant_with_no_refresh_token_is_still_a_grant() {
    let mut v = good("twitch");
    v["grant"]["refresh_token"] = json!("");
    let g = parse_grant(Platform::Twitch, &v).unwrap();
    assert_eq!(g.refresh, "");
    v["grant"].as_object_mut().unwrap().remove("refresh_token");
    assert!(parse_grant(Platform::Twitch, &v).is_none(), "left out is not the same as empty");
  }

  #[test]
  fn only_the_platforms_refusal_is_for_good() {
    let old = held();
    let ok = json!({ "access_token": "newaccess1234", "refresh_token": "newrefresh1234", "expires_at": "2026-12-11T23:00:00Z" });
    assert!(matches!(verdict(200, &ok, &old), Renewed::Ok(_)));
    assert_eq!(verdict(401, &json!({ "error_code": "refresh_refused" }), &old), Renewed::Refused);
    // a bare 401, a 5xx, a 200 with junk: heatsync or the network having a moment, never a lost grant
    for (code, v) in [
      (401, json!({})),
      (502, json!({ "error_code": "upstream" })),
      (503, json!({})),
      (200, json!({ "x": 1 })),
      (429, ok.clone()),
    ] {
      assert!(matches!(verdict(code, &v, &old), Renewed::Failed(_)), "{code}");
    }
  }

  #[test]
  fn a_grant_survives_the_disk_and_a_broken_file_is_none() {
    let g = held();
    save(Platform::Twitch, &g).unwrap();
    assert_eq!(load(Platform::Twitch), Some(g.clone()));
    assert!(load(Platform::Kick).is_none());
    store::write_secret("grant-kick", "{not json").unwrap();
    assert!(load(Platform::Kick).is_none());
    store::write_secret("grant-twitch", &serde_json::to_string(&Grant { access: "bad token".into(), ..g }).unwrap())
      .unwrap();
    assert!(load(Platform::Twitch).is_none(), "a file that fails the same checks is not trusted");
    forget(Platform::Twitch);
    assert!(load(Platform::Twitch).is_none());
    assert!(save(Platform::Youtube, &held()).is_err());
  }

  // a local platform that answers each request in turn: its origin, and every request it was sent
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

  const APP: &str = r#"{"client_id":"appidfromtwitch1","login":"me_dev_tv"}"#;

  // signing out ends the sign-in at twitch: the app id is twitch's own word (validate), the refresh token is asked
  // first and is the answer that counts, the access token follows, and a token's odd characters are escaped
  #[tokio::test]
  async fn the_twitch_revoke_asks_with_twitchs_own_app_id_ends_both_tokens_and_says_if_it_worked() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    let mut g = held();
    g.refresh = "refresh+token/aa=".into();
    let (base, seen) = script(vec![("200 OK", APP), ("200 OK", ""), ("200 OK", "")]).await;
    assert!(revoke_twitch_at(&c, &base, &g).await);
    let seen = seen.await.unwrap();
    assert!(seen[0].starts_with("GET /validate "), "{}", seen[0]);
    assert!(seen[0].to_lowercase().contains("authorization: oauth access-token-aa"));
    let body = |i: usize| seen[i].split("\r\n\r\n").nth(1).unwrap().to_owned();
    assert!(seen[1].starts_with("POST /revoke "), "{}", seen[1]);
    assert_eq!(body(1), "client_id=appidfromtwitch1&token=refresh%2Btoken%2Faa%3D");
    assert_eq!(body(2), "client_id=appidfromtwitch1&token=access-token-aa");
    // an expired token is turned away at validate: the built-in id still lets the revoke go out
    let (base, seen) = script(vec![("401 Unauthorized", "{}"), ("200 OK", ""), ("200 OK", "")]).await;
    assert!(revoke_twitch_at(&c, &base, &held()).await);
    assert!(seen.await.unwrap()[1].contains(&format!("client_id={TWITCH_APP}&")));
    // a token that has no refresh token: the access token alone
    let mut g = held();
    g.refresh = String::new();
    let (base, seen) = script(vec![("200 OK", APP), ("200 OK", "")]).await;
    assert!(revoke_twitch_at(&c, &base, &g).await);
    assert_eq!(seen.await.unwrap().len(), 2);
  }

  // signing out of kick goes through heatsync, one call with the refresh token; kick itself is never called, and
  // anything but a yes is false so the person is told it was only removed here
  #[tokio::test]
  async fn the_kick_revoke_is_one_call_to_heatsync_and_says_if_it_worked() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    assert_eq!(Ends::default().kick, crate::net::ORIGIN);
    assert!(!include_str!("grant.rs").contains(concat!("id.kick", ".com/oauth")), "no address of kick's to call");
    let mut g = held();
    g.refresh = "refresh+token/aa=".into();
    let (base, req) = serve("200 OK", r#"{"revoked":true}"#).await;
    assert!(revoke_kick_at(&c, &base, &g).await);
    let sent = req.await.unwrap();
    assert!(sent.starts_with("POST /api/cli/platform/revoke HTTP/1.1"), "{sent}");
    let low = sent.to_lowercase();
    assert!(low.contains("content-type: application/json") && !low.contains("\r\norigin:"), "{sent}");
    let body: Value = serde_json::from_str(sent.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body, json!({ "platform": "kick", "token": "refresh+token/aa=", "token_type_hint": "refresh_token" }));
    // no refresh token: the access token, said as one
    g.refresh = String::new();
    let (base, req) = serve("200 OK", r#"{"revoked":true}"#).await;
    assert!(revoke_kick_at(&c, &base, &g).await);
    let sent = req.await.unwrap();
    assert!(sent.contains(r#""token":"access-token-aa""#) && sent.contains(r#""token_type_hint":"access_token""#));
    for status in ["400 Bad Request", "404 Not Found", "429 Too Many Requests", "502 Bad Gateway", "503 Unavailable"] {
      let (base, _) = serve(status, r#"{"error_code":"upstream"}"#).await;
      assert!(!revoke_kick_at(&c, &base, &held()).await, "{status}");
    }
    assert!(!revoke_kick_at(&c, "http://127.0.0.1:1", &held()).await);
    assert!(!revoke(&c, Platform::Youtube, &held(), &Ends::default()).await, "youtube has no sign-in to end");
  }

  #[tokio::test]
  async fn a_twitch_revoke_that_did_not_work_is_false_not_ignored() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    // twitch refusing the refresh token's revoke: not ended, even though the access token's went through
    let (base, _) =
      script(vec![("200 OK", APP), ("400 Bad Request", r#"{"message":"Invalid token"}"#), ("200 OK", "")]).await;
    assert!(!revoke_twitch_at(&c, &base, &held()).await);
    // a 5xx
    let (base, _) =
      script(vec![("200 OK", APP), ("503 Service Unavailable", ""), ("503 Service Unavailable", "")]).await;
    assert!(!revoke_twitch_at(&c, &base, &held()).await);
    // nothing to ask: twitch could not be reached at all
    assert!(!revoke_twitch_at(&c, "http://127.0.0.1:1", &held()).await);
    // an answer that is not an app id is not trusted into the body
    assert!(app_id_ok("sg83a8lhh4pqoas0u9runkijxmz2ds") && !app_id_ok("a&b=c") && !app_id_ok(""));
  }

  // a one-shot local heatsync: the origin, and what the one request said
  async fn serve(status: &str, body: &str) -> (String, tokio::task::JoinHandle<String>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let reply = format!(
      "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
      body.len()
    );
    let task = tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = vec![0u8; 4096];
      let n = s.read(&mut buf).await.unwrap();
      let _ = s.write_all(reply.as_bytes()).await;
      String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    (origin, task)
  }

  // a redirect on the refresh is an error, never a second send of the refresh token to wherever it points
  #[tokio::test]
  async fn a_refresh_that_is_redirected_is_a_failure_and_the_token_goes_nowhere_else() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let b = http::trap::Bounce::new().await;
    let c = http::sealed_builder().build().unwrap();
    let got = renew(&c, &b.origin, Platform::Kick, &held()).await;
    assert!(matches!(got, Renewed::Failed(_)), "{got:?}");
    assert!(!b.was_followed().await, "the refresh token must not follow a redirect");
  }

  #[tokio::test]
  async fn a_refresh_asks_the_server_with_the_platform_and_the_refresh_token() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    let body =
      r#"{"access_token":"newaccess1234","refresh_token":"newrefresh1234","expires_at":"2026-12-11T23:00:00Z"}"#;
    let (origin, req) = serve("200 OK", body).await;
    let got = renew(&c, &origin, Platform::Twitch, &held()).await;
    assert!(matches!(got, Renewed::Ok(ref g) if g.access == "newaccess1234"), "{got:?}");
    let sent = req.await.unwrap();
    assert!(sent.starts_with("POST /api/cli/platform/refresh "), "{sent}");
    assert!(
      sent.contains(r#""platform":"twitch""#) && sent.contains(r#""refresh_token":"refresh-token-aa""#),
      "{sent}"
    );
    let (origin, _) = serve("401 Unauthorized", r#"{"error_code":"refresh_refused"}"#).await;
    assert_eq!(renew(&c, &origin, Platform::Kick, &held()).await, Renewed::Refused);
  }

  #[test]
  fn the_one_login_is_twenty_permissions_and_an_older_sign_in_lacks_some() {
    let all = twitch_union();
    assert_eq!(all.len(), 20);
    assert_eq!(all.iter().collect::<std::collections::BTreeSet<_>>().len(), 20, "no word twice");
    let held: Vec<String> = all.iter().map(|s| s.to_string()).collect();
    assert!(!lacks_union(&held));
    assert!(lacks_union(&held[1..]));
    assert!(lacks_union(&["chat:read".to_string(), "chat:edit".to_string()]));
  }
}
