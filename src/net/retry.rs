// a fetch that fails because we're offline or a server is down is tried again with backoff, not given
// up on until a restart. every status line lands in the chat on screen, so an outage says it once
// (and again when it's over), not once per channel per provider. one failed try that the very next one
// fixes (a dropped connection, a busy second) says nothing: only a failure that lasts is news

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::sleep;

use super::{Out, secs};
use crate::util::time::now_ms;

// at most one "can't load" line per this long, across every retrying fetch
const QUIET_MS: i64 = 30_000;
static LAST_SAID: AtomicI64 = AtomicI64::new(0);

// which twitch tabs are open, as the net side sees it: a retry for a tab that closed stops, and one for
// a tab that was closed and opened again hands over to the newer ask
#[derive(Clone, Default)]
pub struct Open(Arc<Mutex<Tabs>>);

#[derive(Default)]
struct Tabs {
  // counts every opening ever, so a reopened tab never looks like the one it replaced
  born: u64,
  open: HashMap<Box<str>, u64>,
}

impl Open {
  fn tabs(&self) -> std::sync::MutexGuard<'_, Tabs> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }

  pub fn join(&self, ch: &str) -> Watch {
    let mut t = self.tabs();
    t.born += 1;
    let born = t.born;
    t.open.insert(ch.into(), born);
    Watch { open: self.clone(), ch: ch.into(), born }
  }

  pub fn part(&self, ch: &str) {
    self.tabs().open.remove(ch);
  }

  // the tab as it's open right now (None = not open)
  pub fn watch(&self, ch: &str) -> Option<Watch> {
    let born = *self.tabs().open.get(ch)?;
    Some(Watch { open: self.clone(), ch: ch.into(), born })
  }
}

#[derive(Clone)]
pub struct Watch {
  open: Open,
  ch: Box<str>,
  born: u64,
}

impl Watch {
  pub fn alive(&self) -> bool {
    self.open.tabs().open.get(&self.ch) == Some(&self.born)
  }
}

// the wait after the `attempt`th failure: the backoff, or longer when a server said "slow down" (429 + Retry-After)
fn polite(attempt: u32) -> Duration {
  super::backoff(attempt).max(super::http::cool_left())
}

// `f` until it gives Ok, waiting longer after each failure (`backoff`), for as long as `alive`. `what` is
// the plain name of the thing ("7tv emotes"); the technical reason goes to stderr. None = gave up
pub async fn until<T, Fut>(out: &Out, what: &str, alive: impl Fn() -> bool, f: impl FnMut() -> Fut) -> Option<T>
where
  Fut: Future<Output = Result<T, String>>,
{
  until_with(out, &LAST_SAID, what, u32::MAX, alive, polite, || async {}, f).await
}

// the same, with a stand-in: `stand_in` runs once, when the first try fails, before the wait. it is where
// a kept copy of the thing is put on screen while its source is asked again
pub async fn until_or<T, Fut, S>(
  out: &Out,
  what: &str,
  alive: impl Fn() -> bool,
  stand_in: impl FnOnce() -> S,
  f: impl FnMut() -> Fut,
) -> Option<T>
where
  Fut: Future<Output = Result<T, String>>,
  S: Future<Output = ()>,
{
  until_with(out, &LAST_SAID, what, u32::MAX, alive, polite, stand_in, f).await
}

// the same, but gives up (and says so) after `max` failures
pub async fn until_n<T, Fut>(
  out: &Out,
  what: &str,
  max: u32,
  alive: impl Fn() -> bool,
  f: impl FnMut() -> Fut,
) -> Option<T>
where
  Fut: Future<Output = Result<T, String>>,
{
  until_with(out, &LAST_SAID, what, max, alive, polite, || async {}, f).await
}

// heatsync serves the same partial answer for about two minutes: asking sooner than this gets it back
const HELD_WAIT: Duration = Duration::from_secs(30);

fn held_wait(held: bool, attempt: u32) -> Duration {
  polite(attempt).max(if held { HELD_WAIT } else { Duration::ZERO })
}

// the same, for a read that can come back partial: when `held` is set after a try (heatsync answered but a
// provider was not answering it), the wait before the next is at least HELD_WAIT. a plain failure is as before
pub async fn until_held<T, Fut>(
  out: &Out,
  what: &str,
  alive: impl Fn() -> bool,
  held: &AtomicBool,
  f: impl FnMut() -> Fut,
) -> Option<T>
where
  Fut: Future<Output = Result<T, String>>,
{
  until_with(out, &LAST_SAID, what, u32::MAX, alive, |n| held_wait(held.load(Ordering::Relaxed), n), || async {}, f)
    .await
}

