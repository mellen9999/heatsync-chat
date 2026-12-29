// a went-live row's title, read in its streamer's room. a line has a room (the emote law): the row's own
// channel, never the tab that shows it. a streamer a tab is reads through that tab's room; any other twitch or
// kick streamer gets a room of their own here, asked of heatsync once (`net::title_room`), kept for the run,
// bounded. until it lands the title is plain words (a room still loading borrows nothing from another), then
// the row is laid out again. heatsync's own emotes of the streamer first, then ffz, 7tv and bttv (kick: 7tv);
// the globals close the walk, as in any room
use std::collections::{HashMap, VecDeque};

use super::{Emote, Leg, Provider, Set, shows};
use crate::util::time::now_ms;

// rooms held at once; the oldest leaves first
const CAP: usize = 24;
// a failed ask is made again after this, by the next row that wants it
const RETRY_MS: i64 = 120_000;

// the walk of a room's third-party sets, ffz then 7tv then bttv, as `CHANNEL_ORDER` has it
const ORDER: [Provider; 3] = [Provider::Ffz, Provider::SevenTv, Provider::Bttv];

#[derive(Debug, Default)]
pub struct Room {
  // the streamer's own heatsync emotes: gated by the heatsync emotes switch where they are read
  pub owner: Set,
  // each provider's set, in the walk's order
  pub sets: Vec<(Provider, Set)>,
}

impl Room {
  // `sets` arrive in any order and any number: they are filed in the room's walk order, one per provider
  pub fn new(owner: Set, mut sets: Vec<(Provider, Set)>) -> Room {
    sets.retain(|(p, _)| ORDER.contains(p));
    sets.sort_by_key(|(p, _)| ORDER.iter().position(|q| q == p));
    sets.dedup_by_key(|(p, _)| *p);
    Room { owner, sets }
  }
}

enum Slot {
  Asked,
  Held(Room),
  Failed(i64),
}

// what a word is in a title room
pub enum Read<'a> {
  // the room has not answered: the word stays a word
  Loading,
  // an emote of the room; true = the streamer's own heatsync one
  Hit(&'a Emote, bool),
  // the room answered (or could not) and has no such word: the globals are next
  Miss,
}

#[derive(Default)]
pub struct Rooms {
  held: HashMap<Leg, Slot>,
  // the order `held` was filled in, oldest first, for eviction
  order: VecDeque<Leg>,
}

impl Rooms {
  // a go-live row wants this streamer's room: true = ask for it now (never asked, or a failed ask is old enough)
  pub fn want(&mut self, leg: &Leg) -> bool {
    match self.held.get(leg) {
      Some(Slot::Failed(at)) if now_ms() - *at >= RETRY_MS => {}
      Some(_) => return false,
      None => self.order.push_back(leg.clone()),
    }
    self.held.insert(leg.clone(), Slot::Asked);
    while self.held.len() > CAP {
      let Some(old) = self.order.pop_front() else { break };
      self.held.remove(&old);
    }
    true
  }

  // the answer to an ask: false = nobody wants it now (the room was evicted meanwhile), nothing is kept
  pub fn put(&mut self, leg: Leg, room: Option<Room>) -> bool {
    let Some(slot) = self.held.get_mut(&leg) else { return false };
    *slot = match room {
      Some(r) => Slot::Held(r),
      None => Slot::Failed(now_ms()),
    };
    true
  }

