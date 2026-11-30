// the case setting (caseInsensitiveEmotes): a word nothing matched exactly is read again, folded. the site's
// read and send cases run through the law vectors (law::tests); these are the app's own switch: the line
// that is drawn, the word in the box, the file, and the account
use super::draft::Draft;
use super::personal::Personal;
use super::resolve::{Sources, find_word};
use super::{Emote, Emotes, Provider, Set};
use crate::heatsync::senders::Senders;
use crate::model::catalog::Registry;
use crate::model::message::{Kind, Message, Platform};
use crate::model::settings::Settings;
use crate::model::sync::Acct;
use serde_json::json;

fn pic(id: &str) -> Emote {
  Emote { url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(), w: 28, h: 28, zero_width: false }
}

fn set(rows: &[(&str, &str)]) -> Set {
  rows.iter().map(|(n, id)| ((*n).into(), pic(id))).collect()
}

fn id(url: &str) -> String {
  url.rsplit('/').nth(1).unwrap_or("").to_owned()
}

// a twitch room "c" holding `room`, the globals holding `global`
fn world(room: &[(&str, &str)], global: &[(&str, &str)]) -> Emotes {
  let mut e = Emotes::default();
  e.set(Some("c"), Provider::SevenTv, set(room));
  e.set(None, Provider::SevenTv, set(global));
  e
}

// what a line's `word` draws as: the picture's id, or None for plain text
fn drawn(e: &Emotes, fold: bool, word: &str) -> Option<String> {
  let (mut senders, mut personal) = (Senders::default(), Personal::default());
  let mut src = Sources { emotes: e, senders: &mut senders, personal: &mut personal, inventory: true, fold };
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.body = word.into();
  find_word(&mut src, "c", &m, 0, word.len(), word).map(|f| id(&f.0))
}

// what the box makes of a typed `word`
fn typed(e: &Emotes, fold: bool, word: &str) -> Option<String> {
  let (senders, personal) = (Senders::default(), Personal::default());
  let d = Draft {
    emotes: e,
    senders: &senders,
    personal: &personal,
    me: None,
    inventory: true,
    leg: Some(Platform::Twitch),
    legs: vec![Platform::Twitch],
    chan: "c",
    now: 1,
    fold,
  };
  d.word(Some(&Registry::default()), word).map(|f| id(&f.0.0))
}

// both readings of a word, so a case holds on the line and in the box alike
fn both(e: &Emotes, fold: bool, word: &str) -> Option<String> {
  let (a, b) = (drawn(e, fold, word), typed(e, fold, word));
  assert_eq!(a, b, "{word}: the line and the box disagree");
  a
}

#[test]
fn off_a_word_matches_only_its_own_case_on_it_matches_any() {
  let e = world(&[("KEKW", "a")], &[]);
  assert_eq!(both(&e, false, "kekw"), None);
  assert_eq!(both(&e, true, "kekw").as_deref(), Some("a"));
  assert_eq!(both(&e, true, "KeKw").as_deref(), Some("a"));
}

#[test]
fn an_exact_match_wins_and_of_two_spellings_the_one_that_sorts_first_answers_a_third() {
  let e = world(&[("Kappa", "up"), ("kappa", "low")], &[]);
  assert_eq!(both(&e, true, "kappa").as_deref(), Some("low"));
  assert_eq!(both(&e, true, "Kappa").as_deref(), Some("up"));
  // a spelling neither has: the one that sorts first (capitals before small letters)
  assert_eq!(both(&e, true, "KAPPA").as_deref(), Some("up"));
  assert_eq!(both(&e, false, "KAPPA"), None);
}

#[test]
fn every_tier_is_tried_exact_before_any_tier_is_tried_folded() {
  let e = world(&[("Kekw", "room")], &[("KEKW", "global"), ("pog", "gpog")]);
  // "KEKW" is exactly a global: the room's folded Kekw is not asked while a tier holds it exact
  assert_eq!(both(&e, true, "KEKW").as_deref(), Some("global"));
  assert_eq!(both(&e, false, "KEKW").as_deref(), Some("global"));
  // nothing holds "kekw" exact: folded, the room's tier answers before the globals
  assert_eq!(both(&e, true, "kekw").as_deref(), Some("room"));
  assert_eq!(both(&e, true, "POG").as_deref(), Some("gpog"));
}

