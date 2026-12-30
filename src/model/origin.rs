// lines you sent: this app's own sends (words, when, send id, picks, how many chats it went to) and the lines the
// site tells your other clients of (`chat:origin_broadcast`, ext social.js trackSentMessage(text, 'heatsync')). an
// echo of one finds its picks and its send id here; one that went to two or more chats wears [H] (`fanned`), one that
// went to a single chat never does. matched by text, only on your own lines; bounded; an echo must also be within
// seconds of the send
use std::collections::VecDeque;

use super::message::{HsEmote, Platform};

const WINDOW_MS: i64 = 24 * 3600 * 1000;
// an echo that beat the broadcast here is seconds old (ext retroFoldOwnEchoes, SENT_DEDUP_WINDOW)
pub const RACE_MS: i64 = 10_000;
// how far a line's own time may sit from the broadcast and still be its echo (youtube batches lag)
const ECHO_MS: i64 = 30_000;
const MAX: usize = 64;
// the server's own bound on the text
const MAX_TEXT: usize = 500;

struct Sent {
  words: Box<str>,
  at: i64,
  // empty: another device's
  send: Box<str>,
  picks: Box<[HsEmote]>,
  // the chats this app sent it to; empty = another device's, which says nothing of where it went
  legs: Box<[Platform]>,
}

impl Sent {
  // this echo reads as that send's words
  fn is(&self, ts: i64, body: &str, typed: Option<&str>) -> bool {
    (ts - self.at).abs() < ECHO_MS && (*self.words == *body || typed == Some(&*self.words))
  }
}

#[derive(Default)]
pub struct Origins(VecDeque<Sent>);

// the frame's text, as the echo will read (a kick send's `[emote:id:name]` tokens are their names, ext
// _unkickEmotes); None = junk
pub fn text(v: &serde_json::Value) -> Option<Box<str>> {
  let t = v.get("text").and_then(serde_json::Value::as_str)?.trim();
  if t.is_empty() || t.chars().count() > MAX_TEXT {
    return None;
  }
  Some(crate::net::relay::unkick(t).trim().into())
}

// a reply's echo without the leading `@parent `, None when it has none
pub fn unreply(body: &str) -> Option<&str> {
  let (at, rest) = body.split_once(char::is_whitespace)?;
  (at.len() > 1 && at.starts_with('@')).then(|| rest.trim())
}

// two copies of one send's words: the same, or one a reply's with a `@name ` in front (the youtube copy of a reply
// opens with its own `@name`, twitch's echo with the parent's)
pub fn same_words(a: &str, b: &str) -> bool {
  let (a, b) = (a.trim(), b.trim());
  a == b || unreply(a).is_some_and(|w| b == w || unreply(b) == Some(w)) || unreply(b) == Some(a)
}

impl Origins {
  pub fn note(&mut self, now: i64, text: Box<str>) {
    self.push(now, text, "".into(), Box::default());
  }

  // a send of this app to `legs` chats: its id too, to file its twitch echo under it (`send_of`)
  pub fn note_send(&mut self, now: i64, text: Box<str>, send: Box<str>, legs: Box<[Platform]>) {
    self.push(now, text, send, legs);
  }

  fn push(&mut self, now: i64, words: Box<str>, send: Box<str>, legs: Box<[Platform]>) {
    self.0.retain(|s| now - s.at < WINDOW_MS);
    if self.0.len() == MAX {
      self.0.pop_front();
    }
    self.0.push_back(Sent { words, at: now, send, picks: Box::default(), legs });
  }

  // `ts`: when the line was said. an echo lands seconds after the send; the same words said natively
  // later are not that heatsync send (M1)
  // `reply`: the line answers someone, so twitch put `@parent ` in front of what was typed (server 7864a5c9)
  pub fn sent(&self, ts: i64, body: &str, reply: bool) -> bool {
    let body = body.trim();
    let typed = if reply { unreply(body) } else { None };
    !body.is_empty() && self.0.iter().any(|s| s.is(ts, body, typed))
  }

