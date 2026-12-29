// a whisper to you as twitch's own eventsub tells it (`user.whisper.message`), heard straight from twitch with the
// sign-in of this machine (net/devwhispers.rs). its id is twitch's whisper id: the very one heatsync's server stores
// its copy under, so the same whisper over both roads is one row (`Timeline::add`). `me` is our twitch id: only a
// whisper TO us is a row (a stray one meant for someone else is dropped). every field is hostile: bounded, control
// characters stripped
use serde_json::Value;

use super::ident;
use super::whisper::{MAX_TEXT, Status, Via, Whisper, Who, clean, digits, text_of};
use crate::ui::theme;

pub fn from_eventsub(e: &Value, ts: i64, me: &str) -> Option<Whisper> {
  let id =
    e.get("whisper_id")?.as_str().filter(|s| (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()))?;
  if digits(e.get("to_user_id")).is_none_or(|to| *to != *me) {
    return None;
  }
  let text = clean(e.get("whisper")?.get("text")?.as_str()?, MAX_TEXT);
  let from = digits(e.get("from_user_id"))?;
  let login: Box<str> = text_of(e, "from_user_login")?.to_lowercase().into();
  if text.is_empty() || !ident::twitch_room(&login) {
    return None;
  }
  let name = text_of(e, "from_user_name").map_or_else(|| login.clone(), Into::into);
  let who = Who { via: Via::Twitch, id: from, login, name, color: theme::fg() };
  Some(Whisper {
    key: 0,
    ext: id.into(),
    ts,
    out: false,
    who,
    text: text.into(),
    status: Status::Sent,
    refs: Box::default(),
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::whisper::{self, Timeline};
  use serde_json::json;

  fn event() -> Value {
    json!({
      "from_user_id": "11", "from_user_login": "Alice_TV", "from_user_name": "Alice_TV",
      "to_user_id": "7", "to_user_login": "me_dev", "to_user_name": "me_dev",
      "whisper_id": "abc-123", "whisper": { "text": "hey there" }
    })
  }

  #[test]
  fn a_whisper_to_you_is_a_row_under_twitchs_own_id() {
    let w = from_eventsub(&event(), 5, "7").unwrap();
    assert_eq!((&*w.ext, w.ts, w.out, &*w.text), ("abc-123", 5, false, "hey there"));
    assert_eq!((w.who.via, &*w.who.id, &*w.who.login, &*w.who.name), (Via::Twitch, "11", "alice_tv", "Alice_TV"));
  }

  #[test]
  fn only_a_whisper_to_you_with_a_name_and_words_is_a_row() {
    assert!(from_eventsub(&event(), 0, "8").is_none(), "meant for someone else");
    for (k, v) in [
      ("to_user_id", json!(null)),
      ("from_user_id", json!("x1")),
      ("from_user_login", json!("")),
      ("from_user_login", json!("bad name")),
      ("whisper_id", json!("has space")),
      ("whisper_id", json!("")),
      ("whisper", json!({ "text": "  \n" })),
      ("whisper", json!("hey")),
    ] {
      let mut e = event();
      e[k] = v.clone();
      assert!(from_eventsub(&e, 0, "7").is_none(), "{k}: {v}");
    }
    // no display name: the login stands in; control characters never reach the row
    let mut e = event();
    e["from_user_name"] = json!("");
    e["whisper"]["text"] = json!("a\u{0}b\u{202e}c");
    let w = from_eventsub(&e, 0, "7").unwrap();
    assert_eq!(&*w.who.name, "alice_tv");
    assert!(!w.text.contains('\u{0}'), "{:?}", w.text);
  }

  // the same whisper over both roads (twitch's own socket and heatsync's server, which keeps twitch's whisper id) is
  // one row, whichever arrives first
  #[test]
  fn the_same_whisper_over_both_roads_is_one_row() {
    let server = json!({ "from_twitch_id": "11", "from_twitch_login": "alice_tv", "from_twitch_display": "Alice_TV",
      "to_twitch_id": "7", "content": "hey there", "external_message_id": "abc-123" });
    for device_first in [true, false] {
      let mut t = Timeline::default();
      let d = from_eventsub(&event(), 5, "7").unwrap();
      let s = whisper::parse(&server, 7, None).unwrap();
      let (a, b) = if device_first { (d, s) } else { (s, d) };
      assert!(t.add(a).is_some());
      assert!(t.add(b).is_none(), "device_first={device_first}");
      assert_eq!(t.iter().count(), 1);
    }
  }

  // eventsub may say a whisper again (a reconnect): one row
  #[test]
  fn a_redelivery_is_one_row() {
    let mut t = Timeline::default();
    assert!(t.add(from_eventsub(&event(), 5, "7").unwrap()).is_some());
    assert!(t.add(from_eventsub(&event(), 9, "7").unwrap()).is_none());
  }
}
