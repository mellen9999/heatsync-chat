// twitch whispers and heatsync dms (ext whispers.js): one chronological timeline of everything said
// to and by you, `hh:mm [T] you ► them: text` (`[H]` for a dm). the server keeps whispers (it holds the
// EventSub subscription) and pushes `whisper:new`; sends go through /api/twitch/whisper. dms are
// `dm:new` pushes and POST /api/dm. pure: parsing, dedupe, caps, row text
use super::ident;
use crate::i18n::{f, t};
use std::collections::{HashSet, VecDeque};

use serde_json::Value;

use super::color;
use super::mark::Mark;
use super::message::{Extra, HsEmote, Kind, Message, Platform, Seg, flag};
use crate::ui::theme;
use crate::util::time::{now_ms, parse_iso};

// the ext keeps 500 read + 500 unread; one ring of 500 here
pub const MAX: usize = 500;
pub(super) const MAX_TEXT: usize = 2000;
const MAX_SEEN: usize = 2000;
// a local echo and the server's copy of the same send land within this of each other
const ECHO_MS: i64 = 120_000;
// the same whisper arriving twice by different roads lands this close together (the ext pairs them at 15s)
const TWIN_MS: i64 = 15_000;

fn digits_only(s: &str) -> bool {
  !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

// where one conversation's older messages start: the server's `nextCursor` of the page last read, None
// once its first message is held. one per conversation, kept by the app, handed back to ask the next page
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pager {
  pub who: Who,
  pub cursor: Option<Box<str>>,
}

// the longest cursor the server takes (z.string().max(256)); it is base64 and nothing else
const MAX_CURSOR: usize = 256;

// a conversation read's `nextCursor`: only a base64 word within the server's bound, and not when the read
// said there is no more
pub fn cursor_of(v: &Value) -> Option<Box<str>> {
  if v.get("hasMore").and_then(Value::as_bool) == Some(false) {
    return None;
  }
  let c = v.get("nextCursor").and_then(Value::as_str)?;
  let ok = (1..=MAX_CURSOR).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b));
  ok.then(|| c.into())
}

// which wire a conversation rides (the ext keys them `twitch:` / `hs:`). the same digits can be a
// twitch id and a heatsync id, so a person is always (via, id)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
  Twitch,
  Heatsync,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
  pub via: Via,
  // twitch user id (digits) or heatsync user id. empty = not resolved yet
  pub id: Box<str>,
  pub login: Box<str>,
  pub name: Box<str>,
  pub color: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
  // twitch whispers permission missing: re-link with the whispers pack
  Relink,
  // the same for the sign-in kept on this machine (no heatsync login): ctrl-l asks twitch for it once
  Scope,
  // not logged in on heatsync
  Auth,
  // dms need a follow both ways: the login to follow first
  Follow(Box<str>),
  Server,
  Other(Box<str>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
  Sent,
  Pending,
  Failed(Fail),
}

#[derive(Clone, Debug)]
pub struct Whisper {
  pub key: u64,
  // the server's id, for dedupe. empty on a local echo
  pub ext: Box<str>,
  pub ts: i64,
  pub out: bool,
  pub who: Who,
  pub text: Box<str>,
  pub status: Status,
  // the emotes the dm's words are, as the server holds them (a heatsync dm only: what we shipped, or what came with
  // it): they draw the row on both sides. a twitch whisper has none
  pub refs: Box<[HsEmote]>,
}

impl Whisper {
  // the one id of this dm, for heatsync's send-once rule (^[A-Za-z0-9-]{1,64}$): fixed by the row, so every
  // retry of the row carries it and the server stores the line once; a new dm is a new row
  pub fn send_id(&self) -> String {
    format!("hsc-dm-{}-{}", self.ts, self.key)
  }

  // the id heatsync gave a dm of yours (digits), the one it can take back. a twitch whisper, a dm from them and
  // a send heatsync has not answered yet have none
  pub fn dm_id(&self) -> Option<&str> {
    let id =
      self.ext.strip_prefix("dm").filter(|d| (1..=20).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))?;
    (self.out && self.who.via == Via::Heatsync).then_some(id)
  }
}

#[derive(Default)]
pub struct Timeline {
  list: VecDeque<Whisper>,
  seen: HashSet<Box<str>>,
  seen_order: VecDeque<Box<str>>,
  next: u64,
  // /r target: the last person involved in a whisper, either direction (ext lastWhisperKey)
  pub last: Option<Who>,
}

pub(super) fn clean(s: &str, max: usize) -> String {
  crate::util::blank(s).take(max).collect::<String>().trim().to_string()
}

pub fn digits(v: Option<&Value>) -> Option<Box<str>> {
  let s = match v? {
    Value::String(s) => s.clone(),
    Value::Number(n) => n.to_string(),
    _ => return None,
  };
  (1..=20).contains(&s.len()).then_some(s).filter(|s| s.bytes().all(|b| b.is_ascii_digit())).map(Into::into)
}

pub(super) fn text_of(v: &Value, k: &str) -> Option<String> {
  v.get(k).and_then(Value::as_str).map(|s| clean(s, 100)).filter(|s| !s.is_empty())
}

// the colour a whisper row stores for a name: readable, or white when the server sent none
fn color_of(v: &Value, k: &str) -> u32 {
  v.get(k).and_then(Value::as_str).and_then(color::parse_hex).map_or(theme::fg(), color::readable)
}

