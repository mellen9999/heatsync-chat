// a sender's pick, told to the room (`chat:refs`): heatsync files what a heatsync sender's line was SENT with the
// moment it witnesses the line, and tells the room, keyed by message id like `chat:origin` and `chat:gif`:
// `{type:'chat:refs', platform, channel, messageId, refs:{word:{p,id,url?,z?,a?|gone}}}`. the record is the line's
// pick, the emote law's top tier: it draws over the room's emote of the same name. before this a live line drew
// the room's emote until a reload, because only history knew the pick. never matched by words
use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use super::{origins, recent};
use crate::model::hsorigin::room;
use crate::model::ident;
use crate::model::message::{HsEmote, Platform};

// lines whose pick came before the line did
const HELD: usize = 300;

// one `chat:refs`: the room, the line (its message id) and the line's picks
#[derive(Debug)]
pub struct Frame {
  pub platform: Platform,
  pub key: Box<str>,
  pub id: Box<str>,
  pub picks: Box<[HsEmote]>,
}

// a frame that names a platform, a room, a message id and at least one picture (or a taken-down word) this app
// can draw. anything else is nothing
pub fn frame(v: &Value) -> Option<Frame> {
  let platform = origins::wire(v.get("platform").and_then(Value::as_str)?)?;
  let key = room(v.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c))?);
  let id = v.get("messageId").and_then(Value::as_str).filter(|i| origins::id_ok(i))?;
  let picks = recent::picks(v.get("refs")?);
  (!picks.is_empty()).then(|| Frame { platform, key, id: id.into(), picks })
}

// what `chat:refs` named for a line not drawn yet: the frame comes down heatsync's socket and the line down the
// platform's, neither waits for the other. keyed by platform + room + id, the oldest forgotten past 300
#[derive(Default)]
pub struct Ledger {
  map: HashMap<String, Box<[HsEmote]>>,
  order: VecDeque<String>,
}

fn key(p: Platform, room: &str, id: &str) -> String {
  format!("{}/{room}:{id}", p.name())
}

impl Ledger {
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
