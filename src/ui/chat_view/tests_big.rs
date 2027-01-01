//! big emote-only lines: a line of nothing but pictures (up to five) draws them twice as big. the rule runs
//! from the shared vectors in emotes/only.rs; here the real row: what it asks for, the room it holds and what
//! it draws, with the setting on and off

use super::layout::layout_row;
use super::*;
use crate::emotes::{Emote, Provider};
use crate::images::decode::{Decoded, Frame};
use crate::model::message::Notice;
use crate::ui::canvas::Canvas;
use crate::ui::res::EMOJI_MUL;
use parley::PositionedLayoutItem;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };
const RED: u32 = 0xc80a0a;
const GREEN: u32 = 0x0ac80a;
const BLUE: u32 = 0x0a0ac8;
// chat's file for the emote, and the files a big line asks for in its place (7tv: 1x, 2x, 4x)
const PIC: &str = "https://cdn.7tv.app/emote/pic/1x.webp";
const PIC_2X: &str = "https://cdn.7tv.app/emote/pic/2x.webp";
const PIC_4X: &str = "https://cdn.7tv.app/emote/pic/4x.webp";
const LIFT: &str = "https://cdn.7tv.app/emote/lift/1x.webp";
const LIFT_2X: &str = "https://cdn.7tv.app/emote/lift/2x.webp";
const ONE_FILE: &str = "https://cdn.heatsync.org/uploads/one.png";

fn said(body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = body.into();
  m
}

// a room with `pic` (32×32), `pic2` (the same file), an overlay `lift0` and a base `lift` (96×32), and `one`
// (a heatsync picture: one file, no bigger rung)
fn room(scale: f32) -> Res {
  let mut res = Res::new(scale);
  // off by default; every test here draws with it on unless it says otherwise
  res.look.big_lines = true;
  let e = |url: &str, w: u16, zero_width: bool| Emote { url: url.into(), w, h: 32, zero_width, season: None, cw: 0 };
  res.emotes.set(
    Some("c"),
    Provider::SevenTv,
    [
      ("pic".into(), e(PIC, 32, false)),
      ("pic2".into(), e(PIC, 32, false)),
      ("lift0".into(), e(LIFT, 96, true)),
      ("lift".into(), e(LIFT, 96, false)),
      ("one".into(), e(ONE_FILE, 32, false)),
    ]
    .into(),
  );
  res
}

// a picture decoded: `w`×`h`, a blue band along the top, red on the left under it, green on the right. every
// frame's first byte is its number, so which frame was drawn can be read back
fn load(res: &mut Res, url: &str, lh: u16, (w, h): (u32, u32), delays: &[u32]) {
  let id = res.images.id(url, lh);
  res.images.want(id);
  let (_, _, want) = res.images.take_wanted().remove(0);
  let px = |x: u32, y: u32| {
    if y < h / 4 {
      BLUE
    } else if x < w / 2 {
      RED
    } else {
      GREEN
    }
  };
  let frames = delays
    .iter()
    .enumerate()
    .map(|(n, &delay_ms)| {
      let mut rgba: Vec<u8> = (0..w * h)
        .flat_map(|i| {
          let p = px(i % w, i / w);
          [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]
        })
        .collect();
      rgba[0] = n as u8;
      Frame { rgba: rgba.into(), delay_ms }
    })
    .collect();
  res.images.loaded(id, want, Ok(Decoded { w, h, frames }));
}

fn lay(res: &mut Res, m: &Message, look: u8, width: i32) -> super::Laid {
  layout_row(res, "c", m, look, width, NO_OPTS)
}

// the box vectors' room: every name held (the ones in `zw` overlays), the catalog's names too (a picked emote
// travels with its vouch), and the stacks a line draws in it: per box its emoji base, its pictures, the emoji on it
pub(crate) fn row_room(room: &[String], catalog: &[String], zw: &[String]) -> Res {
  let mut res = Res::new(1.0);
  let e = |n: &str| Emote {
    url: format!("https://cdn.7tv.app/emote/{n}/1x.webp").into(),
    w: 32,
    h: 32,
    zero_width: zw.iter().any(|z| z == n),
    season: None,
    cw: 0,
  };
  res.emotes.set(Some("c"), Provider::SevenTv, room.iter().chain(catalog).map(|n| (n.as_str().into(), e(n))).collect());
  res
}

pub(crate) type RowShape = (Option<String>, usize, Vec<String>);

pub(crate) fn row_shapes(res: &mut Res, body: &str) -> (Vec<RowShape>, String) {
  let l = lay(res, &said(body), 0, 400);
  let boxes = l.boxes.iter().map(|b| {
    let pics = usize::from(b.img != crate::images::NO_IMG) + b.zw.len();
    (b.glyph.as_deref().map(str::to_owned), pics, b.over.iter().map(|o| o.1.to_string()).collect())
  });
  (boxes.collect(), l.text.to_string())
}

// the slots of a line, in its order: width, height
fn slots_at(res: &mut Res, m: &Message, look: u8, width: i32) -> Vec<(f32, f32)> {
  lay(res, m, look, width)
    .layout
    .lines()
    .flat_map(|l| l.items().collect::<Vec<_>>())
    .filter_map(|it| match it {
      PositionedLayoutItem::InlineBox(b) if b.id != u64::MAX => Some((b.width, b.height)),
      _ => None,
    })
    .collect()
}

fn slots(res: &mut Res, body: &str) -> Vec<(f32, f32)> {
  slots_at(res, &said(body), 0, 400)
}

fn height(res: &mut Res, m: &Message) -> f32 {
  lay(res, m, 0, 400).layout.height()
}

// the biggest type size on the line: an emoji at its drawn size beats the 14px of the words
fn biggest_type(res: &mut Res, body: &str) -> f32 {
  lay(res, &said(body), 0, 400)
    .layout
    .lines()
    .flat_map(|l| l.items().collect::<Vec<_>>())
    .filter_map(|it| match it {
      PositionedLayoutItem::GlyphRun(g) => Some(g.run().font_size()),
      _ => None,
    })
    .fold(0.0, f32::max)
}

