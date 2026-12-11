// the shared /m/ link vectors for extra channels (shared/tab-legs.vectors.json, vendored): what a link with extras
// opens (`layouts`) and what a build that only knows t, k and y makes of the same link (`old`)
use serde_json::{Value, json};

use super::*;

const FILE: &str = include_str!("../tab-legs.vectors.json");

fn file() -> Value {
  serde_json::from_str(FILE).unwrap()
}

fn only(c: &Value, known: &[&str]) {
  for k in c.as_object().unwrap().keys() {
    assert!(known.contains(&k.as_str()), "{}: a field this runner does not know: {k}", c["name"]);
  }
}

// a tab as the vectors write it: only what it has, `more` as `{platform: value}` items
fn written(t: &Tab) -> Value {
  let mut o = serde_json::Map::new();
  for (k, v) in [("twitch", &t.twitch), ("kick", &t.kick), ("youtube", &t.youtube)] {
    if !v.is_empty() {
      o.insert(k.into(), json!(v));
    }
  }
  if !t.more.is_empty() {
    o.insert("more".into(), Value::Array(t.more.iter().map(|(p, v)| json!({ p.name(): v })).collect()));
  }
  Value::Object(o)
}

// the parser before extras existed: the first three segments, the codes t, k and y only (what an older build runs)
fn old_parse(layout: &str) -> Vec<Value> {
  let mut out: Vec<Value> = Vec::new();
  for tab_str in layout.split('+').take(MAX_TABS) {
    let mut tab = Tab::default();
    for seg in tab_str.split(',').take(3) {
      let Some(i) = seg.find(':').filter(|&i| i >= 1) else { continue };
      let code = seg[..i].trim().to_lowercase();
      let exact = seg[i + 1..].trim();
      let exact = exact.strip_prefix('@').unwrap_or(exact);
      let low = exact.to_lowercase();
      match code.as_str() {
        "t" if name_ok(&low) => tab.twitch = low,
        "k" if name_ok(&low) => tab.kick = low,
        "y" if is_channel_id(exact) => tab.youtube = exact.to_owned(),
        "y" if handle_ok(&low) => tab.youtube = low,
        _ => {}
      }
    }
    let w = written(&tab);
    if tab != Tab::default() && !out.contains(&w) {
      out.push(w);
    }
  }
  out
}

#[test]
fn every_layout_vector_opens_the_same_tabs() {
  let cases = file()["layouts"].as_array().unwrap().clone();
  assert!(cases.len() >= 8);
  for c in &cases {
    only(c, &["name", "layout", "want"]);
    let got: Vec<Value> = parse(c["layout"].as_str().unwrap()).iter().map(written).collect();
    assert_eq!(Value::Array(got), c["want"], "{}", c["name"]);
  }
}

#[test]
fn every_old_vector_still_opens_the_primaries_in_an_older_build() {
  let cases = file()["old"].as_array().unwrap().clone();
  assert!(cases.len() >= 4);
  for c in &cases {
    only(c, &["name", "layout", "old"]);
    assert_eq!(Value::Array(old_parse(c["layout"].as_str().unwrap())), c["old"], "{}", c["name"]);
  }
}

#[test]
fn a_link_we_build_for_a_tab_with_extras_reads_back_the_same() {
  let spec = Spec::parse("a b", "k1 k2", "@yone @ytwo").unwrap();
  let l = build(std::slice::from_ref(&spec));
  assert_eq!(l, "t:a,k:k1,y:yone,t2:b,k2:k2,y2:ytwo");
  assert_eq!(to_specs(&parse(&l)), (vec![spec], 0));
  // an older build opens the three primaries of it
  assert_eq!(old_parse(&l), [json!({"twitch": "a", "kick": "k1", "youtube": "yone"})]);
}

#[test]
fn a_link_opens_extras_here_and_counts_what_it_cannot_hold() {
  let (specs, skipped) = to_specs(&parse("t:a,t2:b,t3:thisnameiswaytoolongforourformtoopen1"));
  assert_eq!(specs.len(), 1);
  assert_eq!(specs[0].more.len(), 1);
  assert_eq!(skipped, 0, "a name the link grammar refuses never reaches us");
  let (specs, skipped) = to_specs(&parse("t:a,y2:ab"));
  assert_eq!((specs[0].more.len(), skipped), (0, 1), "a youtube handle our form refuses is counted");
}

#[test]
fn fresh_keeps_only_the_channels_not_already_open() {
  let have = [Spec::parse("a", "", "").unwrap()];
  // the primary is open: the first extra of its platform becomes the tab's own
  assert_eq!(fresh(&Spec::parse("a b c", "", "").unwrap(), &have), Some(Spec::parse("b c", "", "").unwrap()));
  assert_eq!(fresh(&Spec::parse("a", "k", "").unwrap(), &have), Some(Spec::parse("", "k", "").unwrap()));
  assert_eq!(fresh(&Spec::parse("a a2", "", "").unwrap(), &[Spec::parse("a a2", "", "").unwrap()]), None);
}
