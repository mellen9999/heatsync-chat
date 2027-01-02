// heatsync's anonymous websocket: kick + youtube chat relay, stream/pin/moment events.
// hardening per docs/contract.md: backoff reset only after a stable session, idle watchdog,
// server:shutdown spread without a backoff charge, kick `_seq` resume, yt re-subscribe on reconnect
use crate::i18n::t;
use crate::model::ident;
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{Instant, interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message as Ws;

mod more;
mod ownline;
mod pace;
mod seq;
mod tags;
mod ytask;

use super::http::ws_connect;
use super::pulse::{self, Pulse};
use super::{NetEvent, Out, backoff, retrying, session};
use super::{pin, pushed, relay, senders};
use crate::cosmetics::id::PaintId;
use crate::heatsync::valid_name;
use crate::model::livegate::Ask;
use crate::model::message::Platform;
use crate::model::runs::Penalty;
use crate::model::stream_events::{self, Ev, Gate, Kind};

const URL: &str = "wss://heatsync.org/ws?b=1";
// the server answers each heartbeat with a pong, so a live socket is never quiet for long (pulse.rs says how
// long a silent one lives); the server takes one heartbeat per 15s
const HEARTBEAT: Duration = Duration::from_secs(15);
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(30);
const STABLE: Duration = Duration::from_secs(30);
// a `batch` of 256 chat lines or a kick backfill is the biggest legit frame
const MAX_FRAME: usize = 2 << 20;
const MAX_BATCH: usize = 256;
pub const MAX_ROOMS: usize = 50;
// the notices one join's `kick-notices-backfill` is read for (the server keeps 100 a room)
const NOTICES_MAX: usize = 100;

pub enum Cmd {
  Join(Platform, Box<str>),
  Leave(Platform, Box<str>),
  YtSub(Box<str>),
  YtUnsub(Box<str>),
  // sign the socket in with the heatsync session (None = signed out)
  Auth(Option<String>),
  // settings you changed, for the account (the patch is only keys model::sync wrote)
  UiSync(Value),
  // your channel tabs, for the account (the list model::tabsync built)
  TabSync(Vec<Value>),
  // ask the account for its tab list again (answered with `multichat:config`, nothing when none is saved)
  TabPull,
  // the feed thread on screen (its root post id), whose live reactions and votes come here; None = none.
  // one room at a time: naming another leaves the last (the ext's feed_thread)
  Thread(Option<Box<str>>),
  // a feed room (`new`, or `ulog:<platform>:<login>`) joined (true) or left (false): the posts and archive lines
  // that arrive live while a view that wants them is on screen. kept across reconnects
  Feed(Box<str>, bool),
  // the emotes a line you just sent names that you picked on purpose (Tab, the picker), so the room draws
  // them from your word while they join your inventory (`emotes:used`). rule 7: a send never waits on that
  Used(Platform, Box<str>, Vec<Vouch>),
  // a line you just sent, told once (not per room) as heatsync.org does: `[H]` on its echo for your other
  // devices, and your picks stored on the line (`chat:origin_tag`). (room, text, send id, picks)
  Origin(Box<str>, Box<str>, Box<str>, Vec<Vouch>),
  // one leg's line, its picks told to the room before the write (`chat:pending_refs`): (platform, room, the leg's
  // exact text, picks). never held for a socket that is not signed in yet: a stale telling helps nobody
  Pending(Platform, Box<str>, Box<str>, Vec<Vouch>),
  // a `follow:stream:*` frame this device made itself (followrows.rs: a twitch sign-in with no heatsync login reads who
  // is live at twitch): read like the server's own, by the same arm
  Followed(Value),
  // the twitch logins that are yours (every name your sign-ins send as), whose lines said elsewhere the room's copy
  // may have to hand over (ownline.rs)
  Mine(Vec<Box<str>>),
  // the channels of the tab now on screen: their rooms are joined first, on the next socket and among the joins
  // still waiting on this one (the socket sends 12 frames a second, so a long tab list takes a while to join)
  Front(Vec<(Platform, Box<str>)>),
}

// one picked emote: name, image, provider label
#[derive(Clone)]
pub struct Vouch {
  pub name: Box<str>,
  pub url: Box<str>,
  pub provider: &'static str,
}

// the server's own bounds on `emotes:used` (ws-handlers.ts handleEmoteUsed)
const MAX_VOUCH: usize = 50;
const MAX_VOUCH_URL: usize = 500;

fn vouch_frame(p: Platform, ch: &str, v: &[Vouch]) -> Option<Value> {
  let name = |n: &str| (1..=64).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
  let emotes: Vec<Value> = v
    .iter()
    .filter(|e| name(&e.name) && e.url.starts_with("https://") && e.url.len() <= MAX_VOUCH_URL)
    .take(MAX_VOUCH)
    .map(|e| json!({"emoteName": &*e.name, "emoteData": {"url": &*e.url, "provider": e.provider}}))
    .collect();
  (!emotes.is_empty() && ident::relay_key(ch))
    .then(|| json!({"type": "emotes:used", "platform": plat(p), "channel": ch, "emotes": emotes}))
}

fn plat(p: Platform) -> &'static str {
  p.name()
}

// rooms turned away that are remembered (and told): a tab list never gets near this
const MAX_FULL: usize = 128;

