// a channel's community mutes (GET /api/community-mutes/<room>, anonymous: only the channel's name leaves this
// machine, never a login of yours). the answer is hostile json: bounded here, read in `model::crowd`. a failed ask
// says None and the app keeps the list it had
use std::time::Duration;

use super::{NetEvent, ORIGIN, Out};
use crate::model::crowd::{MAX_NAMES, askable};
use crate::model::message::Platform;

const MAX_BODY: usize = 256 << 10;
const TIMEOUT: Duration = Duration::from_secs(10);

pub async fn run(http: reqwest::Client, platform: Platform, room: Box<str>, threshold: u32, out: Out) {
  if !askable(platform, &room) {
    return;
  }
  let url = format!("{ORIGIN}/api/community-mutes/{room}?threshold={threshold}&limit={MAX_NAMES}");
  let r = http.get(url).timeout(TIMEOUT).send().await;
  let names = match super::http::capped(r, MAX_BODY).await {
    Ok(b) => serde_json::from_slice(&b).ok().and_then(|v| crate::model::crowd::read(&v)),
    Err(_) => None,
  };
  out.send(NetEvent::Crowd { platform, room, names });
}
