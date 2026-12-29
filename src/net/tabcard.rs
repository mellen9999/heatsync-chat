// what a tab's card needs from the network (model/tabcard.rs): one lookup per channel the tab reads, all at once, each
// answer sent as it lands. twitch is asked at its own page first (the only one that says when a stream began), then at
// heatsync's live lookup; kick and youtube at heatsync's. one hover is at most one call a channel, and only after the
// pointer rested on the tab
use std::time::Duration;

use super::{NetEvent, ORIGIN, Out};
use crate::model::live_dots::yt_name;
use crate::model::message::Platform;
use crate::model::tabcard::{self, Info};
use crate::model::{ident, status};
use crate::util::time::now_ms;

// a tab reads a handful of channels; a hostile list is cut here
const MAX_LEGS: usize = 8;

pub async fn ask(http: reqwest::Client, legs: Vec<(Platform, Box<str>)>, out: Out) {
  let mut jobs = tokio::task::JoinSet::new();
  for (p, key) in legs.into_iter().take(MAX_LEGS) {
    let (http, out) = (http.clone(), out.clone());
    jobs.spawn(async move {
      let info = one(&http, p, &key, &out).await;
      out.send(NetEvent::TabCard(p, key, info));
    });
  }
  while jobs.join_next().await.is_some() {}
}

async fn one(http: &reqwest::Client, p: Platform, key: &str, out: &Out) -> Option<Info> {
  if p == Platform::Twitch && ident::twitch_login(key) {
    let body = status::query(key).to_string();
    if let Ok(v) = crate::badges::gql::ask(http, body, Duration::from_secs(3), 256 << 10, out).await
      && let Some(s) = status::parse(&v)
    {
      return Some(tabcard::from_status(key, &s, now_ms()));
    }
  }
  let name = match p {
    Platform::Youtube => yt_name(key)?,
    _ => key.to_ascii_lowercase(),
  };
  let req = http
    .get(format!("{ORIGIN}/api/live/info?platform={}&channel={}", p.name(), crate::util::path_seg(&name)))
    .timeout(Duration::from_secs(4));
  let v = super::http::capped_json(req.send().await, 64 << 10).await.ok()?;
  tabcard::parse(&v)
}
