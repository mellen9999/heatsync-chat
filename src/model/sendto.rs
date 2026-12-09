// which of a merged tab's feeds a line goes to: one rule for every app (shared/send-targets.vectors.json, vendored as
// send-targets.vectors.json). a tab joined to more than one platform sends to ONE of them until you choose more
// (mellen 12-06: "all the multisends off by default"). the choice lives in the tab's synced entry as
// `sendTargets {twitch?, kick?, youtube?}`; a leg is on only when it is `true` there. nothing chosen = the first
// joined of twitch, kick, youtube that is live and you can send on, else the first you can send on (a tab opened for
// a live kick stream whose twitch namesake is offline talks to kick); a choice is never overridden by live. a reply
// also goes where the line it answers came from, unless you can't send there and another joined feed you can send on
// is left: then the tab sends where it would anyway and the line opens with the author's @name (mention_text). a line
// never goes nowhere
use serde_json::{Map, Value};

use super::message::Platform;

const ALL: [Platform; 3] = [Platform::Twitch, Platform::Kick, Platform::Youtube];
const KEYS: [&str; 3] = ["twitch", "kick", "youtube"];

fn slot(p: Platform) -> usize {
  ALL.iter().position(|a| *a == p).unwrap_or(0)
}

// what a tab says about each platform: Some(true) = chosen; Some(false) and None are the same (not chosen)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Targets([Option<bool>; 3]);

impl Targets {
  // the entry's `sendTargets`; anything that isn't an object of booleans is read as untouched
  pub fn from_value(v: Option<&Value>) -> Self {
    let mut t = Targets::default();
    if let Some(o) = v.and_then(Value::as_object) {
      for (i, k) in KEYS.iter().enumerate() {
        t.0[i] = o.get(*k).and_then(Value::as_bool);
      }
    }
    t
  }

  // written onto the entry's `sendTargets`: only the three platform keys change, any other key stays. an
  // untouched tab writes nothing
  pub fn write(&self, entry: &mut Map<String, Value>) {
    if self.0.iter().all(Option::is_none) {
      return;
    }
    let mut o = entry.get("sendTargets").and_then(Value::as_object).cloned().unwrap_or_default();
    for (i, k) in KEYS.iter().enumerate() {
      if let Some(b) = self.0[i] {
        o.insert((*k).into(), Value::Bool(b));
      }
    }
    entry.insert("sendTargets".into(), Value::Object(o));
  }

  // the feeds a send reaches (resolveSendTargets), in twitch, kick, youtube order. `skip` = feeds known not to take
  // a send from this account; `live` = joined feeds whose stream is live now (empty = unknown: the order alone
  // decides); `reply` = the platform of the line being answered
  pub fn resolve(
    &self,
    linked: &[Platform],
    skip: &[Platform],
    live: &[Platform],
    reply: Option<Platform>,
  ) -> Vec<Platform> {
    let joined: Vec<Platform> = ALL.into_iter().filter(|p| linked.contains(p)).collect();
    let Some(first) = joined.first().copied() else { return Vec::new() };
    let mut on: Vec<Platform> = joined.iter().copied().filter(|p| self.0[slot(*p)] == Some(true)).collect();
    // a chosen leg you can't send on sits out while another chosen one carries the line
    let able: Vec<Platform> = on.iter().copied().filter(|p| !skip.contains(p)).collect();
    if !able.is_empty() {
      on = able;
    }
    // a reply to a feed you can't send on steps aside while another joined feed you can send on is left; with none
    // it stays, so the send says how to link
    let reply = joined
      .iter()
      .copied()
      .find(|p| Some(*p) == reply)
      .filter(|r| !skip.contains(r) || !joined.iter().any(|p| p != r && !skip.contains(p)));
    if on.is_empty() {
      let able = |p: &Platform| !skip.contains(p);
      let own =
        joined.iter().copied().find(|p| able(p) && live.contains(p)).or_else(|| joined.iter().copied().find(able));
      on.push(reply.or(own).unwrap_or(first));
    } else if let Some(r) = reply
      && !on.contains(&r)
    {
      on.push(r);
    }
    ALL.into_iter().filter(|p| on.contains(p)).collect()
  }

  // one platform switched (toggleSendTarget): every joined leg is written out from what the tab resolves to now, or
  // from its own choice when it has one, so what you saw is what is kept. None = refused: not joined, or it would
  // switch the last leg off
  pub fn toggled(
    &self,
    linked: &[Platform],
    skip: &[Platform],
    live: &[Platform],
    p: Platform,
    on: bool,
  ) -> Option<Targets> {
    if !linked.contains(&p) {
      return None;
    }
    let chosen = linked.iter().any(|l| self.0[slot(*l)] == Some(true));
    let now = (!chosen).then(|| self.resolve(linked, skip, live, None));
    let mut t = *self;
    for l in linked {
      t.0[slot(*l)] =
        Some(if *l == p { on } else { now.as_ref().map_or(self.0[slot(*l)] == Some(true), |n| n.contains(l)) });
    }
    linked.iter().any(|l| t.0[slot(*l)] == Some(true)).then_some(t)
  }

