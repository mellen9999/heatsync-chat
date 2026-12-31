//! a badge is drawn from the art made for the size it is drawn at: shrunk from the 2x or 4x file, never the
//! 18px file stretched (a text zoom or a hidpi screen made it a soft smear). pinned per provider and scale, and
//! measured on a hard-edged badge, before (18px art stretched) against after

use super::layout::layout_row;
use super::*;
use crate::badges::{Badge, Source, UserBadges, key};
use crate::cosmetics::{Cosmetic, id::PaintId};
use crate::images::decode;
use crate::ui::res::Res;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };

fn chatter() -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.user_id = "42".into();
  m.nick = "bob".into();
  m.login = "bob".into();
  m.body = "hi".into();
  m.badges = [("moderator".into(), "1".into())].into();
  m
}

// a screen at `scale` where the room's moderator badge is the 18px twitch file; what the row asks the loader for
fn asked(res: &mut Res, m: &Message) -> Vec<(Box<str>, u32)> {
  let l = layout_row(res, "c", m, 0, 600, NO_OPTS);
  for b in &l.boxes {
    res.images.want(b.img);
  }
  res.images.take_wanted().into_iter().map(|(_, url, target)| (url, target & 0x7fff)).collect()
}

fn with_art(scale: f32) -> Res {
  let mut res = Res::new(scale);
  let art = |u: &str| Badge { url: u.into(), bg: None };
  res.badges.set_twitch(
    Some("c"),
    [(key("moderator", "1"), art("https://static-cdn.jtvnw.net/badges/v1/6ae7ce40-99e6/1"))].into(),
  );
  res.badges.set_users(
    Source::Ffz,
    UserBadges { list: vec![art("https://cdn.frankerfacez.com/badge/2/1")], users: [(42, vec![0])].into() },
  );
  res.badges.set_users(
    Source::Chatterino,
    UserBadges { list: vec![art("https://fourtf.com/chatterino/badges/topd.png")], users: [(42, vec![0])].into() },
  );
  let sevent = Cosmetic { badge: Some(art("https://cdn.7tv.app/badge/B/2x.webp")), ..Default::default() };
  res.cosmetics.seed(PaintId::Twitch(42), sevent);
  res
}

#[test]
fn every_badge_source_asks_for_the_file_made_for_its_drawn_size() {
  // (scale, device px the badge is drawn at, the file each source is asked for)
  // (scale, device px the badge is drawn at, the file asked for in the order a row wears them: twitch's own,
  // chatterino, ffz, then 7tv last before the name)
  let big = ["/3", "topd3x.png", "/4", "/3x.webp"];
  let rows: [(f32, u32, [&str; 4]); 6] = [
    (1.0, 18, ["/1", "topd.png", "/1", "/1x.webp"]),
    (1.1, 20, big),
    (1.25, 23, big),
    (1.5, 27, big),
    (2.0, 36, ["/2", "topd2x.png", "/2", "/2x.webp"]),
    (3.0, 54, big),
  ];
  for (scale, px, files) in rows {
    let mut res = with_art(scale);
    let got = asked(&mut res, &chatter());
    assert_eq!(got.len(), 4, "scale {scale}: {got:?}");
    for ((url, target), want) in got.iter().zip(files) {
      assert_eq!(*target, px, "{url} at scale {scale} is decoded to the drawn height");
      assert!(url.ends_with(want), "scale {scale}: {url} should end {want}");
    }
  }
}

#[test]
fn a_failed_big_file_falls_back_to_the_one_the_badge_came_with() {
  let mut res = with_art(1.25);
  let m = chatter();
  let first = asked(&mut res, &m);
  assert!(first[0].0.ends_with("/3"), "{first:?}");
  let big = layout_row(&mut res, "c", &m, 0, 600, NO_OPTS).boxes[0].img;
  assert!(res.images.loaded(big, 23, Err("404".into())), "a failure lays out again");
  let again = layout_row(&mut res, "c", &m, 0, 600, NO_OPTS);
  res.images.want(again.boxes[0].img);
  let (_, url, _) = res.images.take_wanted().remove(0);
  assert!(url.ends_with("/1"), "{url}");
}

// the heatsync sub badge, the flair and a youtube member's art: the same rule, one file per drawn size
#[test]
fn the_sub_badge_the_flair_and_member_art_follow_the_drawn_size() {
  use crate::model::message::Kind as K;
  let since = crate::util::time::now_ms() - 12 * 30 * 86_400_000 - 60_000;
  for (scale, file) in [(1.0f32, "-18.png"), (1.25, "-72.png"), (2.0, "-36.png")] {
    let mut res = Res::new(scale);
    res.cosmetics.seed(PaintId::Twitch(42), Cosmetic { plus: Some(since), ..Default::default() });
    let mut m = chatter();
    m.badges = Box::new([]);
    let got = asked(&mut res, &m);
    assert!(got.iter().any(|(u, _)| u.ends_with(file)), "scale {scale}: {got:?}");
  }
  let mut res = Res::new(1.25);
  let mut yt = Message::system(1, Platform::Youtube, "x");
  yt.kind = K::Chat;
  yt.nick = "bob".into();
  yt.body = "hi".into();
  yt.badges = [("member".into(), "https://yt3.ggpht.com/abc=s16-c-k".into())].into();
  let got = asked(&mut res, &yt);
  assert_eq!(got.len(), 1, "{got:?}");
  assert!(got[0].0.ends_with("=s46-c-k"), "{}", got[0].0);
}

