//! text picked by dragging across lines: the point under the pointer, a range across lines, what it copies (each
//! emote as its name, invisible marks gone, a whole line as the hover copy button copies it), a pick that lives
//! while its lines scroll out of view, and how it draws

use super::layout::layout_row;
use super::select::{boxes, line_words};
use super::*;
use crate::emotes::{Emote, Provider};
use crate::ui::canvas::Canvas;

const PIC: &str = "https://cdn.7tv.app/emote/pic/1x.webp";
const LIFT: &str = "https://cdn.7tv.app/emote/lift/1x.webp";
const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None };
const AREA: Rect = Rect { x: 0, y: 0, w: 400, h: 100 };

fn said(nick: &str, body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = nick.into();
  m.nick = nick.into();
  m.body = body.into();
  m
}

// a room with `pic` (28×28) and an overlay `lift0` on it
fn room() -> Res {
  let mut res = Res::new(1.0);
  let e = |url: &str, w: u16, zero_width: bool| Emote { url: url.into(), w, h: 28, zero_width, season: None, cw: 0 };
  res.emotes.set(
    Some("c"),
    Provider::SevenTv,
    [("pic".into(), e(PIC, 28, false)), ("lift0".into(), e(LIFT, 84, true))].into(),
  );
  res
}

fn view(res: &mut Res, rows: &[(&str, &str)]) -> ChatView {
  let mut v = ChatView::new(500, "c".into());
  v.resize(400);
  v.glow = false;
  for (n, b) in rows {
    v.push(said(n, b));
  }
  let mut c = Canvas::new(400, 100);
  v.draw(&mut c, res, AREA, AREA);
  v
}

fn laid(res: &mut Res, m: &Message) -> Laid {
  layout_row(res, "c", m, 0, 400, NO_OPTS)
}

// the middle of the row `n` from the bottom (0 = newest)
fn y_of(res: &Res, n: i32) -> i32 {
  let line = res.text.line_px as i32;
  AREA.bottom() - line / 2 - n * line
}

const X0: i32 = MARK_W + 4;

#[test]
fn a_point_is_a_line_and_a_byte_of_its_text() {
  let mut res = room();
  let mut v = view(&mut res, &[("amy", "first words"), ("bob", "second words")]);
  let (y0, y1) = (y_of(&res, 0), y_of(&res, 1));
  let newest = v.rows.back().unwrap().seq;
  let p = v.pt_at(AREA, X0 + 1, y0, &mut res).unwrap();
  assert_eq!((p.seq, p.off), (newest, 0), "the left edge of the newest line");
  let p = v.pt_at(AREA, 399, y0, &mut res).unwrap();
  assert_eq!((p.seq, p.off), (newest, "bob: second words".len()), "the right edge is its end");
  let mid = v.pt_at(AREA, X0 + 5 * 8, y0, &mut res).unwrap();
  assert!((4..="bob: second words".len()).contains(&mid.off) && mid.off > 0, "inside the line: {}", mid.off);
  assert_eq!(v.pt_at(AREA, X0 + 1, y1, &mut res).unwrap().seq, newest - 1, "the line above");
}

#[test]
fn a_pointer_past_the_edges_reaches_the_ends_of_the_lines_there() {
  let mut res = room();
  let mut v = view(&mut res, &[("amy", "first words"), ("bob", "second words")]);
  let (first, last) = (v.rows[0].seq, v.rows[1].seq);
  // above the chat: the start of the topmost line (here the list is short, so its first line)
  let p = v.pt_at(AREA, 300, -30, &mut res).unwrap();
  assert_eq!((p.seq, p.off), (first, 0));
  // below it: the end of the bottom line
  let p = v.pt_at(AREA, 5, 500, &mut res).unwrap();
  assert_eq!((p.seq, p.off), (last, "bob: second words".len()));
}

#[test]
fn a_range_across_lines_is_first_to_last_whichever_way_it_was_dragged() {
  let mut res = room();
  let mut v = view(&mut res, &[("amy", "aaa"), ("bob", "bbb"), ("cat", "ccc")]);
  let (top, bot) = (y_of(&res, 2), y_of(&res, 0));
  assert!(v.pick_begin(AREA, 399, top, &mut res));
  v.pick_to(AREA, X0 + 1, bot, &mut res);
  let down = v.span().unwrap();
  assert!(v.pick_begin(AREA, X0 + 1, bot, &mut res));
  v.pick_to(AREA, 399, top, &mut res);
  assert_eq!(v.span().unwrap(), down, "the same stretch dragged the other way");
  assert_eq!((down.0.0, down.1.0), (0, 2), "from the first line to the last");
  // a click that never moved is no pick
  assert!(v.pick_begin(AREA, 50, top, &mut res));
  assert!(!v.picked(), "both ends on one spot is nothing");
}

