// whispers with no heatsync account: the device's own twitch sign-in opens twitch's eventsub websocket and
// subscribes to `user.whisper.message` (the whispers permission), and each whisper that comes is the same row heatsync's
// socket would have told (model::whisper_direct). one road at a time: with a heatsync login (the token file) the
// server tells them and this stays closed. twitch keeps no history, and nothing here is written to disk. the tui and
// the extension read them the same way.
// a sign-in made before whispers were asked for lacks the permission: nothing is opened or subscribed, the app is told
// once (`Dev::NeedScope`) and its empty whispers tab says the one step; chat, and everything else the sign-in does,
// is untouched. the token goes to twitch and nowhere else, and is never printed.
// background only: one idle task, a socket that is silent between whispers, a wake once in a while to see whether a
// heatsync login took over. nothing here is on the keystroke path
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::Notify;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message as Ws;

use super::device::{Fresh, Keep};
use super::eventsub::{self, FRAME_MAX, Frame};
use super::grant::{self, TWITCH_ID, Valid};
use super::{NetEvent, Out, http};

const HELIX: &str = "https://api.twitch.tv/helix";
const WSS: &str = "wss://eventsub.wss.twitch.tv/ws";
const WHISPERS: [&str; 2] = ["user:read:whispers", "user:manage:whispers"];

// what the reader is doing, for the whispers tab's empty line
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dev {
  // nothing of its own: no twitch sign-in, or a heatsync login carries whispers
  #[default]
  Off,
  // subscribed: twitch tells this device its whispers
  Listening,
  // the sign-in held lacks the whispers permission: one step in the browser (ctrl-l) adds it
  NeedScope,
}

#[derive(Clone)]
pub struct Ends {
  pub helix: String,
  pub id: String,
  pub ws: String,
}

impl Default for Ends {
  fn default() -> Ends {
    Ends { helix: HELIX.into(), id: TWITCH_ID.into(), ws: WSS.into() }
  }
}

#[derive(Clone, Copy)]
pub struct Pace {
  // the first look after start
  pub first: Duration,
  // nothing to listen for: looked at again this often
  pub idle: Duration,
  // the permission is missing: checked again this often (and at once when a sign-in lands)
  pub ask_again: Duration,
  // a listening line looks up this often to see whether it should close
  pub check: Duration,
  // the first wait after a failure; it doubles to `cap`
  pub retry: Duration,
  pub cap: Duration,
  // added to twitch's keepalive before a silent line is called dead
  pub slack: Duration,
  // how long twitch has to answer a connect, and to welcome it
  pub dial: Duration,
}

impl Default for Pace {
  fn default() -> Pace {
    Pace {
      first: Duration::from_secs(5),
      idle: Duration::from_secs(10),
      ask_again: Duration::from_secs(600),
      check: Duration::from_secs(20),
      retry: Duration::from_secs(2),
      cap: Duration::from_secs(60),
      slack: Duration::from_secs(3),
      dial: Duration::from_secs(10),
    }
  }
}

fn can_read(scopes: &[String]) -> bool {
  scopes.iter().any(|s| WHISPERS.contains(&s.as_str()))
}

// how one line ended
enum End {
  // a heatsync login took over, or the sign-in is gone: close and wait
  Idle,
  // the permission is not (or no longer) there
  Scope,
  // dropped, silent, refused or unreachable: again after a wait
  Lost,
  // the app is closing
  Quit,
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub struct Reader<A: Fn() -> bool> {
  http: reqwest::Client,
  keep: Keep,
  ends: Ends,
  pace: Pace,
  // is a heatsync login held (the token file)
  account: A,
  said: Dev,
  fails: u32,
}

impl<A: Fn() -> bool> Reader<A> {
  pub fn new(http: reqwest::Client, keep: Keep, ends: Ends, pace: Pace, account: A) -> Reader<A> {
    Reader { http, keep, ends, pace, account, said: Dev::Off, fails: 0 }
  }

