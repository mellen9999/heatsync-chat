// a sender's pick, told to the room (`chat:refs`): heatsync files what a heatsync sender's line was SENT with the
// moment it witnesses the line, and tells the room, keyed by message id like `chat:origin` and `chat:gif`:
// `{type:'chat:refs', platform, channel, messageId, refs:{word:{p,id,url?,z?,a?|gone}}}`. the record is the line's
// pick, the emote law's top tier: it draws over the room's emote of the same name. before this a live line drew
// the room's emote until a reload, because only history knew the pick. never matched by words
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{origins, recent};
use crate::model::hsorigin::room;
use crate::model::ident;
use crate::model::message::{HsEmote, Platform};

// lines whose pick came before the line did
const HELD: usize = 300;
// picks told ahead of a line (no message id yet), how many wait and for how long
const AHEAD: usize = 200;
const AHEAD_WAIT: Duration = Duration::from_secs(30);

// one `chat:refs`: the room, the line (its message id) and the line's picks
#[derive(Debug)]
pub struct Frame {
  pub platform: Platform,
  pub key: Box<str>,
  pub id: Box<str>,
  pub picks: Box<[HsEmote]>,
  // told ahead of its line: no message id yet, the sender's login and the hash of the exact words name the line
  pub ahead: Option<Ahead>,
}

#[derive(Debug)]
pub struct Ahead {
  pub user: Box<str>,
  pub th: Box<str>,
}

// FNV-1a over the UTF-16 units of the words, joined to their count: `7.1f225w9` for "KEKW gm" (heatsync's
// shared/pending-refs-key.ts, the same vectors)
pub fn pending_key(text: &str) -> String {
  let (mut h, mut n) = (0x811c_9dc5_u32, 0usize);
  for u in text.encode_utf16() {
    h = (h ^ u32::from(u)).wrapping_mul(0x0100_0193);
    n += 1;
  }
  let mut digits = Vec::new();
  let mut x = h;
  if x == 0 {
    digits.push(b'0');
  }
  while x > 0 {
    digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(x % 36) as usize]);
    x /= 36;
  }
  digits.reverse();
  format!("{n}.{}", String::from_utf8_lossy(&digits))
}

// the hashes a line's words may have been told under: as they read, and as typed (twitch puts "@parent " first)
fn pending_keys(text: &str) -> Vec<String> {
  let mut keys = vec![pending_key(text)];
  if let Some(sp) = text.strip_prefix('@').and(text.find(' ')).filter(|sp| *sp > 1) {
    keys.push(pending_key(&text[sp + 1..]));
  }
  keys
}

// a told hash is what `pending_key` makes: a count, a dot, base 36
fn hash_ok(th: &str) -> bool {
  let Some((n, h)) = th.split_once('.') else { return false };
  (1..=3).contains(&n.len())
    && n.bytes().all(|b| b.is_ascii_digit())
    && (1..=8).contains(&h.len())
    && h.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

// a frame that names a platform, a room, a message id and at least one picture (or a taken-down word) this app
// can draw. anything else is nothing
pub fn frame(v: &Value) -> Option<Frame> {
  let platform = origins::wire(v.get("platform").and_then(Value::as_str)?)?;
  let key = room(v.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c))?);
  let picks = recent::picks(v.get("refs")?);
  if picks.is_empty() {
    return None;
  }
  match v.get("messageId") {
    None | Some(Value::Null) => {
      // told ahead of its line: who is sending it and the hash of the exact words
      let user = v
        .get("user")
        .and_then(Value::as_str)
        .filter(|u| (1..=64).contains(&u.len()) && !u.chars().any(char::is_control))?;
      let th = v.get("th").and_then(Value::as_str).filter(|t| hash_ok(t))?;
      let ahead = Some(Ahead { user: user.to_ascii_lowercase().into(), th: (*th).into() });
      Some(Frame { platform, key, id: "".into(), picks, ahead })
    }
    Some(id) => {
      let id = id.as_str().filter(|i| origins::id_ok(i))?;
      Some(Frame { platform, key, id: id.into(), picks, ahead: None })
    }
  }
}

// what `chat:refs` named for a line not drawn yet: the frame comes down heatsync's socket and the line down the
// platform's, neither waits for the other. keyed by platform + room + id, the oldest forgotten past 300
#[derive(Default)]
pub struct Ledger {
  map: HashMap<String, Box<[HsEmote]>>,
  order: VecDeque<String>,
  // picks told ahead of their line, by platform + room + sender + hash of the words, 30s, bounded
  ahead: HashMap<String, (Instant, Box<[HsEmote]>)>,
  ahead_order: VecDeque<String>,
}

