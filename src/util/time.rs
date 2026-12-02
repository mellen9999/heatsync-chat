// wall clock helpers; local time from the system (libc, or win32 on windows) so dst/tz follow it
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg_attr(unix, path = "local_unix.rs")]
#[cfg_attr(windows, path = "local_windows.rs")]
mod local;

// tests move the clock by hand (a send's legs can land hours apart); every other build reads the system's
#[cfg(test)]
thread_local!(static CLOCK: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) });

#[cfg(test)]
pub fn set_now(ms: i64) {
  CLOCK.set(Some(ms));
}

pub fn now_ms() -> i64 {
  #[cfg(test)]
  if let Some(t) = CLOCK.get() {
    return t;
  }
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

// the wall clock in local time, the one formatter for a chat row's time: "16:05", or the ext's 12h form "4:05pm";
// `seconds` adds them: "16:05:09", "4:05:09pm"
pub fn clock(ms: i64, twelve: bool, seconds: bool) -> String {
  match Local::of(ms) {
    Some(t) => face(t.h, t.mi, seconds.then_some(t.s), twelve),
    None if seconds => "--:--:--".into(),
    None => "--:--".into(),
  }
}

// a moment broken into local calendar parts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
  pub y: i32,
  pub mo: u32,
  pub d: u32,
  pub h: u32,
  pub mi: u32,
  pub s: u32,
}

impl Local {
  // None when the system can't say (a time out of range)
  pub fn of(ms: i64) -> Option<Local> {
    local::of(ms)
  }

  // "2026-11-06"
  pub fn day(self) -> String {
    format!("{:04}-{:02}-{:02}", self.y, self.mo, self.d)
  }

  // "09:05:03"
  pub fn hms(self) -> String {
    format!("{:02}:{:02}:{:02}", self.h, self.mi, self.s)
  }
}

fn face(h: u32, m: u32, s: Option<u32>, twelve: bool) -> String {
  let sec = s.map_or_else(String::new, |s| format!(":{s:02}"));
  if !twelve {
    return format!("{h:02}:{m:02}{sec}");
  }
  let h12 = if h.is_multiple_of(12) { 12 } else { h % 12 };
  format!("{h12}:{m:02}{sec}{}", if h >= 12 { "pm" } else { "am" })
}

// "hh:mm" in local time
pub fn hhmm(ms: i64) -> String {
  clock(ms, false, false)
}

// "2026-10-30T22:26:51.099Z" → unix ms (utc only; that's all the archive emits)
pub fn parse_iso(s: &str) -> Option<i64> {
  let b = s.as_bytes();
  if b.len() < 19 || b[4] != b'-' || b[10] != b'T' {
    return None;
  }
  let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
  let (y, mo, d, h, mi, se) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
  let ms = s.get(20..23).and_then(|f| f.parse::<i64>().ok()).filter(|_| b.get(19) == Some(&b'.')).unwrap_or(0);
  // days from civil (howard hinnant)
  let (y2, m2) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
  let era = y2.div_euclid(400);
  let yoe = y2 - era * 400;
  let doy = (153 * m2 + 2) / 5 + d - 1;
  let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
  let days = era * 146097 + doe - 719468;
  Some(((days * 24 + h) * 60 + mi) * 60_000 + se * 1000 + ms)
}

// unix ms → (year, month, day, hour, minute, second) in utc
fn civil(ms: i64) -> (i64, i64, i64, i64, i64, i64) {
  let secs = ms.div_euclid(1000);
  let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
  // civil from days (howard hinnant)
  let z = days + 719468;
  let era = z.div_euclid(146097);
  let doe = z - era * 146097;
  let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
  let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
  let mp = (5 * doy + 2) / 153;
  let d = doy - (153 * mp + 2) / 5 + 1;
  let m = if mp < 10 { mp + 3 } else { mp - 9 };
  let y = yoe + era * 400 + i64::from(m <= 2);
  (y, m, d, rem / 3600, rem % 3600 / 60, rem % 60)
}

