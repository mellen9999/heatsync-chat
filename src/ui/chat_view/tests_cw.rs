//! an emote the viewer's content switches hide is drawn as a stub: a dashed square in its category's colour with the
//! category word inside, as roomy as the emote and never narrower than the word. its picture is never asked for, and
//! hovering it names the emote and nothing more. a word held while heatsync's flags load stays a plain word

use super::layout::layout_row;
use super::*;
use crate::emotes::{Emote, Provider};
use crate::heatsync::content::{Cat, set_shown};
use crate::ui::canvas::Canvas;
use crate::ui::res::Res;
use crate::ui::tip::Tip;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };
const LEWD: &str = "https://cdn.7tv.app/emote/lewd/1x.webp";

fn room(cw: u8, w: u16) -> Res {
  let mut res = Res::new(1.0);
  res.emotes.set(
    Some("c"),
    Provider::SevenTv,
    [("Lewd".into(), Emote { url: LEWD.into(), w, h: 28, zero_width: false, season: None, cw })].into(),
  );
  res
}

fn said(body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = body.into();
  m
}

fn slot_widths(lay: &Laid) -> Vec<f32> {
  lay
    .layout
    .lines()
    .flat_map(|l| l.items().collect::<Vec<_>>())
    .filter_map(|it| match it {
      parley::PositionedLayoutItem::InlineBox(b) => Some(b.width),
      _ => None,
    })
    .collect()
}

#[test]
fn a_hidden_emote_is_a_stub_in_its_categorys_colour_and_never_asks_for_its_picture() {
  set_shown([]);
  let mut res = room(Cat::Sexual.bit(), 112);
  let lay = layout_row(&mut res, "c", &said("hi Lewd"), 0, 400, NO_OPTS);
  assert_eq!(lay.boxes.len(), 1);
  assert_eq!(lay.boxes[0].stub, Some(("sexual", crate::ui::theme::magenta())));
  assert!(!lay.boxes[0].blocked);
  assert!(res.images.take_wanted().is_empty(), "the picture is never fetched");
  let word = res.text.label_width("sexual") as f32;
  let w = slot_widths(&lay);
  assert!(w[0] >= 112.0, "at least the emote's own width: {w:?}");
  let mut narrow = room(Cat::Sexual.bit(), 8);
  let lay = layout_row(&mut narrow, "c", &said("Lewd"), 0, 400, NO_OPTS);
  assert!(slot_widths(&lay)[0] >= word + 12.0, "a narrow emote's box grows to hold the word whole");
  // every category's colour: gore red, drugs green, hate white, weapons and the rest cyan
  for (cat, ink) in [
    (Cat::Violence, crate::ui::theme::red()),
    (Cat::Drugs, crate::ui::theme::green()),
    (Cat::Hate, crate::ui::theme::fg()),
    (Cat::Weapons, crate::ui::theme::cyan()),
  ] {
    let mut r = room(cat.bit(), 28);
    let lay = layout_row(&mut r, "c", &said("Lewd"), 0, 400, NO_OPTS);
    assert_eq!(lay.boxes[0].stub, Some((cat.word(), ink)));
  }
}

#[test]
fn a_shown_emote_is_a_picture_and_one_waiting_for_flags_is_a_plain_word() {
  set_shown([(Cat::Sexual, true)]);
  let mut res = room(Cat::Sexual.bit(), 28);
  let lay = layout_row(&mut res, "c", &said("Lewd"), 0, 400, NO_OPTS);
  assert!(lay.boxes[0].stub.is_none() && lay.boxes[0].img != crate::images::NO_IMG);
  set_shown([]);
  let mut held = Res::new(1.0);
  held.emotes.arrived(
    Some("c"),
    Provider::SevenTv,
    [("Lewd".into(), Emote { url: LEWD.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into(),
  );
  let lay = layout_row(&mut held, "c", &said("Lewd"), 0, 400, NO_OPTS);
  assert!(lay.boxes.is_empty(), "held: a word, no box");
}

#[test]
fn hovering_a_stub_names_the_emote_and_has_no_picture_to_show() {
  set_shown([]);
  let mut res = room(Cat::Drugs.bit(), 28);
  let mut v = ChatView::new(10, "c".into());
  v.resize(400);
  v.push(said("hi Lewd yo"));
  let area = crate::ui::canvas::Rect::new(0, 0, 400, 200);
  let hit = (0..400).step_by(2).find_map(|x| (150..200).find_map(|y| v.emote_at(area, x, y, &mut res)));
  let hit = hit.expect("the stub is under the pointer");
  assert_eq!((&*hit.name, &*hit.url, hit.hidden), ("Lewd", "", Some("drugs")));
  let mut c = Canvas::new(600, 440);
  let mut tip = Tip::hidden("Lewd", "drugs", (100, 200));
  assert!(tip.draw(&mut c, &mut res, crate::ui::canvas::Rect::new(0, 20, 600, 400)).is_some());
  assert!(res.images.take_wanted().is_empty(), "the tip fetches nothing either");
}
