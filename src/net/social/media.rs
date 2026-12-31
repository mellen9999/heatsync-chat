// a held post's withheld files: read once when the viewer presses show, and (after a scan approves a post whose
// live frame left them out) on a backoff, in the background
use serde_json::Value;

use super::super::{NetEvent, Out};
use super::{call, read, void};
use crate::model::post;

// the waits before each retry of a read that failed for a reason that passes
const MEDIA_BACKOFF: [std::time::Duration; 3] =
  [std::time::Duration::from_millis(1500), std::time::Duration::from_secs(4), std::time::Duration::from_secs(10)];

pub(super) async fn run(http: &reqwest::Client, token: Option<&str>, id: Box<str>, patient: bool, out: &Out) {
  let path = format!("/api/messages/{}/media", crate::util::path_seg(&id));
  let fetch = || call(read(http, token, &path));
  let res = media_read(&fetch, if patient { &MEDIA_BACKOFF } else { &[] }).await;
  void(out.send(NetEvent::Media { id, res }))
}

// logged out reads as not cleared: either way the answer is to log in as an adult. a read that failed for a
// reason that passes (no answer, a 429, a 5xx) is tried again after each wait in `backoff`; a 403 or a 404 is an
// answer and ends it
pub(super) async fn media_read<F, Fut>(fetch: &F, backoff: &[std::time::Duration]) -> Result<Box<[post::Media]>, u16>
where
  F: Fn() -> Fut,
  Fut: std::future::Future<Output = (u16, Value)>,
{
  let mut waits = backoff.iter();
  loop {
    let (status, v) = fetch().await;
    // 403 says why: not logged in (log in), or this account isn't cleared for it (451 here: no button helps)
    let res = match status {
      200 => Ok(post::media_of(&v)),
      401 => Err(403),
      403 if v.get("code").and_then(Value::as_str) == Some("not_available") => Err(451),
      s => Err(s),
    };
    match waits.next() {
      Some(wait) if matches!(res, Err(0 | 429 | 500..)) => tokio::time::sleep(*wait).await,
      _ => return res,
    }
  }
}

#[cfg(test)]
mod tests {
  // a withheld file read for a post the scan just approved: a failure that passes is tried again after each wait,
  // then ends; an answer (403, 404, the files) is never asked twice
  #[tokio::test]
  async fn the_media_read_retries_only_what_passes_and_stops_at_an_answer() {
    use super::media_read;
    use std::cell::Cell;
    use std::time::Duration;
    let ok = serde_json::json!({"media_url": "https://heatsync.org/uploads/a.webp", "media_type": "image"});
    let waits = [Duration::ZERO; 3];
    let run = |script: &'static [u16]| {
      let n = Cell::new(0usize);
      let ok = ok.clone();
      async move {
        let fetch = || {
          let status = script[n.get().min(script.len() - 1)];
          n.set(n.get() + 1);
          let body = if status == 200 { ok.clone() } else { serde_json::json!({"code": "login_required"}) };
          async move { (status, body) }
        };
        let r = media_read(&fetch, &waits).await;
        (r.map(|m| m.len()), n.get())
      }
    };
    assert_eq!(run(&[0, 429, 503, 200]).await, (Ok(1), 4), "no answer, 429 and 5xx wait and ask again");
    assert_eq!(run(&[502]).await, (Err(502), 4), "a spent ladder ends: the first try and three more");
    assert_eq!(run(&[403]).await, (Err(403), 1), "login needed is an answer");
    assert_eq!(run(&[404]).await, (Err(404), 1), "a gone post is an answer");
    assert_eq!(run(&[401]).await, (Err(403), 1), "signed out reads as not cleared");
    // the pressed show asks once, whatever fails
    let once = || async { (503u16, serde_json::Value::Null) };
    assert_eq!(media_read(&once, &[]).await.map(|m| m.len()), Err(503));
  }

  // signed out: the read of a post's file goes out with no Authorization at all, so no login path can come of it
  #[test]
  fn the_media_read_signed_out_carries_no_token() {
    // reqwest here has no crypto provider of its own: the app installs one at start
    let _ = rustls::crypto::ring::default_provider().install_default();
    let http = reqwest::Client::new();
    let path = "/api/messages/0000b1/media";
    let anon = super::read(&http, None, path).build().unwrap();
    assert!(anon.headers().get("authorization").is_none());
    assert!(anon.url().path().ends_with(path));
    let signed = super::read(&http, Some("t"), path).build().unwrap();
    assert!(signed.headers().get("authorization").is_some());
  }
}
