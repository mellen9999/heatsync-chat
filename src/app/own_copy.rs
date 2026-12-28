// a line of yours said on another device (the phone, the extension, the terminal app) is handed to this app twice:
// by twitch's irc socket, and as heatsync's copy of the room (net/hs_ws/ownline.rs). the socket is first and wins. the
// room's copy waits GRACE_MS and is drawn only if the socket never delivered that line, so a line of yours from
// another device shows live, whichever road it came by, and never twice
use super::App;
use crate::model::message::{Message, Platform};
use crate::net::irc::Chat;
use crate::util::time::now_ms;
use std::time::{Duration, Instant};

// longer than the waits a socket's own copy can sit in (own_wait.rs, tickets.rs)
pub(super) const GRACE_MS: i64 = 1200;
const HELD: usize = 32;

#[derive(Default)]
pub struct OwnCopy {
  // (due, room, the line), in the order they came
  held: Vec<(i64, Box<str>, Message)>,
}

impl OwnCopy {
  pub fn due(&self) -> Option<Instant> {
    let at = self.held.iter().map(|h| h.0).min()?;
    Some(Instant::now() + Duration::from_millis((at - now_ms()).max(0) as u64))
  }
}

impl App {
  pub(super) fn hold_own_copy(&mut self, chan: Box<str>, m: Message) {
    let held = &mut self.own_copy.held;
    // the socket already handed it over, or this copy is already waiting
    if self.delivered.has(Platform::Twitch, &m.id) || held.iter().any(|h| h.2.id == m.id) {
      return;
    }
    if held.len() == HELD {
      held.remove(0);
    }
    held.push((now_ms() + GRACE_MS, chan, m));
    self.wake();
  }

  // the wait is over for the copies that waited out their time: each is drawn as a line off the socket is, unless
  // the socket has delivered it since
  pub(super) fn own_copy_tick(&mut self) {
    let now = now_ms();
    let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.own_copy.held).into_iter().partition(|h| h.0 <= now);
    self.own_copy.held = keep;
    for (_, chan, m) in due {
      if !self.delivered.has(Platform::Twitch, &m.id) {
        self.on_chat(&chan, Chat::Msg(m));
      }
    }
  }

  // the wait is over for every held copy (tests)
  #[cfg(test)]
  pub(super) fn own_copy_over(&mut self) {
    for h in &mut self.own_copy.held {
      h.0 = 0;
    }
    self.own_copy_tick();
  }
}
