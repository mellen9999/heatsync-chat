// how long a kick room asks a chatter to have followed (its followers-only minimum), from kick's public chatroom
// record (no login, nothing of ours in the request). read only when kick has just turned a line down for
// followers-only, once per room and kept ten minutes: a send that goes through, or any other refusal, never asks
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::model::ident;

const ROOMS: &str = "https://kick.com/api/v2/channels";
const KEEP: Duration = Duration::from_secs(600);
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REPLY: usize = 64 << 10;
// rooms remembered; a bound, not a tuning
const MAX_ROOMS: usize = 64;

type Seen = HashMap<Box<str>, (Instant, u32)>;
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

// the minutes kick's chatroom record asks for (`followers_mode: {enabled, min_duration}`, minutes): none when the
// mode is off, the minimum is zero, or the record is not that shape
fn minimum(v: &Value) -> Option<u32> {
  let m = v.get("followers_mode")?;
  if !m.get("enabled")?.as_bool()? {
    return None;
  }
  m.get("min_duration")?.as_u64().filter(|n| *n > 0).map(|n| u32::try_from(n).unwrap_or(u32::MAX))
}

fn kept(slug: &str, now: Instant) -> Option<u32> {
  let g = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
  g.as_ref()?.get(slug).filter(|(at, _)| now.duration_since(*at) < KEEP).map(|(_, n)| *n)
}

fn keep(slug: &str, mins: u32, now: Instant) {
  let mut g = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
  let m = g.get_or_insert_with(HashMap::new);
  if m.len() >= MAX_ROOMS {
    m.clear();
  }
  m.insert(slug.into(), (now, mins));
}

pub async fn follow_mins(http: &reqwest::Client, slug: &str) -> Option<u32> {
  follow_mins_at(http, ROOMS, slug).await
}

async fn follow_mins_at(http: &reqwest::Client, base: &str, slug: &str) -> Option<u32> {
  if !ident::kick_slug(slug) {
    return None;
  }
  if let Some(n) = kept(slug, Instant::now()) {
    return Some(n);
  }
  let req = http.get(format!("{base}/{slug}/chatroom")).timeout(TIMEOUT);
  let n = minimum(&super::http::capped_json(req.send().await, MAX_REPLY).await.ok()?)?;
  keep(slug, n, Instant::now());
  Some(n)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn the_minimum_is_the_followers_mode_minutes_while_it_is_on() {
    let rec = |m: Value| json!({"id": 1, "followers_mode": m, "account_age": {"enabled": true, "min_duration": 60}});
    assert_eq!(minimum(&rec(json!({"enabled": true, "min_duration": 6}))), Some(6));
    assert_eq!(minimum(&rec(json!({"enabled": true, "min_duration": 1}))), Some(1));
    assert_eq!(minimum(&rec(json!({"enabled": true, "min_duration": 0}))), None);
    assert_eq!(minimum(&rec(json!({"enabled": false, "min_duration": 6}))), None);
    assert_eq!(minimum(&rec(json!({"enabled": true, "min_duration": "six"}))), None);
    assert_eq!(minimum(&rec(json!({"enabled": true}))), None);
    assert_eq!(minimum(&rec(json!({"enabled": true, "min_duration": 99_999_999_999u64}))), Some(u32::MAX));
    for bad in [json!(null), json!([]), json!({"followers_mode": true}), json!("x")] {
      assert_eq!(minimum(&bad), None, "{bad}");
    }
  }

  #[test]
  fn a_room_is_read_once_and_kept() {
    let now = Instant::now();
    assert_eq!(kept("room_a", now), None);
    keep("room_a", 6, now);
    assert_eq!(kept("room_a", now), Some(6));
    assert_eq!(kept("room_b", now), None);
    assert_eq!(kept("room_a", now + KEEP), None, "a mod can change it: read again after ten minutes");
  }

  #[tokio::test]
  async fn a_name_that_is_no_kick_room_is_never_asked() {
    let http = reqwest::Client::new();
    // an unreachable base: were the name let through, the call would fail rather than answer None by rule
    for bad in ["", "../x", "UPPER", "a/b", &"x".repeat(26)] {
      assert_eq!(follow_mins_at(&http, "http://127.0.0.1:1", bad).await, None, "{bad}");
    }
  }
}