  // told to the app when it changes. false = the app is gone
  fn say(&mut self, d: Dev, out: &Out) -> bool {
    self.said == d || {
      self.said = d;
      out.send(NetEvent::DeviceWhispers(d))
    }
  }

  fn stand_down(&self) -> bool {
    (self.account)() || !self.keep.has()
  }

  // a failure: again after a longer wait each time
  fn fail(&mut self) -> Duration {
    self.fails = self.fails.saturating_add(1);
    self.pace.retry.saturating_mul(1u32 << (self.fails - 1).min(6)).min(self.pace.cap)
  }

  // one look at what to do, and how long to wait before the next. None = the app is gone
  async fn step(&mut self, wake: &Notify, out: &Out) -> Option<Duration> {
    if self.stand_down() {
      return self.say(Dev::Off, out).then_some(self.pace.idle);
    }
    let g = match self.keep.fresh(None).await {
      Fresh::Token(g) => g,
      Fresh::None | Fresh::Gone => return self.say(Dev::Off, out).then_some(self.pace.idle),
      Fresh::Offline(_) => return Some(self.fail()),
    };
    let known = match grant::twitch_known_at(&self.http, &self.ends.id, &g.access).await {
      Ok(k) => k,
      // twitch turned the token down: renewed once, then looked at again
      Err(Valid::No) => {
        self.keep.fresh(Some(&g.access)).await;
        return Some(self.fail());
      }
      Err(Valid::Unknown | Valid::Yes) => return Some(self.fail()),
    };
    if !can_read(&known.scopes) {
      return self.say(Dev::NeedScope, out).then_some(self.pace.ask_again);
    }
    let began = Instant::now();
    let end = self.listen(&g, &known.app, wake, out).await;
    // a line that held for a minute starts the waits over
    if began.elapsed() >= Duration::from_secs(60) {
      self.fails = 0;
    }
    match end {
      End::Quit => None,
      End::Idle => self.say(Dev::Off, out).then_some(self.pace.idle),
      End::Scope => self.say(Dev::NeedScope, out).then_some(self.pace.ask_again),
      End::Lost => Some(self.fail()),
    }
  }

  // a socket that has been welcomed: it, and how many silent seconds mean it is dead
  async fn open(&self, url: &str) -> Option<(Socket, String, Duration)> {
    let (mut ws, _) = timeout(self.pace.dial, http::ws_connect(url, FRAME_MAX)).await.ok()?.ok()?;
    let welcome = async {
      loop {
        match ws.next().await? {
          Ok(Ws::Text(t)) => {
            if let Frame::Welcome { session, keepalive } = eventsub::frame(&t, "") {
              return Some((session, Duration::from_secs(keepalive)));
            }
          }
          Ok(Ws::Close(_)) | Err(_) => return None,
          Ok(_) => {}
        }
      }
    };
    let (session, keepalive) = timeout(self.pace.dial, welcome).await.ok()??;
    Some((ws, session, keepalive))
  }

  // a reconnect address is followed to the server we dialled or to twitch's eventsub hosts, nowhere else
  fn ours(&self, url: &str) -> bool {
    let (Ok(new), Ok(base)) = (reqwest::Url::parse(url), reqwest::Url::parse(&self.ends.ws)) else { return false };
    let dialled = new.host_str() == base.host_str() && new.port_or_known_default() == base.port_or_known_default();
    let twitch =
      new.port_or_known_default() == Some(443) && new.host_str().is_some_and(|h| h.ends_with(".wss.twitch.tv"));
    new.scheme() == base.scheme() && (dialled || twitch)
  }

