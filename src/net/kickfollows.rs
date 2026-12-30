// `/kickfollows`: each kick name of the pasted line is turned into the heatsync id a follow is kept under, by the
// public profile read the app already makes for a channel (`/api/profile/<name>?platform=kick`, no login), and signed
// in the follow itself is the one a follow made by hand sends. kick is the one platform heatsync reads follows of
// from the browser only, so this line is how a device learns them. paced, one at a time, and stopped for good at
// the first "slow down" that comes twice: what was found is kept
use std::time::Duration;

use super::social::{FollowFail, call, follow};
use super::{NetEvent, ORIGIN, Out};
use crate::model::message::Platform;
use serde_json::Value;

// a breath between asks: the profile read allows ten a second
const PACE: Duration = Duration::from_millis(120);
const BACKOFF: Duration = Duration::from_secs(4);

enum One {
  // signed out: the id the name is kept under. signed in: the follow was made
  New(Option<Box<str>>),
  // nobody on heatsync for this channel: it is kept by name, for its live lines
  Watch,
  Had,
  Missed,
  Stop,
}

// who a kick name is on heatsync: the id the profile read names (a shadow account heatsync makes for a channel
// that never signed up, or the account that linked it). no profile = nobody
async fn profile_id(http: &reqwest::Client, name: &str) -> Result<Option<Box<str>>, FollowFail> {
  let url = format!("{ORIGIN}/api/profile/{}?platform=kick", crate::util::path_seg(name));
  let (status, v) = call(http.get(url).timeout(Duration::from_secs(8))).await;
  match status {
    200 => {
      let id = match v.pointer("/profile/id") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => return Ok(None),
      };
      Ok(
        (1..=50)
          .contains(&id.len())
          .then_some(id)
          .filter(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
          .map(Box::from),
      )
    }
    404 => Ok(None),
    // no answer at all counts like "slow down": the run waits once and then stops, keeping what it found
    0 | 429 => Err(FollowFail::Limited),
    _ => Err(FollowFail::Other),
  }
}

async fn one(http: &reqwest::Client, token: Option<&str>, name: &str) -> One {
  let id = match profile_id(http, name).await {
    Ok(Some(id)) => id,
    Ok(None) => return One::Watch,
    Err(FollowFail::Other) => return One::Missed,
    Err(_) => return One::Stop,
  };
  match token {
    None => One::New(Some(id)),
    Some(t) => match follow(http, t, Platform::Kick, name, Some(id), true).await {
      Ok(()) => One::New(None),
      Err(FollowFail::Already(true)) => One::Had,
      Err(FollowFail::Limited | FollowFail::Auth) => One::Stop,
      Err(_) => One::Missed,
    },
  }
}

// `room`: how many more the device list holds (signed out); `had`: names the list already held
pub async fn run(
  http: reqwest::Client,
  token: Option<String>,
  names: Vec<Box<str>>,
  mut had: usize,
  room: usize,
  out: Out,
) {
  let (mut found, mut watch, mut followed, mut missed) = (Vec::new(), Vec::new(), 0usize, 0usize);
  for (i, name) in names.iter().enumerate() {
    if token.is_none() && found.len() >= room {
      missed += names.len() - i;
      break;
    }
    if i > 0 {
      tokio::time::sleep(PACE).await;
    }
    let mut got = one(&http, token.as_deref(), name).await;
    if matches!(got, One::Stop) {
      tokio::time::sleep(BACKOFF).await;
      got = one(&http, token.as_deref(), name).await;
    }
    match got {
      One::New(Some(id)) => found.push((id, name.clone())),
      One::New(None) => followed += 1,
      One::Watch => watch.push(name.clone()),
      One::Had => had += 1,
      One::Missed => missed += 1,
      One::Stop => {
        missed += names.len() - i;
        break;
      }
    }
  }
  out.send(NetEvent::KickFollows { found, watch, followed, had, missed });
}
