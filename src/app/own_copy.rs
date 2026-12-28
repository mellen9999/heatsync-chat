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
  // from the loop's own `now`: a time rebuilt from the clock at each ask is always a hair past it, so a wait that
  // is over never read as due and the tick never ran (the held lines waited for a word that may never come)
  pub fn due(&self, now: Instant) -> Option<Instant> {
    let at = self.held.iter().map(|h| h.0).min()?;
    Some(now + Duration::from_millis((at - now_ms()).max(0) as u64))
  }
}

impl App {
  // one line of `own-trace.log` for a line of yours: its room, the road it came by, its id and what became of it
  pub(super) fn own_trace(&self, road: &str, room: &str, m: &Message, what: impl std::fmt::Display) {
    if crate::util::trace::on() && m.kind.said() && self.mentions.mine(m) {
      crate::util::trace::own(format_args!("own {road} #{room} id={} {what}", m.id));
    }
  }

  pub(super) fn hold_own_copy(&mut self, chan: Box<str>, m: Message) {
    // the socket already handed it over, or this copy is already waiting
    if self.delivered.has(Platform::Twitch, &m.id) || self.own_copy.held.iter().any(|h| h.2.id == m.id) {
      self.own_trace("heatsync copy", &chan, &m, "dropped: the socket already handed it over, or it is held");
      return;
    }
    self.own_trace("heatsync copy", &chan, &m, "held 1.2s for the socket");
    let held = &mut self.own_copy.held;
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
      if self.delivered.has(Platform::Twitch, &m.id) {
        self.own_trace("heatsync copy", &chan, &m, "dropped: the socket handed it over meanwhile");
      } else {
        self.own_trace("heatsync copy", &chan, &m, "let go to draw");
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
