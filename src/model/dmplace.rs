// where a dm told by the thread store belongs. heatsync keeps every one-to-one dm and every group dm in a
// thread, and the site's dm page sends through the thread routes, whose frame (`dm:message`) names a thread
// and a message, not the other person. a one-to-one thread is two people; a group is not a conversation this
// app shows yet, so its lines are told apart and left out of the one-to-one ones
use serde_json::{Value, json};

use super::whisper::{self, Whisper, Who};

// threads one answer is read for: more than anyone has, fewer than a hostile reply could send
pub const MAX_THREADS: usize = 5000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
  // the two people (heatsync ids; one id twice is a thread with yourself)
  Direct(Box<[Box<str>]>),
  Group,
}

impl Place {
  // the other person of a one-to-one thread, seen from `me`
  pub fn peer(&self, me: &str) -> Option<Box<str>> {
    match self {
      Place::Direct(ids) => ids.iter().find(|i| ***i != *me).or_else(|| ids.first()).cloned(),
      Place::Group => None,
    }
  }

  pub fn holds(&self, id: &str) -> bool {
    matches!(self, Place::Direct(ids) if ids.iter().any(|i| **i == *id))
  }
}

// one `dm:message`: the thread, who said it, where the frame itself says it belongs (None: it does not, and the
// thread list is asked), and the line as a dm from its sender
#[derive(Clone, Debug)]
pub struct ThreadDm {
  pub thread: Box<str>,
  pub from: Box<str>,
  pub place: Option<Place>,
  pub line: Whisper,
}

// `dm:message` {threadId, message: {id, sender_id, sender_username, sender_display_name, sender_color, content,
// emote_refs, created_at, is_group?, to_user_id?}}. the id is the stored message's, the same one `dm:new` and
// `dm:sent` carry for the same message, so a message told twice is one row
pub fn thread_dm(v: &Value) -> Option<ThreadDm> {
  let thread = whisper::digits(v.get("threadId"))?;
  let m = v.get("message")?;
  let from = whisper::user_id(m.get("sender_id"))?;
  let name = ["sender_display_name", "sender_username"]
    .iter()
    .filter_map(|k| m.get(*k).and_then(Value::as_str))
    .find(|s| !s.trim().is_empty())?;
  // the line as `dm:new` words it, so one reader makes the row
  let line = whisper::parse_dm(
    &json!({
      "id": m.get("id")?,
      "from_user_id": &*from,
      "from_display_name": name,
      "from_color": m.get("sender_color"),
      "content": m.get("content")?,
      "emote_refs": m.get("emote_refs"),
      "created_at": m.get("created_at"),
    }),
    None,
  )?;
  // no stored id, no dedupe: not a line
  if line.ext.is_empty() {
    return None;
  }
  let place = match m.get("is_group").and_then(Value::as_bool) {
    Some(true) => Some(Place::Group),
    Some(false) => whisper::user_id(m.get("to_user_id")).map(|to| Place::Direct(Box::new([from.clone(), to]))),
    None => None,
  };
  Some(ThreadDm { thread, from, place, line })
}

// GET /api/dm/threads: each thread by id, one-to-one (the two members) or a group. a thread that does not say what
// it is, a one-to-one with more than two in it and an id that is not digits are not listed
pub fn directory(v: &Value) -> Vec<(Box<str>, Place)> {
  let Some(list) = v.get("threads").and_then(Value::as_array) else { return Vec::new() };
  list
    .iter()
    .take(MAX_THREADS)
    .filter_map(|t| {
      let id = whisper::digits(t.get("id"))?;
      match t.get("is_group").and_then(Value::as_bool)? {
        true => Some((id, Place::Group)),
        false => {
          let members = t.get("members")?.as_array().filter(|m| (1..=2).contains(&m.len()))?;
          let ids: Option<Box<[Box<str>]>> = members.iter().map(|m| whisper::user_id(m.get("user_id"))).collect();
          Some((id, Place::Direct(ids?)))
        }
      }
    })
    .collect()
}

// a page of one conversation by the thread route (`GET /api/dm/threads/:id/messages`, newest first, which reads
// nothing as read): the lines as the conversation with `other` has them, and the cursor for the page below, kept
// as `<thread>.<oldest id held>` when the server says there is more
pub fn thread_page(v: &Value, thread: &str, other: &Who, max: usize) -> (Vec<Whisper>, Option<Box<str>>) {
  let rows = v.get("messages").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  let rows = &rows[..rows.len().min(max)];
  let items = rows.iter().filter_map(|m| thread_row(m, other)).collect();
  let oldest = rows.last().and_then(|m| whisper::digits(m.get("id")));
  let more = v.get("hasMore").and_then(Value::as_bool) == Some(true);
  (items, oldest.filter(|_| more).map(|id| format!("{thread}.{id}").into()))
}

fn thread_row(m: &Value, other: &Who) -> Option<Whisper> {
  let from = whisper::user_id(m.get("sender_id"))?;
  let w = whisper::parse_dm(
    &json!({
      "id": m.get("id")?,
      "from_user_id": &*from,
      "content": m.get("content")?,
      "emote_refs": m.get("emote_refs"),
      "created_at": m.get("created_at"),
    }),
    Some(other),
  )?;
  (!w.ext.is_empty()).then_some(w)
}

