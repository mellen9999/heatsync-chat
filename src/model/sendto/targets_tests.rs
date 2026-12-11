// the send rule on its own: the shared vectors (shared/send-targets.vectors.json, vendored) and the hand cases
use super::*;
use serde_json::{Value, json};

const FILE: &str = include_str!("../send-targets.vectors.json");

fn ids(v: Option<&Value>) -> Vec<String> {
  v.and_then(Value::as_array).map(|a| a.iter().map(|x| x.as_str().unwrap().to_owned()).collect()).unwrap_or_default()
}

fn refs(v: &[String]) -> Vec<&str> {
  v.iter().map(String::as_str).collect()
}

// a field this runner does not read is a failure: a rule that grew a knob must not pass unread
fn only(c: &Value, known: &[&str]) {
  for k in c.as_object().unwrap().keys() {
    assert!(known.contains(&k.as_str()), "{}: a field this runner does not know: {k}", c["name"]);
  }
}

fn file() -> Value {
  serde_json::from_str(FILE).unwrap()
}

#[test]
fn every_resolve_vector_picks_the_same_legs() {
  let all = file();
  let cases = all["resolve"].as_array().unwrap();
  assert!(cases.len() >= 50);
  for c in cases {
    only(c, &["name", "targets", "linked", "skip", "live", "replyTo", "want"]);
    let t = Targets::from_value(c.get("targets"));
    let (linked, skip, live) = (ids(c.get("linked")), ids(c.get("skip")), ids(c.get("live")));
    let reply = c.get("replyTo").and_then(Value::as_str);
    let got = t.resolve(&refs(&linked), &refs(&skip), &refs(&live), reply);
    assert_eq!(got, ids(c.get("want")), "{}", c["name"]);
  }
}

#[test]
fn every_toggle_vector_writes_the_same_choice() {
  let all = file();
  let cases = all["toggle"].as_array().unwrap();
  assert!(cases.len() >= 16);
  for c in cases {
    only(c, &["name", "targets", "linked", "skip", "live", "platform", "on", "want"]);
    let t = Targets::from_value(c.get("targets"));
    let (linked, skip, live) = (ids(c.get("linked")), ids(c.get("skip")), ids(c.get("live")));
    let leg = c["platform"].as_str().unwrap();
    let got = t.toggled(&refs(&linked), &refs(&skip), &refs(&live), leg, c["on"].as_bool().unwrap());
    let want =
      c["want"].as_object().map(|o| Targets(o.iter().map(|(k, v)| (k.clone(), v.as_bool().unwrap())).collect()));
    assert_eq!(got, want, "{}", c["name"]);
  }
}

#[test]
fn every_cycle_vector_steps_to_the_same_leg() {
  let all = file();
  let cases = all["cycle"].as_array().unwrap();
  assert!(cases.len() >= 9);
  for c in cases {
    only(c, &["name", "targets", "linked", "skip", "live", "want"]);
    let t = Targets::from_value(c.get("targets"));
    let (linked, skip, live) = (ids(c.get("linked")), ids(c.get("skip")), ids(c.get("live")));
    let got = t.next_leg(&refs(&linked), &refs(&skip), &refs(&live));
    assert_eq!(got.as_deref(), c["want"].as_str(), "{}", c["name"]);
  }
}

