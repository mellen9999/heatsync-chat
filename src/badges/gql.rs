// the one door to twitch's public web gql (gql.twitch.tv), the only twitch host the app asks on twitch's
// own web client id. twitch can change a query, rotate that id or put an integrity check in front of it
// at any time, so nothing here trusts it: every answer is checked, and a run of bad ones shuts the door
// for a while (5 min, then 10, 20, 40, 60 at most; one probe each time) instead of asking over and over.
// the features behind it (badges, name colors + pictures, the prediction banner, /status, shared-chat
// names) pause; chat, sending, emotes and everything on heatsync's own server keep working
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use crate::i18n::t;
use crate::net::{Out, http};
use crate::util::time::now_ms;

// twitch's own public web client id; anonymous reads only
pub(crate) const CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";
pub(crate) const URL: &str = "https://gql.twitch.tv/gql";

// bad answers in a row before the door shuts
const TRIP_AT: u32 = 3;
// timeouts in a row before it shuts. a bad answer is twitch's doing; a timeout is as likely a slow line, a
// sleeping laptop or a busy router as twitch, so it takes twice the evidence, and any answer at all (good or
// bad) breaks the run: only a twitch that keeps going quiet while the net is otherwise fine shuts the door
const SLOW_AT: u32 = 6;
const FIRST_PAUSE_MS: i64 = 300_000;
const LAST_PAUSE_MS: i64 = 3_600_000;

#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
  // the door is shut: nothing was asked
  Paused,
  // twitch answered with a status that is not a 2xx (401/403 = id or integrity, 5xx = down)
  Status(u16),
  // a 200 whose body says `errors` (what the site's assertNoGraphQLErrors catches)
  Errors,
  // the same, and twitch named its integrity check
  Integrity,
  // not json, past the size cap, or no `data`: the shape we read is gone
  Shape,
  // no answer in time
  Slow,
  // could not connect: offline, not twitch's doing
  Net,
}

impl std::fmt::Display for Fail {
  // the reason for stderr and the retry loop. never "http N": that reads as a no for good to the retry loop,
  // and a door that reopens should be asked again
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Paused => f.write_str("twitch's public lookups are paused"),
      Self::Status(c) => write!(f, "gql status {c}"),
      Self::Errors => f.write_str("gql errors"),
      Self::Integrity => f.write_str("gql integrity check"),
      Self::Shape => f.write_str("gql answer changed shape"),
      Self::Slow => f.write_str("gql too slow"),
      Self::Net => f.write_str("gql unreachable"),
    }
  }
}

#[derive(Default)]
struct State {
  fails: u32,
  slow: u32,
  // times the door has shut since the last good answer (0 = open)
  trips: u32,
  until: i64,
  probing: bool,
  said: bool,
}

pub struct Breaker(Mutex<State>);

fn pause(trips: u32) -> i64 {
  (FIRST_PAUSE_MS << trips.saturating_sub(1).min(4)).min(LAST_PAUSE_MS)
}

impl Breaker {
  pub const fn new() -> Self {
    Self(Mutex::new(State { fails: 0, slow: 0, trips: 0, until: 0, probing: false, said: false }))
  }