// a cursor made by `thread_page`: the thread and the message to resume below, both digits
pub fn split_cursor(c: &str) -> Option<(&str, &str)> {
  let (t, id) = c.split_once('.')?;
  let digits = |s: &str| (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
  (digits(t) && digits(id)).then_some((t, id))
}

// what GET /api/dm/threads says is unread across all your threads (groups too: the site's own dot counts them)
pub fn unread_total(v: &Value) -> u64 {
  let Some(list) = v.get("threads").and_then(Value::as_array) else { return 0 };
  list
    .iter()
    .take(MAX_THREADS)
    .map(|t| match t.get("unread_count") {
      Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
      Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
      _ => 0,
    })
    .fold(0, u64::saturating_add)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn frame(m: Value) -> Value {
    json!({ "type": "dm:message", "threadId": "12", "message": m })
  }

  fn msg() -> Value {
    json!({ "id": "90", "thread_id": "12", "sender_id": "7", "sender_username": "amy", "sender_display_name": "Amy",
      "sender_color": "#ff0000", "content": "hi", "emote_refs": null, "created_at": "2026-12-18T10:00:00Z" })
  }

  #[test]
  fn a_thread_dm_is_the_same_row_dm_new_makes() {
    let d = thread_dm(&frame(msg())).expect("a line");
    assert_eq!((&*d.thread, &*d.from), ("12", "7"));
    assert!(d.place.is_none(), "the frame of today names no kind of thread");
    let old = whisper::parse_dm(
      &json!({ "id": 90, "from_user_id": "7", "from_display_name": "Amy", "from_color": "#ff0000", "content": "hi",
        "created_at": "2026-12-18T10:00:00Z" }),
      None,
    )
    .unwrap();
    assert_eq!(d.line.ext, old.ext, "one stored id, so one row however many frames tell it");
    assert_eq!((&*d.line.who.id, &*d.line.who.name, &*d.line.text), ("7", "Amy", "hi"));
    assert!(!d.line.out);
  }

  #[test]
  fn a_frame_that_says_what_the_thread_is_is_believed() {
    let mut m = msg();
    m["is_group"] = json!(true);
    assert_eq!(thread_dm(&frame(m.clone())).unwrap().place, Some(Place::Group));
    m["is_group"] = json!(false);
    m["to_user_id"] = json!("5");
    let p = thread_dm(&frame(m.clone())).unwrap().place.unwrap();
    assert_eq!(p.peer("5").as_deref(), Some("7"));
    assert_eq!(p.peer("7").as_deref(), Some("5"));
    // a one-to-one that names no one is not placed
    m["to_user_id"] = json!({ "a": 1 });
    assert!(thread_dm(&frame(m)).unwrap().place.is_none());
  }

  #[test]
  fn a_bad_frame_is_no_line() {
    for bad in [
      json!({ "type": "dm:message", "message": msg() }),
      json!({ "type": "dm:message", "threadId": "../x", "message": msg() }),
      json!({ "type": "dm:message", "threadId": "12" }),
      frame(json!({ "id": "90", "content": "hi" })),
      frame(json!({ "id": "90", "sender_id": "../x", "sender_username": "a", "content": "hi" })),
      frame(json!({ "id": "90", "sender_id": "7", "content": "hi" })),
      frame(json!({ "id": "90", "sender_id": "7", "sender_username": "a", "content": "  " })),
      frame(json!({ "id": "90", "sender_id": "7", "sender_username": "a", "content": 5 })),
      frame(json!({ "sender_id": "7", "sender_username": "a", "content": "hi" })),
      frame(json!({ "id": { "a": 1 }, "sender_id": "7", "sender_username": "a", "content": "hi" })),
    ] {
      assert!(thread_dm(&bad).is_none(), "{bad}");
    }
  }

  #[test]
  fn a_line_is_bounded_and_blanked() {
    let mut m = msg();
    m["content"] = json!(format!("{}\u{202e}x", "a".repeat(5000)));
    let d = thread_dm(&frame(m)).unwrap();
    assert!(d.line.text.chars().count() <= 2000);
    assert!(!d.line.text.contains('\u{202e}'));
  }

  #[test]
  fn the_directory_tells_one_to_one_from_group_and_skips_what_it_cannot_place() {
    let v = json!({ "threads": [
      { "id": 3, "is_group": true, "members": [{ "user_id": "9" }, { "user_id": "7" }, { "user_id": "5" }] },
      { "id": "12", "is_group": false, "members": [{ "user_id": 9 }, { "user_id": "5" }] },
      { "id": "13", "is_group": false, "members": [{ "user_id": "9" }] },
      { "id": "14", "is_group": false, "members": [{ "user_id": "9" }, { "user_id": "5" }, { "user_id": "6" }] },
      { "id": "../x", "is_group": false, "members": [{ "user_id": "9" }, { "user_id": "5" }] },
      { "id": "15", "members": [{ "user_id": "9" }, { "user_id": "5" }] },
      { "id": "16", "is_group": false, "members": [{ "user_id": "../x" }, { "user_id": "5" }] },
      null, 1, "a",
    ]});
    let d = directory(&v);
    let ids: Vec<&str> = d.iter().map(|(i, _)| &**i).collect();
    assert_eq!(ids, ["3", "12", "13"]);
    assert_eq!(d[0].1, Place::Group);
    assert_eq!(d[1].1.peer("9").as_deref(), Some("5"), "ids as numbers or strings");
    assert_eq!(d[2].1.peer("9").as_deref(), Some("9"), "a thread with yourself is you");
    assert!(d[1].1.holds("5") && !d[1].1.holds("6") && !d[0].1.holds("9"));
    for bad in [json!(null), json!({}), json!({ "threads": "x" }), json!({ "threads": { "a": 1 } })] {
      assert!(directory(&bad).is_empty(), "{bad}");
    }
  }

  #[test]
  fn the_unread_count_is_the_sum_and_nothing_hostile_adds_to_it() {
    let v = json!({ "threads": [
      { "id": 1, "unread_count": 2 }, { "id": 2, "unread_count": "3" }, { "id": 3, "unread_count": -4 },
      { "id": 4, "unread_count": { "a": 1 } }, { "id": 5 }, null, { "id": 6, "unread_count": 1.5 },
      { "id": 7, "unread_count": u64::MAX }, { "id": 8, "unread_count": 9 },
    ]});
    assert_eq!(unread_total(&v), u64::MAX, "saturates, never wraps");
    assert_eq!(unread_total(&json!({ "threads": [{ "id": 1, "unread_count": "x" }] })), 0);
    assert_eq!(unread_total(&json!({ "threads": [{ "id": 1, "unread_count": 0 }] })), 0);
    for bad in [json!(null), json!({}), json!({ "threads": 4 })] {
      assert_eq!(unread_total(&bad), 0);
    }
  }

  fn amy() -> Who {
    Who { via: whisper::Via::Heatsync, id: "7".into(), login: "amy".into(), name: "Amy".into(), color: 0xffffff }
  }

  #[test]
  fn a_thread_page_is_the_conversation_and_hands_back_where_to_resume() {
    let v = json!({ "hasMore": true, "messages": [
      { "id": "93", "thread_id": "12", "sender_id": "5", "content": "mine", "created_at": "2026-12-18T10:02:00Z" },
      { "id": "92", "thread_id": "12", "sender_id": "7", "content": "theirs", "emote_refs": null, "created_at": "2026-12-18T10:01:00Z" },
      { "id": "91", "sender_id": "../x", "content": "bad sender" },
      { "id": "90", "sender_id": "7", "content": "  " },
      { "sender_id": "7", "content": "no id" },
      { "id": { "a": 1 }, "sender_id": "7", "content": "odd id" },
      { "id": "89", "sender_id": "7", "content": "older", "created_at": "2026-12-18T10:00:00Z" },
    ]});
    let (rows, cursor) = thread_page(&v, "12", &amy(), 40);
    let texts: Vec<(&str, bool)> = rows.iter().map(|w| (&*w.text, w.out)).collect();
    assert_eq!(texts, [("mine", true), ("theirs", false), ("older", false)], "yours is yours, theirs is theirs");
    assert_eq!(rows[0].ext.as_ref(), "dm93", "the id the other routes give the same message");
    assert_eq!(cursor.as_deref(), Some("12.89"));
    assert_eq!(split_cursor("12.89"), Some(("12", "89")));
    // no more pages: no cursor. a page bounded to what was asked for
    let last = json!({ "hasMore": false, "messages": [{ "id": "5", "sender_id": "7", "content": "first" }] });
    assert!(thread_page(&last, "12", &amy(), 40).1.is_none());
    assert!(
      thread_page(&json!({ "messages": [{ "id": "5", "sender_id": "7", "content": "x" }] }), "12", &amy(), 40)
        .1
        .is_none()
    );
    let many: Vec<Value> =
      (1..=200).map(|i| json!({ "id": i.to_string(), "sender_id": "7", "content": "x" })).collect();
    assert_eq!(thread_page(&json!({ "messages": many }), "12", &amy(), 40).0.len(), 40);
    for bad in [json!(null), json!({}), json!({ "messages": "x" }), json!({ "messages": [null, 1] })] {
      assert!(thread_page(&bad, "12", &amy(), 40).0.is_empty(), "{bad}");
    }
  }

  #[test]
  fn only_a_cursor_this_app_made_is_followed() {
    for bad in ["", "12", "12.", ".5", "a.5", "12.5x", "12.5.6", "12/../x.5", "1234567890123456789012.5"] {
      assert!(split_cursor(bad).is_none(), "{bad}");
    }
  }

  #[test]
  fn a_hostile_answer_is_read_to_its_bound() {
    let many: Vec<Value> = (0..MAX_THREADS + 50).map(|i| json!({ "id": i + 1, "is_group": true })).collect();
    assert_eq!(directory(&json!({ "threads": many })).len(), MAX_THREADS);
  }
}
