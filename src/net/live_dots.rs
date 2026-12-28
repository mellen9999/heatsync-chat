// the red dot on a live tab (ext updateLiveStatus): heatsync's public live-status for the open twitch and
// kick channels, BATCH of each a call (the server drops the rest), all calls at once, no login. a youtube feed is
// asked of /api/live/info, one call a feed, at most YT_CAP a round
use std::time::Duration;

use super::{NetEvent, ORIGIN, Out, social};
use crate::model::live_dots::{self, BATCH};

const YT_CAP: usize = 50;

pub async fn ask(http: reqwest::Client, twitch: Vec<Box<str>>, kick: Vec<Box<str>>, youtube: Vec<Box<str>>, out: Out) {
  let calls = twitch.len().div_ceil(BATCH).max(kick.len().div_ceil(BATCH));
  let mut jobs = tokio::task::JoinSet::new();
  for i in 0..calls {
    let part = |all: &[Box<str>]| all.iter().skip(i * BATCH).take(BATCH).cloned().collect::<Vec<_>>();
    let (tw, kk) = (part(&twitch), part(&kick));
    // names were checked by live_dots::askable ([a-z0-9_-]), so they need no escaping
    let url = format!("{ORIGIN}/api/platform/live-status?channels={}&kick_channels={}", tw.join(","), kk.join(","));
    let req = http.get(url).timeout(Duration::from_secs(8));
    jobs.spawn(async move {
      let (status, v) = social::call(req).await;
      let a = if status == 200 { live_dots::parse(&v) } else { live_dots::Answer::default() };
      let facts = if status == 200 { live_dots::facts(&v) } else { Default::default() };
      // a name the server could not ask about is no answer: it is left out, so it keeps the dot it had
      let (tw, kk) = (live_dots::answered(&tw, &a.twitch_unknown), live_dots::answered(&kk, &a.kick_unknown));
      NetEvent::LiveDots { twitch: (tw, a.twitch), kick: (kk, a.kick), youtube: (Vec::new(), None), facts }
    });
  }
  for key in youtube.into_iter().take(YT_CAP) {
    let Some(name) = live_dots::yt_name(&key) else { continue };
    let req = http
      .get(format!("{ORIGIN}/api/live/info?platform=youtube&channel={}", crate::util::path_seg(&name)))
      .timeout(Duration::from_secs(8));
    jobs.spawn(async move {
      let (status, v) = social::call(req).await;
      let live = if status == 200 { live_dots::parse_yt(&v) } else { None };
      let yes: live_dots::Names = if live == Some(true) { vec![key.clone()] } else { Vec::new() };
      NetEvent::LiveDots {
        twitch: (Vec::new(), None),
        kick: (Vec::new(), None),
        youtube: (vec![key], live.map(|_| yes)),
        facts: Default::default(),
      }
    });
  }
  while let Some(Ok(ev)) = jobs.join_next().await {
    out.send(ev);
  }
}
