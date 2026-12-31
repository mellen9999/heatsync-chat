// picture fetches: the disk cache first, then the network (allowlisted hosts only, a few at a time), and one
// decoder thread off the network loop that keeps the disk cache honest
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;

use super::{NetEvent, Out, USER_AGENT, http};
use crate::i18n::t;
use crate::images::{ImgId, cache, decode, url};

const DISK_CACHE_MAX: u64 = 256 << 20;
const MAX_IMAGE_BYTES: usize = 8 << 20;

pub(super) struct DecodeJob {
  pub(super) id: ImgId,
  pub(super) url: Box<str>,
  pub(super) h: u32,
  pub(super) bytes: Vec<u8>,
  // fresh from the network: persist once it decodes
  pub(super) store: bool,
}

// decode one job, and keep the disk cache honest: bytes are stored only once they decode, and a cached
// file that no longer decodes is dropped, so a retry fetches again instead of reading the same junk
fn run_job(j: &DecodeJob) -> Result<decode::Decoded, String> {
  // a decoder bug on one hostile file must not end decoding for the session
  let res =
    std::panic::catch_unwind(|| decode::decode(&j.bytes, j.h)).unwrap_or_else(|_| Err("decoder crashed".into()));
  match (&res, j.store) {
    (Ok(_), true) => cache::write(&j.url, &j.bytes),
    (Err(_), false) => cache::remove(&j.url),
    _ => {}
  }
  res
}

// decoding is cpu work; keep it off the network loop
pub(super) fn spawn_decoder(out: Out) -> Option<std::sync::mpsc::Sender<DecodeJob>> {
  let (tx, rx) = std::sync::mpsc::channel::<DecodeJob>();
  let spawned = std::thread::Builder::new().name("decode".into()).spawn(move || {
    cache::prune(DISK_CACHE_MAX);
    for j in rx {
      let res = run_job(&j);
      if !out.send(NetEvent::Image(j.id, j.h, res)) {
        return;
      }
    }
  });
  spawned.ok().map(|_| tx)
}

// the decoder thread is gone: the picture fails (so it isn't "loading" forever) and, once, the app says so
static DECODER_GONE_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn hand_to_decoder(dec: &std::sync::mpsc::Sender<DecodeJob>, job: DecodeJob, out: &Out) {
  let (id, h) = (job.id, job.h);
  if dec.send(job).is_err() {
    out.send(NetEvent::Image(id, h, Err("decoder stopped".into())));
    if !DECODER_GONE_SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
      out.status(t("net1.decoder_gone"));
    }
  }
}

pub(super) async fn image(
  http: reqwest::Client,
  gate: Arc<Semaphore>,
  dec: std::sync::mpsc::Sender<DecodeJob>,
  id: ImgId,
  url: Box<str>,
  h: u32,
  out: Out,
) {
  if !url::allowed(&url) {
    out.send(NetEvent::Image(id, h, Err("host not allowed".into())));
    return;
  }
  // a disk read must not stall the one network thread
  let file = cache::path(&url);
  if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || file.and_then(|f| cache::read_file(&f))).await {
    return hand_to_decoder(&dec, DecodeJob { id, url, h, bytes, store: false }, &out);
  }
  // each try takes a place at the gate and gives it back before any wait, so a picture waiting out its
  // pause never holds one of the few places other pictures need
  let get = |u: String| {
    let (http, gate) = (http.clone(), gate.clone());
    async move {
      let Ok(_permit) = gate.acquire().await else { return Err("stopped".to_string()) };
      http::capped(http.get(&u).send().await, MAX_IMAGE_BYTES).await
    }
  };
  match fetch_with_help(&url, get, tokio::time::sleep).await {
    Ok(bytes) => hand_to_decoder(&dec, DecodeJob { id, url, h, bytes, store: true }, &out),
    Err(e) => {
      out.send(NetEvent::Image(id, h, Err(e)));
    }
  }
}