// what drawing the line asks the image path for: the file and the height
fn asked(res: &mut Res, m: &Message) -> Vec<(String, u32)> {
  for b in &lay(res, m, 0, 400).boxes {
    res.images.want(b.img);
  }
  res.images.take_wanted().into_iter().map(|w| (w.1.into(), w.2 & 0xffff)).collect()
}

#[test]
fn a_line_of_only_emotes_draws_each_twice_as_big() {
  let mut res = room(1.0);
  assert_eq!(slots(&mut res, "pic"), [(64.0, 64.0)]);
  assert_eq!(slots(&mut res, "pic pic2 pic"), vec![(64.0, 64.0); 3]);
  // the row makes room for it
  let (big, small) = (height(&mut res, &said("pic")), height(&mut res, &said("hi pic")));
  assert!(big >= 64.0 && small < 64.0, "{big} vs {small}");
}

#[test]
fn five_emotes_are_big_and_six_are_a_wall() {
  let mut res = room(1.0);
  assert_eq!(slots(&mut res, "pic pic pic pic pic"), vec![(64.0, 64.0); 5]);
  assert_eq!(slots(&mut res, "pic pic pic pic pic pic"), vec![(32.0, 32.0); 6]);
  assert_eq!(slots(&mut res, "pic pic pic pic pic pic pic pic pic pic pic pic"), vec![(32.0, 32.0); 12]);
}

#[test]
fn a_word_a_link_a_mention_or_an_unknown_name_keeps_the_line_normal() {
  let mut res = room(1.0);
  for line in [
    "lol pic",
    "pic lol",
    "pic lol pic",
    "pic https://heatsync.org",
    "@someone pic",
    "!hype pic",
    "pic!",
    "pic nope",
    "pic , pic",
  ] {
    assert!(slots(&mut res, line).iter().all(|s| *s == (32.0, 32.0)), "{line}");
  }
  // nothing to draw is nothing to enlarge
  assert!(slots(&mut res, "").is_empty() && slots(&mut res, "just words").is_empty());
}

// the line's own spacing doesn't count as a word
#[test]
fn a_double_space_between_emotes_is_still_an_emote_only_line() {
  let mut res = room(1.0);
  assert_eq!(slots(&mut res, "pic  pic"), vec![(64.0, 64.0); 2]);
}

#[test]
fn a_modifier_and_an_overlay_are_not_counted_and_grow_with_their_emote() {
  let mut res = room(1.0);
  // the stretch is the modifier's: 2x wide, and the whole slot is twice as big
  assert_eq!(slots(&mut res, "w! pic"), [(128.0, 64.0)]);
  assert_eq!(slots(&mut res, "pic ffzX"), [(64.0, 64.0)]);
  // an overlay wider than its base widens the slot: 96 → 192
  assert_eq!(slots(&mut res, "pic lift0"), [(192.0, 64.0)]);
  assert_eq!(slots(&mut res, "w! pic lift0 pic2"), [(192.0, 64.0), (64.0, 64.0)]);
  // five emotes each with a modifier are five; six are a wall, modifiers or not
  assert_eq!(slots(&mut res, "w! pic w! pic w! pic w! pic w! pic"), vec![(128.0, 64.0); 5]);
  assert!(slots(&mut res, "w! pic pic pic pic pic pic").iter().all(|s| s.1 == 32.0));
  // a modifier with nothing to change is a word
  assert!(slots(&mut res, "pic w! hello").iter().all(|s| s.1 == 32.0));
}

#[test]
fn an_emoji_line_draws_its_emoji_twice_as_big() {
  let mut res = room(1.0);
  let (font, usual) = (res.text.font_px, res.text.font_px * f32::from(EMOJI_MUL));
  assert_eq!(biggest_type(&mut res, "😂"), usual * 2.0);
  assert_eq!(biggest_type(&mut res, "😂😂😂"), usual * 2.0, "glued together, a picture each");
  assert_eq!(biggest_type(&mut res, "😂 😂 😂 😂 😂"), usual * 2.0);
  assert_eq!(biggest_type(&mut res, "😂😂😂😂😂😂"), usual, "six are a wall");
  assert_eq!(biggest_type(&mut res, "hi 😂"), usual, "a word keeps it normal");
  assert!(usual > font);
  // an emote and an emoji are two pictures on one line
  assert_eq!(slots(&mut res, "pic 😂"), [(64.0, 64.0)]);
  assert_eq!(biggest_type(&mut res, "pic 😂"), usual * 2.0);
  assert_eq!(biggest_type(&mut res, "pic hi 😂"), usual);
  // an overlay stacked on an emoji grows with it
  assert_eq!(slots(&mut res, "😂 lift0"), [(192.0, 64.0)]);
  assert!(height(&mut res, &said("😂")) > height(&mut res, &said("hi 😂")) + 20.0);
}

// what a line lays out as: per box its emoji base, the emotes stacked on it and the emoji on top; and the text
type Stack = (Option<String>, usize, Vec<(u8, String)>);

fn stacks(res: &mut Res, body: &str) -> (Vec<Stack>, String) {
  let l = lay(res, &said(body), 0, 400);
  let boxes = l.boxes.iter().map(|b| {
    (b.glyph.as_deref().map(str::to_owned), b.zw.len(), b.over.iter().map(|o| (o.0, o.1.to_string())).collect())
  });
  (boxes.collect(), l.text.to_string())
}

