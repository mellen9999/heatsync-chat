// "now" for code that ages a stamp. tests age by moving this forward: an Instant
// before boot can't exist on windows, so `Instant::now() - 10 min` panics on a fresh box
use std::time::Instant;

#[cfg(not(test))]
pub fn now() -> Instant {
  Instant::now()
}

#[cfg(test)]
thread_local! {
  static SKEW: std::cell::Cell<std::time::Duration> = const { std::cell::Cell::new(std::time::Duration::ZERO) };
}

#[cfg(test)]
pub fn now() -> Instant {
  Instant::now() + SKEW.with(|s| s.get())
}

// tests: every later `now()` reads this much further on
#[cfg(test)]
pub fn age_by(by: std::time::Duration) {
  SKEW.with(|s| s.set(s.get() + by));
}
