// twitch cheer words ("Cheer100", a channel's "Kappa500") drawn as their art, like the site (chat/cheermotes.js).
// only a row twitch itself tagged with bits is ever read this way: a plain line that happens to say "Cheer100"
// stays text. the word is twitch's rule: a known prefix (any case) + digits, a whole word, and the tier is the
// highest one at or under the amount. the art is twitch's, dark, still or animated, from the one host heatsync
// hands out; the answer is hostile json, so every url is checked and every size bounded. cheermotes are not
// emotes: the emote law (emotes/resolve.rs) never sees them
use std::collections::HashMap;

use serde_json::Value;

use crate::images::url;
use crate::ui::theme;

// the one host the server hands cheermote art from; anything else is dropped
const HOST: &str = "d3aqoihi2n8ty8.cloudfront.net";
const MAX_PREFIXES: usize = 200;
const MAX_TIERS: usize = 20;
// the most rooms kept, the least recently read leaves first
const MAX_ROOMS: usize = 64;
// the most pictures one line draws; the rest of its cheer words stay text
pub const MAX_PER_LINE: usize = 20;
// the amount is at most this many digits
const MAX_DIGITS: usize = 9;
// a room whose answer was empty or failed is asked again after 1m, 2m, 4m … 30m
const RETRY_MS: i64 = 60_000;
const RETRY_MAX_MS: i64 = 30 * 60_000;
const MAX_RETRY: usize = 200;

// the rungs the art comes in: 1x, 2x, 4x
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tier {
  pub min: u32,
  pub animated: [Option<Box<str>>; 3],
  pub still: [Option<Box<str>>; 3],
}

impl Tier {
  // the file for a rung (0 = 1x, 1 = 2x, 2 = 4x): the animated one when asked and there, else the still
  pub fn art(&self, rung: usize, animated: bool) -> Option<&str> {
    fn pick(set: &[Option<Box<str>>; 3], rung: usize) -> Option<&str> {
      set.get(rung).and_then(|u| u.as_deref())
    }
    animated.then(|| pick(&self.animated, rung)).flatten().or_else(|| pick(&self.still, rung))
  }
}

// a room's art: each prefix (lowercase) and its tiers, smallest first
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Art(HashMap<Box<str>, Vec<Tier>>);

// a cheer word read: its tier and the amount it names
pub struct Hit<'a> {
  pub tier: &'a Tier,
  pub amount: u32,
}

fn ok(u: &str) -> bool {
  url::allowed(u) && url::host(u).is_some_and(|h| h.eq_ignore_ascii_case(HOST))
}

fn set(v: Option<&Value>) -> [Option<Box<str>>; 3] {
  let one = |k: &str| v.and_then(|v| v.get(k)).and_then(Value::as_str).filter(|u| ok(u)).map(Box::<str>::from);
  [one("1"), one("2"), one("4")]
}

fn prefix_ok(p: &str) -> bool {
  (1..=25).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

impl Art {
  // the server's answer `{prefixes: {prefix: [{min, animated: {1,2,4}, still: {1,2,4}}]}}`. an answer with no usable
  // prefix is not art (None), so the next ask tries again
  pub fn parse(v: &Value) -> Option<Art> {
    let mut out = HashMap::new();
    for (prefix, tiers) in v.get("prefixes")?.as_object()?.iter().take(MAX_PREFIXES) {
      let prefix = prefix.to_ascii_lowercase();
      let Some(tiers) = tiers.as_array().filter(|_| prefix_ok(&prefix)) else { continue };
      let mut good: Vec<Tier> = tiers
        .iter()
        .take(MAX_TIERS)
        .filter_map(|t| {
          let min = u32::try_from(t.get("min")?.as_u64()?).ok().filter(|&m| m >= 1)?;
          let (animated, still) = (set(t.get("animated")), set(t.get("still")));
          // the 1x and 2x still art are what a tier is worth
          (still[0].is_some() && still[1].is_some()).then_some(Tier { min, animated, still })
        })
        .collect();
      if !good.is_empty() {
        good.sort_by_key(|t| t.min);
        out.insert(prefix.into(), good);
      }
    }
    (!out.is_empty()).then_some(Art(out))
  }

  // the twitch reading of a cheer word: its prefix's tier list and the amount, else None
  pub fn word(&self, word: &str) -> Option<Hit<'_>> {
    if !word.is_ascii() {
      return None;
    }
    for k in (1..word.len()).rev() {
      let (head, tail) = word.split_at(k);
      if tail.len() > MAX_DIGITS || !tail.bytes().all(|b| b.is_ascii_digit()) {
        continue;
      }
      let Some(amount) = tail.parse::<u32>().ok().filter(|&n| n >= 1) else { continue };
      let Some(tiers) = self.0.get(head.to_ascii_lowercase().as_str()) else { continue };
      let tier = tiers.iter().rfind(|t| t.min <= amount).unwrap_or(&tiers[0]);
      return Some(Hit { tier, amount });
    }
    None
  }
}