// `🌐0` is an emoji overlay: it sits on the emote, stack or lone emoji right before it; alone it is the emoji
#[test]
fn an_emoji_with_a_0_sits_on_the_emote_or_emoji_before_it() {
  let mut res = room(1.0);
  let on = |at: u8| vec![(at, "🌐".to_owned())];
  assert_eq!(stacks(&mut res, "🔥 🌐0").0, [(Some("🔥".into()), 0, on(1))], "a lone emoji is a base");
  assert_eq!(stacks(&mut res, "🔥  🌐0").0, [(Some("🔥".into()), 0, on(1))], "two spaces still stack");
  assert_eq!(stacks(&mut res, "pic 🌐0").0, [(None, 0, on(1))], "an emote is a base");
  assert_eq!(stacks(&mut res, "pic lift0 🌐0").0, [(None, 1, on(2))], "on top of an emote stack");
  assert_eq!(
    stacks(&mut res, "🔥 lift0 🌐0").0,
    [(Some("🔥".into()), 0, on(1))],
    "an emoji base's overlay is its picture"
  );
  let two = stacks(&mut res, "🔥 🌐0 🌍0").0;
  assert_eq!(two, [(Some("🔥".into()), 0, vec![(1, "🌐".into()), (1, "🌍".into())])], "and one more on that");
  let mixed = stacks(&mut res, "pic 🌐0 lift0").0;
  assert_eq!(mixed, [(None, 1, on(1))], "an emote overlay after it keeps its place above");
  let (boxes, text) = stacks(&mut res, "🔥 🌐0");
  assert!(boxes.len() == 1 && !text.contains('🌐') && !text.contains('🔥'), "the words are the slot: {text:?}");
}

#[test]
fn an_emoji_with_a_0_and_nothing_to_sit_on_is_just_the_emoji() {
  let mut res = room(1.0);
  for (body, shown) in [("🌐0", "🌐"), ("hello 🌐0", "hello 🌐"), ("hi 🔥 hello 🌐0", "hi 🔥 hello 🌐")]
  {
    let (boxes, text) = stacks(&mut res, body);
    assert!(boxes.is_empty() && text.ends_with(shown), "{body}: {text:?}");
    assert!(!text.contains("0"), "{body}: the 0 is gone: {text:?}");
  }
  // the 0 stays a plain emoji word's only when it is the word's last character
  for body in ["0️⃣", "🌐00", "🔥10", "🔥0x", "x🔥0", "🔥🔥 🌐0x", "🔥🔥0"] {
    let (boxes, text) = stacks(&mut res, body);
    assert!(boxes.is_empty() && text.ends_with(body), "{body}: {text:?}");
  }
  // a word of two emoji is no base
  assert!(stacks(&mut res, "🔥🔥 🌐0").0.is_empty());
  // an emote that is itself named that is never re-read
  let own = Emote { url: LIFT.into(), w: 32, h: 32, zero_width: false, season: None, cw: 0 };
  res.emotes.set(Some("c"), Provider::Bttv, [("🌐0".into(), own)].into());
  assert_eq!(stacks(&mut res, "🔥 🌐0").0, [(None, 0, vec![])]);
}

// an emoji with a 0 that sits on nothing is a base like any lone emoji: what follows stacks on it
#[test]
fn an_unstacked_emoji_with_a_0_is_a_base() {
  let mut res = room(1.0);
  let g = |g: &str| Some(g.to_owned());
  assert_eq!(stacks(&mut res, "🌐0 🔥0").0, [(g("🌐"), 0, vec![(1, "🔥".into())])]);
  assert_eq!(
    stacks(&mut res, "hi 🌐0 lift0").0,
    [(g("🌐"), 0, vec![])],
    "an emote overlay on it: the picture on the glyph"
  );
  assert_eq!(stacks(&mut res, "🌐0 lift0 🔥0").0, [(g("🌐"), 0, vec![(1, "🔥".into())])]);
  assert_eq!(stacks(&mut res, "🌐0 🔥0 🌍0").0, [(g("🌐"), 0, vec![(1, "🔥".into()), (1, "🌍".into())])]);
  let text = stacks(&mut res, "hi 🌐0 lift0").1;
  assert!(!text.contains('🌐'), "the base is the slot's: {text:?}");
  assert!(stacks(&mut res, "🌐0 hi").0.is_empty(), "nothing after it: just the emoji");
  assert!(stacks(&mut res, "🌐00 🔥0").1.contains("🌐00"), "🌐00 is no base");
}

// the shared overlay table (ui/text.rs), read off the row: the message box runs the same one, so what it draws
// is what the line will
#[test]
fn the_row_draws_the_shared_overlay_table() {
  let mut res = room(1.0);
  for (body, want) in crate::ui::text::overlay_cases::CASES {
    let l = lay(&mut res, &said(body), 0, 400);
    let got: Vec<_> = l
      .boxes
      .iter()
      .map(|b| {
        let pics = usize::from(b.img != crate::images::NO_IMG) + b.zw.len();
        (b.glyph.as_deref(), pics, b.over.iter().map(|o| o.1.to_string()).collect::<Vec<_>>())
      })
      .collect();
    let want: Vec<_> =
      want.iter().map(|(g, n, o)| (*g, *n, o.iter().map(|e| e.to_string()).collect::<Vec<_>>())).collect();
    assert_eq!(got, want, "{body:?}");
  }
  for (body, shown) in crate::ui::text::overlay_cases::ALONE {
    let l = lay(&mut res, &said(body), 0, 400);
    assert!(l.boxes.is_empty() && l.text.contains(shown), "{body:?}: the emoji alone, text: {:?}", l.text);
  }
}

