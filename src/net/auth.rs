// heatsync login for the app: rfc 8252 loopback + pkce (server side: heatsync lib/native-auth.ts).
// the browser does the twitch oauth; the app only ever sees a one-time code on 127.0.0.1, and that
// code is worthless without the verifier that never leaves this process
use crate::i18n::t;
use crate::model::ident;
use std::time::Duration;

use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::{sleep, timeout};

use super::grant::{self, Grant};
use super::{ORIGIN, http};
use crate::model::message::Platform;

const WAIT: Duration = Duration::from_secs(300);
const MAX_REQUEST: usize = 8 << 10;
// any heatsync auth reply (session check, ticket, token): a small json object
const MAX_REPLY: usize = 64 << 10;

fn b64url(b: &[u8]) -> String {
  const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
  for c in b.chunks(3) {
    let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
    for i in 0..=c.len() {
      s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
    }
  }
  s
}

fn random(n: usize) -> Result<Vec<u8>, String> {
  let mut b = vec![0u8; n];
  SystemRandom::new().fill(&mut b).map_err(|_| t("net1.auth.no_random").to_string())?;
  Ok(b)
}

pub struct Pkce {
  pub verifier: String,
  pub challenge: String,
  pub state: String,
}

pub fn pkce() -> Result<Pkce, String> {
  let verifier = b64url(&random(32)?);
  let challenge = b64url(digest(&SHA256, verifier.as_bytes()).as_ref());
  Ok(Pkce { verifier, challenge, state: b64url(&random(18)?) })
}

// `GET /cb?code=..&state=.. HTTP/1.1` → (code, state)
fn callback(req: &str) -> Option<(String, String)> {
  let target = req.lines().next()?.strip_prefix("GET ")?.split(' ').next()?;
  let query = target.strip_prefix("/cb?")?;
  let (mut code, mut state) = (None, None);
  for kv in query.split('&') {
    match kv.split_once('=') {
      Some(("code", v)) => code = Some(v.to_string()),
      Some(("state", v)) => state = Some(v.to_string()),
      _ => {}
    }
  }
  Some((code?, state?))
}

fn page(body: &str) -> String {
  let html = format!(
    "<!doctype html><meta charset=utf-8><title>heatsync</title>\
     <body style=\"background:#000;color:#fff;font:15px monospace;padding:2em\">{body}</body>"
  );
  format!(
    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n{html}",
    html.len()
  )
}

// which platform's sign-in the browser opens. every one ends in the same heatsync session
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
  Twitch,
  Kick,
  Youtube,
}

impl Provider {
  pub fn name(self) -> &'static str {
    match self {
      Provider::Twitch => "twitch",
      Provider::Kick => "kick",
      Provider::Youtube => "youtube",
    }
  }

  // the platform a send-only sign-in is for (youtube has none)
  pub fn platform(self) -> Option<Platform> {
    match self {
      Provider::Twitch => Some(Platform::Twitch),
      Provider::Kick => Some(Platform::Kick),
      Provider::Youtube => None,
    }
  }

  // the server's login route. twitch has permission packs and youtube has `post` (`scopes`); kick takes none
  fn path(self) -> &'static str {
    match self {
      Provider::Twitch => "/api/auth/login",
      Provider::Kick => "/api/auth/kick/login",
      Provider::Youtube => "/api/auth/youtube/login",
    }
  }
}

// the browser address for one login. `pack` rides on twitch, and on youtube only as `post` (a fixed word, never user text)
// `link` is a one-shot ticket (see `link_ticket`): with it the browser attaches this platform to the
// account we're signed in as, instead of signing in as the platform's own account
fn login_url(provider: Provider, port: u16, p: &Pkce, pack: &str, link: Option<&str>) -> String {
  let mut url = format!("{ORIGIN}{}?native={port}&cc={}&ns={}", provider.path(), p.challenge, p.state);
  if let Some(t) = link {
    url.push_str("&nl=");
    url.push_str(t);
  }
  // twitch has permission packs; youtube has one opt-in word, `post` (send chat), never asked at sign-in
  if provider == Provider::Twitch || (provider == Provider::Youtube && pack == "post") {
    url.push_str("&scopes=");
    url.push_str(pack);
  }
  url
}