// a `whisper:new` frame or one row of GET /api/whispers/:id. `me` is our twitch id (0 = unknown);
// `other` fills in the person for rows that carry no name of theirs (sent by us)
pub fn parse(v: &Value, me: u64, other: Option<&Who>) -> Option<Whisper> {
  let from = digits(v.get("from_twitch_id"))?;
  let to = digits(v.get("to_twitch_id"));
  let out = me != 0 && *from == *me.to_string();
  let text = clean(v.get("content").and_then(Value::as_str)?, MAX_TEXT);
  if text.is_empty() {
    return None;
  }
  let who = if out {
    let id = to.or_else(|| other.map(|o| o.id.clone()))?;
    let login = text_of(v, "to_twitch_login").map(|l| l.to_lowercase());
    let login: Box<str> = login.map_or_else(|| other.map_or("".into(), |o| o.login.clone()), Into::into);
    let name = other.map_or_else(|| login.clone(), |o| o.name.clone());
    Who { via: Via::Twitch, id, login, name, color: other.map_or(theme::fg(), |o| o.color) }
  } else {
    let login: Box<str> = text_of(v, "from_twitch_login").unwrap_or_default().to_lowercase().into();
    let name = text_of(v, "from_twitch_display")
      .or_else(|| text_of(v, "from_display_name"))
      .map_or_else(|| login.clone(), Into::into);
    Who { via: Via::Twitch, id: from, login, name, color: color_of(v, "from_color") }
  };
  let ext: Box<str> = v
    .get("external_message_id")
    .and_then(Value::as_str)
    .filter(|s| !s.is_empty() && s.len() <= 64)
    .map(String::from)
    .or_else(|| digits(v.get("id")).map(|d| format!("db{d}")))
    .unwrap_or_default()
    .into();
  let ts = v.get("created_at").and_then(Value::as_str).and_then(parse_iso).unwrap_or_else(now_ms);
  Some(Whisper { key: 0, ext, ts, out, who, text: text.into(), status: Status::Sent, refs: Box::default() })
}

// a heatsync user id: digits, or the kick_ / yt_ namespaced forms (server PLATFORM_USER_ID_REGEX)
pub fn user_id(v: Option<&Value>) -> Option<Box<str>> {
  let s = match v? {
    Value::String(s) => s.clone(),
    Value::Number(n) => n.to_string(),
    _ => return None,
  };
  ident::slug(&s, 64).then(|| s.into())
}

// a dm's key in the list: the server's id marked as a dm (a twitch whisper's id can be the same digits)
pub fn dm_key(id: &str) -> Box<str> {
  format!("dm{id}").into()
}

// the key of the dm a frame names by `id`
pub fn dm_ext(id: Option<&Value>) -> Option<Box<str>> {
  user_id(id).map(|d| dm_key(&d))
}

// a `dm:new` frame (`other` None: from them, to us) or one row of GET /api/dm/:userId, where `other`
// is the person the conversation is with: a row they sent is theirs, anything else we sent
pub fn parse_dm(v: &Value, other: Option<&Who>) -> Option<Whisper> {
  let from = user_id(v.get("from_user_id"))?;
  let text = clean(v.get("content").and_then(Value::as_str)?, MAX_TEXT);
  if text.is_empty() {
    return None;
  }
  let out = other.is_some_and(|o| *o.id != *from);
  let who = match other {
    Some(o) => o.clone(),
    None => {
      let name = text_of(v, "from_display_name")?;
      Who {
        via: Via::Heatsync,
        id: from,
        login: name.to_lowercase().into(),
        name: name.into(),
        color: color_of(v, "from_color"),
      }
    }
  };
  let ext = dm_ext(v.get("id")).unwrap_or_default();
  let ts = v.get("created_at").and_then(Value::as_str).and_then(parse_iso).unwrap_or_else(now_ms);
  let refs = super::post::refs_of(v.get("emote_refs"));
  Some(Whisper { key: 0, ext, ts, out, who, text: text.into(), status: Status::Sent, refs })
}

// `whisper:sent`: a whisper of yours, said on the site or another device, which names the person by twitch id
// alone (the app fills in who they are from a conversation it already shows). no id of the row, no echo
pub fn sent(v: &Value) -> Option<Whisper> {
  let id = digits(v.get("to_twitch_id"))?;
  let ext: Box<str> = format!("db{}", digits(v.get("id"))?).into();
  let text = clean(v.get("content").and_then(Value::as_str)?, MAX_TEXT);
  if text.is_empty() {
    return None;
  }
  let ts = v.get("created_at").and_then(Value::as_str).and_then(parse_iso).unwrap_or_else(now_ms);
  let who = Who { via: Via::Twitch, id, login: "".into(), name: "".into(), color: theme::fg() };
  Some(Whisper { key: 0, ext, ts, out: true, who, text: text.into(), status: Status::Sent, refs: Box::default() })
}

// `dm:sent`: the same for a heatsync dm of yours, by the person's heatsync id
pub fn sent_dm(v: &Value) -> Option<Whisper> {
  let to = Who {
    via: Via::Heatsync,
    id: user_id(v.get("to_user_id"))?,
    login: "".into(),
    name: "".into(),
    color: theme::fg(),
  };
  parse_dm(v, Some(&to)).filter(|w| w.out && !w.ext.is_empty())
}

impl Timeline {
  fn mark(&mut self, k: Box<str>) -> bool {
    if !self.seen.insert(k.clone()) {
      return false;
    }
    self.seen_order.push_back(k);
    if self.seen_order.len() > MAX_SEEN
      && let Some(old) = self.seen_order.pop_front()
    {
      self.seen.remove(&old);
    }
    true
  }

  pub fn is_empty(&self) -> bool {
    self.list.is_empty()
  }

  #[cfg(test)]
  pub fn len(&self) -> usize {
    self.list.len()
  }

  // the ring is full: a page of older messages would only push its own oldest rows back out
  pub fn is_full(&self) -> bool {
    self.list.len() >= MAX
  }

  pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, Whisper> {
    self.list.iter()
  }

