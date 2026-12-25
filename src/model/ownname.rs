// said your name (ext multichat/own-name.js, server routes/own-name.ts): the lines heatsync read in chat, on all three
// platforms, that said your name while you were away. `GET /api/own-name` answers `{state, on, unread, seen, hits[]}`
// and `POST /api/own-name/seen {}` is "I looked". the switch is the account's `ownNameAlerts` (account screen,
// privacy). every byte that comes back is hostile: the view is rebuilt field by field and bounded, and a link only
// ever goes to heatsync.org
use serde_json::Value;

use super::message::Platform;

// the server lists 50
pub const MAX_HITS: usize = 50;
const MAX_CHANNEL: usize = 60;
const MAX_NAME: usize = 60;
const MAX_SNIPPET: usize = 500;
const MAX_URL: usize = 500;
const MAX_UNREAD: u32 = 999;
const ORIGIN: &str = "https://heatsync.org";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
  // the switch is off
  Off,
  // the account has no twitch, kick or youtube name to listen for
  NoName,
  // the rule is being made
  SettingUp,
  // the first look back over the last day is still running
  Pending,
  // the look back timed out (new lines still arrive)
  Timeout,
  Done,
}

impl State {
  fn parse(s: &str) -> Option<State> {
    match s {
      "off" => Some(State::Off),
      "no-name" => Some(State::NoName),
      "setting-up" => Some(State::SettingUp),
      "pending" => Some(State::Pending),
      "timeout" => Some(State::Timeout),
      "done" => Some(State::Done),
      _ => None,
    }
  }

