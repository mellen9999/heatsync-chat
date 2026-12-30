// who you follow that is live, from heatsync (the ext's live-following poll, background.js
// pollFollowedLive): GET /api/live/following, signed in. the ws snapshot and `follow:stream:*` keep it
// current between asks, this is the full answer. the body is capped and every row checked in model::following
use serde_json::Value;

use super::{NetEvent, ORIGIN, Out, social};
use crate::model::following::{self, Live};
use crate::model::live_dots;
use crate::model::message::Platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the heatsync session lapsed
  Auth,
  Limited,
  Other,
}

// signed out, `authors` are the follows kept on this device, by id: the site's /live/following reads them the
// same way (public, no login). none kept = nobody to look up, so nothing is asked. `watch` are the channels kept by name
// only (model::localwatch): who is live among them comes from heatsync's public live-status, and joins the answer
// whether or not a login is held, so a login never takes their lines away. one of them the server could not ask about
// makes the whole answer no answer (a half list would tell every one of them went live again at the next)
pub async fn run(
  http: reqwest::Client,
  token: Option<String>,
  authors: Vec<Box<str>>,
  watch: Vec<(Platform, Box<str>)>,
  out: Out,
) {
  let res = match token {
    None if authors.is_empty() => Ok(Vec::new()),
    None => {
      let req = http.get(format!("{ORIGIN}{}", device_path(&authors))).timeout(std::time::Duration::from_secs(15));
      let (status, v) = social::call(req).await;
      read(status, &v)
    }
    Some(t) => {
      let req =
        http.get(format!("{ORIGIN}/api/live/following")).bearer_auth(t).timeout(std::time::Duration::from_secs(15));
      let (status, v) = social::call(req).await;
      let res = read(status, &v);
      if res.is_ok() {
        out.send(NetEvent::FollowCount(follow_count(&v)));
      }
      res
    }
  };
  let res = match res {
    Ok(rows) if !watch.is_empty() => watched(&http, ORIGIN, &watch).await.map(|extra| following::merge(rows, extra)),
    other => other,
  };
  out.send(NetEvent::Following(res));
}

// who is live among the channels kept by name: BATCH of each platform a call, every call at once
async fn watched(http: &reqwest::Client, origin: &str, watch: &[(Platform, Box<str>)]) -> Result<Vec<Live>, Fail> {
  let names = |p: Platform| -> Vec<Box<str>> {
    watch.iter().filter(|(q, l)| *q == p && live_dots::askable(p, l)).map(|(_, l)| l.clone()).collect()
  };
  let (twitch, kick) = (names(Platform::Twitch), names(Platform::Kick));
  let mut jobs = tokio::task::JoinSet::new();
  for i in 0..twitch.len().div_ceil(live_dots::BATCH).max(kick.len().div_ceil(live_dots::BATCH)) {
    let part =
      |all: &[Box<str>]| all.iter().skip(i * live_dots::BATCH).take(live_dots::BATCH).cloned().collect::<Vec<_>>();
    let (tw, kk) = (part(&twitch), part(&kick));
    // the names are [a-z0-9_-] (model::localwatch), so they need no escaping
    let url = format!("{origin}/api/platform/live-status?channels={}&kick_channels={}", tw.join(","), kk.join(","));
    let req = http.get(url).timeout(std::time::Duration::from_secs(10));
    jobs.spawn(async move {
      let (status, v) = social::call(req).await;
      (status, v, tw, kk)
    });
  }
  let mut rows = Vec::new();
  while let Some(done) = jobs.join_next().await {
    let Ok((status, v, tw, kk)) = done else { return Err(Fail::Other) };
    if status == 429 {
      return Err(Fail::Limited);
    }
    if status != 200 {
      return Err(Fail::Other);
    }
    let (a, facts) = (live_dots::parse(&v), live_dots::facts(&v));
    // a list left out, or a name it could not ask about, is no answer for the channels it was to cover
    let whole = |asked: &[Box<str>], live: &Option<Vec<Box<str>>>, unknown: &[Box<str>]| {
      asked.is_empty() || (live.is_some() && unknown.is_empty())
    };
    if !whole(&tw, &a.twitch, &a.twitch_unknown) || !whole(&kk, &a.kick, &a.kick_unknown) {
      return Err(Fail::Other);
    }
    rows.extend(following::watched(Platform::Twitch, &a.twitch.unwrap_or_default(), &facts));
    rows.extend(following::watched(Platform::Kick, &a.kick.unwrap_or_default(), &facts));
  }
  Ok(rows)
}

// the public read of a device's follows: their ids, as many as the list may hold
fn device_path(authors: &[Box<str>]) -> String {
  let ids: Vec<&str> = authors.iter().take(crate::model::localfollow::CAP).map(|a| &**a).collect();
  format!("/api/live/streams?authors={}", ids.join(","))
}