  // the echo is of a send this app made to two or more chats: one row stands for all its legs, whichever of them
  // are in this tab, and wears each chat's logo from the first echo. a send of another device says nothing of its legs
  pub fn fan_of(&self, ts: i64, body: &str, reply: bool) -> &[Platform] {
    let body = body.trim();
    let typed = if reply { unreply(body) } else { None };
    if body.is_empty() {
      return &[];
    }
    self.0.iter().find(|s| s.legs.len() > 1 && s.is(ts, body, typed)).map_or(&[], |s| &s.legs)
  }

  // the picks this app's send `send` shipped (the santa copy you chose, not the room's): its echo wears them
  pub fn picks_for(&mut self, send: &str, picks: Box<[HsEmote]>) {
    if let Some(e) = self.0.iter_mut().rev().find(|e| &*e.send == send) {
      e.picks = picks;
    }
  }

  // the picks of the send this echo is (same match as `sent`): a line you sent draws what you picked in it,
  // from the send itself and not from the room's word for the name; empty when it carried none
  pub fn picks_of(&self, ts: i64, body: &str, reply: bool) -> &[HsEmote] {
    let body = body.trim();
    let typed = if reply { unreply(body) } else { None };
    // the nearest send of these words in time is the one this echo is: the same words typed again a moment later,
    // with no pick, are the room's word and wear none
    self.0.iter().rev().filter(|s| s.is(ts, body, typed)).min_by_key(|s| (ts - s.at).abs()).map_or(&[], |s| &s.picks)
  }

  // the send id of the send of this app that `sent` finds for this echo; None for a line another device told us of
  pub fn send_of(&self, ts: i64, body: &str, reply: bool) -> Option<&str> {
    let body = body.trim();
    let typed = if reply { unreply(body) } else { None };
    self.0.iter().rev().find(|s| !s.send.is_empty() && s.is(ts, body, typed)).map(|s| &*s.send)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_reply_echo_keeps_its_origin_without_the_parents_mention() {
    let mut o = Origins::default();
    o.note(0, "gg wp".into());
    assert!(o.sent(1000, "@bob gg wp", true), "twitch puts @parent in front of a reply");
    assert!(!o.sent(1000, "@bob gg wp", false), "a plain line is matched as it is");
    assert!(!o.sent(1000, "@bob gg", true));
    assert!(o.sent(1000, "gg wp", true), "a reply that came back bare still matches");
    assert_eq!(unreply("@bob   hi there"), Some("hi there"));
    assert_eq!(unreply("@ hi"), None);
    assert_eq!(unreply("hi @bob"), None);
  }

  #[test]
  fn a_heatsync_send_is_known_by_its_words_and_moment() {
    let mut o = Origins::default();
    o.note(0, text(&json!({"type": "chat:origin_broadcast", "text": " gg wp ", "origin": "heatsync"})).unwrap());
    assert!(o.sent(1000, "gg wp", false));
    assert!(!o.sent(1000, "gg", false));
    assert!(!o.sent(WINDOW_MS + 1, "gg wp", false), "a day later it is forgotten");
    // M1: the same words typed straight into twitch an hour later are not that heatsync send
    assert!(!o.sent(3_600_000, "gg wp", false), "an echo is seconds after the send, not hours");
    assert!(text(&json!({"text": ""})).is_none());
    assert!(text(&json!({"text": "x".repeat(501)})).is_none());
    assert!(text(&json!({"text": 5})).is_none());
    assert_eq!(&*text(&json!({"text": "hi [emote:37225:KEKLEO]"})).unwrap(), "hi KEKLEO", "as kick's echo reads");
    for i in 0..200 {
      o.note(2000 + i, format!("{i}").into());
    }
    assert_eq!(o.0.len(), MAX, "bounded");
  }
}
