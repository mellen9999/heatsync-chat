// who you follow that is live, read at twitch itself (helix Get Followed Streams) by a device that has a twitch
// sign-in and no heatsync account: the snapshot of one poll, and the `follow:stream:*` frames the difference from
// the poll before it says. the frames are the ones heatsync's server would have sent, so the socket task reads
// them like any other (routing to open tabs, the went-live hold, the switches, the followed list). pure: no net
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::ident;
use super::stream_events::{clean, title};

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
  // when the stream started, unix ms (0: not known): two go-lives found by one poll are told in this order
  pub started: i64,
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
        title: title(s.get("title").and_then(Value::as_str).unwrap_or("")),
        name: if name.eq_ignore_ascii_case(&login) { name } else { "".into() },
        id: id.unwrap_or("").into(),
        started: s.get("started_at").and_then(Value::as_str).and_then(crate::util::time::parse_iso).unwrap_or(0),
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
    // go-lives of one poll are told in the order the streams started (what the server's pushes say), the login's order
    // only between ones that started in the same second or have no start
    let at: Vec<usize> = (0..out.len()).filter(|&i| out[i]["type"] == "follow:stream:online").collect();
    let started = |f: &Value| now.get(f["channel"].as_str().unwrap_or("")).map_or(0, |r| r.started);
    let mut ons: Vec<Value> = at.iter().map(|&i| out[i].clone()).collect();
    ons.sort_by_key(&started);
    for (i, f) in at.into_iter().zip(ons) {
      out[i] = f;
    }
    out
  }
}

// one cycle's frames, the live list's and the channels' own pages': a category set before going live is read on the
// same cycle that finds the stream, and it came first (the extension's order: "switched to X", then "went live — X").
// so a switch to the game a channel went live with is told ahead of that go-live; every other frame keeps its place
pub fn in_order(live: Vec<Value>, pages: Vec<Value>) -> Vec<Value> {
  let key = |f: &Value, k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
  let went: Vec<(String, String)> =
    live.iter().filter(|f| f["type"] == "follow:stream:online").map(|f| (key(f, "channel"), key(f, "game"))).collect();
  let (before, after): (Vec<Value>, Vec<Value>) =
    pages.into_iter().partition(|f| went.contains(&(key(f, "channel"), key(f, "game"))));
  before.into_iter().chain(live).chain(after).collect()
}

// most follows whose game is read (twitch lets nobody follow more than 2000)
pub const MAX_FOLLOWS: usize = 2000;

// one page of Get Followed Channels: the ids of who is followed and the next cursor. None = no list in the body
pub fn parse_follows(v: &Value) -> Option<(Vec<Box<str>>, Option<String>)> {
  let list = v.get("data")?.as_array()?;
  let ids = list
    .iter()
    .take(100)
    .filter_map(|s| s.get("broadcaster_id").and_then(Value::as_str))
    .filter(|i| (1..=20).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_digit()))
    .map(Box::from)
    .collect();
  Some((ids, super::import::cursor(v)))
}

// one answer of Get Channel Information: the category each channel is on, live or not. hostile like `parse_page`
pub fn parse_channels(v: &Value) -> Option<Vec<(Box<str>, Row)>> {
  let list = v.get("data")?.as_array()?;
  let text = |s: &Value, k: &str| clean(s.get(k).and_then(Value::as_str).unwrap_or(""));
  Some(
    list
      .iter()
      .take(100)
      .filter_map(|s| {
        let login = s.get("broadcaster_login").and_then(Value::as_str)?.to_ascii_lowercase();
        if !ident::twitch_room(&login) {
          return None;
        }
        let id = s
          .get("broadcaster_id")
          .and_then(Value::as_str)
          .filter(|i| (1..=20).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_digit()));
        let name = text(s, "broadcaster_name");
        let row = Row {
          game: text(s, "game_name"),
          title: title(s.get("title").and_then(Value::as_str).unwrap_or("")),
          name: if name.eq_ignore_ascii_case(&login) { name } else { "".into() },
          id: id.unwrap_or("").into(),
          started: 0,
        };
        Some((login.into(), row))
      })
      .collect(),
  )
}

// the category every followed channel is on, live or not: twitch's list of live follows never shows a game set before
// going live, and heatsync's server tells it to a signed-in account. a change of it is a `follow:stream:update`, marked
// `by: "channel"` so a channel with a tab open still hears it (a tab's own frames come only for a room the server
// can ask about)
#[derive(Default)]
pub struct Games {
  known: Option<BTreeMap<Box<str>, Row>>,
}

impl Games {
  // a different login, or none: the next read is a baseline again
  pub fn reset(&mut self) {
    *self = Games::default();
  }

