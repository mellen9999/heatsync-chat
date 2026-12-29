// "went live" and "switched to" rows for the channels you follow, with no heatsync account: the device's own twitch
// sign-in reads who is live at twitch (helix Get Followed Streams, the follows scope) and the difference from the
// poll before is fed to the socket task as the same `follow:stream:*` frames heatsync's server sends a signed-in
// socket (model::followrows). so routing to open tabs, the went-live hold, the switches and the followed list
// are the ones that already exist, and nothing is drawn twice: with a heatsync login the server sends them and this
// does not poll. the token goes to twitch and nowhere else; heatsync keeps nothing.
// one poll at a time, about every 30s (a go-live is heard that late at most), the first soon after start, slower after
// a refusal or a busy twitch.
// twitch's list holds live streams only, so a category set before going live is read apart, from every followed channel's own page (Get Followed Channels, then Get Channel Information a hundred at a time),
// about every 30s: the switch heatsync's server tells a signed-in account the moment the streamer makes it
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedSender;

use super::device::{Fresh, Keep};
use super::grant::{self, TWITCH_ID};
use super::{NetEvent, Out, hs_ws, http};
use crate::model::followrows::{self, Games, MAX_FOLLOWS, Row, Tracker};
use crate::model::import::may_read_follows;

const HELIX: &str = "https://api.twitch.tv/helix";
// a page is 100; this many pages is what one poll reads (model::followrows::MAX_LIVE)
const PAGES: usize = 10;
// who is followed is read again this often
const FOLLOWS_AGE: Duration = Duration::from_secs(600);
const REPLY: usize = 256 << 10;

#[derive(Clone)]
pub struct Hosts {
  pub helix: String,
  pub id: String,
}

impl Default for Hosts {
  fn default() -> Hosts {
    Hosts { helix: HELIX.into(), id: TWITCH_ID.into() }
  }
}

#[derive(Clone, Copy)]
pub struct Pace {
  // the first poll after start
  pub first: Duration,
  pub every: Duration,
  // the gap between reads of every followed channel's category
  pub games: Duration,
  // nothing to poll for (a heatsync login, or no twitch sign-in): looked at again this often
  pub idle: Duration,
  // the sign-in cannot read follows: checked again this often (and at once when a sign-in lands)
  pub ask_again: Duration,
  // the longest wait after refusals
  pub cap: Duration,
}

impl Default for Pace {
  fn default() -> Pace {
    Pace {
      first: Duration::from_secs(15),
      every: Duration::from_secs(30),
      games: Duration::from_secs(30),
      idle: Duration::from_secs(30),
      ask_again: Duration::from_secs(600),
      cap: Duration::from_secs(600),
    }
  }
}

// what one step came to
#[derive(Default, Debug)]
pub struct Done {
  pub frames: Vec<Value>,
  // twitch is being read for this device (the follows list's own poll leaves twitch rows to it)
  pub active: bool,
  pub wait: Duration,
  // the sign-in holds less than the one login asks for: said once a run, the app asks the person once
  pub more: bool,
}

pub struct Rows<A: Fn() -> bool> {
  http: reqwest::Client,
  keep: Keep,
  hosts: Hosts,
  pace: Pace,
  // is a heatsync login held (the token file)
  account: A,
  track: Tracker,
  // twitch's app id, once the sign-in is known to read follows
  app: Option<String>,
  fails: u32,
  // the older sign-in has been said once this run
  told: bool,
  // who is followed (their ids), as of when it was read: the list changes rarely, so it is read again every FOLLOWS_AGE
  follows: Option<(Instant, Vec<Box<str>>)>,
  // the category every followed channel is on, live or not
  games: Games,
}

impl<A: Fn() -> bool> Rows<A> {
  pub fn new(http: reqwest::Client, keep: Keep, hosts: Hosts, pace: Pace, account: A) -> Rows<A> {
    Rows {
      http,
      keep,
      hosts,
      pace,
      account,
      track: Tracker::default(),
      app: None,
      fails: 0,
      told: false,
      follows: None,
      games: Games::default(),
    }
  }

