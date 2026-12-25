// who is a heatsync user on kick and youtube: presence only, keyed by THAT platform's own account id (a kick
// numeric id, a youtube channel id), never by a name. the answer is `/api/users/emotes/batch`'s `present`
// (or a set with a row in it) for `kick:<id>` / `ytc:<UC id>`; twitch is `Senders::known`. a positive answer
// is kept for the session, a negative one is asked again after a while (they may sign up or send a ticket)
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::cosmetics::id::PaintId;

// the asks below are idle since the flame mark went (nothing reads `known` for a mark); the detection stays by
// decision, so the reader and its two clocks stay
#[allow(dead_code)]
const TTL_MISS: Duration = Duration::from_secs(5 * 60);
#[allow(dead_code)]
const INFLIGHT: Duration = Duration::from_secs(30);
const MAX_KEYS: usize = 1000;

struct Entry {
  present: bool,
  fetched: Option<Instant>,
  asked: Option<Instant>,
}

#[derive(Default)]
pub struct Presence {
  map: HashMap<PaintId, Entry>,
  wanted: Vec<PaintId>,
}

// the batch's token for an account of a platform that has no emote-set path here: kick and youtube only
pub fn token(id: &PaintId) -> Option<String> {
  match id {
    PaintId::Kick(n) => Some(format!("kick:{n}")),
    PaintId::Youtube(c) => Some(format!("ytc:{c}")),
    _ => None,
  }
}

impl Presence {
  // is this kick or youtube account known to use heatsync? queues them for the next batch when unknown or
  // stale (asking is part of looking). other ids are never asked
  #[allow(dead_code)]
  pub fn known(&mut self, id: &PaintId) -> bool {
    if token(id).is_none() {
      return false;
    }
    let now = crate::util::clock::now();
    if !self.map.contains_key(id) && self.map.len() >= MAX_KEYS {
      self.evict();
    }
    let e = self.map.entry(id.clone()).or_insert(Entry { present: false, fetched: None, asked: None });
    let stale = !e.present && e.fetched.is_none_or(|f| now - f > TTL_MISS);
    if stale && e.asked.is_none_or(|a| now - a > INFLIGHT) {
      e.asked = Some(now);
      self.wanted.push(id.clone());
    }
    e.present
  }

  // heatsync vouches for them without a batch (a ticket on their line). true when that is news
  pub fn vouch(&mut self, id: &PaintId) -> bool {
    if token(id).is_none() {
      return false;
    }
    if !self.map.contains_key(id) && self.map.len() >= MAX_KEYS {
      self.evict();
    }
    let e = self.map.entry(id.clone()).or_insert(Entry { present: false, fetched: None, asked: None });
    !std::mem::replace(&mut e.present, true)
  }

  // a batch answered for `id`. true when they just became known; a "no" never takes a "yes" back
  pub fn answer(&mut self, id: &PaintId, present: bool) -> bool {
    let Some(e) = self.map.get_mut(id) else { return false };
    e.fetched = Some(crate::util::clock::now());
    e.asked = None;
    present && !std::mem::replace(&mut e.present, true)
  }

  pub fn take_wanted(&mut self) -> Vec<PaintId> {
    std::mem::take(&mut self.wanted)
  }

  fn evict(&mut self) {
    let oldest = self.map.iter().min_by_key(|(_, e)| (e.present, e.fetched.or(e.asked))).map(|(k, _)| k.clone());
    if let Some(k) = oldest {
      self.map.remove(&k);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn k(n: u64) -> PaintId {
    PaintId::Kick(n)
  }

  #[test]
  fn asked_once_then_known_for_good() {
    let mut p = Presence::default();
    assert!(!p.known(&k(5)));
    assert_eq!(p.take_wanted(), vec![k(5)]);
    assert!(!p.known(&k(5)) && p.take_wanted().is_empty(), "in flight: not asked twice");
    assert!(p.answer(&k(5), true), "news");
    assert!(p.known(&k(5)) && p.take_wanted().is_empty());
    assert!(!p.answer(&k(5), false) && p.known(&k(5)), "a later no never takes it back");
  }

  #[test]
  fn platforms_never_share_a_key() {
    let mut p = Presence::default();
    p.known(&k(5));
    p.answer(&k(5), true);
    p.take_wanted();
    // the same number as a twitch, or another platform's, id is a different person
    assert!(!p.known(&PaintId::Twitch(5)) && p.take_wanted().is_empty(), "twitch is Senders' business");
    assert!(!p.vouch(&PaintId::Native("5".into())));
    assert_eq!(token(&k(5)).as_deref(), Some("kick:5"));
    let uc = format!("UC{}", "a".repeat(22));
    assert_eq!(token(&PaintId::Youtube(uc.as_str().into())), Some(format!("ytc:{uc}")));
    assert_eq!(token(&PaintId::Twitch(5)), None);
  }

  #[test]
  fn a_vouch_makes_them_known_without_asking() {
    let mut p = Presence::default();
    assert!(p.vouch(&k(9)) && !p.vouch(&k(9)));
    assert!(p.known(&k(9)) && p.take_wanted().is_empty());
  }

  #[test]
  fn a_no_is_asked_again_later() {
    let mut p = Presence::default();
    p.known(&k(1));
    p.take_wanted();
    p.answer(&k(1), false);
    assert!(!p.known(&k(1)) && p.take_wanted().is_empty(), "fresh no: not asked");
    crate::util::clock::age_by(TTL_MISS + Duration::from_secs(1));
    p.known(&k(1));
    assert_eq!(p.take_wanted(), vec![k(1)]);
  }

  #[test]
  fn bounded() {
    let mut p = Presence::default();
    for n in 1..=(MAX_KEYS as u64 + 50) {
      p.known(&k(n));
    }
    assert!(p.map.len() <= MAX_KEYS);
  }
}