// a modifier next to an emoji overlay is where it is next to an emote overlay: the stack holds, the word is
// spent on the overlay (a glyph carries no turn or tint), and nothing waits for a later emote
#[test]
fn a_modifier_beside_an_emoji_overlay_is_spent_on_it_and_the_stack_holds() {
  let mut res = room(1.0);
  let top = |res: &mut Res, body: &str| {
    let l = lay(res, &said(body), 0, 400);
    let t = l.text.to_string();
    (l.boxes.iter().map(|b| (b.zw.len(), b.over.len(), b.fx.len())).collect::<Vec<_>>(), t)
  };
  for body in ["pic w! 🌐0", "pic 🌐0 w!", "pic 🌐0 w! r!", "🔥 w! 🌐0", "🔥 🌐0 w!"] {
    let (boxes, text) = top(&mut res, body);
    assert_eq!(boxes, [(0, 1, 0)], "{body}: one stack, the emoji on it, no turn on a picture");
    assert!(!text.contains("w!") && !text.contains("r!"), "{body}: the word is spent: {text:?}");
  }
  // it does not wait for the emote after
  let (boxes, _) = top(&mut res, "w! 🌐0 pic");
  assert_eq!(boxes.iter().map(|b| b.2).collect::<Vec<_>>(), [0]);
  // the same beside an emote overlay (the rule is the same data): the stack holds and the turn lands on it
  let (boxes, text) = top(&mut res, "pic lift0 w!");
  assert_eq!(boxes, [(1, 0, 1)]);
  assert!(!text.contains("w!"));
  // a modifier after text or on nothing stays a word
  assert!(top(&mut res, "hi 🌐0 w!").1.ends_with("w!"));
}

// an emoji overlay is never counted and never breaks a line of pictures (kind overlay, like `lift0`)
#[test]
fn an_emoji_overlay_keeps_a_line_big_and_adds_no_picture() {
  let mut res = room(1.0);
  assert_eq!(slots(&mut res, "🔥 🌐0"), [(64.0, 64.0)]);
  assert_eq!(slots(&mut res, "🔥 🌐0 🌐0 🌐0 🌐0 🌐0 🌐0"), [(64.0, 64.0)], "six overlays are still one picture");
  assert_eq!(slots(&mut res, "pic 🌐0"), [(64.0, 64.0)]);
  assert_eq!(biggest_type(&mut res, "🌐0"), biggest_type(&mut res, "🌐"), "alone it is the emoji, big as one");
  assert!(slots(&mut res, "🔥 🌐0 hi").iter().all(|s| s.1 == 32.0), "a word keeps it normal");
}

// the emoji is drawn on its slot, over the picture (here none has loaded: what is inked is the emoji)
#[test]
fn an_emoji_overlay_is_drawn_in_its_stack() {
  let mut res = room(1.0);
  let ink = |c: &Canvas| c.px.iter().filter(|&&p| p != crate::ui::theme::bg()).count();
  let (bare, base) = (ink(&drawn(&mut res, "pic").0), ink(&drawn(&mut res, "🔥 🌐0").0));
  assert!(base > 0 && ink(&drawn(&mut res, "pic 🌐0").0) > bare, "an emote's slot carries the emoji");
  assert!(base > ink(&drawn(&mut res, "🔥").0) / 2, "the emoji stack is drawn");
}

#[test]
fn off_every_emote_keeps_one_size_as_before() {
  let mut res = room(1.0);
  res.look.big_lines = false;
  assert_eq!(slots(&mut res, "pic"), [(32.0, 32.0)]);
  assert_eq!(slots(&mut res, "pic pic2 pic"), vec![(32.0, 32.0); 3]);
  assert_eq!(slots(&mut res, "w! pic lift0"), [(96.0, 32.0)]);
  assert_eq!(biggest_type(&mut res, "😂"), res.text.font_px * f32::from(EMOJI_MUL));
  // the same asks as ever: the chat file, at the usual height, and nothing of a bigger rung
  assert_eq!(asked(&mut res, &said("pic")), [(PIC.to_owned(), 32)]);
  // so a line's height is what any line with its emote is
  assert_eq!(height(&mut res, &said("pic")), height(&mut res, &said("hi pic")));
  // on again: big
  res.look.big_lines = true;
  assert_eq!(slots(&mut res, "pic"), [(64.0, 64.0)]);
}

// the account's switch reaches the row: Settings → Look → the line
#[test]
fn the_setting_is_what_turns_it_off() {
  let mut res = room(1.0);
  load(&mut res, PIC, 32, (32, 32), &[0]);
  load(&mut res, PIC_2X, 64, (64, 64), &[0]);
  let mut s = crate::model::settings::Settings::default();
  assert!(!s.big_emote_lines, "off by default");
  s.big_emote_lines = true;
  res.look = crate::ui::res::Look::of(&s);
  assert_eq!(size(&drawn(&mut res, "pic").0), (64, 64));
  s.big_emote_lines = false;
  res.look = crate::ui::res::Look::of(&s);
  assert_eq!(size(&drawn(&mut res, "pic").0), (32, 32));
}

// the line drawn in a 400×140 window
fn drawn(res: &mut Res, body: &str) -> (Canvas, ChatView) {
  drawn_row(res, said(body))
}

fn drawn_row(res: &mut Res, m: Message) -> (Canvas, ChatView) {
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  v.push(m);
  let (mut c, area) = (Canvas::new(400, 140), Rect::new(0, 0, 400, 140));
  v.draw(&mut c, res, area, area);
  crate::bench::dump(&c);
  (c, v)
}

// the whole picture's box: width, height
fn size(c: &Canvas) -> (i32, i32) {
  let at = |ink: u32| {
    let hit = (0..c.w * c.h).filter(|&i| c.px[i as usize] == ink).map(|i| (i % c.w, i / c.w)).collect::<Vec<_>>();
    assert!(!hit.is_empty(), "{ink:06x} is nowhere");
    let (xs, ys) = (hit.iter().map(|p| p.0), hit.iter().map(|p| p.1));
    (xs.clone().min().unwrap(), ys.clone().min().unwrap(), xs.max().unwrap(), ys.max().unwrap())
  };
  let b = [RED, GREEN, BLUE].map(at);
  let (l, t) = (b.iter().map(|b| b.0).min().unwrap(), b.iter().map(|b| b.1).min().unwrap());
  (b.iter().map(|b| b.2).max().unwrap() - l + 1, b.iter().map(|b| b.3).max().unwrap() - t + 1)
}

