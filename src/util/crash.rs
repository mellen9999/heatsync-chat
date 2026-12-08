// a crash anywhere leaves one line in crash.log (beside the settings) so it can be reported;
// long letter-digit runs are cut first, so a token caught in a message never lands on disk
use std::panic::PanicHookInfo;

pub const LOG: &str = "crash.log";

pub fn install() {
  let prev = std::panic::take_hook();
  std::panic::set_hook(Box::new(move |info| {
    let _ = crate::store::append(LOG, &line(info), 64 * 1024);
    prev(info);
  }));
}

fn line(info: &PanicHookInfo) -> String {
  let msg = info
    .payload()
    .downcast_ref::<&str>()
    .copied()
    .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
    .unwrap_or("?");
  let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
  stamp(&at, msg)
}

fn stamp(at: &str, msg: &str) -> String {
  let thread = std::thread::current().name().unwrap_or("?").to_owned();
  format!(
    "{} v{} {thread} {at}: {}\n",
    crate::util::time::now_ms() / 1000,
    env!("CARGO_PKG_VERSION"),
    redact(super::clamp(msg, 512))
  )
}

// a line for an end that is not a panic (the window system went away, the window could not open): the
// same file, the same shape, so one place says why the app is gone
pub fn note(what: &str) {
  let _ = crate::store::append(LOG, &stamp("", what), 64 * 1024);
}

// restarts after the window system dropped us: at most this many in this many seconds, then the app
// ends instead (a compositor that is gone for good would otherwise start it over and over). the times
// of the recent ones travel in the environment, which an exec keeps
const RESTARTS_MAX: usize = 3;
const RESTARTS_WINDOW_S: u64 = 60;
const RESTARTS_VAR: &str = "HEATSYNC_RESTARTS";

// `seen`: the saved times (unix seconds, comma-separated). the value to carry on if one more is allowed
fn restart_leave(seen: Option<&str>, now: u64) -> Option<String> {
  let mut times: Vec<u64> = seen
    .unwrap_or_default()
    .split(',')
    .filter_map(|t| t.parse().ok())
    .filter(|t| *t <= now && now - *t < RESTARTS_WINDOW_S)
    .collect();
  if times.len() >= RESTARTS_MAX {
    return None;
  }
  times.push(now);
  Some(times.iter().map(u64::to_string).collect::<Vec<_>>().join(","))
}

// the window system dropped the app: says why in the log and starts the app over in this one's place, if
// the rate allows. only returns when it did not start
pub fn restart(why: &str) -> std::io::Error {
  let now = (crate::util::time::now_ms() / 1000).max(0) as u64;
  let Some(carry) = restart_leave(std::env::var(RESTARTS_VAR).ok().as_deref(), now) else {
    note(&format!("{why}: not restarting, {RESTARTS_MAX} restarts in {RESTARTS_WINDOW_S}s already"));
    return std::io::Error::other("too many restarts");
  };
  note(&format!("{why}: restarting"));
  crate::net::update::restart(&[(RESTARTS_VAR, &carry)])
}

// any run of 20+ letters, digits, `-` or `_` reads as a secret: tokens, keys, ids. one line
fn redact(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  let mut run = String::new();
  let flush = |out: &mut String, run: &mut String| {
    out.push_str(if run.len() >= 20 { "[REDACTED]" } else { run });
    run.clear();
  };
  for c in s.chars() {
    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
      run.push(c);
    } else {
      flush(&mut out, &mut run);
      out.push(if c.is_control() { ' ' } else { c });
    }
  }
  flush(&mut out, &mut run);
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn restarts_are_rationed_and_old_ones_are_forgotten() {
    assert_eq!(restart_leave(None, 1000).as_deref(), Some("1000"));
    assert_eq!(restart_leave(Some("1000"), 1010).as_deref(), Some("1000,1010"));
    assert_eq!(restart_leave(Some("1000,1010"), 1020).as_deref(), Some("1000,1010,1020"));
    assert_eq!(restart_leave(Some("1000,1010,1020"), 1030), None, "a fourth inside the minute is refused");
    assert_eq!(restart_leave(Some("1000,1010,1020"), 1065).as_deref(), Some("1010,1020,1065"), "the old one aged out");
    // junk, the future and an empty value count for nothing
    assert_eq!(restart_leave(Some("x,,9999,1000"), 1010).as_deref(), Some("1000,1010"));
    assert_eq!(restart_leave(Some(""), 5).as_deref(), Some("5"));
  }

  #[test]
  fn a_note_is_one_redacted_line_like_a_crash() {
    let fake = "k9".repeat(12);
    let l = stamp("", &format!("window ended\nbad {fake}"));
    assert!(l.ends_with("window ended bad [REDACTED]\n") && l.matches('\n').count() == 1, "{l}");
    assert!(l.contains(concat!(" v", env!("CARGO_PKG_VERSION"), " ")));
  }

  #[test]
  fn long_runs_are_cut_and_the_rest_kept() {
    let fake = "k9".repeat(12);
    assert_eq!(redact(&format!("bad token oauth:{fake} here")), "bad token oauth:[REDACTED] here");
    assert_eq!(
      redact("index out of bounds: the len is 3 but the index is 9"),
      "index out of bounds: the len is 3 but the index is 9"
    );
    assert_eq!(redact("a\nb"), "a b");
  }
}
