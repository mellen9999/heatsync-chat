// the lines already delivered live, by (platform, id): a line a feed hands over again (a socket that came back and
// read its buffer twice) is never a second row. bounded, oldest forgotten
use std::collections::{HashSet, VecDeque};

use super::message::Platform;

const KEEP: usize = 4096;

#[derive(Default)]
pub struct Delivered {
  seen: HashSet<(Platform, Box<str>)>,
  order: VecDeque<(Platform, Box<str>)>,
  // the lines that came first as history (a catch-up, the archive), not live: their live copy has not arrived
  old: HashSet<(Platform, Box<str>)>,
}

impl Delivered {
  // has this line been delivered already (asked, not counted)
  pub fn has(&self, p: Platform, id: &str) -> bool {
    !id.is_empty() && self.seen.contains(&(p, Box::<str>::from(id)))
  }

  // a line that came as history: counted like a live one (its live copy is not a second row) and remembered as
  // history, so that copy can still ping (`late`)
  pub fn first_old(&mut self, p: Platform, id: &str) -> bool {
    let new = self.first(p, id);
    if new && !id.is_empty() {
      self.old.insert((p, Box::<str>::from(id)));
    }
    new
  }

  // true once, for the live copy of a line that was counted as history: the row is there, the ping is not
  pub fn late(&mut self, p: Platform, id: &str) -> bool {
    !id.is_empty() && self.old.remove(&(p, Box::<str>::from(id)))
  }

  // true = the first delivery of this line (a line with no id is always new)
  pub fn first(&mut self, p: Platform, id: &str) -> bool {
    if id.is_empty() {
      return true;
    }
    let key = (p, Box::<str>::from(id));
    if !self.seen.insert(key.clone()) {
      return false;
    }
    self.order.push_back(key);
    if self.order.len() > KEEP
      && let Some(old) = self.order.pop_front()
    {
      self.old.remove(&old);
      self.seen.remove(&old);
    }
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_line_is_new_once_per_platform_and_the_oldest_is_forgotten() {
    let mut d = Delivered::default();
    assert!(d.first(Platform::Kick, "a") && !d.first(Platform::Kick, "a"));
    assert!(d.first(Platform::Twitch, "a"), "another platform's id is another line");
    assert!(d.first(Platform::Kick, "") && d.first(Platform::Kick, ""), "no id, no judgement");
    for i in 0..KEEP {
      d.first(Platform::Twitch, &format!("n{i}"));
    }
    assert!(d.first(Platform::Kick, "a"), "forgotten after KEEP newer lines");
  }

  #[test]
  fn a_line_that_came_as_history_is_late_once_for_its_live_copy() {
    let mut d = Delivered::default();
    assert!(d.first_old(Platform::Twitch, "h") && !d.first_old(Platform::Twitch, "h"));
    assert!(!d.first(Platform::Twitch, "h"), "the live copy is not new");
    assert!(d.late(Platform::Twitch, "h"), "but it is the late one, once");
    assert!(!d.late(Platform::Twitch, "h") && !d.first(Platform::Twitch, "h"));
    // a line that came live first is never late
    assert!(d.first(Platform::Twitch, "l") && !d.late(Platform::Twitch, "l"));
    assert!(!d.late(Platform::Twitch, "") && !d.late(Platform::Kick, "h"));
  }
}
