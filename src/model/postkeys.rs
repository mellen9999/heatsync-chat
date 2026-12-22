// the key to each feed post made while signed out, kept on this device (the site's hs_post_tickets_v1, the
// extension's and the terminal's lists, one shape): the site hands one back with the post (`owner_ticket`, 43
// characters) and keeps only its hash. whoever shows it may edit or delete that post (`X-Owner-Ticket` on
// /api/anon-posts/<id>); lose the file and that power is gone, the site cannot give it back. one `id<TAB>key` per
// line, oldest first, 300 at most (the oldest fall off)
use serde_json::Value;

pub const CAP: usize = 300;
pub const HEADER: &str = "X-Owner-Ticket";
pub const FILE: &str = "post-tickets";
// a file past this is not ours (300 keys are under 20k)
pub const FILE_MAX: u64 = 256 * 1024;

// a base36 post id as the route's path takes it
fn id_ok(s: &str) -> bool {
  (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

// a key as the site mints it: 43 of base64url
pub fn secret_ok(s: &str) -> bool {
  s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// the key a successful `POST /api/messages` answer carries, with the post id; None for a post made signed in
pub fn from_answer(v: &Value) -> Option<(Box<str>, Box<str>)> {
  let id = v.pointer("/message/base36_id")?.as_str().filter(|s| id_ok(s))?;
  let key = v.get("owner_ticket")?.as_str().filter(|s| secret_ok(s))?;
  Some((id.into(), key.into()))
}

#[derive(Default, Debug)]
pub struct Keys(Vec<(Box<str>, Box<str>)>);

impl Keys {
  // whatever the file held: only well-formed, unique lines survive, the newest 300
  pub fn parse(text: &str) -> Keys {
    let mut k = Keys::default();
    for l in text.lines() {
      if let Some((id, key)) = l.split_once('\t') {
        k.keep(id.trim(), key.trim());
      }
    }
    k
  }

  pub fn text(&self) -> String {
    self.0.iter().map(|(id, key)| format!("{id}\t{key}\n")).collect()
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn get(&self, id: &str) -> Option<&str> {
    self.0.iter().find(|(i, _)| &**i == id).map(|(_, k)| &**k)
  }

  // false = not shapes the route takes
  pub fn keep(&mut self, id: &str, key: &str) -> bool {
    if !id_ok(id) || !secret_ok(key) {
      return false;
    }
    self.0.retain(|(i, _)| &**i != id);
    self.0.push((id.into(), key.into()));
    if self.0.len() > CAP {
      self.0.remove(0);
    }
    true
  }

  // true = it was there
  pub fn forget(&mut self, id: &str) -> bool {
    let n = self.0.len();
    self.0.retain(|(i, _)| &**i != id);
    self.0.len() != n
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn key(n: u8) -> String {
    format!("{n:A<43}")
  }

  #[test]
  fn an_answer_gives_a_key_only_when_it_came_with_one() {
    let v = json!({"message": {"base36_id": "k3x9"}, "owner_ticket": key(1)});
    assert_eq!(from_answer(&v), Some(("k3x9".into(), key(1).into())));
    assert_eq!(from_answer(&json!({"message": {"base36_id": "k3x9"}})), None);
    assert_eq!(from_answer(&json!({"message": {"base36_id": "../x"}, "owner_ticket": key(1)})), None);
    assert_eq!(from_answer(&json!({"message": {"base36_id": "k3x9"}, "owner_ticket": "short"})), None);
  }

  #[test]
  fn the_file_round_trips_and_drops_what_is_not_ours() {
    let mut k = Keys::default();
    assert!(k.keep("a1", &key(1)));
    assert!(k.keep("b2", &key(2)));
    assert!(!k.keep("a/b", &key(3)));
    assert!(!k.keep("c3", "short"));
    let back = Keys::parse(&format!("{}\nnot a line\nx\tshort\n../y\t{}\n", k.text(), key(4)));
    assert_eq!(back.text(), k.text());
    assert_eq!(back.get("b2"), Some(&*key(2)));
  }

  #[test]
  fn a_repeat_replaces_the_oldest_fall_off_and_a_key_goes_once() {
    let mut k = Keys::default();
    k.keep("a", &key(1));
    k.keep("a", &key(2));
    assert_eq!(k.get("a"), Some(&*key(2)));
    for n in 0..CAP {
      k.keep(&format!("p{n}"), &key(3));
    }
    assert!(k.get("a").is_none());
    assert!(k.get(&format!("p{}", CAP - 1)).is_some());
    assert!(k.forget("p1"));
    assert!(!k.forget("p1"));
  }
}
