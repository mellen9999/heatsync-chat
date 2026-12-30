// twitch irc: line parser (pure) + one anonymous websocket session per process
use crate::i18n::{f, t};
use crate::model::ident;
use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio::time::{Instant, interval, sleep, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message as Ws;

use super::dupe::{Dupes, ticket};
use super::http::ws_connect;
use super::joins::Joins;
use super::pulse::{self, Check, Pulse};
use super::{Out, Reply, backoff};
use crate::model::chain;
use crate::model::color;
use crate::model::message::{Extra, Kind, Message, Notice, Platform, REPLY_TEXT, flag};
use crate::util::clamp;
use crate::util::time::now_ms;

const URL: &str = "wss://irc-ws.chat.twitch.tv:443";
const STABLE: Duration = Duration::from_secs(30);
const MAX_BODY: usize = 2000;
// a display name (contract.md); a message id is a uuid, so this is generous
const MAX_NAME: usize = 100;
const MAX_ID: usize = 128;
// a twitch room id is a number of a dozen digits or so
const MAX_ROOM_ID: usize = 20;
// a message effect's name is a few words
const MAX_FX: usize = 32;
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(30);
// one irc line is ≤ ~8KiB with tags; twitch may batch several lines in a frame
const MAX_FRAME: usize = 256 << 10;

#[derive(Debug, PartialEq)]
pub struct Line<'a> {
  pub tags: Vec<(&'a str, &'a str)>,
  pub nick: Option<&'a str>,
  pub command: &'a str,
  pub params: Vec<&'a str>,
}

impl Line<'_> {
  pub fn tag(&self, k: &str) -> Option<String> {
    self.tags.iter().find(|(t, _)| *t == k).map(|(_, v)| unescape(v)).filter(|v| !v.is_empty())
  }

  fn channel(&self) -> Option<&str> {
    self.params.first()?.strip_prefix('#')
  }

  fn trailing(&self) -> Option<&str> {
    self.params.get(1).copied()
  }
}

pub fn parse(raw: &str) -> Option<Line<'_>> {
  let mut rest = raw.trim_end_matches(['\r', '\n']);
  let mut tags = Vec::new();
  if let Some(r) = rest.strip_prefix('@') {
    let (t, r) = r.split_once(' ')?;
    tags = t.split(';').map(|kv| kv.split_once('=').unwrap_or((kv, ""))).collect();
    rest = r;
  }
  let mut nick = None;
  if let Some(r) = rest.strip_prefix(':') {
    let (prefix, r) = r.split_once(' ')?;
    nick = prefix.split('!').next();
    rest = r;
  }
  let (command, mut rest) = rest.split_once(' ').unwrap_or((rest, ""));
  if command.is_empty() {
    return None;
  }
  let mut params = Vec::new();
  while !rest.is_empty() {
    if let Some(t) = rest.strip_prefix(':') {
      params.push(t);
      break;
    }
    let (p, r) = rest.split_once(' ').unwrap_or((rest, ""));
    params.push(p);
    rest = r;
  }
  Some(Line { tags, nick, command, params })
}

// ircv3 tag escapes: \s space, \: ;, \\ \, \r, \n
pub fn unescape(v: &str) -> String {
  if !v.contains('\\') {
    return v.to_owned();
  }
  let mut out = String::with_capacity(v.len());
  let mut it = v.chars();
  while let Some(c) = it.next() {
    if c != '\\' {
      out.push(c);
      continue;
    }
    match it.next() {
      Some('s') => out.push(' '),
      Some(':') => out.push(';'),
      Some('r') => out.push('\r'),
      Some('n') => out.push('\n'),
      Some(o) => out.push(o),
      None => {}
    }
  }
  out
}

// `emotes=id:0-4,6-10/id2:12-15` — positions are unicode code points, inclusive
fn twitch_emotes(tag: &str, body: &str) -> Vec<(std::ops::Range<u32>, Box<str>)> {
  let starts: Vec<usize> = body.char_indices().map(|(i, _)| i).chain([body.len()]).collect();
  let mut out = Vec::new();
  for part in tag.split('/') {
    let Some((id, poss)) = part.split_once(':') else {
      continue;
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
      continue;
    }
    for pos in poss.split(',') {
      let Some((a, b)) = pos.split_once('-') else { continue };
      let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) else {
        continue;
      };
      // `starts` always holds body.len(), so b + 1 is in range only when b < len - 1
      if a > b || b >= starts.len() - 1 {
        continue;
      }
      out.push((starts[a] as u32..starts[b + 1] as u32, crate::emotes::twitch_url(id).into()));
    }
  }
  out.sort_by_key(|(r, _)| r.start);
  out.truncate(super::relay::MAX_EMOTES);
  out
}

// `badges=moderator/1,subscriber/12` — bounded, junk dropped
fn badges(tag: &str) -> Vec<(Box<str>, Box<str>)> {
  tag
    .split(',')
    .take(16)
    .filter_map(|b| b.split_once('/'))
    .filter(|(s, v)| !s.is_empty() && s.len() <= 64 && v.len() <= 64)
    .map(|(s, v)| (s.into(), v.into()))
    .collect()
}

#[derive(Debug)]
pub enum Chat {
  Msg(Message),
  // (message id, whose line)
  ClearMsg(Box<str>, Box<str>),
  ClearUser { login: Box<str>, secs: Option<u32> },
  ClearAll,
  // a mod lifted a ban or timeout (twitch's notice, with its own line): that person's grey goes
  Unban(Box<str>, Message),
  // room id keys the channel's 7tv/bttv/ffz sets (m2b); the chat modes it carries
  Room { id: Box<str>, modes: Vec<crate::model::modes::Set> },
  // our own badges here say we moderate (or own) the channel
  Mod(bool),
  // a line we sent was refused for a reason that lasts (banned, timed out, a mode we don't meet)
  Lock(crate::model::lock::Cause),
  // a line we sent got through: whatever kept us out is over
  Sent,
}

// USERSTATE's badges: a moderator or the broadcaster can use the mod tools
fn can_mod(l: &Line) -> bool {
  l.tag("badges")
    .is_some_and(|b| b.split(',').any(|x| matches!(x.split('/').next(), Some("moderator" | "broadcaster"))))
}

fn ts_of(l: &Line) -> i64 {
  l.tag("rm-received-ts").or_else(|| l.tag("tmi-sent-ts")).and_then(|v| v.parse().ok()).unwrap_or_else(now_ms)
}

fn user_message(l: &Line, body: &str, kind: Kind) -> Message {
  let login: Box<str> = l.tag("login").as_deref().or(l.nick).unwrap_or("").to_ascii_lowercase().into();
  let nick: Box<str> = l.tag("display-name").map_or_else(|| login.clone(), |n| clamp(&n, MAX_NAME).into());
  // as sent: the view lifts it (or not) at draw time, so the setting works on lines already shown
  let color = l.tag("color").and_then(|c| color::parse_hex(&c)).unwrap_or_else(|| color::heatsync_for(&login));
  let (body, ticket) = super::dupe::strip(body);
  let body = clamp(body, MAX_BODY);
  let mut flags = 0;
  if l.tag("first-msg").as_deref() == Some("1") {
    flags |= flag::FIRST;
  }
  if l.tag("msg-id").as_deref() == Some("highlighted-message") {
    flags |= flag::HIGHLIGHTED;
  }
  if l.tag("historical").is_some() || l.tag("rm-received-ts").is_some() {
    flags |= flag::HISTORY;
  }
  let mut m = Message {
    id: clamp(&l.tag("id").unwrap_or_default(), MAX_ID).into(),
    ts: ts_of(l),
    platform: Platform::Twitch,
    kind,
    flags,
    login,
    user_id: l.tag("user-id").filter(|u| u.bytes().all(|b| b.is_ascii_digit())).unwrap_or_default().into(),
    nick,
    color,
    badges: l.tag("badges").map(|b| badges(&b)).unwrap_or_default().into(),
    emotes: l.tag("emotes").map(|t| twitch_emotes(&t, body)).unwrap_or_default().into(),
    hs: Box::new([]),
    body: body.into(),
    reply_to: l.tag("reply-parent-display-name").map(|n| clamp(&n, MAX_NAME).into()),
    reply_text: l.tag("reply-parent-msg-body").map(|t| clamp(super::dupe::strip(&t).0, REPLY_TEXT).into()),
    system: None,
    x: reply_ids(l.tag("reply-parent-msg-id").as_deref(), l.tag("reply-thread-parent-msg-id").as_deref()),
  };
  if ticket.is_some() {
    m.extra().ticket = ticket;
  }
  m
}