fn key(p: Platform, room: &str, id: &str) -> String {
  format!("{}/{room}:{id}", p.name())
}

fn ahead_key(p: Platform, room: &str, user: &str, th: &str) -> String {
  format!("{}/{room}:{}:{th}", p.name(), user.to_ascii_lowercase())
}

impl Ledger {
  pub fn note_ahead(&mut self, p: Platform, room: &str, user: &str, th: &str, picks: Box<[HsEmote]>, now: Instant) {
    let k = ahead_key(p, room, user, th);
    if self.ahead.insert(k.clone(), (now, picks)).is_some() {
      self.ahead_order.retain(|o| *o != k);
    }
    self.ahead_order.push_back(k);
    while self.ahead_order.len() > AHEAD
      && let Some(old) = self.ahead_order.pop_front()
    {
      self.ahead.remove(&old);
    }
  }

  // the picks told ahead for this very line (room, sender, exact words), if they are still fresh
  pub fn get_ahead(&self, p: Platform, room: &str, user: &str, body: &str, now: Instant) -> Option<&[HsEmote]> {
    if self.ahead.is_empty() {
      return None;
    }
    pending_keys(body)
      .iter()
      .find_map(|th| self.ahead.get(&ahead_key(p, room, user, th)))
      .filter(|(t, _)| now.duration_since(*t) < AHEAD_WAIT)
      .map(|(_, p)| &**p)
  }

  pub fn note(&mut self, p: Platform, room: &str, id: &str, picks: Box<[HsEmote]>) {
    let k = key(p, room, id);
    if self.map.insert(k.clone(), picks).is_some() {
      self.order.retain(|o| *o != k);
    }
    self.order.push_back(k);
    if self.order.len() > HELD
      && let Some(old) = self.order.pop_front()
    {
      self.map.remove(&old);
    }
  }

