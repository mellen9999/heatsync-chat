// which messages heatsync says went through heatsync, for anyone's lines: ids per (platform, channel) from the
// seed (`GET /api/chat/origins`) and from `chat:origin` pushes, plus the sends already on screen so one send to
// several feeds reads as one line. keyed by message id, never by words
use std::collections::{HashMap, VecDeque};

use super::message::Platform;

// tests break a fold on purpose, to see the send fold vectors go red (app::tests_sendfold)
#[cfg(test)]
thread_local!(pub static BROKEN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) });
#[cfg(test)]
pub const SENDS_OFF: u8 = 1;
#[cfg(test)]
pub const ECHOES_OFF: u8 = 2;

pub fn broken(_bit: u8) -> bool {
  #[cfg(test)]
  return BROKEN.get() & _bit != 0;
  #[cfg(not(test))]
  false
}

const ROOMS: usize = 256;
const IDS: usize = 4000;
const SENDS: usize = 512;

// a name without the one `@` youtube writes before a handle (the heatsync account stores it bare)
pub fn bare(name: &str) -> &str {
  name.strip_prefix('@').unwrap_or(name)
}

// a room's key as both ends spell it: lowercase, no youtube `@`
pub fn room(chan: &str) -> Box<str> {
  bare(chan).to_ascii_lowercase().into()
}

// a line heatsync named: (message id, send id "" when none, how many chats its send went to: 0 = the server did not
// say (a server before the `legs` field), 1 = one, 2 or more = several; the platforms it named for the send, as a
// mask: bit 1 twitch, 2 kick, 4 youtube, 0 = none named (a server before `chats`))
pub type Named = (Box<str>, Box<str>, u8, u8);

// a platform's bit in a `chats` mask
pub fn chat_bit(p: Platform) -> u8 {
  match p {
    Platform::Twitch => 1,
    Platform::Kick => 2,
    Platform::Youtube => 4,
  }
}

// the platforms a `chats` mask names, in twitch, kick, youtube order
pub fn chats_in(mask: u8) -> Vec<Platform> {
  [Platform::Twitch, Platform::Kick, Platform::Youtube].into_iter().filter(|p| mask & chat_bit(*p) != 0).collect()
}

#[derive(Default)]
struct Ids {
  // message id → (send id, legs, chats mask)
  map: HashMap<Box<str>, (Box<str>, u8, u8)>,
  order: VecDeque<Box<str>>,
}

#[derive(Default)]
pub struct Heat {
  rooms: HashMap<(Platform, Box<str>), Ids>,
}

impl Heat {
  // `sid` is the send id, empty when the server gave none. `legs` only ever grows: a later copy of the send being
  // filed re-announces the earlier ones with the new count, and a late lower number never takes it back. `chats`
  // (the platforms named) only ever adds
  pub fn note(&mut self, p: Platform, chan: &str, id: &str, sid: &str, legs: u8, chats: u8) {
    let key = (p, room(chan));
    if !self.rooms.contains_key(&key) && self.rooms.len() >= ROOMS {
      return;
    }
    let r = self.rooms.entry(key).or_default();
    let (legs, chats) = r.map.get(id).map_or((legs, chats), |(_, was, named)| (legs.max(*was), chats | named));
    if r.map.insert(id.into(), (sid.into(), legs, chats)).is_none() {
      r.order.push_back(id.into());
      if r.order.len() > IDS
        && let Some(old) = r.order.pop_front()
      {
        r.map.remove(&old);
      }
    }
  }

  // Some(send id, "" when none) when `id` is a heatsync line in that room
  pub fn get(&self, p: Platform, chan: &str, id: &str) -> Option<&str> {
    self.rooms.get(&(p, room(chan)))?.map.get(id).map(|(s, ..)| &**s)
  }

  // how many chats the send of `id` went to, as the server said (0 = it did not)
  pub fn legs(&self, p: Platform, chan: &str, id: &str) -> u8 {
    self.rooms.get(&(p, room(chan))).and_then(|r| r.map.get(id)).map_or(0, |(_, n, _)| *n)
  }

  // a line the server named: [H] when its send went to two or more chats, and the chats it named join the ones
  // the line is known in
  pub fn mark_line(&self, p: Platform, chan: &str, m: &mut super::message::Message) {
    let named = chats_in(self.chats(p, chan, &m.id));
    if self.legs(p, chan, &m.id) >= 2 || named.len() >= 2 {
      m.extra().multi = true;
    }
    if !named.is_empty() {
      let x = m.extra();
      x.legs = super::message::union_legs(&x.legs, &named);
    }
  }

  // the platforms the server named for the send of `id` (a mask, 0 = none named)
  pub fn chats(&self, p: Platform, chan: &str, id: &str) -> u8 {
    self.rooms.get(&(p, room(chan))).and_then(|r| r.map.get(id)).map_or(0, |(.., c)| *c)
  }
}

// the first platform to show a row of each send. a later row of the same send from another platform folds
#[derive(Default)]
pub struct Sends {
  seen: HashMap<Box<str>, Platform>,
  order: VecDeque<Box<str>>,
  // sends whose twitch copy was the one that folded: the row standing for each stands for twitch's leg too
  // (ChatView::lend_owed). newest kept, bounded: a tab nobody opens never settles them
  owed: VecDeque<Box<str>>,
  // sends another platform's copy folded into: the row standing for each stands for two legs, so it wears [H]
  // (ChatView::settle_joined). bounded like `owed`
  joined: VecDeque<(Box<str>, Platform)>,
}

const OWED: usize = 64;