  // a person we already know the id of, from any whisper or dm with them
  pub fn known(&self, via: Via, login: &str) -> Option<Who> {
    self
      .list
      .iter()
      .rev()
      .find(|w| w.who.via == via && *w.who.login == *login && !w.who.id.is_empty())
      .map(|w| w.who.clone())
  }

  // a person this timeline already shows, by id: their name and colour, for a frame that carries the id alone
  pub fn person(&self, via: Via, id: &str) -> Option<Who> {
    self
      .list
      .iter()
      .rev()
      .find(|w| w.who.via == via && *w.who.id == *id && !w.who.login.is_empty())
      .map(|w| w.who.clone())
  }

  pub fn get(&self, key: u64) -> Option<&Whisper> {
    self.list.iter().find(|w| w.key == key)
  }

  // the server's copy of a whisper (live push or history). returns the stored one and whether it
  // is new; a duplicate (already seen, or the server's echo of a send we showed) is None
  pub fn add(&mut self, mut w: Whisper) -> Option<&Whisper> {
    if !w.ext.is_empty() {
      // our own send comes back in history: it is the local echo, now with its server id
      if w.out
        && let Some(e) = self.list.iter_mut().find(|e| {
          e.out
            && e.ext.is_empty()
            && e.who.via == w.who.via
            && e.who.id == w.who.id
            && e.text == w.text
            && (e.ts - w.ts).abs() < ECHO_MS
        })
      {
        e.ext = w.ext.clone();
        self.mark(w.ext);
        return None;
      }
      if !self.mark(w.ext.clone()) {
        return None;
      }
    }
    // the same whisper by another road (the server holds an eventsub copy and one with no twitch id, or a
    // numeric one): one row, and it keeps the id that is missing
    if !w.out && w.who.via == Via::Twitch {
      let shape = |e: &str| {
        if e.is_empty() {
          0
        } else if e.strip_prefix("db").is_some_and(digits_only) {
          1
        } else {
          2
        }
      };
      let want = shape(&w.ext);
      if let Some(e) = self.list.iter_mut().find(|e| {
        !e.out
          && e.who.via == Via::Twitch
          && e.who.id == w.who.id
          && e.text == w.text
          && (e.ts - w.ts).abs() <= TWIN_MS
          && (want == 0 || shape(&e.ext) != want)
      }) {
        if e.ext.is_empty() && !w.ext.is_empty() {
          e.ext = w.ext;
        }
        return None;
      }
    }
    self.next += 1;
    w.key = self.next;
    // history arrives oldest-first after live ones may exist: keep time order
    let at = self.list.iter().rposition(|x| x.ts <= w.ts).map_or(0, |i| i + 1);
    if !w.out {
      self.last = Some(w.who.clone());
    }
    self.list.insert(at, w);
    if self.list.len() > MAX {
      self.list.pop_front();
      // older than everything we keep: it was the one dropped
      return at.checked_sub(1).and_then(|i| self.list.get(i));
    }
    self.list.get(at)
  }

  // heatsync answered a send of ours with its id: the row keeps it (once), and the server's own copy of the
  // send, in a later history read, is then a repeat. true = the row took it
  pub fn stamp(&mut self, key: u64, ext: Box<str>) -> bool {
    let Some(w) = self.list.iter_mut().find(|w| w.key == key && w.ext.is_empty()) else { return false };
    w.ext = ext.clone();
    self.mark(ext);
    true
  }

  // a dm heatsync took down (by either of you, on any client): its row leaves. the id stays seen, so a late
  // copy of it never brings it back. true = a row went
  pub fn drop_ext(&mut self, ext: &str) -> bool {
    let before = self.list.len();
    self.list.retain(|w| !(w.who.via == Via::Heatsync && *w.ext == *ext));
    self.mark(ext.into());
    self.list.len() != before
  }

  // a name's heatsync colour changed (`profile:color`): their rows wear it. the keys of the rows that changed
  pub fn recolor(&mut self, logins: &[Box<str>], rgb: u32) -> Vec<u64> {
    let mut keys = Vec::new();
    let one = |who: &mut Who| {
      let hit = who.color != rgb && logins.iter().any(|l| l.eq_ignore_ascii_case(&who.login));
      if hit {
        who.color = rgb;
      }
      hit
    };
    for w in &mut self.list {
      if one(&mut w.who) {
        keys.push(w.key);
      }
    }
    if let Some(l) = &mut self.last {
      one(l);
    }
    keys
  }

  // a send of ours, shown at once as pending
  pub fn push_out(&mut self, who: Who, text: &str, refs: Box<[HsEmote]>) -> &Whisper {
    self.next += 1;
    let w = Whisper {
      key: self.next,
      ext: "".into(),
      ts: now_ms(),
      out: true,
      who: who.clone(),
      text: text.into(),
      status: Status::Pending,
      refs,
    };
    self.last = Some(who);
    self.list.push_back(w);
    if self.list.len() > MAX {
      self.list.pop_front();
    }
    self.list.back().expect("just pushed")
  }

  // the send settled; a resolved person fills in the id/name the echo lacked
  pub fn settle(&mut self, key: u64, status: Status, who: Option<Who>) -> Option<&Whisper> {
    let w = self.list.iter_mut().find(|w| w.key == key)?;
    w.status = status;
    if let Some(p) = who {
      w.who = p.clone();
      if self.last.as_ref().is_some_and(|l| l.via == p.via && l.login == p.login) {
        self.last = Some(p);
      }
    }
    Some(&*w)
  }

  // make a failed send pending again; the text goes out as before
  pub fn retry(&mut self, key: u64) -> Option<&Whisper> {
    let w = self.list.iter_mut().find(|w| w.key == key && matches!(w.status, Status::Failed(_)))?;
    w.status = Status::Pending;
    Some(&*w)
  }
}

pub fn row_id(key: u64) -> Box<str> {
  format!("w{key}").into()
}

