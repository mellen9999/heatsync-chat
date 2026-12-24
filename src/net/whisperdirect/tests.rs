use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use futures_util::SinkExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::model::message::Platform;
use crate::net::device::testkit::{grant, keep};
use crate::util::time::now_ms;

type Asked = Arc<Mutex<Vec<String>>>;

// a local twitch: answers each request by its first line, and remembers all of it
async fn http_server(answer: fn(&str) -> (u16, String)) -> (String, Asked) {
  let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let origin = format!("http://{}", l.local_addr().unwrap());
  let asked: Asked = Arc::default();
  let log = asked.clone();
  tokio::spawn(async move {
    loop {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = vec![0u8; 8192];
      let mut n = 0;
      loop {
        n += s.read(&mut buf[n..]).await.unwrap();
        let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
        let want = head.split("content-length: ").nth(1).and_then(|r| r.split("\r\n").next()?.parse::<usize>().ok());
        if head.find("\r\n\r\n").is_some_and(|at| n >= at + 4 + want.unwrap_or(0)) {
          break;
        }
      }
      let req = String::from_utf8_lossy(&buf[..n]).into_owned();
      let (code, body) = answer(&req);
      log.lock().unwrap().push(req);
      let reply = format!(
        "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
      let _ = s.write_all(reply.as_bytes()).await;
    }
  });
  (origin, asked)
}

fn validate(scopes: &str) -> (u16, String) {
  (200, format!(r#"{{"client_id":"appidfromtwitch1","scopes":[{scopes}]}}"#))
}

fn good(req: &str) -> (u16, String) {
  match req.split(' ').nth(1).unwrap_or("") {
    p if p.starts_with("/validate") => validate(r#""chat:edit","user:manage:whispers""#),
    p if p.starts_with("/eventsub/subscriptions") => (202, "{}".into()),
    p if p.starts_with("/users?login=nobody") => (200, r#"{"data":[]}"#.into()),
    p if p.starts_with("/users") => (200, r#"{"data":[{"id":"42","display_name":"Zed"}]}"#.into()),
    _ => (204, String::new()),
  }
}

fn no_scope(_: &str) -> (u16, String) {
  validate(r#""chat:edit""#)
}

fn welcome(keepalive: u64) -> String {
  json!({ "metadata": { "message_type": "session_welcome", "message_id": "w" },
    "payload": { "session": { "id": "sess-1", "keepalive_timeout_seconds": keepalive } } })
  .to_string()
}

fn whisper(message_id: &str, whisper_id: &str, text: &str) -> String {
  json!({ "metadata": { "message_type": "notification", "message_id": message_id },
    "payload": { "subscription": { "type": TOPIC }, "event": {
      "from_user_id": "42", "from_user_login": "zed", "from_user_name": "Zed", "to_user_id": "7",
      "whisper_id": whisper_id, "whisper": { "text": text } } } })
  .to_string()
}

// a local eventsub: the n-th connection says the n-th script, then stays open
async fn ws_server(scripts: Vec<Vec<String>>) -> (String, Arc<Mutex<usize>>) {
  let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("ws://{}/ws", l.local_addr().unwrap());
  let count: Arc<Mutex<usize>> = Arc::default();
  let (seen, me) = (count.clone(), url.clone());
  tokio::spawn(async move {
    let mut scripts = scripts.into_iter();
    loop {
      let (s, _) = l.accept().await.unwrap();
      *seen.lock().unwrap() += 1;
      let script = scripts.next().unwrap_or_else(|| vec![welcome(30)]);
      let me = me.clone();
      tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(s).await.unwrap();
        for line in script {
          let _ = ws.send(Ws::text(line.replace("$URL", &me))).await;
        }
        while ws.next().await.is_some() {}
      });
    }
  });
  (url, count)
}

fn ends(ws: &str, http: &str) -> Ends {
  Ends {
    ws: ws.into(),
    helix: http.into(),
    id: http.into(),
    welcome: Duration::from_secs(2),
    grace: Duration::from_millis(100),
    retry: Duration::from_millis(5),
  }
}

fn client() -> reqwest::Client {
  let _ = rustls::crypto::ring::default_provider().install_default();
  reqwest::Client::new()
}

fn signed_in() -> (Keep, Receiver<NetEvent>, Out) {
  let (k, _, _) = keep(Platform::Twitch, Some(grant("access-token-1", now_ms() + 3_600_000)));
  let (tx, rx) = std::sync::mpsc::channel();
  (k, rx, Out::Pipe(tx))
}

#[derive(Default)]
struct Got {
  rows: Vec<String>,
  states: Vec<State>,
  said: Vec<String>,
}

// what came out until `done`, or five seconds
async fn until(rx: &Receiver<NetEvent>, done: impl Fn(&Got) -> bool) -> Got {
  let mut got = Got::default();
  for _ in 0..500 {
    while let Ok(e) = rx.try_recv() {
      match e {
        NetEvent::Whispers { items, live: true, epoch: None } => {
          got.rows.extend(items.iter().map(|w| format!("{}:{}", w.who.login, w.text)))
        }
        NetEvent::WhisperDirect(Some(s)) => got.states.push(s),
        NetEvent::Status(s) => got.said.push(s),
        _ => {}
      }
    }
    if done(&got) {
      break;
    }
    sleep(Duration::from_millis(10)).await;
  }
  got
}

fn start(ws: &str, http: &str) -> (tokio::task::JoinHandle<()>, Receiver<NetEvent>) {
  let (k, rx, out) = signed_in();
  (tokio::spawn(read(client(), ends(ws, http), k, out)), rx)
}

#[tokio::test]
async fn a_welcome_subscribes_and_a_notification_is_one_row_however_often_it_is_delivered() {
  let (http, asked) = http_server(good).await;
  let twice = whisper("m1", "id-1", "hi\u{7}there");
  let (ws, _) = ws_server(vec![vec![
    welcome(30),
    "not json".into(),
    json!({ "metadata": { "message_type": "notification" } }).to_string(),
    twice.clone(),
    twice,
    whisper("m2", "id-1", "hi again, same whisper"),
    whisper("m3", "id-3", "last"),
  ]])
  .await;
  let (task, rx) = start(&ws, &http);
  let got = until(&rx, |g| g.rows.iter().any(|r| r == "zed:last")).await;
  task.abort();
  assert_eq!(got.states, [State::Reading]);
  // same message id dropped here; the same whisper id under another one is dropped by the timeline
  assert_eq!(got.rows.len(), 3, "{:?}", got.rows);
  assert!(got.rows[0].starts_with("zed:hi") && !got.rows[0].contains('\u{7}'));
  let asked = asked.lock().unwrap();
  let sub = asked.iter().find(|r| r.starts_with("POST /eventsub/subscriptions")).expect("subscribed");
  assert!(sub.to_lowercase().contains("authorization: bearer access-token-1"));
  assert!(sub.to_lowercase().contains("client-id: appidfromtwitch1"));
  let body: Value = serde_json::from_str(sub.split("\r\n\r\n").nth(1).unwrap()).unwrap();
  assert_eq!(body["type"], TOPIC);
  assert_eq!(body["condition"]["user_id"], "7");
  assert_eq!(body["transport"], json!({ "method": "websocket", "session_id": "sess-1" }));
}

#[tokio::test]
async fn a_reconnect_frame_moves_to_the_new_socket_without_subscribing_again() {
  let (http, asked) = http_server(good).await;
  let moved = json!({ "metadata": { "message_type": "session_reconnect" }, "payload": { "session": { "reconnect_url": "$URL" } } });
  let (ws, count) =
    ws_server(vec![vec![welcome(30), moved.to_string()], vec![welcome(30), whisper("m1", "id-1", "after")]]).await;
  let (task, rx) = start(&ws, &http);
  let got = until(&rx, |g| !g.rows.is_empty()).await;
  task.abort();
  assert_eq!(got.rows, ["zed:after"]);
  assert_eq!(*count.lock().unwrap(), 2);
  let subs = asked.lock().unwrap().iter().filter(|r| r.starts_with("POST /eventsub")).count();
  assert_eq!(subs, 1);
}

#[tokio::test]
async fn silence_past_the_keepalive_reconnects_and_subscribes_again() {
  let (http, asked) = http_server(good).await;
  let (ws, count) = ws_server(vec![vec![welcome(1)], vec![welcome(30), whisper("m1", "id-1", "back")]]).await;
  let (task, rx) = start(&ws, &http);
  let got = until(&rx, |g| !g.rows.is_empty()).await;
  task.abort();
  assert_eq!(got.rows, ["zed:back"]);
  assert_eq!(*count.lock().unwrap(), 2);
  assert_eq!(asked.lock().unwrap().iter().filter(|r| r.starts_with("POST /eventsub")).count(), 2);
}

#[tokio::test]
async fn a_revocation_stops_the_reader_and_says_why() {
  let (http, _) = http_server(good).await;
  let revoked = json!({ "metadata": { "message_type": "revocation" }, "payload": {} }).to_string();
  let (ws, count) = ws_server(vec![vec![welcome(30), revoked]]).await;
  let (task, rx) = start(&ws, &http);
  timeout(Duration::from_secs(5), task).await.expect("stopped").unwrap();
  let got = until(&rx, |g| !g.said.is_empty()).await;
  assert_eq!(got.states, [State::Reading, State::NeedsScope]);
  assert_eq!(got.said, [t("net1.whisper.revoked")]);
  assert_eq!(*count.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_sign_in_without_the_permission_asks_for_it_and_opens_no_socket() {
  let (http, _) = http_server(no_scope).await;
  let (ws, count) = ws_server(vec![]).await;
  let (task, rx) = start(&ws, &http);
  timeout(Duration::from_secs(5), task).await.expect("stopped").unwrap();
  assert_eq!(until(&rx, |g| !g.states.is_empty()).await.states, [State::NeedsScope]);
  assert_eq!(*count.lock().unwrap(), 0);
  let (k, _, _) = signed_in();
  assert_eq!(send(&client(), &ends(&ws, &http), &k, "zed", None, "hi").await, Err(Fail::Scope));
}

#[tokio::test]
async fn a_send_looks_the_person_up_and_is_done_on_204() {
  let (http, asked) = http_server(good).await;
  let (k, _, _) = signed_in();
  let e = ends("ws://127.0.0.1:1", &http);
  let who = send(&client(), &e, &k, "Zed", None, "a \"quoted\" word").await.expect("sent");
  assert_eq!((&*who.id, &*who.login, &*who.name), ("42", "zed", "Zed"));
  let asked = asked.lock().unwrap().clone();
  let post = asked.last().unwrap();
  assert!(post.starts_with("POST /whispers?from_user_id=7&to_user_id=42 "), "{post}");
  assert_eq!(post.split("\r\n\r\n").nth(1).unwrap(), r#"{"message":"a \"quoted\" word"}"#);
  let missing = send(&client(), &e, &k, "nobody", None, "hi").await;
  assert_eq!(missing, Err(not_found("nobody")));
  assert_eq!(send(&client(), &e, &k, "bad/name", None, "hi").await, Err(not_found("bad/name")));
}

#[tokio::test]
async fn every_refusal_twitch_gives_a_send_is_said_in_plain_words() {
  fn refuse(req: &str) -> (u16, String) {
    if !req.starts_with("POST /whispers") {
      return good(req);
    }
    let code: u16 = req.split("to_user_id=").nth(1).and_then(|r| r.split(' ').next()?.parse().ok()).unwrap();
    match code {
      4011 => (401, r#"{"message":"Missing scope: user:manage:whispers"}"#.into()),
      c => (c, r#"{"message":"the sender does not have a verified phone number"}"#.into()),
    }
  }
  let (http, _) = http_server(refuse).await;
  let (k, _, _) = signed_in();
  let e = ends("ws://127.0.0.1:1", &http);
  let c = client();
  for (code, key) in [
    ("400", "net1.whisper.bad"),
    ("401", "net1.whisper.phone"),
    ("403", "net1.whisper.refused"),
    ("429", "net1.whisper.limit"),
  ] {
    let got = send(&c, &e, &k, "zed", Some(code.into()), "hi").await;
    assert_eq!(got, Err(Fail::Other(t(key).into())), "{code}");
  }
  assert_eq!(send(&c, &e, &k, "zed", Some("404".into()), "hi").await, Err(not_found("zed")));
  assert_eq!(send(&c, &e, &k, "zed", Some("4011".into()), "hi").await, Err(Fail::Scope));
  assert!(matches!(send(&c, &e, &k, "zed", Some("503".into()), "hi").await, Err(Fail::Other(_))));
}

#[test]
fn a_frame_or_a_move_that_is_not_right_is_nothing() {
  let bad_session = welcome(30).replace("sess-1", "a b\\n");
  for bad in ["", "[]", "{}", r#"{"metadata":{"message_type":"nope"}}"#, &bad_session] {
    assert_eq!(frame(bad), None, "{bad}");
  }
  let ev = serde_json::from_str::<Value>(&whisper("m", "i", "x")).unwrap()["payload"]["event"].clone();
  assert!(row(&ev, "7").is_some());
  assert!(row(&ev, "8").is_none(), "not to us");
  let from = "wss://eventsub.wss.twitch.tv/ws";
  assert!(may_follow("wss://cell-a.eventsub.wss.twitch.tv/ws?x=1", from));
  for bad in ["wss://twitch.tv.example.com/ws", "ws://eventsub.wss.twitch.tv/ws", "wss://example.com/ws", "junk"] {
    assert!(!may_follow(bad, from), "{bad}");
  }
}