impl Sends {
  // true = show this row (first of its send, or the same platform again); false = another platform's copy
  pub fn claim(&mut self, sid: &str, p: Platform) -> bool {
    if sid.is_empty() || broken(1) {
      return true;
    }
    if let Some(q) = self.seen.get(sid) {
      if *q != p {
        if self.joined.len() == OWED {
          self.joined.pop_front();
        }
        self.joined.push_back((sid.into(), p));
        if p == Platform::Twitch {
          if self.owed.len() == OWED {
            self.owed.pop_front();
          }
          self.owed.push_back(sid.into());
        }
      }
      return *q == p;
    }
    self.seen.insert(sid.into(), p);
    self.order.push_back(sid.into());
    if self.order.len() > SENDS
      && let Some(old) = self.order.pop_front()
    {
      self.seen.remove(&old);
    }
    true
  }

  // the sends whose twitch copy folded since the last call, oldest first
  pub fn take_owed(&mut self) -> Vec<Box<str>> {
    self.owed.drain(..).collect()
  }

  // the sends another platform's copy folded into since the last call, oldest first, each with the platform of the
  // copy that folded (a chat the row stands for now)
  pub fn take_joined(&mut self) -> Vec<(Box<str>, Platform)> {
    self.joined.drain(..).collect()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // the row standing for a send reads in the twitch room once twitch's copy folded into it: only that fold is owed
  #[test]
  fn a_twitch_copy_that_folds_is_owed_and_no_other_fold_is() {
    let mut s = Sends::default();
    assert!(s.claim("S", Platform::Kick));
    assert!(!s.claim("S", Platform::Twitch) && !s.claim("S", Platform::Youtube));
    assert_eq!(s.take_owed(), [Box::<str>::from("S")]);
    assert!(s.take_owed().is_empty(), "taken once");
    assert!(s.claim("T", Platform::Twitch) && !s.claim("T", Platform::Kick) && s.claim("T", Platform::Twitch));
    assert!(s.take_owed().is_empty(), "twitch stands in its own room; kick's fold owes nothing");
    for i in 0..OWED + 10 {
      s.claim(&format!("k{i}"), Platform::Kick);
      s.claim(&format!("k{i}"), Platform::Twitch);
    }
    assert_eq!(s.take_owed().len(), OWED, "a tab nobody opens keeps the newest only");
  }

  #[test]
  fn a_send_is_joined_only_by_another_platforms_copy() {
    let mut s = Sends::default();
    assert!(s.claim("S", Platform::Kick) && s.claim("S", Platform::Kick), "one platform, however many tabs");
    assert!(s.take_joined().is_empty(), "one leg is no join");
    assert!(!s.claim("S", Platform::Youtube));
    assert_eq!(s.take_joined(), [(Box::<str>::from("S"), Platform::Youtube)], "a second leg folded in");
    assert!(s.take_joined().is_empty(), "taken once");
  }

  #[test]
  fn ids_are_found_by_room_and_bounded() {
    let mut h = Heat::default();
    h.note(Platform::Youtube, "@MrBeast", "a", "s1", 0, 0);
    assert_eq!(h.get(Platform::Youtube, "mrbeast", "a"), Some("s1"), "the @ and the case do not matter");
    assert_eq!(h.get(Platform::Twitch, "mrbeast", "a"), None, "another platform's room");
    for i in 0..IDS + 10 {
      h.note(Platform::Twitch, "x", &i.to_string(), "", 0, 0);
    }
    assert!(
      h.get(Platform::Twitch, "x", "0").is_none() && h.get(Platform::Twitch, "x", &(IDS + 9).to_string()).is_some()
    );
  }

  #[test]
  fn legs_only_grow() {
    let mut h = Heat::default();
    assert_eq!(h.legs(Platform::Twitch, "x", "a"), 0, "never named");
    h.note(Platform::Twitch, "x", "a", "s", 1, 0);
    assert_eq!(h.legs(Platform::Twitch, "x", "a"), 1);
    h.note(Platform::Twitch, "x", "a", "s", 2, 0);
    h.note(Platform::Twitch, "x", "a", "s", 1, 0);
    h.note(Platform::Twitch, "x", "a", "s", 0, 0);
    assert_eq!(h.legs(Platform::Twitch, "x", "a"), 2, "a late lower number is ignored");
  }

  #[test]
  fn chats_only_add() {
    let mut h = Heat::default();
    assert_eq!(h.chats(Platform::Twitch, "x", "a"), 0, "never named");
    h.note(Platform::Twitch, "x", "a", "s", 2, chat_bit(Platform::Twitch));
    h.note(Platform::Twitch, "x", "a", "s", 2, chat_bit(Platform::Kick));
    h.note(Platform::Twitch, "x", "a", "s", 2, 0);
    assert_eq!(chats_in(h.chats(Platform::Twitch, "x", "a")), [Platform::Twitch, Platform::Kick]);
    assert_eq!(chats_in(7), [Platform::Twitch, Platform::Kick, Platform::Youtube], "in the fixed order");
  }

  #[test]
  fn one_send_shows_on_one_platform() {
    let mut s = Sends::default();
    assert!(s.claim("S", Platform::Twitch));
    assert!(s.claim("S", Platform::Twitch), "the same platform's other tab");
    assert!(!s.claim("S", Platform::Kick), "the other feed's copy folds");
    assert!(s.claim("", Platform::Kick) && s.claim("", Platform::Youtube), "no send id never folds");
    assert!(s.claim("T", Platform::Kick), "a different send");
  }
}
