// which open channels are live, for the red dot on their tab (ext data-live): heatsync's live-status
// answer for twitch and kick, a go-live or sign-off the moment the socket says so, and a youtube feed
// while its relay is connected. pure: no ui, no net
use std::collections::HashSet;

use serde_json::Value;

use super::ident;
use super::message::Platform;

// the server reads this many names of each platform a call and drops the rest
pub const BATCH: usize = 20;

// channel keys, lowercase
pub type Names = Vec<Box<str>>;

#[derive(Default)]
pub struct Live(HashSet<(Platform, Box<str>)>);

impl Live {
  pub fn has(&self, p: Platform, key: &str) -> bool {
    self.0.contains(&(p, key.to_ascii_lowercase().into()))
  }

  // true when it changed
  pub fn set(&mut self, p: Platform, key: &str, on: bool) -> bool {
    let k = (p, key.to_ascii_lowercase().into());
    if on { self.0.insert(k) } else { self.0.remove(&k) }
  }

  // one answer: of the channels asked, the ones it names are live and the rest are not
  pub fn answer(&mut self, p: Platform, asked: &[Box<str>], live: &[Box<str>]) -> bool {
    let mut changed = false;
    for a in asked {
      changed |= self.set(p, a, live.iter().any(|l| l.eq_ignore_ascii_case(a)));
    }
    changed
  }

  // a tab's red dot (ext tabIsLiveFromSets): a tab with a twitch or kick channel is live when one of those is, as the
  // 90s poll and the socket say. a youtube feed's relay being connected is chat joined, not a stream proof (a replay,
  // a rerun, a stream that ended), and no poll corrects it, so it never lights a tab that has a twitch or kick
  // channel; only a youtube-only tab is lit by its relay
  pub fn tab(&self, sources: &[(Platform, Box<str>)]) -> bool {
    let main = |p: Platform| p != Platform::Youtube;
    let has_main = sources.iter().any(|s| main(s.0));
    sources.iter().any(|(p, k)| (main(*p) || !has_main) && self.has(*p, k))
  }

  // only channels still open keep a mark
  pub fn keep(&mut self, open: impl Fn(Platform, &str) -> bool) {
    self.0.retain(|(p, k)| open(*p, k));
  }
}

// what the server would read: twitch logins, kick slugs (letters, digits, `_`, `-`, up to 25)
pub fn askable(p: Platform, key: &str) -> bool {
  match p {
    Platform::Twitch => ident::twitch_login(key),
    Platform::Kick => {
      (1..=25).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }
    Platform::Youtube => false,
  }
}

// `{live: [...], kickLive: [...]}`: each list the server named, checked and bounded. a list it left out is
// None (keep what we had), not "nobody is live"
pub fn parse(v: &Value) -> (Option<Names>, Option<Names>) {
  let list = |k: &str, p: Platform| {
    v.get(k).and_then(Value::as_array).map(|a| {
      a.iter()
        .filter_map(Value::as_str)
        .map(str::to_ascii_lowercase)
        .filter(|s| askable(p, s))
        .take(BATCH)
        .map(Into::into)
        .collect()
    })
  };
  (list("live", Platform::Twitch), list("kickLive", Platform::Kick))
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
    let (t, k) = parse(&recorded()["answer"]);
    let (t, k) = (t.unwrap(), k.unwrap());
    assert_eq!((t.len(), k.len()), (2, 1));
    let mut l = Live::default();
    // a went-live row on the socket, and a youtube relay, lit them; the poll's answer is the truth
    l.set(Platform::Twitch, "primevideo", true);
    l.set(Platform::Kick, "primevideo", true);
    assert!(l.answer(Platform::Twitch, &["primevideo".into(), "x_q".into()], &t));
    assert!(l.answer(Platform::Kick, &["primevideo".into(), "ad_x".into()], &k));
    assert!(!l.has(Platform::Twitch, "primevideo") && !l.has(Platform::Kick, "primevideo"));
    assert!(l.has(Platform::Twitch, "x_q") && l.has(Platform::Kick, "ad_x"));
  }

  #[test]
  fn a_youtube_relay_never_lights_a_tab_that_has_a_twitch_or_kick_channel() {
    let src = |v: &[(Platform, &str)]| v.iter().map(|(p, k)| (*p, Box::<str>::from(*k))).collect::<Vec<_>>();
    let mut l = Live::default();
    l.set(Platform::Youtube, "@primevideo", true);
    let mixed = src(&[(Platform::Twitch, "primevideo"), (Platform::Youtube, "@primevideo")]);
    assert!(!l.tab(&mixed), "the recorded poll says primevideo is off; its youtube relay is only chat");
    assert!(!l.tab(&src(&[(Platform::Kick, "primevideo"), (Platform::Youtube, "@primevideo")])));
    assert!(l.tab(&src(&[(Platform::Youtube, "@primevideo")])), "a youtube-only tab is its relay's");
    assert!(l.has(Platform::Youtube, "@primevideo"), "the feed still counts as live for where a line goes");
    l.set(Platform::Twitch, "primevideo", true);
    assert!(l.tab(&mixed));
    l.set(Platform::Twitch, "primevideo", false);
    l.set(Platform::Kick, "x_q", true);
    assert!(l.tab(&src(&[(Platform::Twitch, "primevideo"), (Platform::Kick, "x_q")])), "any one leg lights it");
  }

  #[test]
  fn a_hostile_answer_is_bounded_and_checked() {
    let many: Vec<String> = (0..100).map(|i| format!("c{i}")).collect();
    let v = json!({"live": many, "kickLive": ["ok-slug", "bad slug", "<b>", 7]});
    let (t, k) = parse(&v);
    assert_eq!(t.unwrap().len(), BATCH);
    assert_eq!(k.unwrap(), vec![Box::<str>::from("ok-slug")]);
    assert_eq!(parse(&json!({"error": "rate limited"})), (None, None), "no lists: keep the dots");
  }
}
