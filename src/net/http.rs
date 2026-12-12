// the one place a network body or socket frame gets its size cap. every server byte is hostile:
// nothing reads `.bytes()` / `.json()` / `.text()` unbounded, nothing opens a ws on tungstenite's 64MiB default
use crate::i18n::t;
use serde_json::Value;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

// a line heatsync did not take: what to tell, and whether it provably never went out (so its words can go
// back in the box). a 5xx or a drop after connecting may well be in chat: not unsent
#[derive(Debug)]
pub struct Refused {
  pub why: String,
  pub unsent: bool,
  // the account has to be linked, or linked again: a known state of the login, not this line turned down
  pub link: bool,
}

// a failed request for the screen: plain words, the technical reason goes to stderr
pub fn offline(what: &str, why: impl std::fmt::Display) -> String {
  eprintln!("{what}: {why}");
  crate::i18n::f("net2.http.offline", &[("what", what)])
}

// where a heatsync 401 is told: the login check (session.rs), which runs once a minute at most and only while
// signed in. set once when the net starts; the calls that only return words (no typed failure) report here
static LAPSE: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<super::session::Cmd>> = std::sync::OnceLock::new();

pub fn on_lapse(tx: tokio::sync::mpsc::UnboundedSender<super::session::Cmd>) {
  let _ = LAPSE.set(tx);
}

// a heatsync call answered `status`: a 401 means our login may be dead (never for twitch/kick/youtube's own 401)
pub fn lapsed(status: u16) {
  if status == 401
    && let Some(tx) = LAPSE.get()
  {
    let _ = tx.send(super::session::Cmd::Unauthorized);
  }
}

// an http status as a short, plain sentence for the screen (when the server gave no words of its own)
pub fn plain_status(code: u16) -> String {
  match code {
    401 => t("net2.http.logged_out").into(),
    403 => t("net2.http.said_no").into(),
    429 => t("net2.http.slow_bit").into(),
    500.. => t("net2.http.trouble").into(),
    _ => t("net2.http.failed").into(),
  }
}

// what the server said, in our words. its text is hostile and often a code or a developer sentence
// ("Rate limit exceeded", "invalid_params"): the ones it sends often get our copy, the rest come out
// lowercase, one line, no trailing period, at most 100 chars
pub fn server_words(raw: &str) -> String {
  let clean: String = crate::util::strip(raw).take(100).collect();
  let low = clean.trim().to_lowercase().replace('_', " ").replace('’', "'");
  let low = low.trim_end_matches('.').trim_end();
  let has = |ks: &[&str]| ks.iter().any(|k| low.contains(k));
  if low.is_empty() {
    String::new()
  } else if has(&["rate limit", "too many", "slow down"]) {
    t("net2.http.slow_minute").into()
  } else if has(&["unauthorized", "login required", "not authenticated", "invalid session", "no twitch token"]) {
    t("net2.http.logged_out").into()
  } else if has(&["not linked"]) {
    t("net2.http.link_first").into()
  } else if has(&["not a member", "not moderator", "not a moderator"]) {
    t("net2.http.not_mod").into()
  } else if has(&[
    "internal server error",
    "upstream error",
    "unavailable",
    "health check",
    "query failed",
    "search failed",
    "busy",
  ]) || low.starts_with("failed to")
  {
    t("net2.http.trouble").into()
  } else if low.starts_with("invalid") || low.starts_with("bad ") {
    t("net2.http.bad_input").into()
  } else if low.contains("not found") {
    t("net2.http.not_found").into()
  } else {
    low.to_owned()
  }
}

// a server answered 429: nothing that retries asks again before its Retry-After (a second when it names none,
// never more than five minutes). one clock for every host: a rationed server is told no louder by a crowd
static COOL_UNTIL: AtomicI64 = AtomicI64::new(0);
const COOL_MAX_S: u64 = 300;

// call on every answer from a fetch that may be retried
pub fn slowed(r: &reqwest::Response) {
  slowed_in(&COOL_UNTIL, r, crate::util::time::now_ms());
}

fn slowed_in(clock: &AtomicI64, r: &reqwest::Response, now: i64) {
  if r.status() != reqwest::StatusCode::TOO_MANY_REQUESTS {
    return;
  }
  let secs =
    r.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
  clock.fetch_max(now.saturating_add(secs.unwrap_or(1).clamp(1, COOL_MAX_S) as i64 * 1000), Ordering::Relaxed);
}