// the amount's colour: one palette colour per tier, no two alike
pub fn ink(amount: u32) -> u32 {
  match amount {
    100_000.. => theme::yellow(),
    10_000.. => theme::red(),
    5_000.. => theme::cyan(),
    1_000.. => theme::green(),
    100.. => theme::magenta(),
    _ => theme::fg(),
  }
}

// every room's art, least recently read first, and when a room that gave nothing may be asked again
#[derive(Default)]
pub struct Cheers {
  rooms: Vec<(Box<str>, Art)>,
  // room → (misses so far, not before)
  retry: HashMap<Box<str>, (u32, i64)>,
  asked: std::collections::HashSet<Box<str>>,
}

impl Cheers {
  // a room's art; reading it makes it the newest
  pub fn art(&mut self, room: &str) -> Option<&Art> {
    let i = self.rooms.iter().position(|r| &*r.0 == room)?;
    let r = self.rooms.remove(i);
    self.rooms.push(r);
    self.rooms.last().map(|r| &r.1)
  }

  // is this room's art here, without making it the newest
  pub fn has(&self, room: &str) -> bool {
    self.rooms.iter().any(|r| &*r.0 == room)
  }

  // should the app ask for this room's art now (once at a time, backed off after an empty or failed answer)
  pub fn want(&mut self, room: &str, now: i64) -> bool {
    if room.is_empty() || self.has(room) || self.asked.contains(room) {
      return false;
    }
    if self.retry.get(room).is_some_and(|r| now < r.1) {
      return false;
    }
    self.asked.insert(room.into());
    true
  }

