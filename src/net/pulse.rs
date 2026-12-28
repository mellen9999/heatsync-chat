// is a socket still alive? every frame we read counts; a quiet one is asked (a ping) and, once the asks
// go unanswered, called dead. the check runs on a short tick so the worst case is DEAD_AFTER + TICK, not
// minutes. pure over an `Instant`, so a test hands it any clock
use std::time::Duration;
use tokio::time::Instant;

use crate::util::time::now_ms;

// how often the sockets look at their pulse
pub const TICK: Duration = Duration::from_secs(5);
// nothing read for this long: send a ping (and again each time as long, while it stays quiet)
pub const ASK_AFTER: Duration = Duration::from_secs(15);
// nothing read for longer than this: the socket is dead (three asks went unanswered)
pub const DEAD_AFTER: Duration = Duration::from_secs(45);

#[derive(Debug, PartialEq)]
pub enum Check {
  Fine,
  Ask,
  Dead,
}

// the wall clock ran this much further than the monotonic one between two looks: the machine slept
const SLEPT_MS: i64 = 15_000;

pub struct Pulse {
  heard: Instant,
  asked: Instant,
  // the monotonic and the wall clock at the last look. `Instant` stops while the machine is suspended (linux, mac), so
  // a night asleep reads as a few quiet seconds and a line the server dropped hours ago looks fine until twitch's own
  // timers give up on it; the wall clock does not stop
  look: (Instant, i64),
}

impl Pulse {
  pub fn new(now: Instant) -> Self {
    Pulse { heard: now, asked: now, look: (now, now_ms()) }
  }

  // a frame (of any kind) came in
  pub fn hear(&mut self, now: Instant) {
    self.heard = now;
    self.look = (now, now_ms());
  }

  // did the machine sleep since the last look (a frame, or a tick)?
  fn slept(&self, now: Instant) -> bool {
    let ran = now.saturating_duration_since(self.look.0).as_millis() as i64;
    now_ms().saturating_sub(self.look.1).saturating_sub(ran) > SLEPT_MS
  }

  // the tick: dead when quiet past DEAD_AFTER, or after a sleep; Ask when quiet and not asked within ASK_AFTER
  pub fn check(&mut self, now: Instant) -> Check {
    let quiet = now.saturating_duration_since(self.heard);
    if quiet > DEAD_AFTER || self.slept(now) {
      return Check::Dead;
    }
    self.look = (now, now_ms());
    if quiet >= ASK_AFTER && now.saturating_duration_since(self.asked) >= ASK_AFTER {
      self.asked = now;
      return Check::Ask;
    }
    Check::Fine
  }

  // dead alone, for a socket that sends its own beat
  pub fn dead(&self, now: Instant) -> bool {
    now.saturating_duration_since(self.heard) > DEAD_AFTER || self.slept(now)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_silent_socket_is_asked_then_called_dead_within_fifty_seconds() {
    let t0 = Instant::now();
    let mut p = Pulse::new(t0);
    let (mut asks, mut dead_at) = (0, None);
    for s in (5..=600).step_by(5) {
      match p.check(t0 + Duration::from_secs(s)) {
        Check::Ask => asks += 1,
        Check::Dead => {
          dead_at = Some(s);
          break;
        }
        Check::Fine => {}
      }
    }
    assert_eq!(dead_at, Some(50), "45s quiet, seen on the next 5s tick");
    assert_eq!(asks, 3, "asked at 15s, 30s and 45s, never every tick");
  }

  #[test]
  fn a_socket_that_answers_stays_up() {
    let t0 = Instant::now();
    let mut p = Pulse::new(t0);
    let mut asked_at = None;
    for s in (5..=3600).step_by(5) {
      let now = t0 + Duration::from_secs(s);
      // the answer to a ping lands on the next tick
      if asked_at.take().is_some() {
        p.hear(now);
      }
      match p.check(now) {
        Check::Dead => panic!("dead at {s}s"),
        Check::Ask => asked_at = Some(s),
        Check::Fine => {}
      }
    }
  }

  #[test]
  fn a_busy_socket_is_never_asked() {
    let t0 = Instant::now();
    let mut p = Pulse::new(t0);
    for s in 1..=300 {
      let now = t0 + Duration::from_secs(s);
      p.hear(now);
      assert_eq!(p.check(now), Check::Fine);
    }
  }

  // a laptop that slept: the clock jumped, the socket is long dead
  #[test]
  fn a_long_gap_is_dead_at_once() {
    let t0 = Instant::now();
    let mut p = Pulse::new(t0);
    assert_eq!(p.check(t0 + Duration::from_secs(3600)), Check::Dead);
  }

  // a laptop that slept: the monotonic clock stood still while the wall clock ran on. nothing here is quiet by
  // `Instant`, yet the line is long dead: the next look says so, and a clock set back or a stall does not
  #[test]
  fn a_night_asleep_is_dead_at_the_next_look_though_the_monotonic_clock_barely_moved() {
    use crate::util::time::set_now;
    let t0 = Instant::now();
    set_now(1_800_000_000_000);
    let mut p = Pulse::new(t0);
    p.hear(t0 + Duration::from_secs(2));
    set_now(1_800_000_000_000 + 8 * 3_600_000);
    assert!(p.dead(t0 + Duration::from_secs(3)));
    assert_eq!(p.check(t0 + Duration::from_secs(3)), Check::Dead);
    // a busy line that kept hearing is fine, whatever the wall clock says of the night before
    let mut q = Pulse::new(t0);
    set_now(1_800_000_000_000);
    q.hear(t0 + Duration::from_secs(1));
    set_now(1_800_000_000_000 + 4_000);
    assert_eq!(q.check(t0 + Duration::from_secs(5)), Check::Fine);
    // the clock set back is not a sleep
    set_now(1_700_000_000_000);
    assert_eq!(q.check(t0 + Duration::from_secs(10)), Check::Fine);
  }

  #[test]
  fn dead_alone_matches_the_limit() {
    let t0 = Instant::now();
    let p = Pulse::new(t0);
    assert!(!p.dead(t0 + DEAD_AFTER));
    assert!(p.dead(t0 + DEAD_AFTER + Duration::from_millis(1)));
  }
}
