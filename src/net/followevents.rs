// which followed channels show their event lines, through heatsync (the site's chat settings, shared/follow-
// event-filters.ts): the two account settings are read from GET /api/settings and written with PUT /api/settings
// `{patches: {key: value}}`, the twitch follow list is GET /api/twitch/followed-channels, and a row menu's "hide
// events from <channel>" is POST /api/follow-events/hide (the server edits the list, so no copy of the rule is
// needed for it). the SERVER applies the filter where it sends follow events. every answer is hostile json
use serde_json::{Value, json};

use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::followevents::{self as fe, Channels};
use crate::model::message::Platform;

// a twitch account follows about 2000 channels at most: room to spare, never unbounded
const MAX_FOLLOWS: usize = 5000;

pub enum Op {
  // the follow list and both settings
  Load,
  // both settings alone: read at sign-in, when the socket is back, and when another copy changed them
  Lists,
  Channels(Channels),
  Games(Vec<String>),
  // the row menu: stop this channel's event lines
  Hide(Platform, Box<str>),
  // a login: the channels hidden on this device (list keys) go to the account's list, one at a time
  Merge(Vec<Box<str>>),
}

// why the follow list did not come: twitch not linked, twitch needs linking again, or just no answer
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
  NoTwitch,
  Relink,
  Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the heatsync session lapsed
  Auth,
  // the list is full (the server's cap)
  Full,
  Limited,
  Other,
}

pub enum Got {
  Loaded {
    // (login, display name), twitch only
    follows: Result<Vec<(String, String)>, Why>,
    channels: Option<Channels>,
    games: Option<Vec<String>>,
  },
  // the two settings as the account holds them
  Lists {
    channels: Option<Channels>,
    games: Option<Vec<String>>,
  },
  // a settings write landed: the lists as the server now holds them
  Saved {
    channels: Option<Channels>,
    games: Option<Vec<String>>,
  },
  // the row menu's hide landed
  Hidden(Box<str>),
  // the device's keys the account took (the rest stay on the device for the next login)
  Merged(Vec<Box<str>>),
}

pub async fn run(http: reqwest::Client, token: Option<String>, op: Op, out: Out) {
  let res = match token {
    None => Err(Fail::Auth),
    Some(t) => ask(&http, &t, op).await,
  };
  out.send(NetEvent::FollowEvents(res));
}

fn get(http: &reqwest::Client, token: &str, path: &str) -> reqwest::RequestBuilder {
  http.get(format!("{ORIGIN}{path}")).bearer_auth(token).timeout(std::time::Duration::from_secs(15))
}

fn fail(status: u16) -> Fail {
  match status {
    401 => Fail::Auth,
    409 => Fail::Full,
    429 => Fail::Limited,
    _ => Fail::Other,
  }
}

async fn ask(http: &reqwest::Client, token: &str, op: Op) -> Result<Got, Fail> {
  match op {
    Op::Load => {
      let (f, s) =
        tokio::join!(call(get(http, token, "/api/twitch/followed-channels")), call(get(http, token, "/api/settings")));
      if s.0 == 401 {
        return Err(Fail::Auth);
      }
      let (channels, games) = if s.0 == 200 { lists_of(&s.1) } else { (None, None) };
      Ok(Got::Loaded { follows: follows_of(f.0, &f.1), channels, games })
    }
    Op::Lists => {
      // a background read: a failed one says nothing and keeps the lists held (no line, no note)
      let (status, v) = call(get(http, token, "/api/settings")).await;
      let (channels, games) = if status == 200 { lists_of(&v) } else { (None, None) };
      Ok(Got::Lists { channels, games })
    }
    Op::Channels(c) => put(http, token, fe::CHANNELS_KEY, c.value()).await,
    Op::Games(g) => put(http, token, fe::GAMES_KEY, json!(g)).await,
    Op::Hide(p, channel) => match hide(http, token, p, &channel).await {
      200..=299 => Ok(Got::Hidden(channel)),
      s => Err(fail(s)),
    },
    Op::Merge(keys) => {
      let mut done: Vec<Box<str>> = Vec::new();
      for k in keys {
        let Some((p, channel)) = fe::split_key(&k) else {
          // not a key the account takes: nothing to move, nothing to keep
          done.push(k);
          continue;
        };
        match hide(http, token, p, channel).await {
          200..=299 => done.push(k),
          // a full list, a limit, an old server: the rest wait for the next login
          _ => break,
        }
      }
      Ok(Got::Merged(done))
    }
  }
}

