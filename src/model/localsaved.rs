// posts saved on this device while signed out (the site's heatsync_local_bookmarks, the ext's hs_saved_posts):
// `[{id, at}]` oldest first, ids only: the posts are read back from the public message route when the list is
// opened. capped at 200 like theirs, so a full device says so instead of dropping one; a login moves each id to
// the account (net/savedlocal.rs)
use serde_json::{Value, json};

pub const CAP: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
  pub id: Box<str>,
  // when it was saved (unix ms)
  pub at: i64,
}

// what a press did
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
  // kept as asked (saving a held id, unsaving an absent one included)
  Done,
  Full,
  Bad,
}

#[derive(Clone, Default, Debug)]
pub struct List(Vec<Entry>);

fn id_ok(s: &str) -> bool {
  (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl List {
  // whatever the file held: only well-formed, unique entries survive, oldest first
  pub fn parse(text: &str) -> List {
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(text) else { return List::default() };
    let mut out: Vec<Entry> = Vec::new();
    for r in rows {
      let id = r.get("id").and_then(Value::as_str).unwrap_or("");
      if !id_ok(id) || out.iter().any(|e| &*e.id == id) {
        continue;
      }
      let at = r.get("at").and_then(Value::as_i64).filter(|&a| a > 0).unwrap_or(0);
      out.push(Entry { id: id.into(), at });
      if out.len() >= CAP {
        break;
      }
    }
    List(out)
  }

  pub fn text(&self) -> String {
    Value::Array(self.0.iter().map(|e| json!({"id": &*e.id, "at": e.at})).collect()).to_string()
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn has(&self, id: &str) -> bool {
    self.0.iter().any(|e| &*e.id == id)
  }

  // newest save first, the order the list is read in
  pub fn newest(&self) -> Vec<Entry> {
    self.0.iter().rev().cloned().collect()
  }

  // oldest first: the order a login moves them, so the account's list ends up in the same order
  pub fn oldest(&self) -> Vec<Box<str>> {
    self.0.iter().map(|e| e.id.clone()).collect()
  }

  pub fn set(&mut self, id: &str, on: bool, now: i64) -> Set {
    if !id_ok(id) {
      return Set::Bad;
    }
    if !on {
      self.remove(id);
      return Set::Done;
    }
    if self.has(id) {
      return Set::Done;
    }
    if self.0.len() >= CAP {
      return Set::Full;
    }
    self.0.push(Entry { id: id.into(), at: now });
    Set::Done
  }

  pub fn remove(&mut self, id: &str) -> bool {
    let n = self.0.len();
    self.0.retain(|e| &*e.id != id);
    self.0.len() != n
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn junk_in_the_file_is_dropped_and_the_rest_keeps_its_order() {
    let l = List::parse(r#"[{"id":"a1","at":5},{"id":"bad id"},{"id":"a1"},{"id":"b2","at":-3},7,null,{"id":"../x"}]"#);
    assert_eq!(l.oldest(), [Box::from("a1"), Box::from("b2")]);
    assert_eq!(l.newest()[0], Entry { id: "b2".into(), at: 0 });
    assert!(List::parse("{").is_empty() && List::parse("").is_empty());
  }

  #[test]
  fn set_is_idempotent_newest_comes_first_and_the_cap_refuses_out_loud() {
    let mut l = List::default();
    assert_eq!(l.set("a1", true, 10), Set::Done);
    assert_eq!(l.set("a1", true, 99), Set::Done);
    assert_eq!(l.set("b2", true, 20), Set::Done);
    assert_eq!(l.newest().iter().map(|e| (&*e.id, e.at)).collect::<Vec<_>>(), [("b2", 20), ("a1", 10)]);
    assert_eq!(l.set("../x", true, 1), Set::Bad);
    assert_eq!(l.set("zz", false, 1), Set::Done);
    assert_eq!(l.set("a1", false, 1), Set::Done);
    assert!(!l.has("a1"));
    for i in 0..CAP - 1 {
      assert_eq!(l.set(&format!("p{i}"), true, 1), Set::Done);
    }
    assert_eq!(l.set("one", true, 1), Set::Full);
    assert_eq!(l.set("p0", true, 1), Set::Done, "a held one is not 'full'");
    assert_eq!(List::parse(&l.text()).oldest().len(), CAP);
  }
}
