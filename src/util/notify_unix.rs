// a desktop notification on unix: notify-send with an argument list, never a shell.
// a popup that can be clicked is sent with `-A default=open`: notify-send then waits and prints the action
// name when the popup body is clicked. what the click is about stays in this process, only the word `default`
// ever comes back from the daemon
use super::{Click, clickable, deliver};
use crate::i18n::t;
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

// desktops that keep popups in a tray leave a waiting notify-send alive for hours: past this many the oldest dies
const WAITERS: usize = 8;
// an old notify-send that doesn't know -A says so and exits at once; one that waited was not refused
const REFUSE_WITHIN: Duration = Duration::from_secs(2);

static MISSING: AtomicBool = AtomicBool::new(false);
// -A was refused once: every popup after it goes the old way
static NO_ACTION: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU64 = AtomicU64::new(1);
static LIVE: Mutex<Waiters<Child>> = Mutex::new(Waiters::new());

// the waiting children, oldest first, by id
struct Waiters<T>(VecDeque<(u64, T)>);

impl<T> Waiters<T> {
  const fn new() -> Self {
    Self(VecDeque::new())
  }

  // the oldest one if this makes more than WAITERS
  fn push(&mut self, id: u64, t: T) -> Option<T> {
    self.0.push_back((id, t));
    (self.0.len() > WAITERS).then(|| self.0.pop_front().map(|(_, t)| t)).flatten()
  }

  fn take(&mut self, id: u64) -> Option<T> {
    let i = self.0.iter().position(|(n, _)| *n == id)?;
    self.0.remove(i).map(|(_, t)| t)
  }

  fn drain(&mut self) -> Vec<T> {
    self.0.drain(..).map(|(_, t)| t).collect()
  }
}

fn live() -> std::sync::MutexGuard<'static, Waiters<Child>> {
  LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

// the argument list. title and body come after `--`, so text that looks like a flag is still text
pub(super) fn args(title: &str, body: &str, action: Option<&str>) -> Vec<String> {
  let mut a: Vec<String> = ["-a", "heatsync", "-t", "8000"].map(String::from).into();
  if let Some(label) = action {
    a.push("-A".into());
    a.push(format!("default={label}"));
  }
  a.extend(["--".into(), title.into(), body.into()]);
  a
}

// what notify-send printed: only the exact action name we asked for is a click
pub(super) fn picked(out: &str) -> bool {
  out.strip_suffix('\n').unwrap_or(out) == "default"
}

// a failed exit right after the start is an old notify-send turning -A down. a kill (no code) is ours
fn refused(code: Option<i32>, lived: Duration) -> bool {
  code.is_some_and(|c| c != 0) && lived < REFUSE_WITHIN
}

// true: show this popup again without -A. the refusal is remembered in `flag`, so it is said once
fn resend(code: Option<i32>, lived: Duration, flag: &AtomicBool) -> bool {
  let no = refused(code, lived);
  if no {
    flag.store(true, Ordering::Relaxed);
  }
  no
}

// `body` is already cleaned and capped. `click`: what a click on the popup asks for (None: nothing)
pub fn show(what: &str, title: &str, body: &str, click: Option<Click>) {
  match click.filter(|_| clickable() && !NO_ACTION.load(Ordering::Relaxed)) {
    Some(c) => wait_for_click(what, title, body, c),
    None => plain(what, title, body),
  }
}

fn command(args: &[String]) -> Command {
  let mut c = Command::new("notify-send");
  c.args(args).stdin(Stdio::null()).stderr(Stdio::null());
  c
}

fn missing(what: &str, e: std::io::Error) {
  if !MISSING.swap(true, Ordering::Relaxed) {
    eprintln!("{what} notifications need notify-send: {e}");
  }
}

fn plain(what: &str, title: &str, body: &str) {
  match command(&args(title, body, None)).stdout(Stdio::null()).spawn() {
    // reap it so a long session leaves no zombies
    Ok(mut child) => {
      std::thread::spawn(move || {
        let _ = child.wait();
      });
    }
    Err(e) => missing(what, e),
  }
}

