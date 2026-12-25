// which followed channels show their event lines (went live / switched to / went offline), and for which games a
// "switched to" line shows: the editing half of the site's shared/follow-event-filters.ts. the SERVER applies the
// two account settings where it sends follow events, so every app obeys with no filter of its own; this file only
// edits them, by the same rules the site's list and row menu use, so "show" and "hide" mean one thing everywhere.
//
//   followEventChannels = { mode, list }   mode 'all': every follow shows except the listed channels (new follows
//                                          show); mode 'only': only the listed channels show (new follows stay
//                                          hidden). the list is always the minority
//   followEventGames = [names]             empty = every game; else a "switched to X" line shows only for these
//
// channel keys: a twitch login stays bare, any other platform is `platform/login`, always lowercase
use serde_json::{Value, json};

use super::message::Platform;

pub const CHANNELS_KEY: &str = "followEventChannels";
pub const GAMES_KEY: &str = "followEventGames";
pub const MAX_CHANNELS: usize = 3000;
// the channels hidden on this device while signed out (the ext's hs_follow_hidden_device): a short list, no mode
pub const DEVICE_MAX: usize = 300;
pub const MAX_GAMES: usize = 200;
pub const MAX_GAME_LEN: usize = 100;
const MAX_KEY_LEN: usize = 48;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Channels {
  // true = mode 'only' (the list is what shows), false = mode 'all' (the list is what is hidden)
  pub only: bool,
  pub list: Vec<String>,
}

