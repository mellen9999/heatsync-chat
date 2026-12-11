// filing an emote ticket (shared/emote-ticket.ts): a person who sends with no heatsync account files the picks of a
// line with heatsync first (`POST /api/emote-tickets`, no login, no Origin), and the line goes out with the number it
// gets back. every other heatsync app reads the line, asks for the picks, and draws them (net::tickets reads them).
// a person who sent no pick still says hello once a day per name: a ticket with no picks, so their name wears the [H]
// mark. never blocks and never fails a line: no answer in `WAIT`, a refusal or an odd reply sends it plain
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::watch;

use super::{ORIGIN, http};
use crate::store;
use crate::util::time::{now_ms, utc_day};

// the ext's register cap (emote-ticket-send.js TICKET_REGISTER_MS): a cold lookup is ~0.6s
pub const WAIT: Duration = Duration::from_millis(1500);
// a ticket for the same picks is reused this long (the server holds one two hours)
const KEEP: Duration = Duration::from_secs(90 * 60);
const MAX_REFS: usize = 40;
const MAX_REPLY: usize = 4 << 10;
// sends remembered, and names kept in the hello file
const MAX_SENDS: usize = 32;
const MAX_HELLOS: usize = 12;
const HELLO: &str = "hello";
// tickets are 3 base-240 digits
const SPACE: u32 = 240 * 240 * 240;

// one pick: the word, and which emote it is on which provider
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
  pub name: Box<str>,
  pub provider: &'static str,
  pub id: String,
}

// what a send asks to be filed: its picks, and the names it goes out as ("twitch:mellen"), for the daily hello
#[derive(Debug)]
pub struct Ask {
  pub send: Box<str>,
  pub picks: Vec<Pick>,
  pub who: Vec<Box<str>>,
}

fn hex(id: &str, lo: usize, hi: usize) -> bool {
  (lo..=hi).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn id_ok(provider: &str, id: &str) -> bool {
  match provider {
    // the server's own shapes (message-emote-refs.ts ID_RE)
    "7tv" => hex(id, 24, 24) || (id.len() == 26 && id.bytes().all(|b| b.is_ascii_alphanumeric())),
    "bttv" => hex(id, 24, 24),
    "ffz" => (1..=9).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()),
    "hs" => hex(id, 8, 64),
    _ => false,
  }
}

// the emote a picture address names: its provider and id. none = not one the server could vouch for
pub fn ref_of(url: &str) -> Option<(&'static str, String)> {
  let rest = url.strip_prefix("https://")?;
  let (host, path) = rest.split_once('/')?;
  let seg = |p: &str| p.split(['/', '.', '?']).next().map(str::to_owned);
  let (provider, id) = match host {
    "cdn.7tv.app" => ("7tv", seg(path.strip_prefix("emote/")?)?),
    "cdn.betterttv.net" => ("bttv", seg(path.strip_prefix("emote/")?)?),
    "cdn.frankerfacez.com" => ("ffz", seg(path.strip_prefix("emote/")?)?),
    "cdn.heatsync.org" => ("hs", seg(path.strip_prefix("e/")?)?),
    "heatsync.org" => ("hs", seg(path.strip_prefix("e/hs/")?)?),
    _ => return None,
  };
  id_ok(provider, &id).then_some((provider, id))
}

// the request body: the picks, or a hello. a name is a word, so it is only ever a key, never text
fn body(picks: &[Pick], hello: bool) -> String {
  if hello {
    return json!({ "refs": {}, "hello": true }).to_string();
  }
  let refs: serde_json::Map<String, Value> =
    picks.iter().take(MAX_REFS).map(|p| (p.name.to_string(), json!({ "p": p.provider, "id": p.id }))).collect();
  json!({ "refs": refs }).to_string()
}

// `{ id }` as a ticket number, base 36
fn parse_id(v: &Value) -> Option<u32> {
  let id = v.get("id")?.as_str()?;
  if id.is_empty() || id.len() > 5 || !id.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase()) {
    return None;
  }
  u32::from_str_radix(id, 36).ok().filter(|n| *n < SPACE)
}

