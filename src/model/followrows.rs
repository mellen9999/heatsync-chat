// who you follow that is live, read at twitch itself (helix Get Followed Streams) by a device that has a twitch
// sign-in and no heatsync account: the snapshot of one poll, and the `follow:stream:*` frames the difference from
// the poll before it says. the frames are the ones heatsync's server would have sent, so the socket task reads
// them like any other (routing to open tabs, the went-live hold, the switches, the followed list). pure: no net
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::ident;
use super::stream_events::clean;

// most live follows read in one poll (10 pages of 100): a poll that runs into it is partial, and says nobody left
pub const MAX_LIVE: usize = 1000;
// a channel missing from this many polls in a row has signed off (a twitch hiccup that drops one is not a sign-off)
const GONE_AFTER: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
  pub game: Box<str>,
  pub title: Box<str>,
  pub name: Box<str>,
  pub id: Box<str>,
}

// one page of Get Followed Streams: (login, row) in twitch's order, and the next cursor. None = no list in the body.
// hostile: logins are twitch's own shape, text is cleaned and bounded, an id is plain digits
pub type Page = (Vec<(Box<str>, Row)>, Option<String>);

pub fn parse_page(v: &Value) -> Option<Page> {
  let list = v.get("data")?.as_array()?;
  let text = |s: &Value, k: &str| clean(s.get(k).and_then(Value::as_str).unwrap_or(""));
  let rows = list
    .iter()
    .take(100)
    .filter_map(|s| {
      let login = s.get("user_login").and_then(Value::as_str)?.to_ascii_lowercase();
      if !ident::twitch_room(&login) || s.get("type").and_then(Value::as_str).is_some_and(|t| t != "live") {
        return None;
      }
      let id = s
        .get("user_id")
        .and_then(Value::as_str)
        .filter(|i| (1..=20).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_digit()));
      let name = text(s, "user_name");
      let row = Row {
        game: text(s, "game_name"),
        title: text(s, "title"),
        name: if name.eq_ignore_ascii_case(&login) { name } else { "".into() },
        id: id.unwrap_or("").into(),
      };
      Some((login.into(), row))
    })
    .collect();
  Some((rows, super::import::cursor(v)))
}

fn frame(kind: &str, login: &str, row: &Row, prev: Option<&str>) -> Value {
  let mut f = json!({"type": kind, "platform": "twitch", "channel": login, "game": &*row.game, "title": &*row.title});
  if !row.name.is_empty() {
    f["displayName"] = json!(&*row.name);
  }
  if !row.id.is_empty() {
    f["userId"] = json!(&*row.id);
  }
  if let Some(p) = prev {
    f["prevGame"] = json!(p);
  }
  f
}

// what the last whole poll said, and how many polls in a row each channel has been missing since
#[derive(Default)]
pub struct Tracker {
  live: Option<BTreeMap<Box<str>, Row>>,
  missing: BTreeMap<Box<str>, u8>,
}

impl Tracker {
  // a different login, or none: the next poll is a baseline again
  pub fn reset(&mut self) {
    *self = Tracker::default();
  }

  pub fn started(&self) -> bool {
    self.live.is_some()
  }