// trades the signed-in session for a one-time ticket that lets a browser flow link onto this account
async fn link_ticket(http: &reqwest::Client, token: &str) -> Result<String, String> {
  let r = http
    .post(format!("{ORIGIN}/api/auth/native-link"))
    .bearer_auth(token)
    .send()
    .await
    .map_err(|e| http::offline("heatsync", e))?;
  let ok = r.status().is_success();
  let expired = is_expired(r.status().as_u16());
  let v = body(r).await.unwrap_or(Value::Null);
  match v.get("ticket").and_then(Value::as_str) {
    Some(t) if ok && t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()) => Ok(t.to_string()),
    _ if expired => Err(t("net1.logged_out_again").to_string()),
    _ => Err(words(&v, t("net1.auth.link_failed"))),
  }
}

// opens the browser and waits (≤5 min) for the loopback; returns the heatsync session token.
// `link_as` = the current session token: the platform is then linked onto that account and the
// returned token is the same account's, refreshed
pub async fn login(
  http: &reqwest::Client,
  provider: Provider,
  pack: &str,
  link_as: Option<&str>,
) -> Result<String, String> {
  let ticket = match link_as {
    Some(t) => Some(link_ticket(http, t).await?),
    None => None,
  };
  let p = pkce()?;
  let listener = TcpListener::bind("127.0.0.1:0").await.map_err(no_port)?;
  let port = listener.local_addr().map_err(no_port)?.port();
  let done = if ticket.is_some() { t("net1.auth.linked_page") } else { t("net1.auth.logged_in_page") };
  let url = login_url(provider, port, &p, pack, ticket.as_deref());
  open_browser(&url)?;
  let code = wait_for_callback(listener, &p.state, done, WAIT).await?;
  exchange(http, &code, &p.verifier).await
}

// the browser address of a sign-in that is only to send chat: no heatsync account, no scopes asked here (the
// server asks the platform for what chat needs), and nothing of it kept by heatsync. `follows` (twitch only: kick has
// no follows read) is the person pressing "import my follows": the server asks twitch for that one scope more.
// `mod_too` is the first mod action: `scopes=mod` is the one thing that adds the mod permissions. `whispers`
// (twitch only) is the first whispers open; both held are asked together, `scopes=mod,whispers`
fn device_url(provider: Provider, port: u16, p: &Pkce, follows: bool, mod_too: bool, whispers: bool) -> String {
  let more = if follows && provider == Provider::Twitch { "&follows=1" } else { "" };
  let more_mod = match (mod_too, whispers && provider == Provider::Twitch) {
    (true, true) => "&scopes=mod,whispers",
    (true, false) => "&scopes=mod",
    (false, true) => "&scopes=whispers",
    (false, false) => "",
  };
  format!("{ORIGIN}{}?intent=device&native={port}&cc={}&ns={}{more}{more_mod}", provider.path(), p.challenge, p.state)
}

// the same browser step, and the answer is the platform's own token for this person, for this machine alone
pub async fn device_login(
  http: &reqwest::Client,
  provider: Provider,
  follows: bool,
  mod_too: bool,
  whispers: bool,
) -> Result<Grant, String> {
  let platform = provider.platform().ok_or_else(|| t("net1.grant.youtube").to_string())?;
  let p = pkce()?;
  let listener = TcpListener::bind("127.0.0.1:0").await.map_err(no_port)?;
  let port = listener.local_addr().map_err(no_port)?.port();
  open_browser(&device_url(provider, port, &p, follows, mod_too, whispers))?;
  let code = wait_for_callback(listener, &p.state, t("net1.auth.sent_page"), WAIT).await?;
  device_exchange(http, ORIGIN, platform, &code, &p.verifier).await
}

