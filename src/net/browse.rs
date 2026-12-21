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
  }
}

// the rows of an answer, None = no list in it
pub fn read(ask: &Ask, v: &Value) -> Option<Got> {
  match ask {
    Ask::Trending => browse::trending(v).map(|rows| Got { rows }),
    Ask::Top => browse::top(v).map(|rows| Got { rows }),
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
  fn top_is_the_hottest_fifty_and_read_as_rooms() {
    assert_eq!(route(&Ask::Top), "/api/live/top?limit=50&sort=heat");
    let got = read(&Ask::Top, &json!({"streams": [{"platform": "kick", "username": "amy"}]})).unwrap();
    assert_eq!(got.rows.len(), 1);
    assert!(read(&Ask::Top, &json!({"profiles": []})).is_none(), "another list's answer is no list here");
  }
}