#[derive(Default)]
struct State {
  // what a copy of your own line looks like on the wire, one per login of yours (ownline.rs)
  mine: Vec<String>,
  rooms: BTreeSet<(&'static str, Box<str>)>,
  yt: BTreeSet<Box<str>>,
  // the thread room joined (lowercase post id), re-joined on every new socket
  thread: Option<Box<str>>,
  // the other feed rooms joined (more.rs `feed_key`), re-joined on every new socket
  feeds: BTreeSet<Box<str>>,
  // last `_seq` seen per room we are in, so the server can replay what we missed (seq.rs)
  seqs: seq::Seqs,
  yt_status: HashMap<Box<str>, Box<str>>,
  // when each youtube feed that is not live is next asked again (ytask.rs)
  yt_asks: ytask::Asks,
  // the video each youtube feed was answered with (`youtube:status` videoId): what `youtube:unsubscribe` names
  yt_video: HashMap<Box<str>, Box<str>>,
  gate: Gate,
  token: Option<String>,
  // the rooms in the order the tabs asked for them (a hello joins in this order, the tab on screen first)
  order: Vec<(&'static str, Box<str>)>,
  // rooms the server or this app turned away for the 50-room cap, each told to its tab once
  full: BTreeSet<(&'static str, Box<str>)>,
  said_full: Vec<(&'static str, Box<str>)>,
  // the last room a join frame went out for: the server's "max channels reached" names no room, it answers
  // the join just sent
  last_join: Option<(&'static str, Box<str>)>,
  // a socket has run before, so the next one is a comeback
  resumed: bool,
  // signed in on some socket before / on this one: a later socket's sign-in re-reads the account
  authed: bool,
  socket_authed: bool,
  // chat:origin_tag frames waiting for a signed-in socket (tags.rs)
  tags: tags::Tags,
  // youtube feeds this socket re-subscribed after a drop: their replayed backlog fills the gap
  // (lowercase). a first subscribe's replay is the room's history instead
  catching: BTreeSet<Box<str>>,
  // frame types nothing reads, with how many came (more.rs): a missing arm is visible
  unknown: HashMap<Box<str>, u32>,
}

impl State {
  // a room asked for: true when it is new (and now last in line to join)
  fn seat(&mut self, room: (&'static str, Box<str>)) -> bool {
    let new = self.rooms.insert(room.clone());
    if new {
      self.order.push(room);
    }
    new
  }

  fn unseat(&mut self, room: &(&'static str, Box<str>)) -> bool {
    self.order.retain(|r| r != room);
    self.full.remove(room);
    self.rooms.remove(room)
  }

  // a room the cap turned away: its tab hears once (a feed key for youtube, as its frames name it)
  fn refuse(&mut self, p: &'static str, key: Box<str>) {
    if self.full.len() < MAX_FULL && self.full.insert((p, key.clone())) {
      self.said_full.push((p, key));
    }
  }

  // the rooms by seat: the order the tabs asked in, then any left over by name
  fn seated(&self) -> Vec<(&'static str, Box<str>)> {
    let mut out: Vec<_> = self.order.iter().filter(|r| self.rooms.contains(*r)).cloned().collect();
    let rest: Vec<_> = self.rooms.iter().filter(|r| !out.contains(r)).cloned().collect();
    out.extend(rest);
    out
  }

  // the server said "max channels reached" to the join sent last
  fn refused_by_server(&mut self) {
    let Some((p, key)) = self.last_join.clone() else { return };
    let key = if p == "youtube" {
      self.yt.iter().find(|h| *crate::model::hsorigin::room(h) == *key).map_or(key, |h| yt_feed(h))
    } else {
      key
    };
    self.refuse(p, key);
  }
}

// a refused room's tab says so, once (the cap is the server's: heatsync carries 50 rooms a socket)
fn tell_full(st: &mut State, out: &Out) -> bool {
  for (p, key) in std::mem::take(&mut st.said_full) {
    let p = match p {
      "kick" => Platform::Kick,
      "youtube" => Platform::Youtube,
      _ => Platform::Twitch,
    };
    if !out.send(NetEvent::RoomFull(p, key)) {
      return false;
    }
  }
  true
}

enum End {
  // ui gone: stop for good
  Quit,
  Reconnect,
  // server restarting: come back after a random slice of this many ms
  Shutdown(u64),
  // the server closed us with 4001: the token we signed in with is no good
  BadToken,
}

// the close code heatsync gives a socket whose token it turned down (docs/contract.md)
const CLOSE_BAD_TOKEN: u16 = 4001;

// what a close frame means for the socket: 4001 = the token is bad, anything else just reconnects
fn closed(code: Option<u16>) -> End {
  if code == Some(CLOSE_BAD_TOKEN) { End::BadToken } else { End::Reconnect }
}

pub async fn run(
  mut rx: mpsc::UnboundedReceiver<Cmd>,
  pins: mpsc::UnboundedSender<pin::Ask>,
  sess: mpsc::UnboundedSender<session::Cmd>,
  out: Out,
) {
  let mut st = State::default();
  st.gate.start(crate::util::time::now_ms());
  let mut attempts = 0u32;
  // the user was told heatsync can't be reached, so they're told when it's back
  let mut told = false;
  loop {
    let mut wait = None;
    match timeout(HANDSHAKE_LIMIT, ws_connect(URL, MAX_FRAME)).await {
      Ok(Ok((ws, _))) => {
        let started = Instant::now();
        if std::mem::take(&mut told) {
          out.status(t("net1.hs.back"));
        }
        let ended = session(ws, &mut rx, &mut st, &pins, &out).await;
        st.resumed = true;
        // nothing is signed in on the next socket until it says so
        out.send(NetEvent::HsAuth(false));
        match ended {
          End::Quit => return,
          End::Shutdown(spread) => {
            let ms = crate::util::time::now_ms().unsigned_abs() % spread.clamp(1000, 60_000);
            wait = Some(Duration::from_millis(ms));
          }
          End::Reconnect => {}
          // the token is no good: read anonymously until the login check has ruled on it (it signs
          // us in again only if the token stands), and wait out a backoff so a stubborn one can't loop hot
          End::BadToken => {
            st.token = None;
            let _ = sess.send(session::Cmd::HsRejected);
            attempts += 1;
            wait = Some(backoff(attempts));
          }
        }
        if started.elapsed() >= STABLE {
          attempts = 0;
        }
      }
      Ok(Err(e)) => eprintln!("heatsync connect: {e}"),
      Err(_) => eprintln!("heatsync connect: handshake timed out"),
    }
    let wait = wait.unwrap_or_else(|| {
      attempts += 1;
      let wait = backoff(attempts);
      // a drop that connects again at once is not worth a line; trouble connecting is
      if attempts > 1 {
        told = true;
        retrying(&out, t("net1.hs.unreachable"), attempts - 1, wait);
      }
      wait
    });
    let t = sleep(wait);
    tokio::pin!(t);
    loop {
      tokio::select! {
        _ = &mut t => break,
        c = rx.recv() => match c {
          Some(Cmd::Followed(v)) => {
            if followed_frame(&v) && matches!(dispatch(&v, &mut st, &out), Some(End::Quit)) {
              return;
            }
          }
          Some(c) => {
            apply(&mut st, c);
            if !tell_full(&mut st, &out) {
              return;
            }
          }
          None => return,
        },
      }
    }
  }
}

// only the three follow frames are taken from the device's own poll
fn followed_frame(v: &Value) -> bool {
  matches!(
    v.get("type").and_then(Value::as_str),
    Some("follow:stream:online" | "follow:stream:offline" | "follow:stream:update")
  )
}

// update desired state; returns the frames to send if connected
fn apply(st: &mut State, c: Cmd) -> Vec<Value> {
  match c {
    Cmd::Join(p, ch) if ident::relay_key(&ch) => {
      let room = (plat(p), ch.clone());
      if st.rooms.contains(&room) {
        Vec::new()
      } else if st.rooms.len() >= MAX_ROOMS {
        st.refuse(room.0, ch);
        Vec::new()
      } else {
        st.seat(room);
        join(plat(p), &ch)
      }
    }
    Cmd::Leave(p, ch) => {
      st.seqs.forget(&format!("{}/{ch}", plat(p)));
      if !st.unseat(&(plat(p), ch.clone())) {
        return Vec::new();
      }
      let mut out = vec![json!({"type": "channel:leave", "platform": plat(p), "channel": &*ch})];
      if p == Platform::Twitch {
        out.push(json!({"type": "irc:part", "channel": &*ch}));
      }
      out
    }
    Cmd::Auth(t) => {
      st.token = t;
      Vec::new()
    }
    Cmd::UiSync(patch) => vec![json!({"type": "ui-state:sync", "patch": patch})],
    Cmd::TabSync(channels) => vec![json!({"type": "multichat:sync", "channels": channels})],
    Cmd::TabPull => vec![json!({"type": "multichat:pull"})],
    // the server reads it only from a signed-in socket that has joined the room: a send right after the app
    // starts, or a socket just back, holds its vouches until it is (tags.rs), like the tag
    Cmd::Used(p, ch, v) if st.rooms.contains(&(plat(p), ch.clone())) => {
      let Some(f) = vouch_frame(p, &ch, &v) else { return Vec::new() };
      if st.socket_authed {
        vec![f]
      } else {
        st.tags.hold(f, Instant::now());
        Vec::new()
      }
    }
    // the server only reads it from a signed-in socket
    Cmd::Origin(ch, text, sid, v) if st.token.is_some() => {
      let Some(f) = super::origin::frame(&ch, &text, &sid, &v) else { return Vec::new() };
      if st.socket_authed {
        st.tags.sent(&f, Instant::now());
        vec![f]
      } else {
        st.tags.hold(f, Instant::now());
        Vec::new()
      }
    }
    Cmd::Mine(names) => {
      st.mine = ownline::needles(&names);
      Vec::new()
    }
    Cmd::Pending(p, ch, text, v)
      if st.token.is_some() && st.socket_authed && matches!(p, Platform::Twitch | Platform::Kick) =>
    {
      super::origin::pending_frame(p == Platform::Kick, &ch, &text, &v).into_iter().collect()
    }
    Cmd::Thread(id) => {
      let id: Option<Box<str>> = id
        .filter(|i| (1..=8).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(|i| i.to_ascii_lowercase().into());
      if id == st.thread {
        return Vec::new();
      }
      let mut out: Vec<Value> = st.thread.iter().map(|i| feed_room("feed:leave", i)).collect();
      out.extend(id.iter().map(|i| feed_room("feed:join", i)));
      st.thread = id;
      out
    }
    Cmd::Feed(key, on) => more::feed_cmd(st, key, on),
    // `youtube:subscribe` joins no room: chat:origin comes to `youtube/<handle>`, joined like any other room
    Cmd::YtSub(h) if ident::relay_key(&h) => {
      let key = crate::model::hsorigin::room(&h);
      let room = ("youtube", key.clone());
      // a feed with no room to join is no use: its lines come to the room
      if !st.rooms.contains(&room) && st.rooms.len() >= MAX_ROOMS {
        st.refuse("youtube", yt_feed(&h));
        return Vec::new();
      }
      let mut out: Vec<Value> = st.yt.insert(h.clone()).then(|| yt_sub(&h)).into_iter().collect();
      if st.seat(room) {
        out.extend(join("youtube", &key));
      }
      out
    }
    Cmd::Front(legs) => {
      let front: Vec<(&'static str, Box<str>)> = legs
        .into_iter()
        .map(|(p, k)| (plat(p), if p == Platform::Youtube { crate::model::hsorigin::room(&k) } else { k }))
        .filter(|r| st.rooms.contains(r))
        .collect();
      // the front goes first in the order, in the order given; the rest keep theirs
      let mut order = front.clone();
      order.extend(st.seated().into_iter().filter(|r| !front.contains(r)));
      st.order = order;
      Vec::new()
    }
    Cmd::YtUnsub(h) => {
      st.yt.remove(&h);
      let feed = yt_feed(&h);
      st.yt_status.remove(&feed);
      st.yt_asks.forget(&feed);
      let mut out = Vec::new();
      // the server lets go of a video only when told (`youtube:unsubscribe`), and only this feed's video: another
      // feed on the same video keeps it
      if let Some(video) = st.yt_video.remove(&feed)
        && !st.yt_video.values().any(|v| *v == video)
      {
        out.push(json!({"type": "youtube:unsubscribe", "videoId": &*video}));
      }
      // the room: the server's leave takes twitch and kick only, so for now this one is ignored there
      let key = crate::model::hsorigin::room(&h);
      st.seqs.forget(&format!("youtube/{key}"));
      if st.unseat(&("youtube", key.clone())) {
        out.push(json!({"type": "channel:leave", "platform": "youtube", "channel": &*key}));
      }
      out
    }
    _ => Vec::new(),
  }
}

// a room's join. a twitch room also joins heatsync's own copy of its chat (`irc:join`): its lines carry
// the sender's heatsync refs (`hsEmotes`), stamped at fanout, which our own irc copy lacks
fn join(p: &str, ch: &str) -> Vec<Value> {
  let mut out = vec![json!({"type": "channel:join", "platform": p, "channel": ch})];
  if p == "twitch" && ident::twitch_room(ch) {
    out.push(json!({"type": "irc:join", "channel": ch}));
  }
  out
}

// heatsync's copy of a twitch line, read only for its refs: most carry none, and on a busy channel every
// line comes twice now, so those are dropped before parsing (the server writes `type` first)
fn refless(text: &str, mine: &[String]) -> bool {
  text.starts_with(r#"{"type":"irc:message""#) && !text.contains(r#""hsEmotes""#) && !ownline::yours(text, mine)
}

// the youtube feeds a new socket subscribes again after an earlier one ran (lowercase, as frames name them)
fn resubscribed(st: &State) -> BTreeSet<Box<str>> {
  if st.resumed { st.yt.iter().map(|h| h.to_ascii_lowercase().into()).collect() } else { BTreeSet::new() }
}

// HS_TRACE_FOLLOW: what a frame says about the sign-in and about followed channels, never what anyone said
fn follow_line(ty: &str, v: &Value, st: &State) -> Option<String> {
  Some(match ty {
    "authenticated" => {
      let fields =
        v.as_object().map(|o| o.keys().map(String::as_str).collect::<Vec<_>>().join(",")).unwrap_or_default();
      format!("authenticated yes fields={fields}")
    }
    "authentication_failed" => "authenticated no".into(),
    "error" => {
      let m: String = v.get("message").and_then(Value::as_str).unwrap_or("").chars().take(60).collect();
      format!("error {}", m.escape_default())
    }
    "follow:stream:online" | "follow:stream:offline" | "follow:stream:update" => {
      let at =
        |k: &str| v.get(k).and_then(Value::as_str).filter(|s| ident::relay_key(&s.to_ascii_lowercase())).unwrap_or("?");
      let (p, c) = (at("platform"), at("channel"));
      let tabbed = st.rooms.iter().any(|(rp, rc)| *rp == p && rc.eq_ignore_ascii_case(c));
      format!("{ty} {p}/{c} tabbed={tabbed} socket_authed={}", st.socket_authed)
    }
    _ => return None,
  })
}

fn authenticate(token: &String) -> Value {
  json!({"type": "authenticate", "token": token})
}

// the server's room for a thread is `feed:thread:<id>`; a socket joins it with feed `thread:<id>`
fn feed_room(ty: &str, id: &str) -> Value {
  json!({"type": ty, "feed": format!("thread:{id}")})
}

// a handle goes as it is (the relay resolves the bare name) with its lowercase as the frames' channelId. a
// channel id has no bare form: its /channel/ page is the url, and it is the frames' channelId as it is (case
// matters upstream, and frames name it back exactly as sent)
fn yt_sub(key: &str) -> Value {
  if ident::yt_channel_id(key) {
    return json!({"type": "youtube:subscribe", "url": format!("https://www.youtube.com/channel/{key}/live"), "channelId": key});
  }
  json!({"type": "youtube:subscribe", "url": key, "channelId": yt_feed(key)})
}

// the name a youtube feed's frames call it by (`channelId`): a channel id as it is, a handle lowercase
fn yt_feed(key: &str) -> Box<str> {
  if ident::yt_channel_id(key) { key.into() } else { key.to_ascii_lowercase().into() }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn session(
  ws: Socket,
  rx: &mut mpsc::UnboundedReceiver<Cmd>,
  st: &mut State,
  pins: &mpsc::UnboundedSender<pin::Ask>,
  out: &Out,
) -> End {
  let (mut tx, mut read) = ws.split();
  let mut pace = pace::Pace::default();
  for f in hello(st) {
    pace.push(f);
  }
  st.catching = resubscribed(st);
  st.socket_authed = false;
  // an earlier socket's unanswered subscribes are not this one's: the hello asks them again
  st.yt_asks.fresh();
  crate::util::trace::follow(format_args!("socket up token_sent={}", st.token.is_some()));
  // a comeback: pushes missed in the drop are re-read (the app seeds every open room again)
  if st.resumed {
    out.send(NetEvent::HsUp);
  }
  // a pin may have changed while we were away (or before the first connect)
  for (p, c) in &st.rooms {
    if let Some(plat) = room_platform(p) {
      let _ = pins.send((plat, c.clone()));
    }
  }
  let mut pulse = Pulse::new(Instant::now());
  let mut beat = interval(HEARTBEAT);
  beat.tick().await;
  let mut look = interval(pulse::TICK);
  look.tick().await;
  loop {
    // at most one frame, when the last went 80ms ago or more: the sign-in at once, the rest as the line allows
    if send_next(&mut tx, &mut pace, st).await.is_err() {
      return End::Reconnect;
    }
    let next = pace.next_at(Instant::now());
    tokio::select! {
      _ = until(next) => {}
      frame = read.next() => {
        let text = match frame {
          Some(Ok(Ws::Text(t))) => t,
          Some(Ok(Ws::Close(f))) => return closed(f.map(|f| u16::from(f.code))),
          None | Some(Err(_)) => return End::Reconnect,
          Some(Ok(_)) => { pulse.hear(Instant::now()); continue }
        };
        pulse.hear(Instant::now());
        if refless(&text, &st.mine) {
          continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        if v.get("type").and_then(Value::as_str) == Some("batch") {
          let list = v.get("messages").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
          for f in list.iter().take(MAX_BATCH) {
            match dispatch(f, st, out) {
              Some(End::Reconnect) => {}
              Some(e) => return e,
              None => {}
            }
          }
        } else if let Some(e) = dispatch(&v, st, out) {
          return e;
        }
        for f in st.tags.due(st.socket_authed, Instant::now()) {
          pace.push(f);
        }
      }
      c = rx.recv() => {
        let Some(c) = c else { return End::Quit };
        if let Cmd::Auth(t) = c {
          let (changed, was) = (st.token != t, st.token.is_some());
          st.token = t;
          match &st.token {
            Some(t) if changed => pace.push(authenticate(t)),
            // a signed-out socket must not keep receiving someone's whispers: start a fresh one
            None if was => return End::Reconnect,
            _ => {}
          }
          continue;
        }
        if let Cmd::Followed(v) = &c {
          match followed_frame(v).then(|| dispatch(v, st, out)).flatten() {
            Some(End::Reconnect) | None => {}
            Some(e) => return e,
          }
          continue;
        }
        let joined = if let Cmd::Join(p, ch) = &c { Some((*p, ch.clone())) } else { None };
        let front = matches!(c, Cmd::Front(_));
        let frames = apply(st, c);
        if let Some(a) = joined.filter(|_| !frames.is_empty()) {
          let _ = pins.send(a);
        }
        if front {
          pace.promote(&st.order);
        }
        for f in frames {
          pace.push(f);
        }
        if !tell_full(st, out) {
          return End::Quit;
        }
      }
      _ = hold(st.gate.next_due()) => {
        for l in st.gate.due(crate::util::time::now_ms()) {
          if !out.send(NetEvent::Stream(l)) {
            return End::Quit;
          }
        }
      }
      _ = look.tick() => {
        let now = Instant::now();
        if pulse.dead(now) {
          out.status(t("net1.hs.quiet"));
          return End::Reconnect;
        }
        // a youtube tab that is not live is asked again now and then: nothing is pushed when its channel goes live
        let feeds: Vec<(Box<str>, &Box<str>)> = st.yt.iter().map(|h| (yt_feed(h), h)).collect();
        if let Some(h) = st.yt_asks.due(feeds.iter().map(|(f, _)| &**f), now)
          && let Some((_, handle)) = feeds.iter().find(|(f, _)| **f == *h)
        {
          pace.push(yt_sub(handle));
        }
      }
      _ = beat.tick() => {
        pace.push(json!({"type": "presence:heartbeat"}));
      }
    }
  }
}

// a new socket's frames, in the order they go: the sign-in, the rooms in tab order (the one on screen first), the
// resume ack, the youtube subscribes in the same order, the thread, the feeds (pace.rs sorts them into lanes)
fn hello(st: &State) -> Vec<Value> {
  let seated = st.seated();
  let mut out: Vec<Value> = st.token.iter().map(authenticate).collect();
  out.extend(seated.iter().flat_map(|(p, c)| join(p, c)));
  out.extend(ack(st));
  let rank = |h: &str| seated.iter().position(|r| r.0 == "youtube" && *r.1 == *crate::model::hsorigin::room(h));
  let mut subs: Vec<&Box<str>> = st.yt.iter().collect();
  subs.sort_by_key(|h| rank(h).unwrap_or(usize::MAX));
  out.extend(subs.into_iter().map(|h| yt_sub(h)));
  out.extend(st.thread.iter().map(|i| feed_room("feed:join", i)));
  out.extend(st.feeds.iter().map(|k| json!({"type": "feed:join", "feed": &**k})));
  out
}

type Tx = futures_util::stream::SplitSink<Socket, Ws>;

// sends the next waiting frame if the pace allows, noting what it was for the answers that name nothing
async fn send_next(tx: &mut Tx, pace: &mut pace::Pace, st: &mut State) -> Result<(), ()> {
  let now = Instant::now();
  let Some(f) = pace.take(now) else { return Ok(()) };
  match f.get("type").and_then(Value::as_str) {
    Some("channel:join" | "irc:join") => st.last_join = pace::room_of(&f),
    Some("youtube:subscribe") => {
      if let Some(feed) = f.get("channelId").and_then(Value::as_str) {
        st.yt_asks.sent(feed, now);
      }
    }
    _ => {}
  }
  tx.send(Ws::text(f.to_string())).await.map_err(|_| ())
}

// sleeps until the next waiting frame may go; forever when none waits
async fn until(at: Option<Instant>) {
  match at {
    Some(t) => tokio::time::sleep_until(t).await,
    None => std::future::pending().await,
  }
}

// sleeps until a held game switch is due; forever when none is
async fn hold(due: Option<i64>) {
  match due {
    Some(at) => sleep(Duration::from_millis((at - crate::util::time::now_ms()).max(0) as u64)).await,
    None => std::future::pending().await,
  }
}

fn room_platform(p: &str) -> Option<Platform> {
  match p {
    "twitch" => Some(Platform::Twitch),
    "kick" => Some(Platform::Kick),
    _ => None,
  }
}

// what a new socket says it last heard in each room, so the server sends back what came after
fn ack(st: &State) -> Option<Value> {
  let acks: Vec<Value> = st.seqs.acks().into_iter().map(|(c, s)| json!({"channel": c, "lastSeq": s})).collect();
  (!acks.is_empty()).then(|| json!({"type": "ack:channels", "channels": acks}))
}

// `twitch/fo_one`: a room this socket joined (a youtube room is named by its lowercase handle without the @)
fn in_room(st: &State, ch: &str) -> bool {
  ch.split_once('/')
    .is_some_and(|(p, k)| ["twitch", "kick", "youtube"].iter().any(|r| *r == p && st.rooms.contains(&(r, k.into()))))
}

fn kick_room(v: &Value) -> Option<Box<str>> {
  v.get("_ch").and_then(Value::as_str)?.strip_prefix("kick/").filter(|c| ident::relay_key(c)).map(Into::into)
}

// whose cosmetics changed, from a `cosmetic:changed` frame. a bare id is a users.id: a twitch chatter,
// or a heatsync-native account with the same digits, so it refreshes both (never kick/yt, which are prefixed)
pub(crate) fn cosmetic_ids(v: &Value) -> Vec<PaintId> {
  let list = v.get("ids").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  let mut out = Vec::new();
  for s in list.iter().take(MAX_BATCH).filter_map(Value::as_str) {
    let Some(id) = PaintId::from_wire(s) else { continue };
    if matches!(id, PaintId::Twitch(_)) {
      out.push(PaintId::Native(s.into()));
    }
    out.push(id);
  }
  out
}

// Some(Quit|Shutdown) ends the session; everything else keeps reading
fn dispatch(v: &Value, st: &mut State, out: &Out) -> Option<End> {
  let ty = v.get("type").and_then(Value::as_str)?;
  let send = |ev: NetEvent| (!out.send(ev)).then_some(End::Quit);
  if crate::util::trace::follow_on()
    && let Some(line) = follow_line(ty, v, st)
  {
    crate::util::trace::follow(format_args!("{line}"));
  }
  // a frame the server numbered, for a room we are in: counted for the resume, and not drawn twice if it came back
  if let Some((ch, n)) = seq::of(v)
    && in_room(st, ch)
    && !st.seqs.note(ch, n)
  {
    return None;
  }
  match ty {
    "server:shutdown" => {
      let spread = v.get("reconnectSpreadMs").and_then(Value::as_u64).unwrap_or(60_000);
      Some(End::Shutdown(spread))
    }
    "kick-chat-message" => {
      let data = v.get("data")?;
      let key = kick_room(v)
        .or_else(|| data.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c)).map(Into::into))?;
      let m = relay::kick(data)?;
      send(NetEvent::Relay { platform: Platform::Kick, key, msgs: vec![m], history: false })
    }
    "kick-chat-backfill" => {
      let key: Box<str> = v.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c))?.into();
      let msgs = relay::batch(v.get("messages"), relay::kick);
      send(NetEvent::Relay { platform: Platform::Kick, key, msgs, history: true })
    }
    "kick-sub-event" | "kick-kicks-event" => {
      let key: Box<str> =
        v.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c))?.to_lowercase().into();
      if !st.rooms.contains(&("kick", key.clone())) {
        return None;
      }
      let m = relay::kick_event(v, ty == "kick-kicks-event")?;
      send(NetEvent::Relay { platform: Platform::Kick, key, msgs: vec![m], history: false })
    }
    // the last day of a kick room's subs, gifts and kicks, sent once when the room opens: history rows in that room,
    // each under the id and time its live frame carries (a row already on screen is not drawn twice). the server
    // keeps 100 a room; a notice of another type or one that is not an object is skipped
    "kick-notices-backfill" => {
      let key: Box<str> =
        v.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c))?.to_lowercase().into();
      if !st.rooms.contains(&("kick", key.clone())) {
        return None;
      }
      let msgs: Vec<_> = v
        .get("notices")
        .and_then(Value::as_array)?
        .iter()
        .take(NOTICES_MAX)
        .filter_map(|n| match n.get("type").and_then(Value::as_str)? {
          t @ ("kick-sub-event" | "kick-kicks-event") => relay::kick_event(n, t == "kick-kicks-event"),
          _ => None,
        })
        .collect();
      (!msgs.is_empty()).then(|| send(NetEvent::Relay { platform: Platform::Kick, key, msgs, history: true })).flatten()
    }
    "kick-moderation" => {
      let key: Box<str> = v.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c))?.into();
      if v.get("action").and_then(Value::as_str) == Some("delete") {
        let id: Box<str> = v.get("messageId").and_then(Value::as_str).filter(|i| ident::relay_key(i))?.into();
        return send(NetEvent::RelayDelete { platform: Platform::Kick, key, id });
      }
      let login: Box<str> =
        v.get("username").and_then(Value::as_str).filter(|u| ident::relay_key(u))?.to_lowercase().into();
      let by = v.get("moderator").and_then(Value::as_str).map(relay::mod_name).unwrap_or_default();
      // a lifted ban: the grey comes off, a row says so (a room we hold no tab for finds no tab to draw it in)
      if v.get("action").and_then(Value::as_str) == Some("unban") {
        return send(NetEvent::RelayUnban { platform: Platform::Kick, key, login, by });
      }
      // the action the frame names decides the words: a timeout with no length is still a timeout
      let penalty = if v.get("action").and_then(Value::as_str) == Some("timeout") {
        let secs = v.get("durationSec").and_then(Value::as_u64).filter(|&s| s > 0);
        Penalty::Timeout(secs.map(|s| s.min(u32::MAX as u64) as u32))
      } else {
        Penalty::Ban
      };
      send(NetEvent::RelayClear { platform: Platform::Kick, key, login, penalty, by })
    }
    "youtube:chat" => {
      let key: Box<str> = v.get("channelId").and_then(Value::as_str).filter(|c| ident::relay_key(c))?.into();
      // each line carries its chatter's picture: hand them over before the lines, so a line lays out with its face
      for (login, url) in relay::youtube_faces(v.get("messages")) {
        if let end @ Some(_) = send(NetEvent::Avatar(Platform::Youtube, login, Some(url))) {
          return end;
        }
      }
      // a subscribe replays the room's backlog. on a first subscribe it is the room's history, richer than the
      // archive's copies of the same lines (superchat amounts, member art, emoji, faces). after a drop it is
      // the way to see what was said meanwhile: it fills the gap, by id
      if v.get("replay").and_then(Value::as_bool) == Some(true) {
        let msgs: Vec<_> = relay::youtube_batch(v).into_iter().filter(|m| !m.id.is_empty()).collect();
        if msgs.is_empty() {
          return None;
        }
        return if st.catching.contains(&*key.to_ascii_lowercase()) {
          send(NetEvent::CatchUp { platform: Platform::Youtube, key, msgs })
        } else {
          send(NetEvent::Replay { key, msgs })
        };
      }
      let msgs = relay::youtube_batch(v);
      send(NetEvent::Relay { platform: Platform::Youtube, key, msgs, history: false })
    }
    "youtube:delete" => {
      let key: Box<str> = v.get("channelId").and_then(Value::as_str).filter(|c| ident::relay_key(c))?.into();
      super::ytdel::parse(v).and_then(|gone| send(NetEvent::YtGone { key, gone }))
    }
    "youtube:status" => {
      let key: Box<str> = v.get("channelId").and_then(Value::as_str).filter(|c| ident::relay_key(c))?.into();
      let status: Box<str> = v.get("status").and_then(Value::as_str)?.chars().take(32).collect::<String>().into();
      // the video the feed is on, kept even when the status is the one it already had (a feed can change video)
      match v.get("videoId").and_then(Value::as_str).filter(|i| ident::slug(i, 16)) {
        Some(id) if st.yt_video.len() < MAX_ROOMS || st.yt_video.contains_key(&key) => {
          st.yt_video.insert(key.clone(), id.into());
        }
        Some(_) => {}
        // a status with no video (not live, an error) says the feed holds none now
        None => _ = st.yt_video.remove(&key),
      }
      st.yt_asks.note(&key, &status, Instant::now());
      if st.yt_status.get(&key) == Some(&status) {
        return None;
      }
      if st.yt_status.len() >= MAX_ROOMS && !st.yt_status.contains_key(&key) {
        return None;
      }
      st.yt_status.insert(key.clone(), status.clone());
      send(NetEvent::YtStatus { key, status })
    }
    // another user's inventory changed: the viewer push carries `username` + `senderKeys`
    // (the owner's own sync carries `data` instead: not logged in yet, ignore)
    "emote:added" | "emote:removed" if v.get("username").is_some() => {
      let ((ids, ver), chans) = (senders::stale(v), super::owner::stale(v));
      if ids.is_empty() && chans.is_empty() {
        return None;
      }
      let removed = (ty == "emote:removed")
        .then(|| v.get("emoteName").and_then(Value::as_str).filter(|n| valid_name(n)).map(Into::into))
        .flatten();
      send(NetEvent::SendersStale { ids, chans, ver, removed })
    }
    // YOUR inventory changed on another device or the site (an add, a remove, a rename, a swapped slot): the
    // frame names a slot or an emote id and no username. read it again like a bulk change; a remove that names
    // the emote also scrubs that word at once, so it stops drawing before the read lands
    "emote:added" | "emote:removed" if v.get("slot").or_else(|| v.get("emoteId")).is_some() => {
      let removed = (ty == "emote:removed")
        .then(|| v.get("name").and_then(Value::as_str).filter(|n| valid_name(n)).map(Into::into))
        .flatten();
      send(NetEvent::Inventory { removed })
    }
    // a bulk change to YOUR inventory from the site (apply a set, import, undo/redo): refetch it, exactly
    // like an add (the ext's scheduleInventoryRefresh). no payload is read; only your own sockets get it
    "emotes:refresh" => send(NetEvent::Inventory { removed: None }),
    // the account's set counter, sent after every connect: a reconnect reads the set again only if it moved
    "emotes:ver" => send(NetEvent::EmoteVer(v.get("ver").and_then(Value::as_u64))),
    // a room's emote set changed (bttv, ffz, 7tv, twitch or kick): the one loop that reads that set again does so now.
    // nothing is drawn from the frame itself, and the five-minute read stays as the fallback
    "channel-emotes:changed" => {
      let field = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
      if let Some(key) = super::retry::room_key(field("platform"), field("channel"), field("provider")) {
        super::retry::nudge(&key);
      }
      None
    }
    // the server's heat push for chatters whose score moved (about every minute): kept for those on screen
    "user:heat_batch_update" => {
      let got = crate::heatsync::heat::parse_push(v);
      (!got.is_empty()).then(|| send(NetEvent::Heat(got))).flatten()
    }
    // a chatter's heatsync paint changed (ids only; the spec stays behind the entitlement gate): ask again
    "cosmetic:changed" => {
      let ids = cosmetic_ids(v);
      (!ids.is_empty()).then(|| send(NetEvent::CosmeticsChanged(ids))).flatten()
    }
    // a tabbed channel's room, and (`follow:`) a channel you follow but have no tab for: one gate for both.
    // the server also broadcasts plain `stream:*` to every socket for its live grid: only our rooms count
    "stream:online"
    | "stream:offline"
    | "stream:update"
    | "follow:stream:online"
    | "follow:stream:offline"
    | "follow:stream:update" => {
      let followed = ty.starts_with("follow:");
      let ty = ty.strip_prefix("follow:").unwrap_or(ty);
      let platform = room_platform(v.get("platform").and_then(Value::as_str)?)?;
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      let tabbed = st.rooms.contains(&(plat(platform), channel.clone()));
      if !ident::relay_key(&channel) || !(followed || tabbed) {
        return None;
      }
      let text = |k: &str| stream_events::clean(v.get(k).and_then(Value::as_str).unwrap_or(""));
      let kind = match ty {
        "stream:online" => Kind::Online,
        "stream:offline" => Kind::Offline,
        _ => Kind::Update,
      };
      // the followed list hears every sign-on, switch and sign-off of a channel you follow, ahead of the
      // chat lines' own gates (which may hold or drop the line)
      if followed
        && let Some(c) = crate::model::following::Change::from_frame(kind, v)
        && let Some(end) = send(NetEvent::FollowChange(c))
      {
        return Some(end);
      }
      // a followed channel you have a tab for speaks through its room's own frames (ext: the follow path
      // skips config.channels), so its go-live is one line, not two
      // (a switch this device read off the channel's own page, `by: channel`, is nobody else's frame: a room that is
      // not live says nothing about a category set before going live)
      if followed && tabbed && v.get("by").is_none() {
        return None;
      }
      let color = v.get("color").and_then(Value::as_str).and_then(crate::model::color::parse_hex);
      let user_id = stream_events::user_id(platform, v.get("userId"));
      let ev = Ev {
        kind,
        platform,
        channel,
        game: text("game"),
        prev_game: text("prevGame"),
        title: stream_events::title(v.get("title").and_then(Value::as_str).unwrap_or("")),
        color,
        user_id,
        fresh: followed,
      };
      st.gate.event(crate::util::time::now_ms(), ev).and_then(|l| send(NetEvent::Stream(l)))
    }
    // the server's last 24h of followed channels' stream news, once after sign-in
    "follow:history" => {
      let rows = stream_events::history(crate::util::time::now_ms(), v);
      (!rows.is_empty()).then(|| send(NetEvent::StreamHistory(rows))).flatten()
    }
    // the room's own news: a raid out, a gift bomb, a new sub (in the room's tab only)
    "stream:raid" | "stream:sub-gift" | "stream:sub" => {
      let platform = room_platform(v.get("platform").and_then(Value::as_str)?)?;
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if !ident::relay_key(&channel) || !st.rooms.contains(&(plat(platform), channel.clone())) {
        return None;
      }
      let raid = ty == "stream:raid";
      let what = if ty == "stream:sub" { stream_events::sub_text(v)? } else { stream_events::news_text(v, raid)? };
      let tone = if raid { stream_events::Tone::Raid } else { stream_events::Tone::Gift };
      st.gate.news(crate::util::time::now_ms(), platform, channel, tone, &what).and_then(|l| send(NetEvent::Stream(l)))
    }
    // a kick channel landing on this room, in the room's own tab: the raid row, under the raids switch
    "stream:raid-in" => {
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if v.get("platform").and_then(Value::as_str) != Some("kick")
        || !ident::relay_key(&channel)
        || !st.rooms.contains(&("kick", channel.clone()))
      {
        return None;
      }
      let what = stream_events::raid_in_text(v)?;
      st.gate
        .news(crate::util::time::now_ms(), Platform::Kick, channel, stream_events::Tone::Raid, &what)
        .and_then(|l| send(NetEvent::Stream(l)))
    }
    // a kick room's modes that just moved (the server keeps the baseline and names only what changed): one row each
    "stream:room-mode" => {
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if v.get("platform").and_then(Value::as_str) != Some("kick")
        || !ident::relay_key(&channel)
        || !st.rooms.contains(&("kick", channel.clone()))
      {
        return None;
      }
      let sets = crate::model::modes::kick_moved(v);
      (!sets.is_empty()).then(|| send(NetEvent::RelayModes { platform: Platform::Kick, key: channel, sets })).flatten()
    }
    // a connected twitch streamer's poll or prediction, in the room's own tab: the server's whole line
    // ("poll: <question> — a / b"). there is no poll switch here, so both ride the prediction one
    "stream:poll" | "stream:prediction" => {
      let platform = room_platform(v.get("platform").and_then(Value::as_str)?)?;
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if !ident::relay_key(&channel) || !st.rooms.contains(&(plat(platform), channel.clone())) {
        return None;
      }
      let what = stream_events::words(v.get("message").and_then(Value::as_str).unwrap_or(""));
      if what.is_empty() {
        return None;
      }
      st.gate
        .news(crate::util::time::now_ms(), platform, channel, stream_events::Tone::Pred, &what)
        .and_then(|l| send(NetEvent::Stream(l)))
    }
    // pushed only to the moderator's own sockets, while a client of theirs keeps the mod log watch alive: which mod
    // did a twitch ban, timeout, unban, untimeout or delete
    "modlog:action" => {
      let n = crate::model::modactor::frame(v, crate::util::time::now_ms())?;
      send(NetEvent::ModActor(n))
    }
    // a twitch room's hype train, in the room's own tab: one line when it starts, one when it ends
    "stream:hype-start" | "stream:hype-end" => {
      let platform = room_platform(v.get("platform").and_then(Value::as_str)?)?;
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if !ident::relay_key(&channel) || !st.rooms.contains(&(plat(platform), channel.clone())) {
        return None;
      }
      let ending = ty == "stream:hype-end";
      let what = stream_events::hype_text(v, ending);
      let mut l = st.gate.news(crate::util::time::now_ms(), platform, channel, stream_events::Tone::Hype, &what)?;
      l.train = Some(if ending { stream_events::Train::Ended } else { stream_events::Train::Running });
      send(NetEvent::Stream(l))
    }
    // where that train stands (level and percent): it re-words the train's one line, same hype switch
    "stream:hype-progress" => {
      let platform = room_platform(v.get("platform").and_then(Value::as_str)?)?;
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if !ident::relay_key(&channel) || !st.rooms.contains(&(plat(platform), channel.clone())) {
        return None;
      }
      let what = stream_events::hype_standing_text(v)?;
      let mut l = st.gate.news(crate::util::time::now_ms(), platform, channel, stream_events::Tone::Hype, &what)?;
      l.train = Some(stream_events::Train::Standing);
      send(NetEvent::Stream(l))
    }
    // a twitch shoutout the room gave or got, in the room's own tab: an olive row, under the raids switch
    "stream:shoutout" => {
      let platform = room_platform(v.get("platform").and_then(Value::as_str)?)?;
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if !ident::relay_key(&channel) || !st.rooms.contains(&(plat(platform), channel.clone())) {
        return None;
      }
      let what = stream_events::shout_text(v)?;
      st.gate
        .news(crate::util::time::now_ms(), platform, channel, stream_events::Tone::Shout, &what)
        .and_then(|l| send(NetEvent::Stream(l)))
    }
    "stream:redeem" => {
      let platform = room_platform(v.get("platform").and_then(Value::as_str)?)?;
      let channel: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if !ident::relay_key(&channel) || !st.rooms.contains(&(plat(platform), channel.clone())) {
        return None;
      }
      st.gate.redeem(crate::util::time::now_ms(), platform, channel, v).and_then(|l| send(NetEvent::Stream(l)))
    }
    // pushed only to your own sockets: a line you sent from heatsync.org
    // anyone's line that went through heatsync, in a room we are in
    "chat:origin" => super::origins::frame(v).and_then(send),
    "chat:origin_broadcast" => crate::model::origin::text(v).and_then(|t| send(NetEvent::Origin(t))),
    // the picture of a twitch gif-keyboard line, in a room we are in: the line is drawn from irc as its caption
    "chat:gif" => {
      let f = crate::model::chatgif::frame(v)?;
      if !st.rooms.contains(&("twitch", f.key.clone())) {
        return None;
      }
      send(NetEvent::Gif(Box::new(f)))
    }
    // a sender's pick for a line in a room (any platform), told the moment heatsync files it: the line draws it live
    "chat:refs" => super::livepicks::frame(v).and_then(|f| send(NetEvent::Picks(Box::new(f)))),
    // once after sign-in: who you follow is live, from the server's cache (nothing when it is cold)
    "follow:live:snapshot" => {
      let rows = crate::model::following::parse(v.get("streams"));
      (!rows.is_empty()).then(|| send(NetEvent::FollowSnapshot(rows))).flatten()
    }
    "follow:colors" => {
      let colors = stream_events::follow_colors(v);
      (!colors.is_empty()).then(|| send(NetEvent::FollowColors(colors))).flatten()
    }
    "moment:spike" => {
      let platform = room_platform(v.get("platform").and_then(Value::as_str).unwrap_or("twitch"))?;
      let key: Box<str> = v.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      let num = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN);
      if !ident::relay_key(&key) {
        return None;
      }
      let text = stream_events::moment_text(&key, num("rate"), num("baseline"))?.into();
      send(NetEvent::Moment { platform, key, text })
    }
    "pin:set" | "pin:clear" => pin::frame(v, ty == "pin:set").and_then(send),
    // pushed only to the moderator's own sockets
    "automod:hold" => {
      let h = crate::model::held::hold(v, crate::util::time::now_ms())?;
      send(NetEvent::Held(Box::new(h)))
    }
    "automod:update" => {
      let (chan, id, end) = crate::model::held::update(v)?;
      send(NetEvent::HeldEnd { chan, id, end })
    }
    // the thread open: someone reacted, or took it back (the room is joined only for that thread)
    "reaction:added" | "reaction:removed" if st.thread.is_some() => {
      let f = crate::model::reaction::parse_frame(v, ty == "reaction:added")?;
      send(NetEvent::Reaction(f))
    }
    "vote:updated" if st.thread.is_some() => post_heat(v, "message_id", "heat").and_then(send),
    // the site's heat beat: a feed post's number moved (to every client, up to 100 posts a tick). absolute
    "heat:updated" => post_heat(v, "messageId", "newHeat").and_then(send),
    "new-message" => {
      let p = crate::model::post::parse(v.get("data")?)?;
      send(NetEvent::FeedLive(p))
    }
    // a heatsync name colour changed (to every client): their posts and dms wear it
    "profile:color" => pushed::profile_color(v).and_then(|c| send(NetEvent::ProfileColor(c))),
    // someone else's action on a feed post, seen by every client: gone, rewritten, renumbered, moderated
    "message:hidden" => pushed::hidden(v).and_then(|id| send(NetEvent::PostHidden(id))),
    "message:unhidden" => pushed::unhidden(v).and_then(|id| send(NetEvent::PostUnhidden(id))),
    "message-deleted" => pushed::deleted(v).and_then(|id| send(NetEvent::PostDeleted(id))),
    "message-edited" => pushed::edited(v).and_then(|e| send(NetEvent::PostEdited(e))),
    "message-updated" => pushed::updated(v).and_then(|m| send(NetEvent::PostMeta(m))),
    "message:approved" | "message:flagged" => {
      pushed::moderated(v, ty == "message:flagged").and_then(|(id, m)| send(NetEvent::PostModerated(id, m)))
    }
    // pushed only to your own sockets, from another of your devices: the payload names the change, the
    // lists are read again (rate-limited in the app)
    "follows:changed" => send(NetEvent::Refetch(Ask::Follows)),
    // (cleared = every block removed at once, the "unblock all" of the site: nothing names a hash)
    "emote:blocked" | "emote:unblocked" | "emote:blocks-cleared" => send(NetEvent::Refetch(Ask::EmoteBlocks)),
    "user:blocked" | "user:unblocked" => send(NetEvent::Refetch(Ask::Blocks)),
    // your mention rules were edited on another client; the server matched a line to one of them
    "mention-rules:changed" => send(NetEvent::Refetch(Ask::MentionRules)),
    // lines that said your name arrived, or the list was looked at on another client
    "own-name:changed" => send(NetEvent::Refetch(Ask::OwnName)),
    "mention:rule-match" => crate::model::mrules::hit(v).and_then(|h| send(NetEvent::RuleHit(h))),
    "notifications:read" => pushed::unread(v).and_then(|n| send(NetEvent::Unread(n))),
    "bookmarks:changed" => pushed::bookmark(v).and_then(|(id, on)| send(NetEvent::Bookmark(id, on))),
    "message-pinned" | "message-unpinned" => {
      pushed::pin_moved(v).and_then(|id| send(NetEvent::PinMoved(id, ty == "message-pinned")))
    }
    "tabseen:update" => {
      let (tab, at) = pushed::tab_seen(v.get("tab")?.as_str()?, v.get("at")?)?;
      send(NetEvent::TabSeen(tab, at))
    }
    "vote:mine" => pushed::vote_mine(v).and_then(|(id, on)| send(NetEvent::VoteMine(id, on))),
    // your account settings changed: plus, and the five flagged-content switches. the rest of the keys are the
    // site's own
    "user_settings:update" => {
      let prefs = pushed::content_prefs(v);
      if !prefs.is_empty()
        && let Some(end) = send(NetEvent::ContentPrefs(prefs))
      {
        return Some(end);
      }
      pushed::plus_moved(v).then(|| send(NetEvent::PlusMoved)).flatten()
    }
    "mute:added" | "mute:removed" | "mute:expired" | "mute:cleared" => {
      super::mutes::frame(v, ty).and_then(|m| send(NetEvent::MuteSync(m)))
    }
    "pingignore:added" | "pingignore:removed" => {
      super::mutes::ping_frame(v, ty).and_then(|m| send(NetEvent::MuteSync(m)))
    }
    "seen:update" => {
      use crate::model::unseen::{Surface, at};
      // `inbox` (the site's dm badge time) is none of ours: it parses to nothing
      let surface = Surface::parse(v.get("surface").and_then(Value::as_str)?)?;
      send(NetEvent::Seen { surface, at: at(v.get("at"))? })
    }
    // a heatsync notification for you: a mention, a reply, a fixed report (the list is this session's)
    "notification:new" => {
      let it = crate::model::inbox::parse(v, crate::util::time::now_ms())?;
      send(NetEvent::Notif(it))
    }
    "authenticated" => {
      // who we are, for telling our own reaction frames from other people's
      let who = v.get("userId").and_then(Value::as_str).filter(|u| {
        (1..=64).contains(&u.len()) && u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
      });
      if let Some(end) = who.and_then(|u| send(NetEvent::HsUser(u.into()))) {
        return Some(end);
      }
      // a link or unlink while we were away sent its account:changed to nobody: read the account again
      let again = st.authed && !st.socket_authed;
      (st.authed, st.socket_authed) = (true, true);
      send(NetEvent::HsAuth(true)).or_else(|| again.then(|| send(NetEvent::AccountChanged)).flatten())
    }
    // a moderator warned this account: the reason, on the status line (the frame never says who)
    "user-warned" => {
      let reason = pushed::warned(v)?;
      send(NetEvent::Status(crate::i18n::f("net1.hs.warned", &[("reason", &reason)])))
    }
    // a platform was linked or unlinked on heatsync.org (the frame carries nothing else)
    "account:changed" => send(NetEvent::AccountChanged),
    // heatsync's copy of a twitch line in a room we're in: only its id and refs are kept (our own irc
    // has the line; it is never shown twice)
    "irc:message" => {
      let ch = v.get("channel").and_then(Value::as_str).filter(|c| ident::twitch_room(c))?;
      if !st.rooms.contains(&("twitch", ch.into())) {
        return None;
      }
      let m = v.get("message")?;
      let id = m.get("id").and_then(Value::as_str).filter(|i| (1..=100).contains(&i.len()))?;
      let refs = relay::hs_emotes(m.get("hsEmotes"));
      // a line of yours the irc socket may never have handed over (held in the app until it is clear it did)
      if let Some((chan, msg)) = ownline::line(v, &st.mine)
        && let Some(end) = send(NetEvent::HsOwn { chan, msg: Box::new(msg) })
      {
        return Some(end);
      }
      (!refs.is_empty()).then(|| send(NetEvent::HsRefs { chan: ch.into(), id: id.into(), refs })).flatten()
    }
    // the site's own settings, under the site's names: not this app's, except the one list both keep, your
    // favorite emotes (pinned on heatsync.org, in the extension, or in this app on another machine), and the two lists that
    // say which followed channels show their event lines
    "site-settings:patch" => {
      let patches = v.get("patches")?;
      // the hidden-channels lists moved (the phone's "hide events from <channel>"): read again, the server cleans what it keeps
      if (patches.get(crate::model::followevents::CHANNELS_KEY).is_some()
        || patches.get(crate::model::followevents::GAMES_KEY).is_some())
        && let Some(end) = send(NetEvent::Refetch(Ask::EventLists))
      {
        return Some(end);
      }
      let list = crate::emotes::favorites::parse(patches.get("emoteFavorites")?)?;
      send(NetEvent::Favorites(list))
    }
    // your settings as the account holds them (the full state from a write, or the changed keys from the site)
    "ui-state:update" => {
      let (state, _) = crate::model::sync::pluck(v.get("state")?);
      (!state.is_empty()).then(|| send(NetEvent::UiState(state))).flatten()
    }
    // your tab list as the account holds it (after sign-in, on a pull, and on every save by any of your clients)
    "multichat:config" => crate::model::tabsync::frame(v).and_then(|f| send(NetEvent::TabSync(f))),
    "whisper:new" => {
      let w = crate::model::whisper::parse(v, 0, None)?;
      send(NetEvent::Whispers { items: vec![w], live: true, epoch: None })
    }
    // a heatsync dm to you
    "dm:new" => {
      let w = crate::model::whisper::parse_dm(v, None)?;
      send(NetEvent::Whispers { items: vec![w], live: true, epoch: None })
    }
    // your own send, said on the site or another device and echoed to every socket of yours (the one that
    // sent it too: its pending row takes the id)
    "whisper:sent" => crate::model::whisper::sent(v).and_then(|w| send(NetEvent::Echo(w))),
    "dm:sent" => crate::model::whisper::sent_dm(v).and_then(|w| send(NetEvent::Echo(w))),
    // a dm taken down by either of its two people, on any client: its row leaves this list too
    "dm:message-deleted" => {
      crate::model::whisper::dm_ext(v.get("messageId")).and_then(|key| send(NetEvent::DmGone(key)))
    }
    // a dm in one of your threads: the site's dm page sends through the thread routes, which tell this frame and
    // never `dm:new`; the older route tells both for one message (one stored id, so one row)
    "dm:message" => crate::model::dmplace::thread_dm(v).and_then(|d| send(NetEvent::ThreadDm(Box::new(d)))),
    // dms read on another device or the site: no payload is read, the account's own count is asked for
    "inbox:read" => send(NetEvent::DmRead { all: true }),
    "dm:read" => {
      crate::model::whisper::digits(v.get("threadId"))?;
      send(NetEvent::DmRead { all: false })
    }
    // someone is typing a dm: a thread and a user id, nothing else is read
    "dm:typing" => {
      let thread = crate::model::whisper::digits(v.get("threadId"))?;
      let user = crate::model::whisper::user_id(v.get("userId"))?;
      send(NetEvent::DmTyping { thread, user })
    }
    _ => more::more(ty, v, st, out),
  }
}

// a post's heat as a frame says it: the post (a short alphanumeric id, lowercased) and its number, absolute,
// finite, not negative, bounded. a frame that does not say both is nothing
fn post_heat(v: &Value, id: &str, heat: &str) -> Option<NetEvent> {
  let id = v.get(id).and_then(Value::as_str).filter(|i| crate::model::post::id_ok(i))?;
  let heat = v.get(heat).and_then(Value::as_f64).filter(|h| h.is_finite() && *h >= 0.0)?;
  Some(NetEvent::PostHeat { id: id.to_ascii_lowercase().into(), heat: heat.min(1e9).round() as u32 })
}

// one frame through the same reader the socket uses, for the app's headless tests
#[cfg(test)]
pub(crate) fn feed_frame(v: &Value, out: &Out) {
  dispatch(v, &mut State::default(), out);
}

// the soak's way in: frames through the reader the socket uses, with these rooms taken as joined
#[cfg(test)]
pub(crate) struct Wire(State);

#[cfg(test)]
impl Wire {
  pub(crate) fn new(rooms: &[(&'static str, &str)]) -> Wire {
    let mut st = State::default();
    for (p, c) in rooms {
      st.rooms.insert((p, (*c).into()));
    }
    Wire(st)
  }

  pub(crate) fn frame(&mut self, v: &Value, out: &Out) {
    dispatch(v, &mut self.0, out);
  }
}

// what the app hears when the server sends this frame to a socket in `fo_one` that knows these logins as yours
#[cfg(test)]
pub(crate) fn heard_by(v: &Value, mine: &[&str]) -> Vec<NetEvent> {
  let (tx, rx) = std::sync::mpsc::channel();
  let mut st = State::default();
  apply(&mut st, Cmd::Join(Platform::Twitch, "fo_one".into()));
  apply(&mut st, Cmd::Mine(mine.iter().map(|n| (*n).into()).collect()));
  dispatch(v, &mut st, &Out::Pipe(tx));
  rx.try_iter().collect()
}

// one socket for a whole recorded stream: its rooms joined once, what it learns (a youtube feed's video) kept from
// frame to frame, every frame answered with the events the app would hear
#[cfg(test)]
pub(crate) struct Tap {
  st: State,
  tx: std::sync::mpsc::Sender<NetEvent>,
  rx: std::sync::mpsc::Receiver<NetEvent>,
}

#[cfg(test)]
impl Tap {
  pub(crate) fn join(rooms: &[(Platform, &str)], mine: &[&str]) -> Tap {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut st = State::default();
    for (p, ch) in rooms {
      apply(&mut st, Cmd::Join(*p, (*ch).into()));
    }
    apply(&mut st, Cmd::Mine(mine.iter().map(|n| (*n).into()).collect()));
    // a connect replays every live channel, so a go-live waits out its first minute (the ext's 90s); a recorded
    // stream is played as if the socket had been up for an hour
    st.gate.start(crate::util::time::now_ms() - 3_600_000);
    Tap { st, tx, rx }
  }

  pub(crate) fn hear(&mut self, v: &Value) -> Vec<NetEvent> {
    dispatch(v, &mut self.st, &Out::Pipe(self.tx.clone()));
    let mut heard: Vec<NetEvent> = self.rx.try_iter().collect();
    // a recorded stream does not wait out a switch's moment for a go-live twin: it is told with the frame
    heard.extend(self.st.gate.due(crate::util::time::now_ms() + 60_000).into_iter().map(NetEvent::Stream));
    heard
  }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_pace;
