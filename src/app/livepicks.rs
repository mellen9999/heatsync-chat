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
    // told ahead of its line: kept for the line (30s), which is born with it; a line already on screen is
    // repainted by the id-keyed frame that follows, as before
    if let Some(a) = &f.ahead {
      self.live_picks.note_ahead(f.platform, &f.key, &a.user, &a.th, f.picks, std::time::Instant::now());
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
    let told = (!m.id.is_empty()).then(|| self.live_picks.get(p, key, &m.id)).flatten();
    let told = told.or_else(|| self.live_picks.get_ahead(p, key, &m.login, &m.body, std::time::Instant::now()));
    if let Some(picks) = told {
      let add: Vec<_> = picks.iter().filter(|h| vouches::names(&m.body, &h.0)).cloned().collect();
      vouches::merge(&mut m.extra().picks, add);
    }
  }
}

#[cfg(test)]
#[path = "tests_livepicks.rs"]
mod tests;