  fn s(&self) -> std::sync::MutexGuard<'_, State> {
    self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
  }

  // may a request go out? a shut door lets one probe through once its pause is over
  #[cfg(test)]
  fn permit(&self, now: i64) -> bool {
    self.enter(now).is_some()
  }

  // None = no. Some(true) = this request is the probe: it owes the door an answer or a `unclear`
  fn enter(&self, now: i64) -> Option<bool> {
    let mut s = self.s();
    if s.trips == 0 {
      return Some(false);
    }
    if now < s.until || s.probing {
      return None;
    }
    s.probing = true;
    Some(true)
  }

  fn good(&self) {
    let mut s = self.s();
    (s.fails, s.slow, s.trips, s.until, s.probing) = (0, 0, 0, 0, false);
  }

  // no answer in time. a probe that timed out asks again later (the door stays shut, no longer pause); an
  // open door counts it toward SLOW_AT
  fn slow(&self, now: i64) {
    let mut s = self.s();
    if s.trips > 0 {
      s.probing = false;
      return;
    }
    s.slow += 1;
    if s.slow >= SLOW_AT {
      (s.slow, s.trips, s.until) = (0, 1, now + pause(1));
    }
  }

  // a bad answer. the probe failing shuts the door for longer; a straggler sent before it shut changes nothing
  fn bad(&self, now: i64) {
    let mut s = self.s();
    s.slow = 0;
    if s.trips > 0 {
      if s.probing {
        s.probing = false;
        s.trips += 1;
        s.until = now + pause(s.trips);
      }
      return;
    }
    s.fails += 1;
    if s.fails >= TRIP_AT {
      s.trips = 1;
      s.until = now + pause(1);
    }
  }

  // the answer said nothing about twitch (offline): a probe that met no server tries again
  fn unclear(&self) {
    self.s().probing = false;
  }

  #[cfg(test)]
  fn shut(&self) -> bool {
    self.s().trips > 0
  }

  // true once per run of the app, the first time the door is found shut: that is the one notice
  fn claim_notice(&self) -> bool {
    let mut s = self.s();
    let first = s.trips > 0 && !s.said;
    s.said |= first;
    first
  }
}

impl Default for Breaker {
  fn default() -> Self {
    Self::new()
  }
}

static DOOR: Breaker = Breaker::new();

// one ask. the whole answer body on success; `out` hears the one plain notice if this ask shut the door
pub async fn ask(
  http: &reqwest::Client,
  body: String,
  timeout: Duration,
  max: usize,
  out: &Out,
) -> Result<Value, Fail> {
  ask_via(&DOOR, URL, http, body, timeout, max, out).await
}

async fn ask_via(
  door: &Breaker,
  url: &str,
  http: &reqwest::Client,
  body: String,
  timeout: Duration,
  max: usize,
  out: &Out,
) -> Result<Value, Fail> {
  let res = ask_at(door, url, http, body, timeout, max).await;
  if res.is_err() && door.claim_notice() {
    out.status(t("net2.gql.paused"));
  }
  res
}

async fn ask_at(
  door: &Breaker,
  url: &str,
  http: &reqwest::Client,
  body: String,
  timeout: Duration,
  max: usize,
) -> Result<Value, Fail> {
  let Some(probe) = door.enter(now_ms()) else { return Err(Fail::Paused) };
  // this ask may be the one probe; if the caller drops it mid-flight (a closed tab, a timeout around it) the
  // door must not wait for an answer that will never come
  let mut owed = Owed(probe.then_some(door));
  let res = once(http, url, body, timeout, max).await;
  owed.0 = None;
  match &res {
    Ok(_) => door.good(),
    Err(Fail::Net) => door.unclear(),
    Err(Fail::Slow) => {
      eprintln!("twitch gql: {}", Fail::Slow);
      door.slow(now_ms());
    }
    Err(e) => {
      eprintln!("twitch gql: {e}");
      door.bad(now_ms());
    }
  }
  res
}

// the probe's promise to the door, kept by dropping it disarmed; dropped armed (the future was cancelled), the
// door lets the next ask probe
struct Owed<'a>(Option<&'a Breaker>);

impl Drop for Owed<'_> {
  fn drop(&mut self) {
    if let Some(d) = self.0 {
      d.unclear();
    }
  }
}

async fn once(http: &reqwest::Client, url: &str, body: String, timeout: Duration, max: usize) -> Result<Value, Fail> {
  let r = http
    .post(url)
    .header("Client-Id", CLIENT_ID)
    .timeout(timeout)
    .body(body)
    .send()
    .await
    .map_err(|e| if e.is_timeout() { Fail::Slow } else { Fail::Net })?;
  let status = r.status();
  if !status.is_success() {
    return Err(Fail::Status(status.as_u16()));
  }
  let bytes = http::read(r, max).await.map_err(|e| if e == "too large" { Fail::Shape } else { Fail::Slow })?;
  check(&serde_json::from_slice(&bytes).map_err(|_| Fail::Shape)?)
}