// the ids that tie a reply into its chain (model::chain): the line it answers and the chain's first line
fn reply_ids(parent: Option<&str>, root: Option<&str>) -> Option<Box<Extra>> {
  let parent = parent.and_then(chain::clean_id);
  let root = root.and_then(chain::clean_id);
  (parent.is_some() || root.is_some())
    .then(|| Box::new(Extra { parent: parent.unwrap_or_default(), root: root.unwrap_or_default(), ..Extra::default() }))
}

// what event a USERNOTICE tells of (ext main.js noticeKind): its line takes the kind's color
fn notice_of(l: &Line) -> Notice {
  let mut id = l.tag("msg-id").unwrap_or_default();
  // shared chat: the real event rides in source-msg-id
  if id == "sharedchatnotice" {
    id = l.tag("source-msg-id").unwrap_or_default();
  }
  match id.as_str() {
    "sub"
    | "resub"
    | "primepaidupgrade"
    | "extendsub"
    | "subgift"
    | "anonsubgift"
    | "submysterygift"
    | "giftpaidupgrade"
    | "anongiftpaidupgrade"
    | "rewardgift"
    | "standardpayforward"
    | "communitypayforward" => Notice::Sub,
    "raid" | "unraid" => Notice::Raid,
    "announcement" => Notice::Announce,
    "bitsbadgetier" | "charitydonation" => Notice::Bits,
    "modiversary" | "mod-anniversary" | "mod_anniversary" => Notice::ModAnniv,
    "viewermilestone" if l.tag("msg-param-category").as_deref() == Some("watch-streak") => Notice::Streak,
    "viewermilestone" => Notice::Milestone,
    _ => Notice::Plain,
  }
}

// a cheer's `bits=N` (twitch's own count); junk or zero is none
fn bits_of(l: &Line) -> u32 {
  l.tag("bits").and_then(|b| b.parse::<u32>().ok()).filter(|&n| n <= 10_000_000).unwrap_or(0)
}

// a numeric room id off the wire: digits only, short
fn room_id(v: &str) -> Option<&str> {
  (!v.is_empty() && v.len() <= MAX_ROOM_ID && v.bytes().all(|b| b.is_ascii_digit())).then_some(v)
}

// an effect's name (`rainbow-eclipse`): lowercase letters, digits, - and _, cut short. else none
fn effect_name(v: &str) -> Option<&str> {
  (!v.is_empty() && v.len() <= MAX_FX && v.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_')))
    .then_some(v)
}

// the tags that mark a line as more than plain chat (ext irc.js); a line without any adds nothing to it
fn marks(l: &Line, m: &mut Message) {
  // a line from the partner's room names it; the same line in its own room only carries the source id
  let shared =
    l.tag("source-room-id").filter(|f| room_id(f).is_some() && l.tag("room-id").as_deref() != Some(f.as_str()));
  let source = l.tag("source-id").and_then(|s| chain::clean_id(&s));
  let msg_id = l.tag("msg-id");
  let fx = (msg_id.as_deref() == Some("animated-message"))
    .then(|| l.tag("animation-id").and_then(|a| effect_name(&a).map(str::to_owned)).unwrap_or_else(|| "effect".into()));
  let giant = msg_id.as_deref() == Some("gigantified-emote-message");
  let intro = msg_id.as_deref() == Some("user-intro");
  let returning = l.tag("returning-chatter").as_deref() == Some("1");
  if shared.is_none() && source.is_none() && fx.is_none() && !giant && !intro && !returning {
    return;
  }
  let x = m.extra();
  x.shared = shared.unwrap_or_default().into();
  x.source = source.unwrap_or_default();
  x.fx = fx.unwrap_or_default().into();
  (x.giant, x.intro, x.returning) = (giant, intro, returning);
}

// USERSTATE after our PRIVMSG: twitch's id/color/badges for the line, our own text
fn own_message(l: &Line, nick: &str, me_id: &str, text: &str) -> Message {
  let (body, kind) = match text.strip_prefix("/me ") {
    Some(b) => (b, Kind::Action),
    None => (text, Kind::Chat),
  };
  let mut m = user_message(l, body, kind);
  m.login = nick.into();
  m.user_id = me_id.into();
  m.ts = now_ms();
  // USERSTATE carries emote-sets, not positions: twitch emotes resolve through the catalogs instead
  m.emotes = Box::new([]);
  m.flags |= flag::OWN;
  m
}

pub fn to_chat(l: &Line) -> Option<(Box<str>, Chat)> {
  let ch: Box<str> = l.channel()?.into();
  let ev = match l.command {
    "PRIVMSG" => {
      let text = l.trailing()?;
      let (body, kind) = match text.strip_prefix("\x01ACTION ").and_then(|t| t.strip_suffix('\x01')) {
        Some(b) => (b, Kind::Action),
        None => (text, Kind::Chat),
      };
      let mut m = user_message(l, body, kind);
      marks(l, &mut m);
      // a gif-keyboard line: the text is only a caption, the `gifs` tag names the picture (drawn where the caption
      // was, with inline media on; the same rule and the same row as heatsync's `chat:gif`)
      if let Some(pic) = l.tag("gifs").and_then(|t| crate::model::chatgif::from_tag(&t, text)) {
        m.extra().gif = Some(pic.into());
      }
      let bits = bits_of(l);
      if bits > 0 {
        m.extra().bits = bits;
      }
      // a line sent with a channel-point reward (ext .hs-mc-redeem-label): twitch's irc names no reward,
      // so the label is the ext's generic one. still the person's own line
      if l.tag("custom-reward-id").is_some() {
        m.system = Some(t("net1.irc.redeem").into());
        m.extra().notice = Notice::Redeem;
      } else if m.has(flag::HIGHLIGHTED) {
        // "highlight my message": no reward id on it, only msg-id (ext .hs-mc-highlight-label). the row is teal
        // either way; the label says why
        m.system = Some(t("net1.irc.highlighted").into());
      }
      Chat::Msg(m)
    }
    "USERNOTICE" => {
      let mut m = user_message(l, l.trailing().unwrap_or(""), Kind::Chat);
      marks(l, &mut m);
      m.system = l.tag("system-msg").map(|t| clamp(&t, MAX_BODY).into());
      let notice = notice_of(l);
      if notice != Notice::Plain {
        m.extra().notice = notice;
      }
      if m.body.is_empty() {
        m.kind = Kind::System;
        m.body = m.system.take().unwrap_or_default();
      }
      Chat::Msg(m)
    }
    "NOTICE" => {
      let id = l.tag("msg-id");
      let mut text = crate::model::notice::plain(id.as_deref(), l.trailing()?);
      // a room that takes only followers: the same line says where to follow (its page, a link in the row)
      if id.as_deref().is_some_and(|i| i.starts_with("msg_followersonly"))
        && let Some(w) = crate::model::cardlinks::follow_words(Platform::Twitch, &ch)
      {
        text = format!("{text} · {w}");
      }
      let m = Message::system(ts_of(l), Platform::Twitch, clamp(&text, MAX_BODY));
      match unbanned(id.as_deref(), l.trailing()?) {
        Some(login) => Chat::Unban(login, m),
        None => Chat::Msg(m),
      }
    }
    "CLEARMSG" => Chat::ClearMsg(l.tag("target-msg-id")?.into(), l.tag("login").unwrap_or_default().into()),
    "CLEARCHAT" => match l.trailing() {
      Some(u) => Chat::ClearUser {
        login: u.to_ascii_lowercase().into(),
        secs: l.tag("ban-duration").and_then(|d| d.parse().ok()),
      },
      None => Chat::ClearAll,
    },
    "ROOMSTATE" => Chat::Room { id: l.tag("room-id")?.into(), modes: crate::model::modes::roomstate(|k| l.tag(k)) },
    "USERSTATE" => Chat::Mod(can_mod(l)),
    _ => return None,
  };
  Some((ch, ev))
}

// who an unban / untimeout notice names: its text starts with the login ("x is no longer banned from this chat room.")
fn unbanned(id: Option<&str>, text: &str) -> Option<Box<str>> {
  matches!(id?, "unban_success" | "untimeout_success").then_some(())?;
  let who = text.split_whitespace().next()?.to_ascii_lowercase();
  crate::model::ident::twitch_login(&who).then(|| who.into())
}

pub enum Cmd {
  Join(Box<str>),
  Part(Box<str>),
  // None = back to anonymous. either way the connection restarts under the new identity
  Login(Option<Creds>),
  // the same login with a renewed token: kept for the next connect, no reconnect now
  Renew(String),
  // `ticket`: the emote ticket the line carries (net::ticketmint), put before the dup-bypass char
  Send { chan: Box<str>, text: String, reply: Option<Reply>, ticket: Option<u32> },
}

pub struct Creds {
  pub token: String,
  pub nick: String,
}

// a sent line waits for twitch's USERSTATE (which carries its id, color, badges) to be shown
struct Sent {
  chan: Box<str>,
  text: String,
  reply: Option<Reply>,
}

const MAX_PENDING: usize = 20;
const MAX_SEND: usize = 500;

// what goes on the wire for a send: one line, no injection of a second irc command
fn privmsg(chan: &str, text: &str, reply: Option<&str>, dupes: &mut Dupes, ticket: Option<u32>) -> Option<String> {
  let text: String = crate::util::blank(text).take(MAX_SEND).collect();
  let text = text.trim();
  if !ident::twitch_room(chan) || text.is_empty() {
    return None;
  }
  let tag = match reply.filter(|id| id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
    Some(id) => format!("@reply-parent-msg-id={id} "),
    None => String::new(),
  };
  let text = dupes.wire(chan, text);
  // a line with no room for its ticket goes out without
  let text = match ticket.filter(|_| ticket::fits(&text, MAX_SEND, None)) {
    Some(n) => ticket::put(&text, n),
    None => text,
  };
  Some(format!("{tag}PRIVMSG #{chan} :{text}"))
}

// twitch's answer to a chat token it won't take (a network-wide NOTICE, no channel)
fn auth_rejected(l: &Line) -> bool {
  l.channel().is_none()
    && l.trailing().is_some_and(|t| {
      ["authentication failed", "Improperly formatted auth", "Login unsuccessful", "Invalid NICK"]
        .iter()
        .any(|k| t.contains(k))
    })
}

// owns the joined set; reconnects forever with backoff until the ui drops its sender
enum End {
  Quit,
  Reconnect,
  // identity changed: reconnect now, no backoff
  Relogin,
  // twitch turned our chat token down (carried, so the session can tell it from a newer one): read
  // anonymously now, and a fresh token will log us in again
  Refused(String),
}

// how many recent lines a catch-up asks for: more the longer chat was out of reach (~10 a second is a
// busy channel; the caller adds the time a dead socket took to be noticed), never fewer than a hundred or more than the history holds
fn catch_limit(gap: Duration) -> usize {
  (gap.as_secs() as usize).saturating_mul(10).clamp(100, super::recent::LIMIT)
}

// how long twitch was out of reach: by the wall clock too, which keeps running while the machine sleeps (the monotonic
// one does not), so a half hour asleep asks for a half hour of lines and not for a hundred
fn gap_since((began, wall): (Instant, i64)) -> Duration {
  began.elapsed().max(Duration::from_millis(now_ms().saturating_sub(wall).max(0) as u64))
}

// how long the first connect waits for the session's word on who we are (see `boot_wait`)
const BOOT_WAIT: Duration = Duration::from_secs(5);

pub async fn run(
  rx: mpsc::UnboundedReceiver<Cmd>,
  sess: mpsc::UnboundedSender<super::session::Cmd>,
  http: reqwest::Client,
  out: Out,
) {
  run_at(URL, rx, sess, http, out).await
}

fn connected_line(creds: &Option<Creds>) -> &'static str {
  if creds.is_some() { t("net1.irc.connected") } else { t("net1.irc.connected_ro") }
}

