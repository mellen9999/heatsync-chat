// which of a tab's channels a line goes to: one rule for every app (shared/send-targets.vectors.json, vendored as
// send-targets.vectors.json). a tab sends to ONE channel until you choose more (mellen 12-06: "all the multisends off
// by default", 12-10: "only 1 channel by default and u can turn on the others"). the choice lives in the tab's synced
// entry as `sendTargets {<leg id>: bool}`; a leg is on only when it is `true` there. nothing chosen = the first joined
// platform's first channel (its primary) that is live and you can send on, else the first you can send on (a tab
// opened for a live kick stream whose twitch namesake is offline talks to kick); a live extra channel never takes the
// default from its platform's primary, and a choice is never overridden by live. a reply goes where the line it
// answers came from: ALONE when that platform has several channels in the tab (a copy to a sibling channel is a
// double post), otherwise also, beside the legs chosen, unless you can't send there and another joined leg you can
// send on is left: then the tab sends where it would anyway and the line opens with the author's @name
// (mention_text). a line never goes nowhere
//
// a leg is a channel, not a platform: a tab's primaries keep their platform name as their id (`twitch`), an extra
// channel is its leg key (`twitch:forsen`, model::tab_legs::leg_key). every rule runs on those ids; the order is the
// tab's own (twitch, kick, youtube, then the extras as written). `skip` names a platform (every leg of it sits out) or
// one leg; `live` and `reply` name legs
use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::message::Platform;

// the three platform names, a primary's id and the order the primaries come in
const ORDER: [&str; 3] = ["twitch", "kick", "youtube"];

// the platform a leg id belongs to (`twitch:forsen` -> `twitch`)
pub fn platform_of(id: &str) -> &str {
  id.split(':').next().unwrap_or(id)
}

// the tab's joined legs in the tab's order: the primaries (twitch, kick, youtube), then the extras as written
fn joined_of<'a>(linked: &[&'a str]) -> Vec<&'a str> {
  let mut out: Vec<&str> = ORDER.into_iter().filter(|p| linked.contains(p)).collect();
  for k in linked {
    if k.contains(':') && !out.contains(k) {
      out.push(k);
    }
  }
  out
}

// a platform in `skip` is every leg of it; a leg id is that leg alone
fn skipped(skip: &[&str], id: &str) -> bool {
  skip.contains(&id) || (id.contains(':') && skip.contains(&platform_of(id)))
}

// the one leg an untouched tab sends to: a platform's first channel (its primary) that is live and sendable, else
// sendable, else any channel you can send on, else the first joined. an extra never outranks its own platform's first
// channel, live or not: where an untouched tab sends is the channel it opened on
fn default_leg<'a>(joined: &[&'a str], skip: &[&str], live: &[&str]) -> &'a str {
  let heads: Vec<&str> = joined
    .iter()
    .enumerate()
    .filter(|(i, p)| joined.iter().position(|q| platform_of(q) == platform_of(p)) == Some(*i))
    .map(|(_, p)| *p)
    .collect();
  heads
    .iter()
    .find(|p| !skipped(skip, p) && live.contains(p))
    .or_else(|| heads.iter().find(|p| !skipped(skip, p)))
    .or_else(|| joined.iter().find(|p| !skipped(skip, p)))
    .or(joined.first())
    .copied()
    .unwrap_or("")
}

// the joined leg a reply also goes to: the leg of the line it answers. not when you can't send there and another
// joined leg you can send on is left (a reply to a kick line while signed out of kick): the answered leg steps aside,
// the tab sends where it would anyway, and the line carries the author as an @name. with no other leg you can send on
// it stays, so it says how to link
fn answered<'a>(joined: &[&'a str], skip: &[&str], reply: Option<&str>) -> Option<&'a str> {
  let p = joined.iter().copied().find(|l| Some(*l) == reply)?;
  (!skipped(skip, p) || !joined.iter().any(|l| *l != p && !skipped(skip, l))).then_some(p)
}

