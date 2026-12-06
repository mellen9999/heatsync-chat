// lines you sent through heatsync.org: the site tells your other clients (`chat:origin_broadcast`, ext
// social.js trackSentMessage(text, 'heatsync')) and the platform's echo of it wears [H] instead of
// [T]/[K]. matched by text, only on your own lines; bounded; an echo must also be within seconds of the send
use std::collections::VecDeque;

use super::message::HsEmote;

const WINDOW_MS: i64 = 24 * 3600 * 1000;
// an echo that beat the broadcast here is seconds old (ext retroFoldOwnEchoes, SENT_DEDUP_WINDOW)
pub const RACE_MS: i64 = 10_000;
// how far a line's own time may sit from the broadcast and still be its echo (youtube batches lag)
const ECHO_MS: i64 = 30_000;
const MAX: usize = 64;
// the server's own bound on the text
const MAX_TEXT: usize = 500;

// words, when, send id (empty: another device's), the picks it shipped
type Sent = (Box<str>, i64, Box<str>, Box<[HsEmote]>);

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

impl Origins {
  pub fn note(&mut self, now: i64, text: Box<str>) {
    self.note_send(now, text, "".into());
  }

  // a send of this app: its id too, to file its twitch echo under it (`send_of`)
  pub fn note_send(&mut self, now: i64, text: Box<str>, send: Box<str>) {
    self.0.retain(|(_, at, _, _)| now - at < WINDOW_MS);
    if self.0.len() == MAX {
      self.0.pop_front();
    }
    self.0.push_back((text, now, send, Box::default()));
  }

  // `ts`: when the line was said. an echo lands seconds after the send; the same words said natively
  // later are not that heatsync send (M1)
  // `reply`: the line answers someone, so twitch put `@parent ` in front of what was typed (server 7864a5c9)
  pub fn sent(&self, ts: i64, body: &str, reply: bool) -> bool {
    let body = body.trim();
    let typed = if reply { unreply(body) } else { None };
    !body.is_empty()
      && self.0.iter().any(|(t, at, _, _)| (ts - at).abs() < ECHO_MS && (**t == *body || typed == Some(&**t)))
  }

  // the picks this app's send `send` shipped (the santa copy you chose, not the room's): its echo wears them
  pub fn picks_for(&mut self, send: &str, picks: Box<[HsEmote]>) {
    if let Some(e) = self.0.iter_mut().rev().find(|e| &*e.2 == send) {
      e.3 = picks;
    }
  }

  // the picks of the send this echo is (same match as `sent`): a line you sent draws what you picked in it,
  // from the send itself and not from the room's word for the name; empty when it carried none
  pub fn picks_of(&self, ts: i64, body: &str, reply: bool) -> &[HsEmote] {
    let body = body.trim();
    let typed = if reply { unreply(body) } else { None };
    // the nearest send of these words in time is the one this echo is: the same words typed again a moment later,
    // with no pick, are the room's word and wear none
    self
      .0
      .iter()
      .rev()
      .filter(|(t, at, _, _)| (ts - at).abs() < ECHO_MS && (**t == *body || typed == Some(&**t)))
      .min_by_key(|(_, at, _, _)| (ts - at).abs())
      .map_or(&[], |e| &e.3)
  }

  // the send id of the send of this app that `sent` finds for this echo; None for a line another device told us of
  pub fn send_of(&self, ts: i64, body: &str, reply: bool) -> Option<&str> {
    let body = body.trim();
    let typed = if reply { unreply(body) } else { None };
    self
      .0
      .iter()
      .rev()
      .find(|(t, at, s, _)| !s.is_empty() && (ts - at).abs() < ECHO_MS && (**t == *body || typed == Some(&**t)))
      .map(|(_, _, s, _)| &**s)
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