  fn idle(&mut self) -> Done {
    self.track.reset();
    self.games.reset();
    self.follows = None;
    self.app = None;
    self.fails = 0;
    Done { wait: self.pace.idle, ..Done::default() }
  }

  // a failed step: again after a longer wait each time (twitch's own word, when it gave one, if that is longer)
  fn fail(&mut self, told: Option<Duration>) -> Done {
    self.fails = self.fails.saturating_add(1);
    let own = self.pace.every.saturating_mul(1u32 << self.fails.min(6)).min(self.pace.cap);
    let wait = told.map_or(own, |t| t.max(own)).min(self.pace.cap);
    Done { wait, active: self.track.started(), ..Done::default() }
  }

  // the sign-in has to be asked again: a new one landed
  pub fn rescope(&mut self) {
    self.app = None;
  }

  // the category of every followed channel, live or not, told as `follow:stream:update` frames when one changed. a
  // failed call changes nothing (a read that stops short only learns what it reached); this never slows the poll
  pub async fn games(&mut self) -> Vec<Value> {
    if (self.account)() || !self.keep.has() {
      self.games.reset();
      self.follows = None;
      return Vec::new();
    }
    let Some(app) = self.app.clone() else { return Vec::new() };
    let g = match self.keep.fresh(None).await {
      Fresh::Token(g) => g,
      _ => return Vec::new(),
    };
    let (http, base) = (self.http.clone(), self.hosts.helix.clone());
    let ask = |path: String| {
      http
        .get(format!("{base}/{path}"))
        .bearer_auth(&g.access)
        .header("client-id", &app)
        .timeout(Duration::from_secs(15))
    };
    if self.follows.as_ref().is_none_or(|(at, _)| at.elapsed() >= FOLLOWS_AGE) {
      let (mut ids, mut after) = (Vec::<Box<str>>::new(), None::<String>);
      loop {
        let more = after.as_deref().map_or(String::new(), |a| format!("&after={a}"));
        let (status, v, _) = call(ask(format!("channels/followed?user_id={}&first=100{more}", g.user_id))).await;
        let Some((page, next)) = (status == 200).then(|| followrows::parse_follows(&v)).flatten() else {
          // the list could not be read: the one held stays, and the next round asks again
          if ids.is_empty() {
            return Vec::new();
          }
          break;
        };
        ids.extend(page);
        after = next;
        if after.is_none() || ids.len() >= MAX_FOLLOWS {
          break;
        }
      }
      ids.truncate(MAX_FOLLOWS);
      self.follows = Some((Instant::now(), ids));
    }
    let ids = self.follows.as_ref().map(|(_, i)| i.clone()).unwrap_or_default();
    let (mut all, mut whole) = (Vec::new(), true);
    for chunk in ids.chunks(100) {
      let q: Vec<String> = chunk.iter().map(|i| format!("broadcaster_id={i}")).collect();
      let (status, v, _) = call(ask(format!("channels?{}", q.join("&")))).await;
      match (status == 200).then(|| followrows::parse_channels(&v)).flatten() {
        Some(rows) => all.extend(rows),
        None => {
          whole = false;
          break;
        }
      }
    }
    if all.is_empty() {
      return Vec::new();
    }
    self.games.step(all, whole)
  }