  // the poll's answer. the first is the baseline and says nothing (what was already live is not news). after it:
  // a channel not there before went live, one whose game changed switched, and one gone for two polls signed off.
  // `whole` = every page was read; a partial answer (a page failed, the cap) names no sign-offs
  pub fn step(&mut self, now: Vec<(Box<str>, Row)>, whole: bool) -> Vec<Value> {
    let now: BTreeMap<Box<str>, Row> = now.into_iter().take(MAX_LIVE).collect();
    let Some(prev) = self.live.take() else {
      self.live = Some(now);
      return Vec::new();
    };
    let mut out = Vec::new();
    let mut kept = BTreeMap::new();
    for (login, row) in &now {
      self.missing.remove(login);
      match prev.get(login) {
        None => out.push(frame("follow:stream:online", login, row, None)),
        Some(was) if was.game != row.game && !row.game.is_empty() => {
          out.push(frame("follow:stream:update", login, row, Some(&was.game)));
        }
        Some(_) => {}
      }
      kept.insert(login.clone(), row.clone());
    }
    for (login, was) in prev.into_iter().filter(|(l, _)| !now.contains_key(l)) {
      if !whole {
        kept.insert(login, was);
        continue;
      }
      let n = self.missing.entry(login.clone()).or_insert(0);
      *n += 1;
      if *n >= GONE_AFTER {
        self.missing.remove(&login);
        out.push(frame("follow:stream:offline", &login, &was, None));
      } else {
        kept.insert(login, was);
      }
    }
    self.live = Some(kept);
    out
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn row(game: &str) -> Row {
    Row { game: game.into(), title: "t".into(), name: "".into(), id: "11".into() }
  }

  fn poll(list: &[(&str, &str)]) -> Vec<(Box<str>, Row)> {
    list.iter().map(|(l, g)| ((*l).into(), row(g))).collect()
  }

  fn kinds(f: &[Value]) -> Vec<String> {
    f.iter()
      .map(|v| {
        format!("{} {} {}", v["type"].as_str().unwrap(), v["channel"].as_str().unwrap(), v["game"].as_str().unwrap())
      })
      .collect()
  }

  #[test]
  fn the_first_poll_is_a_baseline_and_says_nothing() {
    let mut t = Tracker::default();
    assert!(!t.started());
    assert!(t.step(poll(&[("alpha", "Chess"), ("beta", "Go")]), true).is_empty());
    assert!(t.started());
    assert!(t.step(poll(&[("alpha", "Chess"), ("beta", "Go")]), true).is_empty(), "nothing changed, nothing said");
  }

  #[test]
  fn a_new_channel_went_live_and_a_new_game_is_a_switch_with_the_one_before() {
    let mut t = Tracker::default();
    t.step(poll(&[("alpha", "Chess")]), true);
    let f = t.step(poll(&[("alpha", "Go"), ("beta", "Chess")]), true);
    assert_eq!(kinds(&f), ["follow:stream:update alpha Go", "follow:stream:online beta Chess"]);
    assert_eq!(f[0]["prevGame"], "Chess");
    assert_eq!(f[1]["userId"], "11");
    assert!(f[1].get("prevGame").is_none());
    // a stream that lost its category is no switch
    assert!(t.step(poll(&[("alpha", ""), ("beta", "Chess")]), true).is_empty());
  }

  #[test]
  fn a_sign_off_needs_two_polls_and_a_partial_poll_names_none() {
    let mut t = Tracker::default();
    t.step(poll(&[("alpha", "Chess"), ("beta", "Go")]), true);
    assert!(t.step(poll(&[("beta", "Go")]), true).is_empty(), "one missed poll is a hiccup");
    // back: still the same stream, no second went-live
    assert!(t.step(poll(&[("alpha", "Chess"), ("beta", "Go")]), true).is_empty());
    assert!(t.step(poll(&[("beta", "Go")]), false).is_empty(), "a partial poll proves nothing");
    assert!(t.step(poll(&[("beta", "Go")]), false).is_empty());
    assert!(t.step(poll(&[("beta", "Go")]), true).is_empty(), "the first whole miss");
    let f = t.step(poll(&[("beta", "Go")]), true);
    assert_eq!(kinds(&f), ["follow:stream:offline alpha Chess"]);
    // and a later return is a new go-live
    assert_eq!(kinds(&t.step(poll(&[("alpha", "Chess"), ("beta", "Go")]), true)), ["follow:stream:online alpha Chess"]);
  }

  #[test]
  fn a_reset_makes_the_next_poll_a_baseline_again() {
    let mut t = Tracker::default();
    t.step(poll(&[("alpha", "Chess")]), true);
    t.reset();
    assert!(t.step(poll(&[("alpha", "Chess"), ("beta", "Go")]), true).is_empty());
  }

  #[test]
  fn a_page_is_checked_before_it_is_believed() {
    let page = json!({"data": [
      {"user_id": "5", "user_login": "Alpha", "user_name": "Alpha", "game_name": "Chess\nboard", "title": "hi", "type": "live"},
      {"user_id": "x1", "user_login": "beta", "user_name": "Bé", "game_name": "", "title": ""},
      {"user_id": "6", "user_login": "bad name", "type": "live"},
      {"user_id": "7", "user_login": "reruns", "type": "vodcast"},
      {"nothing": 1}
    ], "pagination": {"cursor": "abc123"}});
    let (rows, next) = parse_page(&page).unwrap();
    assert_eq!(next.as_deref(), Some("abc123"));
    assert_eq!(rows.len(), 2);
    assert_eq!((&*rows[0].0, &*rows[0].1.name, &*rows[0].1.id), ("alpha", "Alpha", "5"));
    assert!(!rows[0].1.game.contains('\n'));
    assert_eq!(
      (&*rows[1].1.name, &*rows[1].1.id),
      ("", ""),
      "a name that is not the login in other letters is dropped; a bad id too"
    );
    assert!(parse_page(&json!({"data": "x"})).is_none());
    assert!(parse_page(&Value::Null).is_none());
  }
}