// before the first connect: wait for the session's first identity answer (it always sends one at boot), so a
// stored login connects once, signed in, instead of anonymously and then again. bounded, so a slow or
// unreachable heatsync still gets read-only chat. joins that come meanwhile are kept for the first connect.
// false = the app is closing
async fn boot_wait(
  rx: &mut mpsc::UnboundedReceiver<Cmd>,
  chans: &mut BTreeSet<Box<str>>,
  creds: &mut Option<Creds>,
  out: &Out,
  limit: Duration,
) -> bool {
  let wait = sleep(limit);
  tokio::pin!(wait);
  loop {
    tokio::select! {
      _ = &mut wait => return true,
      cmd = rx.recv() => match cmd {
        Some(Cmd::Login(c)) => {
          *creds = c;
          return true;
        }
        Some(Cmd::Renew(t)) => renew(creds, t),
        Some(Cmd::Send { chan, .. }) => unsent(out, chan, t("net1.irc.reconnecting_unsent")),
        Some(c) => { apply(chans, c); }
        None => return false,
      },
    }
  }
}

async fn run_at(
  url: &str,
  mut rx: mpsc::UnboundedReceiver<Cmd>,
  sess: mpsc::UnboundedSender<super::session::Cmd>,
  http: reqwest::Client,
  out: Out,
) {
  let mut chans = BTreeSet::new();
  let mut creds: Option<Creds> = None;
  if !boot_wait(&mut rx, &mut chans, &mut creds, &out, BOOT_WAIT).await {
    return;
  }
  let mut attempts = 0u32;
  // when we last lost twitch: set once there has been a connection, so the next one fills the gap
  let mut lost: Option<(Instant, i64)> = None;
  // the catch-up of the last gap: ended when the socket drops again, and the gap it left open stays open
  let gap = super::recent::Gap::default();
  let mut owed: Option<(Instant, i64)> = None;
  let mut pending: VecDeque<Sent> = VecDeque::new();
  let mut dupes = Dupes::default();
  loop {
    let mut why = t("net1.irc.unreachable");
    match timeout(HANDSHAKE_LIMIT, ws_connect(url, MAX_FRAME)).await {
      Ok(Ok((ws, _))) => {
        let started = Instant::now();
        // a clean first connect is a quiet success and says nothing. one that follows a drop closes the line that told
        // twitch was down, and a read-only one always says so: it is why a send will not go
        if attempts > 0 || creds.is_none() {
          out.status(connected_line(&creds));
        }
        if let Some(since) = lost.take() {
          let chans: Vec<_> = chans.iter().cloned().collect();
          owed = Some(since);
          tokio::spawn(super::recent::catch_up(
            http.clone(),
            chans,
            catch_limit(gap_since(since) + pulse::DEAD_AFTER),
            out.clone(),
            gap.start(),
          ));
        }
        let end = session(ws, &mut rx, &mut chans, &mut creds, &mut pending, &mut dupes, &out).await;
        crate::util::trace::own(format_args!(
          "irc session end {}",
          match end {
            End::Quit => "quit",
            End::Relogin => "relogin",
            End::Refused(_) => "login refused",
            End::Reconnect => "lost",
          }
        ));
        // a line still waiting on twitch's word when the socket went: say so rather than let it vanish
        unsure(&out, &mut pending);
        // a gap the catch-up never filled is still open: the next one reaches back as far as it began
        gap.stop();
        if gap.filled() {
          owed = None;
        }
        lost = Some(owed.take().unwrap_or_else(|| (Instant::now(), now_ms())));
        match end {
          End::Quit => return,
          End::Relogin => {
            attempts = 0;
            continue;
          }
          End::Refused(token) => {
            let _ = sess.send(super::session::Cmd::ChatRefused(token));
            attempts = 0;
            continue;
          }
          End::Reconnect => why = t("net1.irc.lost"),
        }
        if started.elapsed() >= STABLE {
          attempts = 0;
        }
      }
      Ok(Err(e)) => {
        eprintln!("twitch connect: {e}");
      }
      Err(_) => eprintln!("twitch connect: handshake timed out"),
    }
    attempts += 1;
    let wait = backoff(attempts);
    super::retrying(&out, why, attempts, wait);
    let wait = sleep(wait);
    tokio::pin!(wait);
    loop {
      tokio::select! {
        _ = &mut wait => break,
        cmd = rx.recv() => match cmd {
          Some(Cmd::Login(c)) => {
            creds = c;
            break;
          }
          Some(Cmd::Renew(t)) => renew(&mut creds, t),
          Some(Cmd::Send { chan, .. }) => unsent(&out, chan, t("net1.irc.reconnecting_unsent")),
          Some(c) => { apply(&mut chans, c); }
          None => return,
        },
      }
    }
  }
}

