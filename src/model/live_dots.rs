// which open channels are live, for the red dot on their tab (ext data-live): heatsync's live-status
// answer for twitch and kick, a go-live or sign-off the moment the socket says so, and heatsync's live lookup
// for a youtube feed (a relay being connected is chat joined, not proof of a stream: it routes a line and
// lights no dot). pure: no ui, no net
use std::collections::HashSet;

use serde_json::Value;

use super::ident;
use super::message::Platform;

// the server reads this many names of each platform a call and drops the rest
pub const BATCH: usize = 20;

// channel keys, lowercase
pub type Names = Vec<Box<str>>;

// marks: twitch and kick as the poll and the socket say, youtube as its relay says (where a line goes).
// confirmed: the youtube feeds heatsync's live lookup said yes to, the only youtube marks a tab dot reads
// what a live-status answer says besides who is live: the game each is playing and the names it could not check
#[derive(Default, Clone, Debug)]
pub struct Facts {
  pub games: std::collections::HashMap<(Platform, Box<str>), Box<str>>,
  pub unknown: HashSet<(Platform, Box<str>)>,
}

// `games` / `kickGames` (login → game) and `unknown` / `kickUnknown` (names it could not ask about), each bounded
// and checked; anything not that shape is left out
pub fn facts(v: &Value) -> Facts {
  let mut f = Facts::default();
  for (key, p) in [("games", Platform::Twitch), ("kickGames", Platform::Kick)] {
    if let Some(o) = v.get(key).and_then(Value::as_object) {
      for (name, g) in o.iter().take(BATCH) {
        let name = name.to_ascii_lowercase();
        let game = g.as_str().map(super::stream_events::clean).filter(|g| !g.is_empty());
        if let (true, Some(game)) = (askable(p, &name), game) {
          f.games.insert((p, name.into()), game);
        }
      }
    }
  }
  for (key, p) in [("unknown", Platform::Twitch), ("kickUnknown", Platform::Kick)] {
    if let Some(a) = v.get(key).and_then(Value::as_array) {
      for name in a.iter().filter_map(Value::as_str).take(BATCH) {
        let name = name.to_ascii_lowercase();
        if askable(p, &name) {
          f.unknown.insert((p, name.into()));
        }
      }
    }
  }
  f
}

#[derive(Default)]
pub struct Live {
  marks: HashSet<(Platform, Box<str>)>,
  confirmed: HashSet<Box<str>>,
  pub rows: super::tab_rows::Rows,
  pub joins: super::joinrow::Joins,
}

impl Live {
  pub fn has(&self, p: Platform, key: &str) -> bool {
    self.marks.contains(&(p, key.to_ascii_lowercase().into()))
  }

  // true when it changed
  pub fn set(&mut self, p: Platform, key: &str, on: bool) -> bool {
    let k = (p, key.to_ascii_lowercase().into());
    if on { self.marks.insert(k) } else { self.marks.remove(&k) }
  }

  // one answer: of the channels asked, the ones it names are live and the rest are not. a youtube answer is
  // heatsync's own lookup and moves the confirmed marks, never the relay's
  pub fn answer(&mut self, p: Platform, asked: &[Box<str>], live: &[Box<str>]) -> bool {
    let mut changed = false;
    for a in asked {
      let on = live.iter().any(|l| l.eq_ignore_ascii_case(a));
      changed |= if p == Platform::Youtube {
        let k: Box<str> = a.to_ascii_lowercase().into();
        if on { self.confirmed.insert(k) } else { self.confirmed.remove(&k) }
      } else {
        self.set(p, a, on)
      };
    }
    changed
  }

  // a tab's red dot (ext tabIsLiveFromSets): the tab is live when one of its channels is. twitch and kick as the poll
  // and the socket say; a youtube feed only when heatsync's live lookup said yes. its relay being connected is
  // chat joined (a replay, a rerun, an ended stream) and says nothing, on a tab with twitch or kick or without
  pub fn tab(&self, sources: &[(Platform, Box<str>)]) -> bool {
    sources.iter().any(|(p, k)| {
      if *p == Platform::Youtube { self.confirmed.contains(&*k.to_ascii_lowercase()) } else { self.has(*p, k) }
    })
  }

  // only channels still open keep a mark
  pub fn keep(&mut self, open: impl Fn(Platform, &str) -> bool) {
    self.marks.retain(|(p, k)| open(*p, k));
    self.confirmed.retain(|k| open(Platform::Youtube, k));
  }
}