// the one leg a reply goes to ALONE: the answered leg, when its platform has more than one channel in the tab (and the
// reply can go there at all). a tab with one channel per platform has none: its reply also goes to the legs chosen
fn reply_alone<'a>(joined: &[&'a str], skip: &[&str], reply: Option<&str>) -> Option<&'a str> {
  answered(joined, skip, reply).filter(|p| joined.iter().filter(|l| platform_of(l) == platform_of(p)).count() > 1)
}

// what a tab says about each leg: true = chosen; false and absent are the same (not chosen)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets(BTreeMap<String, bool>);

impl Targets {
  // the entry's `sendTargets`; anything that isn't an object of booleans is read as untouched
  pub fn from_value(v: Option<&Value>) -> Self {
    let mut t = Targets::default();
    if let Some(o) = v.and_then(Value::as_object) {
      for (k, v) in o {
        if let Some(b) = v.as_bool().filter(|_| ORDER.contains(&platform_of(k))) {
          t.0.insert(k.clone(), b);
        }
      }
    }
    t
  }

  // written onto the entry's `sendTargets`: the legs this holds change, any other key stays. an untouched tab
  // writes nothing
  pub fn write(&self, entry: &mut Map<String, Value>) {
    if self.0.is_empty() {
      return;
    }
    let mut o = entry.get("sendTargets").and_then(Value::as_object).cloned().unwrap_or_default();
    for (k, b) in &self.0 {
      o.insert(k.clone(), Value::Bool(*b));
    }
    entry.insert("sendTargets".into(), Value::Object(o));
  }

  // keep only the choices `keep` says yes to (a leg the tab no longer has)
  pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
    self.0.retain(|k, _| keep(k));
  }

  fn on(&self, id: &str) -> bool {
    self.0.get(id) == Some(&true)
  }

  // the legs a send reaches (resolveSendTargets), in the tab's order. `linked` = the tab's legs in its order; `skip` =
  // legs (or whole platforms) known not to take a send from this account; `live` = legs whose stream is live now
  // (empty = unknown: the order alone decides); `reply` = the leg of the line being answered
  pub fn resolve(&self, linked: &[&str], skip: &[&str], live: &[&str], reply: Option<&str>) -> Vec<String> {
    let joined = joined_of(linked);
    if joined.is_empty() {
      return Vec::new();
    }
    let mut on: Vec<&str> = joined.iter().copied().filter(|p| self.on(p)).collect();
    // a chosen leg you can't send on sits out while another chosen one carries the line
    let able: Vec<&str> = on.iter().copied().filter(|p| !skipped(skip, p)).collect();
    if !able.is_empty() {
      on = able;
    }
    let answer = answered(&joined, skip, reply);
    if let Some(alone) = reply_alone(&joined, skip, reply) {
      on = vec![alone];
    } else if on.is_empty() {
      on.push(answer.unwrap_or_else(|| default_leg(&joined, skip, live)));
    } else if let Some(r) = answer
      && !on.contains(&r)
    {
      on.push(r);
    }
    joined.into_iter().filter(|p| on.contains(p)).map(str::to_owned).collect()
  }

  // one leg switched (toggleSendTarget): every joined leg is written out from what the tab resolves to now, or from
  // its own choice when it has one, so what you saw is what is kept. None = refused: not joined, or it would switch
  // the last leg off
  pub fn toggled(&self, linked: &[&str], skip: &[&str], live: &[&str], leg: &str, on: bool) -> Option<Targets> {
    if !linked.contains(&leg) {
      return None;
    }
    let joined = joined_of(linked);
    let chosen = joined.iter().any(|p| self.on(p));
    let now = (!chosen).then(|| self.resolve(linked, skip, live, None));
    let next: BTreeMap<String, bool> = joined
      .iter()
      .map(|p| {
        let is = if *p == leg { on } else { now.as_ref().map_or_else(|| self.on(p), |n| n.iter().any(|x| x == p)) };
        ((*p).to_owned(), is)
      })
      .collect();
    next.values().any(|b| *b).then_some(Targets(next))
  }

  // the tab sending to this one leg and no other (what stepping to it chooses)
  pub fn only(linked: &[&str], leg: &str) -> Targets {
    Targets(joined_of(linked).into_iter().map(|p| (p.to_owned(), p == leg)).collect())
  }

  // the leg the target key steps to: the next joined leg after the one the line goes to now, in the tab's order,
  // wrapping, passing over a leg that sits out. None when there are fewer than two legs, or nothing else can carry it
  pub fn next_leg(&self, linked: &[&str], skip: &[&str], live: &[&str]) -> Option<String> {
    let joined = joined_of(linked);
    if joined.len() < 2 {
      return None;
    }
    let now = self.resolve(linked, skip, live, None);
    let from = joined.iter().position(|p| now.iter().any(|n| n == p)).unwrap_or(0);
    (1..=joined.len())
      .map(|i| joined[(from + i) % joined.len()])
      .find(|id| !skipped(skip, id))
      .filter(|id| *id != joined[from])
      .map(str::to_owned)
  }
}

