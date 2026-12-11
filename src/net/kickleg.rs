// is this kick channel a streamer? the one question the guessed-kick-leg rule (model/kick_leg.rs) asks of
// heatsync's /api/live/info. a few at a time, never a verdict from a failure: no answer = the leg stays
use std::time::Duration;

use super::{NetEvent, ORIGIN, Out};
use crate::model::kick_leg;

static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

pub async fn ask(http: reqwest::Client, slug: Box<str>, out: Out) {
  let Ok(_slot) = SLOTS.acquire().await else { return };
  let req = http
    .get(format!("{ORIGIN}/api/live/info?platform=kick&channel={}", crate::util::path_seg(&slug)))
    .timeout(Duration::from_secs(5));
  let streamer = match super::http::capped_json(req.send().await, 64 << 10).await {
    Ok(v) => kick_leg::streamer(&v),
    Err(_) => None,
  };
  out.send(NetEvent::KickLeg { slug, streamer });
}