#[test]
fn the_vendored_send_targets_vectors_are_the_ones_synced() {
  let sum = ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes());
  let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
  assert_eq!(hex, include_str!("../send-targets.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
}

const TK: [&str; 2] = ["twitch", "kick"];
const TKY: [&str; 3] = ["twitch", "kick", "youtube"];

fn from(v: Value) -> Targets {
  Targets::from_value(Some(&v))
}

#[test]
fn nothing_said_means_one_leg() {
  assert_eq!(Targets::default().resolve(&TKY, &[], &[], None), ["twitch"]);
  assert_eq!(from(json!({"kick": true})).resolve(&TKY, &[], &[], None), ["kick"]);
  assert_eq!(from(json!({"kick": false})).resolve(&TKY, &[], &[], None), ["twitch"]);
  // a key for a leg the tab doesn't have changes nothing; junk is untouched
  assert_eq!(from(json!({"youtube": true})).resolve(&TK, &[], &[], None), ["twitch"]);
  assert_eq!(from(json!("kick")), Targets::default());
  assert_eq!(from(json!({"kick": "no"})), Targets::default());
}

#[test]
fn an_untouched_tab_sends_to_the_live_leg_and_a_choice_ignores_live() {
  let r = |t: &Targets, live: &[&str]| t.resolve(&TKY, &[], live, None);
  let none = Targets::default();
  assert_eq!(r(&none, &["kick"]), ["kick"], "only kick is live");
  assert_eq!(r(&none, &["twitch", "kick"]), ["twitch"], "both live: the order decides");
  assert_eq!(r(&none, &[]), ["twitch"], "none live: the order");
  assert_eq!(none.resolve(&TKY, &["kick"], &["kick"], None), ["twitch"], "a live leg you can't send on is passed over");
  assert_eq!(r(&from(json!({"twitch": true})), &["kick"]), ["twitch"], "live never overrides a choice");
  // switching twitch on from an untouched tab keeps the live leg it was sending to
  let t = none.toggled(&TK, &[], &["kick"], "twitch", true).unwrap();
  assert_eq!(t.resolve(&TK, &[], &[], None), ["twitch", "kick"]);
  // the target key steps on from the live leg, not from twitch
  assert_eq!(none.next_leg(&TKY, &[], &["kick"]).as_deref(), Some("youtube"));
}

#[test]
fn toggling_writes_every_joined_leg_and_never_leaves_nowhere() {
  let t = Targets::default().toggled(&TKY, &[], &[], "kick", true).unwrap();
  assert_eq!(t.resolve(&TKY, &[], &[], None), ["twitch", "kick"]);
  let mut o = Map::new();
  t.write(&mut o);
  assert_eq!(o["sendTargets"], json!({"twitch": true, "kick": true, "youtube": false}));
  let t = t.toggled(&TKY, &[], &[], "twitch", false).unwrap();
  assert_eq!(t.resolve(&TKY, &[], &[], None), ["kick"]);
  assert!(t.toggled(&TKY, &[], &[], "kick", false).is_none(), "the last one stays on");
  assert!(t.toggled(&TK, &[], &[], "youtube", true).is_none(), "a leg the tab doesn't have");
  assert_eq!(t.toggled(&TKY, &[], &[], "youtube", true).unwrap().resolve(&TKY, &[], &[], None), ["kick", "youtube"]);
}

#[test]
fn the_target_key_steps_one_leg_at_a_time_and_wraps() {
  let linked = ["twitch", "kick", "youtube", "twitch:forsen"];
  let mut t = Targets::default();
  let mut seen = Vec::new();
  for _ in 0..5 {
    let next = t.next_leg(&linked, &[], &[]).unwrap();
    t = Targets::only(&linked, &next);
    seen.push(t.resolve(&linked, &[], &[], None));
  }
  assert_eq!(seen, [["kick"], ["youtube"], ["twitch:forsen"], ["twitch"], ["kick"]]);
  assert_eq!(Targets::default().next_leg(&["kick"], &[], &[]), None, "one leg has nothing to step to");
}

#[test]
fn written_back_in_the_exts_shape_keeping_other_keys() {
  let mut e = json!({"id": "a", "sendTargets": {"twitch": true, "future": 1}}).as_object().unwrap().clone();
  from(json!({"twitch": false, "kick": true, "twitch:forsen": true})).write(&mut e);
  assert_eq!(e["sendTargets"], json!({"twitch": false, "kick": true, "twitch:forsen": true, "future": 1}));
  let mut e = json!({"id": "a"}).as_object().unwrap().clone();
  Targets::default().write(&mut e);
  assert!(!e.contains_key("sendTargets"), "untouched writes nothing");
}

#[test]
fn a_reply_to_a_leg_you_cannot_send_on_steps_aside_for_one_you_can() {
  let none = Targets::default();
  assert_eq!(none.resolve(&TK, &["kick"], &[], Some("kick")), ["twitch"], "kick signed out: the default carries it");
  assert_eq!(none.resolve(&TK, &[], &[], Some("kick")), ["kick"], "kick linked: unchanged");
  assert_eq!(
    none.resolve(&TK, &["twitch", "kick"], &[], Some("kick")),
    ["kick"],
    "nothing else can: it stays and says how to link"
  );
  assert_eq!(from(json!({"twitch": true})).resolve(&TKY, &["kick"], &[], Some("kick")), ["twitch"]);
  assert_eq!(from(json!({"youtube": true})).resolve(&TKY, &["kick"], &[], Some("kick")), ["youtube"]);
}

#[test]
fn a_reply_in_a_platform_with_two_channels_goes_to_that_channel_alone() {
  let linked = ["twitch", "twitch:forsen", "kick"];
  let all = from(json!({"twitch": true, "twitch:forsen": true, "kick": true}));
  assert_eq!(all.resolve(&linked, &[], &[], None), ["twitch", "kick", "twitch:forsen"]);
  assert_eq!(all.resolve(&linked, &[], &[], Some("twitch:forsen")), ["twitch:forsen"]);
  assert_eq!(all.resolve(&linked, &[], &[], Some("twitch")), ["twitch"]);
  // kick has one channel: its reply still joins the legs chosen
  assert_eq!(all.resolve(&linked, &[], &[], Some("kick")), ["twitch", "kick", "twitch:forsen"]);
}

#[test]
fn a_platform_in_skip_is_every_leg_of_it_and_a_leg_id_is_that_leg() {
  let linked = ["twitch", "twitch:forsen", "kick"];
  assert_eq!(Targets::default().resolve(&linked, &["twitch"], &[], None), ["kick"]);
  let both = from(json!({"twitch": true, "twitch:forsen": true}));
  assert_eq!(both.resolve(&linked, &["twitch:forsen"], &[], None), ["twitch"]);
}