#[test]
fn whole_lines_copy_the_way_the_hover_button_copies_them() {
  let mut res = room();
  let mut v = view(&mut res, &[("amy", "aaa aaa"), ("bob", "bbb pic bbb"), ("cat", "ccc")]);
  let (top, bot) = (y_of(&res, 2), y_of(&res, 0));
  v.pick_begin(AREA, 0, top, &mut res);
  v.pick_to(AREA, 399, bot, &mut res);
  assert_eq!(v.pick_text(&mut res).unwrap(), "amy: aaa aaa\nbob: bbb pic bbb\ncat: ccc");
}

#[test]
fn a_stretch_with_an_emote_copies_its_name() {
  let mut res = room();
  let m = said("bob", "hi pic gg lift0 end");
  let l = laid(&mut res, &m);
  assert_eq!(l.boxes.len(), 2, "two pictures (the overlay rides the base: pic, then lift0 on nothing)");
  let from = l.text.find("hi").unwrap();
  let words = line_words(&m, &l, from..l.text.len());
  assert!(words.starts_with("hi pic gg"), "{words:?}");
  assert!(words.contains("lift0") && words.ends_with("end"), "{words:?}");
  // not the nick, not the colon: just the stretch
  assert!(!words.contains("bob"));
  // only part of it: up to the emote, then the emote is outside
  let upto = l.at.iter().map(|a| a.0).min().unwrap();
  assert_eq!(line_words(&m, &l, from..upto).trim_end(), "hi");
}

#[test]
fn an_emoji_overlay_copies_as_typed() {
  let mut res = room();
  for body in ["hi 🔥 🌐0 end", "hi pic 🌐0 end", "hi pic lift0 🌐0 end", "hi 🌐0 🔥0 end", "hi 🌐0 lift0 end"]
  {
    let m = said("bob", body);
    let l = laid(&mut res, &m);
    let from = l.text.find("hi").unwrap();
    assert_eq!(line_words(&m, &l, from..l.text.len()), body, "a stretch");
    assert_eq!(line_words(&m, &l, 0..l.text.len()), format!("bob: {body}"), "the whole line");
  }
  // a modifier word is spent on its emote and not drawn: a stretch copies without it, beside an emoji overlay
  // as beside an emote overlay; the whole line is what was said
  for (body, drawn) in [("hi pic w! lift0 end", "hi pic lift0 end"), ("hi pic w! 🌐0 end", "hi pic 🌐0 end")] {
    let m = said("bob", body);
    let l = laid(&mut res, &m);
    let from = l.text.find("hi").unwrap();
    assert_eq!(line_words(&m, &l, from..l.text.len()), drawn, "{body}");
    assert_eq!(line_words(&m, &l, 0..l.text.len()), format!("bob: {body}"));
  }
  // alone, with nothing to sit on, it is only the emoji on screen, but the whole line is what was said
  let m = said("bob", "hi 🌐0 end");
  let l = laid(&mut res, &m);
  assert_eq!(line_words(&m, &l, 0..l.text.len()), "bob: hi 🌐0 end");
}

#[test]
fn an_overlay_on_an_emote_copies_both_names() {
  let mut res = room();
  let m = said("bob", "pic lift0");
  let l = laid(&mut res, &m);
  assert_eq!(l.boxes.len(), 1, "the overlay is part of the base's box");
  let from = l.text.find(' ').unwrap();
  let words = line_words(&m, &l, from..l.text.len());
  assert_eq!(words.trim(), "pic lift0");
}

#[test]
fn an_emote_at_the_end_of_a_line_is_in_a_pick_to_the_end() {
  let mut res = room();
  let m = said("bob", "gg pic");
  let l = laid(&mut res, &m);
  let from = l.text.find("gg").unwrap();
  assert_eq!(line_words(&m, &l, from..l.text.len()), "gg pic");
  // and it is highlighted, though no letter follows it to carry its box
  let b = boxes(&l, from..l.text.len());
  let (pic_w, _) = (28.0, 0);
  assert!(b.iter().any(|q| q[2] - q[0] >= pic_w), "a box as wide as the picture: {b:?}");
}

