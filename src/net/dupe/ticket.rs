// the emote ticket (shared/emote-ticket.ts, vectors vendored as emote-ticket.vectors.json): a sender signed out of
// heatsync files their picks with the server and the line carries back the number it got, as a space and three
// variation selectors from U+E0100-U+E01EF on its end, before the dup-bypass char, inside a /me wrapper. every line
// we read loses it here, before it is shown, copied, quoted, searched or matched, and keeps the number for the
// lookup (net::dupe::ticket)
#[cfg(test)]
use std::borrow::Cow;

const BASE: u32 = 0xE0100;
const RADIX: u32 = 240;
const DUP: char = '\u{E0000}';

fn sel(c: char) -> Option<u32> {
  (BASE..BASE + RADIX).contains(&(c as u32)).then(|| c as u32 - BASE)
}

// the ticket at the very end of `s` (a space and three selectors): where it starts and its number
fn tail(s: &str) -> Option<(usize, u32)> {
  let mut it = s.char_indices().rev();
  let (_, c) = it.next()?;
  let (_, b) = it.next()?;
  let (_, a) = it.next()?;
  let (at, space) = it.next()?;
  if space != ' ' {
    return None;
  }
  Some((at, (sel(a)? * RADIX + sel(b)?) * RADIX + sel(c)?))
}

// the line as a person wrote it (no dup-bypass char, no ticket) and its ticket. for a body with no /me wrapper
pub fn cut(s: &str) -> (&str, Option<u32>) {
  let s = match s.strip_suffix(DUP) {
    Some(t) => t.strip_suffix(' ').unwrap_or(t),
    None => s,
  };
  match tail(s) {
    Some((at, n)) => (&s[..at], Some(n)),
    None => (s, None),
  }
}

// the same off a wire line, /me wrapper and all: the wrapper stays where it was
#[cfg(test)]
fn strip_wire(wire: &str) -> (Cow<'_, str>, Option<u32>) {
  match wire.strip_prefix('\u{1}').zip(wire.strip_suffix('\u{1}')) {
    Some(_) if wire.len() > 1 => {
      let inner = &wire[..wire.len() - 1];
      let (t, n) = cut(inner);
      if t.len() == inner.len() { (Cow::Borrowed(wire), n) } else { (Cow::Owned(format!("{t}\u{1}")), n) }
    }
    _ => {
      let (t, n) = cut(wire);
      (Cow::Borrowed(t), n)
    }
  }
}

// a ticket as the url and the store name it: base 36, lower case
#[cfg(test)]
fn id(n: u32) -> String {
  let mut n = n;
  if n == 0 {
    return "0".into();
  }
  let mut d = Vec::new();
  while n > 0 {
    d.push(char::from_digit(n % 36, 36).unwrap_or('0'));
    n /= 36;
  }
  d.iter().rev().collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::Value;

  const FILE: &str = include_str!("emote-ticket.vectors.json");

  fn cases(k: &str) -> Vec<Value> {
    let v: Value = serde_json::from_str(FILE).unwrap();
    v[k].as_array().unwrap().clone()
  }

  #[test]
  fn every_strip_vector_reads_the_same() {
    let all = cases("strip");
    assert!(all.len() >= 16);
    for c in &all {
      let (name, wire) = (c["name"].as_str().unwrap(), c["wire"].as_str().unwrap());
      let (text, n) = strip_wire(wire);
      assert_eq!(text, c["text"].as_str().unwrap(), "{name}: text");
      assert_eq!(n.map(i64::from), c["ticket"].as_i64(), "{name}: ticket");
      // a body without the wrapper reads alike
      let inner = wire.strip_prefix('\u{1}').and_then(|w| w.strip_suffix('\u{1}'));
      if inner.is_none() {
        assert_eq!(cut(wire).0, c["text"].as_str().unwrap(), "{name}: cut");
      }
    }
  }

  #[test]
  fn the_space_and_the_ids_agree_with_the_site() {
    let v: Value = serde_json::from_str(FILE).unwrap();
    assert_eq!(u64::from(RADIX).pow(3), v["space"].as_u64().unwrap());
    assert_eq!(id(0), "0");
    assert_eq!(id(12345), "9ix");
    assert_eq!(id(13_823_999), "88anz");
    assert_eq!(id(35), "z");
    assert_eq!(id(36), "10");
  }

  #[test]
  fn the_vendored_ticket_vectors_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes());
    let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, include_str!("emote-ticket.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }
}
