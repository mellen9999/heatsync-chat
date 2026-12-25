// the server numbers every frame it sends to a room (`_seq`, with the room's name in `_ch`). the highest number
// seen per room is what a new socket tells the server (`ack:channels`), and the server replays what came after.
// a replay can hand back a frame that already arrived (a drop in the middle of a burst, another worker's copy),
// so a number seen lately is not drawn twice. numbers are not strictly in order across the server's workers, so
// "lower than the highest" alone never drops a frame: only a number seen before does.

use crate::model::ident;
use std::collections::{HashMap, VecDeque};

// how many recent numbers a room remembers, and how far below the highest a number must fall to be a restart
// of the room's count (the server's counter expires with an idle room) and not a late frame
const RECENT: usize = 64;
const RESTART: u64 = 1000;
// rooms a socket may name in one ack: the server's own cap
pub(super) const MAX_ACKS: usize = 200;

#[derive(Default)]
struct Mark {
  top: u64,
  recent: VecDeque<u64>,
}

#[derive(Default)]
pub(super) struct Seqs {
  rooms: HashMap<Box<str>, Mark>,
}

// a frame's room (`twitch/fo_one`, `kick/x_q`, `youtube/<handle>`) and its number, when it names both
pub(super) fn of(v: &serde_json::Value) -> Option<(&str, u64)> {
  let ch = v.get("_ch")?.as_str()?;
  let (plat, key) = ch.split_once('/')?;
  (matches!(plat, "twitch" | "kick" | "youtube") && ident::relay_key(key)).then_some(())?;
  Some((ch, v.get("_seq")?.as_u64()?))
}

impl Seqs {
  // false: this number was seen already, the frame is a repeat. the caller only asks for rooms it is in, so a
  // stray frame cannot take a slot
  pub(super) fn note(&mut self, ch: &str, seq: u64) -> bool {
    let m = self.rooms.entry(ch.into()).or_default();
    if m.recent.contains(&seq) {
      return false;
    }
    if seq + RESTART < m.top {
      m.top = 0;
      m.recent.clear();
    }
    m.top = m.top.max(seq);
    if m.recent.len() == RECENT {
      m.recent.pop_front();
    }
    m.recent.push_back(seq);
    true
  }

  pub(super) fn forget(&mut self, ch: &str) {
    self.rooms.remove(ch);
  }

  // the highest number per room, for the ack a new socket opens with
  pub(super) fn acks(&self) -> Vec<(&str, u64)> {
    self.rooms.iter().take(MAX_ACKS).map(|(c, m)| (&**c, m.top)).collect()
  }

  #[cfg(test)]
  pub(super) fn is_empty(&self) -> bool {
    self.rooms.is_empty()
  }

  #[cfg(test)]
  pub(super) fn top(&self, ch: &str) -> Option<u64> {
    self.rooms.get(ch).map(|m| m.top)
  }
}
