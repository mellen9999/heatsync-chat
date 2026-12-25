// community mutes (the site's useCommunityMutes, off by default): the names that at least THRESHOLD people muted in
// a channel, asked of heatsync once in a while for every twitch and kick channel a tab holds. their lines are
// hidden in that tab (your own never are). only the channel's name leaves this machine
use std::collections::HashSet;
use std::time::Duration;

use serde_json::Value;

use crate::model::message::Platform;

// how often one channel's list is asked again (the site's refresh)
pub const EVERY: Duration = Duration::from_secs(10 * 60);
// how many people must have muted a name (the site's default)
pub const THRESHOLD: u32 = 25;
// the most names one channel's list holds (the server's own cap)
pub const MAX_NAMES: usize = 500;
// the most channels one run keeps a list for
pub const MAX_ROOMS: usize = 64;

// a channel as the route takes it: what a room's name can be, nothing that changes the path
pub fn askable(p: Platform, room: &str) -> bool {
  matches!(p, Platform::Twitch | Platform::Kick)
    && (1..=64).contains(&room.len())
    && room.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

// one channel's list off the wire: `platform:login` when the row names a platform, else the bare login.
// hostile json: bounded, and a name is plain word characters or it is nothing
pub fn read(v: &Value) -> Option<HashSet<Box<str>>> {
  let rows = v.get("mutes")?.as_array()?;
  Some(
    rows
      .iter()
      .filter_map(|r| {
        let name = r.get("username")?.as_str()?.trim().to_lowercase();
        if !(1..=40).contains(&name.len()) || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
          return None;
        }
        Some(match r.get("platform").and_then(Value::as_str) {
          Some(p @ ("twitch" | "kick" | "youtube")) => format!("{p}:{name}").into(),
          _ => name.into(),
        })
      })
      .take(MAX_NAMES)
      .collect(),
  )
}

// is this person in a list: by the bare name or by `platform:name`
pub fn has(list: &HashSet<Box<str>>, p: Platform, login: &str) -> bool {
  if list.is_empty() {
    return false;
  }
  let who = crate::model::filter::key(login);
  list.contains(&who) || list.contains(format!("{}:{who}", p.name()).as_str())
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_list_is_read_bounded_and_hostile_names_are_nothing() {
    let v = json!({"mutes": [
      {"username": "Troll", "platform": "twitch"},
      {"username": "bare"},
      {"username": "a b"}, {"username": "../x"}, {"username": ""}, {"username": 7}, {"username": "x".repeat(41)},
      {"username": "yt", "platform": "mixer"},
    ]});
    let got = read(&v).unwrap();
    let mut names: Vec<_> = got.iter().map(|n| &**n).collect();
    names.sort();
    assert_eq!(names, ["bare", "twitch:troll", "yt"]);
    assert!(read(&json!({})).is_none() && read(&json!({"mutes": "x"})).is_none(), "no list is a failed ask");
    let many = json!({"mutes": (0..900).map(|i| json!({"username": format!("u{i}")})).collect::<Vec<_>>()});
    assert_eq!(read(&many).unwrap().len(), MAX_NAMES);
  }

  #[test]
  fn a_name_matches_bare_or_with_its_platform() {
    let l: HashSet<Box<str>> = ["bare".into(), "twitch:troll".into()].into();
    assert!(has(&l, Platform::Kick, "Bare") && has(&l, Platform::Twitch, "@bare"));
    assert!(has(&l, Platform::Twitch, "TROLL") && !has(&l, Platform::Kick, "troll"));
    assert!(!has(&HashSet::new(), Platform::Twitch, "troll"));
  }

  #[test]
  fn only_a_twitch_or_kick_room_of_plain_characters_is_asked() {
    assert!(askable(Platform::Twitch, "fo_one") && askable(Platform::Kick, "x-q_c9"));
    for bad in ["", "a b", "a/b", "../x", "a?x=1", &"x".repeat(65)] {
      assert!(!askable(Platform::Twitch, bad), "{bad}");
    }
    assert!(!askable(Platform::Youtube, "fo_one"));
  }
}
