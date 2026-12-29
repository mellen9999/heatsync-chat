// the one place every frame for heatsync's socket goes through. the server drops each frame past 30 a second a socket,
// silently (no reply, no close), so a hello of auth + every room's join + the youtube subscribes + the feeds, sent back to
// back, lost its tail with many tabs open. the ext and the terminal send one frame per 80ms; so does this
//
// a frame goes at once when nothing left in the last 80ms (a chat send adds no wait of its own); frames that find
// the socket busy wait in line, the sign-in first, then the room joins, then everything else, then the youtube
// subscribes, then the feeds
use serde_json::Value;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

pub(super) const GAP: Duration = Duration::from_millis(80);
// a line of frames this long is 80s behind the socket: further live frames (a settings sync, a tag) are let go.
// a hello is about 3 frames a tab, never near this
const MAX_QUEUED: usize = 1024;

const LANES: usize = 5;
const AUTH: usize = 0;
const ROOMS: usize = 1;
const LIVE: usize = 2;
const SUBS: usize = 3;
const FEEDS: usize = 4;

fn lane(f: &Value) -> usize {
  match f.get("type").and_then(Value::as_str).unwrap_or("") {
    "authenticate" => AUTH,
    // joins and leaves stay in one line, so a room left and joined again goes in that order; the resume
    // ack names rooms joined before it
    "channel:join" | "channel:leave" | "irc:join" | "irc:part" | "ack:channels" => ROOMS,
    t if t.starts_with("youtube:") => SUBS,
    t if t.starts_with("feed:") => FEEDS,
    _ => LIVE,
  }
}

// the room a join, leave or subscribe is about, as `State::rooms` names it
pub(super) fn room_of(f: &Value) -> Option<(&'static str, Box<str>)> {
  let text = |k: &str| f.get(k).and_then(Value::as_str);
  match text("type")? {
    "channel:join" | "channel:leave" => {
      let p = match text("platform")? {
        "twitch" => "twitch",
        "kick" => "kick",
        "youtube" => "youtube",
        _ => return None,
      };
      Some((p, text("channel")?.into()))
    }
    "irc:join" | "irc:part" => Some(("twitch", text("channel")?.into())),
    "youtube:subscribe" => Some(("youtube", crate::model::hsorigin::room(text("channelId")?))),
    _ => None,
  }
}

#[derive(Default)]
pub(super) struct Pace {
  q: [VecDeque<Value>; LANES],
  last: Option<Instant>,
}

impl Pace {
  pub fn push(&mut self, f: Value) {
    let l = lane(&f);
    if l == LIVE && self.len() >= MAX_QUEUED {
      return;
    }
    self.q[l].push_back(f);
  }

  pub fn len(&self) -> usize {
    self.q.iter().map(VecDeque::len).sum()
  }

  // when the next waiting frame may go; None = nothing waits
  pub fn next_at(&self, now: Instant) -> Option<Instant> {
    (self.len() > 0).then(|| self.last.map_or(now, |t| t + GAP))
  }

  // the frame to send now, if one waits and the last went 80ms ago or more
  pub fn take(&mut self, now: Instant) -> Option<Value> {
    if self.last.is_some_and(|t| now < t + GAP) {
      return None;
    }
    let f = self.q.iter_mut().find_map(VecDeque::pop_front)?;
    self.last = Some(now);
    Some(f)
  }

  // the rooms of the tab on screen go first among the waiting joins and subscribes, in the order given; every other
  // frame keeps its place, and all of one room's frames keep theirs (a leave still follows its join)
  pub fn promote(&mut self, front: &[(&'static str, Box<str>)]) {
    let rank = |f: &Value| room_of(f).and_then(|r| front.iter().position(|x| *x == r)).unwrap_or(usize::MAX);
    for l in [ROOMS, SUBS] {
      self.q[l].make_contiguous().sort_by_key(rank);
    }
  }
}
