// a twitch channel's cheermote art (its own prefixes and the global ones), asked of heatsync once a room has
// a cheer line: GET /api/cheermotes/twitch/<login>, anonymous, nothing of yours. the answer is hostile json:
// bounded here, and every url checked in `model::cheermotes`. an answer that is empty or failed says nothing
// (None) and the app waits before it asks again
use std::time::Duration;

use super::{NetEvent, ORIGIN, Out};
use crate::model::cheermotes::Art;

// two hundred prefixes of twenty tiers of a dozen urls
const MAX_BODY: usize = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(10);

// a twitch login: what the route takes, so nothing else ever leaves the machine
fn login(room: &str) -> bool {
  (1..=25).contains(&room.len()) && room.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub async fn run(http: reqwest::Client, room: Box<str>, out: Out) {
  if !login(&room) {
    return;
  }
  let r = http.get(format!("{ORIGIN}/api/cheermotes/twitch/{room}")).timeout(TIMEOUT).send().await;
  let art = match super::http::capped(r, MAX_BODY).await {
    Ok(b) => serde_json::from_slice(&b).ok().and_then(|v| Art::parse(&v)),
    Err(_) => None,
  };
  out.send(NetEvent::Cheermotes { room, art });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_a_twitch_login_is_ever_asked() {
    assert!(login("forsen") && login("a_b9"));
    for bad in ["", "Forsen", "a/b", "a b", "../x", "a?x=1", &"x".repeat(26)] {
      assert!(!login(bad), "{bad}");
    }
  }
}