fn wait_for_click(what: &str, title: &str, body: &str, click: Click) {
  let label = t("misc.notify.open");
  let mut child = match command(&args(title, body, Some(label))).stdout(Stdio::piped()).spawn() {
    Ok(c) => c,
    Err(e) => return missing(what, e),
  };
  let Some(out) = child.stdout.take() else {
    let _ = child.kill();
    let _ = child.wait();
    return plain(what, title, body);
  };
  let id = NEXT.fetch_add(1, Ordering::Relaxed);
  if let Some(old) = live().push(id, child) {
    stop(old);
  }
  let (what, title, body) = (what.to_owned(), title.to_owned(), body.to_owned());
  std::thread::spawn(move || wait_thread(id, out, click, [what, title, body]));
}

fn stop(mut c: Child) {
  let _ = c.kill();
  let _ = c.wait();
}

// reads what the child prints until it ends, then reaps it and acts. an entry already gone from LIVE was
// killed (the cap, or shutdown) and reaped there
fn wait_thread(id: u64, out: impl Read, click: Click, [what, title, body]: [String; 3]) {
  let started = Instant::now();
  let mut said = String::new();
  let _ = out.take(64).read_to_string(&mut said);
  let Some(mut child) = live().take(id) else { return };
  let code = child.wait().ok().and_then(|s| s.code());
  if resend(code, started.elapsed(), &NO_ACTION) {
    return plain(&what, &title, &body);
  }
  if picked(&said) {
    deliver(click);
  }
}

// the waiting notify-sends die with us
pub fn shutdown() {
  let all = live().drain();
  all.into_iter().for_each(stop);
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_action_flag_is_only_on_the_action_path_and_the_text_stays_after_the_dashes() {
    let plain = args("t", "b", None);
    assert!(!plain.iter().any(|a| a == "-A" || a.starts_with("default=")));
    assert_eq!(plain[plain.len() - 3..], ["--", "t", "b"]);
    let act = args("-x", "--help", Some("open"));
    let at = act.iter().position(|a| a == "-A").expect("-A");
    assert_eq!(act[at + 1], "default=open");
    let dashes = act.iter().position(|a| a == "--").unwrap();
    assert!(at < dashes, "the flag comes before the text");
    assert_eq!(act[dashes + 1..], ["-x", "--help"]);
  }

  #[test]
  fn only_the_exact_name_default_is_a_click() {
    assert!(picked("default\n"));
    assert!(picked("default"));
    for no in ["", "\n", "defaults\n", "Default\n", " default\n", "default\nx", "x default\n", "1\n"] {
      assert!(!picked(no), "{no:?}");
    }
  }

  #[test]
  fn a_refused_dash_a_resends_once_and_sticks() {
    let flag = AtomicBool::new(false);
    let quick = Duration::from_millis(50);
    // a click, a dismissal and a kill are not refusals
    assert!(!resend(Some(0), quick, &flag));
    assert!(!resend(None, quick, &flag));
    assert!(!resend(Some(1), REFUSE_WITHIN, &flag), "one that waited was not turned away");
    assert!(!flag.load(Ordering::Relaxed));
    assert!(resend(Some(1), quick, &flag), "the popup is sent again the old way");
    assert!(flag.load(Ordering::Relaxed), "and -A is not tried again");
  }

  #[test]
  fn the_ninth_waiter_evicts_the_oldest() {
    let mut w = Waiters::new();
    for i in 0..WAITERS as u64 {
      assert_eq!(w.push(i, i), None);
    }
    assert_eq!(w.push(100, 100), Some(0));
    assert_eq!(w.push(101, 101), Some(1));
    assert_eq!(w.take(5), Some(5));
    assert_eq!(w.take(5), None, "a taken one is gone");
    assert_eq!(w.take(0), None, "an evicted one is gone");
    assert_eq!(w.drain().len(), WAITERS - 1);
    assert_eq!(w.drain().len(), 0);
  }
}