async fn hide(http: &reqwest::Client, token: &str, p: Platform, channel: &str) -> u16 {
  let body = json!({ "platform": p.name(), "channel": channel }).to_string();
  let req = http
    .post(format!("{ORIGIN}/api/follow-events/hide"))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .body(body);
  call(req).await.0
}

async fn put(http: &reqwest::Client, token: &str, key: &str, value: Value) -> Result<Got, Fail> {
  let body = json!({ "patches": { key: value } }).to_string();
  let req =
    http.put(format!("{ORIGIN}/api/settings")).bearer_auth(token).header("content-type", "application/json").body(body);
  match call(req).await.0 {
    200..=299 => {
      // the server cleans what it keeps: read it back, so what is shown is what is stored
      let (status, v) = call(get(http, token, "/api/settings")).await;
      let (channels, games) = if status == 200 { lists_of(&v) } else { (None, None) };
      Ok(Got::Saved { channels, games })
    }
    s => Err(fail(s)),
  }
}

// the two lists out of GET /api/settings; one that is not well formed counts as unset (None)
pub fn lists_of(v: &Value) -> (Option<Channels>, Option<Vec<String>>) {
  let s = v.get("settings").unwrap_or(&Value::Null);
  (s.get(fe::CHANNELS_KEY).and_then(fe::parse_channels), s.get(fe::GAMES_KEY).and_then(fe::parse_games))
}

// the follow list, checked: a login that is not a twitch login is dropped, the name shown is the display name
pub fn follows_of(status: u16, v: &Value) -> Result<Vec<(String, String)>, Why> {
  match status {
    200 => {
      let rows = v.get("channels").and_then(Value::as_array).ok_or(Why::Failed)?;
      let mut out: Vec<(String, String)> = Vec::new();
      for r in rows.iter().take(MAX_FOLLOWS) {
        let Some(login) = r.get("login").and_then(Value::as_str).map(str::to_lowercase) else { continue };
        if fe::key(Platform::Twitch, &login).as_deref() != Some(&login) {
          continue;
        }
        let name = r.get("displayName").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty());
        let name: String = name.unwrap_or(&login).chars().take(40).collect();
        out.push((login, name));
      }
      Ok(out)
    }
    401 => {
      Err(if v.get("error").and_then(Value::as_str) == Some("relink_required") { Why::Relink } else { Why::NoTwitch })
    }
    _ => Err(Why::Failed),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_follow_list_is_checked_and_a_401_says_why() {
    let v =
      json!({"channels": [{"login": "X_Q", "displayName": "x_q"}, {"login": "bad name"}, {"login": "fo_one"}, 3]});
    assert_eq!(
      follows_of(200, &v).unwrap(),
      [("x_q".to_owned(), "x_q".to_owned()), ("fo_one".to_owned(), "fo_one".to_owned())]
    );
    assert_eq!(follows_of(200, &json!({})), Err(Why::Failed));
    assert_eq!(follows_of(401, &json!({"error": "relink_required"})), Err(Why::Relink));
    assert_eq!(follows_of(401, &json!({})), Err(Why::NoTwitch));
    assert_eq!(follows_of(500, &json!({})), Err(Why::Failed));
  }

  #[test]
  fn the_settings_answer_gives_only_well_formed_lists() {
    let v =
      json!({"settings": {"followEventChannels": {"mode": "only", "list": ["a"]}, "followEventGames": ["Chess"]}});
    let (c, g) = lists_of(&v);
    assert_eq!(c.unwrap().list, ["a"]);
    assert_eq!(g.unwrap(), ["Chess"]);
    assert_eq!(lists_of(&json!({"settings": {"followEventChannels": "x", "followEventGames": [1]}})), (None, None));
    assert_eq!(lists_of(&Value::Null), (None, None));
  }

  #[test]
  fn statuses_read_plain() {
    assert_eq!((fail(401), fail(409), fail(429), fail(500)), (Fail::Auth, Fail::Full, Fail::Limited, Fail::Other));
  }
}