// what the server would read: twitch logins, kick slugs (letters, digits, `_`, `-`, up to 25)
pub fn askable(p: Platform, key: &str) -> bool {
  match p {
    Platform::Twitch => ident::twitch_login(key),
    Platform::Kick => {
      (1..=25).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }
    Platform::Youtube => yt_name(key).is_some(),
  }
}

// a youtube key as /api/live/info takes it: the handle without its `@`, a channel id or a video id, lowercase.
// heatsync answers yes for a handle only when it knows the channel (followed, or a leg of a simulcast), and for an id
// whenever the stream is in its live pool
pub fn yt_name(key: &str) -> Option<String> {
  let k = key.trim_start_matches('@').to_ascii_lowercase();
  ((1..=32).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))).then_some(k)
}

// the channels asked, less the ones the server could not ask about
pub fn answered(asked: &[Box<str>], unknown: &[Box<str>]) -> Names {
  asked.iter().filter(|a| !unknown.iter().any(|u| u.eq_ignore_ascii_case(a))).cloned().collect()
}

// what one live-status call said, per platform: who is live (None: the list was left out, keep what we had) and who
// the server could not ask about (`unknown`, `kickUnknown`: a twitch or kick outage inside a 200). those are no
// answer either way, so they are left out of what was asked and keep the dot they had
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Answer {
  pub twitch: Option<Names>,
  pub kick: Option<Names>,
  pub twitch_unknown: Names,
  pub kick_unknown: Names,
}

// `{live: [...], kickLive: [...], unknown?: [...], kickUnknown?: [...]}`, each list checked and bounded
pub fn parse(v: &Value) -> Answer {
  let list = |k: &str, p: Platform| {
    v.get(k).and_then(Value::as_array).map(|a| {
      a.iter()
        .filter_map(Value::as_str)
        .map(str::to_ascii_lowercase)
        .filter(|s| askable(p, s))
        .take(BATCH)
        .map(Into::into)
        .collect::<Names>()
    })
  };
  Answer {
    twitch: list("live", Platform::Twitch),
    kick: list("kickLive", Platform::Kick),
    twitch_unknown: list("unknown", Platform::Twitch).unwrap_or_default(),
    kick_unknown: list("kickUnknown", Platform::Kick).unwrap_or_default(),
  }
}

