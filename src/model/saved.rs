// the posts you saved, newest first (the ext's saved-view.js over `GET /api/bookmarks`, cursor pages of 50).
// pure: no ui, no net. every row came from a server, so ids, names, words, the cursor and the count are
// bounded and checked here
use serde_json::Value;

use crate::util::time::parse_iso;

// the ask's page size, and the most rows kept (the end of the list asks for the next page until then)
pub const PAGE: usize = 50;
pub const MAX_ROWS: usize = 500;
// a post's words on one line
const SNIP: usize = 140;
const MAX_NAME: usize = 40;
const MAX_CURSOR: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
  // the post's base36 id: letters and digits, 32 at most
  pub id: Box<str>,
  pub author: Box<str>,
  pub text: Box<str>,
  // when it was saved (unix ms, 0 = unknown)
  pub at: i64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Page {
  pub rows: Vec<Row>,
  // what to hand back for the next page (None: that was the last)
  pub next: Option<Box<str>>,
}

fn id_ok(s: &str) -> bool {
  (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn one_line(s: &str, max: usize) -> String {
  let s: String = crate::util::blank(s).take(max * 4).collect();
  s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

// a page of the answer: None = no list in the body (that is no answer, not "nothing saved"). a row without a
// good id is dropped; a cursor too long, or none while the server says there is more, ends the list
pub fn parse(v: &Value) -> Option<Page> {
  let list = v.get("bookmarks")?.as_array()?;
  let mut rows: Vec<Row> = Vec::new();
  for b in list.iter().take(PAGE * 4) {
    let Some(id) = b.get("base36_id").and_then(Value::as_str).filter(|s| id_ok(s)) else { continue };
    if rows.iter().any(|r| *r.id == *id) {
      continue;
    }
    let text = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or("");
    let author = match text("author_username") {
      "" => text("posted_username"),
      a => a,
    };
    rows.push(Row {
      id: id.into(),
      author: one_line(author, MAX_NAME).into(),
      text: one_line(text("content"), SNIP).into(),
      at: parse_iso(text("bookmarked_at")).unwrap_or(0),
    });
  }
  let more = v.get("hasMore").and_then(Value::as_bool) == Some(true);
  let next = v
    .get("nextCursor")
    .and_then(Value::as_str)
    .filter(|c| more && !c.is_empty() && c.len() <= MAX_CURSOR && !c.bytes().any(|b| b.is_ascii_control()))
    .map(Into::into);
  Some(Page { rows, next })
}

// one post read back by id from the public message route (a signed-out reader's saved list keeps ids only), shaped
// as the list's row. `at` is when it was saved on this device. None = not the post asked for
pub fn parse_message(v: &Value, id: &str, at: i64) -> Option<Row> {
  if v.get("base36_id").and_then(Value::as_str) != Some(id) || !id_ok(id) {
    return None;
  }
  let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
  let author = [text("username"), text("display_name")].into_iter().find(|a| !a.is_empty()).unwrap_or("");
  Some(Row {
    id: id.into(),
    author: one_line(author, MAX_NAME).into(),
    text: one_line(text("content"), SNIP).into(),
    at,
  })
}

// "5m", "3h", "2d": how long since it was saved; nothing under a minute or without a date
pub fn age(at: i64, now: i64) -> String {
  let m = (now - at) / 60_000;
  match () {
    _ if at <= 0 || m < 1 => String::new(),
    _ if m < 60 => format!("{m}m"),
    _ if m < 1440 => format!("{}h", m / 60),
    _ => format!("{}d", m / 1440),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_page_is_checked_row_by_row() {
    let v = json!({"bookmarks": [
      {"base36_id": "k3f9a2", "content": "hello\n  there", "author_username": "ann", "bookmarked_at": "2026-10-08T10:00:00.000Z"},
      {"base36_id": "../x", "content": "bad id"},
      {"base36_id": "k3f9a2", "content": "twice"},
      {"base36_id": "zz1", "content": "x", "posted_username": "bob"},
      {"content": "no id"},
      "junk"
    ], "hasMore": true, "nextCursor": "eyJ0cyI6"});
    let p = parse(&v).unwrap();
    assert_eq!(p.rows.len(), 2);
    assert_eq!((&*p.rows[0].text, &*p.rows[0].author, p.rows[0].at > 0), ("hello there", "ann", true));
    assert_eq!((&*p.rows[1].author, p.rows[1].at), ("bob", 0));
    assert_eq!(p.next.as_deref(), Some("eyJ0cyI6"));
  }

  #[test]
  fn a_public_read_is_a_row_only_for_the_post_asked_for() {
    let v = json!({"base36_id": "k3f9a2", "content": "hi\n there", "username": "ann", "display_name": "Ann"});
    let r = parse_message(&v, "k3f9a2", 7).unwrap();
    assert_eq!((&*r.author, &*r.text, r.at), ("ann", "hi there", 7));
    assert!(parse_message(&v, "other", 7).is_none());
    assert!(parse_message(&json!({"error": "x"}), "k3f9a2", 7).is_none());
  }

  #[test]
  fn no_list_is_no_answer_and_a_bad_cursor_ends_the_list() {
    assert!(parse(&json!({"error": "x"})).is_none() && parse(&json!([])).is_none());
    let long = "x".repeat(MAX_CURSOR + 1);
    for c in [json!(long), json!("a\u{7}b"), json!(""), json!(5)] {
      let p = parse(&json!({"bookmarks": [], "hasMore": true, "nextCursor": c})).unwrap();
      assert!(p.next.is_none());
    }
    // a cursor with no more behind it is not handed back
    let p = parse(&json!({"bookmarks": [], "hasMore": false, "nextCursor": "abc"})).unwrap();
    assert!(p.next.is_none());
  }

  #[test]
  fn words_are_one_bounded_line() {
    let big = "word ".repeat(200);
    let v = json!({"bookmarks": [{"base36_id": "a1", "content": big, "author_username": "n".repeat(99)}]});
    let r = &parse(&v).unwrap().rows[0];
    assert!(r.text.chars().count() <= SNIP && r.author.chars().count() <= MAX_NAME);
    assert!(!r.text.contains('\n'));
  }

  #[test]
  fn age_reads_like_the_ext() {
    let now = 10_000_000_000;
    assert_eq!(age(now - 30_000, now), "");
    assert_eq!(age(now - 5 * 60_000, now), "5m");
    assert_eq!(age(now - 3 * 3_600_000, now), "3h");
    assert_eq!(age(now - 2 * 86_400_000, now), "2d");
    assert_eq!(age(0, now), "");
  }
}
