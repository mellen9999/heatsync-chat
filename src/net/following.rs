// who you follow that is live, from heatsync (the ext's live-following poll, background.js
// pollFollowedLive): GET /api/live/following, signed in. the ws snapshot and `follow:stream:*` keep it
// current between asks, this is the full answer. the body is capped and every row checked in model::following
use serde_json::Value;

use super::{NetEvent, ORIGIN, Out, social};
use crate::model::following::{self, Live};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the heatsync session lapsed
  Auth,
  Limited,
  Other,
}

// signed out, `authors` are the follows kept on this device, by id: the site's /live/following reads them the
// same way (public, no login). none kept = nobody to look up, so nothing is asked
pub async fn run(http: reqwest::Client, token: Option<String>, authors: Vec<Box<str>>, out: Out) {
  let res = match token {
    None if authors.is_empty() => Ok(Vec::new()),
    None => {
      let req = http.get(format!("{ORIGIN}{}", device_path(&authors))).timeout(std::time::Duration::from_secs(15));
      let (status, v) = social::call(req).await;
      read(status, &v)
    }
    Some(t) => {
      let req =
        http.get(format!("{ORIGIN}/api/live/following")).bearer_auth(t).timeout(std::time::Duration::from_secs(15));
      let (status, v) = social::call(req).await;
      let res = read(status, &v);
      if res.is_ok() {
        out.send(NetEvent::FollowCount(follow_count(&v)));
      }
      res
    }
  };
  out.send(NetEvent::Following(res));
}

// the public read of a device's follows: their ids, as many as the list may hold
fn device_path(authors: &[Box<str>]) -> String {
  let ids: Vec<&str> = authors.iter().take(crate::model::localfollow::CAP).map(|a| &**a).collect();
  format!("/api/live/streams?authors={}", ids.join(","))
}

// the server answers 200 with an `error` and no streams when its own lookup failed: that is no answer,
// not "nobody is live"
fn read(status: u16, v: &Value) -> Result<Vec<Live>, Fail> {
  match status {
    200 if v.get("error").is_none() && v.get("streams").is_some_and(Value::is_array) => {
      Ok(following::parse(v.get("streams")))
    }
    401 => Err(Fail::Auth),
    429 => Err(Fail::Limited),
    _ => Err(Fail::Other),
  }
}

// `followCount`: a whole number of follows, nothing else
fn follow_count(v: &Value) -> Option<u64> {
  v.get("followCount").and_then(Value::as_u64)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_device_reads_its_follows_by_id_in_the_public_path() {
    let ids: Vec<Box<str>> = vec!["a1".into(), "b_2".into()];
    assert_eq!(device_path(&ids), "/api/live/streams?authors=a1,b_2");
    let many: Vec<Box<str>> = (0..300).map(|i| format!("u{i}").into()).collect();
    assert_eq!(device_path(&many).matches(',').count(), crate::model::localfollow::CAP - 1);
  }

  #[test]
  fn the_follow_count_is_a_plain_number_or_nothing() {
    assert_eq!(follow_count(&json!({"streams": [], "followCount": 0})), Some(0));
    assert_eq!(follow_count(&json!({"followCount": 12})), Some(12));
    for v in
      [json!({}), json!({"followCount": -1}), json!({"followCount": "0"}), json!({"followCount": 1.5}), Value::Null]
    {
      assert_eq!(follow_count(&v), None, "{v}");
    }
  }

  #[test]
  fn only_a_real_answer_replaces_the_list() {
    let ok = json!({"streams": [{"platform": "twitch", "username": "a", "viewerCount": 3}]});
    assert_eq!(read(200, &ok).unwrap().len(), 1);
    assert_eq!(read(200, &json!({"streams": []})).unwrap().len(), 0, "nobody live is an answer");
    for (s, v) in [
      (200, json!({"streams": [], "error": "Failed to fetch streams"})),
      (200, Value::Null),
      (200, json!({"streams": "x"})),
      (500, ok.clone()),
      (304, Value::Null),
    ] {
      assert_eq!(read(s, &v).unwrap_err(), Fail::Other, "{s} {v}");
    }
    assert_eq!(read(401, &json!({"streams": [], "error": "Login required"})).unwrap_err(), Fail::Auth);
    assert_eq!(read(429, &Value::Null).unwrap_err(), Fail::Limited);
  }
}