  // the answer: art keeps the room, nothing backs the next ask off. true = something usable landed
  pub fn got(&mut self, room: &str, art: Option<Art>, now: i64) -> bool {
    self.asked.remove(room);
    match art {
      Some(a) => {
        self.retry.remove(room);
        self.rooms.retain(|r| &*r.0 != room);
        self.rooms.push((room.into(), a));
        if self.rooms.len() > MAX_ROOMS {
          self.rooms.remove(0);
        }
        true
      }
      None => {
        let n = self.retry.get(room).map_or(0, |r| r.0) + 1;
        let wait = (RETRY_MS << (n - 1).min(10)).min(RETRY_MAX_MS);
        if self.retry.len() >= MAX_RETRY && !self.retry.contains_key(room) {
          self.retry.clear();
        }
        self.retry.insert(room.into(), (n, now + wait));
        false
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn tier(p: &str, min: u32) -> Value {
    let u = |kind: &str, ext: &str, r: u8| format!("https://{HOST}/actions/{p}/dark/{kind}/{min}/{r}.{ext}");
    json!({
      "min": min,
      "animated": {"1": u("animated", "gif", 1), "2": u("animated", "gif", 2), "4": u("animated", "gif", 4)},
      "still": {"1": u("static", "png", 1), "2": u("static", "png", 2), "4": u("static", "png", 4)},
    })
  }

  fn data() -> Value {
    json!({"prefixes": {
      "cheer": [tier("cheer", 1), tier("cheer", 100), tier("cheer", 1000)],
      "kappa": [tier("kappa", 1), tier("kappa", 100)],
      "zzzfan": [tier("zzzfan", 1)],
    }})
  }

  #[test]
  fn a_word_is_a_prefix_any_case_and_digits_and_the_tier_is_the_highest_at_or_under() {
    let art = Art::parse(&data()).unwrap();
    let h = art.word("Cheer100").unwrap();
    assert_eq!((h.amount, h.tier.min), (100, 100));
    assert_eq!(art.word("cheer99").unwrap().tier.min, 1);
    assert_eq!(art.word("CHEER2000").unwrap().tier.min, 1000);
    assert_eq!(art.word("KAPPA500").unwrap().tier.min, 100);
    assert_eq!(art.word("zzzFan5").unwrap().amount, 5);
  }

  #[test]
  fn a_bare_prefix_a_bare_number_a_half_word_or_a_stranger_stays_text() {
    let art = Art::parse(&data()).unwrap();
    for w in ["Cheer", "100", "Nope100", "xCheer100", "Cheer100x", "Cheer0", "Cheer1234567890", "Cheer१००", ""] {
      assert!(art.word(w).is_none(), "{w}");
    }
  }

  #[test]
  fn art_from_any_other_host_or_with_no_still_pair_is_refused() {
    let evil = json!({"prefixes": {"cheer": [{"min": 1, "animated": {}, "still": {
      "1": "https://evil.example/a.png", "2": "https://evil.example/b.png"}}]}});
    assert!(Art::parse(&evil).is_none());
    let half = json!({"prefixes": {"cheer": [{"min": 1, "animated": {}, "still": {
      "1": format!("https://{HOST}/a.png")}}]}});
    assert!(Art::parse(&half).is_none());
    // a bad prefix or a bad tier drops alone; the rest stays
    let mixed =
      json!({"prefixes": {"BAD PREFIX!": [tier("x", 1)], "cheer": [tier("cheer", 1), {"min": 0}, {"min": "x"}]}});
    let art = Art::parse(&mixed).unwrap();
    assert!(art.word("cheer5").is_some() && art.0.len() == 1);
    assert!(Art::parse(&json!({})).is_none() && Art::parse(&json!({"prefixes": {}})).is_none());
  }

  #[test]
  fn the_art_a_tier_gives_is_animated_only_when_asked_and_there() {
    let art = Art::parse(&data()).unwrap();
    let t = art.word("cheer1").unwrap().tier;
    assert!(t.art(0, true).unwrap().ends_with("/animated/1/1.gif"));
    assert!(t.art(0, false).unwrap().ends_with("/static/1/1.png"));
    assert!(t.art(2, false).unwrap().ends_with("/static/1/4.png"));
    assert!(t.art(3, true).is_none());
  }

  #[test]
  fn each_tier_has_its_own_colour() {
    let c: Vec<u32> = [1, 100, 1000, 5000, 10_000, 100_000].iter().map(|&a| ink(a)).collect();
    let mut d = c.clone();
    d.sort_unstable();
    d.dedup();
    assert_eq!(d.len(), c.len());
  }

  #[test]
  fn an_empty_answer_is_asked_again_after_a_growing_wait_and_art_lands_once() {
    let mut c = Cheers::default();
    assert!(c.want("r", 0) && !c.want("r", 0), "one ask at a time");
    assert!(!c.got("r", None, 0));
    assert!(!c.want("r", 59_999) && c.want("r", 60_000));
    assert!(!c.got("r", None, 60_000));
    assert!(!c.want("r", 60_000 + 119_999) && c.want("r", 60_000 + 120_000));
    assert!(c.got("r", Art::parse(&data()), 200_000));
    assert!(c.has("r") && !c.want("r", i64::MAX));
  }

  #[test]
  fn a_rooms_art_survives_other_rooms_coming_and_going() {
    let mut c = Cheers::default();
    let art = Art::parse(&data()).unwrap();
    c.got("room", Some(art.clone()), 0);
    for i in 0..70 {
      c.got(&format!("x{i}"), Some(art.clone()), 0);
      assert!(c.art("room").is_some());
    }
    assert!(c.has("room") && !c.has("x0") && c.rooms.len() == MAX_ROOMS);
  }
}
