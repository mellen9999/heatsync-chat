// who did a twitch moderator action (`modlog:action`): heatsync's mod log watch tells the moderator's own sockets, for
// a room they moderate, which mod banned, timed out, unbanned, untimed out or deleted for whom. never the line's
// words and never the reason. a frame is hostile json: every name is a plain login or the frame is nothing
use serde_json::Value;

use crate::model::ident;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
  Ban,
  Timeout,
  Unban,
  Untimeout,
  Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
  // the room's login
  pub chan: Box<str>,
  pub what: Do,
  // who it was done to (a deleted line: its author, when the frame names one)
  pub target: Box<str>,
  // the moderator's login
  pub by: Box<str>,
  // when, ms; never later than `now`
  pub at: i64,
}

// a frame and the row of its echo meet when they come within this many ms of each other
const WINDOW_MS: i64 = 15_000;
// rows and frames kept for the other to find
const KEEP: usize = 32;

// a mod log row that names no moderator yet
struct Open {
  id: Box<str>,
  chan: Box<str>,
  what: String,
  at: i64,
}

// the bookkeeping that names a mod log row: twitch's own echo of a ban says no mod, and the frame that does comes
// before or after it
#[derive(Default)]
pub struct Names {
  open: Vec<Open>,
  told: Vec<Named>,
  seq: u32,
}

// does this frame name this row's action? the same room, and the person's name in its words (a delete that names
// no author is the row that says only that a line went)
fn fits(n: &Named, chan: &str, what: &str, generic: &str) -> bool {
  *n.chan == *chan && if n.target.is_empty() { what == generic } else { what.to_lowercase().contains(&*n.target) }
}

impl Names {
  fn trim(&mut self, now: i64) {
    self.open.retain(|o| now - o.at < WINDOW_MS);
    self.told.retain(|t| now - t.at < WINDOW_MS);
    // room for the one about to be pushed
    for _ in KEEP - 1..self.open.len() {
      self.open.remove(0);
    }
    for _ in KEEP - 1..self.told.len() {
      self.told.remove(0);
    }
  }

  // a row was written that names no one: a frame told earlier may be its mod (the moderator's login), else the row is
  // kept for a frame to come (its id)
  pub fn echo(&mut self, chan: &str, what: &str, generic: &str, now: i64) -> Result<Box<str>, Box<str>> {
    self.trim(now);
    if let Some(i) = self.told.iter().position(|n| fits(n, chan, what, generic) && (now - n.at).abs() < WINDOW_MS) {
      return Ok(self.told.remove(i).by);
    }
    self.seq = self.seq.wrapping_add(1);
    let id: Box<str> = format!("modlog:{}", self.seq).into();
    self.open.push(Open { id: id.clone(), chan: chan.into(), what: what.to_owned(), at: now });
    Err(id)
  }

  // a frame came: the row it names (its id, its words, when) when the echo is already written, else the frame waits
  pub fn frame(&mut self, n: Named, generic: &str, now: i64) -> Option<(Box<str>, String, i64)> {
    self.trim(now);
    match self.open.iter().position(|o| fits(&n, &o.chan, &o.what, generic)) {
      Some(i) => {
        let o = self.open.remove(i);
        Some((o.id, o.what, o.at))
      }
      None => {
        self.told.push(n);
        None
      }
    }
  }
}