pub fn key_of(row: &str) -> Option<u64> {
  row.strip_prefix('w')?.parse().ok()
}

// ext failure text (locale mc_whisper_*)
// a history read is only for the login that asked for it; a live push (no epoch) is always current
pub fn current(tag: Option<u32>, now: u32) -> bool {
  tag.is_none_or(|t| t == now)
}

pub fn fail_text(fail: &Fail) -> String {
  match fail {
    Fail::Relink => t("chat2.whisper.relink").into(),
    Fail::Scope => t("app.reapprove").into(),
    Fail::Auth => t("chat2.whisper.auth").into(),
    Fail::Follow(login) => f("chat2.whisper.follow", &[("login", login)]),
    Fail::Server => t("chat2.whisper.server").into(),
    Fail::Other(e) => e.to_string(),
  }
}

// `hide`: streamer mode keeps the words off the row (who and when stay)
pub fn message(w: &Whisper, hide: bool, me: u64) -> Message {
  // the arrow is plain text in either direction, as the site draws it (orange is the [H] mark's alone)
  let arrow = theme::fg();
  // "you" is the whisper's cyan, as the inline row, the extension and the terminal say it
  let named = color::whisper_name(w.who.color, &w.who.login, &w.who.name);
  let (to_name, to_ink) =
    if w.out { (w.who.name.clone(), named) } else { (t("chat2.whisper.you").into(), theme::cyan()) };
  let mut body = if hide { super::streamer::hidden().to_string() } else { w.text.to_string() };
  let mut flags = if w.out { flag::BRAND } else { flag::HIGHLIGHTED };
  match &w.status {
    Status::Sent => {}
    Status::Pending => body.push_str(" …"),
    Status::Failed(fail) => {
      flags = flag::ALERT;
      let how = match fail {
        Fail::Relink => t("chat2.whisper.relink_enter").to_string(),
        Fail::Scope => fail_text(fail),
        other => f("chat2.whisper.retry", &[("why", &fail_text(other))]),
      };
      body.push_str(&format!(" ⚠ {how}"));
    }
  }
  let mk = match w.who.via {
    Via::Twitch => Mark::Twitch,
    Via::Heatsync => Mark::Heatsync,
  };
  let (brand, ink) = (mk.tag_sp(), mk.ink());
  let mut m = Message::system(w.ts, Platform::Twitch, "");
  m.kind = Kind::Chat;
  m.id = row_id(w.key);
  m.flags = flags;
  m.login = w.who.login.clone();
  // their paint rides on the name; your own side reads "you"
  if !w.out {
    m.user_id = w.who.id.clone();
  }
  m.nick = if w.out { t("chat2.whisper.you").into() } else { w.who.name.clone() };
  m.color = if w.out { theme::cyan() } else { named };
  m.body = body.into();
  // the words the dm's own refs name draw as sent (not behind streamer mode's hidden body, which has no words)
  if !hide {
    m.hs = w.refs.clone();
  }
  m.x = Some(Box::new(Extra {
    chan: "".into(),
    // your own lines read your emotes as you: nothing else on them says who you are (the name is "you")
    sender: if w.out { me } else { 0 },
    head: Box::new([Seg { text: brand.into(), ink, bold: true }]),
    branded: true,
    tail: Box::new([
      Seg { text: " ".into(), ink: arrow, bold: true },
      // the arrow alone is drawn big: big spaces round it read as a hole in the line
      Seg { text: theme::WHISPER_ARROW.into(), ink: arrow | crate::ui::text::Ink::BIG, bold: true },
      Seg { text: " ".into(), ink: arrow, bold: true },
      Seg { text: to_name.to_string().into(), ink: to_ink, bold: true },
    ]),
    edge: 0,
    paint: None,
    pic: None,
    late: false,
    held: None,
    // a whisper's words are cyan here too, both ways, as on the inline row (src/app/whispers.rs) and the site
    words: theme::cyan(),
    ..Extra::default()
  }));
  m
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cmd {
  // /w user [text] or /dm user [text]: with no text it only opens the conversation
  To(Via, Box<str>, Option<String>),
  // /r text
  Reply(String),
  // /w, /dm or /r with nothing usable
  Usage,
}

pub fn command(line: &str) -> Option<Cmd> {
  let line = line.trim();
  let (head, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
  let rest = rest.trim();
  match head.to_ascii_lowercase().as_str() {
    "/w" | "/whisper" | "/dm" => {
      let via = if head.eq_ignore_ascii_case("/dm") { Via::Heatsync } else { Via::Twitch };
      let (user, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
      let user = user.trim_start_matches('@');
      // a whisper goes to a twitch name. a dm's name is checked against its tab's platform where it is sent
      // (a kick name has `-`, a youtube one anything): here it only has to be one plain word
      let word = (1..=100).contains(&user.chars().count()) && !user.chars().any(char::is_control);
      if !(if via == Via::Heatsync { word } else { ident::twitch_login(user) }) {
        return Some(Cmd::Usage);
      }
      let text = text.trim();
      Some(Cmd::To(via, user.to_ascii_lowercase().into(), (!text.is_empty()).then(|| text.to_string())))
    }
    // (/reply is the feed's: model/postcmd.rs takes it first, wherever the box is)
    "/r" => Some(if rest.is_empty() { Cmd::Usage } else { Cmd::Reply(rest.to_string()) }),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn live(id: &str, from: &str, text: &str, ts: &str) -> Value {
    json!({"external_message_id": id, "from_twitch_id": from, "from_twitch_login": "Bob", "from_twitch_display": "Bob",
      "to_twitch_id": "1", "to_twitch_login": "me", "from_color": "#ff0000", "content": text, "created_at": ts})
  }

  #[test]
  fn reply_is_the_feeds_word_and_r_the_whispers() {
    assert_eq!(command("/r hi"), Some(Cmd::Reply("hi".into())));
    assert_eq!(command("/r"), Some(Cmd::Usage));
    assert_eq!(command("/reply hi"), None);
    assert_eq!(crate::model::postcmd::command("/reply hi"), Some(crate::model::postcmd::Cmd::Re("hi".into())));
  }

  #[test]
  fn a_dm_takes_any_plain_name_and_a_whisper_only_a_twitch_one() {
    assert_eq!(command("/dm some-name hi"), Some(Cmd::To(Via::Heatsync, "some-name".into(), Some("hi".into()))));
    assert_eq!(command("/dm @a.b"), Some(Cmd::To(Via::Heatsync, "a.b".into(), None)));
    assert_eq!(command("/w some-name hi"), Some(Cmd::Usage), "twitch has no dash");
    assert_eq!(command("/w Bob hi"), Some(Cmd::To(Via::Twitch, "bob".into(), Some("hi".into()))));
    assert_eq!(command("/dm"), Some(Cmd::Usage));
  }

  #[test]
  fn a_cursor_is_the_servers_base64_word_or_nothing() {
    let page = |c: Value| json!({"nextCursor": c});
    assert_eq!(cursor_of(&page(json!("eyJ0cyI6IjEifQ=="))).as_deref(), Some("eyJ0cyI6IjEifQ=="));
    assert_eq!(cursor_of(&json!({"nextCursor": "abc", "hasMore": true})).as_deref(), Some("abc"));
    assert_eq!(cursor_of(&json!({"nextCursor": "abc", "hasMore": false})), None, "the read says it is the end");
    for bad in [json!(null), json!(""), json!(5), json!("a b"), json!("a/../b?x"), json!("é"), json!("a".repeat(257))]
    {
      assert_eq!(cursor_of(&page(bad.clone())), None, "{bad}");
    }
    assert_eq!(cursor_of(&json!({})), None);
    assert!(cursor_of(&page(json!("a".repeat(256)))).is_some());
  }

  #[test]
  fn parses_a_push_and_a_history_row() {
    let w = parse(&live("a1", "42", "hey\nthere", "2026-10-30T10:00:00.000Z"), 0, None).unwrap();
    assert!(!w.out);
    assert_eq!((&*w.who.id, &*w.who.login, &*w.who.name), ("42", "bob", "Bob"));
    assert_eq!(&*w.text, "hey there");
    assert_eq!(&*w.ext, "a1");
    // a row we sent: other person comes from the `to` side
    let mut row = live("a2", "1", "yo", "2026-10-30T10:01:00.000Z");
    row["to_twitch_id"] = json!(42);
    row["to_twitch_login"] = json!("Bob");
    let w = parse(&row, 1, None).unwrap();
    assert!(w.out);
    assert_eq!((&*w.who.id, &*w.who.login), ("42", "bob"));
    // hostile shapes
    for bad in [
      json!({}),
      json!({"from_twitch_id": "x", "content": "a"}),
      json!({"from_twitch_id": "5", "content": "  "}),
      json!({"from_twitch_id": "5"}),
      json!({"from_twitch_id": {"a": 1}, "content": "a"}),
    ] {
      assert!(parse(&bad, 0, None).is_none(), "{bad}");
    }
    let long = json!({"from_twitch_id": "5", "content": "x".repeat(9000)});
    assert_eq!(parse(&long, 0, None).unwrap().text.len(), MAX_TEXT);
    let evil = json!({"from_twitch_id": "5", "content": "a", "from_twitch_display": "x\u{7}y", "external_message_id": "z".repeat(100)});
    let w = parse(&evil, 0, None).unwrap();
    assert_eq!(&*w.who.name, "x y");
    assert!(w.ext.starts_with("db") || w.ext.is_empty());
  }

  fn row_sent(id: i64, to: &str, text: &str) -> Value {
    json!({"id": id, "sender_user_id": "9", "from_twitch_id": "1", "to_twitch_id": to, "content": text,
      "from_display_name": "Me", "created_at": "2026-12-13T10:00:00.000Z"})
  }

  // a whisper or dm of yours said somewhere else comes back to every socket of yours, naming the person by id
  // alone: it is read as yours, keyed by its row id, and nothing without an id of its row or of the person is
  #[test]
  fn a_send_echoed_from_another_device_is_yours_and_keyed_by_its_row() {
    let w = sent(&row_sent(91, "42", "hey\nyou")).expect("a whisper of yours");
    assert!(w.out);
    assert_eq!((w.who.via, &*w.who.id, &*w.ext, &*w.text), (Via::Twitch, "42", "db91", "hey you"));
    assert_eq!(w.status, Status::Sent);
    for bad in [
      json!({}),
      json!({"to_twitch_id": "42", "content": "x"}),
      json!({"id": 3, "content": "x"}),
      json!({"id": 3, "to_twitch_id": "4 2", "content": "x"}),
      json!({"id": 3, "to_twitch_id": "42", "content": "  "}),
      json!({"id": 3, "to_twitch_id": "42"}),
      json!({"id": "x", "to_twitch_id": "42", "content": "x"}),
    ] {
      assert!(sent(&bad).is_none(), "{bad}");
    }
    let dm = json!({"id": 9, "from_user_id": "5", "to_user_id": "7", "content": "yo",
      "created_at": "2026-12-13T10:00:00.000Z", "emote_refs": {}});
    let w = sent_dm(&dm).expect("a dm of yours");
    assert!(w.out);
    assert_eq!((w.who.via, &*w.who.id, &*w.ext), (Via::Heatsync, "7", "dm9"));
    for bad in
      [json!({}), json!({"from_user_id": "5", "to_user_id": "7", "content": "yo"}), json!({"id": 9, "content": "yo"})]
    {
      assert!(sent_dm(&bad).is_none(), "{bad}");
    }
  }

  // the person an echo names is found among the rows already shown, on the wire it came by; the echo of a send
  // this device made is no second row (the row it drew takes the server's id), and one seen twice is one row
  #[test]
  fn an_echo_finds_its_person_among_the_rows_and_never_doubles_a_send() {
    let mut t = Timeline::default();
    assert!(t.person(Via::Twitch, "42").is_none(), "nothing shown: nobody known");
    t.add(parse(&live("a1", "42", "hi", "2026-12-13T09:00:00.000Z"), 1, None).unwrap());
    let bob = t.person(Via::Twitch, "42").expect("bob is shown");
    assert_eq!((&*bob.login, &*bob.name), ("bob", "Bob"));
    assert!(t.person(Via::Heatsync, "42").is_none(), "the same digits on the other wire are someone else");
    assert!(t.person(Via::Twitch, "43").is_none());
    // said from the phone: drawn once
    let mut echo = sent(&row_sent(91, "42", "from my phone")).unwrap();
    echo.who = bob.clone();
    assert!(t.add(echo.clone()).is_some());
    assert!(t.add(echo).is_none(), "the same frame again");
    // said here: the pending row takes the id and the echo adds nothing
    let key = t.push_out(bob.clone(), "from here", Box::default()).key;
    let mut echo = sent(&row_sent(92, "42", "from here")).unwrap();
    echo.who = bob;
    echo.ts = t.get(key).unwrap().ts;
    assert!(t.add(echo).is_none());
    assert_eq!(&*t.get(key).unwrap().ext, "db92");
    assert_eq!(t.len(), 3);
  }

  #[test]
  fn timeline_dedupes_orders_and_caps() {
    let mut t = Timeline::default();
    let a = parse(&live("a1", "42", "one", "2026-10-30T10:00:00.000Z"), 1, None).unwrap();
    let b = parse(&live("a2", "42", "two", "2026-10-30T10:05:00.000Z"), 1, None).unwrap();
    assert!(t.add(b.clone()).is_some());
    // older history slots in front; a repeat is dropped
    assert!(t.add(a.clone()).is_some());
    assert!(t.add(a).is_none());
    assert_eq!(t.list.iter().map(|w| &*w.text).collect::<Vec<_>>(), ["one", "two"]);
    assert_eq!(t.last.as_ref().map(|w| &*w.login), Some("bob"));
    for i in 0..MAX + 20 {
      let mut w = b.clone();
      w.ext = format!("x{i}").into();
      w.ts += i as i64;
      t.add(w);
    }
    assert_eq!(t.len(), MAX);
  }

  // the server can hold one whisper twice (its eventsub copy and one with no twitch id, or a numeric one): the
  // two reads of it are one row, as in the ext. the same road repeating itself is a real repeat
  #[test]
  fn one_whisper_that_comes_by_two_roads_is_one_row() {
    let at = "2026-10-30T10:00:00.000Z";
    let later = "2026-10-30T10:00:03.000Z";
    let read = |id: &str, from: &str, text: &str, ts: &str| {
      let mut v = live(id, from, text, ts);
      if id.is_empty() {
        v.as_object_mut().unwrap().remove("external_message_id");
      }
      parse(&v, 1, None).unwrap()
    };
    // a copy with no id, then the one with the twitch id: one row, and it takes the id
    let mut t = Timeline::default();
    assert!(t.add(read("", "42", "red dot is enough", at)).is_some());
    assert!(t.add(read("0a1b-uuid", "42", "red dot is enough", later)).is_none());
    assert_eq!(t.len(), 1);
    assert_eq!(&*t.iter().next().unwrap().ext, "0a1b-uuid");
    // the id first, the bare copy after, a numeric copy too
    let mut t = Timeline::default();
    assert!(t.add(read("0a1b-uuid", "42", "hi", at)).is_some());
    assert!(t.add(read("", "42", "hi", later)).is_none());
    assert!(t.add(read("db77", "42", "hi", later)).is_none());
    assert_eq!(t.len(), 1);
    // two different ids are two whispers, even the same words a moment apart
    assert!(t.add(read("other-uuid", "42", "hi", later)).is_some());
    assert_eq!(t.len(), 2);
    // another person, other words, or a long gap are other whispers
    assert!(t.add(read("", "43", "hi", later)).is_some());
    assert!(t.add(read("", "42", "hi there", later)).is_some());
    assert!(t.add(read("", "42", "hi", "2026-10-30T10:05:00.000Z")).is_some());
    assert_eq!(t.len(), 5);
  }

  #[test]
  fn a_send_and_its_history_copy_are_one_row() {
    let mut t = Timeline::default();
    let who = Who { via: Via::Twitch, id: "42".into(), login: "bob".into(), name: "Bob".into(), color: 0xff0000 };
    let key = t.push_out(who.clone(), "hello", Box::default()).key;
    assert!(matches!(t.get(key).unwrap().status, Status::Pending));
    t.settle(key, Status::Sent, None);
    let mut row = live("s9", "1", "hello", "2026-10-30T10:00:00.000Z");
    row["to_twitch_id"] = json!("42");
    let mut w = parse(&row, 1, Some(&who)).unwrap();
    w.ts = t.get(key).unwrap().ts + 500;
    assert!(t.add(w).is_none());
    assert_eq!(t.len(), 1);
    assert_eq!(&*t.get(key).unwrap().ext, "s9");
    // failing then retrying
    let k2 = t.push_out(who, "again", Box::default()).key;
    assert!(t.retry(k2).is_none());
    t.settle(k2, Status::Failed(Fail::Auth), None);
    assert!(t.retry(k2).is_some());
  }

  // the server's pattern for a send id (site: SEND_ID_RE)
  fn server_ok(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
  }

  #[test]
  fn a_dm_retried_after_a_failure_keeps_its_send_id() {
    let who = Who { via: Via::Heatsync, id: "9".into(), login: "bob".into(), name: "Bob".into(), color: 0xff0000 };
    let mut t = Timeline::default();
    let k = t.push_out(who, "hi", Box::default()).key;
    let first = t.get(k).unwrap().send_id();
    t.settle(k, Status::Failed(Fail::Server), None);
    let again = t.retry(k).unwrap().send_id();
    assert_eq!(first, again);
    assert!(server_ok(&first));
  }

  #[test]
  fn two_dms_get_two_send_ids() {
    let who = Who { via: Via::Heatsync, id: "9".into(), login: "bob".into(), name: "Bob".into(), color: 0xff0000 };
    let mut t = Timeline::default();
    let a = t.push_out(who.clone(), "same", Box::default()).send_id();
    let b = t.push_out(who, "same", Box::default()).send_id();
    assert_ne!(a, b);
  }

  #[test]
  fn rows_read_like_the_ext() {
    let who = Who { via: Via::Twitch, id: "42".into(), login: "bob".into(), name: "Bob".into(), color: 0xff0000 };
    let mut w = Whisper {
      key: 7,
      ext: "".into(),
      ts: 1,
      out: true,
      who,
      text: "hi".into(),
      status: Status::Pending,
      refs: Box::default(),
    };
    let m = message(&w, false, 0);
    assert_eq!((&*m.id, &*m.nick, &*m.body), ("w7", "you", "hi …"));
    assert!(m.user_id.is_empty(), "your own side is just \"you\": no paint");
    assert!(m.has(flag::BRAND) && !m.has(flag::ALERT));
    let x = m.x.unwrap();
    assert_eq!(&*x.tail[3].text, "Bob");
    assert_eq!(&*x.tail[1].text, theme::WHISPER_ARROW);
    assert_eq!(theme::WHISPER_ARROW, "\u{25BA}", "the big solid pointer, not the thin arrow");
    assert_eq!(x.tail[1].ink & 0xff_ffff, theme::fg(), "the arrow is plain text, not orange");
    assert!(
      x.tail[1].ink & crate::ui::text::Ink::BIG != 0,
      "the arrow is drawn big: at the text size it was a hairline"
    );
    assert!(x.tail[0].ink & crate::ui::text::Ink::BIG == 0, "its spaces are not");
    w.status = Status::Failed(Fail::Relink);
    let m = message(&w, false, 0);
    assert!(m.has(flag::ALERT) && m.body.contains("re-link"));
    w.out = false;
    w.status = Status::Sent;
    assert_eq!(&*message(&w, false, 0).user_id, "42", "their name wears their paint");
    let m = message(&w, false, 0);
    assert_eq!(m.x.as_ref().unwrap().tail[1].ink & 0xff_ffff, theme::fg(), "and not cyan the other way");
    assert!(m.has(flag::HIGHLIGHTED));
    assert_eq!(&*m.nick, "Bob");
    let x = m.x.unwrap();
    assert_eq!(&*x.tail[3].text, "you");
    assert_eq!(x.tail[3].ink & 0xff_ffff, theme::cyan(), "\"you\" is the whisper's cyan, as on the inline row");
    assert_eq!(key_of("w7"), Some(7));
    assert_eq!(key_of("x7"), None);
  }

  #[test]
  fn slash_commands() {
    let w = Via::Twitch;
    assert_eq!(command("/w Bob hello there"), Some(Cmd::To(w, "bob".into(), Some("hello there".into()))));
    assert_eq!(command("/w @bob"), Some(Cmd::To(w, "bob".into(), None)));
    assert_eq!(command("/whisper bob  hi"), Some(Cmd::To(w, "bob".into(), Some("hi".into()))));
    assert_eq!(command("/dm @Bob yo"), Some(Cmd::To(Via::Heatsync, "bob".into(), Some("yo".into()))));
    assert_eq!(command("/DM bob"), Some(Cmd::To(Via::Heatsync, "bob".into(), None)));
    assert_eq!(command("/dm"), Some(Cmd::Usage));
    assert_eq!(command("/w"), Some(Cmd::Usage));
    assert_eq!(command("/w bad-name hi"), Some(Cmd::Usage));
    assert_eq!(command("/r thanks"), Some(Cmd::Reply("thanks".into())));
    assert_eq!(command("/r"), Some(Cmd::Usage));
    assert_eq!(command("/wow"), None);
    assert_eq!(command("hello"), None);
  }

  fn hs_who() -> Who {
    Who { via: Via::Heatsync, id: "77".into(), login: "amy".into(), name: "Amy".into(), color: 0x00ff00 }
  }

  #[test]
  fn parses_a_dm_push_and_history_rows() {
    let push = json!({"id": "9", "from_user_id": "77", "to_user_id": "1", "from_display_name": "Amy",
      "from_color": "#00ff00", "content": "hi\nthere", "created_at": "2026-10-30T10:00:00.000Z"});
    let w = parse_dm(&push, None).unwrap();
    assert!(!w.out && w.who.via == Via::Heatsync);
    assert_eq!((&*w.who.id, &*w.who.login, &*w.who.name, &*w.text, &*w.ext), ("77", "amy", "Amy", "hi there", "dm9"));
    // history: the row they sent is theirs, ours is out, both under the conversation's person
    let mine = json!({"id": 10, "from_user_id": "1", "to_user_id": "77", "content": "yo"});
    let w = parse_dm(&mine, Some(&hs_who())).unwrap();
    assert!(w.out && &*w.who.id == "77" && &*w.who.name == "Amy");
    assert!(!parse_dm(&push, Some(&hs_who())).unwrap().out);
    // namespaced ids pass, junk does not
    assert!(parse_dm(&json!({"from_user_id": "kick_123", "from_display_name": "K", "content": "a"}), None).is_some());
    let big = "9".repeat(80);
    for bad in [
      json!({}),
      json!({"from_user_id": "77", "content": "a"}),
      json!({"from_user_id": "77", "from_display_name": "A", "content": "  "}),
      json!({"from_user_id": "77", "from_display_name": "A"}),
      json!({"from_user_id": "a/b", "from_display_name": "A", "content": "a"}),
      json!({"from_user_id": big, "from_display_name": "A", "content": "a"}),
      json!({"from_user_id": {"a": 1}, "from_display_name": "A", "content": "a"}),
      json!({"from_user_id": "", "from_display_name": "A", "content": "a"}),
    ] {
      assert!(parse_dm(&bad, None).is_none(), "{bad}");
    }
    let long = json!({"from_user_id": "77", "from_display_name": "A", "content": "x".repeat(9000)});
    assert_eq!(parse_dm(&long, None).unwrap().text.len(), MAX_TEXT);
    let evil = json!({"from_user_id": "77", "from_display_name": "x\u{7}y", "content": "a", "id": {"z": 1}});
    let w = parse_dm(&evil, None).unwrap();
    assert_eq!((&*w.who.name, &*w.ext), ("x y", ""));
  }

  #[test]
  fn a_dm_and_a_whisper_with_the_same_id_are_different_people() {
    let mut t = Timeline::default();
    let mut tw = hs_who();
    tw.via = Via::Twitch;
    t.push_out(tw, "whisper", Box::default());
    t.push_out(hs_who(), "dm", Box::default());
    let w =
      parse_dm(&json!({"id": "1", "from_user_id": "77", "from_display_name": "Amy", "content": "dm"}), None).unwrap();
    assert!(t.add(w).is_some());
    assert_eq!(t.known(Via::Heatsync, "amy").map(|w| w.via), Some(Via::Heatsync));
    assert_eq!(t.known(Via::Twitch, "amy").map(|w| w.via), Some(Via::Twitch));
    assert!(t.known(Via::Heatsync, "bob").is_none());
    // /r points at the dm
    assert_eq!(t.last.as_ref().map(|w| w.via), Some(Via::Heatsync));
  }

  #[test]
  fn dm_rows_wear_the_heatsync_mark() {
    let w = Whisper {
      key: 3,
      ext: "".into(),
      ts: 1,
      out: true,
      who: hs_who(),
      text: "hi".into(),
      status: Status::Failed(Fail::Follow("amy".into())),
      refs: Box::default(),
    };
    let m = message(&w, false, 0);
    let x = m.x.unwrap();
    assert_eq!(&*x.head[0].text, "", "a heatsync-only line names no chat: no [H]");
    assert!(m.body.contains("/follow amy"));
  }

  fn dm_of(key: u64, ext: &str, out: bool) -> Whisper {
    Whisper {
      key,
      ext: ext.into(),
      ts: 1,
      out,
      who: hs_who(),
      text: "hi".into(),
      status: Status::Sent,
      refs: Box::default(),
    }
  }

  #[test]
  fn only_your_own_dm_with_its_server_id_can_be_taken_back() {
    assert_eq!(dm_of(1, "dm42", true).dm_id(), Some("42"));
    // theirs, not yet stamped, a twitch whisper's id, or an id that is not digits
    assert_eq!(dm_of(1, "dm42", false).dm_id(), None);
    assert_eq!(dm_of(1, "", true).dm_id(), None);
    assert_eq!(dm_of(1, "db42", true).dm_id(), None);
    assert_eq!(dm_of(1, "dm../x", true).dm_id(), None);
    let mut twitch = dm_of(1, "dm42", true);
    twitch.who.via = Via::Twitch;
    assert_eq!(twitch.dm_id(), None);
    assert_eq!(dm_key("42"), "dm42".into());
  }

  #[test]
  fn a_dm_the_server_took_down_leaves_the_list_and_stays_gone() {
    let mut t = Timeline::default();
    t.add(dm_of(0, "dm1", false)).unwrap();
    t.add(dm_of(0, "dm2", true)).unwrap();
    assert!(!t.drop_ext("dm9"), "nothing by that id");
    assert!(t.drop_ext("dm2"));
    assert_eq!(t.len(), 1);
    assert!(!t.drop_ext("dm2"), "already gone");
    // a late copy of it (a replay, an older history read) does not bring it back
    assert!(t.add(dm_of(0, "dm2", true)).is_none());
    assert_eq!(t.len(), 1);
    // a twitch whisper that happens to carry such an id is not a dm
    let mut whisper = dm_of(0, "dm5", false);
    whisper.who.via = Via::Twitch;
    t.add(whisper).unwrap();
    assert!(!t.drop_ext("dm5"));
    assert_eq!(t.len(), 2);
  }

  #[test]
  fn a_send_learns_its_server_id_and_its_history_copy_is_no_second_row() {
    let mut t = Timeline::default();
    let key = t.push_out(hs_who(), "hi", Box::default()).key;
    assert!(t.stamp(key, dm_key("7")));
    assert_eq!(t.get(key).unwrap().ext, dm_key("7"));
    assert!(!t.stamp(key, dm_key("8")), "the first id stays");
    assert!(!t.stamp(key + 99, dm_key("9")), "no such row");
    // the server's copy comes back in history: the same row
    let mut copy = dm_of(0, "dm7", true);
    copy.who = hs_who();
    assert!(t.add(copy).is_none());
    assert_eq!(t.len(), 1);
  }

  #[test]
  fn a_history_from_an_older_login_is_dropped() {
    assert!(current(None, 3));
    assert!(current(Some(3), 3));
    assert!(!current(Some(2), 3));
  }
}
