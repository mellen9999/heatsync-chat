// your twitch follows for /import (the ext's get_twitch_followed_channels + fetch_live_status, background.js):
// GET /api/twitch/followed-channels, signed in, then the public GET /api/platform/live-status for who is live
// (it takes 20 names a call). the live check only sorts: a call that fails leaves those rows offline.
// every body is capped and every row checked in model::import
//
// with no heatsync login but a twitch sign-in made only to send, the same list is read at twitch itself with that
// sign-in (helix Get Followed Channels, and Get Followed Streams for who is live): the token goes to twitch and
// nowhere else, heatsync is not asked and keeps nothing. the sign-in must hold the follows read, which only
// "import my follows" asks for; one that does not is `Fail::Scope`, and the screen asks the person first
use std::collections::HashSet;
use std::time::Duration;

use serde_json::Value;

use super::device::{Fresh, Keep};
use super::grant::{self, Valid};
use super::{NetEvent, ORIGIN, Out, http, social};
use crate::model::import::{self, BATCH, Follow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the heatsync session lapsed
  Login,
  // twitch took the link back
  Expired,
  // the link never included follows
  Scope,
  // twitch (or heatsync) didn't answer
  Down,
}

pub struct Got {
  pub rows: Vec<Follow>,
  pub truncated: bool,
}

pub async fn run(http: reqwest::Client, token: Option<String>, twitch: Keep, out: Out) {
  let res = match token {
    Some(t) => follows(&http, &t).await,
    None if twitch.has() => device_follows(&http, &twitch).await,
    None => Err(Fail::Login),
  };
  out.send(NetEvent::Import(res));
}

const HELIX: &str = "https://api.twitch.tv/helix";
// a page is 100 follows; this many pages is what the screen can hold (model::import::MAX_FOLLOWS) and then some
const PAGES: usize = 10;
const LIVE_PAGES: usize = 3;
const REPLY: usize = 256 << 10;

// the follows of a sign-in made only to send, read at twitch with it
async fn device_follows(http: &reqwest::Client, keep: &Keep) -> Result<Got, Fail> {
  let g = match keep.fresh(None).await {
    Fresh::Token(g) => g,
    Fresh::None | Fresh::Gone => return Err(Fail::Login),
    Fresh::Offline(_) => return Err(Fail::Down),
  };
  // twitch says what this token may do: the one made at first sign-in may not read follows (never asked), and a token
  // twitch turned down needs a new sign-in too: both are the same question for the person, "continue to twitch"
  let known =
    grant::twitch_known(http, &g.access).await.map_err(|v| if v == Valid::No { Fail::Scope } else { Fail::Down })?;
  if !import::may_read_follows(&known.scopes) {
    return Err(Fail::Scope);
  }
  let ask = |path: String| {
    http
      .get(format!("{HELIX}/{path}"))
      .bearer_auth(&g.access)
      .header("client-id", &known.app)
      .timeout(Duration::from_secs(15))
  };
  let (mut rows, mut cut, mut after) = (Vec::<Follow>::new(), false, None::<String>);
  for page in 0..PAGES {
    let more = after.as_deref().map_or(String::new(), |a| format!("&after={a}"));
    let (status, v) = call(ask(format!("channels/followed?user_id={}&first=100{more}", g.user_id))).await;
    match status {
      200 => {}
      401 | 403 => return Err(Fail::Scope),
      // a first page that fails is the answer; a later one leaves what was read
      _ if page > 0 => {
        cut = true;
        break;
      }
      _ => return Err(Fail::Down),
    }
    let Some((got, next)) = import::parse_helix_page(&v) else { return Err(Fail::Down) };
    for r in got {
      if !rows.iter().any(|x| x.login == r.login) {
        rows.push(r);
      }
    }
    after = next;
    if after.is_none() {
      break;
    }
    if rows.len() >= import::MAX_FOLLOWS || page + 1 == PAGES {
      cut = true;
      break;
    }
  }
  rows.truncate(import::MAX_FOLLOWS);
  // who is live: a failed ask only leaves those rows offline
  let mut live = std::collections::HashSet::<Box<str>>::new();
  let mut after = None::<String>;
  for _ in 0..LIVE_PAGES {
    let more = after.as_deref().map_or(String::new(), |a| format!("&after={a}"));
    let (status, v) = call(ask(format!("streams/followed?user_id={}&first=100{more}", g.user_id))).await;
    if status != 200 {
      break;
    }
    let (now, next) = import::live_helix(&v);
    live.extend(now);
    after = next;
    if after.is_none() {
      break;
    }
  }
  for r in &mut rows {
    r.live = live.contains(&r.login);
  }
  import::sort(&mut rows);
  Ok(Got { rows, truncated: cut })
}

