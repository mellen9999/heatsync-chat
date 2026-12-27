// a youtube tab whose channel is not live (not live yet, its stream ended, chat off, a busy server) is asked about
// again now and then, so it lights up by itself when the next stream starts. the server answers a subscribe once and
// pushes nothing when a channel goes live later: without this a tab opened before the stream, or left open past its
// end, stays dead until the app restarts (the ext asks every few minutes, the terminal every 90s)
use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;

// how long a tab that is not live waits before it is asked again. the server allows 5 subscribes a minute a socket
const RETRY: Duration = Duration::from_secs(90);
// after this many asks that found nothing a tab is asked this rarely
const GIVE_UP_AFTER: u32 = 10;
const SLOW: Duration = Duration::from_secs(300);
// at most one ask across all tabs this often: a typed tab or a reconnect shares the same 5 a minute
const GAP: Duration = Duration::from_secs(20);
const MAX: usize = 64;

struct Slot {
  at: Instant,
  misses: u32,
}

#[derive(Default)]
pub(super) struct Asks {
  by: HashMap<Box<str>, Slot>,
  last: Option<Instant>,
}

// the statuses that say "nothing to read here right now", as opposed to a stream that is up (`connected`,
// `upcoming`: a waiting room is a chat the tab is in)
pub(super) fn waiting(status: &str) -> bool {
  matches!(status, "not-live" | "ended" | "chat-off" | "error" | "no-slot")
}

impl Asks {
  // a status came for the feed (the name its frames carry). a stream that is up needs no asking; one that is not
  // waits its turn, counting from this answer
  pub(super) fn note(&mut self, feed: &str, status: &str, now: Instant) {
    if !waiting(status) {
      self.by.remove(feed);
      return;
    }
    let misses = self.by.get(feed).map_or(0, |s| s.misses);
    if misses > 0 || self.by.len() < MAX {
      self.by.insert(feed.into(), Slot { at: now, misses });
    }
  }

  pub(super) fn forget(&mut self, feed: &str) {
    self.by.remove(feed);
  }

  // the one open feed to ask again now, if any, the way it is named in its frames
  pub(super) fn due<'a>(&mut self, open: impl Iterator<Item = &'a str>, now: Instant) -> Option<&'a str> {
    if self.last.is_some_and(|t| now.duration_since(t) < GAP) {
      return None;
    }
    for feed in open {
      let Some(s) = self.by.get_mut(feed) else { continue };
      let wait = if s.misses >= GIVE_UP_AFTER { SLOW } else { RETRY };
      if now.duration_since(s.at) >= wait {
        s.at = now;
        s.misses += 1;
        self.last = Some(now);
        return Some(feed);
      }
    }
    None
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_feed_that_is_not_live_is_asked_every_90s_then_every_5_min_and_a_live_one_never() {
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    let mut a = Asks::default();
    a.note("@lofi", "not-live", at(0));
    a.note("@up", "connected", at(0));
    let open = ["@lofi", "@up", "@gone"];
    assert_eq!(a.due(open.iter().copied(), at(89)), None, "too soon");
    assert_eq!(a.due(open.iter().copied(), at(90)), Some("@lofi"));
    assert_eq!(a.due(open.iter().copied(), at(91)), None, "asked just now");
    assert_eq!(a.due(open.iter().copied(), at(179)), None);
    assert_eq!(a.due(open.iter().copied(), at(180)), Some("@lofi"));
    // the answer is the same status again: the wait counts from it, and the misses carry on
    a.note("@lofi", "not-live", at(181));
    assert_eq!(a.due(open.iter().copied(), at(250)), None);
    assert_eq!(a.due(open.iter().copied(), at(271)), Some("@lofi"));
    // after ten asks that found nothing, five minutes between
    for _ in 0..8 {
      a.note("@lofi", "not-live", at(300));
      a.by.get_mut("@lofi").unwrap().at = at(0);
      a.last = None;
      a.due(open.iter().copied(), at(300));
    }
    a.note("@lofi", "ended", at(1000));
    assert_eq!(a.due(open.iter().copied(), at(1000 + 299)), None);
    assert_eq!(a.due(open.iter().copied(), at(1000 + 300)), Some("@lofi"));
    // it came up: no more asks, and a stream that ends starts the count again
    a.note("@lofi", "connected", at(1400));
    assert_eq!(a.due(open.iter().copied(), at(9999)), None);
    a.note("@lofi", "ended", at(2000));
    assert_eq!(a.due(open.iter().copied(), at(2089)), None);
    assert_eq!(a.due(open.iter().copied(), at(2090)), Some("@lofi"));
  }

  #[test]
  fn two_feeds_are_asked_twenty_seconds_apart_and_a_closed_one_never() {
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    let mut a = Asks::default();
    for f in ["@a", "@b", "@c"] {
      a.note(f, "chat-off", at(0));
    }
    a.forget("@c");
    let open = ["@a", "@b"];
    assert_eq!(a.due(open.iter().copied(), at(90)), Some("@a"));
    assert_eq!(a.due(open.iter().copied(), at(100)), None, "one ask in twenty seconds");
    assert_eq!(a.due(open.iter().copied(), at(110)), Some("@b"));
    assert_eq!(a.due(open.iter().copied(), at(130)), None, "@a was asked at 90: not due before 180");
    assert_eq!(a.due(["@c"].into_iter(), at(500)), None, "forgotten");
  }

  #[test]
  fn the_waiting_statuses_are_the_ones_that_say_nothing_is_there() {
    for s in ["not-live", "ended", "chat-off", "error", "no-slot"] {
      assert!(waiting(s), "{s}");
    }
    for s in ["connected", "upcoming", "weird"] {
      assert!(!waiting(s), "{s}");
    }
  }
}