#[test]
fn names_outside_ascii_fold_too() {
  let e = world(&[("ÄÖ", "wide"), ("straße", "ss")], &[]);
  assert_eq!(both(&e, false, "äö"), None);
  assert_eq!(both(&e, true, "äö").as_deref(), Some("wide"));
  assert_eq!(both(&e, true, "ÄÖ").as_deref(), Some("wide"));
  assert_eq!(both(&e, true, "STRAßE").as_deref(), Some("ss"));
}

#[test]
fn the_overlay_reading_folds_after_the_literal_word_does() {
  let e = world(&[("Pog", "pog")], &[]);
  // `pog0` is not a name (exact or folded): the overlay reading `pog` folds to Pog
  assert_eq!(both(&e, true, "pog0").as_deref(), Some("pog"));
  assert_eq!(both(&e, false, "pog0"), None);
}

#[test]
fn the_switch_is_kept_across_a_restart() {
  let on = Settings { fold_emotes: true, ..Settings::default() };
  assert!(!Settings::default().fold_emotes, "off until it is turned on");
  assert_eq!(Settings::parse(&on.render()), on);
  assert!(Settings::parse(&on.render()).fold_emotes);
  on.save();
  assert!(Settings::load().fold_emotes);
  Settings::default().save();
  assert!(!Settings::load().fold_emotes);
}

#[test]
fn the_account_carries_it_both_ways_under_the_ext_key() {
  let mut s = Settings::default();
  let mut a = Acct::new(&s);
  let got = a.inbound(&vec![("caseInsensitiveEmotes", json!(true))], &mut s, 1_000_000);
  assert_eq!(got.len(), 1);
  assert!(s.fold_emotes);
  s.fold_emotes = false;
  assert!(a.outbound(&s, 1_000_000 + 10, true).is_none(), "held for the debounce");
  let out = a.outbound(&s, 1_000_000 + 600_000, true).expect("a flip is written");
  assert_eq!(out["caseInsensitiveEmotes"], json!(false));
}

// the index answers what `law::fold_best` answers, for every word, whatever the order the names were met in
#[test]
fn the_index_and_the_law_name_the_same_winner() {
  use super::fold::Fold;
  let names = ["Kappa", "kappa", "KAPPA", "ÄÖ", "äö", "Straße", "STRASSE", "x", "X", "İ", "i̇"];
  let idx = Fold::build(names.iter().map(|n| (*n, 0)));
  for w in ["kappa", "KaPpA", "äÖ", "ÄÖ", "strasse", "straße", "x", "I", "i", "İ", "nope", ""] {
    let want = crate::law::fold_best(w, names.iter().map(|n| (*n, *n)));
    let got = idx.get(&w.to_lowercase()).first().map(|e| &*e.0);
    assert_eq!(got, want, "{w}");
  }
}