#[test]
fn invisible_marks_never_reach_a_copy() {
  let mut res = room();
  let m = said("bob", "hello\u{E0000} there\u{200B} you");
  let l = laid(&mut res, &m);
  let from = l.text.find("hello").unwrap();
  assert_eq!(line_words(&m, &l, from..l.text.len()), "hello there you");
  assert_eq!(line_words(&m, &l, 0..l.text.len()), "bob: hello there you", "a whole line too");
}

#[test]
fn a_whole_reply_line_copies_its_context_first() {
  let mut res = room();
  let mut m = said("bob", "yes");
  m.reply_to = Some("amy".into());
  m.reply_text = Some("is it good".into());
  let l = laid(&mut res, &m);
  let words = line_words(&m, &l, 0..l.text.len());
  assert!(words.starts_with('↪') && words.contains("@amy: is it good"), "{words:?}");
  assert!(words.ends_with("\nbob: yes"), "{words:?}");
  // the context line alone is a pick of its own
  let h = l.hdr.clone();
  assert!(line_words(&m, &l, h).contains("is it good"));
}

#[test]
fn a_system_line_copies_its_words() {
  let mut res = room();
  let mut m = Message::system(1, Platform::Twitch, "joined #fo_one");
  m.body = "joined #fo_one".into();
  let l = laid(&mut res, &m);
  assert_eq!(line_words(&m, &l, 0..l.text.len()), "joined #fo_one");
}

#[test]
fn a_pick_holds_while_its_lines_scroll_out_and_back() {
  let mut res = room();
  let rows: Vec<(String, String)> = (0..40).map(|n| (format!("u{n}"), format!("word{n}"))).collect();
  let rows: Vec<(&str, &str)> = rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
  let mut v = view(&mut res, &rows);
  let (top, bot) = (y_of(&res, 3), y_of(&res, 0));
  v.pick_begin(AREA, 0, top, &mut res);
  v.pick_to(AREA, 399, bot, &mut res);
  let before = v.pick_text(&mut res).unwrap();
  assert_eq!(before.lines().count(), 4);
  // scroll far up: the picked lines are long out of view, still picked
  v.scroll_by(600, &mut res);
  let mut c = Canvas::new(400, 100);
  v.draw(&mut c, &mut res, AREA, AREA);
  assert_eq!(v.pick_text(&mut res).unwrap(), before);
  v.scroll_to_bottom();
  v.draw(&mut c, &mut res, AREA, AREA);
  assert_eq!(v.pick_text(&mut res).unwrap(), before);
  // a pick whose line was trimmed away is nothing, not a crash
  v.clear();
  assert!(v.pick_text(&mut res).is_none());
}

#[test]
fn a_word_and_a_row_by_double_and_triple_click() {
  let mut res = room();
  let mut v = view(&mut res, &[("amy", "one two three")]);
  let y = y_of(&res, 0);
  // the nick's own word (the name plus its colon) is the first word of the line
  assert!(v.pick_word(AREA, X0 + 4, y, &mut res));
  assert_eq!(v.pick_text(&mut res).unwrap(), "amy:");
  assert!(v.pick_row(AREA, X0 + 4, y, &mut res));
  assert_eq!(v.pick_text(&mut res).unwrap(), "amy: one two three");
  assert!(v.pick_clear());
  assert!(!v.pick_clear());
}

#[test]
fn a_pick_draws_reversed_and_a_click_through_the_row_does_not() {
  let mut res = room();
  let mut v = view(&mut res, &[("amy", "one two three")]);
  let white = |v: &mut ChatView, res: &mut Res| {
    let mut c = Canvas::new(400, 100);
    v.draw(&mut c, res, AREA, AREA);
    c.inked(theme::fg())
  };
  let y = y_of(&res, 0);
  v.stale = true;
  let plain = white(&mut v, &mut res);
  v.pick_begin(AREA, 0, y, &mut res);
  v.pick_to(AREA, 399, y, &mut res);
  let picked = white(&mut v, &mut res);
  // white behind the whole line: far more white than the letters alone
  assert!(picked > plain * 3, "{plain} -> {picked}");
  // the pick and the whole-line pick never show together
  v.select_at(AREA, y, &mut res);
  v.stale = true;
  let mut c = Canvas::new(400, 100);
  v.draw(&mut c, &mut res, AREA, AREA);
  assert!(v.picked(), "the pick is kept; the picked row draws as it always did");
}
