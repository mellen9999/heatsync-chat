// lending a twitch send's echo to the row another feed drew first, and marking the legs of a send that joined
use super::{App, Message, Platform};
use crate::model::origin::RACE_MS;

impl App {
  // `born`: lines of a send to twitch that another feed's echo is drawing first. only the tabs that have a twitch feed
  // (the others never get its copy, as `lend_twitch_room`)
  pub(super) fn lend_born(&mut self, p: Platform, key: &str, born: &[Message]) {
    let mut any = false;
    for i in self.tabs_with(p, key) {
      if !self.tabs[i].sources.iter().any(|s| s.0 == Platform::Twitch) {
        continue;
      }
      for v in self.tabs[i].views() {
        for m in born {
          any |= v.lend_twitch(|r| r.platform == p && r.id == m.id);
        }
      }
    }
    if any {
      self.wake();
    }
  }

  // your twitch echo folded into the copy of the send another feed's echo already put on screen: that row stands
  // for both legs, so it reads its words in the twitch room (emotes::resolve room_platform). only the tabs that
  // have this twitch feed: a tab with no twitch leg never had the copy, and draws its row as its own platform's
  pub(super) fn lend_twitch_room(&mut self, ch: &str, twitch: &Message) {
    use crate::model::origin::same_words;
    let me = &self.mentions;
    let mut any = false;
    for i in self.tabs_with(Platform::Twitch, ch) {
      for v in self.tabs[i].views() {
        any |= v.lend_twitch(|m| {
          m.kind.said() && me.mine(m) && (m.ts - twitch.ts).abs() < RACE_MS && same_words(&twitch.body, &m.body)
        });
      }
    }
    if any {
      self.wake();
    }
  }

  // a copy of your send from `p` folded away into the row another feed already drew: that row stands for two legs
  // of one send now, and wears [H]. only the tabs that carry this feed, as the fold itself (`drawn_with`)
  pub(super) fn legs_joined(&mut self, p: Platform, key: &str, copy: &Message) {
    use crate::model::origin::same_words;
    let me = &self.mentions;
    let mut any = false;
    for i in self.tabs_with(p, key) {
      for v in self.tabs[i].views() {
        any |= v.mark_legs(p, |m| {
          m.platform != p
            && m.kind.said()
            && me.mine(m)
            && (m.ts - copy.ts).abs() < crate::model::sentfold::WINDOW_MS
            && same_words(&copy.body, &m.body)
        });
      }
    }
    if any {
      self.wake();
    }
  }
}
