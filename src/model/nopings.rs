// "no pings from <person>": their lines still show, but never ping you (no mention edge, no highlight-rule
// match, no sound, no popup, not in the mentions tab). one entry is one login on one platform ("twitch:bob"),
// never a bare name. the list syncs with the account (net/mutes.rs): entries that came from there are `synced` and
// leave with the login; the ones made here (signed in or out) stay on this machine, and go up at the next login
use std::collections::HashSet;

use super::filter::{key, split, ukey};
use super::message::Platform;

// the server's cap; the same here so a full list never half-syncs
pub const MAX: usize = 500;
const MAX_NAME: usize = 64;

#[derive(Default, Clone, Debug)]
pub struct NoPings {
  keys: HashSet<Box<str>>,
  synced: HashSet<Box<str>>,
}

// a usable entry: a platform and a name
fn usable(k: &str) -> bool {
  let (p, n) = split(k);
  p.is_some() && !n.is_empty() && n.len() <= MAX_NAME
}

impl NoPings {
  // a person met on `p`, by their login
  pub fn has(&self, p: Platform, login: &str) -> bool {
    !self.keys.is_empty() && self.keys.contains(&ukey(Some(p), login))
  }

  // is this key on the list
  pub fn has_key(&self, k: &str) -> bool {
    self.keys.contains(k)
  }

  // false = not kept (no platform, no name, or the list is full), or it was already there
  pub fn add(&mut self, who: &str, synced: bool) -> bool {
    let k = key(who);
    if !usable(&k) || (self.keys.len() >= MAX && !self.keys.contains(&k)) {
      return false;
    }
    if synced {
      // one made here stays yours until it is lifted
      if !self.keys.contains(&k) {
        self.synced.insert(k.clone());
      }
    } else {
      self.synced.remove(&k);
    }
    self.keys.insert(k)
  }

  pub fn remove(&mut self, who: &str) -> bool {
    let k = key(who);
    self.synced.remove(&k);
    self.keys.remove(&k)
  }

  // the account's list is the whole truth for the entries it gave us: one it no longer holds goes
  pub fn follow(&mut self, server: &[Box<str>]) -> bool {
    let gone: Vec<Box<str>> = self.synced.iter().filter(|k| !server.contains(k)).cloned().collect();
    for k in &gone {
      self.synced.remove(k);
      self.keys.remove(k);
    }
    !gone.is_empty()
  }

  // what the account lacks, to be sent to it: ours that are not on its list
  pub fn missing_from(&self, server: &[Box<str>]) -> Vec<Box<str>> {
    let mut v: Vec<Box<str>> = self.keys.iter().filter(|k| !server.contains(k)).cloned().collect();
    v.sort_unstable();
    v
  }

  // logged out or another account: its entries go. true = changed
  pub fn drop_synced(&mut self) -> bool {
    let gone = std::mem::take(&mut self.synced);
    let n = self.keys.len();
    self.keys.retain(|k| !gone.contains(k));
    self.keys.len() != n
  }

  pub fn sorted(&self) -> Vec<&str> {
    let mut v: Vec<&str> = self.keys.iter().map(|k| &**k).collect();
    v.sort_unstable();
    v
  }

  // the filters file's lines: `noping <key>` (ours) and `snoping <key>` (the account's)
  pub fn render(&self) -> String {
    let mut s = String::new();
    for k in self.sorted() {
      s.push_str(if self.synced.contains(k) { "snoping " } else { "noping " });
      s.push_str(k);
      s.push('\n');
    }
    s
  }

  pub fn parse_line(&mut self, kind: &str, rest: &str) {
    match kind {
      "noping" => _ = self.add(rest, false),
      "snoping" => _ = self.add(rest, true),
      _ => {}
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_entry_is_one_login_on_one_platform() {
    let mut n = NoPings::default();
    assert!(!n.add("bob", false), "a bare name is no entry");
    assert!(!n.add("twitch:", false));
    assert!(n.add("Twitch:Bob", false));
    assert!(n.has(Platform::Twitch, "BOB"));
    assert!(!n.has(Platform::Kick, "bob"), "the kick bob is someone else");
  }

  #[test]
  fn the_list_stops_at_the_servers_cap() {
    let mut n = NoPings::default();
    for i in 0..MAX {
      assert!(n.add(&format!("kick:u{i}"), false));
    }
    assert!(!n.add("kick:over", false));
    assert!(!n.add("kick:u0", false), "already there");
    assert_eq!(n.sorted().len(), MAX);
  }

  #[test]
  fn the_account_entries_leave_with_the_login_and_yours_stay() {
    let mut n = NoPings::default();
    n.add("twitch:mine", false);
    n.add("twitch:theirs", true);
    n.add("twitch:mine", true);
    assert!(n.drop_synced());
    assert_eq!(n.sorted(), ["twitch:mine"]);
    assert!(!n.drop_synced());
  }

  #[test]
  fn the_account_list_decides_for_what_it_gave() {
    let mut n = NoPings::default();
    n.add("twitch:a", true);
    n.add("twitch:b", true);
    n.add("kick:local", false);
    let server: Vec<Box<str>> = vec!["twitch:a".into()];
    assert!(n.follow(&server));
    assert_eq!(n.sorted(), ["kick:local", "twitch:a"]);
    assert_eq!(n.missing_from(&server), vec![Box::<str>::from("kick:local")]);
  }

  #[test]
  fn it_survives_the_file() {
    let mut n = NoPings::default();
    n.add("twitch:a", false);
    n.add("youtube:b", true);
    let mut back = NoPings::default();
    for l in n.render().lines() {
      let (k, r) = l.split_once(' ').unwrap();
      back.parse_line(k, r);
    }
    assert_eq!(back.sorted(), ["twitch:a", "youtube:b"]);
    assert!(back.drop_synced());
    assert_eq!(back.sorted(), ["twitch:a"]);
  }
}
