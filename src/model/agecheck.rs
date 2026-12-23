// the last word each heatsync account gave on age (the settings read's `age_blocked`), kept on this device so a read
// that fails or leaves the field out still has the account's own last answer: blocked stays off, an adult is the
// device's answer. one line per account, `id<TAB>1 or 0<TAB>unix seconds`: no birth year, no name, nothing else.
// written on every good read, newest kept when the file passes `CAP`
use crate::store;

const FILE: &str = "agecheck";
const CAP: usize = 16;

fn id_ok(s: &str) -> bool {
  (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

// (id, blocked, seconds) of every well-formed line; anything else is skipped
fn rows() -> Vec<(String, bool, i64)> {
  let raw = store::read(FILE).unwrap_or_default();
  raw
    .lines()
    .filter_map(|l| {
      let mut c = l.split('\t');
      let (id, b, at) = (c.next()?, c.next()?, c.next()?);
      let blocked = match b {
        "1" => true,
        "0" => false,
        _ => return None,
      };
      (id_ok(id) && c.next().is_none()).then_some((id.to_owned(), blocked, at.parse().ok()?))
    })
    .collect()
}

// this account's last word: true = blocked
pub fn get(id: &str) -> Option<bool> {
  rows().into_iter().find(|r| r.0 == id).map(|r| r.1)
}

// keep this account's word (the newest replaces its old one). a bad id keeps nothing; a failed save is said by the store
pub fn put(id: &str, blocked: bool, at: i64) {
  if !id_ok(id) {
    return;
  }
  let mut all = rows();
  all.retain(|r| r.0 != id);
  all.push((id.to_owned(), blocked, at));
  all.sort_by_key(|r| r.2);
  let from = all.len().saturating_sub(CAP);
  let text: String = all[from..].iter().map(|(i, b, t)| format!("{i}\t{}\t{t}\n", u8::from(*b))).collect();
  let _ = store::write(FILE, &text);
}

// tests first: the last word each account gave on age
#[cfg(test)]
mod tests {
  use super::*;
  use crate::store;

  #[test]
  fn a_word_is_kept_per_account_and_the_latest_wins() {
    assert_eq!(get("7"), None);
    put("7", true, 10);
    put("8", false, 11);
    assert_eq!((get("7"), get("8"), get("9")), (Some(true), Some(false), None));
    put("7", false, 12);
    assert_eq!(get("7"), Some(false));
    assert_eq!(store::read("agecheck").unwrap().lines().count(), 2, "one line per account");
  }

  #[test]
  fn only_the_id_a_yes_no_and_a_time_are_kept() {
    put("7", true, 1234);
    assert_eq!(store::read("agecheck").as_deref(), Some("7\t1\t1234\n"));
  }

  #[test]
  fn a_bad_id_is_not_kept_and_bad_lines_are_skipped() {
    put("", true, 1);
    put("a\tb", true, 1);
    put("x y", true, 1);
    assert!(store::read("agecheck").is_none());
    store::write("agecheck", "junk\n7\t2\t5\n8\t1\tnope\n9\t1\t5\n\t1\t5\n").unwrap();
    assert_eq!((get("7"), get("8"), get("9")), (None, None, Some(true)));
  }

  #[test]
  fn the_file_stays_small_the_oldest_words_go_first() {
    for i in 0..(CAP as i64 + 5) {
      put(&format!("u{i}"), true, i);
    }
    assert_eq!(store::read("agecheck").unwrap().lines().count(), CAP);
    assert_eq!(get("u0"), None);
    assert_eq!(get(&format!("u{}", CAP as i64 + 4)), Some(true));
  }
}