async fn device_exchange(
  http: &reqwest::Client,
  origin: &str,
  platform: Platform,
  code: &str,
  verifier: &str,
) -> Result<Grant, String> {
  let (ok, v) = exchange_reply(http, origin, code, verifier).await?;
  match grant::parse_grant(platform, &v) {
    Some(g) if ok => Ok(g),
    _ => Err(words(&v, t("net1.auth.login_failed"))),
  }
}

// the loopback: waits (up to `wait`) for the browser to bring the one-time code. anything else that
// knocks (favicon, a port scan, a request carrying another login's state) gets nothing useful and the
// wait goes on: a stranger on localhost can't end the login
async fn wait_for_callback(listener: TcpListener, state: &str, done: &str, wait: Duration) -> Result<String, String> {
  timeout(wait, async {
    loop {
      let Ok((mut sock, _)) = listener.accept().await else {
        sleep(Duration::from_millis(50)).await;
        continue;
      };
      let mut buf = vec![0u8; MAX_REQUEST];
      let n = match timeout(Duration::from_secs(5), sock.read(&mut buf)).await {
        Ok(Ok(n)) => n,
        _ => continue,
      };
      let req = String::from_utf8_lossy(&buf[..n]);
      let Some((code, got)) = callback(&req) else { continue };
      if got != state {
        let _ = sock.write_all(page(t("net1.auth.wrong_window")).as_bytes()).await;
        continue;
      }
      let _ = sock.write_all(page(done).as_bytes()).await;
      return code;
    }
  })
  .await
  .map_err(|_| t("net1.auth.timed_out").to_string())
}

// the login needs a local port for the browser to come back to
fn no_port(e: std::io::Error) -> String {
  eprintln!("login loopback: {e}");
  t("net1.auth.no_port").to_string()
}

async fn exchange(http: &reqwest::Client, code: &str, verifier: &str) -> Result<String, String> {
  let (ok, v) = exchange_reply(http, ORIGIN, code, verifier).await?;
  match v.get("token").and_then(Value::as_str) {
    Some(t) if ok && valid_token(t) => Ok(t.to_string()),
    _ => Err(words(&v, t("net1.auth.login_failed"))),
  }
}

// the one-time code traded for what the server keeps behind it: (taken, the answer)
async fn exchange_reply(
  http: &reqwest::Client,
  origin: &str,
  code: &str,
  verifier: &str,
) -> Result<(bool, Value), String> {
  let r = http
    .post(format!("{origin}/api/auth/native-exchange"))
    .header("content-type", "application/json")
    .body(json!({ "code": code, "verifier": verifier }).to_string())
    .send()
    .await
    .map_err(|e| http::offline("heatsync", e))?;
  let ok = r.status().is_success();
  Ok((ok, body(r).await?))
}

// the server's reason in our words, or `plain` when it gave none
fn words(v: &Value, plain: &str) -> String {
  match http::server_words(v.get("error").and_then(Value::as_str).unwrap_or("")) {
    w if w.is_empty() => plain.into(),
    w => w,
  }
}

async fn body(r: reqwest::Response) -> Result<Value, String> {
  http::read_json(r, MAX_REPLY).await.map_err(|e| {
    eprintln!("heatsync reply: {e}");
    t("net1.auth.unreadable").to_string()
  })
}