// the badge keeps its box: the same logical square before the art lands, whichever file it will come from
#[test]
fn the_box_is_the_badge_square_whichever_file_it_comes_from() {
  for scale in [1.0f32, 1.25, 2.0] {
    let mut res = with_art(scale);
    let l = layout_row(&mut res, "c", &chatter(), 0, 600, NO_OPTS);
    let px = res.images.px(crate::ui::res::BADGE_PX);
    assert_eq!(l.boxes.len(), 4);
    for b in &l.boxes {
      assert_eq!(res.images.width(b.img, (18, 18)), px, "scale {scale}");
    }
  }
}

// a hard-edged badge made at `n` px: a box with a hole, edges off the pixel grid, alpha = how much of the pixel it covers
fn cover(n: u32) -> Vec<u8> {
  let n = n as f64;
  let span = |i: u32, a: f64, b: f64| ((i as f64 + 1.0).min(b * n) - (i as f64).max(a * n)).clamp(0.0, 1.0);
  let mut out = Vec::new();
  for y in 0..n as u32 {
    for x in 0..n as u32 {
      let outer = span(x, 0.17, 0.83) * span(y, 0.17, 0.83);
      let hole = span(x, 0.41, 0.59) * span(y, 0.41, 0.59);
      let a = ((outer - hole) * 255.0).round() as u8;
      out.extend([255, 255, 255, a]);
    }
  }
  out
}

fn png(n: u32) -> Vec<u8> {
  let mut out = Vec::new();
  let mut e = png::Encoder::new(&mut out, n, n);
  e.set_color(png::ColorType::Rgba);
  e.set_depth(png::BitDepth::Eight);
  e.write_header().unwrap().write_image_data(&cover(n)).unwrap();
  out
}

// (mean distance from the badge drawn exactly at that size, pixels half-covered along the middle row)
fn score(art: u32, drawn: u32) -> (f64, usize) {
  let got = &decode::decode(&png(art), drawn).unwrap().frames[0].rgba;
  let want = cover(drawn);
  let err = got.chunks(4).zip(want.chunks(4)).map(|(a, b)| (a[3] as f64 - b[3] as f64).abs()).sum::<f64>()
    / (drawn * drawn) as f64;
  let row = (drawn / 2 * drawn * 4) as usize;
  let soft = (0..drawn as usize).filter(|&x| (24..232).contains(&got[row + x * 4 + 3])).count();
  (err, soft)
}

#[test]
fn shrunk_art_is_sharper_than_the_18px_stretched() {
  for drawn in [20, 23, 27, 30, 45] {
    let (stretched, soft_before) = score(18, drawn);
    // the file the loader now picks for this size
    let art = [18, 36, 72][crate::images::url::badge_size(&[18, 36, 72], drawn)];
    let (shrunk, soft_after) = score(art, drawn);
    eprintln!(
      "drawn {drawn}: 18px stretched err {stretched:.2} soft {soft_before}; {art}px shrunk err {shrunk:.2} soft {soft_after}"
    );
    assert!(shrunk * 2.0 < stretched, "{drawn}: {shrunk} vs {stretched}");
    assert!(soft_after <= soft_before, "{drawn}: {soft_after} soft vs {soft_before}");
  }
  // 18 drawn at 18 is the file itself
  assert_eq!(score(18, 18).0, 0.0);
}

// whatever a line's badge data is (missing, half-formed, its art not loaded yet), the badge area draws a word, a
// picture or nothing: never empty brackets, a bare chip, or a hole the width of a word
#[test]
fn a_row_with_missing_or_loading_badge_data_draws_no_empty_brackets_or_chip() {
  use crate::model::message::Kind as K;
  let odd: [&[(&str, &str)]; 8] = [
    &[("", "")],
    &[("subscriber", "")],
    &[("subscriber", "0")],
    &[("subscriber", "x"), ("subscriber", "-3")],
    &[("badge", "1"), ("first-msg", "1")],
    &[("member", ""), ("verified", ""), ("moderator", "")],
    &[("enchantedbigboiboxers", "1")],
    &[("subscriber", "3"), ("subscriber", "3"), ("vip", "1")],
  ];
  for platform in [Platform::Kick, Platform::Twitch, Platform::Youtube] {
    for badges in odd {
      let mut res = Res::new(1.0);
      let mut m = Message::system(1, platform, "x");
      m.kind = K::Chat;
      m.user_id = "42".into();
      m.nick = "bob".into();
      m.login = "bob".into();
      m.body = "hi".into();
      m.badges = badges.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
      let l = layout_row(&mut res, "c", &m, 0, 600, NO_OPTS);
      let head = &l.text[..l.nick.start.min(l.text.len())];
      for bad in ["()", "( )", "[]", "[ ]", "{}"] {
        assert!(!head.contains(bad), "{platform:?} {badges:?}: {head:?}");
      }
      // a chip is ` word `: no run of spaces wider than one chip's own pair, so no chip with nothing in it
      assert!(!head.contains("   "), "{platform:?} {badges:?}: {head:?}");
    }
  }
}

