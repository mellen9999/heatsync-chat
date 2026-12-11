// follows kept on this device while signed out (the ext's lib/local-follows.js, the site's heatsync_local_follows):
// `[{id, username}]`, the id the one /api/follow/<id> takes. the signed-out feed reads their posts by id
// (`/api/messages?authors=`), and a login moves each one to the account. capped at the server's authors limit so
// the feed never drops a follow the list says it holds
use serde_json::{Value, json};

pub const CAP: usize = 200;
const NAME_MAX: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
  pub id: Box<str>,
  pub name: Box<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Add {
  Added,
  Have,
  Full,
  Bad,
}

#[derive(Default, Debug)]
pub struct List(Vec<Entry>);

fn id_ok(s: &str) -> bool {
  (1..=50).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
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
      let name = r.get("username").and_then(Value::as_str).unwrap_or("");
      out.push(Entry { id: id.into(), name: name.chars().take(NAME_MAX).collect::<String>().into() });
      if out.len() >= CAP {
        break;
      }
    }
    List(out)
  }

  pub fn text(&self) -> String {
    Value::Array(self.0.iter().map(|e| json!({"id": &*e.id, "username": &*e.name})).collect()).to_string()
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn entries(&self) -> &[Entry] {
    &self.0
  }

  pub fn has(&self, id: &str) -> bool {
    self.0.iter().any(|e| &*e.id == id)
  }

  // the id kept for a name (a person followed from a card before: the name is all a typed /unfollow has)
  pub fn id_of(&self, name: &str) -> Option<&str> {
    self.0.iter().find(|e| e.name.eq_ignore_ascii_case(name)).map(|e| &*e.id)
  }

  pub fn add(&mut self, id: &str, name: &str) -> Add {
    if !id_ok(id) {
      return Add::Bad;
    }
    if self.has(id) {
      return Add::Have;
    }
    if self.0.len() >= CAP {
      return Add::Full;
    }
    self.0.push(Entry { id: id.into(), name: name.chars().take(NAME_MAX).collect::<String>().into() });
    Add::Added
  }

  pub fn remove(&mut self, id: &str) -> bool {
    let n = self.0.len();
    self.0.retain(|e| &*e.id != id);
    self.0.len() != n
  }

  // the authors the signed-out feed asks for
  pub fn authors(&self) -> Vec<Box<str>> {
    self.0.iter().map(|e| e.id.clone()).collect()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn junk_in_the_file_is_dropped_and_the_rest_keeps_its_order() {
    let l =
      List::parse(r#"[{"id":"u1","username":"a"},{"id":"bad id"},{"id":"u1"},{"id":"kick_9","username":"k"},7,null]"#);
    assert_eq!(l.authors(), [Box::from("u1"), Box::from("kick_9")]);
    assert!(List::parse("{").is_empty());
    assert!(List::parse("").is_empty());
  }

  #[test]
  fn add_remove_and_the_cap() {
    let mut l = List::default();
    assert_eq!(l.add("u1", "bob"), Add::Added);
    assert_eq!(l.add("u1", "bob"), Add::Have);
    assert_eq!(l.add("../x", "bob"), Add::Bad);
    assert_eq!(l.id_of("BOB"), Some("u1"));
    assert!(l.remove("u1") && !l.remove("u1"));
    for i in 0..CAP {
      assert_eq!(l.add(&format!("u{i}"), ""), Add::Added);
    }
    assert_eq!(l.add("one-more", ""), Add::Full);
    assert_eq!(List::parse(&l.text()).authors().len(), CAP);
  }
}