// how often a rationed endpoint may be called: `burst` calls at once, then one every `every`. each caller takes
// the next free turn and waits for it, so a crowd of tabs asks in a line instead of together
pub struct Pace {
  every: Duration,
  burst: u32,
  // when the line is next empty
  free: Mutex<Option<std::time::Instant>>,
}

impl Pace {
  pub const fn new(burst: u32, every: Duration) -> Pace {
    Pace { every, burst, free: Mutex::new(None) }
  }

  // how long a call made at `now` waits for its turn (and takes that turn)
  fn take(&self, now: std::time::Instant) -> Duration {
    let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
    let next = free.map_or(now, |f| f.max(now)) + self.every;
    *free = Some(next);
    (next - now).saturating_sub(self.every * self.burst)
  }

  pub async fn turn(&self) {
    sleep(self.take(std::time::Instant::now())).await;
  }
}

// a failure that will come back the same: the server said no (4xx, but not "slow down" or "timed out"), a
// redirect the client's policy refused to follow (a 3xx it was left holding: asking again is bounced the same
// way), or what it sent is past our size cap. fetch errors read "http <code>" / "too large" (net/http.rs)
fn permanent(e: &str) -> bool {
  e == "too large"
    || e
      .strip_prefix("http ")
      .and_then(|c| c.parse::<u16>().ok())
      .is_some_and(|c| (300..500).contains(&c) && !matches!(c, 408 | 425 | 429))
}

// what a failing read says on stderr: its reason once per streak of failures (and again if the reason changes),
// then one line when the streak ends in an answer. not a line per retry of an outage that keeps saying the same
#[derive(Default)]
struct Streak {
  why: String,
  tries: u32,
}

impl Streak {
  fn failed(&mut self, e: &str) -> Option<String> {
    self.tries += 1;
    (e != self.why).then(|| {
      self.why = e.to_owned();
      e.to_owned()
    })
  }

  fn recovered(&mut self) -> Option<String> {
    let line = (self.tries > 0).then(|| format!("answered after {} failed", self.tries));
    *self = Streak::default();
    line
  }
}

#[allow(clippy::too_many_arguments)]
async fn until_with<T, Fut, S>(
  out: &Out,
  last_said: &AtomicI64,
  what: &str,
  max: u32,
  alive: impl Fn() -> bool,
  wait_for: impl Fn(u32) -> Duration,
  stand_in: impl FnOnce() -> S,
  mut f: impl FnMut() -> Fut,
) -> Option<T>
where
  Fut: Future<Output = Result<T, String>>,
  S: Future<Output = ()>,
{
  let mut tries = 0u32;
  let mut told = false;
  let mut log = Streak::default();
  let mut stand_in = Some(stand_in);
  while alive() {
    match f().await {
      Ok(v) => {
        if let Some(line) = log.recovered() {
          eprintln!("{what}: {line}");
        }
        if told {
          out.status(crate::i18n::f("net2.retry.loaded", &[("what", what)]));
        }
        return Some(v);
      }
      Err(e) => {
        tries += 1;
        if let Some(line) = log.failed(&e) {
          eprintln!("{what}: {line}");
        }
        // a source that said no for good leaves its stand-in up too
        if let Some(s) = stand_in.take() {
          s().await;
        }
        // asking again can't change a "no" or a body that is too big: stop instead of every minute forever
        if tries >= max || permanent(&e) {
          eprintln!("{what}: gave up after {tries} {}", if tries == 1 { "try" } else { "tries" });
          out.status(crate::i18n::f("net2.retry.gave_up", &[("what", what)]));
          return None;
        }
        let wait = wait_for(tries);
        let (now, last) = (now_ms(), last_said.load(Ordering::Relaxed));
        // the first failure waits and tries again unannounced; the second one is a lasting problem
        if tries == 2
          && now - last >= QUIET_MS
          && last_said.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
        {
          out.status(crate::i18n::f("net2.retry.again", &[("what", what), ("secs", &secs(wait).to_string())]));
          told = true;
        }
        sleep(wait).await;
      }
    }
  }
  None
}