  // the subscription for this person's whispers on a welcomed session
  async fn subscribe(&self, g: &grant::Grant, app: &str, session: &str) -> Result<(), End> {
    let body = eventsub::subscription(&g.user_id, session).to_string();
    let sent = self
      .http
      .post(format!("{}/eventsub/subscriptions", self.ends.helix))
      .bearer_auth(&g.access)
      .header("client-id", app)
      .header("content-type", "application/json")
      .timeout(Duration::from_secs(15))
      .body(body)
      .send()
      .await;
    match sent.map(|r| r.status().as_u16()) {
      Ok(202) => Ok(()),
      // the permission is gone (or never was, whatever validate said)
      Ok(403) => Err(End::Scope),
      // the token twitch just turned down is renewed whatever its clock says
      Ok(401) => {
        self.keep.fresh(Some(&g.access)).await;
        Err(End::Lost)
      }
      // busy (429), down, or no answer: again after a wait
      _ => Err(End::Lost),
    }
  }

  async fn listen(&mut self, g: &grant::Grant, app: &str, wake: &Notify, out: &Out) -> End {
    let Some((mut ws, session, mut keepalive)) = self.open(&self.ends.ws).await else { return End::Lost };
    if let Err(e) = self.subscribe(g, app, &session).await {
      return e;
    }
    if !self.say(Dev::Listening, out) {
      return End::Quit;
    }
    let mut heard = Instant::now();
    let mut look = tokio::time::interval(self.pace.check);
    look.tick().await;
    loop {
      tokio::select! {
        m = ws.next() => {
          let text = match m {
            Some(Ok(Ws::Text(t))) => t,
            Some(Ok(Ws::Close(_))) | Some(Err(_)) | None => return End::Lost,
            Some(Ok(_)) => { heard = Instant::now(); continue }
          };
          heard = Instant::now();
          match eventsub::frame(&text, &g.user_id) {
            Frame::Whisper(w) => {
              let live = NetEvent::Whispers { items: vec![*w], live: true, epoch: None };
              if !out.send(live) {
                return End::Quit;
              }
            }
            Frame::Revoked => return End::Scope,
            Frame::Reconnect(url) => {
              if !self.ours(&url) {
                return End::Lost;
              }
              // the old line stays until the new one is welcomed (the subscription comes along), then gives up what
              // it still holds
              let Some((new, _, k)) = self.open(&url).await else { return End::Lost };
              while let Ok(Some(Ok(Ws::Text(t)))) = timeout(Duration::from_millis(250), ws.next()).await {
                if let Frame::Whisper(w) = eventsub::frame(&t, &g.user_id)
                  && !out.send(NetEvent::Whispers { items: vec![*w], live: true, epoch: None })
                {
                  return End::Quit;
                }
              }
              (ws, keepalive, heard) = (new, k, Instant::now());
            }
            Frame::Welcome { .. } | Frame::Keepalive | Frame::Other => {}
          }
        }
        // twitch says how long silence may last: past that (and a little) the line is dead
        _ = sleep_until(heard + keepalive + self.pace.slack) => return End::Lost,
        _ = look.tick() => if self.stand_down() { return End::Idle },
        _ = wake.notified() => if self.stand_down() { return End::Idle },
      }
    }
  }
}

pub async fn run<A: Fn() -> bool>(mut r: Reader<A>, wake: Arc<Notify>, out: Out) {
  let mut wait = r.pace.first;
  loop {
    tokio::select! {
      _ = sleep(wait) => {}
      _ = wake.notified() => {}
    }
    match r.step(&wake, &out).await {
      Some(w) => wait = w,
      None => return,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::Platform;
  use crate::net::device::testkit::{grant, keep};
  use crate::util::time::now_ms;
  use futures_util::SinkExt;
  use serde_json::{Value, json};
  use std::collections::VecDeque;
  use std::sync::Mutex;
  use std::sync::mpsc::Receiver;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  const READS: &str = r#"{"client_id":"appid12345678","scopes":["chat:read","user:read:whispers"]}"#;
  const MANAGES: &str = r#"{"client_id":"appid12345678","scopes":["chat:read","user:manage:whispers"]}"#;
  const NO_WHISPERS: &str = r#"{"client_id":"appid12345678","scopes":["chat:read","chat:edit","user:read:follows"]}"#;

  // what one connection does after it is welcomed
  #[derive(Clone)]
  enum Step {
    Say(String),
    // say nothing more, for good (a dead line)
    Silent,
    Close,
  }

  // a local stand-in for twitch on one port: /validate and the subscription call speak http, `/ws*` speaks websocket.
  // every http request and every websocket connect is kept
  struct Fake {
    base: String,
    http: Arc<Mutex<Vec<String>>>,
    sockets: Arc<Mutex<usize>>,
  }

  impl Fake {
    fn ends(&self) -> Ends {
      Ends {
        helix: format!("{}/helix", self.base),
        id: self.base.clone(),
        ws: format!("{}/ws", self.base.replace("http", "ws")),
      }
    }
    fn subscribes(&self) -> Vec<String> {
      self.http.lock().unwrap().iter().filter(|r| r.contains("post /helix/eventsub/subscriptions")).cloned().collect()
    }
    fn connects(&self) -> usize {
      *self.sockets.lock().unwrap()
    }
  }

  fn welcome(n: usize, keepalive: u64) -> String {
    json!({ "metadata": { "message_type": "session_welcome" },
      "payload": { "session": { "id": format!("sess{n}"), "keepalive_timeout_seconds": keepalive } } })
    .to_string()
  }

  fn whisper_frame(id: &str, text: &str) -> String {
    json!({
      "metadata": { "message_type": "notification", "subscription_type": "user.whisper.message",
        "message_timestamp": "2026-12-29T18:00:00.000Z" },
      "payload": { "event": { "from_user_id": "11", "from_user_login": "alice", "from_user_name": "Alice",
        "to_user_id": "7", "whisper_id": id, "whisper": { "text": text } } }
    })
    .to_string()
  }

  // `lines[n]` is what the nth websocket does after its welcome; `subs` answers the subscription calls in order (202 after)
  async fn fake(validate: &'static str, keepalive: u64, lines: Vec<Vec<Step>>, subs: Vec<u16>) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let http = Arc::new(Mutex::new(Vec::<String>::new()));
    let sockets = Arc::new(Mutex::new(0usize));
    let (h, s, base2) = (http.clone(), sockets.clone(), base.clone());
    let (lines, subs) = (Arc::new(Mutex::new(VecDeque::from(lines))), Arc::new(Mutex::new(VecDeque::from(subs))));
    tokio::spawn(async move {
      loop {
        let Ok((mut sock, _)) = l.accept().await else { return };
        let (h, s, lines, subs, base2) = (h.clone(), s.clone(), lines.clone(), subs.clone(), base2.clone());
        tokio::spawn(async move {
          let mut peek = [0u8; 64];
          let n = sock.peek(&mut peek).await.unwrap_or(0);
          if String::from_utf8_lossy(&peek[..n]).starts_with("GET /ws") {
            let n = {
              let mut c = s.lock().unwrap();
              *c += 1;
              *c
            };
            let steps = lines.lock().unwrap().pop_front().unwrap_or_default();
            let wsurl = format!("{}/ws", base2.replace("http", "ws"));
            let Ok(mut ws) = tokio_tungstenite::accept_async(sock).await else { return };
            if ws.send(Ws::text(welcome(n, keepalive))).await.is_err() {
              return;
            }
            for step in steps {
              match step {
                Step::Say(t) => {
                  if ws.send(Ws::text(t.replace("{WS}", &wsurl))).await.is_err() {
                    return;
                  }
                }
                Step::Silent => {
                  while ws.next().await.is_some() {}
                  return;
                }
                Step::Close => {
                  let _ = ws.close(None).await;
                  return;
                }
              }
            }
            while ws.next().await.is_some() {}
            return;
          }
          let mut b = vec![0u8; 8192];
          let n = sock.read(&mut b).await.unwrap_or(0);
          let req = String::from_utf8_lossy(&b[..n]).to_lowercase();
          h.lock().unwrap().push(req.clone());
          let (status, body) = if req.contains(" /validate") {
            (200, validate.to_owned())
          } else {
            (subs.lock().unwrap().pop_front().unwrap_or(202), "{}".to_owned())
          };
          let reply = format!(
            "HTTP/1.1 {status} x\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
          );
          let _ = sock.write_all(reply.as_bytes()).await;
        });
      }
    });
    Fake { base, http, sockets }
  }

  fn pace() -> Pace {
    Pace {
      first: Duration::from_millis(1),
      idle: Duration::from_millis(10),
      ask_again: Duration::from_millis(500),
      check: Duration::from_millis(20),
      retry: Duration::from_millis(10),
      cap: Duration::from_millis(40),
      slack: Duration::from_millis(100),
      dial: Duration::from_secs(2),
    }
  }

  struct Run {
    rx: Receiver<NetEvent>,
    wake: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
  }

  impl Drop for Run {
    fn drop(&mut self) {
      self.task.abort();
    }
  }

  fn start(f: &Fake, signed_in: bool, account: Arc<std::sync::atomic::AtomicBool>) -> Run {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let g = signed_in.then(|| grant("access-token-1", now_ms() + 3_600_000));
    let (k, krx, _) = keep(Platform::Twitch, g);
    std::mem::forget(krx);
    let (tx, rx) = std::sync::mpsc::channel();
    let wake = Arc::new(Notify::new());
    let r = Reader::new(http::sealed_builder().build().unwrap(), k, f.ends(), pace(), move || {
      account.load(std::sync::atomic::Ordering::Relaxed)
    });
    let task = tokio::spawn(run(r, wake.clone(), Out::Pipe(tx)));
    Run { rx, wake, task }
  }

  fn off() -> Arc<std::sync::atomic::AtomicBool> {
    Arc::default()
  }

  // the next event of this kind within a few seconds (others are skipped and kept in `seen`)
  async fn next(run: &Run, seen: &mut Vec<String>, want: impl Fn(&NetEvent) -> bool) -> NetEvent {
    for _ in 0..400 {
      while let Ok(ev) = run.rx.try_recv() {
        seen.push(tag(&ev));
        if want(&ev) {
          return ev;
        }
      }
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never came: {seen:?}");
  }

  fn tag(e: &NetEvent) -> String {
    match e {
      NetEvent::DeviceWhispers(d) => format!("device whispers {d:?}"),
      NetEvent::Whispers { .. } => "whispers".into(),
      _ => "other".into(),
    }
  }

  fn is_listening(e: &NetEvent) -> bool {
    matches!(e, NetEvent::DeviceWhispers(Dev::Listening))
  }

  fn texts(e: NetEvent) -> Vec<String> {
    match e {
      NetEvent::Whispers { items, live: true, epoch: None } => items.iter().map(|w| w.text.to_string()).collect(),
      e => panic!("{}", tag(&e)),
    }
  }

  // welcome, then the subscription (for this person, on that session, with this sign-in and the app it was made for),
  // then a whisper is a live row
  #[tokio::test]
  async fn a_welcomed_socket_subscribes_and_each_whisper_is_a_live_row() {
    let f = fake(
      READS,
      10,
      vec![vec![Step::Say(whisper_frame("w-1", "hello")), Step::Say(whisper_frame("w-2", "again"))]],
      vec![],
    )
    .await;
    let run = start(&f, true, off());
    let mut seen = Vec::new();
    next(&run, &mut seen, is_listening).await;
    let subs = f.subscribes();
    assert_eq!(subs.len(), 1, "{subs:?}");
    assert!(subs[0].contains("authorization: bearer access-token-1") && subs[0].contains("client-id: appid12345678"));
    let body: Value = serde_json::from_str(subs[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["type"], "user.whisper.message");
    assert_eq!(body["condition"]["user_id"], "7");
    assert_eq!(body["transport"]["method"], "websocket");
    assert_eq!(body["transport"]["session_id"], "sess1");
    let first = next(&run, &mut seen, |e| matches!(e, NetEvent::Whispers { .. })).await;
    assert_eq!(texts(first), ["hello"]);
    let second = next(&run, &mut seen, |e| matches!(e, NetEvent::Whispers { .. })).await;
    assert_eq!(texts(second), ["again"]);
    assert_eq!(f.connects(), 1);
  }

  // the older read-only permission and the manage one both read whispers
  #[tokio::test]
  async fn either_whispers_permission_reads() {
    let f = fake(MANAGES, 10, vec![vec![]], vec![]).await;
    let run = start(&f, true, off());
    next(&run, &mut Vec::new(), is_listening).await;
  }

  // no whispers permission: nothing is connected or subscribed, the app is told once, and it is looked at again only
  // slowly. (the app's side: a quiet line in the whispers tab, ctrl-l, nothing in chat)
  #[tokio::test]
  async fn a_sign_in_without_the_permission_connects_nothing_and_says_so_once() {
    let f = fake(NO_WHISPERS, 10, vec![], vec![]).await;
    let run = start(&f, true, off());
    let mut seen = Vec::new();
    let e = next(&run, &mut seen, |e| matches!(e, NetEvent::DeviceWhispers(_))).await;
    assert!(matches!(e, NetEvent::DeviceWhispers(Dev::NeedScope)));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(run.rx.try_recv().is_err(), "said once, not every look");
    assert_eq!((f.connects(), f.subscribes().len()), (0, 0));
    assert_eq!(
      f.http.lock().unwrap().iter().filter(|r| r.contains(" /validate")).count(),
      1,
      "asked at the pace of ask_again"
    );
  }

  // the permission lands (a new sign-in wakes the reader): it listens at once
  #[tokio::test]
  async fn a_new_sign_in_is_looked_at_at_once() {
    let f = fake(NO_WHISPERS, 10, vec![], vec![]).await;
    let run = start(&f, true, off());
    next(&run, &mut Vec::new(), |e| matches!(e, NetEvent::DeviceWhispers(Dev::NeedScope))).await;
    run.wake.notify_one();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(f.http.lock().unwrap().iter().filter(|r| r.contains(" /validate")).count(), 2);
  }

  // a heatsync login carries whispers: no socket at all
  #[tokio::test]
  async fn a_heatsync_login_leaves_the_socket_closed() {
    let f = fake(READS, 10, vec![vec![]], vec![]).await;
    let run = start(&f, true, Arc::new(true.into()));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((f.connects(), f.http.lock().unwrap().len()), (0, 0), "nothing asked of twitch");
    assert!(run.rx.try_recv().is_err(), "off was already so");
  }

  // no twitch sign-in at all (a kick-only person, or none): silent
  #[tokio::test]
  async fn no_twitch_sign_in_is_silent() {
    let f = fake(READS, 10, vec![vec![]], vec![]).await;
    let run = start(&f, false, off());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((f.connects(), f.http.lock().unwrap().len()), (0, 0));
    assert!(run.rx.try_recv().is_err());
  }

  // a heatsync login that lands while listening closes the socket (the server carries them from then on)
  #[tokio::test]
  async fn a_login_that_lands_while_listening_closes_the_socket() {
    let f = fake(READS, 10, vec![vec![Step::Silent]], vec![]).await;
    let account = off();
    let run = start(&f, true, account.clone());
    let mut seen = Vec::new();
    next(&run, &mut seen, is_listening).await;
    account.store(true, std::sync::atomic::Ordering::Relaxed);
    run.wake.notify_one();
    next(&run, &mut seen, |e| matches!(e, NetEvent::DeviceWhispers(Dev::Off))).await;
    assert_eq!(f.connects(), 1);
  }

  // a line that goes quiet past twitch's keepalive (and the slack) is dead: it is dialled again and subscribed again
  #[tokio::test]
  async fn a_silent_line_is_dialled_again() {
    let f = fake(READS, 1, vec![vec![Step::Silent], vec![Step::Say(whisper_frame("w-9", "back"))]], vec![]).await;
    let run = start(&f, true, off());
    let mut seen = Vec::new();
    let e = next(&run, &mut seen, |e| matches!(e, NetEvent::Whispers { .. })).await;
    assert_eq!(texts(e), ["back"]);
    assert_eq!((f.connects(), f.subscribes().len()), (2, 2));
  }

  // a line that closes, and a subscription twitch turns away for a moment (429), are tried again, slowly
  #[tokio::test]
  async fn a_dropped_line_and_a_busy_twitch_are_tried_again() {
    let f = fake(
      READS,
      10,
      vec![vec![Step::Close], vec![], vec![Step::Say(whisper_frame("w-3", "third"))]],
      vec![202, 429, 202],
    )
    .await;
    let run = start(&f, true, off());
    let e = next(&run, &mut Vec::new(), |e| matches!(e, NetEvent::Whispers { .. })).await;
    assert_eq!(texts(e), ["third"]);
    assert_eq!(f.connects(), 3);
  }

  // twitch's reconnect: the new line is welcomed first, the subscription comes along (no second one), and what the
  // old line still held is delivered
  #[tokio::test]
  async fn a_reconnect_moves_to_the_new_line_without_subscribing_again() {
    let again = json!({ "metadata": { "message_type": "session_reconnect" },
      "payload": { "session": { "reconnect_url": "{WS}2" } } });
    let f = fake(
      READS,
      10,
      vec![
        vec![Step::Say(again.to_string()), Step::Say(whisper_frame("w-4", "old"))],
        vec![Step::Say(whisper_frame("w-5", "moved"))],
      ],
      vec![],
    )
    .await;
    let run = start(&f, true, off());
    let mut seen = Vec::new();
    let a = next(&run, &mut seen, |e| matches!(e, NetEvent::Whispers { .. })).await;
    let b = next(&run, &mut seen, |e| matches!(e, NetEvent::Whispers { .. })).await;
    assert_eq!((texts(a), texts(b)), (vec!["old".to_string()], vec!["moved".to_string()]));
    assert_eq!((f.connects(), f.subscribes().len()), (2, 1));
  }

  // a revoked subscription is a lost permission
  #[tokio::test]
  async fn a_revocation_is_a_lost_permission() {
    let revoked = json!({ "metadata": { "message_type": "revocation" }, "payload": {} }).to_string();
    let f = fake(READS, 10, vec![vec![Step::Say(revoked)]], vec![]).await;
    let run = start(&f, true, off());
    next(&run, &mut Vec::new(), |e| matches!(e, NetEvent::DeviceWhispers(Dev::NeedScope))).await;
  }

  // a subscription twitch refuses for the permission (403) is the same
  #[tokio::test]
  async fn a_refused_subscription_is_a_missing_permission() {
    let f = fake(READS, 10, vec![vec![]], vec![403]).await;
    let run = start(&f, true, off());
    next(&run, &mut Vec::new(), |e| matches!(e, NetEvent::DeviceWhispers(Dev::NeedScope))).await;
  }

  // a reconnect address that is not the server dialled or twitch's own is never followed
  #[test]
  fn a_reconnect_address_is_followed_to_twitch_and_nowhere_else() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (k, _rx, _) = keep(Platform::Twitch, None);
    let r = Reader::new(http::sealed_builder().build().unwrap(), k, Ends::default(), pace(), || false);
    assert!(r.ours("wss://eventsub.wss.twitch.tv/ws?session=abc"));
    assert!(r.ours("wss://xyz.wss.twitch.tv/ws"));
    for bad in [
      "ws://eventsub.wss.twitch.tv/ws",
      "wss://evil.example/ws",
      "wss://x.wss.twitch.tv.evil.example/ws",
      "wss://x.wss.twitch.tv:8443/ws",
      "nope",
    ] {
      assert!(!r.ours(bad), "{bad}");
    }
  }
}