// the pauses between the quick tries at a picture a provider failed to send
const QUICK_WAITS_MS: [u64; 3] = [1_000, 2_000, 4_000];
// the providers heatsync keeps its own copy of (the server's list, no heatsync host: nothing lends itself)
const MIRRORED: [&str; 5] =
  ["cdn.7tv.app", "cdn.betterttv.net", "cdn.frankerfacez.com", "files.kick.com", "static-cdn.jtvnw.net"];
const MIRROR_MAX_URL: usize = 512;

// heatsync's own copy of a provider's picture (`/api/emotes/cdn`, the site's fallback): only for an address the
// server would take, so nothing else is ever sent to it
pub(super) fn mirror(url: &str) -> Option<String> {
  let host = url::host(url)?.to_ascii_lowercase();
  let ok = url.len() <= MIRROR_MAX_URL && url::allowed(url) && MIRRORED.contains(&host.as_str());
  ok.then(|| format!("{}/api/emotes/cdn?u={}", super::ORIGIN, crate::util::path_seg(url)))
}

// a failure that may pass by itself (no answer, a timeout, a 5xx, "slow down"); a 404 or 403 will not
fn worth_retrying(e: &str) -> bool {
  match e.strip_prefix("http ").and_then(|c| c.parse::<u16>().ok()) {
    Some(code) => code >= 500 || code == 408 || code == 429,
    None => !matches!(e, "too large" | "stopped"),
  }
}

// a picture from its provider: a few quick tries with a growing pause (1s, 2s, 4s) while the failure may pass,
// then ONE ask of heatsync's own copy (for our own upload: its original on our server), then the error (the registry waits minutes before it asks again). a 404
// skips the quick tries and goes straight to the copy, which may hold what the provider dropped. at most five
// requests per picture, whatever the network does, and the caller is the picture's only task
async fn fetch_with_help<G, GF, W, WF>(url: &str, mut get: G, mut wait: W) -> Result<Vec<u8>, String>
where
  G: FnMut(String) -> GF,
  GF: std::future::Future<Output = Result<Vec<u8>, String>>,
  W: FnMut(Duration) -> WF,
  WF: std::future::Future<Output = ()>,
{
  let mut err = match get(url.to_owned()).await {
    Ok(b) => return Ok(b),
    Err(e) => e,
  };
  for ms in QUICK_WAITS_MS {
    if !worth_retrying(&err) {
      break;
    }
    wait(Duration::from_millis(ms)).await;
    match get(url.to_owned()).await {
      Ok(b) => return Ok(b),
      Err(e) => err = e,
    }
  }
  // heatsync's own copy of a provider's picture, or, for one of our uploads, the original on our own server (the
  // cdn mirror follows a new file minutes late; the original is on heatsync.org at once)
  match mirror(url).or_else(|| url::own_original(url)) {
    // our own server's answer is the answer for an upload of ours (its 404 is final: taken down); a provider's
    // copy failing leaves the provider's error as the one told
    Some(m) => {
      let own = url::own_upload(url);
      get(m).await.map_err(|e| if own { e } else { err })
    }
    None => Err(err),
  }
}

// image fetches follow redirects only between allowlisted hosts (`/api/img` answers with a 302)
pub(super) fn image_client() -> Option<reqwest::Client> {
  use reqwest::redirect::Policy;
  reqwest::Client::builder()
    .user_agent(USER_AGENT)
    .pool_max_idle_per_host(super::POOL_IDLE)
    .pool_idle_timeout(super::POOL_IDLE_FOR)
    .connect_timeout(Duration::from_secs(8))
    .timeout(Duration::from_secs(12))
    .redirect(Policy::custom(|a| {
      if a.previous().len() >= 3 || !url::allowed(a.url().as_str()) { a.stop() } else { a.follow() }
    }))
    .build()
    .ok()
}

#[cfg(test)]
mod image_io {
  use super::*;