// how long until a thing is read again: `period` give or take a fifth, different for every `salt` (room + provider), so
// a window of many tabs never reads in step. a read that failed comes back in a quarter of that (10 minutes at most)
pub fn spaced(salt: &str, ok: bool, period: Duration) -> Duration {
  use std::hash::{DefaultHasher, Hash, Hasher};
  let mut h = DefaultHasher::new();
  salt.hash(&mut h);
  (now_ms() / 60_000).hash(&mut h);
  let spread = 0.8 + 0.4 * (h.finish() % 10_000) as f64 / 10_000.0;
  let base = if ok { period } else { (period / 4).min(Duration::from_secs(600)) };
  base.mul_f64(spread)
}

// a room's bttv, ffz or kick and youtube sets: every five minutes
pub fn reread(salt: &str, ok: bool) -> Duration {
  spaced(salt, ok, Duration::from_secs(300))
}

// a thing read again for as long as `alive` says so, and nothing else: no line in the chat (the copy on screen is the
// last good one and the next try is already queued). `tick` takes what the last read kept and gives it back with
// whether the read worked; `wait` says how long to leave it after a good or a bad read. a `wake` cuts the wait short:
// a push that says this very thing changed is read at once (the clock stays as the fallback for a push that never came)
pub async fn every<S, Fut>(
  alive: impl Fn() -> bool,
  wait: impl Fn(bool) -> Duration,
  wake: Option<Arc<Notify>>,
  mut state: S,
  mut tick: impl FnMut(S) -> Fut,
) where
  Fut: Future<Output = (S, bool)>,
{
  let mut ok = true;
  loop {
    match &wake {
      Some(n) => tokio::select! {
        () = sleep(wait(ok)) => {}
        () = n.notified() => {}
      },
      None => sleep(wait(ok)).await,
    }
    if !alive() {
      return;
    }
    (state, ok) = tick(state).await;
  }
}

// the rooms' read-again loops, by name, so a frame can reach the one it is about. a nudge that lands while a read is
// under way is kept for the next wait
static WAKES: Mutex<BTreeMap<String, Arc<Notify>>> = Mutex::new(BTreeMap::new());

pub fn wake_of(key: &str) -> Arc<Notify> {
  WAKES.lock().unwrap_or_else(PoisonError::into_inner).entry(key.to_owned()).or_default().clone()
}

// the loop under this name, if one is running, reads now. nothing else is touched
pub fn nudge(key: &str) {
  if let Some(n) = WAKES.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
    n.notify_one();
  }
}