// a 200 that is still a no: graphql reports its failures in `errors` (the site's assertNoGraphQLErrors reads
// the same field), and a body with no `data` is not the shape any reader here knows
fn check(v: &Value) -> Result<Value, Fail> {
  if let Some(e) = v.get("errors").filter(|e| !e.is_null()) {
    let integrity = e.to_string().to_ascii_lowercase().contains("integrity");
    return Err(if integrity { Fail::Integrity } else { Fail::Errors });
  }
  v.get("data").filter(|d| !d.is_null()).map(|_| v.clone()).ok_or(Fail::Shape)
}

#[cfg(test)]
mod tests {
  use std::sync::Arc;
  use std::sync::atomic::{AtomicUsize, Ordering};

  use serde_json::json;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};

  use super::*;

  const WAIT: Duration = Duration::from_millis(400);

  // a local stand-in for twitch: answers every request with `reply` (None = never answers) and counts them
  async fn twitch(reply: Option<(u16, String)>) -> (String, Arc<AtomicUsize>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/gql", l.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let n = hits.clone();
    tokio::spawn(async move {
      loop {
        let Ok((mut s, _)) = l.accept().await else { return };
        n.fetch_add(1, Ordering::SeqCst);
        let reply = reply.clone();
        tokio::spawn(async move {
          let mut buf = [0u8; 2048];
          let _ = s.read(&mut buf).await;
          let Some((code, body)) = reply else {
            tokio::time::sleep(Duration::from_secs(30)).await;
            return;
          };
          let head = format!(
            "HTTP/1.1 {code} x\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
          );
          let _ = s.write_all(head.as_bytes()).await;
          let _ = s.write_all(body.as_bytes()).await;
        });
      }
    });
    (url, hits)
  }

  fn client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::new()
  }

  async fn go(door: &Breaker, url: &str) -> Result<Value, Fail> {
    ask_at(door, url, &client(), "{}".into(), WAIT, 1 << 16).await
  }

  // the screen's side of it: a run of 403s and errors-on-a-200 puts ONE plain line in the chat, however many
  // asks follow, and nothing else is said
  #[tokio::test]
  async fn the_chat_hears_one_plain_line_however_many_lookups_fail() {
    let (url, hits) = twitch(Some((200, json!({"errors": [{"message": "PersistedQueryNotFound"}]}).to_string()))).await;
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let (door, http) = (Breaker::new(), client());
    for _ in 0..40 {
      let _ = ask_via(&door, &url, &http, "{}".into(), WAIT, 1 << 16, &out).await;
    }
    let said: Vec<String> =
      rx.try_iter().filter_map(|e| if let crate::net::NetEvent::Status(s) = e { Some(s) } else { None }).collect();
    assert_eq!(said, [t("net2.gql.paused")], "{said:?}");
    assert_eq!(hits.load(Ordering::SeqCst), TRIP_AT as usize, "and no retry storm: 3 asks, then none");
  }

  fn ok() -> Option<(u16, String)> {
    Some((200, json!({"data": {"badges": []}}).to_string()))
  }

  #[tokio::test]
  async fn a_good_answer_comes_back_whole() {
    let (url, _) = twitch(ok()).await;
    let v = go(&Breaker::new(), &url).await.unwrap();
    assert_eq!(v.pointer("/data/badges"), Some(&json!([])));
  }

  // 401/403 (twitch rotated the id or wants an integrity token), 5xx, a graphql `errors` on a 200 (twitch changed a
  // query), a named integrity check, an answer with no data (the shape moved), junk, and a tarpit
  #[tokio::test]
  async fn every_way_twitch_says_no_is_a_named_failure_not_a_panic_or_an_empty_answer() {
    let cases: [(Option<(u16, String)>, Fail); 8] = [
      (Some((401, "{}".into())), Fail::Status(401)),
      (Some((403, json!({"error": "Forbidden"}).to_string())), Fail::Status(403)),
      (Some((503, String::new())), Fail::Status(503)),
      (Some((200, json!({"errors": [{"message": "service error"}], "data": null}).to_string())), Fail::Errors),
      (Some((200, json!({"errors": [{"message": "failed integrity check"}]}).to_string())), Fail::Integrity),
      (Some((200, json!({"data": null}).to_string())), Fail::Shape),
      (Some((200, "<html>".into())), Fail::Shape),
      (None, Fail::Slow),
    ];
    for (reply, want) in cases {
      let (url, _) = twitch(reply).await;
      assert_eq!(go(&Breaker::new(), &url).await, Err(want));
    }
    // partial data beside errors is still a no: a reader must never act on half an answer
    let (url, _) = twitch(Some((200, json!({"errors": [{"message": "x"}], "data": {"user": {}}}).to_string()))).await;
    assert_eq!(go(&Breaker::new(), &url).await, Err(Fail::Errors));
  }

  // windows retries a refused connect for ~2s, so there it reads as a slow line, not a refusal: the refusal
  // itself can only be shown where the OS answers at once
  #[cfg(not(windows))]
  #[tokio::test]
  async fn offline_is_not_twitchs_doing_and_never_shuts_the_door() {
    // a port that refuses for as long as the test runs: bound, never listening. a listener bound and dropped
    // gives its port back, and a test running beside this one was handed it once: the probe reached that
    // test's stand-in twitch and read its answer instead of a refusal
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let gone = format!("http://{}/gql", held.local_addr().unwrap());
    let door = Breaker::new();
    for _ in 0..10 {
      assert_eq!(go(&door, &gone).await, Err(Fail::Net));
    }
    assert!(!door.shut());
    drop(held);
  }

  // the same on every os: a peer that accepts and hangs up at once is a dead line, and (unlike a refused
  // connect on windows) answers without waiting
  #[tokio::test]
  async fn a_line_that_hangs_up_is_offline_not_twitchs_doing_on_every_os() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/gql", l.local_addr().unwrap());
    tokio::spawn(async move {
      while let Ok((s, _)) = l.accept().await {
        drop(s);
      }
    });
    let door = Breaker::new();
    for _ in 0..10 {
      assert_eq!(go(&door, &url).await, Err(Fail::Net));
    }
    assert!(!door.shut());
  }

  #[tokio::test]
  async fn three_bad_answers_shut_the_door_and_nothing_more_is_asked() {
    let (url, hits) = twitch(Some((403, "{}".into()))).await;
    let door = Breaker::new();
    for _ in 0..TRIP_AT {
      assert_eq!(go(&door, &url).await, Err(Fail::Status(403)));
    }
    assert!(door.shut());
    for _ in 0..50 {
      assert_eq!(go(&door, &url).await, Err(Fail::Paused));
    }
    assert_eq!(hits.load(Ordering::SeqCst), TRIP_AT as usize, "a shut door sends no request");
  }

  #[tokio::test]
  async fn a_good_answer_in_between_keeps_the_door_open() {
    let (bad, _) = twitch(Some((403, "{}".into()))).await;
    let (good, _) = twitch(ok()).await;
    let door = Breaker::new();
    for _ in 0..10 {
      assert!(go(&door, &bad).await.is_err());
      assert!(go(&door, &bad).await.is_err());
      assert!(go(&door, &good).await.is_ok());
    }
    assert!(!door.shut());
  }

  #[test]
  fn the_door_lets_one_probe_through_after_its_pause_and_pauses_longer_when_it_fails() {
    let door = Breaker::new();
    for _ in 0..TRIP_AT {
      assert!(door.permit(0));
      door.bad(0);
    }
    assert!(!door.permit(1) && !door.permit(FIRST_PAUSE_MS - 1));
    assert!(door.permit(FIRST_PAUSE_MS), "the pause is over: one probe");
    assert!(!door.permit(FIRST_PAUSE_MS + 1), "and only one at a time");
    // a late failure from a request that left before the door shut (no probe out): nothing changes
    let late = Breaker::new();
    for _ in 0..TRIP_AT {
      late.bad(0);
    }
    late.bad(1);
    assert!(late.permit(FIRST_PAUSE_MS), "still the first pause");
    // a probe that met no server at all asks again at once
    door.unclear();
    assert!(door.permit(FIRST_PAUSE_MS + 2));
    door.bad(FIRST_PAUSE_MS + 2);
    assert!(!door.permit(FIRST_PAUSE_MS + 2 + 2 * FIRST_PAUSE_MS - 1), "the second pause is twice the first");
    assert!(door.permit(FIRST_PAUSE_MS + 2 + 2 * FIRST_PAUSE_MS));
    door.good();
    assert!(!door.shut() && door.permit(0));
  }

  // a probe cancelled mid-flight (its caller dropped the future) leaves the door able to probe again
  #[tokio::test]
  async fn a_probe_dropped_mid_flight_does_not_leave_the_door_waiting_for_it() {
    let (url, hits) = twitch(None).await;
    let door = Breaker::new();
    {
      let mut s = door.s();
      (s.trips, s.until) = (1, 0);
    }
    let cut = tokio::time::timeout(Duration::from_millis(100), go(&door, &url)).await;
    assert!(cut.is_err(), "the tarpit never answered; the ask was dropped");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "it was the probe");
    assert!(door.permit(now_ms()), "the next ask may probe");
  }

  // a slow line is not twitch saying no: a run of timeouts shuts the door only once it is long, and any answer
  // breaks the run
  #[tokio::test]
  async fn timeouts_shut_the_door_only_in_a_long_run_and_an_answer_breaks_it() {
    let (tar, _) = twitch(None).await;
    let (good, _) = twitch(ok()).await;
    let door = Breaker::new();
    for _ in 0..TRIP_AT {
      assert_eq!(go(&door, &tar).await, Err(Fail::Slow));
    }
    assert!(!door.shut(), "as many timeouts as would shut it for bad answers change nothing");
    for _ in 0..SLOW_AT - TRIP_AT - 1 {
      assert_eq!(go(&door, &tar).await, Err(Fail::Slow));
    }
    assert!(go(&door, &good).await.is_ok());
    for _ in 0..SLOW_AT - 1 {
      door.slow(0);
    }
    assert!(!door.shut(), "the run started over after the answer");
    door.slow(0);
    assert!(door.shut());
    assert!(!door.permit(FIRST_PAUSE_MS - 1) && door.permit(FIRST_PAUSE_MS));
    // a probe that timed out leaves the pause as it was and lets the next ask probe
    door.slow(FIRST_PAUSE_MS);
    assert!(door.permit(FIRST_PAUSE_MS + 1));
    // a bad answer in the run breaks it too
    let fresh = Breaker::new();
    for _ in 0..SLOW_AT - 1 {
      fresh.slow(0);
    }
    fresh.bad(0);
    fresh.slow(0);
    assert!(!fresh.shut());
  }

  #[test]
  fn the_pause_is_bounded() {
    assert_eq!([pause(1), pause(2), pause(3), pause(4)], [300_000, 600_000, 1_200_000, 2_400_000]);
    assert_eq!([pause(5), pause(6), pause(60)], [LAST_PAUSE_MS; 3]);
  }

  #[test]
  fn the_notice_is_said_once() {
    let door = Breaker::new();
    assert!(!door.claim_notice(), "an open door has nothing to say");
    for _ in 0..TRIP_AT {
      door.bad(0);
    }
    assert!(door.claim_notice());
    assert!(!door.claim_notice());
    door.good();
    for _ in 0..TRIP_AT {
      door.bad(0);
    }
    assert!(!door.claim_notice(), "not again when it shuts a second time");
  }

  #[test]
  fn a_failure_reads_as_a_retry_not_as_a_no_for_good() {
    for f in [Fail::Paused, Fail::Status(403), Fail::Errors, Fail::Integrity, Fail::Shape, Fail::Slow, Fail::Net] {
      assert!(!f.to_string().starts_with("http "), "{f}");
    }
  }
}
