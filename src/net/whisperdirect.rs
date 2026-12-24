// twitch whispers with no heatsync account: an eventsub websocket opened with the sign-in kept on this machine
// reads them, helix sends them. both go to twitch and nowhere else; a whisper is held in memory only. the session
// task runs this only while no heatsync login carries whispers (session/direct.rs), so none is ever drawn twice
use std::collections::VecDeque;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message as Ws;

use super::device::{Fresh, Keep};
use super::grant::{self, Valid};
use super::{NetEvent, Out, http};
use crate::i18n::{f, t};
use crate::model::ident;
use crate::model::whisper::{self, Fail, Via, Who};
use crate::ui::theme;

const MANAGE: &str = "user:manage:whispers";
const READ: &str = "user:read:whispers";
const TOPIC: &str = "user.whisper.message";
const MAX_FRAME: usize = 64 << 10;
const MAX_REPLY: usize = 64 << 10;
// notification ids remembered, for twitch's redeliveries
const MAX_SEEN: usize = 500;
const CALL: Duration = Duration::from_secs(12);

// what the whispers tab says about this path
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
  // the sign-in lacks the whisper permission: one press asks for it
  NeedsScope,
  // subscribed: whispers arrive from now on (twitch has no history to read)
  Reading,
}

// where the calls go (a seam for tests) and how long each wait is
#[derive(Clone)]
pub struct Ends {
  pub ws: String,
  pub helix: String,
  pub id: String,
  // for twitch's first frame
  pub welcome: Duration,
  // added to the keepalive twitch names before the socket counts as lost
  pub grace: Duration,
  // the first wait after a failure; it doubles up to 64 of these
  pub retry: Duration,
}

impl Default for Ends {
  fn default() -> Ends {
    Ends {
      ws: "wss://eventsub.wss.twitch.tv/ws".into(),
      helix: "https://api.twitch.tv/helix".into(),
      id: "https://id.twitch.tv/oauth2".into(),
      welcome: Duration::from_secs(10),
      grace: Duration::from_secs(5),
      retry: Duration::from_secs(1),
    }
  }
}

#[derive(Debug, PartialEq)]
enum Frame {
  Welcome { session: String, keepalive: u64 },
  Keepalive,
  Whisper { id: String, event: Value },
  Reconnect { url: String },
  Revoked,
}

// one frame off the socket; anything that is not exactly one of these is nothing
fn frame(text: &str) -> Option<Frame> {
  let v: Value = serde_json::from_str(text).ok()?;
  let s = |p: &str| v.pointer(p).and_then(Value::as_str);
  Some(match s("/metadata/message_type")? {
    "session_welcome" => {
      let session = s("/payload/session/id")?;
      let ok = (1..=256).contains(&session.len())
        && session.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=.".contains(&b));
      let keepalive = v.pointer("/payload/session/keepalive_timeout_seconds").and_then(Value::as_u64).unwrap_or(10);
      Frame::Welcome { session: ok.then(|| session.to_owned())?, keepalive: keepalive.clamp(1, 600) }
    }
    "session_keepalive" => Frame::Keepalive,
    "session_reconnect" => Frame::Reconnect { url: s("/payload/session/reconnect_url")?.to_owned() },
    "revocation" => Frame::Revoked,
    "notification" if s("/payload/subscription/type") == Some(TOPIC) => {
      let id = s("/metadata/message_id").filter(|i| (1..=128).contains(&i.len()))?.to_owned();
      Frame::Whisper { id, event: v.pointer("/payload/event")?.clone() }
    }
    _ => return None,
  })
}

// a notification's event as a whispers row: only one addressed to us, from someone else with a twitch name.
// the same cleaning and bounds as a row heatsync pushes
fn row(event: &Value, me: &str) -> Option<whisper::Whisper> {
  let s = |k: &str| event.get(k).and_then(Value::as_str);
  if s("to_user_id")? != me || s("from_user_id")? == me {
    return None;
  }
  let w = whisper::parse(
    &json!({
      "from_twitch_id": s("from_user_id")?,
      "from_twitch_login": s("from_user_login")?,
      "from_twitch_display": s("from_user_name"),
      "content": event.pointer("/whisper/text")?,
      "external_message_id": s("whisper_id"),
    }),
    0,
    None,
  )?;
  ident::twitch_room(&w.who.login).then_some(w)
}

// the address twitch names for a move is followed only to twitch (or to where we already were)
fn may_follow(url: &str, from: &str) -> bool {
  let (Ok(u), Ok(f)) = (reqwest::Url::parse(url), reqwest::Url::parse(from)) else { return false };
  u.scheme() == f.scheme()
    && u.host_str().is_some_and(|h| h.ends_with(".twitch.tv") || (f.host_str() == Some(h) && u.port() == f.port()))
}