// how much longer a retry waits for the server's sake
pub fn cool_left() -> Duration {
  left(&COOL_UNTIL, crate::util::time::now_ms())
}

fn left(clock: &AtomicI64, now: i64) -> Duration {
  Duration::from_millis((clock.load(Ordering::Relaxed) - now).max(0) as u64)
}

// the body whatever its status (callers that read an error body), abandoned as soon as it passes `max`
pub async fn read(mut r: reqwest::Response, max: usize) -> Result<Vec<u8>, String> {
  if r.content_length().is_some_and(|n| n > max as u64) {
    return Err("too large".into());
  }
  let mut out = Vec::new();
  while let Some(c) = r.chunk().await.map_err(|e| e.to_string())? {
    if out.len() + c.len() > max {
      return Err("too large".into());
    }
    out.extend_from_slice(&c);
  }
  Ok(out)
}

// `read` as json, any status
pub async fn read_json(r: reqwest::Response, max: usize) -> Result<Value, String> {
  serde_json::from_slice(&read(r, max).await?).map_err(|e| e.to_string())
}

// a successful body, abandoned as soon as it passes `max` (a hostile host can't make us buffer it all)
pub async fn capped(res: Result<reqwest::Response, reqwest::Error>, max: usize) -> Result<Vec<u8>, String> {
  let r = res.map_err(|e| e.to_string())?;
  slowed(&r);
  if !r.status().is_success() {
    return Err(format!("http {}", r.status().as_u16()));
  }
  read(r, max).await
}

pub async fn capped_json(res: Result<reqwest::Response, reqwest::Error>, max: usize) -> Result<Value, String> {
  serde_json::from_slice(&capped(res, max).await?).map_err(|e| e.to_string())
}

const MAX_REDIRECTS: usize = 5;

// a redirect is followed only over https and only so far: a hostile reply can't bounce us around or
// down to plain http (`https_only` on the client refuses http outright)
fn follow_redirect(hops: usize, to: &reqwest::Url) -> bool {
  hops < MAX_REDIRECTS && to.scheme() == "https"
}

// the client for every call that carries a refresh token, a sign-in code or a pkce verifier: it follows NO
// redirect, so a stray rule at the edge can't bounce the secret on to another host (reqwest re-sends a 307/308
// body). a redirect answer is just an answer that is not a success, and nothing is sent twice
pub fn sealed_builder() -> reqwest::ClientBuilder {
  reqwest::Client::builder()
    .user_agent(super::USER_AGENT)
    .connect_timeout(Duration::from_secs(8))
    .timeout(Duration::from_secs(12))
    .redirect(reqwest::redirect::Policy::none())
}

pub fn sealed_client() -> Result<reqwest::Client, reqwest::Error> {
  sealed_builder().https_only(true).build()
}

pub fn redirects() -> reqwest::redirect::Policy {
  reqwest::redirect::Policy::custom(
    |a| if follow_redirect(a.previous().len(), a.url()) { a.follow() } else { a.stop() },
  )
}

// a socket that drops any message or frame past `max` instead of buffering it
pub fn ws_config(max: usize) -> WebSocketConfig {
  WebSocketConfig::default().max_message_size(Some(max)).max_frame_size(Some(max))
}

type Wss = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

// opens a socket the way every http request goes out: capped frames and our user agent (docs/PRIVACY.md)
pub async fn ws_connect(
  url: &str,
  max: usize,
) -> Result<(Wss, tokio_tungstenite::tungstenite::handshake::client::Response), tokio_tungstenite::tungstenite::Error> {
  use tokio_tungstenite::tungstenite::client::IntoClientRequest;
  let mut req = url.into_client_request()?;
  req
    .headers_mut()
    .insert("user-agent", tokio_tungstenite::tungstenite::http::HeaderValue::from_static(super::USER_AGENT));
  let connector = tls().map(tokio_tungstenite::Connector::Rustls);
  tokio_tungstenite::connect_async_tls_with_config(req, Some(ws_config(max)), false, connector).await
}