  pub async fn step(&mut self) -> Done {
    if (self.account)() || !self.keep.has() {
      return self.idle();
    }
    let g = match self.keep.fresh(None).await {
      Fresh::Token(g) => g,
      Fresh::None | Fresh::Gone => return self.idle(),
      Fresh::Offline(_) => return self.fail(None),
    };
    let mut more = false;
    if self.app.is_none() {
      match grant::twitch_known_at(&self.http, &self.hosts.id, &g.access).await {
        Ok(k) => {
          // an older sign-in holds less than the one login asks for (follows included): said once a run, so the app
          // asks the person once, with everything. without the follows permission twitch is not called for follows
          // meanwhile and the rows come from the follows saved here and the open tabs
          more = grant::lacks_union(&k.scopes) && !std::mem::replace(&mut self.told, true);
          if may_read_follows(&k.scopes) {
            self.app = Some(k.app);
          } else {
            self.track.reset();
            return Done { wait: self.pace.ask_again, more, ..Done::default() };
          }
        }
        Err(_) => return self.fail(None),
      }
    }
    let app = self.app.clone().unwrap_or_default();
    let (mut all, mut after, mut whole) = (Vec::<(Box<str>, Row)>::new(), None::<String>, true);
    for page in 0..PAGES {
      let more = after.as_deref().map_or(String::new(), |a| format!("&after={a}"));
      let req = self
        .http
        .get(format!("{}/streams/followed?user_id={}&first=100{more}", self.hosts.helix, g.user_id))
        .bearer_auth(&g.access)
        .header("client-id", &app)
        .timeout(Duration::from_secs(15));
      let (status, v, told) = call(req).await;
      if status != 200 {
        // 401/403: the permission may be gone (asked again next time); anything else is twitch being busy
        if matches!(status, 401 | 403) {
          self.app = None;
        }
        return self.fail(told);
      }
      let Some((rows, next)) = followrows::parse_page(&v) else { return self.fail(None) };
      all.extend(rows);
      after = next;
      if after.is_none() {
        break;
      }
      if page + 1 == PAGES {
        whole = false;
      }
    }
    self.fails = 0;
    let frames = self.track.step(all, whole);
    Done { frames, active: true, wait: self.pace.every, more }
  }
}

// (status, body, how long twitch said to wait). status 0 = no answer; the body is capped
async fn call(req: reqwest::RequestBuilder) -> (u16, Value, Option<Duration>) {
  match req.send().await {
    Ok(r) => {
      let status = r.status().as_u16();
      let told = r
        .headers()
        .get("retry-after")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
      let v = http::read_json(r, REPLY).await.unwrap_or(Value::Null);
      (status, v, told)
    }
    Err(_) => (0, Value::Null, None),
  }
}