// a renewed token for the login we have (none: nothing to renew)
fn renew(creds: &mut Option<Creds>, token: String) {
  if let Some(c) = creds {
    c.token = token;
  }
}

// each line that was waiting on twitch when the socket died: it may or may not have gone out
fn unsure(out: &Out, pending: &mut VecDeque<Sent>) {
  for p in pending.drain(..) {
    let said: String = p.text.chars().take(60).collect();
    unsent(out, p.chan, &f("net1.irc.dropped_unsent", &[("said", &said)]));
  }
}

fn unsent(out: &Out, chan: Box<str>, why: &str) {
  out.chat(chan, Chat::Msg(Message::system(now_ms(), Platform::Twitch, why)));
}

// what a command changes in the set of rooms we are in
enum Change {
  Join(Box<str>),
  Part(Box<str>),
}

fn apply(chans: &mut BTreeSet<Box<str>>, c: Cmd) -> Option<Change> {
  match c {
    Cmd::Join(ch) if ident::twitch_room(&ch) => chans.insert(ch.clone()).then_some(Change::Join(ch)),
    Cmd::Part(ch) => chans.remove(&ch).then_some(Change::Part(ch)),
    _ => None,
  }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

// runs until the socket ends; `pending` (lines waiting on twitch's word) is the caller's, so what the
// socket took with it can be told to the user
async fn session(
  ws: Socket,
  rx: &mut mpsc::UnboundedReceiver<Cmd>,
  chans: &mut BTreeSet<Box<str>>,
  creds: &mut Option<Creds>,
  pending: &mut VecDeque<Sent>,
  dupes: &mut Dupes,
  out: &Out,
) -> End {
  let (mut tx, mut read) = ws.split();
  let (pass, nick) = match creds {
    Some(c) => (format!("oauth:{}", c.token), c.nick.clone()),
    None => ("SCHMOOPIIE".to_owned(), format!("justinfan{}", 10000 + now_ms() % 80000)),
  };
  let hello =
    vec!["CAP REQ :twitch.tv/tags twitch.tv/commands".to_owned(), format!("PASS {pass}"), format!("NICK {nick}")];
  let mut me_id: Box<str> = "".into();
  crate::util::trace::own(format_args!("irc session start login={} rooms={}", creds.is_some(), chans.len()));
  let (mut heard, mut beat) = (0u32, 0u8);
  // joins go out 20 per window (see joins.rs), on first connect and every reconnect alike
  let mut joins = Joins::default();
  for c in chans.iter() {
    joins.push(c.clone());
  }
  for l in hello {
    if tx.send(Ws::text(l)).await.is_err() {
      return End::Reconnect;
    }
  }
  // read-only: no twitch login, so none of its emotes are yours here
  if creds.is_none() {
    out.send(super::NetEvent::TwitchSubEmotes(Default::default()));
  }
  // twitch pings only every ~5min, so a quiet socket is asked (PING) and, unanswered, dropped (see pulse.rs)
  let mut pulse = Pulse::new(Instant::now());
  let mut tick = interval(pulse::TICK);
  tick.tick().await;
  loop {
    tokio::select! {
      frame = read.next() => {
        let text = match frame {
          Some(Ok(Ws::Text(t))) => t,
          Some(Ok(Ws::Close(_))) | None | Some(Err(_)) => return End::Reconnect,
          Some(Ok(_)) => {
            pulse.hear(Instant::now());
            continue;
          }
        };
        pulse.hear(Instant::now());
        for raw in text.split("\r\n").filter(|l| !l.is_empty()) {
          if let Some(p) = raw.strip_prefix("PING") {
            if tx.send(Ws::text(format!("PONG{p}"))).await.is_err() {
              return End::Reconnect;
            }
            continue;
          }
          let Some(line) = parse(raw) else { continue };
          if line.command == "PRIVMSG" {
            heard += 1;
            // twitch handing our own login's line back on this socket (said on another device)
            if crate::util::trace::on() && line.nick.is_some_and(|n| n.eq_ignore_ascii_case(&nick)) {
              crate::util::trace::own(format_args!(
                "irc own privmsg #{} id={}",
                line.channel().unwrap_or(""),
                line.tag("id").unwrap_or_default()
              ));
            }
          }
          match line.command {
            "RECONNECT" => return End::Reconnect,
            "GLOBALUSERSTATE" => {
              me_id = line.tag("user-id").filter(|u| u.bytes().all(|b| b.is_ascii_digit())).unwrap_or_default().into();
              // the emote sets this login may use: read off twitch, so a login with no account has its subs too
              if let Some(c) = creds.as_ref() {
                let sets = super::twitch_sets::ids(&line.tag("emote-sets").unwrap_or_default());
                tokio::spawn(super::twitch_sets::load(c.token.clone(), super::grant::TWITCH_APP, sets, out.clone()));
              }
            }
            // a bad/expired token: say so and fall back to reading anonymously while the session gets a new one
            "NOTICE" if creds.is_some() && auth_rejected(&line) => {
              out.status(t("net1.irc.login_rejected"));
              return End::Refused(creds.take().map(|c| c.token).unwrap_or_default());
            }
            // our line went through: show it the way others see it
            "USERSTATE" if line.tag("id").is_some() => {
              let ch = line.channel().unwrap_or("");
              if !out.chat(ch.into(), Chat::Mod(can_mod(&line))) || !out.chat(ch.into(), Chat::Sent) {
                return End::Quit;
              }
              if let Some(i) = pending.iter().position(|p| &*p.chan == ch) {
                let Some(p) = pending.remove(i) else { continue };
                let mut m = own_message(&line, &nick, &me_id, &p.text);
                if let Some(r) = &p.reply {
                  m.extra().parent = chain::clean_id(&r.id).unwrap_or_default();
                }
                (m.reply_to, m.reply_text) = p.reply.map(|r| (r.nick, clamp(&r.text, REPLY_TEXT).into())).unzip();
                if !out.chat(p.chan, Chat::Msg(m)) {
                  return End::Quit;
                }
              }
              continue;
            }
            // twitch refused the line (rate limit, duplicate, banned…): its notice is shown, drop the wait
            "NOTICE" if line.tag("msg-id").is_some_and(|id| id.starts_with("msg_")) => {
              if let Some(i) = line.channel().and_then(|ch| pending.iter().position(|p| &*p.chan == ch)) {
                pending.remove(i);
              }
              // the box keeps saying why (model::lock); the notice line itself still goes out below
              let cause = line.tag("msg-id").and_then(|id| crate::model::lock::from_notice(&id, line.trailing().unwrap_or("")));
              if let (Some(c), Some(ch)) = (cause, line.channel())
                && !out.chat(ch.into(), Chat::Lock(c))
              {
                return End::Quit;
              }
            }
            _ => {}
          }
          if let Some((ch, ev)) = to_chat(&line) && !out.chat(ch, ev) {
            return End::Quit;
          }
        }
      }
      cmd = rx.recv() => {
        let line = match cmd {
          None => return End::Quit,
          // anonymous again while already anonymous: nothing to change, no reconnect
          Some(Cmd::Login(None)) if creds.is_none() => continue,
          Some(Cmd::Login(c)) => {
            *creds = c;
            return End::Relogin;
          }
          Some(Cmd::Renew(t)) => {
            renew(creds, t);
            continue;
          }
          Some(Cmd::Send { chan, text, reply, ticket }) => {
            if creds.is_none() {
              unsent(out, chan, t("net1.irc.not_linked"));
              continue;
            }
            let Some(l) = privmsg(&chan, &text, reply.as_ref().map(|r| &*r.id), dupes, ticket) else { continue };
            if pending.len() == MAX_PENDING {
              pending.pop_front();
            }
            pending.push_back(Sent { chan, text, reply });
            l
          }
          Some(c) => match apply(chans, c) {
            Some(Change::Join(ch)) => {
              joins.push(ch);
              continue;
            }
            Some(Change::Part(ch)) if joins.cancel(&ch) => continue,
            Some(Change::Part(ch)) => format!("PART #{ch}"),
            None => continue,
          },
        };
        if line.starts_with("PART") {
          crate::util::trace::own(format_args!("irc {line}"));
        }
        if tx.send(Ws::text(line)).await.is_err() {
          return End::Reconnect;
        }
      }
      _ = sleep_until(joins.due(Instant::now()).unwrap_or_else(Instant::now)), if joins.waiting() => {
        if let Some(l) = joins.take(Instant::now()) {
          crate::util::trace::own(format_args!("irc {l}"));
          if tx.send(Ws::text(l)).await.is_err() {
            return End::Reconnect;
          }
        }
      }
      _ = tick.tick() => {
        beat += 1;
        if beat == 12 {
          crate::util::trace::own(format_args!("irc heard {heard} lines in the last minute"));
          (beat, heard) = (0, 0);
        }
        match pulse.check(Instant::now()) {
          Check::Fine => {}
          Check::Dead => {
            out.status(t("net1.irc.quiet"));
            return End::Reconnect;
          }
          Check::Ask => {
            if tx.send(Ws::text("PING :tmi.twitch.tv")).await.is_err() {
              return End::Reconnect;
            }
          }
        }
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const PRIV: &str = "@badge-info=;badges=moderator/1;color=#0000FF;display-name=X_q;emotes=25:6-10/1902:12-16;first-msg=1;id=abc-123;login=x_q;tmi-sent-ts=1700000000000 :x_q!x_q@x_q.tmi.twitch.tv PRIVMSG #fo_one :hello Kappa Keepo";

  #[test]
  fn userstate_badges_say_if_we_moderate() {
    let st = |b: &str| format!("@badges={b};color=#fff;display-name=Me :tmi.twitch.tv USERSTATE #fo_one");
    for (b, want) in [("moderator/1,subscriber/6", true), ("broadcaster/1", true), ("subscriber/6", false), ("", false)]
    {
      let raw = st(b);
      let l = parse(&raw).unwrap();
      let (_, ev) = to_chat(&l).unwrap();
      assert!(matches!(ev, Chat::Mod(x) if x == want), "{b}");
    }
  }

  // a real history line: valueless tags (`flags`, `emotes`) sit around the ones we read
  #[test]
  fn valueless_tags_do_not_hide_the_user_id() {
    let raw = "@flags;subscriber=1;first-msg=0;rm-received-ts=1793376500527;display-name=en_demo1;emotes;color=#FF0000;turbo=0;tmi-sent-ts=1793376500347;user-type;mod=0;badge-info=subscriber/55;user-id=10000003;badges=subscriber/2048,ewc-2026-diamond/1;id=2f3d789f;room-id=10000002;historical=1 :en_demo1!en_demo1@en_demo1.tmi.twitch.tv PRIVMSG #nl_demo1 :watching the mentalist";
    let l = parse(raw).unwrap();
    let (_, Chat::Msg(m)) = to_chat(&l).unwrap() else { panic!() };
    assert_eq!(&*m.user_id, "10000003");
  }

  // every tag is the server's word (and /api/recent-messages goes through the same parser): names and ids are cut
  #[test]
  fn hostile_names_and_ids_are_clamped() {
    let long = "é".repeat(400);
    let raw = format!(
      "@display-name={long};id={long};reply-parent-display-name={long};login=x_q :x_q!x_q@x_q.tmi.twitch.tv PRIVMSG #fo_one :hi"
    );
    let l = parse(&raw).unwrap();
    let (_, Chat::Msg(m)) = to_chat(&l).unwrap() else { panic!() };
    assert!(m.nick.len() <= 100 && !m.nick.is_empty(), "{}", m.nick.len());
    assert!(m.id.len() <= 128 && !m.id.is_empty(), "{}", m.id.len());
    assert!(m.reply_to.as_ref().is_some_and(|n| n.len() <= 100));
  }

  fn msg_of(raw: &str) -> Message {
    let l = parse(raw).unwrap();
    let (_, Chat::Msg(m)) = to_chat(&l).unwrap() else { panic!("not a message") };
    m
  }

  fn extra(m: &Message) -> Extra {
    m.x.as_deref().cloned().unwrap_or_default()
  }

  const HEAD: &str = ":bob!bob@bob.tmi.twitch.tv PRIVMSG #fo_one :hello";

  // shared chat: a line from the partner's room names it; the same line in its own room only carries its id
  #[test]
  fn shared_chat_names_the_partner_room_and_keeps_the_source_id() {
    let x = extra(&msg_of(&format!("@room-id=111;source-room-id=222;source-id=abc-123;id=m1 {HEAD}")));
    assert_eq!((&*x.shared, &*x.source), ("222", "abc-123"));
    let own = extra(&msg_of(&format!("@room-id=222;source-room-id=222;source-id=abc-123 {HEAD}")));
    assert_eq!((&*own.shared, &*own.source), ("", "abc-123"), "its own room: no chip, but the same id to dedupe on");
    // a plain line carries nothing at all
    assert!(msg_of(&format!("@room-id=111;id=m1 {HEAD}")).x.is_none());
    // hostile: a room id that is not a number, a huge one, an id with control characters
    for room in ["x7", "", "12\\s3", &"9".repeat(21), "../../etc"] {
      let m = msg_of(&format!("@room-id=111;source-room-id={room};source-id=ok {HEAD}"));
      assert_eq!(&*extra(&m).shared, "", "{room:?}");
    }
    let m = msg_of(&format!("@room-id=1;source-room-id=2;source-id={} {HEAD}", "a".repeat(129)));
    assert_eq!(&*extra(&m).source, "", "a source id is a uuid, not a page");
    // a shared-chat sub rides the same tags
    let raw = "@room-id=111;source-room-id=222;msg-id=sharedchatnotice;source-msg-id=resub;system-msg=x\\sresubbed :tmi.twitch.tv USERNOTICE #fo_one";
    assert_eq!(&*extra(&msg_of(raw)).shared, "222");
  }

  // power-ups: a gigantified last emote, and a message effect named by animation-id
  #[test]
  fn power_ups_are_read_from_the_tags_and_bounded() {
    let giant = extra(&msg_of(&format!("@msg-id=gigantified-emote-message {HEAD}")));
    assert!(giant.giant && giant.fx.is_empty());
    let fx = |tags: &str| extra(&msg_of(&format!("@{tags} {HEAD}"))).fx;
    assert_eq!(&*fx("msg-id=animated-message;animation-id=rainbow-eclipse"), "rainbow-eclipse");
    assert_eq!(&*fx("msg-id=animated-message;animation-id=cosmic-abyss"), "cosmic-abyss");
    assert_eq!(&*fx("msg-id=animated-message"), "effect", "the ext's name for an effect with none");
    // an effect's name is a few lowercase words: anything else is just `effect`
    for bad in ["Simmer", "has\\sspace", "a\\:b", "../x", "🔥", &"a".repeat(33)] {
      assert_eq!(&*fx(&format!("msg-id=animated-message;animation-id={bad}")), "effect", "{bad:?}");
    }
    // the effect needs its msg-id; the tag alone is nothing
    assert_eq!(&*fx("animation-id=simmer"), "");
    assert!(!extra(&msg_of(&format!("@msg-id=highlighted-message {HEAD}"))).giant);
  }

  #[test]
  fn an_intro_and_a_returning_chatter_are_marked() {
    let x = extra(&msg_of(&format!("@msg-id=user-intro {HEAD}")));
    assert!(x.intro && !x.returning);
    let x = extra(&msg_of(&format!("@returning-chatter=1 {HEAD}")));
    assert!(x.returning && !x.intro);
    assert!(msg_of(&format!("@returning-chatter=0 {HEAD}")).x.is_none());
    // first-msg stays the flag the edge and the label hang on
    assert!(msg_of(&format!("@first-msg=1 {HEAD}")).has(flag::FIRST));
  }

  // the ticket rides before the dup-bypass char on a repeat, and a line with no room for it goes plain
  #[test]
  fn a_ticket_goes_before_the_dup_bypass_char_and_never_pushes_a_line_over() {
    let mut d = Dupes::default();
    let put = |wire: &str, n| ticket::put(wire, n);
    assert_eq!(privmsg("c", "hi", None, &mut d, Some(12345)), Some(format!("PRIVMSG #c :{}", put("hi", 12345))));
    let again = privmsg("c", "hi", None, &mut d, Some(12345)).unwrap();
    assert_eq!(again, format!("PRIVMSG #c :{}", put("hi \u{E0000}", 12345)));
    assert!(again.ends_with(" \u{E0000}") && again.contains(" \u{e0100}\u{e0133}\u{e0169}"), "{again:?}");
    let full = "x".repeat(MAX_SEND - 3);
    let l = privmsg("c", &full, None, &mut Dupes::default(), Some(5)).unwrap();
    assert!(!l.contains('\u{e0100}') && l.chars().count() < 600, "496 + 4 > 500: plain, never cut");
    let l = privmsg("c", &"x".repeat(MAX_SEND - 4), None, &mut Dupes::default(), Some(5)).unwrap();
    assert!(l.contains('\u{e0100}'), "it fits exactly");
  }

  #[test]
  fn parses_privmsg() {
    let l = parse(PRIV).unwrap();
    assert_eq!(l.command, "PRIVMSG");
    assert_eq!(l.nick, Some("x_q"));
    assert_eq!(l.params, vec!["#fo_one", "hello Kappa Keepo"]);
    let (ch, Chat::Msg(m)) = to_chat(&l).unwrap() else { panic!() };
    assert_eq!(&*ch, "fo_one");
    assert_eq!(&*m.nick, "X_q");
    assert_eq!(m.ts, 1700000000000);
    assert!(m.has(flag::FIRST));
    assert_eq!(m.emotes.len(), 2);
    assert_eq!(&*m.badges[0].0, "moderator");
    let (r, url) = &m.emotes[0];
    assert_eq!(&m.body[r.start as usize..r.end as usize], "Kappa");
    assert!(url.contains("/v2/25/"));
    // the color arrives as sent: the view lifts it (or not) when it draws
    assert_eq!(m.color, 0x0000ff);
  }

  #[test]
  fn emote_positions_are_code_points() {
    let body = "😂 Kappa";
    let e = twitch_emotes("25:2-6", body);
    assert_eq!(&body[e[0].0.start as usize..e[0].0.end as usize], "Kappa");
  }

  #[test]
  fn hostile_emote_tag() {
    assert!(twitch_emotes("25:9-99,5-2,x-y/:/../:0-1", "hi").is_empty());
    let max = usize::MAX;
    assert!(twitch_emotes(&format!("25:0-{max},{max}-{max}"), "hi").is_empty(), "no overflow");
  }

  #[test]
  fn a_line_shows_at_most_fifty_twitch_emotes() {
    let body = "Kappa ".repeat(120);
    let tag = format!("25:{}", (0..120).map(|i| format!("{}-{}", i * 6, i * 6 + 4)).collect::<Vec<_>>().join(","));
    let e = twitch_emotes(&tag, &body);
    assert_eq!(e.len(), super::super::relay::MAX_EMOTES);
    assert!(e.windows(2).all(|w| w[0].0.start < w[1].0.start), "the first fifty by position");
  }

  #[test]
  fn twitch_turning_a_login_down_is_told_from_chat() {
    let notice = |s: &str| format!(":tmi.twitch.tv NOTICE * :{s}");
    for said in ["Login authentication failed", "Improperly formatted auth", "Login unsuccessful", "Invalid NICK"] {
      let raw = notice(said);
      assert!(auth_rejected(&parse(&raw).unwrap()), "{said}");
    }
    // a room's own notice that happens to mention a login is not twitch refusing ours
    let room = ":tmi.twitch.tv NOTICE #c :Login authentication failed";
    assert!(!auth_rejected(&parse(room).unwrap()));
    let other = notice("This room is now in slow mode");
    assert!(!auth_rejected(&parse(&other).unwrap()));
  }

  #[test]
  fn a_catch_up_asks_for_more_the_longer_chat_was_gone() {
    assert_eq!(catch_limit(Duration::from_secs(0)), 100);
    assert_eq!(catch_limit(Duration::from_secs(30)), 300);
    assert_eq!(catch_limit(Duration::from_secs(86_400)), super::super::recent::LIMIT);
  }

  // restart, reconnect, sleep, lost network: the lid shut for 30 minutes, and the monotonic clock saw a second of it
  #[test]
  fn a_gap_asleep_counts_by_the_wall_clock_so_the_catch_up_asks_for_the_whole_of_it() {
    use crate::util::time::set_now;
    set_now(1_800_000_000_000);
    let lost = (Instant::now(), now_ms());
    set_now(1_800_000_000_000 + 30 * 60_000);
    let gap = gap_since(lost);
    assert!(gap >= Duration::from_secs(1800), "{gap:?}");
    assert_eq!(catch_limit(gap + pulse::DEAD_AFTER), 800.min(super::super::recent::LIMIT));
    // a short drop is what it was, and a clock set back is no negative
    set_now(1_800_000_000_000 + 5_000);
    assert!(gap_since(lost) < Duration::from_secs(60));
    set_now(1_700_000_000_000);
    assert!(gap_since(lost) < Duration::from_secs(60));
  }

  #[test]
  fn lines_waiting_on_twitch_when_the_socket_died_say_so() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let mut pending: VecDeque<Sent> = VecDeque::new();
    pending.push_back(Sent { chan: "x_q".into(), text: "hello chat".into(), reply: None });
    pending.push_back(Sent { chan: "fo_one".into(), text: "x".repeat(300), reply: None });
    unsure(&out, &mut pending);
    assert!(pending.is_empty());
    let lines: Vec<(Box<str>, String)> = rx
      .try_iter()
      .filter_map(|e| match e {
        crate::net::NetEvent::Chat(ch, Chat::Msg(m)) => Some((ch, m.body.to_string())),
        _ => None,
      })
      .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(&*lines[0].0, "x_q");
    assert_eq!(lines[0].1, "twitch dropped, so this may not have sent: hello chat");
    assert!(lines[1].1.len() < 120, "a long line is cut: {}", lines[1].1.len());
  }

  #[test]
  fn action_and_unescape() {
    let l = parse("@display-name=A\\sB :a!a@a PRIVMSG #c :\x01ACTION waves\x01").unwrap();
    let (_, Chat::Msg(m)) = to_chat(&l).unwrap() else { panic!() };
    assert_eq!(m.kind, Kind::Action);
    assert_eq!(&*m.body, "waves");
    assert_eq!(&*m.nick, "A B");
  }

  #[test]
  fn a_reply_carries_its_parents_words() {
    let raw =
      "@reply-parent-display-name=wo_one;reply-parent-msg-body=is\\sthis\\son;id=1 :b!b@b PRIVMSG #c :@wo_one yes";
    let (_, Chat::Msg(m)) = to_chat(&parse(raw).unwrap()).unwrap() else { panic!() };
    assert_eq!((m.reply_to.as_deref(), m.reply_text.as_deref()), (Some("wo_one"), Some("is this on")));
    let long = format!("@reply-parent-display-name=w;reply-parent-msg-body={} :b!b@b PRIVMSG #c :x", "a".repeat(5000));
    let (_, Chat::Msg(m)) = to_chat(&parse(&long).unwrap()).unwrap() else { panic!() };
    assert_eq!(m.reply_text.map(|t| t.len()), Some(REPLY_TEXT), "bounded");
  }

  #[test]
  fn a_reply_keeps_the_ids_of_its_chain_bounded() {
    let raw = "@reply-parent-msg-id=p-1;reply-thread-parent-msg-id=r-0;id=1 :b!b@b PRIVMSG #c :hi";
    let (_, Chat::Msg(m)) = to_chat(&parse(raw).unwrap()).unwrap() else { panic!() };
    let x = m.x.unwrap();
    assert_eq!((&*x.parent, &*x.root), ("p-1", "r-0"));
    let long = format!("@reply-parent-msg-id={};id=1 :b!b@b PRIVMSG #c :hi", "a".repeat(chain::ID_MAX + 1));
    let (_, Chat::Msg(m)) = to_chat(&parse(&long).unwrap()).unwrap() else { panic!() };
    assert!(m.x.is_none(), "an overlong id is dropped");
    let (_, Chat::Msg(m)) = to_chat(&parse("@id=1 :b!b@b PRIVMSG #c :hi").unwrap()).unwrap() else { panic!() };
    assert!(m.x.is_none(), "plain chat pays nothing");
  }

  #[test]
  fn clears() {
    let l = parse("@ban-duration=600 :tmi.twitch.tv CLEARCHAT #c :baduser").unwrap();
    assert!(matches!(to_chat(&l), Some((_, Chat::ClearUser { secs: Some(600), .. }))));
    let l = parse(":tmi.twitch.tv CLEARCHAT #c").unwrap();
    assert!(matches!(to_chat(&l), Some((_, Chat::ClearAll))));
    let l = parse("@login=x;target-msg-id=abc :tmi.twitch.tv CLEARMSG #c :bad").unwrap();
    assert!(matches!(to_chat(&l), Some((_, Chat::ClearMsg(id, _))) if &*id == "abc"));
  }

  #[test]
  fn an_unban_notice_names_who_it_lifts() {
    let l =
      parse("@msg-id=unban_success :tmi.twitch.tv NOTICE #c :Bob is no longer banned from this chat room.").unwrap();
    assert!(matches!(to_chat(&l), Some((_, Chat::Unban(w, _))) if &*w == "bob"));
    let l = parse("@msg-id=untimeout_success :tmi.twitch.tv NOTICE #c :bob is no longer timed out in this chat room.")
      .unwrap();
    assert!(matches!(to_chat(&l), Some((_, Chat::Unban(..)))));
    let l = parse("@msg-id=slow_off :tmi.twitch.tv NOTICE #c :This room is no longer in slow mode.").unwrap();
    assert!(matches!(to_chat(&l), Some((_, Chat::Msg(_)))));
  }

  // a room that takes only followers: the refusal line says where to follow, as words with the page in them
  #[test]
  fn a_followers_only_notice_names_the_page_to_follow_on() {
    for id in ["msg_followersonly", "msg_followersonly_followed", "msg_followersonly_zero"] {
      let raw = format!("@msg-id={id} :tmi.twitch.tv NOTICE #Zq_7 :This room is in followers-only mode.");
      let Some((_, Chat::Msg(m))) = to_chat(&parse(&raw).unwrap()) else { panic!("{id}") };
      assert!(m.body.ends_with(" · follow on twitch: https://www.twitch.tv/zq_7"), "{id}: {}", m.body);
    }
    // any other refusal is as it was
    let l = parse("@msg-id=msg_subsonly :tmi.twitch.tv NOTICE #zq_7 :subs only").unwrap();
    let Some((_, Chat::Msg(m))) = to_chat(&l) else { panic!() };
    assert!(!m.body.contains("https://"), "{}", m.body);
  }

  #[test]
  fn usernotice_without_body_is_system() {
    let l = parse("@system-msg=x\\sraided;login=x;display-name=X :tmi.twitch.tv USERNOTICE #c").unwrap();
    let (_, Chat::Msg(m)) = to_chat(&l).unwrap() else { panic!() };
    assert_eq!(m.kind, Kind::System);
    assert_eq!(&*m.body, "x raided");
  }

  // each twitch event row says what it is by color (ext noticeKind); a cheer carries its bits
  #[test]
  fn usernotices_say_what_kind_of_event_they_are() {
    let kind = |id: &str, extra: &str| {
      let raw = format!("@msg-id={id};{extra}system-msg=x;login=a;display-name=A :tmi.twitch.tv USERNOTICE #c");
      let (_, Chat::Msg(m)) = to_chat(&parse(&raw).unwrap()).unwrap() else { panic!() };
      (m.notice(), m.kind)
    };
    assert_eq!(kind("resub", ""), (Notice::Sub, Kind::System));
    assert_eq!(kind("submysterygift", "").0, Notice::Sub);
    assert_eq!(kind("raid", "").0, Notice::Raid);
    assert_eq!(kind("bitsbadgetier", "").0, Notice::Bits);
    for id in ["modiversary", "mod-anniversary", "mod_anniversary"] {
      assert_eq!(kind(id, "msg-param-months=6;").0, Notice::ModAnniv, "{id}");
    }
    assert_eq!(kind("viewermilestone", "msg-param-category=watch-streak;").0, Notice::Streak);
    assert_eq!(kind("viewermilestone", "").0, Notice::Milestone);
    assert_eq!(kind("sharedchatnotice", "source-msg-id=subgift;").0, Notice::Sub);
    assert_eq!(kind("ritual", "").0, Notice::Plain);
    // a resub with words stays the person's line, the event above it
    let raw = "@msg-id=resub;system-msg=A\\ssubscribed;login=a :tmi.twitch.tv USERNOTICE #c :hype";
    let (_, Chat::Msg(m)) = to_chat(&parse(raw).unwrap()).unwrap() else { panic!() };
    assert_eq!((m.kind, m.notice(), &*m.body), (Kind::Chat, Notice::Sub, "hype"));
    // an announcement has no system words: it stays the person's line, the chip says what it is (layout)
    let raw = "@msg-id=announcement;login=a :tmi.twitch.tv USERNOTICE #c :listen up";
    let (_, Chat::Msg(m)) = to_chat(&parse(raw).unwrap()).unwrap() else { panic!() };
    assert_eq!((m.kind, m.notice(), m.system.as_deref(), &*m.body), (Kind::Chat, Notice::Announce, None, "listen up"));
    let bits = |tag: &str| {
      let raw = format!("@bits={tag};id=1 :a!a@a PRIVMSG #c :Cheer100 gg");
      let (_, Chat::Msg(m)) = to_chat(&parse(&raw).unwrap()).unwrap() else { panic!() };
      m.x.map_or(0, |x| x.bits)
    };
    assert_eq!(bits("100"), 100);
    assert_eq!((bits("-5"), bits("x"), bits("99999999999")), (0, 0, 0));
    let (_, Chat::Msg(m)) = to_chat(&parse(PRIV).unwrap()).unwrap() else { panic!() };
    assert!(m.x.is_none(), "plain chat pays nothing");
  }

  // someone's redeem with words: their own line under the ext's label
  #[test]
  fn a_redeem_is_labelled_and_stays_their_line() {
    let raw = "@custom-reward-id=0b2a-11;id=9;login=bob :bob!bob@bob PRIVMSG #c :play the song";
    let (_, Chat::Msg(m)) = to_chat(&parse(raw).unwrap()).unwrap() else { panic!() };
    assert_eq!((m.kind, m.notice(), m.system.as_deref()), (Kind::Chat, Notice::Redeem, Some("◆ channel point redeem")));
    assert_eq!(&*m.body, "play the song");
  }

  // twitch's "highlight my message" reward: a real PRIVMSG (names and ids redacted) with no reward id on it,
  // only msg-id=highlighted-message. 210 of 31714 twitch lines in a 15 minute capture. the ext puts its
  // highlight label over the line (main-messages.js mc_main_highlighted); the app filled the row teal and
  // said nothing, so nobody could tell why the row was teal
  #[test]
  fn a_highlighted_message_is_labelled_and_stays_their_line() {
    let raw = "@badge-info=;badges=;color=#00FF7F;display-name=Redacted1;emotes=;first-msg=0;flags=;id=00000000-0000-4000-8000-000000000001;mod=0;msg-id=highlighted-message;returning-chatter=0;room-id=1;subscriber=0;tmi-sent-ts=1795877951585;turbo=0;user-id=2;user-type= :redacted1!redacted1@redacted1.tmi.twitch.tv PRIVMSG #redacted2 :wwwww";
    let (_, Chat::Msg(m)) = to_chat(&parse(raw).unwrap()).unwrap() else { panic!() };
    assert_eq!((m.kind, m.system.as_deref()), (Kind::Chat, Some("highlighted message")));
    assert!(m.has(flag::HIGHLIGHTED), "still the teal row");
    assert_eq!(&*m.body, "wwwww");
    // a reward that also names itself keeps the redeem label: the ext shows one or the other, redeem first
    let both = raw.replace("msg-id=highlighted-message", "msg-id=highlighted-message;custom-reward-id=0b2a-11");
    let (_, Chat::Msg(m)) = to_chat(&parse(&both).unwrap()).unwrap() else { panic!() };
    assert_eq!(m.system.as_deref(), Some("◆ channel point redeem"));
  }

  #[test]
  fn garbage_does_not_panic() {
    for s in ["", "@", ":", "@a=b", ":x", "PRIVMSG", "@;; :x PRIVMSG #", "PRIVMSG #c"] {
      if let Some(l) = parse(s) {
        let _ = to_chat(&l);
      }
    }
  }

  #[test]
  fn send_line_is_one_command() {
    assert_eq!(
      privmsg("fo_one", "hi\r\nJOIN #x", None, &mut Dupes::default(), None).as_deref(),
      Some("PRIVMSG #fo_one :hi  JOIN #x")
    );
    assert_eq!(
      privmsg("fo_one", "yo", Some("abc-1"), &mut Dupes::default(), None).as_deref(),
      Some("@reply-parent-msg-id=abc-1 PRIVMSG #fo_one :yo")
    );
    assert_eq!(
      privmsg("fo_one", "yo", Some("a b;x=1"), &mut Dupes::default(), None).as_deref(),
      Some("PRIVMSG #fo_one :yo")
    );
    assert_eq!(privmsg("fo_one", "   ", None, &mut Dupes::default(), None), None);
    assert_eq!(privmsg("Bad Chan", "x", None, &mut Dupes::default(), None), None);
  }

  #[test]
  fn repeat_goes_out_tagged_and_shows_clean() {
    let mut d = Dupes::default();
    assert_eq!(privmsg("c", "hi", None, &mut d, None).as_deref(), Some("PRIVMSG #c :hi"));
    let l = privmsg("c", "hi", None, &mut d, None).unwrap();
    assert_eq!(l, "PRIVMSG #c :hi \u{E0000}");
    // the line as twitch (or history) hands it back: shown without the tag
    let raw = format!("@id=1 :a!a@a {}", l);
    let m = match to_chat(&parse(&raw).unwrap()).unwrap().1 {
      Chat::Msg(m) => m,
      _ => panic!("msg"),
    };
    assert_eq!(&*m.body, "hi");
    let raw = "@id=2 :a!a@a PRIVMSG #c :\u{1}ACTION waves \u{E0000}\u{1}";
    let m = match to_chat(&parse(raw).unwrap()).unwrap().1 {
      Chat::Msg(m) => m,
      _ => panic!("msg"),
    };
    assert_eq!((&*m.body, m.kind), ("waves", Kind::Action));
    assert_eq!(privmsg("c", "hi", None, &mut d, None).as_deref(), Some("PRIVMSG #c :hi"));
  }

  // captured live (anonymous, read-only): a gif-keyboard line says only its caption, `gifs` names the picture
  #[test]
  fn a_gif_keyboard_line_carries_its_picture() {
    let cap = "[Angry Music Video GIF by Korn]";
    let raw = format!(
      "@id=1;gifs=0-30|laZ|https://media4.giphy.com/media/laZ/giphy.gif?cid=1&ep=v1_gifs_search :a!a@a PRIVMSG #c :{cap}"
    );
    let m = match to_chat(&parse(&raw).unwrap()).unwrap().1 {
      Chat::Msg(m) => m,
      _ => panic!("msg"),
    };
    assert_eq!(&*m.body, cap);
    let g = m.x.as_ref().and_then(|x| x.gif.as_ref()).expect("a picture");
    assert_eq!((&*g.text, &*g.url), (cap, "https://media4.giphy.com/media/laZ/giphy.gif"));
    // no tag, no picture; a tag naming a host we do not trust is no picture either
    let plain = format!("@id=2 :a!a@a PRIVMSG #c :{cap}");
    let evil = format!("@id=3;gifs=0-30|laZ|https://evil.example/a.gif :a!a@a PRIVMSG #c :{cap}");
    for r in [plain, evil] {
      let Chat::Msg(m) = to_chat(&parse(&r).unwrap()).unwrap().1 else { panic!("msg") };
      assert!(m.x.as_ref().and_then(|x| x.gif.as_ref()).is_none());
    }
  }

  // a signed-out sender's picks ride the line as a ticket (net::ticket): the row never shows it, copies and
  // searches never see it, and the number stays on the row for the lookup
  #[test]
  fn a_ticketed_line_reads_clean_and_keeps_its_ticket() {
    let tk = "\u{E0100}\u{E0133}\u{E0169}";
    let go = |raw: &str| match to_chat(&parse(raw).unwrap()).unwrap().1 {
      Chat::Msg(m) => m,
      _ => panic!("msg"),
    };
    let m = go(&format!("@id=1 :a!a@a PRIVMSG #c :okayga {tk} \u{E0000}"));
    assert_eq!((&*m.body, m.x.as_ref().and_then(|x| x.ticket)), ("okayga", Some(12345)));
    let m = go(&format!("@id=2 :a!a@a PRIVMSG #c :\u{1}ACTION waves {tk} \u{E0000}\u{1}"));
    assert_eq!((&*m.body, m.kind, m.x.as_ref().and_then(|x| x.ticket)), ("waves", Kind::Action, Some(12345)));
    let m = go(&format!("@id=3;reply-parent-msg-id=p;reply-parent-msg-body=hey\\s{tk} :a!a@a PRIVMSG #c :@b yo"));
    assert_eq!(m.reply_text.as_deref(), Some("hey"), "a quoted ticketed line is quoted clean");
    for m in [m, go("@id=4 :a!a@a PRIVMSG #c :plain words")] {
      assert!(!m.body.chars().any(|c| ('\u{E0000}'..='\u{E01EF}').contains(&c)), "nothing invisible reaches the ui");
    }
    assert_eq!(go("@id=5 :a!a@a PRIVMSG #c :plain words").x.map(|x| x.ticket), None);
  }
}

#[cfg(test)]
#[path = "irc_boot/tests.rs"]
mod boot_tests;
