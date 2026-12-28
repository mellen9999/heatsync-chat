// the lines already delivered live, by (platform, id): a line a feed hands over again (a socket that came back and
// read its buffer twice) is never a second row. bounded, oldest forgotten
use std::collections::{HashSet, VecDeque};

use super::message::Platform;

const KEEP: usize = 4096;

#[derive(Default)]
pub struct Delivered {
  seen: HashSet<(Platform, Box<str>)>,
  order: VecDeque<(Platform, Box<str>)>,
}

impl Delivered {
  // has this line been delivered already (asked, not counted)
  pub fn has(&self, p: Platform, id: &str) -> bool {
    !id.is_empty() && self.seen.contains(&(p, Box::<str>::from(id)))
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
}