// "2026-10-30": the utc day (the archive partitions on it)
pub fn utc_day(ms: i64) -> String {
  let (y, m, d, ..) = civil(ms);
  format!("{y:04}-{m:02}-{d:02}")
}

// "2026-10-30T22:26:51Z": utc, as a file says when it was written
pub fn utc_iso(ms: i64) -> String {
  let (y, m, d, h, mi, s) = civil(ms);
  format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

// "10-30 22:26:51": utc, as the archive keeps it
pub fn utc_stamp(ms: i64) -> String {
  let (_, m, d, h, mi, s) = civil(ms);
  format!("{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

// "90", "30s", "10m", "2h", "3d" → seconds. None = not a length
pub fn span(s: &str) -> Option<u64> {
  let s = s.trim().to_ascii_lowercase();
  let (num, mult) = match s.chars().last()? {
    'd' => (&s[..s.len() - 1], 86400),
    'h' => (&s[..s.len() - 1], 3600),
    'm' => (&s[..s.len() - 1], 60),
    's' => (&s[..s.len() - 1], 1),
    c if c.is_ascii_digit() => (&s[..], 1),
    _ => return None,
  };
  num.parse::<u64>().ok()?.checked_mul(mult)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn twelve_hour_clock_is_the_exts() {
    assert_eq!(face(0, 5, None, true), "12:05am");
    assert_eq!(face(9, 30, None, true), "9:30am");
    assert_eq!(face(12, 0, None, true), "12:00pm");
    assert_eq!(face(16, 5, None, true), "4:05pm");
    assert_eq!(face(23, 59, None, true), "11:59pm");
    assert_eq!(face(16, 5, None, false), "16:05");
    assert_eq!(face(0, 5, None, false), "00:05");
  }

  #[test]
  fn seconds_join_the_clock_in_both_forms() {
    assert_eq!(face(16, 5, Some(9), false), "16:05:09");
    assert_eq!(face(16, 5, Some(9), true), "4:05:09pm");
    assert_eq!(face(0, 0, Some(0), true), "12:00:00am");
    assert_eq!(face(0, 0, Some(0), false), "00:00:00");
    assert_eq!(face(23, 59, Some(59), true), "11:59:59pm");
    // end to end, whatever zone this runs in: the same moment, with and without
    let ms = parse_iso("2026-10-30T22:26:51.099Z").unwrap();
    let t = Local::of(ms).unwrap();
    assert_eq!(clock(ms, false, true), t.hms());
    assert_eq!(clock(ms, false, false), t.hms()[..5]);
    assert_eq!(clock(ms, true, true), face(t.h, t.mi, Some(t.s), true));
    assert!(clock(ms, true, true).ends_with(":51am") || clock(ms, true, true).ends_with(":51pm"));
  }

  #[test]
  fn spans() {
    assert_eq!(span("90"), Some(90));
    assert_eq!(span("10M"), Some(600));
    assert_eq!(span("2h"), Some(7200));
    assert_eq!(span("3d"), Some(259200));
    assert_eq!(span("x"), None);
    assert_eq!(span(""), None);
    assert_eq!(span("99999999999999999999d"), None);
  }

  #[test]
  fn iso() {
    assert_eq!(parse_iso("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_iso("2026-10-30T22:26:51.099Z"), Some(1793399211099));
    assert_eq!(parse_iso("garbage"), None);
  }

  #[test]
  fn utc_day_and_stamp_round_trip_across_midnight() {
    let t = parse_iso("2026-10-30T22:26:51.099Z").unwrap();
    assert_eq!((utc_day(t).as_str(), utc_stamp(t).as_str()), ("2026-10-30", "10-30 22:26:51"));
    let before = parse_iso("2026-10-31T23:59:59.999Z").unwrap();
    assert_eq!(utc_day(before), "2026-10-31");
    assert_eq!(utc_day(before + 1), "2026-11-01", "one ms later is the next utc day");
    assert_eq!(utc_day(parse_iso("2024-02-29T12:00:00Z").unwrap()), "2024-02-29");
    assert_eq!(utc_day(0), "1970-01-01");
    assert_eq!(utc_day(-1), "1969-12-31");
  }
}