// every badge leaves the same gap: the heatsync sub badge sits as far from the badge before it and from the
// next mark as twitch's, ffz's and chatterino's sit from each other. measured as the layout's x positions
// (ext: 2px between badges)
#[test]
fn the_sub_badge_leaves_the_same_gap_as_the_other_badges() {
  use parley::PositionedLayoutItem as P;
  let since = crate::util::time::now_ms() - 5 * 30 * 86_400_000 - 60_000;
  for scale in [1.0f32, 2.0] {
    let mut res = with_art(scale);
    res.cosmetics.seed(
      PaintId::Twitch(42),
      Cosmetic {
        plus: Some(since),
        badge: Some(Badge { url: "https://cdn.7tv.app/badge/B/2x.webp".into(), bg: None }),
        ..Default::default()
      },
    );
    let l = layout_row(&mut res, "c", &chatter(), 0, 600, NO_OPTS);
    // the badge pictures left to right as (left, right); the gap boxes (id MAX) are the spacing between them
    let mut at: Vec<(f32, f32)> = Vec::new();
    for line in l.layout.lines() {
      for it in line.items() {
        if let P::InlineBox(b) = it
          && l.boxes.get(b.id as usize).is_some()
        {
          at.push((b.x, b.x + b.width));
        }
      }
    }
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    // twitch, chatterino, ffz, the sub badge (7tv's art, when set, is the badge slot too)
    assert!(at.len() >= 4, "scale {scale}: {at:?}");
    let gaps: Vec<f32> = at.windows(2).map(|w| w[1].0 - w[0].1).collect();
    let want = res.images.px(2) as f32;
    for (i, g) in gaps.iter().enumerate() {
      assert!((g - want).abs() < 0.5, "scale {scale}: gap {i} is {g}px, the others {want}px: {at:?}");
    }
  }
}

// a filled row (the olive went-live / switched-to line, the first-message purple one) spaces its logo, badge and name as a
// chat line does: logo, 2px, badge, 2px, name (no badge: logo, 2px, name), and the name's black plate opens over that last
// 2px, so it is black and not a strip of the fill. the plate used to add 4px of its own: 6px from the badge to the name
#[test]
fn a_filled_row_spaces_logo_badge_and_name_as_a_chat_line_does() {
  use crate::model::message::flag;
  use parley::PositionedLayoutItem as P;
  // (logo right -> first thing, badge right -> name, the plate's left edge past the item before the name)
  let spacing = |res: &mut Res, m: &Message| {
    let opts = Opts { ts: false, tags: true, find: None, yt: ("", "") };
    let l = layout_row(res, "c", m, 0, 600, opts);
    let mut at: Vec<(f32, f32)> = Vec::new();
    for line in l.layout.lines() {
      for it in line.items() {
        if let P::InlineBox(b) = it
          && l.boxes.get(b.id as usize).is_some()
        {
          at.push((b.x, b.x + b.width));
        }
      }
    }
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (name_x, ..) = super::draw::range_rect(&l.layout, &l.nick).expect("the name is drawn");
    let first = at.get(1).map_or(name_x, |b| b.0);
    let last = at.last().expect("a logo is drawn").1;
    (first - at[0].1, name_x - last, name_x - l.lead as f32 - last)
  };
  for scale in [1.0f32, 2.0] {
    for badged in [true, false] {
      let mut res = if badged { with_art(scale) } else { Res::new(scale) };
      res.look.tags = true;
      res.look.third_badges = true;
      res.look.first_row = true;
      let two = res.images.px(2) as f32;
      let mut plain = chatter();
      plain.badges = Box::new([]);
      let mut filled = plain.clone();
      filled.flags |= flag::FIRST;
      let mut event = plain.clone();
      event.kind = Kind::Event;
      event.extra().opens = true;
      let mut switched = event.clone();
      switched.extra().opens = false;
      let want = spacing(&mut res, &plain);
      assert!((want.0 - two).abs() < 0.5, "scale {scale}: a chat line leaves 2px after the logo: {want:?}");
      assert!((want.1 - two).abs() < 0.5, "scale {scale}: and 2px before the name: {want:?}");
      for (name, m) in [("filled chat row", &filled), ("went live", &event), ("switched to", &switched)] {
        let got = spacing(&mut res, m);
        let tag = format!("scale {scale} badged {badged}: {name}");
        assert!(
          (got.0 - want.0).abs() < 0.5,
          "{tag}: {}px from the logo to the first thing, a chat row {}px",
          got.0,
          want.0
        );
        assert!((got.1 - want.1).abs() < 0.5, "{tag}: {}px before the name, a chat row {}px", got.1, want.1);
        assert!(got.2.abs() < 0.5, "{tag}: the plate starts {}px after the item before the name, so fill shows", got.2);
      }
    }
  }
}
