// the public lists of the site, read with no login: GET /api/profiles/trending (the people with the most heat).
// every answer is hostile json: the rows are built and bounded in model/browse.rs, and an answer with no list in it
// is a failure, never an empty list. one ask at a time per screen: the answer carries the ask's number back so a
// slow answer for a list already left is dropped
use serde_json::Value;

use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::browse::{self, Row};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
  Trending,
  // the hottest streams live now
  Top,
  // what is live by category
  Cats,
  // the hottest streams live in one category: its slug, and its name for the screen's title
  Cat { slug: Box<str>, name: Box<str> },
  // chat lines of the site's archive that say the words
  Search(String),
  // feed posts that say the words
  Posts(String),
}

// what an answer holds: the rows
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Got {
  pub rows: Vec<Row>,
}

// the ask's route with its query; every value is one encoded piece
pub fn route(ask: &Ask) -> String {
  match ask {
    Ask::Trending => "/api/profiles/trending".into(),
    Ask::Top => "/api/live/top?limit=50&sort=heat".into(),
    Ask::Cats => "/api/live/categories?limit=50".into(),
    Ask::Search(q) => format!("/api/archive/search?limit=50&q={}", crate::util::path_seg(q)),
    Ask::Posts(q) => format!("/api/search?limit=50&q={}", crate::util::path_seg(q)),
    Ask::Cat { slug, .. } => format!("/api/live/top?limit=50&sort=heat&category={}", crate::util::path_seg(slug)),
  }
}

// the rows of an answer, None = no list in it
pub fn read(ask: &Ask, v: &Value) -> Option<Got> {
  match ask {
    Ask::Trending => browse::trending(v).map(|rows| Got { rows }),
    Ask::Top | Ask::Cat { .. } => browse::top(v).map(|rows| Got { rows }),
    Ask::Cats => browse::cats(v).map(|rows| Got { rows }),
    Ask::Search(_) => browse::archive(v, crate::util::time::now_ms()).map(|rows| Got { rows }),
    Ask::Posts(_) => browse::posts(v, crate::util::time::now_ms()).map(|rows| Got { rows }),
  }
}

// ok, or the status that said why not (0 = no answer, 1 = an answer with no list in it)
pub async fn run(http: reqwest::Client, id: u32, ask: Ask, out: Out) {
  let req = http.get(format!("{ORIGIN}{}", route(&ask))).timeout(std::time::Duration::from_secs(15));
  let res = match call(req).await {
    (200, v) => read(&ask, &v).ok_or(1),
    (s, _) => Err(s),
  };
  out.send(NetEvent::Browse { id, res });
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn trending_is_asked_bare_and_read_as_rows() {
    assert_eq!(route(&Ask::Trending), "/api/profiles/trending");
    let got = read(&Ask::Trending, &json!({"profiles": [{"username": "amy"}]})).unwrap();
    assert_eq!(got.rows.len(), 1);
    assert!(read(&Ask::Trending, &json!({"error": "x"})).is_none());
  }

  #[test]
  fn a_search_is_asked_with_its_words_as_one_encoded_piece() {
    assert_eq!(route(&Ask::Search("a&b c#d".into())), "/api/archive/search?limit=50&q=a%26b%20c%23d");
    assert_eq!(route(&Ask::Posts("x=1&limit=9".into())), "/api/search?limit=50&q=x%3D1%26limit%3D9");
    let got = read(&Ask::Search("hi".into()), &json!({"results": [], "next_cursor": null})).unwrap();
    assert!(got.rows.is_empty(), "no match is an empty list, not a failure");
    assert!(read(&Ask::Posts("hi".into()), &json!({"error": "x"})).is_none());
  }

  #[test]
  fn categories_and_one_category_are_asked_by_their_slug() {
    assert_eq!(route(&Ask::Cats), "/api/live/categories?limit=50");
    let cat = Ask::Cat { slug: "just-chatting".into(), name: "Just Chatting".into() };
    assert_eq!(route(&cat), "/api/live/top?limit=50&sort=heat&category=just-chatting");
    let got =
      read(&cat, &json!({"streams": [{"platform": "kick", "username": "amy"}], "category": "Just Chatting"})).unwrap();
    assert_eq!(got.rows.len(), 1);
    assert!(read(&Ask::Cats, &json!({"streams": []})).is_none());
  }

  #[test]
  fn top_is_the_hottest_fifty_and_read_as_rooms() {
    assert_eq!(route(&Ask::Top), "/api/live/top?limit=50&sort=heat");
    let got = read(&Ask::Top, &json!({"streams": [{"platform": "kick", "username": "amy"}]})).unwrap();
    assert_eq!(got.rows.len(), 1);
    assert!(read(&Ask::Top, &json!({"profiles": []})).is_none(), "another list's answer is no list here");
  }
}