// `/api/live/info` for a youtube feed: its `isLive`. none when it did not answer (an error body, `unknown`, no flag)
pub fn parse_yt(v: &Value) -> Option<bool> {
  if v.get("error").is_some() || v.get("unknown").and_then(Value::as_bool) == Some(true) {
    return None;
  }
  v.get("isLive").and_then(Value::as_bool)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn an_answer_marks_the_asked_and_leaves_the_rest() {
    let mut l = Live::default();
    l.set(Platform::Kick, "ad_x", true);
    let asked: Vec<Box<str>> = vec!["x_q".into(), "fo_one".into()];
    assert!(l.answer(Platform::Twitch, &asked, &["X_Q".into()]));
    assert!(l.has(Platform::Twitch, "x_q") && !l.has(Platform::Twitch, "fo_one"));
    assert!(l.has(Platform::Kick, "ad_x"), "another platform's mark stays");
    assert!(!l.answer(Platform::Twitch, &asked, &["x_q".into()]), "same answer, no change");
    l.keep(|p, k| p == Platform::Twitch && k == "x_q");
    assert!(!l.has(Platform::Kick, "ad_x"));
  }

  // GET /api/platform/live-status as heatsync answered it (names made up), primevideo asked on both and named in neither
  const RECORDED: &str = include_str!("../../tests/fixtures/live_status_2026-12-28.json");

  fn recorded() -> Value {
    serde_json::from_str(RECORDED).unwrap()
  }

  #[test]
  fn a_channel_the_recorded_answer_leaves_out_is_not_live_whatever_lit_it() {
    let a = parse(&recorded()["answer"]);
    let (t, k) = (a.twitch.unwrap(), a.kick.unwrap());
    assert_eq!((t.len(), k.len()), (2, 1));
    let mut l = Live::default();
    // a went-live row on the socket lit them; the poll's answer is the truth
    l.set(Platform::Twitch, "primevideo", true);
    l.set(Platform::Kick, "primevideo", true);
    assert!(l.answer(Platform::Twitch, &["primevideo".into(), "x_q".into()], &t));
    assert!(l.answer(Platform::Kick, &["primevideo".into(), "ad_x".into()], &k));
    assert!(!l.has(Platform::Twitch, "primevideo") && !l.has(Platform::Kick, "primevideo"));
    assert!(l.has(Platform::Twitch, "x_q") && l.has(Platform::Kick, "ad_x"));
  }

  // GET /api/platform/live-status while twitch could not be asked: 200, nobody named live, the asked names under
  // `unknown` (kick answered, and `kickUnknown` is kick's own) — recorded shape from the server's route
  #[test]
  fn a_name_the_server_could_not_ask_about_is_no_answer_and_keeps_its_dot() {
    let a = parse(&recorded()["twitch_down"]);
    assert_eq!(a.twitch, Some(vec![]), "an empty live list, which alone reads as nobody live");
    assert_eq!(a.twitch_unknown, vec![Box::<str>::from("primevideo"), "x_q".into()]);
    assert_eq!(a.kick, Some(vec![Box::<str>::from("ad_x")]));
    assert!(a.kick_unknown.is_empty());
    // the net layer asks only what was not unknown, so x_q keeps its dot and primevideo stays dark
    let mut l = Live::default();
    l.set(Platform::Twitch, "x_q", true);
    let asked: Vec<Box<str>> = ["primevideo", "x_q"].into_iter().map(Into::into).collect();
    let asked = answered(&asked, &a.twitch_unknown);
    assert!(asked.is_empty() && !l.answer(Platform::Twitch, &asked, &a.twitch.unwrap()));
    assert!(l.has(Platform::Twitch, "x_q"));
  }

  #[test]
  fn a_youtube_feed_lights_a_tab_only_on_heatsyncs_yes_never_on_its_relay() {
    let src = |v: &[(Platform, &str)]| v.iter().map(|(p, k)| (*p, Box::<str>::from(*k))).collect::<Vec<_>>();
    let yt_only = src(&[(Platform::Youtube, "@fo_one")]);
    let mixed = src(&[(Platform::Twitch, "primevideo"), (Platform::Youtube, "UCabc_def")]);
    let mut l = Live::default();
    l.set(Platform::Youtube, "@fo_one", true);
    l.set(Platform::Youtube, "ucabc_def", true);
    assert!(!l.tab(&yt_only) && !l.tab(&mixed), "chat joined says nothing");
    assert!(l.has(Platform::Youtube, "@fo_one"), "the feed still takes a line");
    // the recorded /api/live/info answers: a live pool row, and a handle it does not know
    let yes = parse_yt(&recorded()["youtube_live"]).unwrap();
    let no = parse_yt(&recorded()["youtube_unknown_handle"]).unwrap();
    assert!(yes && !no);
    assert!(l.answer(Platform::Youtube, &["ucabc_def".into()], &["ucabc_def".into()]));
    assert!(l.tab(&mixed), "a mixed tab lights on its youtube yes while twitch is off");
    assert!(!l.tab(&yt_only));
    l.answer(Platform::Youtube, &["@fo_one".into()], &["@fo_one".into()]);
    assert!(l.tab(&yt_only));
    // its no, and the tab closing, take it away; no answer (not asked here) keeps it
    assert!(l.answer(Platform::Youtube, &["@fo_one".into()], &[]));
    assert!(!l.tab(&yt_only) && l.tab(&mixed));
    l.keep(|p, _| p == Platform::Twitch);
    assert!(!l.tab(&mixed));
    for bad in [json!({"isLive": false, "unknown": true}), json!({"error": "x"}), json!({}), json!([1])] {
      assert_eq!(parse_yt(&bad), None, "{bad}");
    }
    assert_eq!(yt_name("@Fo_One").as_deref(), Some("fo_one"));
    assert_eq!(yt_name("a b"), None);
  }

  #[test]
  fn a_hostile_answer_is_bounded_and_checked() {
    let many: Vec<String> = (0..100).map(|i| format!("c{i}")).collect();
    let v = json!({"live": many, "kickLive": ["ok-slug", "bad slug", "<b>", 7], "unknown": ["<x>", "ok_1"]});
    let a = parse(&v);
    assert_eq!(a.twitch.unwrap().len(), BATCH);
    assert_eq!(a.kick.unwrap(), vec![Box::<str>::from("ok-slug")]);
    assert_eq!(a.twitch_unknown, vec![Box::<str>::from("ok_1")]);
    assert_eq!(parse(&json!({"error": "rate limited"})), Answer::default(), "no lists: keep the dots");
  }
}
