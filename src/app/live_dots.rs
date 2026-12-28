// the red dot on a tab whose channel is live (ext data-live + updateLiveStatus): asked of heatsync every
// 90s (the ext's poll) and a moment after a tab or a linked feed opens; a go-live or sign-off on the
// socket moves it at once. a youtube feed is asked of heatsync's live lookup on the same cycle: its relay
// being connected moves no dot. a failed answer, or a name the server could not ask about, keeps the dots it had
use std::time::{Duration, Instant};

use super::App;
use crate::model::live_dots::{Facts, Names, askable};
use crate::model::message::Platform;
use crate::net::Cmd;

const EVERY: Duration = Duration::from_secs(90);
const SOON: Duration = Duration::from_secs(2);

impl App {
  pub(super) fn live_due(&self) -> Option<Instant> {
    self.live_due
  }

  // a new tab or feed: ask shortly, unless an ask is already that close
  pub(super) fn live_soon(&mut self) {
    let at = Instant::now() + SOON;
    if self.live_due.is_none_or(|t| t > at) {
      self.live_due = Some(at);
    }
  }

  pub(super) fn live_tick(&mut self, now: Instant) {
    self.live_due = Some(now + EVERY);
    let open = |p| -> Vec<Box<str>> {
      let mut v: Vec<Box<str>> = self
        .tabs
        .iter()
        .flat_map(|t| &t.sources)
        .filter(|s| s.0 == p && askable(p, &s.1))
        .map(|s| s.1.to_ascii_lowercase().into())
        .collect();
      v.sort();
      v.dedup();
      v
    };
    let (twitch, kick, youtube) = (open(Platform::Twitch), open(Platform::Kick), open(Platform::Youtube));
    let tabs = &self.tabs;
    let open =
      |p: Platform, k: &str| tabs.iter().any(|t| t.sources.iter().any(|s| s.0 == p && s.1.eq_ignore_ascii_case(k)));
    self.live.keep(open);
    self.live.rows.keep(open);
    self.yt_off.retain(|k| open(Platform::Youtube, k));
    if !twitch.is_empty() || !kick.is_empty() || !youtube.is_empty() {
      self.net.send(Cmd::LiveDots(twitch, kick, youtube));
    }
  }

  pub(super) fn on_live_dots(&mut self, answers: [(Platform, Names, Option<Names>); 3], facts: Facts) {
    let mut changed = false;
    let mut lines = Vec::new();
    for (p, asked, live) in answers {
      if let Some(live) = live {
        changed |= self.live.answer(p, &asked, &live);
        // a room's frames come only when the server can watch that channel (a device with no heatsync login is sent
        // none): what changed between two answers is the tabs' went-live, switched-to and went-offline rows, and what
        // a frame already said is not said again (`Rows::tell`)
        lines.extend(self.live.rows.answer(p, &asked, &live, &facts.games, &facts.unknown));
      }
    }
    for l in lines {
      self.on_stream(l);
    }
    if changed {
      self.bar_dirty = true;
      self.input_dirty = true;
      self.wake();
    }
  }

  // the socket or the relay said so: now, not at the next poll
  pub(super) fn live_mark(&mut self, p: Platform, key: &str, on: bool) {
    if self.live.set(p, key, on) {
      self.bar_dirty = true;
      self.input_dirty = true;
      self.wake();
    }
  }
}