// a jwt: three base64url segments, bounded
pub fn valid_token(t: &str) -> bool {
  t.len() <= 4096 && t.split('.').count() == 3 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn open_browser(url: &str) -> Result<(), String> {
  crate::util::open::browse(url)
}

pub struct Me {
  pub username: Box<str>,
  // the platform this heatsync account was founded on ("twitch", "kick", "youtube"; "" when unknown)
  pub platform: Box<str>,
  pub twitch: Option<Box<str>>,
  // twitch user id: our own heatsync inventory is the sender set under this id
  pub twitch_id: Option<u64>,
  // every name linked to the account (heatsync, twitch, kick, youtube): all of them ping you
  pub names: Vec<Box<str>>,
  // linked kick / youtube names: a kick-only or youtube-only login has no twitch at all
  pub kick: Option<Box<str>>,
  pub youtube: Option<Box<str>>,
  // twitch permission packs already granted (empty when unknown)
  pub packs: Vec<Box<str>>,
}

impl Me {
  // does this heatsync login read and send twitch whispers itself? (no packs listed = not told: assume so)
  pub fn carries_whispers(&self) -> bool {
    self.twitch_id.is_some() && (self.packs.is_empty() || self.has_pack("whispers"))
  }

  pub fn has_pack(&self, pack: &str) -> bool {
    self.packs.iter().any(|p| &**p == pack)
  }

  // who a chat send on this platform goes out as: the linked platform name, else the account's
  // own name when it was founded there. never the heatsync name of some other platform
  pub fn name_on(&self, p: crate::model::message::Platform) -> Option<&str> {
    use crate::model::message::Platform;
    let linked = match p {
      Platform::Twitch => self.twitch.as_deref(),
      Platform::Kick => self.kick.as_deref(),
      Platform::Youtube => self.youtube.as_deref(),
    };
    linked.or_else(|| (&*self.platform == p.name()).then_some(&*self.username))
  }
}

pub enum Check {
  // who we are, the renewed token if the server slid the session, whether a youtube posting grant is stored
  // (None = the server did not say), and the account id (the key of what this device keeps per account)
  Ok(Me, Option<String>, Option<bool>, Option<Box<str>>),
  // the server says this token is dead: drop it
  Expired,
}

// heatsync saying no to the session token itself: a logout, not a hiccup to retry
fn is_expired(status: u16) -> bool {
  status == 401
}

// who the token is; Some(new token) when the server slid the session forward
pub async fn check(http: &reqwest::Client, token: &str) -> Result<Check, String> {
  check_at(http, ORIGIN, token).await
}

async fn check_at(http: &reqwest::Client, origin: &str, token: &str) -> Result<Check, String> {
  let r = http.get(format!("{origin}/api/auth/check")).bearer_auth(token).send().await.map_err(|e| e.to_string())?;
  if is_expired(r.status().as_u16()) {
    return Ok(Check::Expired);
  }
  if !r.status().is_success() {
    return Err(format!("http {}", r.status().as_u16()));
  }
  let v = body(r).await?;
  if v.get("authenticated").and_then(Value::as_bool) != Some(true) {
    return Ok(Check::Expired);
  }
  let u = v.get("user").ok_or("no user")?;
  let s = |k: &str| u.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(|x| x.chars().take(64).collect());
  let twitch_id = match u.get("twitch_id") {
    Some(Value::Number(n)) => n.as_u64(),
    Some(Value::String(x)) => x.parse().ok(),
    _ => None,
  };
  let names: Vec<Box<str>> =
    ["username", "twitch_username", "kick_username", "youtube_username"].into_iter().filter_map(s).collect();
  // a kick-only or youtube-only account has no twitch fields (null / missing): every one is optional
  let packs = u
    .get("twitch_scope_packs")
    .and_then(Value::as_array)
    .map(|a| a.iter().filter_map(Value::as_str).take(32).map(|p| p.chars().take(32).collect()).collect())
    .unwrap_or_default();
  let me = Me {
    platform: s("platform").unwrap_or_default(),
    username: s("username").or_else(|| names.first().cloned()).unwrap_or_else(|| "?".into()),
    twitch: s("twitch_username"),
    twitch_id,
    names,
    kick: s("kick_username"),
    youtube: s("youtube_username"),
    packs,
  };
  let renewed = v.get("token").and_then(Value::as_str).filter(|t| valid_token(t)).map(Into::into);
  let id = match u.get("id") {
    Some(Value::Number(n)) => Some(n.to_string()),
    Some(Value::String(x)) => Some(x.clone()),
    _ => None,
  };
  let id = id
    .filter(|x| (1..=64).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
  Ok(Check::Ok(me, renewed, u.get("youtube_can_post").and_then(Value::as_bool), id.map(Into::into)))
}

// the user's twitch irc credential, brokered by heatsync (refreshed server-side)
#[derive(Debug, PartialEq)]
pub enum Chat {
  // (oauth token, lowercase login)
  Ready(String, String),
  // this account has no twitch linked (a 404 from heatsync), not a failure
  Unlinked,
  // heatsync no longer knows the session: a logout, same as a dead `check`
  Expired,
}

pub async fn chat_token(http: &reqwest::Client, token: &str) -> Result<Chat, String> {
  chat_token_at(http, ORIGIN, token).await
}

async fn chat_token_at(http: &reqwest::Client, origin: &str, token: &str) -> Result<Chat, String> {
  let r = http
    .get(format!("{origin}/api/auth/twitch/chat-token"))
    .bearer_auth(token)
    .send()
    .await
    .map_err(|e| e.to_string())?;
  let status = r.status().as_u16();
  if status == 404 {
    return Ok(Chat::Unlinked);
  }
  if is_expired(status) {
    return Ok(Chat::Expired);
  }
  let got = parse_chat_token((200..300).contains(&status), &body(r).await?)?;
  Ok(got.map_or(Chat::Unlinked, |(t, u)| Chat::Ready(t, u)))
}

fn parse_chat_token(ok: bool, v: &Value) -> Result<Option<(String, String)>, String> {
  let t =
    v.get("token").and_then(Value::as_str).filter(|t| t.len() <= 200 && t.bytes().all(|b| b.is_ascii_alphanumeric()));
  // heatsync may hand back a mixed-case handle: irc wants lowercase
  let u = v.get("username").and_then(Value::as_str).map(str::to_lowercase).filter(|u| ident::twitch_room(u));
  match (ok, t, u) {
    (true, Some(t), Some(u)) => Ok(Some((t.to_string(), u))),
    _ => Err(
      v.get("error")
        .and_then(Value::as_str)
        .unwrap_or(crate::i18n::t("net1.auth.no_chat_token"))
        .chars()
        .take(100)
        .collect(),
    ),
  }
}

// did heatsync end the session? an already-dead one (401) counts, so does any 2xx. Err = what to tell the user
pub async fn logout(http: &reqwest::Client, token: &str) -> Result<(), String> {
  match http.post(format!("{ORIGIN}/api/auth/logout")).bearer_auth(token).send().await {
    Ok(r) => logout_verdict(r.status().as_u16()),
    Err(e) => {
      eprintln!("logout: {e}");
      Err(t("net1.auth.logout_open").into())
    }
  }
}

fn logout_verdict(status: u16) -> Result<(), String> {
  if (200..300).contains(&status) || status == 401 { Ok(()) } else { Err(t("net1.auth.logout_open").into()) }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::Platform;

  // logging out offline must not look like it worked everywhere
  #[test]
  fn a_logout_heatsync_did_not_hear_is_told() {
    assert!(logout_verdict(200).is_ok() && logout_verdict(204).is_ok());
    assert!(logout_verdict(401).is_ok(), "already gone there");
    for code in [403, 429, 500, 503] {
      let w = logout_verdict(code).unwrap_err();
      assert!(w.contains("logged out here") && !w.contains(char::is_numeric), "{w}");
    }
  }

  #[test]
  fn sends_go_out_as_the_platform_name() {
    let me = Me {
      platform: "youtube".into(),
      username: "mellenpvp".into(),
      twitch: Some("mellen".into()),
      twitch_id: None,
      names: vec![],
      kick: None,
      youtube: None,
      packs: vec![],
    };
    assert_eq!(me.name_on(Platform::Twitch), Some("mellen"));
    assert_eq!(me.name_on(Platform::Youtube), Some("mellenpvp"));
    assert_eq!(me.name_on(Platform::Kick), None);
  }

  #[test]
  fn chat_token_parses_for_any_sign_in() {
    let v = json!({ "token": "abc123", "username": "Mellen" });
    assert_eq!(parse_chat_token(true, &v), Ok(Some(("abc123".into(), "mellen".into()))));
    assert!(parse_chat_token(true, &json!({ "token": "bad token!", "username": "x" })).is_err());
    assert_eq!(
      parse_chat_token(false, &json!({ "error": "twitch token expired" })),
      Err("twitch token expired".into())
    );
  }

  // a one-shot local server: the origin to ask, answering `status` with `body`
  async fn serve(status: &str, body: &str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let reply = format!(
      "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
      body.len()
    );
    tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = [0u8; 1024];
      let _ = s.read(&mut buf).await;
      let _ = s.write_all(reply.as_bytes()).await;
    });
    origin
  }

  #[tokio::test]
  async fn a_401_from_heatsync_is_a_logout_not_a_vague_error() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    let o = serve("401 Unauthorized", r#"{"error":"unauthorized"}"#).await;
    assert!(matches!(check_at(&c, &o, "t").await, Ok(Check::Expired)));
    let o = serve("401 Unauthorized", "").await;
    assert_eq!(chat_token_at(&c, &o, "t").await, Ok(Chat::Expired));
    // a server hiccup is still just an error to retry
    let o = serve("503 Service Unavailable", "{}").await;
    assert!(check_at(&c, &o, "t").await.is_err());
    let o = serve("503 Service Unavailable", r#"{"error":"busy"}"#).await;
    assert_eq!(chat_token_at(&c, &o, "t").await, Err("busy".into()));
    let o = serve("404 Not Found", "{}").await;
    assert_eq!(chat_token_at(&c, &o, "t").await, Ok(Chat::Unlinked));
    let o = serve("200 OK", r#"{"token":"abc123","username":"Mellen"}"#).await;
    assert_eq!(chat_token_at(&c, &o, "t").await, Ok(Chat::Ready("abc123".into(), "mellen".into())));
  }

  #[tokio::test]
  async fn the_check_says_whether_youtube_posting_was_granted() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    let can = |body: &'static str| {
      let c = c.clone();
      async move {
        let o = serve("200 OK", body).await;
        match check_at(&c, &o, "t").await {
          Ok(Check::Ok(_, _, can, _)) => can,
          _ => panic!("not ok"),
        }
      }
    };
    assert_eq!(can(r#"{"authenticated":true,"user":{"username":"a","youtube_can_post":true}}"#).await, Some(true));
    assert_eq!(can(r#"{"authenticated":true,"user":{"username":"a","youtube_can_post":false}}"#).await, Some(false));
    assert_eq!(can(r#"{"authenticated":true,"user":{"username":"a"}}"#).await, None, "an older server says nothing");
  }

  // one request to the loopback; the page it answers with
  async fn knock(port: u16, target: &str) -> String {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await.unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out).await;
    out
  }

  #[tokio::test]
  async fn a_stranger_on_localhost_cannot_end_the_login() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let waiting = tokio::spawn(wait_for_callback(l, "mine", "all done", Duration::from_secs(20)));
    // a hostile or stale request with someone else's state: told no, and the wait carries on
    let page = knock(port, "/cb?code=evil&state=theirs").await;
    assert!(page.contains("doesn't belong to this window"), "{page}");
    knock(port, "/favicon.ico").await;
    knock(port, "/cb?code=nostate").await;
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished(), "still waiting for the real browser");
    // the real one lands and gets the code
    let page = knock(port, "/cb?code=real123&state=mine").await;
    assert!(page.contains("all done"));
    assert_eq!(waiting.await.unwrap(), Ok("real123".to_string()));
  }

  #[tokio::test]
  async fn a_login_nobody_finishes_times_out() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let got = wait_for_callback(l, "mine", "done", Duration::from_millis(30)).await;
    assert_eq!(got, Err(t("net1.auth.timed_out").to_string()));
  }

  #[test]
  fn base64url() {
    assert_eq!(b64url(b""), "");
    assert_eq!(b64url(b"f"), "Zg");
    assert_eq!(b64url(b"fo"), "Zm8");
    assert_eq!(b64url(b"foo"), "Zm9v");
    assert_eq!(b64url(&[0xfb, 0xff]), "-_8");
  }

  #[test]
  fn pkce_shape() {
    let p = pkce().unwrap();
    assert_eq!(p.verifier.len(), 43);
    assert_eq!(p.challenge.len(), 43);
    assert!(p.state.len() >= 16);
    // rfc 7636 appendix b
    let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    assert_eq!(b64url(digest(&SHA256, v.as_bytes()).as_ref()), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
  }

  #[test]
  fn loopback_request() {
    let req = "GET /cb?code=ab12&state=xyz HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
    assert_eq!(callback(req), Some(("ab12".into(), "xyz".into())));
    assert_eq!(callback("GET /favicon.ico HTTP/1.1\r\n"), None);
    assert_eq!(callback("POST /cb?code=a&state=b HTTP/1.1\r\n"), None);
    assert_eq!(callback("GET /cb?code=a HTTP/1.1\r\n"), None);
  }

  #[test]
  fn login_urls() {
    let p = Pkce { verifier: "v".into(), challenge: "c".into(), state: "s".into() };
    assert_eq!(
      login_url(Provider::Twitch, 5, &p, "whispers", None),
      "https://heatsync.org/api/auth/login?native=5&cc=c&ns=s&scopes=whispers"
    );
    assert_eq!(
      login_url(Provider::Kick, 5, &p, "base", None),
      "https://heatsync.org/api/auth/kick/login?native=5&cc=c&ns=s"
    );
    assert_eq!(
      login_url(Provider::Youtube, 5, &p, "whispers", None),
      "https://heatsync.org/api/auth/youtube/login?native=5&cc=c&ns=s"
    );
    // posting is asked only when the user chose it, never on a plain sign-in or link
    assert_eq!(
      login_url(Provider::Youtube, 5, &p, "base", None),
      "https://heatsync.org/api/auth/youtube/login?native=5&cc=c&ns=s"
    );
    assert_eq!(
      login_url(Provider::Youtube, 5, &p, "post", Some("ab12")),
      "https://heatsync.org/api/auth/youtube/login?native=5&cc=c&ns=s&nl=ab12&scopes=post"
    );
    assert_eq!(
      login_url(Provider::Kick, 5, &p, "post", None),
      "https://heatsync.org/api/auth/kick/login?native=5&cc=c&ns=s"
    );
  }

  #[test]
  fn link_url_carries_the_ticket() {
    let p = Pkce { verifier: "v".into(), challenge: "c".into(), state: "s".into() };
    assert_eq!(
      login_url(Provider::Kick, 5, &p, "base", Some("ab12")),
      "https://heatsync.org/api/auth/kick/login?native=5&cc=c&ns=s&nl=ab12"
    );
    assert!(login_url(Provider::Twitch, 5, &p, "base", Some("ab12")).ends_with("&nl=ab12&scopes=base"));
  }

  #[test]
  fn a_send_only_sign_in_is_asked_for_by_intent_and_never_with_scopes() {
    let p = Pkce { verifier: "v".into(), challenge: "c".into(), state: "s".into() };
    assert_eq!(
      device_url(Provider::Twitch, 5, &p, false, false, false),
      "https://heatsync.org/api/auth/login?intent=device&native=5&cc=c&ns=s"
    );
    assert_eq!(
      device_url(Provider::Kick, 5, &p, false, false, false),
      "https://heatsync.org/api/auth/kick/login?intent=device&native=5&cc=c&ns=s"
    );
    // the mod permissions are one flag, asked for only by the first mod action that needs them
    assert_eq!(
      device_url(Provider::Twitch, 5, &p, false, true, false),
      "https://heatsync.org/api/auth/login?intent=device&native=5&cc=c&ns=s&scopes=mod"
    );
    assert!(device_url(Provider::Kick, 5, &p, false, true, false).ends_with("&scopes=mod"));
    // whispers: alone, with mod kept, and never on kick
    assert!(device_url(Provider::Twitch, 5, &p, false, false, true).ends_with("&scopes=whispers"));
    assert!(device_url(Provider::Twitch, 5, &p, false, true, true).ends_with("&scopes=mod,whispers"));
    assert!(!device_url(Provider::Kick, 5, &p, false, false, true).contains("scopes"));
    assert_eq!(Provider::Youtube.platform(), None, "youtube sends only with a heatsync login");
  }

  // "import my follows" is the one place the follows read is asked, and it is exactly one word more, on twitch only
  #[test]
  fn the_follows_import_asks_one_more_scope_on_twitch_and_never_on_kick() {
    let p = Pkce { verifier: "v".into(), challenge: "c".into(), state: "s".into() };
    assert_eq!(
      device_url(Provider::Twitch, 5, &p, true, false, false),
      "https://heatsync.org/api/auth/login?intent=device&native=5&cc=c&ns=s&follows=1"
    );
    assert_eq!(
      device_url(Provider::Kick, 5, &p, true, false, false),
      "https://heatsync.org/api/auth/kick/login?intent=device&native=5&cc=c&ns=s",
      "kick has no follows read: the server would refuse the word"
    );
  }

  #[tokio::test]
  async fn a_device_code_comes_back_as_the_platforms_own_token_or_a_plain_reason() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    let grant = r#"{"grant":{"platform":"kick","access_token":"access-token-aa","refresh_token":"refresh-token-aa","expires_at":"2026-12-11T20:00:00Z","login":"mellen","user_id":7}}"#;
    let o = serve("200 OK", grant).await;
    let g = device_exchange(&c, &o, Platform::Kick, "code", "verifier").await.unwrap();
    assert_eq!((g.login.as_str(), g.user_id.as_str()), ("mellen", "7"));
    // the other platform's grant, a plain session token, or a refusal: no grant, and never a raw body
    let o = serve("200 OK", grant).await;
    assert!(device_exchange(&c, &o, Platform::Twitch, "code", "verifier").await.is_err());
    let o = serve("200 OK", r#"{"token":"a.b.c"}"#).await;
    assert!(device_exchange(&c, &o, Platform::Twitch, "code", "verifier").await.is_err());
    let o = serve("400 Bad Request", r#"{"error":"invalid_code"}"#).await;
    let why = device_exchange(&c, &o, Platform::Twitch, "code", "verifier").await.unwrap_err();
    assert!(!why.contains('{'), "{why}");
  }

  // the one-time code and the verifier leave once, to heatsync: a redirect is an error, not a second send
  #[tokio::test]
  async fn a_code_exchange_that_is_redirected_fails_and_sends_nothing_on() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let b = http::trap::Bounce::new().await;
    let c = http::sealed_builder().build().unwrap();
    assert!(device_exchange(&c, &b.origin, Platform::Kick, "code", "verifier").await.is_err());
    assert!(!exchange_reply(&c, &b.origin, "code", "verifier").await.is_ok_and(|(ok, _)| ok), "a 307 is no success");
    assert!(!b.was_followed().await, "the code and the verifier must not follow a redirect");
  }

  #[test]
  fn tokens() {
    assert!(valid_token("aaa.bbb.ccc"));
    assert!(!valid_token("aaa.bbb"));
    assert!(!valid_token("a b.c.d"));
  }
}