async fn file(client: &reqwest::Client, origin: &str, body: String) -> Option<u32> {
  // no Origin header: reqwest sends none, and the server takes a request with a json body and none from a native
  // app (it refuses a browser page it does not know)
  let r = client
    .post(format!("{origin}/api/emote-tickets"))
    .header("content-type", "application/json")
    .timeout(WAIT)
    .body(body)
    .send()
    .await
    .ok()?;
  if r.status().as_u16() != 201 {
    return None;
  }
  parse_id(&http::read_json(r, MAX_REPLY).await.ok()?)
}

// the day each name last said hello, on disk so a restart does not say it again
type Stamps = HashMap<String, String>;

fn stamps() -> Stamps {
  store::read_capped(HELLO, 4 << 10).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn due(who: &[Box<str>], stamps: &Stamps, today: &str) -> bool {
  who.iter().any(|w| stamps.get(&**w).is_none_or(|d| d != today))
}

// every name this line went as has said hello today; the newest few days are kept
fn stamped(mut stamps: Stamps, who: &[Box<str>], today: &str) -> Stamps {
  for w in who {
    stamps.insert(w.to_string(), today.to_owned());
  }
  if stamps.len() > MAX_HELLOS {
    let mut all: Vec<(String, String)> = stamps.into_iter().collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    all.truncate(MAX_HELLOS);
    stamps = all.into_iter().collect();
  }
  stamps
}

type Slot = watch::Receiver<Option<Option<u32>>>;

#[derive(Default)]
struct Book {
  sends: HashMap<Box<str>, Slot>,
  order: VecDeque<Box<str>>,
  // the same picks again: the number already got
  tickets: HashMap<String, (Instant, u32)>,
}

// the tickets of the sends in flight, by send id: a leg of the send asks here, and waits no longer than `WAIT`
#[derive(Clone, Default)]
pub struct Mints(Arc<Mutex<Book>>);

impl Mints {
  fn book(&self) -> std::sync::MutexGuard<'_, Book> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }

  pub fn start(&self, client: reqwest::Client, ask: Ask) {
    self.start_at(client, ORIGIN, ask);
  }

  fn start_at(&self, client: reqwest::Client, origin: &str, ask: Ask) {
    let (tx, rx) = watch::channel(None);
    {
      let mut b = self.book();
      b.sends.insert(ask.send.clone(), rx);
      b.order.push_back(ask.send.clone());
      while b.order.len() > MAX_SENDS {
        if let Some(old) = b.order.pop_front() {
          b.sends.remove(&old);
        }
      }
    }
    let (me, origin) = (self.clone(), origin.to_owned());
    tokio::spawn(async move {
      let _ = tx.send(Some(me.ticket_for(&client, &origin, &ask).await));
    });
  }

  async fn ticket_for(&self, client: &reqwest::Client, origin: &str, ask: &Ask) -> Option<u32> {
    let today = utc_day(now_ms());
    let held = stamps();
    let hello = ask.picks.is_empty();
    if hello && !due(&ask.who, &held, &today) {
      return None;
    }
    let body = body(&ask.picks, hello);
    let cached = self.book().tickets.get(&body).filter(|(at, _)| at.elapsed() < KEEP).map(|t| t.1);
    let n = match cached {
      Some(n) => n,
      None => {
        let n = file(client, origin, body.clone()).await?;
        let mut b = self.book();
        if b.tickets.len() >= MAX_SENDS {
          b.tickets.clear();
        }
        b.tickets.insert(body, (Instant::now(), n));
        n
      }
    };
    // a ticket in hand counts as the day's hello, with picks or without
    let next = stamped(held, &ask.who, &today);
    if let Ok(s) = serde_json::to_string(&next) {
      let _ = store::write(HELLO, &s);
    }
    Some(n)
  }

  // the ticket of this send: none when it filed none, or could not in time
  pub async fn ticket(&self, send: &str) -> Option<u32> {
    let mut rx = self.book().sends.get(send)?.clone();
    tokio::time::timeout(WAIT + Duration::from_millis(250), async {
      loop {
        if let Some(done) = *rx.borrow_and_update() {
          return done;
        }
        if rx.changed().await.is_err() {
          return None;
        }
      }
    })
    .await
    .unwrap_or(None)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  fn pick(name: &str, provider: &'static str, id: &str) -> Pick {
    Pick { name: name.into(), provider, id: id.into() }
  }

  #[test]
  fn a_picture_address_names_its_emote_and_nothing_else_does() {
    for (url, want) in [
      ("https://cdn.7tv.app/emote/01F6MQ33FG000FFJ97ZB8MWDFB/1x.webp", Some(("7tv", "01F6MQ33FG000FFJ97ZB8MWDFB"))),
      ("https://cdn.7tv.app/emote/60ae958e229664e8667aea38/4x.avif", Some(("7tv", "60ae958e229664e8667aea38"))),
      ("https://cdn.frankerfacez.com/emote/128054/animated/1", Some(("ffz", "128054"))),
      ("https://cdn.betterttv.net/emote/54fa8f1401e468494b85b537/1x.webp", Some(("bttv", "54fa8f1401e468494b85b537"))),
      ("https://cdn.heatsync.org/e/abcdef0123456789.webp", Some(("hs", "abcdef0123456789"))),
      ("https://heatsync.org/e/hs/abcdef0123456789", Some(("hs", "abcdef0123456789"))),
      // not an id the server vouches for, not a host it knows, not https
      ("https://cdn.heatsync.org/e/abc.webp", None),
      ("https://cdn.7tv.app/emote/short/1x.webp", None),
      ("https://cdn.frankerfacez.com/emote/12345678901/1", None),
      ("https://evil.example/emote/128054/1", None),
      ("http://cdn.7tv.app/emote/60ae958e229664e8667aea38/1x.webp", None),
      ("https://cdn.7tv.app/", None),
    ] {
      assert_eq!(ref_of(url), want.map(|(p, i)| (p, i.to_owned())), "{url}");
    }
  }

  #[test]
  fn the_body_is_the_picks_by_word_or_a_hello_and_never_a_url() {
    let b: Value = serde_json::from_str(&body(&[pick("KEKW", "7tv", "60ae958e229664e8667aea38")], false)).unwrap();
    assert_eq!(b, json!({ "refs": { "KEKW": { "p": "7tv", "id": "60ae958e229664e8667aea38" } } }));
    let b: Value = serde_json::from_str(&body(&[], true)).unwrap();
    assert_eq!(b, json!({ "refs": {}, "hello": true }));
    // a word that is a json-ish name stays a key
    let b = body(&[pick("__proto__", "ffz", "1")], false);
    assert!(b.contains(r#""__proto__":{"#) && !b.contains("url"), "{b}");
    let many: Vec<Pick> = (0..60).map(|i| pick(&format!("e{i}"), "ffz", "1")).collect();
    let b: Value = serde_json::from_str(&body(&many, false)).unwrap();
    assert_eq!(b["refs"].as_object().unwrap().len(), MAX_REFS, "the server takes at most 40");
  }

  #[test]
  fn the_server_answer_is_a_ticket_number_or_nothing() {
    assert_eq!(parse_id(&json!({ "id": "9ix" })), Some(12345));
    assert_eq!(parse_id(&json!({ "id": "0" })), Some(0));
    assert_eq!(parse_id(&json!({ "id": "88anz" })), Some(13_823_999));
    for bad in [
      json!({ "id": "88ao0" }),
      json!({ "id": "" }),
      json!({ "id": "ABC" }),
      json!({ "id": 5 }),
      json!({}),
      json!({ "id": "zzzzzz" }),
    ] {
      assert_eq!(parse_id(&bad), None, "{bad}");
    }
  }

  #[test]
  fn a_name_says_hello_once_a_day() {
    let who: Vec<Box<str>> = vec!["twitch:mellen".into(), "kick:mellen".into()];
    let mut s = Stamps::new();
    assert!(due(&who, &s, "2026-12-11"));
    s = stamped(s, &who[..1], "2026-12-11");
    assert!(due(&who, &s, "2026-12-11"), "kick has not said it");
    s = stamped(s, &who, "2026-12-11");
    assert!(!due(&who, &s, "2026-12-11"));
    assert!(due(&who, &s, "2026-12-12"), "a new day");
    // only the newest few are kept
    let many: Vec<Box<str>> = (0..20).map(|i| format!("twitch:n{i}").into()).collect();
    assert_eq!(stamped(Stamps::new(), &many, "2026-12-11").len(), MAX_HELLOS);
  }

  // a one-shot local heatsync: the origin, and what its one request said
  async fn serve(
    status: &'static str,
    body: &'static str,
    delay: Duration,
  ) -> (String, tokio::task::JoinHandle<String>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let task = tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = vec![0u8; 4096];
      let n = s.read(&mut buf).await.unwrap();
      tokio::time::sleep(delay).await;
      let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
      let _ = s.write_all(reply.as_bytes()).await;
      String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    (origin, task)
  }

  fn ask(send: &str, picks: Vec<Pick>, who: &str) -> Ask {
    Ask { send: send.into(), picks, who: vec![who.into()] }
  }

  #[tokio::test]
  async fn picks_are_filed_without_an_origin_and_the_send_gets_its_ticket() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (origin, req) = serve("201 Created", r#"{"id":"9ix"}"#, Duration::ZERO).await;
    let m = Mints::default();
    m.start_at(
      reqwest::Client::new(),
      &origin,
      ask("s1", vec![pick("KEKW", "7tv", "60ae958e229664e8667aea38")], "twitch:mt1"),
    );
    assert_eq!(m.ticket("s1").await, Some(12345));
    let sent = req.await.unwrap().to_lowercase();
    assert!(sent.starts_with("post /api/emote-tickets "), "{sent}");
    assert!(sent.contains("content-type: application/json") && !sent.contains("\r\norigin:"), "{sent}");
    assert!(sent.contains(r#""kekw":{"#) || sent.contains(r#""KEKW":{"#) || sent.contains("kekw"), "{sent}");
    assert_eq!(m.ticket("never-asked").await, None);
  }

  // the line is never held for the server: a slow one, a refusal and a junk answer all leave it plain
  #[tokio::test]
  async fn a_server_that_is_slow_refuses_or_babbles_sends_the_line_plain() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let p = || vec![pick("KEKW", "7tv", "60ae958e229664e8667aea38")];
    let m = Mints::default();
    let (origin, _) = serve("201 Created", r#"{"id":"9ix"}"#, Duration::from_secs(5)).await;
    let t = Instant::now();
    m.start_at(reqwest::Client::new(), &origin, ask("slow", p(), "twitch:mt2"));
    assert_eq!(m.ticket("slow").await, None);
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    for (name, status, body) in [
      ("no", "429 Too Many Requests", r#"{"error":"busy"}"#),
      ("junk", "201 Created", "<html>"),
      ("big", "201 Created", r#"{"id":"zzzzzz"}"#),
    ] {
      let (origin, _) = serve(status, body, Duration::ZERO).await;
      m.start_at(
        reqwest::Client::new(),
        &origin,
        ask(name, vec![pick("A1", "ffz", &format!("{}", name.len()))], "twitch:mt3"),
      );
      assert_eq!(m.ticket(name).await, None, "{name}");
    }
  }

  #[tokio::test]
  async fn the_same_picks_are_not_filed_twice() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let m = Mints::default();
    let (origin, _) = serve("201 Created", r#"{"id":"9ix"}"#, Duration::ZERO).await;
    let p = || vec![pick("Same", "ffz", "777")];
    m.start_at(reqwest::Client::new(), &origin, ask("a", p(), "twitch:mt4"));
    assert_eq!(m.ticket("a").await, Some(12345));
    // nothing listens now: a second filing would fail, the held ticket answers
    m.start_at(reqwest::Client::new(), "http://127.0.0.1:1", ask("b", p(), "twitch:mt4"));
    assert_eq!(m.ticket("b").await, Some(12345));
  }

  #[tokio::test]
  async fn a_name_that_already_said_hello_today_files_nothing_and_a_new_one_files_a_hello() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let m = Mints::default();
    let (origin, req) = serve("201 Created", r#"{"id":"1"}"#, Duration::ZERO).await;
    m.start_at(reqwest::Client::new(), &origin, ask("h1", vec![], "twitch:hello-man"));
    assert_eq!(m.ticket("h1").await, Some(1));
    assert!(req.await.unwrap().contains(r#""hello":true"#));
    // said today: no request at all (nothing listens)
    m.start_at(reqwest::Client::new(), "http://127.0.0.1:1", ask("h2", vec![], "twitch:hello-man"));
    assert_eq!(m.ticket("h2").await, None);
  }
}