#[test]
fn a_big_line_draws_the_bigger_picture() {
  let mut res = room(1.0);
  load(&mut res, PIC, 32, (32, 32), &[0]);
  // a big line asks for the provider's 2x file at the big height
  load(&mut res, PIC_2X, 64, (64, 64), &[0]);
  assert_eq!(size(&drawn(&mut res, "pic").0), (64, 64));
  assert_eq!(size(&drawn(&mut res, "lol pic").0), (32, 32));
  // a modifier stretches the big picture, as it does the usual one
  assert_eq!(size(&drawn(&mut res, "w! pic").0), (128, 64));
}

#[test]
fn a_big_emote_asks_for_the_providers_next_file_at_the_big_height() {
  let mut res = room(1.0);
  assert_eq!(asked(&mut res, &said("pic")), [(PIC_2X.to_owned(), 64)]);
  // an emote with one file only is asked for at the big height from that file
  assert_eq!(asked(&mut res, &said("one")), [(ONE_FILE.to_owned(), 64)]);
  // a usual line: the usual file at the usual height
  assert_eq!(asked(&mut res, &said("hi pic")), [(PIC.to_owned(), 32)]);
  // the display scale applies to the big height like to every picture, and picks the file that holds it
  let mut hidpi = room(2.0);
  assert_eq!(asked(&mut hidpi, &said("pic")), [(PIC_4X.to_owned(), 128)]);
  assert_eq!(asked(&mut hidpi, &said("hi pic")), [(PIC_2X.to_owned(), 64)]);
}

#[test]
fn a_bigger_file_that_fails_falls_back_to_the_one_chat_has() {
  let mut res = room(1.0);
  let first = lay(&mut res, &said("pic"), 0, 400);
  let id = first.boxes[0].img;
  assert_eq!(res.images.url(id), Some(PIC_2X));
  res.images.want(id);
  let (id, _, target) = res.images.take_wanted().remove(0);
  assert!(res.images.loaded(id, target, Err("404".into())), "a failure lays the rows out again");
  // laid out again: still big, from the chat file
  let again = lay(&mut res, &said("pic"), 0, 400);
  assert_eq!(res.images.url(again.boxes[0].img), Some(PIC));
  assert_eq!(slots(&mut res, "pic"), [(64.0, 64.0)]);
  assert_eq!(asked(&mut res, &said("pic")), [(PIC.to_owned(), 64)]);
}

// the box is held from the first layout, from the emote's own shape, so the decode changes nothing
#[test]
fn the_big_slot_is_held_before_the_picture_lands() {
  let mut res = room(1.0);
  for (body, want) in [("pic", (64u32, 64u32)), ("lift", (192, 64))] {
    let l = lay(&mut res, &said(body), 0, 400);
    let img = l.boxes[0].img;
    res.images.want(img);
    let (id, _, target) = res.images.take_wanted().remove(0);
    let relayout = res.images.loaded(id, target, Ok(Decoded { w: want.0, h: want.1, frames: one_frame(want) }));
    assert!(!relayout, "{body}: the picture is the size the slot was held at");
  }
}

fn one_frame((w, h): (u32, u32)) -> Vec<Frame> {
  vec![Frame { rgba: vec![0; (w * h * 4) as usize].into(), delay_ms: 0 }]
}

#[test]
fn a_picture_wider_than_the_row_keeps_the_line_normal() {
  let mut res = room(1.0);
  // `lift` is 96 wide: 192 big. a 400 window holds it; a 150 one does not
  assert_eq!(slots_at(&mut res, &said("lift"), 0, 400), [(192.0, 64.0)]);
  assert_eq!(slots_at(&mut res, &said("lift"), 0, 150), [(96.0, 32.0)]);
  assert_eq!(slots_at(&mut res, &said("pic"), 0, 150), [(64.0, 64.0)]);
  // the room is a number of pixels, not a count: it is the row's width less its edge and padding
  let room_w = 150.0 - MARK_W as f32 - 2.0 * theme::PAD_X;
  assert!((96.0..192.0).contains(&room_w), "{room_w}");
}

#[test]
fn only_plain_chat_rows_draw_big() {
  use crate::model::filter;
  let mut res = room(1.0);
  let big = |res: &mut Res, m: &Message, look: u8| slots_at(res, m, look, 400) == [(64.0, 64.0)];
  let plain = said("pic");
  assert!(big(&mut res, &plain, 0));
  // a /me line is a plain line
  let mut me = said("pic");
  me.kind = Kind::Action;
  assert!(big(&mut res, &me, 0));
  // a reply: the body draws big, the line above it (the parent's words) does not change
  let mut reply = said("pic");
  reply.reply_to = Some("amy".into());
  reply.reply_text = Some("pic pic".into());
  assert!(big(&mut res, &reply, 0));
  // every filled row stays as it is
  let flagged = |f: u16| {
    let mut m = said("pic");
    m.flags |= f;
    m
  };
  let noticed = |n: Notice| {
    let mut m = said("pic");
    m.system = Some("amy subscribed".into());
    m.extra().notice = n;
    m
  };
  let mut intro = said("pic");
  intro.extra().intro = true;
  let mut effect = said("pic");
  effect.extra().fx = "simmer".into();
  let mut event = said("pic");
  event.kind = Kind::Event;
  event.color = theme::green();
  let rows = [
    ("first message", flagged(flag::FIRST)),
    ("highlight", flagged(flag::HIGHLIGHTED)),
    ("mention", flagged(flag::ALERT)),
    ("sub", noticed(Notice::Sub)),
    ("raid", noticed(Notice::Raid)),
    ("announcement", noticed(Notice::Announce)),
    ("redeem", noticed(Notice::Redeem)),
    ("new here", intro),
    ("message effect", effect),
    ("stream event", event),
  ];
  for (name, m) in &rows {
    assert!(!big(&mut res, m, 0), "{name}");
    assert!(slots_at(&mut res, m, 0, 400).iter().all(|s| *s == (32.0, 32.0)), "{name} keeps the usual size");
  }
  // a rule's fill is a fill
  assert!(!big(&mut res, &plain, filter::MARKED), "rule hit");
  // a notice is not a picture row at all
  let notice = Message::system(1, Platform::Twitch, "pic");
  assert!(slots_at(&mut res, &notice, 0, 400).iter().all(|s| *s == (32.0, 32.0)));
}