  // the word in this streamer's room. `owners`: the streamer's own heatsync emotes may draw. `fold`: the case
  // round (the spelling that sorts first, the streamer's own before the channel's)
  pub fn read(&self, leg: &Leg, word: &str, fold: bool, owners: bool) -> Read<'_> {
    let room = match self.held.get(leg) {
      Some(Slot::Held(r)) => r,
      Some(Slot::Failed(_)) => return Read::Miss,
      Some(Slot::Asked) | None => return Read::Loading,
    };
    if fold {
      let own = owners.then(|| room.owner.iter().filter(|(_, e)| shows(e)).map(|(k, e)| (&**k, e)));
      if let Some(e) = own.and_then(|o| crate::law::fold_best(word, o)) {
        return Read::Hit(e, true);
      }
      let rest = room.sets.iter().flat_map(|(_, s)| s.iter().filter(|(_, e)| shows(e)).map(|(k, e)| (&**k, e)));
      return crate::law::fold_best(word, rest).map_or(Read::Miss, |e| Read::Hit(e, false));
    }
    if owners && let Some(e) = room.owner.get(word).filter(shows) {
      return Read::Hit(e, true);
    }
    room.sets.iter().find_map(|(_, s)| s.get(word).filter(shows)).map_or(Read::Miss, |e| Read::Hit(e, false))
  }

  #[cfg(test)]
  pub fn len(&self) -> usize {
    self.held.len()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::Platform;

  fn e(url: &str) -> Emote {
    Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 }
  }

  fn leg(name: &str) -> Leg {
    (Platform::Twitch, name.into())
  }

  fn url(r: Read) -> Option<(String, bool)> {
    match r {
      Read::Hit(x, own) => Some((x.url.to_string(), own)),
      _ => None,
    }
  }

  #[test]
  fn a_room_walks_the_streamers_own_then_ffz_7tv_bttv_whatever_order_they_came() {
    let mut r = Rooms::default();
    let l = leg("fo_one");
    assert!(r.want(&l));
    let sets = vec![
      (Provider::Bttv, [("W".into(), e("bttv"))].into()),
      (Provider::SevenTv, [("W".into(), e("7tv")), ("S".into(), e("7tv-s"))].into()),
      (Provider::Ffz, [("F".into(), e("ffz"))].into()),
    ];
    assert!(r.put(l.clone(), Some(Room::new([("O".into(), e("own")), ("W".into(), e("own-w"))].into(), sets))));
    assert_eq!(url(r.read(&l, "W", false, true)), Some(("own-w".into(), true)));
    assert_eq!(url(r.read(&l, "W", false, false)), Some(("7tv".into(), false)), "heatsync emotes off: 7tv wins");
    assert_eq!(url(r.read(&l, "F", false, true)), Some(("ffz".into(), false)));
    assert!(matches!(r.read(&l, "nope", false, true), Read::Miss));
  }

  #[test]
  fn the_case_round_takes_the_spelling_that_sorts_first_and_the_streamers_own_before_the_channels() {
    let mut r = Rooms::default();
    let l = leg("fo_one");
    r.want(&l);
    let sets = vec![(Provider::SevenTv, [("kekw".into(), e("low")), ("KEKW".into(), e("up"))].into())];
    r.put(l.clone(), Some(Room::new([("Kekw".into(), e("own"))].into(), sets)));
    assert_eq!(url(r.read(&l, "kEkW", true, true)), Some(("own".into(), true)));
    assert_eq!(url(r.read(&l, "kEkW", true, false)), Some(("up".into(), false)), "upper sorts before lower");
  }

  #[test]
  fn a_room_loading_is_words_a_failed_one_is_the_globals_and_a_failed_ask_is_made_again_later() {
    let mut r = Rooms::default();
    let l = leg("fo_one");
    assert!(matches!(r.read(&l, "W", false, true), Read::Loading), "never asked");
    assert!(r.want(&l));
    assert!(!r.want(&l), "asked once");
    assert!(matches!(r.read(&l, "W", false, true), Read::Loading));
    assert!(r.put(l.clone(), None));
    assert!(matches!(r.read(&l, "W", false, true), Read::Miss));
    assert!(!r.want(&l), "a fresh failure waits");
    if let Some(Slot::Failed(at)) = r.held.get_mut(&l) {
      *at -= RETRY_MS + 1;
    }
    assert!(r.want(&l), "an old failure is asked again");
  }

  #[test]
  fn flagged_emotes_never_draw_and_the_rooms_are_bounded() {
    let mut r = Rooms::default();
    let l = leg("a");
    r.want(&l);
    let hid = Emote { cw: crate::heatsync::content::UNREAD, ..e("held") };
    r.put(l.clone(), Some(Room::new(Set::new(), vec![(Provider::SevenTv, [("H".into(), hid)].into())])));
    assert!(matches!(r.read(&l, "H", false, true), Read::Miss), "held until heatsync has said what is flagged");
    for i in 0..100 {
      r.want(&leg(&format!("c{i}")));
    }
    assert!(r.len() <= CAP);
    assert!(!r.put(l, None), "an evicted room's answer is nobody's");
  }
}
