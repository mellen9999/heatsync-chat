// the shared vectors for a tab's channels (shared/tab-legs.vectors.json, vendored): legs, clean, link, code, value
use super::*;
use serde_json::{Value, json};

const FILE: &str = include_str!("../tab-legs.vectors.json");

fn file() -> Value {
  serde_json::from_str(FILE).unwrap()
}

fn only(c: &Value, known: &[&str]) {
  for k in c.as_object().unwrap().keys() {
    assert!(known.contains(&k.as_str()), "{}: a field this runner does not know: {k}", c["name"]);
  }
}

fn plat(s: &str) -> Platform {
  Platform::from_name(s).unwrap_or_else(|| panic!("a platform this runner does not know: {s}"))
}

#[test]
fn the_caps_are_the_ones_written_down() {
  assert_eq!((MAX_LEGS, MAX_YOUTUBE_LEGS), (6, 2));
  let f = file();
  for k in f.as_object().unwrap().keys() {
    assert!(["about", "legs", "clean", "link", "code", "value", "layouts", "old"].contains(&k.as_str()), "{k}");
  }
}

#[test]
fn every_legs_vector_keeps_the_same_legs() {
  let f = file();
  let cases = f["legs"].as_array().unwrap();
  assert!(cases.len() >= 15);
  for c in cases {
    only(c, &["name", "entry", "want"]);
    let got: Vec<String> = legs_of(&c["entry"]).into_iter().map(|l| l.key).collect();
    let want: Vec<String> = c["want"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    assert_eq!(got, want, "{}", c["name"]);
  }
}

#[test]
fn every_clean_vector_writes_the_same_more_and_it_is_a_fixed_point() {
  let f = file();
  for c in f["clean"].as_array().unwrap() {
    only(c, &["name", "entry", "want"]);
    let got = clean_more(&c["entry"]);
    assert_eq!(Value::Array(got.clone()), c["want"], "{}", c["name"]);
    let mut again = c["entry"].clone();
    again["more"] = Value::Array(got);
    assert_eq!(Value::Array(clean_more(&again)), c["want"], "{}: cleaning twice", c["name"]);
  }
}

#[test]
fn every_link_vector_writes_the_same_segments() {
  let f = file();
  for c in f["link"].as_array().unwrap() {
    only(c, &["name", "entry", "segs"]);
    assert_eq!(json!(extra_link_segments(&c["entry"])), c["segs"], "{}", c["name"]);
  }
}

#[test]
fn every_code_and_value_vector_reads_the_same() {
  let f = file();
  for c in f["code"].as_array().unwrap() {
    only(c, &["code", "want"]);
    let got = extra_code_platform(c["code"].as_str().unwrap()).map(Platform::name);
    assert_eq!(got, c["want"].as_str(), "{}", c["code"]);
  }
  for c in f["value"].as_array().unwrap() {
    only(c, &["platform", "raw", "want"]);
    let got = link_value(plat(c["platform"].as_str().unwrap()), c["raw"].as_str().unwrap());
    assert_eq!(got, c["want"].as_str().unwrap(), "{} {}", c["platform"], c["raw"]);
  }
}

#[test]
fn junk_never_panics() {
  for j in [json!(null), json!(0), json!("x"), json!([]), json!({"more": 7}), json!({"twitch": 7, "more": [null]})] {
    let _ = (legs_of(&j), clean_more(&j), extra_link_segments(&j));
  }
}

#[test]
fn the_vendored_tab_legs_vectors_are_the_ones_synced() {
  let sum = ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes());
  let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
  assert_eq!(hex, include_str!("../tab-legs.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
}