  pub fn get(&self, p: Platform, room: &str, id: &str) -> Option<&[HsEmote]> {
    if self.map.is_empty() {
      return None;
    }
    self.map.get(&key(p, room, id)).map(|b| &**b)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  const XMAS: &str = "01FNXTBTSR0001BCZZ99DVHQN2";

  fn wire(over: Value) -> Value {
    let mut v = json!({"type": "chat:refs", "platform": "twitch", "channel": "NL_Kripp", "messageId": "m-1",
      "refs": {"YEPPERS": {"p": "7tv", "id": XMAS}}});
    for (k, x) in over.as_object().unwrap() {
      v[k] = x.clone();
    }
    v
  }

  #[test]
  fn a_frame_names_one_line_in_one_room_with_its_picks() {
    let f = frame(&wire(json!({}))).unwrap();
    assert_eq!((f.platform, &*f.key, &*f.id), (Platform::Twitch, "nl_kripp", "m-1"));
    assert_eq!(&*f.picks[0].0, "YEPPERS");
    assert!(f.picks[0].1.contains(XMAS));
    assert_eq!(frame(&wire(json!({"platform": "kick"}))).unwrap().platform, Platform::Kick);
    // a taken-down word is a pick with no picture: the word stays a word
    let gone = frame(&wire(json!({"refs": {"YEPPERS": {"p": "hs", "id": "9", "gone": true}}}))).unwrap();
    assert_eq!(&*gone.picks[0].1, "");
  }

  #[test]
  fn a_frame_that_names_nothing_drawable_is_nothing() {
    for over in [
      json!({"platform": "mixer"}),
      json!({"platform": 5}),
      json!({"channel": ""}),
      json!({"channel": "a b"}),
      json!({"messageId": ""}),
      json!({"messageId": "a b"}),
      json!({"messageId": 7}),
      json!({"refs": {}}),
      json!({"refs": "x"}),
      json!({"refs": null}),
      json!({"refs": {"YEPPERS": {"p": "7tv"}}}),
      json!({"refs": {"YEPPERS": {"p": "hs", "id": "9", "url": "http://tracker.example/x.png"}}}),
    ] {
      assert!(frame(&wire(over.clone())).is_none(), "{over}");
    }
  }

  #[test]
  fn the_key_is_the_sites_vector() {
    assert_eq!(pending_key("KEKW gm"), "7.1f225w9");
    assert_eq!(pending_key(""), "0.ztntfp");
    assert_eq!(pending_keys("@kripp KEKW gm"), [pending_key("@kripp KEKW gm"), "7.1f225w9".to_string()]);
    assert_eq!(pending_keys("KEKW gm").len(), 1);
  }

  #[test]
  fn a_frame_told_ahead_names_its_line_by_sender_and_hash_and_junk_names_nothing() {
    let ahead = |over: Value| {
      let mut v = wire(json!({}));
      v.as_object_mut().unwrap().remove("messageId");
      v["user"] = json!("Amy");
      v["th"] = json!("7.1f225w9");
      for (k, x) in over.as_object().unwrap() {
        v[k] = x.clone();
      }
      frame(&v)
    };
    let f = ahead(json!({})).unwrap();
    let a = f.ahead.as_ref().unwrap();
    assert_eq!((&*f.id, &*a.user, &*a.th), ("", "amy", "7.1f225w9"));
    assert_eq!(ahead(json!({"platform": "kick"})).unwrap().platform, Platform::Kick);
    for over in [
      json!({"user": ""}),
      json!({"user": 4}),
      json!({"th": ""}),
      json!({"th": "x y"}),
      json!({"th": "9999.zzzzzzzzz"}),
      json!({"refs": {}}),
    ] {
      assert!(ahead(over.clone()).is_none(), "{over}");
    }
  }

  #[test]
  fn picks_told_ahead_wait_30s_for_the_exact_line_of_their_sender_and_the_store_is_bounded() {
    let p = |n: usize| -> Box<[HsEmote]> {
      vec![(format!("W{n}").into(), "https://cdn.7tv.app/emote/a/1x.webp".into(), false)].into()
    };
    let mut l = Ledger::default();
    let t = Instant::now();
    let th = pending_key("hi W1");
    l.note_ahead(Platform::Twitch, "a", "Amy", &th, p(1), t);
    assert!(l.get_ahead(Platform::Twitch, "a", "amy", "hi W1", t).is_some());
    assert!(l.get_ahead(Platform::Twitch, "a", "AMY", "@kripp hi W1", t).is_some(), "a reply is the typed body");
    assert!(l.get_ahead(Platform::Twitch, "a", "bob", "hi W1", t).is_none(), "another sender");
    assert!(l.get_ahead(Platform::Twitch, "a", "amy", "hi W1!", t).is_none(), "other words");
    assert!(l.get_ahead(Platform::Twitch, "b", "amy", "hi W1", t).is_none(), "another room");
    assert!(l.get_ahead(Platform::Kick, "a", "amy", "hi W1", t).is_none(), "another platform");
    assert!(l.get_ahead(Platform::Twitch, "a", "amy", "hi W1", t + AHEAD_WAIT).is_none(), "an old pick");
    for i in 0..AHEAD + 5 {
      l.note_ahead(Platform::Twitch, "a", "amy", &format!("1.{i}"), p(i), t);
    }
    assert_eq!((l.ahead.len(), l.ahead_order.len()), (AHEAD, AHEAD), "bounded");
  }

  #[test]
  fn the_ledger_holds_by_platform_room_and_id_and_forgets_the_oldest() {
    let p = |n: usize| -> Box<[HsEmote]> {
      vec![(format!("W{n}").into(), "https://cdn.7tv.app/emote/a/1x.webp".into(), false)].into()
    };
    let mut l = Ledger::default();
    assert!(l.get(Platform::Twitch, "a", "1").is_none());
    l.note(Platform::Twitch, "a", "1", p(1));
    assert!(l.get(Platform::Twitch, "a", "1").is_some());
    assert!(l.get(Platform::Kick, "a", "1").is_none(), "another platform's line");
    assert!(l.get(Platform::Twitch, "b", "1").is_none(), "another room");
    assert!(l.get(Platform::Twitch, "a", "2").is_none(), "by id, never by words");
    for i in 0..HELD + 10 {
      l.note(Platform::Twitch, "a", &format!("id{i}"), p(i));
    }
    assert!(l.get(Platform::Twitch, "a", "1").is_none() && l.get(Platform::Twitch, "a", "id0").is_none());
    assert!(l.get(Platform::Twitch, "a", &format!("id{}", HELD + 9)).is_some());
    assert_eq!((l.map.len(), l.order.len()), (HELD, HELD), "bounded");
  }
}