// one tls config for every socket and reconnect, verifying against the os trust store like reqwest does.
// None = the store could not be read: sockets then fail loud (no roots), they never skip verification
fn tls() -> Option<std::sync::Arc<rustls::ClientConfig>> {
  use rustls_platform_verifier::ConfigVerifierExt;
  static TLS: std::sync::OnceLock<Option<std::sync::Arc<rustls::ClientConfig>>> = std::sync::OnceLock::new();
  TLS.get_or_init(|| rustls::ClientConfig::with_platform_verifier().ok().map(std::sync::Arc::new)).clone()
}

// a local heatsync that answers every request with a 307 to a second listener: what a stray edge rule would do
#[cfg(test)]
pub(crate) mod trap {
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::TcpListener;

  pub(crate) struct Bounce {
    pub origin: String,
    target: TcpListener,
  }

  impl Bounce {
    pub(crate) async fn new() -> Bounce {
      let (front, target) =
        (TcpListener::bind("127.0.0.1:0").await.unwrap(), TcpListener::bind("127.0.0.1:0").await.unwrap());
      let origin = format!("http://{}", front.local_addr().unwrap());
      let to = format!("http://{}/stolen", target.local_addr().unwrap());
      tokio::spawn(async move {
        while let Ok((mut s, _)) = front.accept().await {
          let mut b = [0u8; 4096];
          let _ = s.read(&mut b).await;
          let r = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
          );
          let _ = s.write_all(r.as_bytes()).await;
        }
      });
      Bounce { origin, target }
    }

    // did anything ever knock on the place the redirect pointed at?
    pub(crate) async fn was_followed(&self) -> bool {
      tokio::time::timeout(std::time::Duration::from_millis(400), self.target.accept()).await.is_ok()
    }
  }
}

#[cfg(test)]
mod tests {
  // only a heatsync 401 asks for the login check (the one test that sets the process-wide sink)