// one helix ask: (status, body), 0 and null when twitch did not answer. the body is capped
async fn call(req: reqwest::RequestBuilder) -> (u16, Value) {
  match req.send().await {
    Ok(r) => {
      let status = r.status().as_u16();
      let v = http::read_json(r, REPLY).await.unwrap_or(Value::Null);
      (status, v)
    }
    Err(_) => (0, Value::Null),
  }
}

async fn follows(http: &reqwest::Client, token: &str) -> Result<Got, Fail> {
  let req =
    http.get(format!("{ORIGIN}/api/twitch/followed-channels")).bearer_auth(token).timeout(Duration::from_secs(25));
  let (status, v) = social::call(req).await;
  let (mut rows, truncated) = read(status, &v)?;
  let live = live(http, &rows).await;
  for r in &mut rows {
    r.live = live.contains(&r.login);
  }
  import::sort(&mut rows);
  Ok(Got { rows, truncated })
}

// the follow list, or why there isn't one. the server's words: 401 `login_required`, 401 `relink_required` with
// reason `scope` (the grant never had follows) or `expired`, 502 `twitch_unavailable`, 429 when asked too fast
fn read(status: u16, v: &Value) -> Result<(Vec<Follow>, bool), Fail> {
  match status {
    200 => import::parse(v).ok_or(Fail::Down),
    401 if v.get("error").and_then(Value::as_str) == Some("relink_required") => {
      Err(if v.get("reason").and_then(Value::as_str) == Some("scope") { Fail::Scope } else { Fail::Expired })
    }
    401 => Err(Fail::Login),
    _ => Err(Fail::Down),
  }
}

// who of `rows` is live, asked 20 at a time all at once (the ext asks in one call, which the server cuts to 20)
async fn live(http: &reqwest::Client, rows: &[Follow]) -> HashSet<Box<str>> {
  let mut jobs = tokio::task::JoinSet::new();
  for chunk in rows.chunks(BATCH) {
    let names = chunk.iter().map(|r| &*r.login).collect::<Vec<_>>().join(",");
    // logins are [a-z0-9_] (checked in model::import), so they need no escaping
    let req = http.get(format!("{ORIGIN}/api/platform/live-status?channels={names}")).timeout(Duration::from_secs(8));
    jobs.spawn(async move {
      let (status, v) = social::call(req).await;
      if status == 200 { import::live_in(&v) } else { Vec::new() }
    });
  }
  let mut live = HashSet::new();
  while let Some(Ok(names)) = jobs.join_next().await {
    live.extend(names);
  }
  live
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn the_servers_answers_become_the_three_sentences_and_a_list() {
    let ok = json!({"channels": [{"login": "a", "displayName": "A"}], "truncated": false, "cached": true});
    assert_eq!(read(200, &ok).unwrap().0.len(), 1);
    assert_eq!(read(200, &json!({"channels": []})).unwrap().0.len(), 0, "following nobody is an answer");
    let relink = |reason| json!({"error": "relink_required", "relink_pack": "base", "reason": reason});
    assert_eq!(read(401, &relink("scope")).unwrap_err(), Fail::Scope);
    assert_eq!(read(401, &relink("expired")).unwrap_err(), Fail::Expired);
    assert_eq!(read(401, &json!({"error": "relink_required"})).unwrap_err(), Fail::Expired);
    assert_eq!(read(401, &json!({"error": "login_required", "platform": "twitch"})).unwrap_err(), Fail::Login);
    for (s, v) in [
      (502, json!({"error": "twitch_unavailable"})),
      (429, json!({"error": "rate limited"})),
      (200, Value::Null),
      (200, json!({"channels": "x"})),
      (500, ok.clone()),
      (0, Value::Null),
    ] {
      assert_eq!(read(s, &v).unwrap_err(), Fail::Down, "{s} {v}");
    }
  }
}