// a twitch room id as heatsync's watch route takes it: digits only, 1 to 20 of them
pub fn room_id(s: &str) -> bool {
  (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn login(v: &Value, key: &str) -> Option<Box<str>> {
  let s = v.get(key)?.as_str()?;
  ident::twitch_login(&s.to_ascii_lowercase()).then(|| s.to_ascii_lowercase().into())
}

pub fn frame(v: &Value, now: i64) -> Option<Named> {
  let chan = login(v, "broadcasterLogin")?;
  let by = login(v, "actor")?;
  let what = match v.get("action")?.as_str()? {
    "ban" => Do::Ban,
    "timeout" => Do::Timeout,
    "unban" => Do::Unban,
    "untimeout" => Do::Untimeout,
    "delete" => Do::Delete,
    _ => return None,
  };
  let target = login(v, "target");
  // everything but a delete is done to someone; a delete's author is a help to the match, not a need
  if target.is_none() && what != Do::Delete {
    return None;
  }
  let at = v.get("at").and_then(Value::as_i64).filter(|t| *t > 0).map_or(now, |t| t.min(now));
  Some(Named { chan, what, target: target.unwrap_or_default(), by, at })
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn named(chan: &str, target: &str, by: &str, at: i64) -> Named {
    Named { chan: chan.into(), what: Do::Ban, target: target.into(), by: by.into(), at }
  }

  #[test]
  fn an_echo_and_its_frame_meet_either_way_round_inside_the_window() {
    const G: &str = "a message was deleted";
    let mut n = Names::default();
    // the echo first, the frame after: the row is named
    let id = n.echo("alpha", "bob was permanently banned", G, 1_000).unwrap_err();
    assert_eq!(
      n.frame(named("alpha", "bob", "modman", 1_200), G, 1_300),
      Some((id, "bob was permanently banned".into(), 1_000))
    );
    assert_eq!(n.frame(named("alpha", "bob", "modman", 1_200), G, 1_400), None, "a row is named once; the frame waits");
    // the frame first, the echo after
    assert_eq!(n.echo("alpha", "Bob timed out for 600s", G, 2_000), Ok("modman".into()), "the held frame claims it");
    // another room, another person, and a frame too late are never the one
    let _ = n.echo("alpha", "cat was permanently banned", G, 3_000);
    assert_eq!(n.frame(named("beta", "cat", "x", 3_000), G, 3_000), None);
    assert_eq!(n.frame(named("alpha", "dog", "x", 3_000), G, 3_000), None);
    let _ = n.echo("alpha", "eve was permanently banned", G, 4_000);
    assert_eq!(n.frame(named("alpha", "eve", "x", 4_000), G, 4_000 + WINDOW_MS + 1), None, "too late");
    // a delete that names no author is the plain "a line went" row
    let id = n.echo("alpha", G, G, 50_000).unwrap_err();
    assert_eq!(n.frame(named("alpha", "", "modman", 50_100), G, 50_200).map(|r| r.0), Some(id));
  }

  #[test]
  fn what_is_kept_is_bounded() {
    let mut n = Names::default();
    for i in 0..100 {
      let _ = n.echo("a", &format!("u{i} banned"), "", 1_000);
      n.frame(named("a", &format!("zz{i}"), "m", 1_000), "", 1_000);
    }
    assert!(n.open.len() <= KEEP && n.told.len() <= KEEP);
  }

  #[test]
  fn only_a_plain_room_id_goes_to_the_watch_route() {
    assert!(room_id("10000001") && room_id(&"9".repeat(20)));
    for bad in ["", "abc", "12 3", "12\"}", "-5", "1.5", "١٢٣", &"9".repeat(21)] {
      assert!(!room_id(bad), "{bad:?}");
    }
  }

  #[test]
  fn a_frame_is_read_and_a_hostile_one_is_nothing() {
    let ok = |v: Value| frame(&v, 2_000);
    let f =
      ok(json!({"action": "timeout", "broadcasterLogin": "Alpha", "target": "Troll", "actor": "ModMan", "at": 1500}));
    assert_eq!(
      f,
      Some(Named { chan: "alpha".into(), what: Do::Timeout, target: "troll".into(), by: "modman".into(), at: 1500 })
    );
    assert_eq!(ok(json!({"action": "unban", "broadcasterLogin": "a", "target": "b", "actor": "c"})).unwrap().at, 2_000);
    assert_eq!(
      ok(json!({"action": "ban", "broadcasterLogin": "a", "target": "b", "actor": "c", "at": 9_999_999})).unwrap().at,
      2_000
    );
    // a delete may name no author; any other action must name its target
    assert_eq!(
      ok(json!({"action": "delete", "broadcasterLogin": "a", "actor": "c", "msgId": "m1"})).unwrap().target,
      "".into()
    );
    for bad in [
      json!({"action": "ban", "broadcasterLogin": "a", "actor": "c"}),
      json!({"action": "ban", "broadcasterLogin": "a", "target": "b"}),
      json!({"action": "kill", "broadcasterLogin": "a", "target": "b", "actor": "c"}),
      json!({"action": "ban", "broadcasterLogin": "a b", "target": "b", "actor": "c"}),
      json!({"action": "ban", "broadcasterLogin": "a", "target": "b\n", "actor": "c"}),
      json!({"action": "ban", "broadcasterLogin": "a", "target": "b", "actor": "../c"}),
      json!({"action": "ban", "broadcasterLogin": 7, "target": "b", "actor": "c"}),
    ] {
      assert_eq!(ok(bad.clone()), None, "{bad}");
    }
  }
}
