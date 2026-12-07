// a sender's pick, told to the room (`chat:refs`, net::livepicks): the line draws it over the room's emote of the
// same name. it reaches a line born after the frame (held by platform + room + id, bounded) and a row already on
// screen (which alone lays out again), never by words, and only for a room a tab here holds
use super::App;
use crate::heatsync::vouches;
use crate::model::message::{Message, Platform};

impl App {
  // heatsync tells the room what a line was sent with
  pub(super) fn on_picks(&mut self, f: crate::net::livepicks::Frame) {
    let tabs = self.tabs_with(f.platform, &f.key);
    if tabs.is_empty() {
      return;
    }
    self.live_picks.note(f.platform, &f.key, &f.id, f.picks.clone());
    let mut any = false;
    for i in tabs {
      for v in self.tabs[i].views() {
        any |= v.late_live_pick(f.platform, &f.id, &f.picks);
      }
    }
    if any {
      self.wake();
    }
  }

  // a line about to be drawn: the pick `chat:refs` told before it came, for the words it holds
  pub(super) fn born_with_picks(&self, p: Platform, key: &str, m: &mut Message) {
    if m.id.is_empty() {
      return;
    }
    if let Some(picks) = self.live_picks.get(p, key, &m.id) {
      let add: Vec<_> = picks.iter().filter(|h| vouches::names(&m.body, &h.0)).cloned().collect();
      vouches::merge(&mut m.extra().picks, add);
    }
  }
}

#[cfg(test)]
#[path = "tests_livepicks.rs"]
mod tests;