enum End {
  // nothing more to do on this sign-in
  Stop,
  // why, and whether it had been reading (the wait starts over)
  Retry(String, bool),
}

// reads until the permission is missing or taken back, or the sign-in is gone; everything else is tried again
pub async fn read(http: reqwest::Client, ends: Ends, keep: Keep, out: Out) {
  let mut seen = VecDeque::new();
  let mut fails = 0u32;
  loop {
    match once(&http, &ends, &keep, &out, &mut seen).await {
      End::Stop => return,
      End::Retry(why, was_reading) => {
        fails = if was_reading { 1 } else { fails.saturating_add(1) };
        eprintln!("whispers: {why}");
        // the third miss in a row is worth a line; a blip is not
        if fails == 3 {
          out.status(f("net1.whisper.no_read", &[("why", &why)]));
        }
        sleep(ends.retry * (1 << fails.min(6))).await;
      }
    }
  }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

// the next frame we know, pings and junk passed over. None = closed, broken, or silent past `wait`
async fn next(ws: &mut Socket, wait: Duration) -> Option<Frame> {
  let until = tokio::time::Instant::now() + wait;
  loop {
    match tokio::time::timeout_at(until, ws.next()).await {
      Ok(Some(Ok(Ws::Text(text)))) => match frame(&text) {
        Some(f) => return Some(f),
        None => continue,
      },
      Ok(Some(Ok(Ws::Close(_)))) | Ok(Some(Err(_))) | Ok(None) | Err(_) => return None,
      Ok(Some(Ok(_))) => continue,
    }
  }
}

// a socket with its welcome in hand: (socket, session id, how long silence may last)
async fn open(url: &str, ends: &Ends) -> Option<(Socket, String, Duration)> {
  let (mut ws, _) = timeout(ends.welcome, http::ws_connect(url, MAX_FRAME)).await.ok()?.ok()?;
  match next(&mut ws, ends.welcome).await? {
    Frame::Welcome { session, keepalive } => Some((ws, session, Duration::from_secs(keepalive) + ends.grace)),
    _ => None,
  }
}

fn deliver(f: Frame, me: &str, seen: &mut VecDeque<String>, out: &Out) {
  let Frame::Whisper { id, event } = f else { return };
  if seen.contains(&id) {
    return;
  }
  if seen.len() >= MAX_SEEN {
    seen.pop_front();
  }
  seen.push_back(id);
  if let Some(w) = row(&event, me) {
    out.send(NetEvent::Whispers { items: vec![w], live: true, epoch: None });
  }
}

fn lost_permission(out: &Out) -> End {
  out.status(t("net1.whisper.revoked"));
  out.send(NetEvent::WhisperDirect(Some(State::NeedsScope)));
  End::Stop
}

// a token twitch vouches for, with what it may do
struct Signed {
  token: String,
  user_id: String,
  app: String,
  scopes: Vec<String>,
}

// one renewal if twitch calls the held token dead
async fn signed(http: &reqwest::Client, ends: &Ends, keep: &Keep) -> Result<Signed, Option<String>> {
  let mut refused: Option<String> = None;
  for _ in 0..2 {
    let g = match keep.fresh(refused.as_deref()).await {
      Fresh::Token(g) => g,
      Fresh::None | Fresh::Gone => return Err(None),
      Fresh::Offline(why) => return Err(Some(why)),
    };
    match grant::twitch_known_at(http, &ends.id, &g.access).await {
      Ok(k) => return Ok(Signed { token: g.access, user_id: g.user_id, app: k.app, scopes: k.scopes }),
      Err(Valid::No) => refused = Some(g.access),
      Err(_) => break,
    }
  }
  Err(Some(t("net1.whisper.no_answer").into()))
}

async fn once(http: &reqwest::Client, ends: &Ends, keep: &Keep, out: &Out, seen: &mut VecDeque<String>) -> End {
  let me = match signed(http, ends, keep).await {
    Ok(s) => s,
    Err(None) => return End::Stop,
    Err(Some(why)) => return End::Retry(why, false),
  };
  if !me.scopes.iter().any(|s| s == MANAGE || s == READ) {
    out.send(NetEvent::WhisperDirect(Some(State::NeedsScope)));
    return End::Stop;
  }
  let offline = || t("net1.whisper.no_answer").to_owned();
  let Some((mut ws, session, mut silence)) = open(&ends.ws, ends).await else { return End::Retry(offline(), false) };
  let body = json!({ "type": TOPIC, "version": "1", "condition": { "user_id": me.user_id },
    "transport": { "method": "websocket", "session_id": session } });
  let sent = http
    .post(format!("{}/eventsub/subscriptions", ends.helix))
    .bearer_auth(&me.token)
    .header("client-id", &me.app)
    .header("content-type", "application/json")
    .timeout(CALL)
    .body(body.to_string())
    .send()
    .await;
  match sent.map(|r| r.status().as_u16()) {
    // 409 = this session already has it
    Ok(202 | 409) => {}
    Ok(401 | 403) => return lost_permission(out),
    Ok(code) => return End::Retry(http::plain_status(code), false),
    Err(e) => return End::Retry(http::offline("twitch", e), false),
  }
  out.send(NetEvent::WhisperDirect(Some(State::Reading)));
  let mut url = ends.ws.clone();
  loop {
    match next(&mut ws, silence).await {
      None => return End::Retry(offline(), true),
      Some(Frame::Revoked) => return lost_permission(out),
      Some(Frame::Reconnect { url: to }) => {
        if !may_follow(&to, &url) {
          return End::Retry(offline(), true);
        }
        let Some((new, _, wait)) = open(&to, ends).await else { return End::Retry(offline(), true) };
        // what the old socket still holds, then it is closed by being dropped
        while let Some(f) = next(&mut ws, Duration::from_millis(200)).await {
          deliver(f, &me.user_id, seen, out);
        }
        (ws, silence, url) = (new, wait, to);
      }
      Some(f) => deliver(f, &me.user_id, seen, out),
    }
  }
}

fn not_found(login: &str) -> Fail {
  Fail::Other(f("net1.social.user_not_found", &[("login", login)]).into())
}

// helix's refusals in plain words
fn refusal(code: u16, v: &Value, login: &str) -> Fail {
  let said = v.get("message").and_then(Value::as_str).unwrap_or("").to_lowercase();
  Fail::Other(match code {
    400 => t("net1.whisper.bad").into(),
    401 if said.contains("scope") => return Fail::Scope,
    401 => t("net1.whisper.phone").into(),
    403 => t("net1.whisper.refused").into(),
    404 => return not_found(login),
    429 => t("net1.whisper.limit").into(),
    _ => http::plain_status(code).into(),
  })
}

async fn answer(req: reqwest::RequestBuilder) -> Result<(u16, Value), Fail> {
  let r = req.timeout(CALL).send().await.map_err(|e| Fail::Other(http::offline("twitch", e).into()))?;
  let code = r.status().as_u16();
  Ok((code, http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null)))
}

