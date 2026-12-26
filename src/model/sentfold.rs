// one send to several feeds comes back once per feed, and should read as one line (ext isSentEcho). a send is
// remembered for thirty seconds (the send fold law: youtube's poll can trail by that); the first echo of it shows, and every other feed's copy of that same send is
// dropped. an echo is claimed by the oldest send that hasn't taken one from its platform yet, so two sends of
// the same words stay two lines. what arrives is counted, not what was expected: an echo nobody predicted still
// folds instead of showing a second time
use std::collections::VecDeque;

use super::message::Platform;

// shared/send-fold.vectors.json: an own copy with no send id folds inside 30s
pub const WINDOW_MS: i64 = 30_000;
const MAX: usize = 16;

struct Entry {
  text: Box<str>,
  at: i64,
  // twitch puts `@name ` in front of a reply's echo
  reply: bool,
  seen: Vec<Platform>,
  // the copies that were drawn: each one's feed and room
  shown: Vec<(Platform, Box<str>)>,
}

impl Entry {
  fn matches(&self, body: &str) -> bool {
    let body = body.trim();
    if *self.text == *body {
      return true;
    }
    // the youtube copy of a reply opens with its own `@name`, twitch's echo with the parent's: one word off
    self.reply
      && body
        .split_once(char::is_whitespace)
        .is_some_and(|(at, rest)| at.starts_with('@') && *self.text == *rest.trim_start())
  }
}

#[derive(Default)]
pub struct Sent(VecDeque<Entry>);

impl Sent {
  // a send that went to several feeds (one feed has nothing to fold). `text` as the echo will read: a /me
  // without its `/me `
  pub fn track(&mut self, now: i64, text: &str, reply: bool) {
    self.0.retain(|e| now - e.at <= WINDOW_MS);
    if self.0.len() == MAX {
      self.0.pop_front();
    }
    self.0.push_back(Entry { text: text.trim().into(), at: now, reply, seen: Vec::new(), shown: Vec::new() });
  }

  // one of your lines arrived from `p` in `room`: true = a copy of a send already on screen, don't show it.
  // `with(p, room)` says whether a copy drawn from that feed and room was drawn where this one would be (a tab that
  // carries both feeds and shows the first): a copy drawn in another tab, or one no tab shows, is no copy of this
  // one's, and this one shows. a line another device of
  // yours sent to twitch and kick reaches a twitch tab and a kick tab apart, and each needs its own
  pub fn folds(
    &mut self,
    now: i64,
    p: Platform,
    room: &str,
    body: &str,
    with: impl Fn(Platform, &str) -> bool,
  ) -> bool {
    if super::hsorigin::broken(2) {
      return false;
    }
    self.0.retain(|e| now - e.at <= WINDOW_MS);
    for e in self.0.iter_mut() {
      // a feed that already echoed this send means the line belongs to a later send of the same words
      if !e.matches(body) || e.seen.contains(&p) {
        continue;
      }
      e.seen.push(p);
      if e.shown.iter().any(|(fp, fr)| with(*fp, fr)) {
        return true;
      }
      e.shown.push((p, room.into()));
      return false;
    }
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use Platform::*;

  fn together(_: Platform, _: &str) -> bool {
    true
  }

  #[test]
  fn one_send_to_all_feeds_shows_once() {
    let mut s = Sent::default();
    s.track(0, "gg wp", false);
    assert!(!s.folds(100, Twitch, "room", "gg wp", together), "the first echo shows");
    assert!(s.folds(300, Kick, "room", "gg wp", together));
    assert!(s.folds(900, Youtube, "room", "gg wp", together));
  }

  #[test]
  fn a_partial_return_still_shows_one() {
    let mut s = Sent::default();
    s.track(0, "gg", false);
    // youtube never comes back (it failed); twitch is first and kick folds
    assert!(!s.folds(50, Twitch, "room", "gg", together));
    assert!(s.folds(80, Kick, "room", "gg", together));
    // only one echo at all: it shows
    let mut s = Sent::default();
    s.track(0, "hi", false);
    assert!(!s.folds(10, Kick, "room", "hi", together));
  }

  #[test]
  fn the_same_words_sent_twice_are_two_lines() {
    let mut s = Sent::default();
    s.track(0, "lol", false);
    s.track(1000, "lol", false);
    assert!(!s.folds(1100, Twitch, "room", "lol", together));
    assert!(s.folds(1200, Kick, "room", "lol", together));
    // twitch again: the second send's own echo
    assert!(!s.folds(1300, Twitch, "room", "lol", together));
    assert!(s.folds(1400, Kick, "room", "lol", together));
  }

  #[test]
  fn timing_is_thirty_seconds_then_it_is_a_new_line() {
    let mut s = Sent::default();
    s.track(0, "x", false);
    assert!(!s.folds(WINDOW_MS - 1, Twitch, "room", "x", together));
    assert!(s.folds(WINDOW_MS, Kick, "room", "x", together), "thirty seconds on is still the send");
    assert!(!s.folds(WINDOW_MS + 1, Youtube, "room", "x", together), "past it, it is someone repeating you");
    // nothing sent, nothing folded
    assert!(!Sent::default().folds(0, Twitch, "room", "x", together));
  }

  #[test]
  fn other_words_and_a_reply_echo() {
    let mut s = Sent::default();
    s.track(0, "gg", false);
    assert!(!s.folds(10, Twitch, "room", "gg ez", together), "other words");
    assert!(!s.folds(20, Twitch, "room", "gg", together));
    assert!(!s.folds(30, Kick, "room", "@bob gg", together), "a stranger's @ is not a reply echo of a plain send");
    let mut s = Sent::default();
    s.track(0, "gg", true);
    assert!(!s.folds(10, Twitch, "room", "@bob gg", together));
    assert!(s.folds(20, Youtube, "room", "@bob  gg", together));
    assert!(s.folds(30, Kick, "room", "gg", together));
  }

  #[test]
  fn a_copy_drawn_in_another_tab_is_no_copy_of_this_ones() {
    let mut s = Sent::default();
    s.track(0, "gg", false);
    // kick's line was drawn where twitch's will not be: twitch's shows too
    assert!(!s.folds(10, Kick, "x_q", "gg", together));
    assert!(!s.folds(20, Twitch, "fo_one", "gg", |p, r| (p, r) == (Twitch, "fo_one")));
    // a tab that carries kick's room folds it
    let mut s = Sent::default();
    s.track(0, "gg", false);
    assert!(!s.folds(10, Kick, "x_q", "gg", together));
    assert!(s.folds(20, Twitch, "fo_one", "gg", |p, r| (p, r) == (Kick, "x_q")));
  }

  #[test]
  fn bounded() {
    let mut s = Sent::default();
    for i in 0..100 {
      s.track(i, "a", false);
    }
    assert_eq!(s.0.len(), MAX);
  }
}