pub async fn run<A: Fn() -> bool>(mut rows: Rows<A>, hs: UnboundedSender<hs_ws::Cmd>, wake: Arc<Notify>, out: Out) {
  let mut wait = rows.pace.first;
  let mut on = false;
  let mut games_at: Option<Instant> = None;
  loop {
    tokio::select! {
      _ = tokio::time::sleep(wait) => {}
      _ = wake.notified() => rows.rescope(),
    }
    let d = rows.step().await;
    if d.active != on {
      on = d.active;
      if !out.send(NetEvent::FollowRows(on)) {
        return;
      }
    }
    let mut frames = d.frames;
    // the channels' own categories: with the stream list's first answer, then every 30s. a switch into a go-live of
    // this same cycle is told ahead of it
    if d.active && games_at.is_none_or(|at| at.elapsed() >= rows.pace.games) {
      games_at = Some(Instant::now());
      frames = followrows::in_order(frames, rows.games().await);
    }
    if !d.active {
      games_at = None;
    }
    for f in frames {
      if hs.send(hs_ws::Cmd::Followed(f)).is_err() {
        return;
      }
    }
    if d.more && !out.send(NetEvent::NeedsMore) {
      return;
    }
    wait = d.wait;
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::Platform;
  use crate::net::device::testkit::{grant, keep};
  use crate::util::time::now_ms;
  use std::collections::VecDeque;
  use std::sync::Mutex;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  const KNOWS: &str = r#"{"client_id":"appid12345678","scopes":["chat:read","user:read:follows"]}"#;
  const NO_FOLLOWS: &str = r#"{"client_id":"appid12345678","scopes":["chat:read","chat:edit"]}"#;

  // a local stand-in for twitch: /validate answers `validate`, every other request takes the next scripted answer
  // (status, body, extra header lines). every request line + headers is kept, lowercase
  struct Fake {
    base: String,
    seen: Arc<Mutex<Vec<String>>>,
  }

  impl Fake {
    fn hosts(&self) -> Hosts {
      Hosts { helix: format!("{}/helix", self.base), id: self.base.clone() }
    }
    fn polls(&self) -> Vec<String> {
      self.seen.lock().unwrap().iter().filter(|r| r.contains("/helix/")).cloned().collect()
    }
    fn validates(&self) -> usize {
      self.seen.lock().unwrap().iter().filter(|r| r.contains("/validate")).count()
    }
  }

  async fn fake(validate: &'static str, script: Vec<(u16, String, &'static str)>) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let (s, queue) = (seen.clone(), Arc::new(Mutex::new(VecDeque::from(script))));
    tokio::spawn(async move {
      loop {
        let Ok((mut sock, _)) = l.accept().await else { return };
        let mut b = vec![0u8; 4096];
        let n = sock.read(&mut b).await.unwrap_or(0);
        let req = String::from_utf8_lossy(&b[..n]).to_lowercase();
        s.lock().unwrap().push(req.clone());
        let (status, body, more) = if req.contains(" /validate") {
          (200, validate.to_owned(), "")
        } else {
          queue.lock().unwrap().pop_front().unwrap_or((500, "{}".into(), ""))
        };
        let reply = format!(
          "HTTP/1.1 {status} x\r\ncontent-type: application/json\r\n{more}content-length: {}\r\nconnection: close\r\n\r\n{body}",
          body.len()
        );
        let _ = sock.write_all(reply.as_bytes()).await;
      }
    });
    Fake { base, seen }
  }

  fn page(rows: &[(&str, &str)], cursor: Option<&str>) -> String {
    let data: Vec<Value> = rows
      .iter()
      .map(|(l, g)| serde_json::json!({"user_id": "11", "user_login": l, "user_name": l, "game_name": g, "title": "t", "type": "live"}))
      .collect();
    let mut v = serde_json::json!({"data": data, "pagination": {}});
    if let Some(c) = cursor {
      v["pagination"]["cursor"] = c.into();
    }
    v.to_string()
  }

  fn pace() -> Pace {
    Pace {
      first: Duration::from_millis(1),
      every: Duration::from_millis(40),
      games: Duration::from_millis(20),
      idle: Duration::from_millis(7),
      ask_again: Duration::from_millis(500),
      cap: Duration::from_millis(200),
    }
  }

  fn rows(f: &Fake, signed_in: bool, account: bool) -> Rows<impl Fn() -> bool> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let g = signed_in.then(|| grant("access-token-1", now_ms() + 3_600_000));
    let (k, rx, _) = keep(Platform::Twitch, g);
    std::mem::forget(rx);
    Rows::new(crate::net::http::sealed_builder().build().unwrap(), k, f.hosts(), pace(), move || account)
  }

  fn kinds(d: &Done) -> Vec<String> {
    d.frames
      .iter()
      .map(|v| {
        format!("{} {} {}", v["type"].as_str().unwrap(), v["channel"].as_str().unwrap(), v["game"].as_str().unwrap())
      })
      .collect()
  }

  // newly live is a went-live frame, a changed game is a switch with the one before; the first read is a baseline
  #[tokio::test]
  async fn a_followed_channel_going_live_or_switching_games_becomes_a_frame() {
    let f = fake(
      KNOWS,
      vec![(200, page(&[("alpha", "Chess")], None), ""), (200, page(&[("alpha", "Go"), ("beta", "Chess")], None), "")],
    )
    .await;
    let mut r = rows(&f, true, false);
    let d = r.step().await;
    assert!(d.frames.is_empty() && d.active, "the first read is a baseline");
    assert_eq!(d.wait, pace().every);
    let d = r.step().await;
    assert_eq!(kinds(&d), ["follow:stream:update alpha Go", "follow:stream:online beta Chess"]);
    assert_eq!(d.frames[0]["prevGame"], "Chess");
    // twitch is asked for this person's follows, with this sign-in and the app the token was made for
    let polls = f.polls();
    assert!(polls[0].contains("get /helix/streams/followed?user_id=7&first=100 "), "{}", polls[0]);
    assert!(polls[0].contains("authorization: bearer access-token-1") && polls[0].contains("client-id: appid12345678"));
    assert_eq!(f.validates(), 1, "what the sign-in may do is asked once, not every poll");
  }

  fn follows_page(ids: &[&str]) -> String {
    let data: Vec<Value> =
      ids.iter().map(|i| serde_json::json!({"broadcaster_id": i, "broadcaster_login": "x"})).collect();
    serde_json::json!({"data": data, "pagination": {}}).to_string()
  }

  fn chans_page(rows: &[(&str, &str, &str)]) -> String {
    let data: Vec<Value> = rows
      .iter()
      .map(|(id, l, g)| serde_json::json!({"broadcaster_id": id, "broadcaster_login": l, "broadcaster_name": l, "game_name": g, "title": "t"}))
      .collect();
    serde_json::json!({"data": data}).to_string()
  }

  // a category set before going live is on the channel's page, not in twitch's list of live follows: read there
  // (the followed list once, then every channel a hundred at a time), the first read is a baseline, a change is a
  // switch frame that a channel with a tab open still hears
  #[tokio::test]
  async fn a_category_changed_while_offline_becomes_a_switch_frame_from_the_channels_own_page() {
    let f = fake(
      KNOWS,
      vec![
        (200, page(&[("alpha", "Chess")], None), ""),
        (200, follows_page(&["11", "12"]), ""),
        (200, chans_page(&[("11", "dansgaming", "Just Chatting"), ("12", "alpha", "Chess")]), ""),
        (200, chans_page(&[("11", "dansgaming", "Elden Ring"), ("12", "alpha", "Chess")]), ""),
      ],
    )
    .await;
    let mut r = rows(&f, true, false);
    assert!(r.games().await.is_empty(), "no stream read yet: the sign-in is not known to read follows");
    assert!(f.polls().is_empty());
    r.step().await;
    assert!(r.games().await.is_empty(), "the first read is a baseline");
    let d = r.games().await;
    assert_eq!(d.len(), 1);
    assert_eq!(
      (d[0]["type"].as_str(), d[0]["channel"].as_str(), d[0]["game"].as_str()),
      (Some("follow:stream:update"), Some("dansgaming"), Some("Elden Ring"))
    );
    assert_eq!((d[0]["prevGame"].as_str(), d[0]["by"].as_str()), (Some("Just Chatting"), Some("channel")));
    let polls = f.polls();
    assert_eq!(polls.len(), 4, "the followed list is read once, not every round: {polls:?}");
    assert!(polls[1].contains("get /helix/channels/followed?user_id=7&first=100 "), "{}", polls[1]);
    assert!(polls[2].contains("get /helix/channels?broadcaster_id=11&broadcaster_id=12 "), "{}", polls[2]);
    assert!(polls[2].contains("authorization: bearer access-token-1") && polls[2].contains("client-id: appid12345678"));
  }

  // a call that fails changes nothing and costs the poll nothing; a heatsync login is sent these by the server
  #[tokio::test]
  async fn a_failed_category_read_says_nothing_and_a_heatsync_login_reads_none() {
    let f = fake(
      KNOWS,
      vec![
        (200, page(&[("alpha", "Chess")], None), ""),
        (200, follows_page(&["11"]), ""),
        (200, chans_page(&[("11", "dansgaming", "Just Chatting")]), ""),
        (503, "{}".into(), ""),
        (200, chans_page(&[("11", "dansgaming", "Elden Ring")]), ""),
      ],
    )
    .await;
    let mut r = rows(&f, true, false);
    r.step().await;
    assert!(r.games().await.is_empty());
    assert!(r.games().await.is_empty(), "twitch busy: nothing said");
    assert_eq!(r.games().await.len(), 1, "and the change is still heard when twitch answers");
    let f = fake(KNOWS, vec![]).await;
    let mut r = rows(&f, true, true);
    r.step().await;
    assert!(r.games().await.is_empty());
    assert!(f.polls().is_empty(), "with a heatsync login nothing is asked of twitch");
    let f = fake(NO_FOLLOWS, vec![]).await;
    let mut r = rows(&f, true, false);
    r.step().await;
    assert!(r.games().await.is_empty());
    assert!(f.polls().is_empty(), "without the follows permission twitch is not asked");
  }

  // a poll longer than a page follows the cursor, and one request is out at a time
  #[tokio::test]
  async fn a_long_list_is_read_page_by_page_with_the_cursor() {
    let f = fake(
      KNOWS,
      vec![
        (200, page(&[("alpha", "Chess")], Some("cur1")), ""),
        (200, page(&[("beta", "Go")], None), ""),
        (200, page(&[("alpha", "Chess")], Some("cur1")), ""),
        (200, page(&[("beta", "Go"), ("gamma", "Art")], None), ""),
      ],
    )
    .await;
    let mut r = rows(&f, true, false);
    assert!(r.step().await.frames.is_empty());
    let polls = f.polls();
    assert_eq!(polls.len(), 2);
    assert!(polls[1].contains("&after=cur1"), "{}", polls[1]);
    let d = r.step().await;
    assert_eq!(kinds(&d), ["follow:stream:online gamma Art"], "beta on page 2 was in the baseline");
  }

  // a heatsync login gets these from the server: nothing is asked of twitch, nothing is drawn twice
  #[tokio::test]
  async fn a_heatsync_login_means_no_polling_and_a_later_sign_out_starts_with_a_baseline() {
    let f = fake(KNOWS, vec![(200, page(&[("alpha", "Chess")], None), "")]).await;
    let account = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let a = account.clone();
    let (k, rx, _) = keep(Platform::Twitch, Some(grant("access-token-1", now_ms() + 3_600_000)));
    std::mem::forget(rx);
    let mut r2 = Rows::new(crate::net::http::sealed_builder().build().unwrap(), k, f.hosts(), pace(), move || {
      a.load(std::sync::atomic::Ordering::Relaxed)
    });
    let before = f.seen.lock().unwrap().len();
    let d = r2.step().await;
    assert!(d.frames.is_empty() && !d.active && d.wait == pace().idle);
    assert_eq!(f.seen.lock().unwrap().len(), before, "not one request");
    // signed out of heatsync: what is live now is only the baseline, never a flood of went-live rows
    account.store(false, std::sync::atomic::Ordering::Relaxed);
    let d = r2.step().await;
    assert!(d.frames.is_empty() && d.active);
  }

  // the extension hears a go-live the moment heatsync's server pushes it; a device with no heatsync login only hears it at
  // its next read of twitch's list, so that gap is the wait: no more than half a minute, the category pages the same
  #[test]
  fn a_go_live_is_heard_within_half_a_minute_of_twitchs_list_showing_it() {
    let p = Pace::default();
    assert!(p.every <= Duration::from_secs(30), "{:?}", p.every);
    assert!(p.games <= Duration::from_secs(30), "{:?}", p.games);
    assert!(p.first <= Duration::from_secs(15));
  }

  #[tokio::test]
  async fn no_twitch_sign_in_means_nothing_is_asked() {
    let f = fake(KNOWS, vec![]).await;
    let mut r = rows(&f, false, false);
    let d = r.step().await;
    assert!(d.frames.is_empty() && !d.active);
    assert!(f.seen.lock().unwrap().is_empty());
  }

  // a sign-in that cannot read follows: never polled, never asked about; when a sign-in with the permission lands
  // the poll starts
  #[tokio::test]
  async fn a_missing_permission_is_never_polled_and_never_asked_about() {
    let f = fake(NO_FOLLOWS, vec![]).await;
    let mut r = rows(&f, true, false);
    let d = r.step().await;
    assert!(!d.active && d.frames.is_empty());
    assert_eq!(d.wait, pace().ask_again);
    for _ in 0..3 {
      let d = r.step().await;
      assert!(!d.active);
      assert_eq!(d.wait, pace().ask_again, "checked rarely, not hammered");
    }
    assert!(f.polls().is_empty(), "helix is never called without the permission");
    // the person allowed it: a sign-in with the permission is now the one held
    let ok = fake(KNOWS, vec![(200, page(&[("alpha", "Chess")], None), "")]).await;
    r.hosts = ok.hosts();
    r.rescope();
    let d = r.step().await;
    assert!(d.active);
    assert_eq!(ok.polls().len(), 1);
  }

  // a busy twitch (429, 5xx) or no answer: the wait grows to a cap, twitch's own word counts when it is longer, a
  // good answer ends it, and no row is lost or made up by the gap
  #[tokio::test]
  async fn a_busy_twitch_slows_the_poll_down_and_loses_nothing() {
    let f = fake(
      KNOWS,
      vec![
        (200, page(&[("alpha", "Chess")], None), ""),
        (429, "{}".into(), ""),
        (503, "{}".into(), ""),
        (429, "{}".into(), "retry-after: 100\r\n"),
        (200, page(&[("alpha", "Chess"), ("beta", "Go")], None), ""),
      ],
    )
    .await;
    let p = pace();
    let mut r = rows(&f, true, false);
    r.step().await;
    let d = r.step().await;
    assert!(d.frames.is_empty() && d.wait == p.every * 2, "{:?}", d.wait);
    let d = r.step().await;
    assert_eq!(d.wait, p.every * 4);
    let d = r.step().await;
    assert_eq!(d.wait, p.cap, "capped, even for a long retry-after");
    let d = r.step().await;
    assert_eq!(kinds(&d), ["follow:stream:online beta Go"], "the gap made no baseline and no flood");
    assert_eq!(d.wait, p.every);
  }

  // a 401 means the permission may be gone: the sign-in is looked at again (not hammered)
  #[tokio::test]
  async fn a_refused_read_checks_the_sign_in_again_before_the_next_poll() {
    let f = fake(KNOWS, vec![(401, "{}".into(), ""), (200, page(&[("alpha", "Chess")], None), "")]).await;
    let mut r = rows(&f, true, false);
    let d = r.step().await;
    assert!(d.frames.is_empty() && d.wait == pace().every * 2);
    r.step().await;
    assert_eq!(f.validates(), 2);
  }

  const ALL: &str = r#"{"client_id":"appid12345678","scopes":["chat:read","chat:edit","user:read:emotes","user:read:follows","moderator:manage:banned_users","moderator:manage:chat_messages","user:read:moderated_channels","user:manage:whispers","moderator:manage:chat_settings","moderator:read:shield_mode","moderator:manage:shield_mode","moderator:manage:announcements","channel:manage:polls","channel:manage:predictions","channel:manage:vips","channel:manage:moderators","moderator:read:blocked_terms","moderator:manage:blocked_terms","moderator:manage:shoutouts","channel:manage:raids"]}"#;

  // an older sign-in (twitch's validate answer holds less than the one login asks for, the follows read included) is
  // said once a run, whether or not it can read follows; the full one is never said, and nobody is signed out
  #[tokio::test]
  async fn an_older_sign_in_is_said_once_a_run_and_a_full_one_never() {
    let f = fake(NO_FOLLOWS, vec![]).await;
    let mut r = rows(&f, true, false);
    assert!(r.step().await.more, "no follows read: said");
    assert!(!r.step().await.more, "once, not every check");
    // has follows but lacks the rest: said once too, and the poll goes on
    let f = fake(KNOWS, vec![(200, page(&[("alpha", "Chess")], None), "")]).await;
    let mut r = rows(&f, true, false);
    let d = r.step().await;
    assert!(d.more && d.active);
    // the whole union: nothing to say
    let f = fake(ALL, vec![(200, page(&[("alpha", "Chess")], None), "")]).await;
    let mut r = rows(&f, true, false);
    let d = r.step().await;
    assert!(!d.more && d.active);
  }
}
