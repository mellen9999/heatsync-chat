// feed tags followed on this device while signed out (the site's heatsync_local_tags, the ext's list of the same
// name): `[{id}]` oldest first, `id` the tag as the site takes it (model/tagfollow.rs). capped at 200 like theirs, so
// a full device says so instead of dropping one; a login moves each tag to the account (net/tags.rs merge)
use serde_json::{Value, json};

use super::tagfollow;

pub const CAP: usize = 200;

// what a press did
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
  // kept as asked (following a held tag, unfollowing an absent one included)
  Done,
  Full,
  Bad,
}

#[derive(Clone, Default, Debug)]
pub struct List(Vec<Box<str>>);

impl List {
  // whatever the file held: only well-formed, unique tags survive, oldest first
  pub fn parse(text: &str) -> List {
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(text) else { return List::default() };
    let mut out: Vec<Box<str>> = Vec::new();
    for r in rows {
      let Some(id) = r.get("id").and_then(Value::as_str).and_then(tagfollow::tag) else { continue };
      if out.iter().any(|t| **t == *id) {
        continue;
      }
      out.push(id.into());
      if out.len() >= CAP {
        break;
      }
    }
    List(out)
  }

  pub fn text(&self) -> String {
    Value::Array(self.0.iter().map(|t| json!({"id": &**t})).collect()).to_string()
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn has(&self, tag: &str) -> bool {
    self.0.iter().any(|t| &**t == tag)
  }

  // newest follow first, the order /tags says them (the account's list reads the same way)
  pub fn newest(&self) -> Vec<String> {
    self.0.iter().rev().map(|t| t.to_string()).collect()
  }

  // oldest first: the order a login moves them, so the account's list ends up in the same order
  pub fn oldest(&self) -> Vec<Box<str>> {
    self.0.clone()
  }

  pub fn set(&mut self, tag: &str, on: bool) -> Set {
    if tagfollow::tag(tag).as_deref() != Some(tag) {
      return Set::Bad;
    }
    if !on {
      self.remove(tag);
      return Set::Done;
    }
    if self.has(tag) {
      return Set::Done;
    }
    if self.0.len() >= CAP {
      return Set::Full;
    }
    self.0.push(tag.into());
    Set::Done
  }

  pub fn remove(&mut self, tag: &str) -> bool {
    let n = self.0.len();
    self.0.retain(|t| &**t != tag);
    self.0.len() != n
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn junk_in_the_file_is_dropped_and_the_rest_keeps_its_order() {
    let l = List::parse(
      r#"[{"id":"gaming"},{"id":"bad tag"},{"id":"Gaming"},{"id":"irl"},7,null,{"id":"../x"},{"id":"2fast"}]"#,
    );
    assert_eq!(l.oldest(), [Box::from("gaming"), Box::from("irl")]);
    assert!(List::parse("{").is_empty() && List::parse("").is_empty());
  }

  #[test]
  fn set_is_idempotent_newest_comes_first_and_the_cap_refuses_out_loud() {
    let mut l = List::default();
    assert_eq!(l.set("gaming", true), Set::Done);
    assert_eq!(l.set("gaming", true), Set::Done);
    assert_eq!(l.set("irl", true), Set::Done);
    assert_eq!(l.newest(), ["irl", "gaming"]);
    assert_eq!(l.set("../x", true), Set::Bad);
    assert_eq!(l.set("Gaming", true), Set::Bad, "the name arrives made already");
    assert_eq!(l.set("nope", false), Set::Done);
    assert_eq!(l.set("gaming", false), Set::Done);
    assert!(!l.has("gaming"));
    for i in 0..CAP - 1 {
      assert_eq!(l.set(&format!("tag{i}"), true), Set::Done);
    }
    assert_eq!(l.set("one", true), Set::Full);
    assert_eq!(l.set("tag0", true), Set::Done, "a held one is not 'full'");
    assert_eq!(List::parse(&l.text()).oldest().len(), CAP);
  }
}
