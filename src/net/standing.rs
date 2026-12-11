// who the app takes itself to be, for a send to ask before it goes anywhere. the login task writes it, the send
// path reads it: a person who is signed in but not yet vouched for (a slow heatsync) must never be told to log in
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::model::message::Platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
  // no login at all
  Out,
  // a login is in hand (from disk, or just made) and heatsync has not yet said who it is, or twitch chat is not in
  Checking,
  // vouched for
  In,
}

// a platform sign-in made only to send (no heatsync account): none, in hand but not yet usable (its token is being
// checked or renewed), or ready
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sendable {
  No,
  Checking,
  Ready,
}

#[derive(Clone)]
pub struct Standing(Arc<AtomicU8>, Arc<AtomicU8>);

// before the login task has looked, nothing is known: that is "checking", never "log in"
impl Default for Standing {
  fn default() -> Self {
    Standing(Arc::new(AtomicU8::new(Who::Checking as u8)), Arc::new(AtomicU8::new(0)))
  }
}

// two bits a platform in the second cell: twitch in the low pair, kick in the next
fn shift(p: Platform) -> Option<u8> {
  match p {
    Platform::Twitch => Some(0),
    Platform::Kick => Some(2),
    Platform::Youtube => None,
  }
}

impl Standing {
  pub fn get(&self) -> Who {
    match self.0.load(Ordering::Relaxed) {
      x if x == Who::Out as u8 => Who::Out,
      x if x == Who::In as u8 => Who::In,
      _ => Who::Checking,
    }
  }

  pub fn set(&self, w: Who) {
    self.0.store(w as u8, Ordering::Relaxed);
  }

  // what a send-only sign-in on `p` can do right now
  pub fn sendable(&self, p: Platform) -> Sendable {
    match shift(p).map(|s| self.1.load(Ordering::Relaxed) >> s & 3) {
      Some(2) => Sendable::Ready,
      Some(1) => Sendable::Checking,
      _ => Sendable::No,
    }
  }

  pub fn set_sendable(&self, p: Platform, v: Sendable) {
    let Some(s) = shift(p) else { return };
    let bits = match v {
      Sendable::No => 0,
      Sendable::Checking => 1,
      Sendable::Ready => 2,
    };
    let _ = self.1.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| Some(x & !(3 << s) | bits << s));
  }

  // does a leg on `p` wait? a heatsync login decides as `hold` says; with none, a send-only sign-in on that
  // platform lets the leg go (or makes it wait while its token is being checked)
  pub fn hold(&self, p: Platform) -> Option<Why> {
    match (self.get(), self.sendable(p)) {
      (Who::Out, Sendable::Ready) => None,
      (Who::Out, Sendable::Checking) => Some(Why::Checking),
      (who, _) => hold(who, p),
    }
  }
}

// why a line was held back before it went anywhere
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
  Out,
  Checking,
}

// one leg of a send that was not sent, by its send id
#[derive(Debug)]
pub struct Refusal {
  pub send: Option<Box<str>>,
  pub platform: Platform,
  pub chan: Box<str>,
  pub why: Why,
}

// does a leg on `p` wait? None = it may go. no login stops every feed; a login not yet checked stops only twitch
// (irc has no chat token yet), since kick and youtube go out with the login in hand
pub fn hold(who: Who, p: Platform) -> Option<Why> {
  match (who, p) {
    (Who::Out, _) => Some(Why::Out),
    (Who::Checking, Platform::Twitch) => Some(Why::Checking),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // no heatsync login: a sign-in made to send lets its own platform's leg go and nothing else
  #[test]
  fn a_send_only_sign_in_opens_its_own_platform_and_no_other() {
    let me = Standing::default();
    me.set(Who::Out);
    assert_eq!(me.hold(Platform::Twitch), Some(Why::Out));
    me.set_sendable(Platform::Twitch, Sendable::Checking);
    assert_eq!(me.hold(Platform::Twitch), Some(Why::Checking), "the token is being checked: wait, never 'log in'");
    me.set_sendable(Platform::Twitch, Sendable::Ready);
    assert_eq!(me.hold(Platform::Twitch), None);
    assert_eq!(me.hold(Platform::Kick), Some(Why::Out), "kick has none");
    assert_eq!(me.hold(Platform::Youtube), Some(Why::Out), "youtube sends only with a heatsync login");
    me.set_sendable(Platform::Kick, Sendable::Ready);
    me.set_sendable(Platform::Twitch, Sendable::No);
    assert_eq!((me.hold(Platform::Twitch), me.hold(Platform::Kick)), (Some(Why::Out), None), "pairs of bits apart");
    me.set_sendable(Platform::Youtube, Sendable::Ready);
    assert_eq!(me.hold(Platform::Youtube), Some(Why::Out));
  }

  // a heatsync login is what it was: it decides, and a send-only sign-in changes nothing under it
  #[test]
  fn a_heatsync_login_still_decides_when_there_is_one() {
    let me = Standing::default();
    me.set_sendable(Platform::Twitch, Sendable::Ready);
    me.set(Who::Checking);
    assert_eq!(me.hold(Platform::Twitch), Some(Why::Checking));
    me.set(Who::In);
    assert_eq!((me.hold(Platform::Twitch), me.hold(Platform::Kick), me.hold(Platform::Youtube)), (None, None, None));
  }
}
