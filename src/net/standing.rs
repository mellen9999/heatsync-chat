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

#[derive(Clone)]
pub struct Standing(Arc<AtomicU8>);

// before the login task has looked, nothing is known: that is "checking", never "log in"
impl Default for Standing {
  fn default() -> Self {
    Standing(Arc::new(AtomicU8::new(Who::Checking as u8)))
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
