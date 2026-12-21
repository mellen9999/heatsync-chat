// opening a post's thread counts one heat click for the post, as the site and the extension do: from a signed-in
// reader only, never your own post, and at most once a minute for one post (the server's own window, so a
// second ask in that minute would only be refused). what is kept here is which posts were counted and when
use std::collections::VecDeque;

// the server's window: one click per post per person per minute
const WINDOW_MS: i64 = 60_000;
// the posts remembered: older ones are out of the window anyway
const KEEP: usize = 32;

// a post id as the server takes it: base36, 1 to 12 characters
pub fn id(s: &str) -> bool {
  (1..=12).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

#[derive(Default)]
pub struct Sent(VecDeque<(Box<str>, i64)>);

impl Sent {
  // true = this post may be counted now, and is noted as counted
  pub fn due(&mut self, post: &str, now: i64) -> bool {
    self.0.retain(|(_, at)| now - at < WINDOW_MS);
    if self.0.iter().any(|(p, _)| &**p == post) {
      return false;
    }
    if self.0.len() >= KEEP {
      self.0.pop_front();
    }
    self.0.push_back((post.into(), now));
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_id_is_plain_base36() {
    for ok in ["0", "00004c", "zzzzzzzzzzzz"] {
      assert!(id(ok), "{ok}");
    }
    for bad in ["", "A1", "a/b", "../x", "0000000000000", "é", "a b"] {
      assert!(!id(bad), "{bad:?}");
    }
  }

  #[test]
  fn a_post_is_counted_once_a_minute() {
    let mut s = Sent::default();
    assert!(s.due("a1", 0));
    assert!(!s.due("a1", 59_999));
    assert!(s.due("b2", 1_000), "another post is its own count");
    assert!(s.due("a1", 60_000), "the window ended");
  }

  #[test]
  fn the_memory_is_bounded() {
    let mut s = Sent::default();
    for i in 0..100 {
      assert!(s.due(&format!("p{i}"), 1));
    }
    assert!(s.0.len() <= KEEP);
  }
}