// one whisper, straight to twitch. `id` is theirs when a row already named it
pub async fn send(
  http: &reqwest::Client,
  ends: &Ends,
  keep: &Keep,
  login: &str,
  id: Option<Box<str>>,
  text: &str,
) -> Result<Who, Fail> {
  let me = signed(http, ends, keep).await.map_err(|why| {
    Fail::Other(why.unwrap_or_else(|| super::device::dropped(crate::model::message::Platform::Twitch)).into())
  })?;
  if !me.scopes.iter().any(|s| s == MANAGE) {
    return Err(Fail::Scope);
  }
  let login = login.to_lowercase();
  if !ident::twitch_room(&login) {
    return Err(not_found(&login));
  }
  let with = |r: reqwest::RequestBuilder| r.bearer_auth(&me.token).header("client-id", &me.app);
  let digits = |i: &str| (1..=20).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_digit());
  let (id, name): (Box<str>, Box<str>) = match id.filter(|i| digits(i)) {
    Some(id) => (id, login.as_str().into()),
    None => {
      let url = format!("{}/users?login={login}", ends.helix);
      let (code, v) = answer(with(http.get(url))).await?;
      if code != 200 {
        return Err(refusal(code, &v, &login));
      }
      let found = v.pointer("/data/0/id").and_then(Value::as_str).filter(|i| digits(i));
      let Some(id) = found else { return Err(not_found(&login)) };
      let shown = v.pointer("/data/0/display_name").and_then(Value::as_str).unwrap_or(&login);
      (id.into(), crate::util::blank(shown).take(100).collect::<String>().into())
    }
  };
  let url = format!("{}/whispers?from_user_id={}&to_user_id={id}", ends.helix, me.user_id);
  let req =
    with(http.post(url)).header("content-type", "application/json").body(json!({ "message": text }).to_string());
  let (code, v) = answer(req).await?;
  if code != 204 {
    return Err(refusal(code, &v, &login));
  }
  Ok(Who { via: Via::Twitch, id, login: login.into(), name, color: theme::fg() })
}

#[cfg(test)]
mod tests;