// the most characters the tightest feed in `legs` takes (composerCharLimit); no feed = the common 500
pub fn limit(legs: &[Platform]) -> usize {
  legs.iter().map(|p| p.max_chars()).min().unwrap_or(500)
}

// kick takes 500 grapheme clusters AND 2048 utf-8 bytes (docs.kick.com/apis/chat)
const KICK_BYTES: usize = 2048;

// what a trimmed line costs against `p`'s cap, in that cap's own units (send-limits.vectors.json): twitch and
// youtube count characters; kick counts grapheme clusters, its byte ceiling folded in as bytes * 500 / 2048 rounded
// up, so cost > cap means too long for either reason
pub fn cost(p: Platform, text: &str) -> usize {
  if p != Platform::Kick {
    return text.chars().count();
  }
  let cap = p.max_chars();
  let g = super::line::breaks(text).count().saturating_sub(1);
  // within the byte ceiling the byte share is at most the cap, so the graphemes decide
  g.max((text.len() * cap).div_ceil(KICK_BYTES))
}

// how long the trimmed text counts against `limit(legs)`: the cap minus the room left on the tightest leg
pub fn length(legs: &[Platform], text: &str) -> usize {
  let text = text.trim();
  let lim = limit(legs);
  match legs.iter().map(|p| p.max_chars() as isize - cost(*p, text) as isize).min() {
    Some(room) => (lim as isize - room).max(0) as usize,
    None => text.chars().count(),
  }
}

// byte offset where the words go red: the longest prefix still within `limit(legs)`, cut on a grapheme. past
// the end when nothing is over
pub fn over_at(legs: &[Platform], text: &str) -> usize {
  let lim = limit(legs);
  if length(legs, text) <= lim {
    return text.len();
  }
  let cuts: Vec<usize> = super::line::breaks(text).collect();
  let n = cuts.partition_point(|&b| length(legs, &text[..b]) <= lim);
  cuts.get(n.saturating_sub(1)).copied().unwrap_or(0)
}

// where a line stands against the cap once the counter shows: close to it, or past it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
  Near,
  Over,
}

// the "n/limit" counter (ext charCountLabel): silent until the line is within a tenth of the cap, then
// the count of what goes on the wire (trimmed, as sent) in characters, not bytes: an é or an emoji is one.
// `Near` up to the cap, `Over` past it. counted for the legs a send reaches, each the way its platform counts (kick: graphemes + bytes)
pub fn counter(legs: &[Platform], text: &str, limit: usize) -> Option<(String, Fill)> {
  let text = text.trim();
  // bytes only ever overcount what is counted: a short line is settled without counting
  if limit == 0 || text.len() * 10 <= limit * 9 {
    return None;
  }
  let n = length(legs, text);
  (n * 10 > limit * 9).then(|| (format!("{n}/{limit}"), if n > limit { Fill::Over } else { Fill::Near }))
}