// 5,000 emotes in the room and 5,000 in the globals, 2,000 words of plain chat, the setting on. a walk of the
// names per word is 20 million comparisons (seconds); the index is a lookup per set. the budget is 1 s for
// the whole 2,000 words in this unoptimised test build. the indexed path takes a few ms; the walk took 8.4 s. the
// line is 1 s, not 100 ms, because tests run niced beside a CI runner and a loaded box can stall for seconds: a
// tight wall-clock line would fail one day for no reason, and this one still fails the walk by a wide margin
#[test]
fn a_plain_word_costs_a_lookup_not_a_walk_of_the_emotes() {
  let many =
    |p: &str| -> Vec<(String, String)> { (0..5000).map(|i| (format!("{p}Emote{i}"), format!("{p}{i}"))).collect() };
  let (room, global) = (many("r"), many("g"));
  let r: Vec<(&str, &str)> = room.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
  let g: Vec<(&str, &str)> = global.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
  let e = world(&r, &g);
  let (mut senders, mut personal) = (Senders::default(), Personal::default());
  let mut src = Sources { emotes: &e, senders: &mut senders, personal: &mut personal, inventory: true, fold: true };
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  let words: Vec<String> = (0..2000).map(|i| format!("plainword{i}")).collect();
  // the first word builds the indexes: not part of the budget
  find_word(&mut src, "c", &m, 0, 1, "warm");
  let t = std::time::Instant::now();
  for w in &words {
    assert!(find_word(&mut src, "c", &m, 0, w.len(), w).is_none());
  }
  let spent = t.elapsed();
  assert!(spent < std::time::Duration::from_secs(1), "{spent:?} for 2000 plain words");
  // and a folded hit in the same big sets still answers
  assert!(find_word(&mut src, "c", &m, 0, 10, "REMOTE4999").is_some());
}

// a set that changes is seen by the very next word: the index is rebuilt, never served stale
#[test]
fn a_change_to_a_set_is_seen_by_the_next_line() {
  let mut e = world(&[("Kekw", "a")], &[("Pog", "p")]);
  assert_eq!(both(&e, true, "kekw").as_deref(), Some("a"));
  assert_eq!(both(&e, true, "pog").as_deref(), Some("p"));
  // renamed in the room: the old spelling no longer answers, the new one does
  e.set(Some("c"), Provider::SevenTv, set(&[("KEKW", "a")]));
  assert_eq!(both(&e, true, "kekw").as_deref(), Some("a"));
  assert_eq!(both(&e, false, "Kekw"), None);
  // added to the globals
  e.set(None, Provider::SevenTv, set(&[("Pog", "p"), ("Sadge", "s")]));
  assert_eq!(both(&e, true, "SADGE").as_deref(), Some("s"));
  // removed from the room
  e.set(Some("c"), Provider::SevenTv, set(&[]));
  assert_eq!(both(&e, true, "kekw"), None);
  // the setting going off drops what was built; turning it on builds again from what is there now
  e.drop_fold();
  assert_eq!(both(&e, true, "pog").as_deref(), Some("p"));
}

#[test]
fn a_chatters_own_sets_are_indexed_too_and_follow_their_changes() {
  use super::personal::Ev;
  let mut p = Personal::default();
  p.set_on(true);
  p.apply(Ev::Grant { users: vec![7], set: "S".into() });
  p.apply(Ev::Set("S".into(), set(&[("Monka", "m")])));
  assert!(p.peek_as(7, "MONKA", true).is_some() && p.peek_as(7, "MONKA", false).is_none());
  p.apply(Ev::Set("S".into(), set(&[("Other", "o")])));
  assert!(p.peek_as(7, "MONKA", true).is_none(), "the old name is gone from the index too");
  assert!(p.peek_as(8, "other", true).is_none(), "someone else's line never reads it");
  assert!(p.peek_as(7, "OTHER", true).is_some());
  p.drop_fold();
  assert!(p.peek_as(7, "OTHER", true).is_some());
}

#[test]
fn a_senders_inventory_is_indexed_and_follows_a_refetch() {
  use crate::heatsync::senders::parse_set;
  let row = |n: &str| json!([{"custom_name": n, "url": "https://cdn.7tv.app/emote/x/1x.webp", "width": 32, "height": 32, "added_at": "2026-10-30T22:26:51.099Z"}]);
  let mut s = Senders::default();
  s.lookup(5, "x", 0);
  s.put(5, parse_set(&row("Wave")));
  let now = crate::util::time::now_ms();
  assert!(s.peek_as(5, "WAVE", now, true).is_some() && s.peek_as(5, "WAVE", now, false).is_none());
  s.put(5, parse_set(&row("Hello")));
  assert!(s.peek_as(5, "HELLO", now, true).is_some(), "the next line sees the new name");
}