  // a 429 holds every retry for as long as the server's Retry-After said, and no longer than five minutes
  #[tokio::test]
  async fn a_429s_retry_after_holds_the_retries() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let _ = rustls::crypto::ring::default_provider().install_default();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
      for after in ["7", "99999", "soon", ""] {
        let (mut s, _) = l.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf).await;
        let hdr = if after.is_empty() { String::new() } else { format!("Retry-After: {after}\r\n") };
        let _ = s
          .write_all(
            format!("HTTP/1.1 429 Too Many Requests\r\n{hdr}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes(),
          )
          .await;
      }
    });
    let c = reqwest::Client::new();
    let ask = || async { c.get(format!("http://{addr}/")).send().await.unwrap() };
    let held = |r| {
      let clock = AtomicI64::new(0);
      slowed_in(&clock, &r, 1_000);
      left(&clock, 1_000).as_secs()
    };
    assert_eq!(held(ask().await), 7);
    assert_eq!(held(ask().await), COOL_MAX_S, "a huge ask is cut");
    assert_eq!(held(ask().await), 1, "unreadable: a second");
    assert_eq!(held(ask().await), 1, "none named: a second");
  }
  #[test]
  fn a_heatsync_401_asks_for_the_login_check_and_nothing_else_does() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    on_lapse(tx);
    for code in [0u16, 200, 400, 403, 429, 500] {
      lapsed(code);
    }
    assert!(rx.try_recv().is_err());
    lapsed(401);
    assert!(matches!(rx.try_recv(), Ok(crate::net::session::Cmd::Unauthorized)));
  }

  use super::*;

  #[tokio::test]
  async fn a_socket_says_who_it_is_like_every_request() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/", l.local_addr().unwrap());
    let seen = tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = [0u8; 2048];
      let n = s.read(&mut buf).await.unwrap();
      String::from_utf8_lossy(&buf[..n]).to_lowercase()
    });
    // the server never finishes the handshake: only what the client sent matters
    let _ = ws_connect(&url, 1000).await;
    let head = seen.await.unwrap();
    assert!(head.contains(&format!("user-agent: {}", crate::net::USER_AGENT)), "{head}");
  }

  #[test]
  fn the_servers_words_come_out_plain() {
    let said = server_words;
    assert_eq!(said("Rate limit exceeded"), "slow down, try again in a minute");
    assert_eq!(said("rate_limit"), "slow down, try again in a minute");
    assert_eq!(said("Too many requests"), "slow down, try again in a minute");
    assert_eq!(said("Unauthorized"), "you're logged out, log in again (ctrl-l)");
    assert_eq!(said("platform account not linked"), "link that account on heatsync.org first");
    assert_eq!(said("internal_server_error"), "heatsync is having trouble, try again soon");
    assert_eq!(said("Failed to fetch streams"), "heatsync is having trouble, try again soon");
    assert_eq!(said("Invalid channel name"), "that didn't look right, check it and try again");
    assert_eq!(said("Set not found"), "couldn't find that");
    // anything else: lowercase, one line, no trailing period
    assert_eq!(said("You can't react to your own line."), "you can't react to your own line");
    assert_eq!(said("name held by your upload"), "name held by your upload");
    assert_eq!(said(""), "");
    assert_eq!(said(&"x\n".repeat(200)).chars().count(), 100);
  }
  use tokio::io::{AsyncReadExt, AsyncWriteExt};

  // a one-shot local server answering with `body`, chunked when `len` is None
  async fn serve(status: &str, body: Vec<u8>, chunked: bool) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", l.local_addr().unwrap());
    let status = status.to_string();
    tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = [0u8; 1024];
      let _ = s.read(&mut buf).await;
      let mut head = format!("HTTP/1.1 {status}\r\nconnection: close\r\n");
      if chunked {
        head.push_str("transfer-encoding: chunked\r\n\r\n");
        let _ = s.write_all(head.as_bytes()).await;
        for c in body.chunks(100) {
          let _ = s.write_all(format!("{:x}\r\n", c.len()).as_bytes()).await;
          let _ = s.write_all(c).await;
          let _ = s.write_all(b"\r\n").await;
        }
        let _ = s.write_all(b"0\r\n\r\n").await;
      } else {
        head.push_str(&format!("content-length: {}\r\n\r\n", body.len()));
        let _ = s.write_all(head.as_bytes()).await;
        let _ = s.write_all(&body).await;
      }
    });
    url
  }

  #[tokio::test]
  async fn capped_enforces_status_and_size() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = reqwest::Client::new();
    let u = serve("200 OK", vec![b'x'; 500], false).await;
    assert_eq!(capped(c.get(&u).send().await, 500).await.unwrap().len(), 500);
    let u = serve("200 OK", vec![b'x'; 500], false).await;
    assert_eq!(capped(c.get(&u).send().await, 499).await.unwrap_err(), "too large");
    // no content-length: aborted mid-stream
    let u = serve("200 OK", vec![b'x'; 500], true).await;
    assert_eq!(capped(c.get(&u).send().await, 300).await.unwrap_err(), "too large");
    let u = serve("404 Not Found", b"{}".to_vec(), false).await;
    assert_eq!(capped(c.get(&u).send().await, 10).await.unwrap_err(), "http 404");
    let u = serve("200 OK", br#"{"a":1}"#.to_vec(), false).await;
    assert_eq!(capped_json(c.get(&u).send().await, 100).await.unwrap()["a"], 1);
  }

  #[test]
  fn statuses_read_plain_for_the_screen() {
    for code in [0u16, 400, 401, 403, 404, 429, 500, 503, 599] {
      let s = plain_status(code);
      assert!(!s.starts_with("http"), "{code}: {s}");
      assert_eq!(s, s.to_lowercase(), "{code}: lowercase");
    }
    assert!(plain_status(503).contains("try again"));
    assert!(plain_status(401).contains("ctrl-l"));
    assert_eq!(offline("twitch", "connection refused (os error 111)"), "can't reach twitch");
  }

  #[test]
  fn redirects_stop_at_five_hops_and_never_leave_https() {
    let https = reqwest::Url::parse("https://heatsync.org/x").unwrap();
    let http = reqwest::Url::parse("http://heatsync.org/x").unwrap();
    for hops in 0..MAX_REDIRECTS {
      assert!(follow_redirect(hops, &https), "hop {hops}");
    }
    assert!(!follow_redirect(MAX_REDIRECTS, &https), "the sixth hop is a loop or a trap");
    assert!(!follow_redirect(0, &http), "never down to plain http");
    assert!(!follow_redirect(0, &reqwest::Url::parse("ftp://x/y").unwrap()));
  }

  #[test]
  fn ws_config_sets_both_limits() {
    let c = ws_config(1234);
    assert_eq!((c.max_message_size, c.max_frame_size), (Some(1234), Some(1234)));
  }
}