// a reply that can't carry its platform's reply id opens with `@author` (ext replyMentionText): youtube has no
// reply threading at all, and a reply to a kick line sent on twitch (your account isn't on kick) can't carry kick's
// id. left alone when it already does, with no author, and when the mention would push it past what the tightest of
// `legs` takes. a `/me` line keeps its `/me` in front: the name goes into the action
pub fn mention_text(text: &str, author: &str, legs: &[Platform]) -> String {
  let author = author.trim().trim_start_matches('@');
  if author.is_empty() {
    return text.to_owned();
  }
  let (lead, body) = match text.strip_prefix("/me ") {
    Some(rest) => ("/me ", rest),
    None => ("", text),
  };
  let head = format!("@{author}");
  let t = body.trim_start();
  let already = t.get(..head.len()).is_some_and(|h| h.eq_ignore_ascii_case(&head))
    && t[head.len()..].chars().next().is_none_or(char::is_whitespace);
  let with = format!("{head} {body}");
  if already || length(legs, &with) > limit(legs) { text.to_owned() } else { format!("{lead}{with}") }
}

// youtube has no reply threading, so the youtube feed's copy of a reply opens with `@author` (ext ytReplyText)
pub fn yt_reply_text(text: &str, author: &str) -> String {
  mention_text(text, author, &[Platform::Youtube])
}

#[cfg(test)]
mod tests {
  use super::*;
  use Platform::*;

  #[test]
  fn the_counter_wakes_within_a_tenth_of_the_cap_and_counts_characters_trimmed() {
    let n = |len: usize, limit| counter(&[], &"a".repeat(len), limit);
    assert_eq!(n(450, 500), None, "exactly nine tenths is still quiet");
    assert_eq!(n(451, 500), Some(("451/500".into(), Fill::Near)));
    assert_eq!(n(500, 500), Some(("500/500".into(), Fill::Near)), "at the cap is not over");
    assert_eq!(n(501, 500), Some(("501/500".into(), Fill::Over)));
    assert_eq!(n(181, 200), Some(("181/200".into(), Fill::Near)), "youtube's cap");
    assert_eq!(n(180, 200), None);
    assert_eq!(n(0, 500), None);
    // what is sent is trimmed: the spaces around it are not counted
    assert_eq!(counter(&[], &format!("  {}  ", "a".repeat(451)), 500).unwrap().0, "451/500");
    assert_eq!(counter(&[], &format!("  {}  ", "a".repeat(400)), 500), None);
    // characters, not bytes: 451 two-byte letters and 451 emoji are each 451
    assert_eq!(counter(&[], &"é".repeat(451), 500).unwrap().0, "451/500");
    assert_eq!(counter(&[], &"😂".repeat(451), 500).unwrap().0, "451/500");
    assert_eq!(counter(&[], &"😂".repeat(300), 500), None, "1200 bytes, 300 characters");
  }

  const LIMITS: &str = include_str!("send-limits.vectors.json");

  fn text_of(c: &serde_json::Value) -> String {
    c["parts"]
      .as_array()
      .unwrap()
      .iter()
      .map(|p| p["s"].as_str().unwrap().repeat(p["n"].as_u64().unwrap() as usize))
      .collect()
  }

