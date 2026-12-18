// the account's privacy switches, the ones the website's settings › safety › privacy holds (client/settings/
// registry.js) and the server obeys everywhere: GET /api/settings answers them under `settings`, PUT /api/settings
// `{patches: {key: bool}}` writes one. the key names are the account's storage names, never renamed; the server
// takes only a real boolean for each. this file is the names, the defaults and the read of the answer
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pref {
  // anyone sees that your twitch, kick and youtube accounts are linked
  PublicCrossPlatform,
  // your chat-history stats page is hidden for every login you hold
  HideChatterStats,
  // your lines leave the public chat logs and stop being archived
  HideChatLogs,
  // your channel's public log pages leave the site and stop being archived
  DelistChannelLogs,
  // heatsync keeps the lines that say your name (on by default)
  OwnNameAlerts,
}

pub const N: usize = 5;

// the order the rows go in (the website's)
pub const ALL: [Pref; N] =
  [Pref::PublicCrossPlatform, Pref::HideChatterStats, Pref::HideChatLogs, Pref::DelistChannelLogs, Pref::OwnNameAlerts];

impl Pref {
  pub fn key(self) -> &'static str {
    match self {
      Pref::PublicCrossPlatform => "public_cross_platform",
      Pref::HideChatterStats => "hide_chatter_stats",
      Pref::HideChatLogs => "hide_chat_logs",
      Pref::DelistChannelLogs => "delist_channel_logs",
      Pref::OwnNameAlerts => "ownNameAlerts",
    }
  }

  // what an account that never wrote the key holds (the website's registry default)
  pub fn initial(self) -> bool {
    matches!(self, Pref::OwnNameAlerts)
  }

  pub fn at(self) -> usize {
    ALL.iter().position(|p| *p == self).unwrap_or(0)
  }
}

// what an answer said for each switch: None = it did not say (never read, or not a real boolean)
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Prefs(pub [Option<bool>; N]);

impl Prefs {
  // one switch alone (a write that was taken and could not be read back)
  pub fn only(p: Pref, on: bool) -> Prefs {
    let mut s = Prefs::default();
    s.0[p.at()] = Some(on);
    s
  }
}

// the switches out of a GET /api/settings answer. the answer is hostile: no `settings` object = nothing read; a key
// the account never wrote is the default (that is what it holds); a value that is not a boolean is not read
pub fn read(v: &Value) -> Prefs {
  let Some(s) = v.get("settings").and_then(Value::as_object) else { return Prefs::default() };
  let mut out = Prefs::default();
  for p in ALL {
    out.0[p.at()] = match s.get(p.key()) {
      None => Some(p.initial()),
      Some(Value::Bool(b)) => Some(*b),
      Some(_) => None,
    };
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn the_names_are_the_websites_and_the_defaults_are_off_but_the_name_alerts() {
    let keys: Vec<&str> = ALL.iter().map(|p| p.key()).collect();
    assert_eq!(
      keys,
      ["public_cross_platform", "hide_chatter_stats", "hide_chat_logs", "delist_channel_logs", "ownNameAlerts"]
    );
    assert_eq!(ALL.map(Pref::initial), [false, false, false, false, true]);
    for (i, p) in ALL.iter().enumerate() {
      assert_eq!(p.at(), i);
    }
  }

  #[test]
  fn an_answer_is_read_for_what_it_says_and_nothing_else() {
    let got = read(&json!({"settings": {
      "public_cross_platform": true, "hide_chatter_stats": "yes", "hide_chat_logs": 1, "ownNameAlerts": false,
      "theme": "x"
    }}));
    // a boolean is read, a string or a number is not, a key never written is the default
    assert_eq!(got.0, [Some(true), None, None, Some(false), Some(false)]);
    // no settings object at all: nothing was read, never the defaults drawn as the account's
    for v in [json!({}), json!({"settings": null}), json!({"settings": []}), json!([1]), Value::Null] {
      assert_eq!(read(&v), Prefs::default(), "{v}");
    }
  }

  #[test]
  fn a_switch_alone_sets_only_its_place() {
    let p = Prefs::only(Pref::HideChatLogs, true);
    assert_eq!(p.0, [None, None, Some(true), None, None]);
  }
}