// the name a room's read-again loop goes by: a twitch room's bttv or ffz set is its own loop; a kick or youtube room's
// sets come as one copy from heatsync, so any of them names that one loop. 7tv is live over its own socket and twitch's
// own sets are not read here, so a frame about those names nothing
pub fn room_key(platform: &str, channel: &str, provider: &str) -> Option<String> {
  if !crate::model::ident::slug(channel, 64) {
    return None;
  }
  let ch = channel.to_ascii_lowercase();
  match (platform, provider) {
    ("twitch", "bttv" | "ffz") => Some(format!("twitch:{ch}:{provider}")),
    ("kick" | "youtube", _) => Some(format!("{platform}:{ch}")),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::NetEvent;

  // the next read of a room's sets is 4 to 6 minutes off (60 to 90 seconds after a failed one) and differs by room
  #[test]
  fn a_room_is_read_again_in_about_five_minutes_and_not_in_step_with_another() {
    for salt in ["xqc:bttv", "xqc:ffz", "forsen:bttv"] {
      let ok = reread(salt, true);
      assert!((Duration::from_secs(240)..Duration::from_secs(360)).contains(&ok), "{salt} {ok:?}");
      let bad = reread(salt, false);
      assert!((Duration::from_secs(60)..Duration::from_secs(90)).contains(&bad), "{salt} {bad:?}");
    }
    assert!(
      spaced("a", false, Duration::from_secs(86_400)) <= Duration::from_secs(720),
      "a day's read retries within 12 minutes"
    );
    let gaps: std::collections::HashSet<_> = (0..40).map(|i| reread(&format!("room{i}:bttv"), true)).collect();
    assert!(gaps.len() > 20, "forty rooms, {} different waits", gaps.len());
  }

  // the loop reads again while the tab is open, hands each read what the last one kept, and ends with the tab
  #[tokio::test]
  async fn a_tab_is_read_again_until_it_closes_and_a_failed_read_keeps_what_it_had() {
    let open = Open::default();
    let tab = open.join("xqc");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (log, shut, calls) = (seen.clone(), open.clone(), std::sync::Arc::new(AtomicI64::new(0)));
    every(
      || tab.alive(),
      |_| Duration::from_millis(1),
      None,
      0u32,
      move |n| {
        let (log, shut) = (log.clone(), shut.clone());
        let call = calls.fetch_add(1, Ordering::Relaxed) + 1;
        async move {
          log.lock().unwrap().push(n);
          // the third read fails and hands back what it was given; the sixth shuts the tab
          match call {
            3 => (n, false),
            6 => {
              shut.part("xqc");
              (n + 1, true)
            }
            _ => (n + 1, true),
          }
        }
      },
    )
    .await;
    assert_eq!(
      *seen.lock().unwrap(),
      [0, 1, 2, 2, 3, 4],
      "a failed read keeps the state; the loop ends when the tab shuts"
    );
  }

  // a push that names a room's set reads that set now, whatever the clock says: one loop wakes, the others sleep on
  #[tokio::test]
  async fn a_push_about_one_set_reads_only_that_set_at_once() {
    use tokio::time::timeout;
    let (bttv, ffz) = (room_key("twitch", "Nudgey", "bttv").unwrap(), room_key("twitch", "nudgey", "ffz").unwrap());
    assert_eq!(bttv, "twitch:nudgey:bttv", "either case is one room");
    let mut loops = Vec::new();
    for key in [&bttv, &ffz] {
      let n = Arc::new(AtomicI64::new(0));
      let (n2, wake) = (n.clone(), wake_of(key));
      tokio::spawn(every(
        || true,
        |_| Duration::from_secs(3600),
        Some(wake),
        0u32,
        move |s| {
          n2.fetch_add(1, Ordering::Relaxed);
          async move { (s + 1, true) }
        },
      ));
      loops.push(n);
    }
    sleep(Duration::from_millis(50)).await;
    assert_eq!(loops.iter().map(|n| n.load(Ordering::Relaxed)).sum::<i64>(), 0, "an hour is a long wait");
    nudge(&bttv);
    timeout(Duration::from_secs(5), async {
      while loops[0].load(Ordering::Relaxed) == 0 {
        sleep(Duration::from_millis(5)).await
      }
    })
    .await
    .expect("the named set is read now");
    sleep(Duration::from_millis(50)).await;
    assert_eq!((loops[0].load(Ordering::Relaxed), loops[1].load(Ordering::Relaxed)), (1, 0), "only that one");
    nudge("twitch:nobody:bttv");
  }

  // the names a frame can wake: twitch's bttv and ffz sets one by one, a kick or youtube room's copy as one; 7tv and
  // twitch's own sets, an unknown platform and a name that is not a room wake nothing
  #[test]
  fn a_frame_names_a_set_this_app_reads_or_nothing() {
    assert_eq!(room_key("twitch", "XQC", "ffz").as_deref(), Some("twitch:xqc:ffz"));
    assert_eq!(room_key("kick", "Trainwreckstv", "7tv").as_deref(), Some("kick:trainwreckstv"));
    assert_eq!(room_key("youtube", "UCabc_d", "bttv").as_deref(), Some("youtube:ucabc_d"));
    for (p, c, v) in [
      ("twitch", "xqc", "7tv"),
      ("twitch", "xqc", "twitch"),
      ("twitch", "xqc", ""),
      ("mixer", "xqc", "bttv"),
      ("twitch", "", "bttv"),
      ("twitch", "x qc/../", "bttv"),
    ] {
      assert_eq!(room_key(p, c, v), None, "{p} {c} {v}");
    }
  }

  // an outage that says the same thing on every try is one line on stderr, a changed reason is another, and
  // the answer coming back is one more. a read that never failed says nothing
  #[test]
  fn a_failing_streak_logs_its_reason_once_and_its_end_once() {
    let mut s = Streak::default();
    let held = "a provider was not answering heatsync";
    let lines: Vec<_> = (0..6).filter_map(|_| s.failed(held)).collect();
    assert_eq!(lines, [held], "six tries, one line");
    assert_eq!(s.failed("http 503").as_deref(), Some("http 503"));
    assert_eq!(s.recovered().as_deref(), Some("answered after 7 failed"));
    assert_eq!(s.recovered(), None, "a streak ends once");
    assert_eq!(s.failed(held).as_deref(), Some(held), "the next streak speaks again");
  }

  // heatsync serves the same partial answer for about two minutes: a held read is not asked again sooner
  #[test]
  fn a_held_read_waits_at_least_half_a_minute_between_asks() {
    assert!((1..=8).all(|n| held_wait(true, n) >= HELD_WAIT));
    assert!(held_wait(false, 1) < Duration::from_secs(5));
  }

  fn said(rx: &std::sync::mpsc::Receiver<NetEvent>) -> Vec<String> {
    rx.try_iter().filter_map(|e| if let NetEvent::Status(s) = e { Some(s) } else { None }).collect()
  }

  #[tokio::test]
  async fn a_failing_fetch_is_tried_again_until_it_works_and_says_so_once() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let calls = std::cell::Cell::new(0);
    let quiet = AtomicI64::new(0);
    let got = until_with(
      &out,
      &quiet,
      "7tv emotes",
      u32::MAX,
      || true,
      |_| Duration::from_millis(1),
      || async {},
      || {
        calls.set(calls.get() + 1);
        let n = calls.get();
        async move { if n < 4 { Err("http 503".into()) } else { Ok(n) } }
      },
    )
    .await;
    assert_eq!(got, Some(4), "three failures, then it lands");
    let said = said(&rx);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("can't load 7tv emotes, trying again in "), "{}", said[0]);
    assert_eq!(said[1], "7tv emotes loaded");
  }

  // one dropped try that the next one fixes is not worth a line in the chat, on either end
  #[tokio::test]
  async fn one_failed_try_that_the_retry_fixes_says_nothing() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let calls = std::cell::Cell::new(0);
    let quiet = AtomicI64::new(0);
    let got = until_with(
      &out,
      &quiet,
      "xqc's kick emotes",
      u32::MAX,
      || true,
      |_| Duration::from_millis(1),
      || async {},
      || {
        calls.set(calls.get() + 1);
        let n = calls.get();
        async move { if n < 2 { Err("error sending request".into()) } else { Ok(n) } }
      },
    )
    .await;
    assert_eq!(got, Some(2));
    assert!(said(&rx).is_empty(), "no \"can't load\", no \"loaded\"");
  }

  #[tokio::test]
  async fn an_outage_is_one_line_not_one_per_fetch() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let quiet = AtomicI64::new(0);
    for what in ["a", "b", "c"] {
      let tries = std::cell::Cell::new(0);
      until_with(
        &out,
        &quiet,
        what,
        u32::MAX,
        || true,
        |_| Duration::from_millis(1),
        || async {},
        || {
          tries.set(tries.get() + 1);
          let n = tries.get();
          async move { if n < 3 { Err("down".into()) } else { Ok(()) } }
        },
      )
      .await;
    }
    let said = said(&rx);
    assert_eq!(said.iter().filter(|s| s.starts_with("can't load")).count(), 1, "{said:?}");
    assert_eq!(said.iter().filter(|s| s.ends_with("loaded")).count(), 1, "only the one that was told: {said:?}");
  }

  #[tokio::test]
  async fn a_bounded_fetch_gives_up_and_says_so() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let calls = std::cell::Cell::new(0);
    let quiet = AtomicI64::new(0);
    let got: Option<()> = until_with(
      &out,
      &quiet,
      "kick history",
      3,
      || true,
      |_| Duration::from_millis(1),
      || async {},
      || {
        calls.set(calls.get() + 1);
        async { Err("http 500".into()) }
      },
    )
    .await;
    assert_eq!(got, None);
    assert_eq!(calls.get(), 3);
    assert_eq!(said(&rx).last().map(String::as_str), Some("couldn't load kick history"));
  }

  // a "no" or a body too big is the same next time: one try, a plain line, no minute-by-minute re-download
  #[tokio::test]
  async fn a_permanent_failure_is_not_retried_but_a_busy_server_is() {
    assert!(permanent("http 403") && permanent("http 410") && permanent("too large"));
    assert!(permanent("http 301") && permanent("http 302") && permanent("http 308"), "a refused redirect");
    assert!(!permanent("http 429") && !permanent("http 408") && !permanent("http 503") && !permanent("down"));
    for (err, calls) in [("http 403", 1), ("http 302", 1), ("too large", 1), ("http 503", 3)] {
      let (tx, rx) = std::sync::mpsc::channel();
      let out = Out::Pipe(tx);
      let n = std::cell::Cell::new(0);
      let quiet = AtomicI64::new(0);
      let got: Option<()> = until_with(
        &out,
        &quiet,
        "x",
        3,
        || true,
        |_| Duration::from_millis(1),
        || async {},
        || {
          n.set(n.get() + 1);
          async move { Err(err.into()) }
        },
      )
      .await;
      assert_eq!((got, n.get()), (None, calls), "{err}");
      assert_eq!(said(&rx).last().map(String::as_str), Some("couldn't load x"), "{err}");
    }
    // forever-retrying fetches stop on a permanent one as well
    let (tx, _rx) = std::sync::mpsc::channel();
    let n = std::cell::Cell::new(0);
    let quiet = AtomicI64::new(0);
    let got: Option<()> = until_with(
      &Out::Pipe(tx),
      &quiet,
      "y",
      u32::MAX,
      || true,
      |_| Duration::from_millis(1),
      || async {},
      || {
        n.set(n.get() + 1);
        async { Err("http 404".into()) }
      },
    )
    .await;
    assert_eq!((got, n.get()), (None, 1));
  }

  // a source that is down: its kept copy goes up once, at the first failure, and the source's own answer
  // still arrives after it. a source that answers first try never reads the copy
  #[tokio::test]
  async fn a_stand_in_goes_up_once_when_the_first_try_fails_and_the_answer_still_comes() {
    let (tx, _rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let log = std::cell::RefCell::new(Vec::new());
    let quiet = AtomicI64::new(0);
    let n = std::cell::Cell::new(0);
    let got = until_with(
      &out,
      &quiet,
      "x",
      u32::MAX,
      || true,
      |_| Duration::from_millis(1),
      || async { log.borrow_mut().push("copy") },
      || {
        n.set(n.get() + 1);
        let i = n.get();
        log.borrow_mut().push(if i < 3 { "down" } else { "answer" });
        async move { if i < 3 { Err("http 503".to_string()) } else { Ok(i) } }
      },
    )
    .await;
    assert_eq!(got, Some(3));
    assert_eq!(*log.borrow(), ["down", "copy", "down", "answer"], "once, after the first failure, before the wait");

    log.borrow_mut().clear();
    let got = until_with(
      &out,
      &quiet,
      "x",
      u32::MAX,
      || true,
      |_| Duration::from_millis(1),
      || async { log.borrow_mut().push("copy") },
      || async { Ok(1) },
    )
    .await;
    assert_eq!((got, log.borrow().len()), (Some(1), 0), "an answer on the first try reads no copy");

    // a source that says no for good (it is not asked again) leaves the copy up
    let got: Option<()> = until_with(
      &out,
      &quiet,
      "x",
      u32::MAX,
      || true,
      |_| Duration::from_millis(1),
      || async { log.borrow_mut().push("copy") },
      || async { Err("http 403".to_string()) },
    )
    .await;
    assert_eq!((got, &**log.borrow()), (None, &["copy"][..]));
  }

  #[test]
  fn a_pace_lets_a_burst_through_then_one_per_turn() {
    let p = Pace::new(3, Duration::from_secs(6));
    let t = std::time::Instant::now();
    let waits: Vec<u64> = (0..6).map(|_| p.take(t).as_secs()).collect();
    assert_eq!(waits, [0, 0, 0, 6, 12, 18], "three at once, then the line");
    // the line empties by itself with time
    assert_eq!(p.take(t + Duration::from_secs(600)).as_secs(), 0);
  }

  #[tokio::test]
  async fn a_closed_tab_stops_its_retries() {
    let (tx, _rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let open = Open::default();
    let w = open.join("x_q");
    let calls = std::cell::Cell::new(0);
    let quiet = AtomicI64::new(0);
    let got: Option<()> = until_with(
      &out,
      &quiet,
      "x_q's emotes",
      u32::MAX,
      || w.alive(),
      |_| Duration::from_millis(1),
      || async {},
      || {
        calls.set(calls.get() + 1);
        if calls.get() == 2 {
          open.part("x_q");
        }
        async { Err("down".into()) }
      },
    )
    .await;
    assert_eq!(got, None);
    assert_eq!(calls.get(), 2, "no third try for a tab that's gone");
  }

  #[test]
  fn reopening_a_tab_hands_over_to_the_newer_ask() {
    let open = Open::default();
    let old = open.join("x_q");
    assert!(old.alive());
    open.part("x_q");
    let new = open.join("x_q");
    assert!(!old.alive(), "the first ask is over once the tab was closed and opened again");
    assert!(new.alive());
    assert!(open.watch("nobody").is_none());
    assert!(open.watch("x_q").is_some_and(|w| w.alive()));
  }
}