  #[test]
  fn every_send_limit_vector_costs_the_same() {
    let all: serde_json::Value = serde_json::from_str(LIMITS).unwrap();
    let cases = all["cases"].as_array().unwrap();
    assert!(cases.len() >= 15);
    for c in cases {
      for k in c.as_object().unwrap().keys() {
        assert!(
          ["name", "platform", "parts", "cost", "tooLong"].contains(&k.as_str()),
          "{}: unknown field {k}",
          c["name"]
        );
      }
      let p = Platform::from_name(c["platform"].as_str().unwrap()).unwrap();
      let t = text_of(c);
      assert_eq!(cost(p, &t), c["cost"].as_u64().unwrap() as usize, "{}", c["name"]);
      assert_eq!(cost(p, &t) > p.max_chars(), c["tooLong"].as_bool().unwrap(), "{}", c["name"]);
    }
  }

  #[test]
  fn kick_lines_count_by_graphemes_and_bytes_in_the_composer() {
    let fam = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
    assert_eq!(length(&[Kick], &"😀".repeat(300)), 300);
    assert!(counter(&[Kick], &"😀".repeat(300), 500).is_none(), "1200 bytes, 300 graphemes: quiet");
    assert_eq!(counter(&[Kick], &fam.repeat(82), 500), Some(("501/500".into(), Fill::Over)), "bytes decide");
    assert_eq!(over_at(&[Kick], &"a".repeat(10)), 10, "nothing over");
    assert_eq!(over_at(&[Kick], &fam.repeat(82)), fam.len() * 81, "the 82nd family is the one over");
    assert_eq!(over_at(&[Kick], &format!("{}x", "a".repeat(500))), 500);
    // the tightest leg still decides
    assert_eq!(length(&[Twitch, Youtube], &"a".repeat(150)), 150);
  }

  #[test]
  fn the_vendored_send_limits_vectors_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, LIMITS.as_bytes());
    let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, include_str!("send-limits.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }

  #[test]
  fn the_tightest_feed_sets_the_limit() {
    assert_eq!(limit(&[Twitch, Kick]), 500);
    assert_eq!(limit(&[Twitch, Youtube]), 200);
    assert_eq!(limit(&[Youtube]), 200);
    assert_eq!(limit(&[]), 500);
  }

  #[test]
  fn a_reply_that_cannot_thread_opens_with_the_authors_name_once_inside_an_action_and_never_past_a_cap() {
    assert_eq!(mention_text("gg", "bob", &[Twitch]), "@bob gg");
    assert_eq!(mention_text("gg", "@bob", &[Twitch]), "@bob gg");
    assert_eq!(mention_text("@BOB gg", "bob", &[Twitch]), "@BOB gg");
    assert_eq!(mention_text("/me waves", "bob", &[Twitch]), "/me @bob waves");
    assert_eq!(mention_text("gg", "", &[Twitch]), "gg");
    let long = "x".repeat(498);
    assert_eq!(mention_text(&long, "bob", &[Twitch, Kick]), long, "past 500 the name is dropped, not the words");
    let near = "x".repeat(190);
    assert_eq!(mention_text(&near, "bob", &[Twitch]), format!("@bob {near}"));
    assert_eq!(mention_text(&near, "bob", &[Twitch, Youtube]), format!("@bob {near}"), "190 + 5 still fits youtube");
    assert_eq!(
      mention_text(&"x".repeat(197), "bob", &[Twitch, Youtube]).len(),
      197,
      "past youtube's 200 it is dropped"
    );
  }

  #[test]
  fn a_reply_reaches_youtube_as_an_at_mention() {
    assert_eq!(yt_reply_text("gg", "bob"), "@bob gg");
    assert_eq!(yt_reply_text("gg", "@bob"), "@bob gg", "no doubled @");
    assert_eq!(yt_reply_text("@Bob gg", "bob"), "@Bob gg", "already there");
    assert_eq!(yt_reply_text("@bobby gg", "bob"), "@bob @bobby gg", "a longer name isn't the mention");
    assert_eq!(yt_reply_text("gg", ""), "gg");
    let long = "x".repeat(198);
    assert_eq!(yt_reply_text(&long, "bob"), long, "past the cap the mention is dropped, not the words");
  }
}

#[cfg(test)]
mod targets_tests;