  const URL: &str = "https://cdn.7tv.app/emote/t1/1x.webp";

  fn job(store: bool, bytes: &[u8]) -> DecodeJob {
    DecodeJob { id: 0, url: URL.into(), h: 28, bytes: bytes.to_vec(), store }
  }

  fn client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::new()
  }

  fn run<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
  }

  #[test]
  fn a_reply_that_is_not_a_picture_is_never_cached() {
    cache::remove(URL);
    assert!(run_job(&job(true, b"<html>502 bad gateway</html>")).is_err());
    assert!(cache::read(URL).is_none(), "junk must not be kept for the next retry");
  }

  #[test]
  fn a_cached_file_that_no_longer_decodes_is_dropped() {
    cache::write(URL, b"<html>oops</html>");
    assert!(cache::read(URL).is_some());
    assert!(run_job(&job(false, b"<html>oops</html>")).is_err());
    assert!(cache::read(URL).is_none());
  }

  #[test]
  fn a_good_picture_is_cached_once_it_decodes() {
    cache::remove(URL);
    let mut png = Vec::new();
    {
      let mut e = png::Encoder::new(&mut png, 2, 2);
      e.set_color(png::ColorType::Rgba);
      e.set_depth(png::BitDepth::Eight);
      e.write_header().unwrap().write_image_data(&[9u8; 16]).unwrap();
    }
    assert!(run_job(&job(true, &png)).is_ok());
    assert_eq!(cache::read(URL).as_deref(), Some(&png[..]));
    // and a good cached file stays
    assert!(run_job(&job(false, &png)).is_ok());
    assert!(cache::read(URL).is_some());
  }

  #[test]
  fn a_dead_decoder_fails_the_picture_and_says_so_once() {
    cache::write(URL, b"anything");
    let (dec, rx) = std::sync::mpsc::channel::<DecodeJob>();
    drop(rx);
    let (tx, ev) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    DECODER_GONE_SAID.store(false, std::sync::atomic::Ordering::Relaxed);
    for id in [3, 4] {
      run(image(client(), Arc::new(Semaphore::new(1)), dec.clone(), id, URL.into(), 28, out.clone()));
    }
    let evs: Vec<NetEvent> = ev.try_iter().collect();
    let failed = evs.iter().filter(|e| matches!(e, NetEvent::Image(_, _, Err(_)))).count();
    let said: Vec<&String> =
      evs.iter().filter_map(|e| if let NetEvent::Status(s) = e { Some(s) } else { None }).collect();
    assert_eq!(failed, 2, "each picture fails instead of loading forever");
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(*said[0], said[0].to_lowercase());
  }

  // the fetch under test: each url answers from its own script, every ask and every pause is written down
  struct Net {
    asked: std::cell::RefCell<Vec<String>>,
    paused: std::cell::RefCell<Vec<u64>>,
    script: std::cell::RefCell<std::collections::VecDeque<Result<Vec<u8>, String>>>,
  }

  fn net(script: &[Result<&[u8], &str>]) -> Net {
    let script = script.iter().map(|r| r.map(|b| b.to_vec()).map_err(String::from)).collect();
    Net { asked: Default::default(), paused: Default::default(), script: std::cell::RefCell::new(script) }
  }

  fn go(n: &Net, url: &str) -> Result<Vec<u8>, String> {
    run(fetch_with_help(
      url,
      |u| {
        n.asked.borrow_mut().push(u);
        let r = n.script.borrow_mut().pop_front().unwrap_or_else(|| Err("script ran out".into()));
        async move { r }
      },
      |d| {
        n.paused.borrow_mut().push(d.as_millis() as u64);
        async {}
      },
    ))
  }

  const PROVIDER: &str = "https://cdn.7tv.app/emote/01ABC/2x.webp";

  #[test]
  fn a_picture_that_failed_once_is_asked_for_again_within_seconds() {
    let n = net(&[Err("http 503"), Err("operation timed out"), Ok(b"png")]);
    assert_eq!(go(&n, PROVIDER).unwrap(), b"png");
    assert_eq!(*n.paused.borrow(), [1_000, 2_000], "a growing pause, not minutes");
    assert!(n.asked.borrow().iter().all(|u| u == PROVIDER), "the provider answered, no copy asked for");
  }

  #[test]
  fn a_provider_that_stays_down_costs_four_tries_and_one_ask_of_heatsyncs_copy() {
    let n = net(&[Err("http 503"), Err("http 503"), Err("http 502"), Err("http 503"), Ok(b"png")]);
    assert_eq!(go(&n, PROVIDER).unwrap(), b"png", "the copy's picture is drawn");
    assert_eq!(*n.paused.borrow(), [1_000, 2_000, 4_000]);
    let asked = n.asked.borrow();
    assert_eq!(asked.len(), 5);
    assert_eq!(asked[4], "https://heatsync.org/api/emotes/cdn?u=https%3A%2F%2Fcdn.7tv.app%2Femote%2F01ABC%2F2x.webp");
  }

  #[test]
  fn everything_failing_ends_after_five_asks_and_says_the_providers_error() {
    let n = net(&[Err("connection refused"); 9]);
    assert_eq!(go(&n, PROVIDER).unwrap_err(), "connection refused");
    assert_eq!(n.asked.borrow().len(), 5, "never a storm, whatever the network does");
    let n = net(&[Err("http 503"), Err("http 503"), Err("http 503"), Err("http 503"), Err("http 404")]);
    assert_eq!(go(&n, PROVIDER).unwrap_err(), "http 503", "the provider's error, not the copy's");
  }

  #[test]
  fn a_picture_the_provider_says_is_gone_is_not_asked_for_again_but_the_copy_is() {
    let n = net(&[Err("http 404"), Ok(b"old")]);
    assert_eq!(go(&n, PROVIDER).unwrap(), b"old", "the copy may hold what the provider dropped");
    assert!(n.paused.borrow().is_empty(), "no quick tries for a picture that does not exist");
    assert_eq!(n.asked.borrow().len(), 2);
    let n = net(&[Err("http 404"), Err("http 404")]);
    assert_eq!(go(&n, PROVIDER).unwrap_err(), "http 404");
    assert!(n.paused.borrow().is_empty());
    assert_eq!(n.asked.borrow().len(), 2);
  }

  #[test]
  fn heatsyncs_own_pictures_have_our_servers_original_to_ask_and_a_big_one_is_not_retried() {
    let own = "https://cdn.heatsync.org/uploads/abc.webp";
    let n = net(&[Err("http 503"); 6]);
    assert!(go(&n, own).is_err());
    let asked = n.asked.borrow();
    assert_eq!(asked.len(), 5, "the quick tries, and one ask of the original");
    assert_eq!(asked[4], "https://heatsync.org/uploads/abc.webp");
    drop(asked);
    let n = net(&[Err("too large"), Ok(b"x")]);
    assert_eq!(go(&n, PROVIDER).unwrap(), b"x");
    assert!(n.paused.borrow().is_empty());
  }

  // a new upload is advertised minutes before the cdn mirror has its file: the mirror's 404 is not the answer
  #[test]
  fn a_new_upload_the_cdn_does_not_have_yet_is_drawn_from_the_original_on_our_server() {
    let n = net(&[Err("http 404"), Ok(b"webp")]);
    assert_eq!(go(&n, "https://cdn.heatsync.org/uploads/abc-2x.webp").unwrap(), b"webp");
    assert!(n.paused.borrow().is_empty(), "a 404 is not waited on");
    assert_eq!(
      *n.asked.borrow(),
      ["https://cdn.heatsync.org/uploads/abc-2x.webp", "https://heatsync.org/uploads/abc.webp"]
    );
    // the original itself failing is the one answer: nothing to ask beyond it
    let n = net(&[Err("http 404"), Err("http 404")]);
    assert_eq!(go(&n, "https://heatsync.org/uploads/abc.webp").unwrap_err(), "http 404");
    assert_eq!(n.asked.borrow().len(), 1);
    // our server's 404 is the answer the picture is told (final), not the mirror's
    let n = net(&[Err("http 503"), Err("http 503"), Err("http 503"), Err("http 503"), Err("http 404")]);
    assert_eq!(go(&n, "https://cdn.heatsync.org/uploads/abc.webp").unwrap_err(), "http 404");
  }

  #[test]
  fn only_a_provider_address_the_server_would_take_is_sent_to_heatsync() {
    for ok in [
      "https://cdn.betterttv.net/emote/5f/2x.webp",
      "https://cdn.frankerfacez.com/emote/1/2",
      "https://files.kick.com/emotes/9/fullsize",
      "https://static-cdn.jtvnw.net/emoticons/v2/1/default/dark/2.0",
    ] {
      assert!(
        mirror(ok).is_some_and(|m| m.starts_with("https://heatsync.org/api/emotes/cdn?u=https%3A%2F%2F")),
        "{ok}"
      );
    }
    let long = format!("https://cdn.7tv.app/emote/{}/1x.webp", "a".repeat(600));
    for no in [
      "http://cdn.7tv.app/emote/1/1x.webp",
      "https://evil.example/emote/1/1x.webp",
      "https://cdn.7tv.app.evil.example/e/1x.webp",
      "https://user@cdn.7tv.app/emote/1/1x.webp",
      "https://cdn.7tv.app:444/emote/1/1x.webp",
      "https://cdn.heatsync.org/uploads/a.webp",
      "https://heatsync.org/uploads/a.webp",
      "https://d3aqoihi2n8ty8.cloudfront.net/x.png",
      "https://cdn.7tv.app/emote/a b/1x.webp",
      "",
      long.as_str(),
    ] {
      assert!(mirror(no).is_none(), "{no}");
    }
    // a query on the address cannot add a parameter of its own to the copy's address
    let m = mirror("https://cdn.7tv.app/emote/1/1x.webp?a=1&u=2").unwrap();
    assert_eq!(m.matches('&').count(), 0, "{m}");
  }

  #[test]
  fn which_failures_are_worth_another_try() {
    for yes in ["http 500", "http 503", "http 429", "http 408", "operation timed out", "error sending request"] {
      assert!(worth_retrying(yes), "{yes}");
    }
    for no in ["http 404", "http 403", "http 410", "http 400", "too large", "stopped"] {
      assert!(!worth_retrying(no), "{no}");
    }
  }

  // a cache file that blocks on read (a fifo) may hold up only its own picture, not the net thread
  #[cfg(unix)]
  #[test]
  fn the_disk_read_does_not_stall_the_network_thread() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let path = cache::path(URL).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
    let p = path.clone();
    let releaser = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(600));
      std::fs::write(p, b"anything").unwrap();
    });
    let (dec, _rx) = std::sync::mpsc::channel::<DecodeJob>();
    let (tx, _ev) = std::sync::mpsc::channel();
    let image_done = Arc::new(AtomicBool::new(false));
    let ticker_saw_done = run({
      let image_done = image_done.clone();
      async move {
        let seen = image_done.clone();
        let ticker = tokio::spawn(async move {
          tokio::time::sleep(Duration::from_millis(50)).await;
          seen.load(Ordering::SeqCst)
        });
        image(client(), Arc::new(Semaphore::new(1)), dec, 1, URL.into(), 28, Out::Pipe(tx)).await;
        image_done.store(true, Ordering::SeqCst);
        ticker.await.unwrap()
      }
    });
    releaser.join().unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(!ticker_saw_done, "the timer fired while the file read was still waiting");
  }
}
