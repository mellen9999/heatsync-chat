// the boot handshake: irc connects once, after the session's first identity answer
use super::*;
use futures_util::{SinkExt, StreamExt};

// a local stand-in for twitch: counts sockets, hands each one's PASS line to the test
async fn fake_twitch() -> (String, mpsc::UnboundedReceiver<String>) {
  fake(Mode::Pings).await
}

#[derive(Clone, Copy)]
enum Mode {
  // pings the client every 30s (twitch's way); never answers its pings
  Pings,
  // reads and says nothing: a dead line
  Silent,
  // like Pings, and hands each PONG it gets back to the test
  Polite,
  // answers every PING with a PONG, and says nothing else
  Pongs,
  // like Pings, and says this one line once the hello has landed
  Says(&'static str),
}

async fn fake(mode: Mode) -> (String, mpsc::UnboundedReceiver<String>) {
  let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("ws://{}", l.local_addr().unwrap());
  let (tx, rx) = mpsc::unbounded_channel();
  tokio::spawn(async move {
    loop {
      let Ok((s, _)) = l.accept().await else { return };
      let tx = tx.clone();
      tokio::spawn(async move {
        let Ok(mut ws) = tokio_tungstenite::accept_async(s).await else { return };
        // pings keep the client from calling the line quiet while the test clock runs ahead
        let mut ping = interval(Duration::from_secs(30));
        loop {
          tokio::select! {
            m = ws.next() => {
              let Some(Ok(Ws::Text(m))) = m else { return };
              if let Some(p) = m.lines().find(|l| l.starts_with("PASS ")) {
                let _ = tx.send(p.to_owned());
              }
              if let Mode::Says(line) = mode
                && m.lines().any(|l| l.starts_with("NICK "))
                && ws.send(Ws::text(line)).await.is_err()
              {
                return;
              }
              if matches!(mode, Mode::Polite) && m.starts_with("PONG") {
                let _ = tx.send(m.to_string());
              }
              if matches!(mode, Mode::Pongs) && m.starts_with("PING") && ws.send(Ws::text("PONG :tmi.twitch.tv")).await.is_err() {
                return;
              }
            }
            _ = ping.tick(), if matches!(mode, Mode::Pings | Mode::Polite | Mode::Says(_)) => {
              if ws.send(Ws::text("PING :tmi.twitch.tv")).await.is_err() {
                return;
              }
            }
          }
        }
      });
    }
  });
  (url, rx)
}

fn boot(url: String) -> (mpsc::UnboundedSender<Cmd>, std::sync::mpsc::Receiver<super::super::NetEvent>) {
  let (tx, rx) = mpsc::unbounded_channel();
  let (stx, _srx) = mpsc::unbounded_channel();
  let (otx, orx) = std::sync::mpsc::channel();
  tokio::spawn(run_at_owned(url, rx, stx, Out::Pipe(otx)));
  (tx, orx)
}

async fn run_at_owned(
  url: String,
  rx: mpsc::UnboundedReceiver<Cmd>,
  sess: mpsc::UnboundedSender<super::super::session::Cmd>,
  out: Out,
) {
  let _ = rustls::crypto::ring::default_provider().install_default();
  run_at(&url, rx, sess, reqwest::Client::new(), out).await
}

fn statuses(rx: &std::sync::mpsc::Receiver<super::super::NetEvent>) -> Vec<String> {
  rx.try_iter()
    .filter_map(|e| match e {
      super::super::NetEvent::Status(s) => Some(s),
      _ => None,
    })
    .collect()
}

fn creds() -> Option<Creds> {
  Some(Creds { token: "tok".into(), nick: "me".into() })
}

#[tokio::test(start_paused = true)]
async fn a_logged_in_boot_connects_once_signed_in_and_never_read_only() {
  let (url, mut socks) = fake_twitch().await;
  let (tx, out) = boot(url);
  tx.send(Cmd::Join("fo_one".into())).unwrap();
  tx.send(Cmd::Login(creds())).unwrap();
  assert_eq!(socks.recv().await.unwrap(), "PASS oauth:tok");
  sleep(Duration::from_secs(3)).await;
  assert!(socks.try_recv().is_err(), "one socket, not an anonymous one first");
  assert!(statuses(&out).is_empty(), "a clean first connect, signed in, is a quiet success and says nothing");
}

// the line that says twitch was down is closed by the one that says it is back: a reconnect after a drop says so
#[tokio::test(start_paused = true)]
async fn a_reconnect_after_a_drop_says_twitch_is_back() {
  let (url, mut socks) = fake(Mode::Silent).await;
  let (tx, out) = boot(url);
  tx.send(Cmd::Login(creds())).unwrap();
  assert_eq!(socks.recv().await.unwrap(), "PASS oauth:tok");
  assert!(!statuses(&out).iter().any(|s| s == t("net1.irc.connected")), "nothing at the first connect");
  assert_eq!(socks.recv().await.unwrap(), "PASS oauth:tok", "a second socket");
  let said = statuses(&out);
  assert!(said.iter().any(|s| s == t("net1.irc.quiet")), "{said:?}");
  assert!(said.iter().any(|s| s == t("net1.irc.connected")), "{said:?}");
}

#[tokio::test(start_paused = true)]
async fn a_logged_out_boot_says_read_only_once() {
  let (url, mut socks) = fake_twitch().await;
  let (tx, out) = boot(url);
  tx.send(Cmd::Login(None)).unwrap();
  assert_eq!(socks.recv().await.unwrap(), "PASS SCHMOOPIIE");
  // the session's later "still anonymous" is no reason to reconnect
  tx.send(Cmd::Login(None)).unwrap();
  sleep(Duration::from_secs(3)).await;
  assert!(socks.try_recv().is_err());
  assert_eq!(statuses(&out), vec![t("net1.irc.connected_ro").to_owned()]);
}

#[tokio::test(start_paused = true)]
async fn a_stalled_session_still_connects_read_only_after_the_deadline() {
  let (url, mut socks) = fake_twitch().await;
  let (_tx, out) = boot(url);
  sleep(BOOT_WAIT - Duration::from_secs(1)).await;
  assert!(socks.try_recv().is_err(), "still waiting for the session");
  assert_eq!(socks.recv().await.unwrap(), "PASS SCHMOOPIIE");
  assert_eq!(statuses(&out), vec![t("net1.irc.connected_ro").to_owned()]);
}

#[tokio::test(start_paused = true)]
async fn a_boot_login_lands_before_the_first_connect_so_nothing_is_lost_or_caught_up() {
  let (tx, mut rx) = mpsc::unbounded_channel();
  let mut chans = BTreeSet::new();
  let mut c = None;
  let (otx, _orx) = std::sync::mpsc::channel();
  tx.send(Cmd::Join("fo_one".into())).unwrap();
  tx.send(Cmd::Login(creds())).unwrap();
  assert!(boot_wait(&mut rx, &mut chans, &mut c, &Out::Pipe(otx), BOOT_WAIT).await);
  assert!(c.is_some() && chans.contains("fo_one"), "identity and joins are in before the first connect");
}

// the outage test: the network went and the socket never said so. before, 4 minutes; now the quiet
// line is dropped at ~50s and a second socket opens after the backoff
#[tokio::test(start_paused = true)]
async fn a_silent_socket_is_dropped_and_reopened_within_a_minute() {
  let (url, mut socks) = fake(Mode::Silent).await;
  let (tx, out) = boot(url);
  tx.send(Cmd::Login(None)).unwrap();
  assert_eq!(socks.recv().await.unwrap(), "PASS SCHMOOPIIE");
  let t0 = Instant::now();
  assert_eq!(socks.recv().await.unwrap(), "PASS SCHMOOPIIE", "a second socket");
  let waited = t0.elapsed();
  assert!(waited >= Duration::from_secs(45), "not before the 45s limit: {waited:?}");
  assert!(waited <= Duration::from_secs(60), "{waited:?}");
  let said = statuses(&out);
  assert!(said.iter().any(|s| s == t("net1.irc.quiet")), "{said:?}");
}

// real milliseconds that hold the paused clock still (it does not run ahead while a blocking job is out), so
// loopback traffic lands first
async fn real_wait(ms: u64) {
  tokio::task::spawn_blocking(move || std::thread::sleep(Duration::from_millis(ms))).await.unwrap();
}

// the clock moves a second at a time, and each second waits (in real time, which holds the paused clock
// still) for the loopback answer to land: a PING and its PONG are a round trip the test clock cannot skip
#[tokio::test(start_paused = true)]
async fn a_socket_that_answers_pings_is_never_dropped() {
  let (url, mut socks) = fake(Mode::Pongs).await;
  let (tx, out) = boot(url);
  tx.send(Cmd::Login(None)).unwrap();
  // the connect is real traffic too: hold the clock until the hello has landed
  real_wait(200).await;
  assert_eq!(socks.recv().await.unwrap(), "PASS SCHMOOPIIE");
  for _ in 0..300 {
    tokio::time::advance(Duration::from_secs(1)).await;
    real_wait(2).await;
  }
  let more = socks.try_recv();
  assert!(more.is_err(), "still the one socket after five silent minutes: {more:?} {:?}", statuses(&out));
  assert_eq!(statuses(&out), vec![t("net1.irc.connected_ro").to_owned()]);
}

// the server's own PING is answered at once, and counts as the line being alive
#[tokio::test(start_paused = true)]
async fn twitchs_own_pings_stay_answered_and_keep_the_line_up() {
  let (url, mut socks) = fake(Mode::Polite).await;
  let (tx, _out) = boot(url);
  tx.send(Cmd::Login(None)).unwrap();
  assert_eq!(socks.recv().await.unwrap(), "PASS SCHMOOPIIE");
  assert_eq!(socks.recv().await.unwrap(), "PONG :tmi.twitch.tv", "its PING gets its PONG");
  sleep(Duration::from_secs(600)).await;
  while let Ok(l) = socks.try_recv() {
    assert!(l.starts_with("PONG"), "no second socket, only answers: {l}");
  }
}

fn said_lines(rx: &std::sync::mpsc::Receiver<super::super::NetEvent>) -> Vec<(Box<str>, String)> {
  rx.try_iter()
    .filter_map(|e| match e {
      super::super::NetEvent::Chat(ch, Chat::Msg(m)) if m.kind.said() => Some((ch, format!("{}: {}", m.login, m.body))),
      _ => None,
    })
    .collect()
}

// twitch hands a logged-in connection the lines of every other chatter, and of your own login sent from another
// connection (your phone, the extension, the terminal app): all of them reach the app
#[tokio::test(start_paused = true)]
async fn a_logged_in_socket_hands_up_your_own_line_from_another_connection() {
  const PHONE: &str = "@id=p1;display-name=Me;user-id=1 :me!me@me.tmi.twitch.tv PRIVMSG #fo_one :from my phone\r\n@id=p2;display-name=Bob;user-id=2 :bob!bob@bob.tmi.twitch.tv PRIVMSG #fo_one :hi";
  let (url, _socks) = fake(Mode::Says(PHONE)).await;
  let (tx, out) = boot(url);
  tx.send(Cmd::Join("fo_one".into())).unwrap();
  tx.send(Cmd::Login(creds())).unwrap();
  real_wait(300).await;
  assert_eq!(
    said_lines(&out),
    [("fo_one".into(), "me: from my phone".to_owned()), ("fo_one".into(), "bob: hi".to_owned())]
  );
}