  // the read of every followed channel. the first is the baseline and says nothing. after it, a channel on another
  // category than the one held is a switch with the one before; a channel with no category named (or none held) is
  // learned, never a switch. `whole` = every call was read: only then do unfollowed channels leave the book
  pub fn step(&mut self, now: Vec<(Box<str>, Row)>, whole: bool) -> Vec<Value> {
    let now: BTreeMap<Box<str>, Row> = now.into_iter().take(MAX_FOLLOWS).collect();
    let Some(mut known) = self.known.take() else {
      self.known = Some(now);
      return Vec::new();
    };
    let mut out = Vec::new();
    for (login, row) in &now {
      match known.get_mut(login) {
        Some(was) if !was.game.is_empty() && !row.game.is_empty() && was.game != row.game => {
          let mut f = frame("follow:stream:update", login, row, Some(&was.game));
          f["by"] = json!("channel");
          out.push(f);
          *was = row.clone();
        }
        Some(was) if !row.game.is_empty() => *was = row.clone(),
        Some(_) => {}
        None => {
          known.insert(login.clone(), row.clone());
        }
      }
    }
    if whole {
      known.retain(|l, _| now.contains_key(l));
    }
    self.known = Some(known);
    out
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn row(game: &str) -> Row {
    Row { game: game.into(), title: "t".into(), name: "".into(), id: "11".into(), started: 0 }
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

  // greekgodx and itsaident, 12-29: found by one poll, told in the order the streams started, not the alphabet
  #[test]
  fn two_go_lives_of_one_poll_come_in_the_order_the_streams_started() {
    let mut t = Tracker::default();
    t.step(poll(&[("other", "Go")]), true);
    let page = json!({"data": [
      {"user_login": "other", "game_name": "Go", "type": "live"},
      {"user_login": "greekgodx", "game_name": "Go", "type": "live", "started_at": "2026-12-29T19:03:10Z"},
      {"user_login": "itsaident", "game_name": "Go", "type": "live", "started_at": "2026-12-29T19:01:40Z"},
      {"user_login": "zed_9", "game_name": "Go", "type": "live", "started_at": "garbage"}
    ]});
    let (rows, _) = parse_page(&page).unwrap();
    let f = t.step(rows, true);
    assert_eq!(
      kinds(&f),
      ["follow:stream:online zed_9 Go", "follow:stream:online itsaident Go", "follow:stream:online greekgodx Go"],
      "no start sorts first, then by start"
    );
  }

  #[test]
  fn a_reset_makes_the_next_poll_a_baseline_again() {
    let mut t = Tracker::default();
    t.step(poll(&[("alpha", "Chess")]), true);
    t.reset();
    assert!(t.step(poll(&[("alpha", "Chess"), ("beta", "Go")]), true).is_empty());
  }

  fn chans(list: &[(&str, &str)]) -> Vec<(Box<str>, Row)> {
    poll(list)
  }

  // dansgaming's case: the category is set before the stream starts, so the list of live follows never carries it
  #[test]
  fn a_category_set_before_going_live_is_a_switch_read_from_the_channel_not_the_live_list() {
    let mut g = Games::default();
    assert!(g.step(chans(&[("dansgaming", "Just Chatting"), ("other", "Go")]), true).is_empty(), "the baseline");
    assert!(g.step(chans(&[("dansgaming", "Just Chatting"), ("other", "Go")]), true).is_empty(), "nothing moved");
    let f = g.step(chans(&[("dansgaming", "Elden Ring"), ("other", "Go")]), true);
    assert_eq!(kinds(&f), ["follow:stream:update dansgaming Elden Ring"]);
    assert_eq!(f[0]["prevGame"], "Just Chatting");
    assert_eq!(f[0]["by"], "channel");
    assert!(g.step(chans(&[("dansgaming", "Elden Ring"), ("other", "Go")]), true).is_empty(), "told once");
    // a switch back is news
    assert_eq!(
      kinds(&g.step(chans(&[("dansgaming", "Just Chatting")]), true)),
      ["follow:stream:update dansgaming Just Chatting"]
    );
  }

  #[test]
  fn a_channel_with_no_category_named_or_held_is_learned_never_a_switch() {
    let mut g = Games::default();
    g.step(chans(&[("a_1", ""), ("b_2", "Go")]), true);
    assert!(
      g.step(chans(&[("a_1", "Doom"), ("b_2", "")]), true).is_empty(),
      "first category learned; a blank one is no switch"
    );
    assert_eq!(kinds(&g.step(chans(&[("a_1", "Doom"), ("b_2", "Chess")]), true)), ["follow:stream:update b_2 Chess"]);
    assert!(g.step(chans(&[("new_3", "Art")]), false).is_empty(), "a newly followed channel is learned");
    // a partial read keeps who it did not reach, a whole one lets the unfollowed go
    assert!(g.step(chans(&[("a_1", "Doom")]), false).is_empty());
    assert_eq!(kinds(&g.step(chans(&[("b_2", "Go")]), true)), ["follow:stream:update b_2 Go"], "b_2 was still held");
    g.step(chans(&[("a_1", "Doom")]), true);
    assert!(g.step(chans(&[("b_2", "Slots")]), true).is_empty(), "left the book, so back as a new channel");
  }

  // heller, 12-29: Dune -> Stonewards offline, live on Stonewards 22s later, then WARDOGS. the page read and the live list
  // meet on one cycle: the switch is told before the go-live it led into, a later switch after it
  #[test]
  fn an_offline_switch_into_a_go_live_comes_first_and_a_later_switch_stays_after() {
    let mut t = Tracker::default();
    let mut g = Games::default();
    t.step(poll(&[("other", "Go")]), true);
    g.step(chans(&[("heller", "Dune"), ("other", "Go")]), true);
    let cycle = |t: &mut Tracker, g: &mut Games, live: &[(&str, &str)], now: &[(&str, &str)]| {
      in_order(t.step(poll(live), true), g.step(chans(now), true))
    };
    let f =
      cycle(&mut t, &mut g, &[("other", "Go"), ("heller", "Stonewards")], &[("heller", "Stonewards"), ("other", "Go")]);
    assert_eq!(kinds(&f), ["follow:stream:update heller Stonewards", "follow:stream:online heller Stonewards"]);
    assert_eq!(f[0]["prevGame"], "Dune");
    let f = cycle(&mut t, &mut g, &[("other", "Go"), ("heller", "WARDOGS")], &[("heller", "WARDOGS"), ("other", "Go")]);
    // both lists say it; the gate (stream_events::Gate) shows the same words once
    assert_eq!(kinds(&f), ["follow:stream:update heller WARDOGS", "follow:stream:update heller WARDOGS"]);
    assert_eq!(f[0].get("by"), None);
    assert_eq!(f[1]["by"], "channel");
  }

  #[test]
  fn a_reset_makes_the_next_game_read_a_baseline_again() {
    let mut g = Games::default();
    g.step(chans(&[("a_1", "Doom")]), true);
    g.reset();
    assert!(g.step(chans(&[("a_1", "Chess")]), true).is_empty());
  }

  #[test]
  fn follows_and_channel_answers_are_checked_before_they_are_believed() {
    let follows = json!({"data": [
      {"broadcaster_id": "5", "broadcaster_login": "alpha"},
      {"broadcaster_id": "x1"},
      {"broadcaster_id": "123456789012345678901"},
      {"nothing": 1}
    ], "pagination": {"cursor": "abc123"}});
    let (ids, next) = parse_follows(&follows).unwrap();
    assert_eq!((ids.iter().map(|i| &**i).collect::<Vec<_>>(), next.as_deref()), (vec!["5"], Some("abc123")));
    assert!(parse_follows(&json!({"data": 3})).is_none());
    let chans = json!({"data": [
      {"broadcaster_id": "5", "broadcaster_login": "Alpha", "broadcaster_name": "Alpha", "game_name": "Chess\nboard", "title": "hi"},
      {"broadcaster_id": "6", "broadcaster_login": "bad name", "game_name": "Go"},
      {"game_name": "no login"}
    ]});
    let rows = parse_channels(&chans).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((&*rows[0].0, &*rows[0].1.name, &*rows[0].1.id), ("alpha", "Alpha", "5"));
    assert!(!rows[0].1.game.contains('\n'));
    assert!(parse_channels(&Value::Null).is_none());
  }

  // twitch lets a title run to 140: a go-live row shows it whole, never cut at a game name's 100
  #[test]
  fn a_long_stream_title_is_kept_to_twitchs_own_cap() {
    let t = format!("{} !starforge !build", "word ".repeat(24));
    assert!((100..=140).contains(&t.chars().count()));
    let page = json!({"data": [{"user_login": "alpha", "game_name": "Go", "title": &t, "type": "live"}]});
    let (rows, _) = parse_page(&page).unwrap();
    assert_eq!(&*rows[0].1.title, t.as_str());
    let chans = json!({"data": [{"broadcaster_login": "alpha", "game_name": "Go", "title": &t}]});
    assert_eq!(&*parse_channels(&chans).unwrap()[0].1.title, t.as_str());
    let long = "x".repeat(300);
    let page = json!({"data": [{"user_login": "alpha", "title": &long, "type": "live"}]});
    assert_eq!(parse_page(&page).unwrap().0[0].1.title.chars().count(), 140);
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