fn bare_twitch(k: &str) -> bool {
  (1..=25).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn other(k: &str) -> bool {
  let Some((p, name)) = k.split_once('/') else { return false };
  (p == "kick" || p == "youtube")
    && (1..=40).contains(&name.chars().count())
    && !name.contains(char::is_whitespace)
    && !name.contains('/')
}

// one list entry as stored: trimmed, lowercase, and a real key
pub fn clean_key(raw: &str) -> Option<String> {
  let k = raw.trim().to_lowercase();
  (k.len() <= MAX_KEY_LEN && (bare_twitch(&k) || other(&k))).then_some(k)
}

// a channel as the list holds it, from a platform and a name
pub fn key(p: Platform, channel: &str) -> Option<String> {
  let login = channel.trim().trim_start_matches('@');
  match p {
    Platform::Twitch => clean_key(login),
    _ => clean_key(&format!("{}/{login}", p.name())),
  }
}

// the stored value, or None when it is not a well-formed one (wrong shape, a bad entry, too many)
pub fn parse_channels(v: &Value) -> Option<Channels> {
  let o = v.as_object()?;
  if o.keys().any(|k| k != "mode" && k != "list") {
    return None;
  }
  let only = match o.get("mode")?.as_str()? {
    "all" => false,
    "only" => true,
    _ => return None,
  };
  let raw = o.get("list")?.as_array()?;
  if raw.len() > MAX_CHANNELS {
    return None;
  }
  let mut list: Vec<String> = Vec::with_capacity(raw.len());
  for r in raw {
    let k = clean_key(r.as_str()?)?;
    if !list.contains(&k) {
      list.push(k);
    }
  }
  Some(Channels { only, list })
}

impl Channels {
  pub fn value(&self) -> Value {
    json!({ "mode": if self.only { "only" } else { "all" }, "list": self.list })
  }

  pub fn shown(&self, key: &str) -> bool {
    self.only == self.list.iter().any(|k| k == key)
  }

  // `keys` made shown or hidden. `everything` says `keys` is every channel there is (no filter typed): the answer
  // is then the plain mode with an empty list, "check all" / "uncheck all". else only those keys move, in whichever
  // list the current mode keeps. None = the change would overfill the list
  pub fn set(&self, keys: &[&str], shown: bool, everything: bool) -> Option<Channels> {
    if everything {
      return Some(Channels { only: !shown, list: Vec::new() });
    }
    let mut list = self.list.clone();
    // 'all' keeps the hidden, 'only' keeps the shown: a key joins the list when its wanted answer differs from the mode's
    let joins = if self.only { shown } else { !shown };
    for k in keys {
      let at = list.iter().position(|l| l == k);
      match (joins, at) {
        (true, None) => list.push((*k).to_owned()),
        (false, Some(i)) => {
          list.remove(i);
        }
        _ => {}
      }
    }
    (list.len() <= MAX_CHANNELS).then_some(Channels { only: self.only, list })
  }
}

// the device's hidden list as the file holds it: a json array of channel keys, only real keys, once each
pub fn device_parse(text: &str) -> Channels {
  let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(text) else { return Channels::default() };
  let mut list: Vec<String> = Vec::new();
  for k in rows.iter().filter_map(Value::as_str).filter_map(clean_key) {
    if !list.contains(&k) && list.len() < DEVICE_MAX {
      list.push(k);
    }
  }
  Channels { only: false, list }
}

pub fn device_text(c: &Channels) -> String {
  json!(c.list).to_string()
}

// a list key back to the platform and channel the account's hide route takes
pub fn split_key(k: &str) -> Option<(Platform, &str)> {
  match k.split_once('/') {
    None => Some((Platform::Twitch, k)),
    Some(("kick", c)) => Some((Platform::Kick, c)),
    Some(("youtube", c)) => Some((Platform::Youtube, c)),
    _ => None,
  }
}

// a game as compared: spaces folded, lowercase
pub fn game_key(raw: &str) -> String {
  raw.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

// one game name as stored (typed case kept): spaces folded; None when empty or too long
pub fn clean_game(raw: &str) -> Option<String> {
  let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
  (!name.is_empty() && name.chars().count() <= MAX_GAME_LEN).then_some(name)
}

pub fn parse_games(v: &Value) -> Option<Vec<String>> {
  let a = v.as_array()?;
  if a.len() > MAX_GAMES {
    return None;
  }
  let mut out: Vec<String> = Vec::with_capacity(a.len());
  for r in a {
    let n = clean_game(r.as_str()?)?;
    if !out.iter().any(|g| game_key(g) == game_key(&n)) {
      out.push(n);
    }
  }
  Some(out)
}

// the list with one name added: None when it is not a name or the list is full; a name already there is a no-op
pub fn with_game(games: &[String], raw: &str) -> Option<Vec<String>> {
  let name = clean_game(raw)?;
  if games.iter().any(|g| game_key(g) == game_key(&name)) {
    return Some(games.to_vec());
  }
  if games.len() >= MAX_GAMES {
    return None;
  }
  let mut v = games.to_vec();
  v.push(name);
  Some(v)
}

pub fn without_game(games: &[String], raw: &str) -> Vec<String> {
  let k = game_key(raw);
  games.iter().filter(|g| game_key(g) != k).cloned().collect()
}

// one row of the checklist
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
  pub key: String,
  pub label: String,
}

// every follow, plus any listed channel the follow list does not hold (a kick channel hidden from a row menu, a
// login you unfollowed), so nothing hidden is ever out of reach. sorted by name
pub fn rows(follows: &[(String, String)], listed: &[String]) -> Vec<Row> {
  let mut out: Vec<Row> = follows.iter().map(|(l, d)| Row { key: l.clone(), label: d.clone() }).collect();
  for k in listed {
    if !out.iter().any(|r| r.key == *k) {
      out.push(Row { key: k.clone(), label: k.clone() });
    }
  }
  out.sort_by_key(|r| r.label.to_lowercase());
  out
}

// the rows a search shows: the label or the key holds every typed word
pub fn filter(rows: &[Row], query: &str) -> Vec<Row> {
  let q = query.to_lowercase();
  let words: Vec<&str> = q.split_whitespace().collect();
  rows
    .iter()
    .filter(|r| words.iter().all(|w| r.label.to_lowercase().contains(w) || r.key.contains(w)))
    .cloned()
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn all(l: &[&str]) -> Channels {
    Channels { only: false, list: l.iter().map(|s| (*s).to_owned()).collect() }
  }
  fn only(l: &[&str]) -> Channels {
    Channels { only: true, list: l.iter().map(|s| (*s).to_owned()).collect() }
  }

  #[test]
  fn a_twitch_login_stays_bare_and_any_other_platform_is_namespaced() {
    assert_eq!(key(Platform::Twitch, "Ka_Demo1").as_deref(), Some("ka_demo1"));
    assert_eq!(key(Platform::Kick, "Tr_example").as_deref(), Some("kick/tr_example"));
    assert_eq!(key(Platform::Youtube, "@Handle").as_deref(), Some("youtube/handle"));
    for bad in ["", "a b", &"x".repeat(26), "a/b", "with-dash"] {
      assert_eq!(key(Platform::Twitch, bad), None, "{bad}");
    }
  }

  #[test]
  fn a_channel_reads_as_shown_by_the_mode() {
    assert!(!all(&["a"]).shown("a") && all(&["a"]).shown("b"));
    assert!(only(&["a"]).shown("a") && !only(&["a"]).shown("b"));
    // a new follow shows in all-mode and stays hidden in only-mode, with no write
    assert!(all(&["a"]).shown("newfollow") && !only(&["a"]).shown("newfollow"));
  }

  #[test]
  fn one_toggle_edits_the_list_the_current_mode_keeps() {
    assert_eq!(all(&[]).set(&["a"], false, false), Some(all(&["a"])));
    assert_eq!(all(&["a"]).set(&["a"], true, false), Some(all(&[])));
    assert_eq!(only(&[]).set(&["a"], true, false), Some(only(&["a"])));
    assert_eq!(only(&["a"]).set(&["a"], false, false), Some(only(&[])));
  }

  #[test]
  fn check_all_and_uncheck_all_with_nothing_typed_switch_the_mode_and_empty_the_list() {
    assert_eq!(all(&["a", "kick/b"]).set(&[], true, true), Some(all(&[])));
    assert_eq!(all(&["a"]).set(&[], false, true), Some(only(&[])));
    assert_eq!(only(&["a"]).set(&[], true, true), Some(all(&[])));
  }

  #[test]
  fn with_a_filter_typed_they_move_only_the_filtered_set() {
    assert_eq!(all(&["z"]).set(&["a", "b"], false, false), Some(all(&["z", "a", "b"])));
    assert_eq!(all(&["z", "a", "b"]).set(&["a", "b"], true, false), Some(all(&["z"])));
    assert_eq!(only(&["z"]).set(&["a", "b"], true, false), Some(only(&["z", "a", "b"])));
    assert_eq!(only(&["z", "a"]).set(&["a", "b"], false, false), Some(only(&["z"])));
  }

  #[test]
  fn a_change_that_would_overfill_the_list_is_refused() {
    let names: Vec<String> = (0..MAX_CHANNELS).map(|i| format!("c{i}")).collect();
    let full = Channels { only: false, list: names };
    assert_eq!(full.set(&["one_more"], false, false), None);
    assert!(full.set(&["c1"], true, false).is_some());
  }

  #[test]
  fn the_device_list_is_a_plain_array_of_real_keys_and_keys_split_back_to_a_platform() {
    let c = device_parse(r#"["A","a","kick/B","bad name",3,"youtube/c"]"#);
    assert_eq!(c, all(&["a", "kick/b", "youtube/c"]));
    assert_eq!(device_parse(&device_text(&c)), c);
    assert_eq!(device_parse("{}"), Channels::default());
    assert_eq!(device_parse("not json"), Channels::default());
    let many = json!((0..DEVICE_MAX + 5).map(|i| format!("c{i}")).collect::<Vec<_>>()).to_string();
    assert_eq!(device_parse(&many).list.len(), DEVICE_MAX);
    assert_eq!(split_key("x_q"), Some((Platform::Twitch, "x_q")));
    assert_eq!(split_key("kick/b"), Some((Platform::Kick, "b")));
    assert_eq!(split_key("tiktok/b"), None);
  }

  #[test]
  fn what_may_be_stored() {
    let c = parse_channels(&json!({"mode": "only", "list": ["A", "a", "kick/B"]})).unwrap();
    assert_eq!(c, only(&["a", "kick/b"]));
    assert_eq!(parse_channels(&c.value()), Some(c));
    for bad in [
      json!(null),
      json!([]),
      json!({"mode": "sideways", "list": []}),
      json!({"mode": "all"}),
      json!({"mode": "all", "list": ["bad name"]}),
      json!({"mode": "all", "list": [], "extra": 1}),
    ] {
      assert_eq!(parse_channels(&bad), None, "{bad}");
    }
    assert_eq!(parse_games(&json!(["Chess", "chess", "Just  Chatting"])).unwrap(), ["Chess", "Just Chatting"]);
    assert_eq!(parse_games(&json!([""])), None);
    assert_eq!(parse_games(&json!("x")), None);
  }

  #[test]
  fn games_add_once_whatever_the_case_and_remove_by_name() {
    let chess = vec!["Chess".to_owned()];
    assert_eq!(with_game(&chess, "chess"), Some(chess.clone()));
    assert_eq!(with_game(&chess, "  Just  Chatting ").unwrap(), ["Chess", "Just Chatting"]);
    assert_eq!(without_game(&["Chess".into(), "Rust".into()], "CHESS"), ["Rust"]);
    assert_eq!(with_game(&[], "   "), None);
    assert_eq!(with_game(&[], &"x".repeat(101)), None);
    let full: Vec<String> = (0..MAX_GAMES).map(|i| format!("g{i}")).collect();
    assert_eq!(with_game(&full, "one more"), None);
  }

  #[test]
  fn the_checklist_keeps_listed_channels_the_follows_lack_and_a_search_narrows_it() {
    let follows = vec![("x_q".to_owned(), "x_q".to_owned()), ("fo_one".to_owned(), "Fo_one".to_owned())];
    let r = rows(&follows, &["kick/tr_example".to_owned(), "x_q".to_owned()]);
    assert_eq!(r.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["fo_one", "kick/tr_example", "x_q"]);
    assert_eq!(filter(&r, "X_Q").len(), 1);
    assert_eq!(filter(&r, "kick tr_ex").len(), 1);
    assert_eq!(filter(&r, "").len(), 3);
  }
}