  // the states that have a list to show (off, no name and setting up are notes; the switch is in the account screen)
  pub fn listed(self) -> bool {
    matches!(self, State::Pending | State::Timeout | State::Done)
  }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hit {
  pub platform: Platform,
  pub channel: Box<str>,
  // who said it
  pub name: Box<str>,
  pub snippet: Box<str>,
  // ms since epoch
  pub at: i64,
  // the line on the site, when the answer named one
  pub url: Option<Box<str>>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct View {
  pub state: State,
  pub unread: u32,
  // when the list was last looked at, ms (0 = never)
  pub seen: i64,
  pub hits: Vec<Hit>,
}

// control bytes become spaces, the ends are trimmed, at most `max` characters
fn clean(s: &str, max: usize) -> String {
  crate::util::blank(s).take(max).collect::<String>().trim().to_owned()
}

// a site-relative address only, so a link can never leave heatsync.org: `/x`, not `//host` or `/\host`
fn url(s: &str) -> Option<Box<str>> {
  let ok = s.len() <= MAX_URL
    && s.starts_with('/')
    && !s.starts_with("//")
    && !s.starts_with("/\\")
    && !s.contains(char::is_control)
    && !s.contains(' ');
  ok.then(|| format!("{ORIGIN}{s}").into())
}

fn hit(h: &Value) -> Option<Hit> {
  let s = |k: &str| h.get(k).and_then(Value::as_str);
  let name = clean(s("display_name").filter(|n| !n.trim().is_empty()).or(s("username")).unwrap_or(""), MAX_NAME);
  Some(Hit {
    platform: Platform::from_name(s("platform")?)?,
    channel: clean(s("channel").unwrap_or(""), MAX_CHANNEL).into(),
    name: name.into(),
    snippet: clean(s("snippet").unwrap_or(""), MAX_SNIPPET).into(),
    at: crate::util::time::parse_iso(s("matched_at")?)?,
    url: s("url").and_then(url),
  })
}

// the answer, rebuilt. None = not a list at all
pub fn read(v: &Value) -> Option<View> {
  let state = State::parse(v.get("state")?.as_str()?)?;
  let n = |k: &str| v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite() && *n > 0.0);
  let hits = v.get("hits").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  Some(View {
    state,
    unread: n("unread").map_or(0, |n| n.min(f64::from(MAX_UNREAD)) as u32),
    seen: n("seen").map_or(0, |n| n.min(1e13) as i64),
    hits: hits.iter().take(MAX_HITS).filter_map(hit).collect(),
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn row(extra: Value) -> Value {
    let mut r = json!({"platform": "kick", "channel": "x_q", "username": "bob", "display_name": "Bob",
      "snippet": "hey me_dev", "matched_at": "2026-12-20T10:00:00.000Z", "url": "/logs/kick/x_q?m=1"});
    r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    r
  }

  #[test]
  fn a_list_is_read_field_by_field() {
    let v =
      read(&json!({"state": "done", "on": true, "unread": 2, "seen": 1_760_000_000_000u64, "hits": [row(json!({}))]}))
        .unwrap();
    assert_eq!((v.state, v.unread, v.seen), (State::Done, 2, 1_760_000_000_000));
    assert_eq!(v.hits.len(), 1);
    let h = &v.hits[0];
    assert_eq!((h.platform, &*h.channel, &*h.name, &*h.snippet), (Platform::Kick, "x_q", "Bob", "hey me_dev"));
    assert_eq!(h.url.as_deref(), Some("https://heatsync.org/logs/kick/x_q?m=1"));
    assert!(h.at > 1_700_000_000_000);
  }

  #[test]
  fn the_notes_have_no_list_to_show() {
    for (s, listed) in
      [("off", false), ("no-name", false), ("setting-up", false), ("pending", true), ("timeout", true), ("done", true)]
    {
      let v = read(&json!({"state": s})).unwrap();
      assert_eq!((v.state.listed(), v.unread, v.hits.len()), (listed, 0, 0), "{s}");
    }
  }

  #[test]
  fn a_link_never_leaves_the_site() {
    for bad in [
      "https://evil.example/x",
      "//evil.example/x",
      "/\\evil.example",
      "logs/x",
      "/a b",
      "/a\nb",
      &format!("/{}", "x".repeat(600)),
    ] {
      let v = read(&json!({"state": "done", "hits": [row(json!({"url": bad}))]})).unwrap();
      assert_eq!(v.hits.len(), 1, "a bad link costs the link, not the line");
      assert_eq!(v.hits[0].url, None, "{bad:?}");
    }
    let v = read(&json!({"state": "done", "hits": [row(json!({"url": null}))]})).unwrap();
    assert_eq!(v.hits[0].url, None);
  }

  #[test]
  fn hostile_answers_are_bounded_or_nothing() {
    assert_eq!(read(&json!({"state": "nope"})), None);
    assert_eq!(read(&json!({"state": 4})), None);
    assert_eq!(read(&json!("x")), None);
    assert_eq!(read(&json!({})), None);
    let long = "y".repeat(2000);
    let many: Vec<Value> =
      (0..80).map(|_| row(json!({"snippet": long, "channel": long, "display_name": long}))).collect();
    let v = read(&json!({"state": "done", "unread": 1e12, "seen": -4, "hits": many})).unwrap();
    assert_eq!((v.hits.len(), v.unread, v.seen), (MAX_HITS, 999, 0));
    assert_eq!(v.hits[0].snippet.chars().count(), MAX_SNIPPET);
    assert_eq!(v.hits[0].channel.chars().count(), MAX_CHANNEL);
    assert_eq!(v.hits[0].name.chars().count(), MAX_NAME);
    // a row that names no platform or time is dropped; the rest stay
    let v = read(&json!({"state": "done", "hits": [
      row(json!({"platform": "myspace"})), row(json!({"matched_at": "soon"})), row(json!({"matched_at": null})), row(json!({}))]}))
    .unwrap();
    assert_eq!(v.hits.len(), 1);
    // a username stands in for a missing display name; control bytes never reach a row
    let v = read(
      &json!({"state": "done", "hits": [row(json!({"display_name": null, "username": "a\nb", "snippet": "x\u{7}y"}))]}),
    )
    .unwrap();
    assert_eq!((&*v.hits[0].name, &*v.hits[0].snippet), ("a b", "x y"));
  }
}
