//! twitch cheer words drawn as art: only on a line twitch tagged with bits, only when the room's art is here,
//! the amount after the picture, at most twenty to a line
use super::layout::layout_row;
use super::*;
use crate::model::cheermotes::Art;
use serde_json::json;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };

fn tier(p: &str, min: u32) -> serde_json::Value {
  let u = |kind: &str, ext: &str, r: u8| {
    format!("https://d3aqoihi2n8ty8.cloudfront.net/actions/{p}/dark/{kind}/{min}/{r}.{ext}")
  };
  json!({
    "min": min,
    "animated": {"1": u("animated", "gif", 1), "2": u("animated", "gif", 2), "4": u("animated", "gif", 4)},
    "still": {"1": u("static", "png", 1), "2": u("static", "png", 2), "4": u("static", "png", 4)},
  })
}

fn res() -> Res {
  let mut res = Res::new(1.0);
  let art = Art::parse(&json!({"prefixes": {"cheer": [tier("cheer", 1), tier("cheer", 100)]}}));
  res.cheers.got("room", art, 0);
  res
}

fn line(platform: Platform, bits: u32, body: &str) -> Message {
  let mut m = Message::system(1, platform, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = body.into();
  if bits > 0 {
    m.extra().bits = bits;
  }
  m
}

fn drawn(res: &mut Res, m: &Message) -> (usize, String) {
  let laid = layout_row(res, "room", m, 0, 600, NO_OPTS);
  (laid.boxes.len(), laid.text.to_string())
}

#[test]
fn a_cheer_word_is_its_art_and_its_amount_and_the_rest_stays_text() {
  let mut res = res();
  let (n, text) = drawn(&mut res, &line(Platform::Twitch, 100, "Cheer100 gg"));
  assert_eq!(n, 1);
  assert!(text.ends_with("100 gg") && !text.contains("Cheer"), "{text}");
  // the tier follows the amount, the word's case never matters
  let (n, text) = drawn(&mut res, &line(Platform::Twitch, 150, "cHEER5 CHEER150"));
  assert_eq!(n, 2);
  assert!(text.ends_with("5 150"), "{text}");
}

#[test]
fn a_plain_line_a_stranger_a_half_word_or_another_platform_stays_text() {
  let mut res = res();
  for (p, bits, body) in [
    (Platform::Twitch, 0, "Cheer100"),
    (Platform::Twitch, 100, "Nope100 Cheer xCheer100 Cheer100x"),
    (Platform::Kick, 100, "Cheer100"),
    (Platform::Youtube, 100, "Cheer100"),
  ] {
    let (n, text) = drawn(&mut res, &line(p, bits, body));
    assert_eq!(n, 0, "{body}");
    assert!(text.contains(body), "{text}");
  }
  // a room with no art yet is text
  let mut none = Res::new(1.0);
  assert_eq!(drawn(&mut none, &line(Platform::Twitch, 100, "Cheer100")).0, 0);
}

#[test]
fn at_most_twenty_pictures_a_line_the_rest_stay_text() {
  let mut res = res();
  let body = vec!["cheer1"; 25].join(" ");
  let (n, text) = drawn(&mut res, &line(Platform::Twitch, 25, &body));
  assert_eq!(n, 20);
  assert_eq!(text.matches("cheer1").count(), 5, "{text}");
}