  // ctrl-n: each leg alone in turn, then all, then the first alone again (a pair someone picked elsewhere steps to all).
  // live only sets where an untouched tab starts from: the leg it was sending to
  pub fn cycled(&self, linked: &[Platform], skip: &[Platform], live: &[Platform]) -> Targets {
    let on = self.resolve(linked, skip, live, None);
    let mut t = *self;
    // the leg to be alone next; None = all of them
    let pick = match on.as_slice() {
      [one] => linked.iter().position(|l| l == one).and_then(|i| linked.get(i + 1)).copied(),
      all if all.len() == linked.len() => linked.first().copied(),
      _ => None,
    };
    for l in linked {
      t.0[slot(*l)] = Some(pick.is_none_or(|n| n == *l));
    }
    t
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
  use serde_json::json;

  const TK: [Platform; 2] = [Twitch, Kick];
  const TKY: [Platform; 3] = [Twitch, Kick, Youtube];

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

  const FILE: &str = include_str!("send-targets.vectors.json");

  fn plat(v: &serde_json::Value) -> Platform {
    match v.as_str().unwrap() {
      "twitch" => Twitch,
      "kick" => Kick,
      "youtube" => Youtube,
      p => panic!("a platform this runner does not know: {p}"),
    }
  }

  fn plats(v: Option<&serde_json::Value>) -> Vec<Platform> {
    v.and_then(|v| v.as_array()).map(|a| a.iter().map(plat).collect()).unwrap_or_default()
  }

  // a field this runner does not read is a failure: a rule that grew a knob must not pass unread
  fn only(c: &serde_json::Value, known: &[&str]) {
    for k in c.as_object().unwrap().keys() {
      assert!(known.contains(&k.as_str()), "{}: a field this runner does not know: {k}", c["name"]);
    }
  }

  #[test]
  fn every_resolve_vector_picks_the_same_legs() {
    let all: serde_json::Value = serde_json::from_str(FILE).unwrap();
    let cases = all["resolve"].as_array().unwrap();
    assert!(cases.len() >= 22);
    for c in cases {
      only(c, &["name", "targets", "linked", "skip", "live", "replyTo", "want"]);
      let t = Targets::from_value(c.get("targets"));
      let reply = c.get("replyTo").filter(|v| !v.is_null()).map(plat);
      let got = t.resolve(&plats(c.get("linked")), &plats(c.get("skip")), &plats(c.get("live")), reply);
      assert_eq!(got, plats(c.get("want")), "{}", c["name"]);
    }
  }

  #[test]
  fn every_toggle_vector_writes_the_same_choice() {
    let all: serde_json::Value = serde_json::from_str(FILE).unwrap();
    let cases = all["toggle"].as_array().unwrap();
    assert!(cases.len() >= 9);
    for c in cases {
      only(c, &["name", "targets", "linked", "skip", "live", "platform", "on", "want"]);
      let t = Targets::from_value(c.get("targets"));
      let (linked, skip, live) = (plats(c.get("linked")), plats(c.get("skip")), plats(c.get("live")));
      let got = t.toggled(&linked, &skip, &live, plat(&c["platform"]), c["on"].as_bool().unwrap());
      let want = c["want"].as_object().map(|o| {
        let mut w = Targets::default();
        for (i, k) in KEYS.iter().enumerate() {
          w.0[i] = o.get(*k).and_then(serde_json::Value::as_bool);
        }
        w
      });
      assert_eq!(got, want, "{}", c["name"]);
    }
  }

  #[test]
  fn the_vendored_send_targets_vectors_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes());
    let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, include_str!("send-targets.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }

  #[test]
  fn the_vendored_send_limits_vectors_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, LIMITS.as_bytes());
    let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, include_str!("send-limits.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }

  #[test]
  fn nothing_said_means_one_feed() {
    assert_eq!(Targets::default().resolve(&TKY, &[], &[], None), [Twitch]);
    assert_eq!(Targets::from_value(Some(&json!({"kick": true}))).resolve(&TKY, &[], &[], None), [Kick]);
    assert_eq!(Targets::from_value(Some(&json!({"kick": false}))).resolve(&TKY, &[], &[], None), [Twitch]);
    // a key for a feed the tab doesn't have changes nothing; junk is untouched
    assert_eq!(Targets::from_value(Some(&json!({"youtube": true}))).resolve(&TK, &[], &[], None), [Twitch]);
    assert_eq!(Targets::from_value(Some(&json!("kick"))), Targets::default());
    assert_eq!(Targets::from_value(Some(&json!({"kick": "no"}))), Targets::default());
  }

  #[test]
  fn an_untouched_tab_sends_to_the_live_feed_and_a_choice_ignores_live() {
    let r = |t: &Targets, live: &[Platform]| t.resolve(&TKY, &[], live, None);
    let none = Targets::default();
    assert_eq!(r(&none, &[Kick]), [Kick], "only kick is live");
    assert_eq!(r(&none, &[Twitch, Kick]), [Twitch], "both live: the order decides");
    assert_eq!(r(&none, &[]), [Twitch], "none live: the order");
    assert_eq!(none.resolve(&TKY, &[Kick], &[Kick], None), [Twitch], "a live feed you can't send on is passed over");
    let twitch = Targets::from_value(Some(&json!({"twitch": true})));
    assert_eq!(r(&twitch, &[Kick]), [Twitch], "live never overrides a choice");
    // switching twitch on from an untouched tab keeps the live leg it was sending to
    let t = none.toggled(&TK, &[], &[Kick], Twitch, true).unwrap();
    assert_eq!(t.resolve(&TK, &[], &[], None), [Twitch, Kick]);
    // ctrl-n steps on from the live leg, not from twitch
    assert_eq!(none.cycled(&TKY, &[], &[Kick]).resolve(&TKY, &[], &[], None), [Youtube]);
  }

  #[test]
  fn toggling_writes_every_joined_leg_and_never_leaves_nowhere() {
    let t = Targets::default().toggled(&TKY, &[], &[], Kick, true).unwrap();
    assert_eq!(t.resolve(&TKY, &[], &[], None), [Twitch, Kick]);
    let mut o = Map::new();
    t.write(&mut o);
    assert_eq!(o["sendTargets"], json!({"twitch": true, "kick": true, "youtube": false}));
    let t = t.toggled(&TKY, &[], &[], Twitch, false).unwrap();
    assert_eq!(t.resolve(&TKY, &[], &[], None), [Kick]);
    assert!(t.toggled(&TKY, &[], &[], Kick, false).is_none(), "the last one stays on");
    assert!(t.toggled(&TK, &[], &[], Youtube, true).is_none(), "a feed the tab doesn't have");
    assert_eq!(t.toggled(&TKY, &[], &[], Youtube, true).unwrap().resolve(&TKY, &[], &[], None), [Kick, Youtube]);
  }

  #[test]
  fn ctrl_n_goes_each_alone_then_all() {
    let mut t = Targets::default();
    let mut seen = Vec::new();
    for _ in 0..5 {
      t = t.cycled(&TKY, &[], &[]);
      seen.push(t.resolve(&TKY, &[], &[], None));
    }
    assert_eq!(seen, [vec![Kick], vec![Youtube], TKY.to_vec(), vec![Twitch], vec![Kick]]);
    // a pair someone picked on the ext steps on to all
    let pair = Targets::from_value(Some(&json!({"twitch": true, "kick": true, "youtube": false})));
    assert_eq!(pair.cycled(&TKY, &[], &[]).resolve(&TKY, &[], &[], None), TKY);
    // one feed has nothing to cycle
    assert_eq!(Targets::default().cycled(&[Kick], &[], &[]).resolve(&[Kick], &[], &[], None), [Kick]);
  }

  #[test]
  fn written_back_in_the_exts_shape_keeping_other_keys() {
    let mut e = json!({"id": "a", "sendTargets": {"twitch": true, "future": 1}}).as_object().unwrap().clone();
    Targets::from_value(Some(&json!({"twitch": false, "kick": true}))).write(&mut e);
    assert_eq!(e["sendTargets"], json!({"twitch": false, "kick": true, "future": 1}));
    let mut e = json!({"id": "a"}).as_object().unwrap().clone();
    Targets::default().write(&mut e);
    assert!(!e.contains_key("sendTargets"), "untouched writes nothing");
  }

  #[test]
  fn the_tightest_feed_sets_the_limit() {
    assert_eq!(limit(&[Twitch, Kick]), 500);
    assert_eq!(limit(&[Twitch, Youtube]), 200);
    assert_eq!(limit(&[Youtube]), 200);
    assert_eq!(limit(&[]), 500);
  }

  #[test]
  fn a_reply_to_a_feed_you_cannot_send_on_steps_aside_for_one_you_can() {
    let none = Targets::default();
    assert_eq!(none.resolve(&TK, &[Kick], &[], Some(Kick)), [Twitch], "kick signed out: the default carries it");
    assert_eq!(none.resolve(&TK, &[], &[], Some(Kick)), [Kick], "kick linked: unchanged");
    assert_eq!(
      none.resolve(&TK, &[Twitch, Kick], &[], Some(Kick)),
      [Kick],
      "nothing else can: it stays and says how to link"
    );
    let twitch = Targets::from_value(Some(&json!({"twitch": true})));
    assert_eq!(twitch.resolve(&TKY, &[Kick], &[], Some(Kick)), [Twitch], "not added to a chosen set");
    let youtube = Targets::from_value(Some(&json!({"youtube": true})));
    assert_eq!(youtube.resolve(&TKY, &[Kick], &[], Some(Kick)), [Youtube], "a feed turned off stays off");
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