// the platform's own emotes (twitch's tags place them by position) are pictures too, from their own bigger file
#[test]
fn a_platforms_own_emotes_are_pictures_of_the_line() {
  let mut res = room(1.0);
  let (kappa, keepo) = (crate::emotes::twitch_url("25"), crate::emotes::twitch_url("1902"));
  let mut m = said("Kappa Keepo");
  m.emotes = vec![(0..5, kappa.clone().into()), (6..11, keepo.into())].into();
  assert_eq!(slots_at(&mut res, &m, 0, 400), vec![(64.0, 64.0); 2]);
  let want = kappa.replace("/1.0", "/3.0");
  assert_eq!(asked(&mut res, &m)[0], (want, 64));
  // with a word between them it is a usual line
  let mut said_too = said("Kappa hi Keepo");
  said_too.emotes = vec![(0..5, kappa.into()), (9..14, crate::emotes::twitch_url("1902").into())].into();
  assert!(slots_at(&mut res, &said_too, 0, 400).iter().all(|s| *s == (32.0, 32.0)));
}

// a click, a hover or a block on a big emote is about the emote chat knows by that word, not the file the
// big line asked for
#[test]
fn a_big_emote_under_the_pointer_is_the_emote_not_its_bigger_file() {
  let mut res = room(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  v.push(said("pic"));
  let area = Rect::new(0, 0, 400, 140);
  let hit = (0..400).step_by(2).find_map(|x| (96..140).find_map(|y| v.emote_at(area, x, y, &mut res)));
  let hit = hit.expect("the big emote is under the pointer");
  assert_eq!((&*hit.name, &*hit.url), ("pic", PIC));
}

// a picture that failed to load reads as its name (see look): a word, so the line is a normal one
#[test]
fn an_emote_that_failed_to_load_is_a_word_so_the_line_stays_normal() {
  let mut res = room(1.0);
  assert_eq!(slots(&mut res, "pic lift"), [(64.0, 64.0), (192.0, 64.0)]);
  let id = res.images.id(LIFT, 32);
  res.images.want(id);
  let (id, _, target) = res.images.take_wanted().remove(0);
  assert!(res.images.loaded(id, target, Err("404".into())));
  assert_eq!(slots(&mut res, "pic lift"), [(32.0, 32.0)], "lift is its name now, and the line has a word");
  assert_eq!(slots(&mut res, "pic"), [(64.0, 64.0)]);
}

#[test]
fn a_blocked_emote_is_not_a_picture_on_the_line() {
  use crate::emotes::block::Scope;
  let mut res = room(1.0);
  res.blocked.block("pic", PIC, Scope::Channel);
  // the dashed box that holds its place keeps the line as it was
  assert!(slots(&mut res, "pic").iter().all(|s| *s == (32.0, 32.0)));
  assert!(slots(&mut res, "pic pic2").iter().all(|s| *s == (32.0, 32.0)));
}

// a power-up's gigantified emote is already twice as big: a big line does not make it four times
#[test]
fn a_gigantified_big_line_is_twice_as_big_not_four_times() {
  let mut res = room(1.0);
  let mut m = said("pic");
  m.extra().giant = true;
  assert_eq!(slots_at(&mut res, &m, 0, 400), [(64.0, 64.0)]);
  let mut two = said("pic pic2");
  two.extra().giant = true;
  assert_eq!(slots_at(&mut res, &two, 0, 400), vec![(64.0, 64.0); 2]);
  // and with the setting off it is still the power-up's own: the last emote only
  res.look.big_lines = false;
  assert_eq!(slots_at(&mut res, &two, 0, 400), [(32.0, 32.0), (56.0, 56.0)]);
}

// every animated emote on screen is read off the one clock: the frame is a function of the time and the
// picture's own delays, never of its size or of which file it came from
#[test]
fn a_big_emote_shows_the_same_frame_as_the_usual_one_at_the_same_instant() {
  let mut res = room(1.0);
  let delays = [30, 50, 70, 90, 20, 140];
  let big = lay(&mut res, &said("pic"), 0, 400).boxes[0].img;
  let usual = lay(&mut res, &said("hi pic"), 0, 400).boxes[0].img;
  assert_ne!(big, usual, "two pictures: the 2x file at 64 and the 1x file at 32");
  load(&mut res, PIC_2X, 64, (64, 64), &delays);
  load(&mut res, PIC, 32, (32, 32), &delays);
  let total: u64 = delays.iter().map(|&d| u64::from(d)).sum();
  let mut seen = std::collections::BTreeSet::new();
  for now in 0..total * 3 {
    let a = res.images.frame_at(big, true, now).map(|f| (f.0.rgba[0], f.1, f.3));
    let b = res.images.frame_at(usual, true, now).map(|f| (f.0.rgba[0], f.1, f.3));
    let (a, b) = (a.expect("the big picture is here"), b.expect("the usual picture is here"));
    assert_eq!((a.0, a.2), (b.0, b.2), "frame and time to the next one, at {now}ms");
    assert_eq!((a.1, b.1), (64, 32), "each at its own size");
    seen.insert(a.0);
  }
  assert_eq!(seen.len(), delays.len(), "every frame came round");
  // held on its first frame, both, while animation is off
  assert_eq!(res.images.frame_at(big, false, 77).map(|f| f.0.rgba[0]), Some(0));
}

// the repaint of what moves is registered for the big emote like for any other: it is redrawn on its tick
#[test]
fn a_moving_big_emote_is_repainted_on_the_same_tick_path() {
  let mut res = room(1.0);
  load(&mut res, PIC_2X, 64, (64, 64), &[40, 40, 40]);
  load(&mut res, PIC, 32, (32, 32), &[40, 40, 40]);
  let (mut c, mut v) = drawn(&mut res, "pic");
  assert_eq!(v.anims.len(), 1, "it moves");
  assert_eq!((v.anims[0].rect.w, v.anims[0].rect.h), (64, 64));
  assert!(v.next_anim.is_some(), "a repaint is due");
  let area = Rect::new(0, 0, 400, 140);
  assert!(v.animate(&mut c, &mut res, area).is_some());
  assert_eq!(size(&c), (64, 64), "still its own size after its repaint");
  // and the usual one beside it, in another line, is the same path
  let (_, v) = drawn(&mut res, "hi pic");
  assert_eq!((v.anims[0].rect.w, v.anims[0].rect.h), (32, 32));
}

// every kind of line in one window, for the eye: HSC_DUMP=big.ppm cargo test a_chat_of_every_kind_of_line
#[test]
fn a_chat_of_every_kind_of_line() {
  let mut res = room(1.0);
  for (url, lh, size) in [(PIC, 32, (32, 32)), (PIC_2X, 64, (64, 64)), (LIFT, 32, (96, 32)), (LIFT_2X, 64, (192, 64))] {
    load(&mut res, url, lh, size, &[0]);
  }
  let mut first = said("pic");
  first.flags |= flag::FIRST;
  let mut me = said("pic pic");
  me.kind = Kind::Action;
  let mut reply = said("pic pic2");
  reply.reply_to = Some("amy".into());
  reply.reply_text = Some("any emote wars tonight".into());
  let rows = [
    said("a line with words and an emote pic in it"),
    said("pic"),
    said("pic pic2 pic"),
    said("pic lift0"),
    said("w! pic"),
    said("😂 😂 😂"),
    said("pic pic pic pic pic pic pic"),
    first,
    me,
    reply,
  ];
  let mut v = ChatView::new(50, "c".into());
  v.resize(480);
  for m in rows {
    v.push(m);
  }
  let (mut c, area) = (Canvas::new(480, 640), Rect::new(0, 0, 480, 640));
  v.draw(&mut c, &mut res, area, area);
  crate::bench::dump(&c);
  // the rows, top to bottom: the big ones are the tall ones
  let hs: Vec<i32> = v.rows.iter().map(|r| r.height).collect();
  let usual = hs[0];
  assert!(usual < 40, "{hs:?}");
  for (i, big) in [(1, true), (2, true), (3, true), (4, true), (5, true), (6, false), (7, false), (8, true), (9, true)]
  {
    assert_eq!(hs[i] > usual + 20, big, "row {i}: {hs:?}");
  }
}

// the line you sent comes back drawn from the picture the composer's chip held: the same file at the same size,
// so a tabbed emote is in the sent line with no new ask and no blank square
#[test]
fn an_echoed_line_draws_the_picture_the_composer_chip_held_with_no_new_ask() {
  let mut res = room(1.0);
  res.look.big_lines = false;
  let chip = res.images.id(PIC, crate::ui::res::EMOTE_PX);
  load(&mut res, PIC, 32, (32, 32), &[40, 40]);
  for body in ["hi pic", "pic"] {
    let l = lay(&mut res, &said(body), 0, 400);
    assert_eq!(l.boxes[0].img, chip, "{body}: the chip's own picture");
    assert!(res.images.frame(chip).is_some(), "{body}: drawn at once");
    assert!(res.images.take_wanted().is_empty(), "{body}: nothing asked for");
  }
}

// one emote on a twitch line and on a youtube line (the platform's own picture at a position) is one picture and
// one frame at any instant
#[test]
fn a_youtube_line_and_a_twitch_line_with_one_emote_play_one_frame() {
  let mut res = room(1.0);
  load(&mut res, PIC, 32, (32, 32), &[30, 50, 70, 90]);
  let tw = lay(&mut res, &said("hi pic"), 0, 400).boxes[0].img;
  let mut yt = said("hi :pic:");
  yt.platform = Platform::Youtube;
  yt.emotes = Box::new([(3..8, PIC.into())]);
  let on_yt = lay(&mut res, &yt, 0, 400).boxes[0].img;
  assert_eq!(tw, on_yt, "one picture");
  for now in 0..600 {
    let a = res.images.frame_at(tw, true, now).map(|f| (f.0.rgba[0], f.3));
    let b = res.images.frame_at(on_yt, true, now).map(|f| (f.0.rgba[0], f.3));
    assert_eq!(a, b, "at {now}ms");
  }
}

// an emote whose file flips every 20ms (HYPER: 20 frames of 20ms, 50fps) is repainted at the file's pace: the
// loop asks for each repaint when the frame before it flips, no sooner than the screen shows one. at the old 33ms
// cap it drew 30 times a second and stepped over a third of the frames
#[test]
fn a_20ms_file_is_repainted_at_its_own_pace_and_no_frame_is_stepped_over() {
  let mut res = room(1.0);
  load(&mut res, PIC, 32, (32, 32), &[20; 20]);
  let id = res.images.id(PIC, 32);
  let (mut t, mut seen, mut draws) = (0u64, Vec::new(), 0u32);
  while t < 2000 {
    let (f, _, _, flip) = res.images.frame_at(id, true, t).expect("it is here");
    seen.push(f.rgba[0]);
    draws += 1;
    t += super::anim_wait(flip.expect("it moves")).as_millis() as u64;
  }
  let per_s = f64::from(draws) / 2.0;
  println!(
    "a 20ms file: {per_s:.0} repaints a second, {} frames of 20 seen",
    seen.iter().collect::<std::collections::BTreeSet<_>>().len()
  );
  assert!(per_s >= 48.0, "{per_s} repaints a second, the file has 50");
  let stepped = seen.windows(2).filter(|w| (w[1] + 20 - w[0]) % 20 > 1).count();
  assert_eq!(stepped, 0, "a frame was stepped over {stepped} times");
}

// a file that flips faster than a screen shows is held to the screen's rate
#[test]
fn a_file_flipping_faster_than_the_screen_is_repainted_at_the_screens_rate() {
  assert_eq!(super::anim_wait(5).as_millis(), 16);
  assert_eq!(super::anim_wait(20).as_millis(), 20);
  assert_eq!(super::anim_wait(100).as_millis(), 100);
}

// a tick that finds a picture on the frame already drawn repaints nothing of it: with one fast file in view the
// slower emotes beside it are not redrawn at its rate
#[test]
fn a_tick_repaints_only_what_changed() {
  let mut res = room(1.0);
  load(&mut res, PIC, 32, (32, 32), &[60_000, 60_000]);
  let (mut c, mut v) = drawn(&mut res, "hi pic");
  let area = Rect::new(0, 0, 400, 140);
  assert!(v.animate(&mut c, &mut res, area).is_some(), "the first tick paints it");
  assert!(v.animate(&mut c, &mut res, area).is_none(), "the same frame again is nothing");
  assert!(v.next_anim.is_some(), "and the next repaint is still asked for");
}

// what a repaint tick costs with a screenful of moving emotes (printed; the numbers are for the report): every
// picture repainted, and a tick that finds every frame as it was. at 60 ticks a second the first is the cost of
// the fast file's pace, the second what the rest of the screen pays for it now
#[test]
fn a_tick_costs_microseconds_and_a_still_tick_costs_next_to_nothing() {
  let mut res = room(1.0);
  load(&mut res, PIC, 32, (32, 32), &[60_000, 60_000]);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  for _ in 0..8 {
    v.push(said("pic pic pic pic pic pic"));
  }
  let (mut c, area) = (Canvas::new(400, 480), Rect::new(0, 0, 400, 480));
  v.draw(&mut c, &mut res, area, area);
  let n = v.anims.len();
  assert!(n >= 40, "{n} moving pictures on screen");
  let time = |f: &mut dyn FnMut()| {
    let t0 = std::time::Instant::now();
    for _ in 0..200 {
      f();
    }
    t0.elapsed().as_secs_f64() * 1e6 / 200.0
  };
  let all = time(&mut || {
    v.anims.iter_mut().for_each(|a| a.shown = 0);
    v.animate(&mut c, &mut res, area);
  });
  let none = time(&mut || {
    v.animate(&mut c, &mut res, area);
  });
  println!(
    "{n} moving emotes on screen: a tick that repaints them all {all:.0}us, a tick that finds them unchanged {none:.0}us"
  );
  assert!(none < all, "{none} vs {all}");
}

// native size (the site's rule): an emote is drawn at its own 1x height, the row's at most, never stretched up.
// `tiny` 20x20 (a 7tv peepoPls), `wide` 41x32, `tall` 64x64, and 20x20 again in `tiny2`
fn native_room(scale: f32) -> Res {
  let mut res = Res::new(scale);
  let e = |n: &str, w: u16, h: u16| Emote {
    url: format!("https://cdn.7tv.app/emote/{n}/1x.webp").into(),
    w,
    h,
    zero_width: false,
    season: None,
    cw: 0,
  };
  let set =
    [("tiny", e("tiny", 20, 20)), ("wide", e("wide", 41, 32)), ("tall", e("tall", 64, 64)), ("none", e("none", 0, 0))];
  res.emotes.set(Some("c"), Provider::SevenTv, set.into_iter().map(|(n, e)| (n.into(), e)).collect());
  res
}

#[test]
fn an_emote_smaller_than_the_row_is_asked_for_at_its_own_height() {
  let mut res = native_room(1.0);
  let got = asked(&mut res, &said("hi tiny wide tall none"));
  let at = |n: &str| got.iter().find(|g| g.0.contains(n)).map(|g| g.1);
  assert_eq!((at("tiny"), at("wide"), at("tall"), at("none")), (Some(20), Some(32), Some(32), Some(32)), "{got:?}");
  // the row keeps its height: only the picture is smaller, it sits centred in its slot
  assert_eq!(slots(&mut res, "hi tiny"), [(20.0, 32.0)]);
  assert_eq!(slots(&mut res, "hi wide tall"), [(41.0, 32.0), (32.0, 32.0)]);
}

#[test]
fn a_small_emote_on_a_big_line_is_twice_its_own_height() {
  // a big line doubles the height: 20 -> 40, a full-row emote -> 64
  let mut res = native_room(1.0);
  res.look.big_lines = true;
  let big = asked(&mut res, &said("tiny"));
  assert_eq!(big.iter().map(|g| g.1).collect::<Vec<_>>(), [40], "{big:?}");
  let big = asked(&mut res, &said("tall"));
  assert_eq!(big.iter().map(|g| g.1).collect::<Vec<_>>(), [64], "{big:?}");
}

#[test]
fn the_native_height_is_the_row_s_at_the_cap_and_never_taller() {
  use super::words::native_px;
  assert_eq!(native_px(32, (20, 20)), 20);
  assert_eq!(native_px(32, (27, 28)), 28);
  assert_eq!(native_px(32, (41, 32)), 32);
  assert_eq!(native_px(32, (128, 128)), 32);
  assert_eq!(native_px(32, (0, 0)), 32);
  assert_eq!(native_px(64, (20, 20)), 40);
  assert_eq!(native_px(128, (20, 20)), 80);
  assert_eq!(native_px(32, (96, 1)), 1);
  assert_eq!(native_px(32, (1, 1)), 1);
}