// the server answers 200 with an `error` and no streams when its own lookup failed: that is no answer,
// not "nobody is live"
fn read(status: u16, v: &Value) -> Result<Vec<Live>, Fail> {
  match status {
    200 if v.get("error").is_none() && v.get("streams").is_some_and(Value::is_array) => {
      Ok(following::parse(v.get("streams")))
    }
    401 => Err(Fail::Auth),
    429 => Err(Fail::Limited),
    _ => Err(Fail::Other),
  }
}

// `followCount`: a whole number of follows, nothing else
fn follow_count(v: &Value) -> Option<u64> {
  v.get("followCount").and_then(Value::as_u64)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_device_reads_its_follows_by_id_in_the_public_path() {
    let ids: Vec<Box<str>> = vec!["a1".into(), "b_2".into()];
    assert_eq!(device_path(&ids), "/api/live/streams?authors=a1,b_2");
    let many: Vec<Box<str>> = (0..300).map(|i| format!("u{i}").into()).collect();
    assert_eq!(device_path(&many).matches(',').count(), crate::model::localfollow::CAP - 1);
  }

  #[test]
  fn the_follow_count_is_a_plain_number_or_nothing() {
    assert_eq!(follow_count(&json!({"streams": [], "followCount": 0})), Some(0));
    assert_eq!(follow_count(&json!({"followCount": 12})), Some(12));
    for v in
      [json!({}), json!({"followCount": -1}), json!({"followCount": "0"}), json!({"followCount": 1.5}), Value::Null]
    {
      assert_eq!(follow_count(&v), None, "{v}");
    }
  }

  #[test]
  fn only_a_real_answer_replaces_the_list() {
    let ok = json!({"streams": [{"platform": "twitch", "username": "a", "viewerCount": 3}]});
    assert_eq!(read(200, &ok).unwrap().len(), 1);
    assert_eq!(read(200, &json!({"streams": []})).unwrap().len(), 0, "nobody live is an answer");
    for (s, v) in [
      (200, json!({"streams": [], "error": "Failed to fetch streams"})),
      (200, Value::Null),
      (200, json!({"streams": "x"})),
      (500, ok.clone()),
      (304, Value::Null),
    ] {
      assert_eq!(read(s, &v).unwrap_err(), Fail::Other, "{s} {v}");
    }
    assert_eq!(read(401, &json!({"streams": [], "error": "Login required"})).unwrap_err(), Fail::Auth);
    assert_eq!(read(429, &Value::Null).unwrap_err(), Fail::Limited);
  }

  // a one-shot local heatsync answering `status` with `body`: its origin, and the path it was asked for
  async fn serve(status: &'static str, body: &'static str) -> (String, tokio::task::JoinHandle<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let task = tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut b = [0u8; 2048];
      let n = s.read(&mut b).await.unwrap();
      let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
      let _ = s.write_all(reply.as_bytes()).await;
      String::from_utf8_lossy(&b[..n]).lines().next().unwrap_or("").to_string()
    });
    (origin, task)
  }

  fn watch() -> Vec<(Platform, Box<str>)> {
    vec![
      (Platform::Twitch, "shroud".into()),
      (Platform::Kick, "some-slug".into()),
      (Platform::Twitch, "bad name".into()),
    ]
  }

  #[tokio::test]
  async fn channels_kept_by_name_are_asked_of_the_public_live_status_and_answer_with_their_game() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (origin, asked) = serve("200 OK", r#"{"live":["shroud"],"kickLive":[],"games":{"shroud":"Chess"}}"#).await;
    let rows = watched(&reqwest::Client::new(), &origin, &watch()).await.unwrap();
    assert_eq!(rows.iter().map(|r| (&*r.name, &*r.game)).collect::<Vec<_>>(), [("shroud", "Chess")]);
    let line = asked.await.unwrap();
    assert!(
      line.contains("channels=shroud&kick_channels=some-slug"),
      "only names the server reads, nothing else: {line}"
    );
  }

  // a name it could not ask about, a refusal or no list at all is no answer: never "nobody is live"
  #[tokio::test]
  async fn a_half_answer_is_no_answer() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    for (status, body, want) in [
      ("200 OK", r#"{"live":[],"kickLive":[],"unknown":["shroud"]}"#, Fail::Other),
      ("200 OK", r#"{"kickLive":[]}"#, Fail::Other),
      ("429 Too Many Requests", r#"{}"#, Fail::Limited),
      ("500 Internal Server Error", r#"{}"#, Fail::Other),
    ] {
      let (origin, _) = serve(status, body).await;
      assert_eq!(watched(&reqwest::Client::new(), &origin, &watch()).await.unwrap_err(), want, "{body}");
    }
  }
}
