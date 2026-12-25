// a full-width scrolling list over the chat, one row per line, one row picked: the settings screen
// and the key map. the picked row is reversed (white bg, black text); a switch shows as [on] / [off]
// with [on] reversed. square, no motion. the caller owns the lines and the state; this only draws
use super::canvas::{Canvas, Rect};
use super::scrollbar::{self, Bar};
use super::text::{Ink, Span, Text};
use super::theme;
use crate::i18n::t;

const PAD: i32 = 6;
// the most lines a footer tip may take (the longest tip, a 216-character command help, wraps to 6 at the default width)
const MAX_TIP_LINES: i32 = 7;

#[derive(Clone)]
pub enum L {
  Head(String),
  // a: the label (or the keys), b: the value (or what they do). pill: a switch and its state
  Row { a: String, b: String, pill: Option<bool> },
  // a row whose text is in an ink of its own (reversed to black when picked)
  Tint { a: String, b: String, ink: u32 },
}

#[derive(Default)]
pub struct State {
  // the picked line (always a Row once settled), the first line shown, and where rows were drawn
  pub at: usize,
  pub scroll: usize,
  hits: Vec<(Rect, usize)>,
  // the pick the view last made room for: the draw scrolls to the pick only when it is not this one, so only a
  // keyboard move (or a fresh screen) scrolls; the wheel and the pointer's own pick never do. None = not yet
  seen: Option<usize>,
  // the furthest the list can scroll (lines), as of the last draw
  max: usize,
  // wheel pixels not yet worth a line
  carry: i32,
  // the scrollbar as last drawn (in rows), and whether the pointer is on its thumb
  pub bar: scrollbar::Slot,
}

fn row(lines: &[L], i: usize) -> bool {
  matches!(lines.get(i), Some(L::Row { .. } | L::Tint { .. }))
}

impl State {
  // after the lines changed: land on a row, the nearest at or after `at`, else before it
  pub fn settle(&mut self, lines: &[L]) {
    self.at = self.at.min(lines.len().saturating_sub(1));
    if row(lines, self.at) {
      return;
    }
    let after = (self.at..lines.len()).find(|&i| row(lines, i));
    let before = (0..self.at).rev().find(|&i| row(lines, i));
    self.at = after.or(before).unwrap_or(0);
  }

  // move `by` rows, wrapping
  pub fn step(&mut self, lines: &[L], by: i32) {
    let rows: Vec<usize> = (0..lines.len()).filter(|&i| row(lines, i)).collect();
    if rows.is_empty() {
      return;
    }
    let cur = rows.iter().position(|&i| i == self.at).unwrap_or(0) as i32;
    self.at = rows[(cur + by).rem_euclid(rows.len() as i32) as usize];
  }

  pub fn first(&mut self, lines: &[L]) {
    self.at = 0;
    self.settle(lines);
  }

  pub fn last(&mut self, lines: &[L]) {
    self.at = lines.len().saturating_sub(1);
    self.settle(lines);
  }

  // the next draw scrolls to the pick even if it did not move (any key)
  pub fn reveal(&mut self) {
    self.seen = None;
  }

  // the pointer picks row `i`, which is on screen already: the view stays where it is
  pub fn point(&mut self, i: usize) {
    self.at = i;
    self.seen = Some(i);
  }

  // the wheel: `px` > 0 goes toward the top. moves the view, never the pick. `line` = px per line
  pub fn wheel(&mut self, px: i32, line: i32) {
    self.carry += px;
    let lines = self.carry / line.max(1);
    self.carry -= lines * line.max(1);
    let to = (self.scroll as i32 - lines).clamp(0, self.max as i32) as usize;
    if to != self.scroll {
      self.scroll = to;
      // the rows drawn are not where they were: no hit until the next draw says where they are now
      self.hits.clear();
    }
  }

  // a row the pointer is over
  pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
    self.hits.iter().find(|(r, _)| r.contains(x, y)).map(|h| h.1)
  }

  // move the pick `by` rows without wrapping (pages, wheel)
  pub fn shift(&mut self, lines: &[L], by: i32) {
    let rows: Vec<usize> = (0..lines.len()).filter(|&i| row(lines, i)).collect();
    if rows.is_empty() {
      return;
    }
    let cur = rows.iter().position(|&i| i == self.at).unwrap_or(0) as i32;
    self.at = rows[(cur + by).clamp(0, rows.len() as i32 - 1) as usize];
  }
}

pub struct View<'a> {
  pub title: &'a str,
  // a word drawn reversed right after the title (white bg, black text): `beta` beside the version. empty = none
  pub badge: &'a str,
  // the search box: typed text, whether it has the keys, what it says when empty, and the mark before
  // typed text (`/ `). None = no box
  pub search: Option<(&'a str, bool, &'a str, &'a str)>,
  // the picked stretch of that typed text (ctrl-a), drawn reversed
  pub pick: Option<std::ops::Range<usize>>,
  pub lines: &'a [L],
  // dim lines under the list: what the picked row does, and the keys
  pub tip: &'a str,
  pub keys: &'a str,
  // keys screens: where `b` starts, in columns. None = right-aligned values
  pub col: Option<usize>,
}

struct Ctx<'a> {
  c: &'a mut Canvas,
  text: &'a mut Text,
}

impl Ctx<'_> {
  fn put(&mut self, s: &str, x: i32, row: Rect, ink: u32, bold: bool) -> i32 {
    let l = self.text.layout(s, &[Span { range: 0..s.len(), ink: Ink(ink), bold }], &[], f32::MAX);
    self.text.draw(&l, self.c, x as f32, row.y as f32, row, |_, _| {});
    l.full_width().ceil() as i32
  }

  // `s` cut to `max` px of laid-out width with a `…`: a translated label can outrun its column
  fn fit(&mut self, s: &str, max: i32) -> String {
    self.text.elide(s, max.max(0))
  }

  fn width(&mut self, s: &str, bold: bool) -> i32 {
    let l = self.text.layout(s, &[Span { range: 0..s.len(), ink: Ink(theme::fg()), bold }], &[], f32::MAX);
    l.full_width().ceil() as i32
  }
}

pub fn draw(c: &mut Canvas, text: &mut Text, area: Rect, v: &View, st: &mut State) {
  c.fill(area, theme::bg());
  let line = text.line_px as i32;
  let em = text.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
  let mut cx = Ctx { c, text };
  // the footer: the picked row's tip wrapped, then the keys. two lines is the floor; a longer tip (a question
  // that ends "y resets · any other key keeps") takes the lines it needs from the list, never cut short
  let tip_l = cx.text.layout(
    v.tip,
    &[Span { range: 0..v.tip.len(), ink: Ink(theme::dim()), bold: false }],
    &[],
    (area.w - 2 * PAD) as f32,
  );
  // ... and never more than a third of the window, so a huge zoom still leaves a list to pick from
  let room = (area.h / line / 3).clamp(2, MAX_TIP_LINES);
  let tip_lines = (tip_l.lines().count() as i32).clamp(2, room);
  let foot = (tip_lines + 1) * line;
  // top row: title, then the search box
  let top = Rect::new(area.x, area.y, area.w, line);
  let mut x = area.x + PAD;
  let title = cx.fit(v.title, area.w * 2 / 3 - PAD);
  x += cx.put(&title, x, top, theme::fg(), true);
  if !v.badge.is_empty() {
    x += em;
    let w = cx.width(v.badge, false);
    cx.c.fill(Rect::new(x - em / 2, top.y, w + em, top.h), theme::fg());
    x += cx.put(v.badge, x, top, theme::bg(), false) + em / 2;
  }
  x += 2 * em;
  if let Some((q, typing, hint, mark)) = v.search {
    if q.is_empty() && !typing {
      let hint = cx.fit(hint, area.right() - x - PAD);
      cx.put(&hint, x, top, theme::dim(), false);
    } else {
      x += cx.put(mark, x, top, theme::dim(), false);
      let at = (x, top.y);
      let w = cx.text.width(q).ceil() as i32;
      super::form::put_picked(cx.c, cx.text, q, v.pick.clone(), at, theme::fg(), top);
      x += w;
      if typing {
        cx.put("█", x, top, theme::fg(), false);
      }
    }
  }
  // the list
  let body = Rect::new(area.x, area.y + line, area.w, (area.h - line - foot).max(line));
  let fit = ((body.h / line).max(1)) as usize;
  let n = v.lines.len();
  // keep the pick on screen, with its heading when it is the first row of a section
  let lead = if st.at > 0 && matches!(v.lines[st.at - 1], L::Head(_)) { st.at - 1 } else { st.at };
  if st.seen != Some(st.at) {
    if lead < st.scroll {
      st.scroll = lead;
    } else if st.at >= st.scroll + fit {
      st.scroll = st.at + 1 - fit;
    }
    st.seen = Some(st.at);
  }
  st.max = n.saturating_sub(fit);
  st.scroll = st.scroll.min(st.max);
  st.hits.clear();
  // the scrollbar takes its lane off the rows only while the list overflows: a row is one line whatever its width,
  // so nothing rewraps when it comes and goes
  let lane = if n > fit { scrollbar::lane(line).min(body.w) } else { 0 };
  let track = Rect::new(body.right() - lane, body.y, lane, body.h);
  st.bar.bar = Bar::new(track, n as i32, fit as i32, st.scroll as i32);
  for (k, l) in v.lines.iter().enumerate().skip(st.scroll).take(fit) {
    let r = Rect::new(body.x, body.y + (k - st.scroll) as i32 * line, body.w - lane, line);
    let (a, b, pill, ink) = match l {
      L::Head(h) => {
        let h = cx.fit(h, r.w - 2 * PAD);
        cx.put(&h, r.x + PAD, r, theme::fg(), true);
        continue;
      }
      L::Row { a, b, pill } => (a, b, *pill, theme::fg()),
      L::Tint { a, b, ink } => (a, b, None, *ink),
    };
    let sel = k == st.at;
    if sel {
      cx.c.fill(r, theme::fg());
    }
    st.hits.push((r, k));
    // a value in the right-hand column never takes the label's room: it gets what is left after the whole
    // label, cut with … and dropped when too little is left to read
    let b = if pill.is_none() && v.col.is_none() {
      let room = r.right() - PAD - em - (r.x + PAD + em + cx.width(a, false) + 2 * em);
      if room < 6 * em { String::new() } else { cx.fit(b, room) }
    } else {
      b.clone()
    };
    let b = &b;
    let dim = if ink == theme::fg() { theme::dim() } else { ink };
    let (fg, bg) = if sel { (theme::bg(), theme::fg()) } else { (ink, theme::bg()) };
    // the label keeps what the right-hand part (the pill, the value, or the value's column) leaves it
    let left = r.x + PAD + em;
    let right = match (pill, v.col) {
      (Some(on), _) => cx.width(if on { t("ui.sheet.on") } else { t("ui.sheet.off") }, false) + PAD + em,
      (None, Some(col)) => r.w - (PAD + em + col as i32 * em) + em,
      // (an empty value is not a cell wide: `width` of nothing still reads one cell, and the label lost it)
      (None, None) => (if b.is_empty() { 0 } else { cx.width(b, false) }) + PAD + em,
    };
    let a = cx.fit(a, r.right() - right - left);
    cx.put(&a, left, r, fg, false);
    match (pill, v.col) {
      (Some(on), _) => {
        let s = if on { t("ui.sheet.on") } else { t("ui.sheet.off") };
        let w = cx.width(s, false);
        let pr = Rect::new(r.right() - PAD - w, r.y, w, line);
        // on = reverse video; the picked row is already reversed, so there it flips back
        let (pfg, pbg) = match (on, sel) {
          (true, false) => (theme::bg(), theme::fg()),
          (true, true) => (theme::fg(), theme::bg()),
          (false, false) => (theme::dim(), bg),
          (false, true) => (theme::bg(), bg),
        };
        if pbg != bg {
          cx.c.fill(pr, pbg);
        }
        cx.put(s, pr.x, pr, pfg, false);
      }
      (None, Some(col)) => {
        let x = r.x + PAD + em + col as i32 * em;
        let b = cx.fit(b, r.right() - PAD - x);
        cx.put(&b, x, r, if sel { theme::bg() } else { dim }, false);
      }
      (None, None) => {
        let w = cx.width(b, false);
        cx.put(b, r.right() - PAD - w, r, if sel { theme::bg() } else { dim }, false);
      }
    }
  }
  if let Some(b) = &st.bar.bar {
    scrollbar::draw(cx.c, b, st.bar.hot);
  }
  // footer: the tip, then the keys
  let tip_r = Rect::new(area.x, area.bottom() - foot, area.w, tip_lines * line);
  cx.text.draw(&tip_l, cx.c, (tip_r.x + PAD) as f32, tip_r.y as f32, tip_r, |_, _| {});
  let keys_r = Rect::new(area.x, area.bottom() - line, area.w, line);
  let keys = cx.text.elide_keys(v.keys, area.w - 2 * PAD);
  cx.put(&keys, keys_r.x + PAD, keys_r, theme::dim(), false);
}

#[cfg(test)]
mod tests {
  use super::*;

  fn lines() -> Vec<L> {
    let r = |a: &str, p| L::Row { a: a.into(), b: String::new(), pill: p };
    vec![L::Head("one".into()), r("a", Some(true)), r("b", Some(false)), L::Head("two".into()), r("c", None)]
  }

  #[test]
  fn the_pick_only_lands_on_rows_and_wraps() {
    let l = lines();
    let mut s = State::default();
    s.settle(&l);
    assert_eq!(s.at, 1);
    s.step(&l, 1);
    assert_eq!(s.at, 2);
    s.step(&l, 1);
    assert_eq!(s.at, 4);
    s.step(&l, 1);
    assert_eq!(s.at, 1);
    s.step(&l, -1);
    assert_eq!(s.at, 4);
    s.at = 3;
    s.settle(&l);
    assert_eq!(s.at, 4);
    s.first(&l);
    assert_eq!(s.at, 1);
    s.last(&l);
    assert_eq!(s.at, 4);
    s.shift(&l, -9);
    assert_eq!(s.at, 1);
    s.shift(&l, 2);
    assert_eq!(s.at, 4);
    s.shift(&l, 5);
    assert_eq!(s.at, 4);
    // nothing to pick is fine
    let mut e = State::default();
    e.step(&[], 1);
    e.settle(&[]);
    assert_eq!(e.at, 0);
  }

  #[test]
  fn it_draws_rows_square_and_answers_clicks() {
    let mut text = Text::new(1.0);
    let mut c = Canvas::new(400, 300);
    let area = Rect::new(0, 20, 400, 280);
    let l = lines();
    let mut s = State::default();
    s.settle(&l);
    let v = View {
      title: "settings",
      badge: "",
      search: Some(("", false, "/ search", "/ ")),
      pick: None,
      lines: &l,
      tip: "a tip",
      keys: "esc closes",
      col: None,
    };
    draw(&mut c, &mut text, area, &v, &mut s);
    let line = text.line_px as i32;
    // the picked row is white-on-black reversed: its left edge is white
    assert_eq!(c.px[((area.y + line + line / 2 + line) * 400 + 1) as usize], theme::fg());
    assert_eq!(s.hit(5, area.y + 2 * line + line / 2), Some(1));
    assert_eq!(s.hit(5, area.y + line + 2), None);
    assert_eq!(s.hit(5, area.y + 3 * line + 2), Some(2));
  }

  // a question that ends "y resets" is read to its end: the footer grows with the tip instead of cutting at two lines
  #[test]
  fn a_long_tip_takes_the_lines_it_needs() {
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    let ink_in = |c: &Canvas, y0: i32, y1: i32| {
      (y0..y1).flat_map(|y| (0..300).map(move |x| (x, y))).any(|(x, y)| c.px[(y * 300 + x) as usize] != theme::bg())
    };
    let shot = |text: &mut Text, tip: &str| {
      let v = View { title: "settings", badge: "", search: None, pick: None, lines: &[], tip, keys: "esc", col: None };
      let mut c = Canvas::new(300, 400);
      draw(&mut c, text, Rect::new(0, 0, 300, 400), &v, &mut State::default());
      c
    };
    let (short, long) = (shot(&mut text, "a tip"), shot(&mut text, "one\ntwo\nthree\nfour"));
    // four tip lines + the keys line sit under the list: the first tip line is the 5th from the bottom
    assert!(ink_in(&long, 400 - 5 * line, 400 - 4 * line), "the first of four tip lines is drawn");
    assert!(ink_in(&long, 400 - 2 * line, 400 - line), "and the last");
    assert!(!ink_in(&short, 400 - 5 * line, 400 - 4 * line), "a short tip leaves that room to the list");
  }

  // a label that fills the width exactly is drawn whole, not cut with a …
  #[test]
  fn a_label_that_exactly_fills_the_row_is_not_cut() {
    let mut text = Text::new(1.0);
    let em = text.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let adv = text.layout(&"0".repeat(40), &[], &[], f32::MAX).full_width() / 40.0;
    let w = 420;
    let cols = ((w - 12 - 2 * em) as f32 / adv).floor() as usize;
    let a = format!("{:6}{}", "", "x".repeat(cols - 6));
    let l = vec![L::Tint { a, b: String::new(), ink: theme::dim() }];
    let shot = |text: &mut Text, w: i32| {
      let v = View { title: "keys", badge: "", search: None, pick: None, lines: &l, tip: "", keys: "", col: None };
      let mut c = Canvas::new(w, 200);
      draw(&mut c, text, Rect::new(0, 0, w, 200), &v, &mut State::default());
      c
    };
    let (narrow, wide) = (shot(&mut text, w), shot(&mut text, 700));
    let line = text.line_px as i32;
    // the row under the title line: every pixel up to the right padding is what the wide screen drew
    for y in line..2 * line {
      for x in 0..(w - 12) {
        assert_eq!(narrow.px[(y * w + x) as usize], wide.px[(y * 700 + x) as usize], "x {x} y {y}: the label was cut");
      }
    }
  }

  // the version says beta: a badge right after the title, reversed (a white block with black letters in it)
  #[test]
  fn a_badge_is_a_reversed_block_after_the_title() {
    let mut text = Text::new(1.0);
    let shot = |text: &mut Text, badge: &'static str| {
      let v = View { title: "keys", badge, search: None, pick: None, lines: &[], tip: "", keys: "", col: None };
      let mut c = Canvas::new(300, 100);
      draw(&mut c, text, Rect::new(0, 0, 300, 100), &v, &mut State::default());
      c
    };
    let (bare, tagged) = (shot(&mut text, ""), shot(&mut text, "beta"));
    let line = text.line_px as i32;
    let on = |c: &Canvas, ink: u32| {
      (0..line)
        .flat_map(|y| (0..300).map(move |x| (x, y)))
        .filter(|&(x, y)| c.px[(y * 300 + x) as usize] == ink)
        .count()
    };
    assert!(on(&tagged, theme::fg()) > on(&bare, theme::fg()) + 4 * line as usize, "a white block was drawn");
    assert!(on(&tagged, theme::bg()) > 0 && on(&bare, theme::fg()) > 0);
  }

  // a narrow window: a long value (a file path) gives way, the label (what the row does) stays whole
  #[test]
  fn a_long_value_leaves_the_label_whole() {
    let mut text = Text::new(1.0);
    let mut shot = |long: bool| {
      let lines = [
        L::Row { a: "first".into(), b: String::new(), pill: None },
        L::Row {
          a: "export settings".into(),
          b: if long { "~/.config/heatsync-chat/heatsync-settings.json".into() } else { String::new() },
          pill: None,
        },
      ];
      let v =
        View { title: "settings", badge: "", search: None, pick: None, lines: &lines, tip: "", keys: "", col: None };
      let area = Rect::new(0, 0, 300, 200);
      let mut c = Canvas::new(300, 200);
      draw(&mut c, &mut text, area, &v, &mut State { at: 0, ..Default::default() });
      c
    };
    let (bare, long) = (shot(false), shot(true));
    let lw = text.layout("export settings", &[], &[], f32::MAX).full_width().ceil() as i32;
    let y = text.line_px as i32 * 2;
    // the columns the label fills read the same with or without a value beside it
    let diff = (y..y + text.line_px as i32)
      .flat_map(|y| (PAD..PAD + lw).map(move |x| (x, y)))
      .filter(|&(x, y)| bare.px[(y * 300 + x) as usize] != long.px[(y * 300 + x) as usize])
      .count();
    assert_eq!(diff, 0, "{diff} pixels of the label changed when a long value sat beside it");
  }

  // a list taller than its window gets the bar in its own lane, never under a row's words; one that fits gets none
  #[test]
  fn a_long_list_has_a_scrollbar_lane_and_a_short_one_none() {
    let mut text = Text::new(1.0);
    let rows = |n: usize| -> Vec<L> {
      (0..n).map(|i| L::Row { a: format!("row {i}"), b: "a value".into(), pill: None }).collect()
    };
    let shot = |text: &mut Text, l: &[L], st: &mut State| {
      let v = View { title: "settings", badge: "", search: None, pick: None, lines: l, tip: "", keys: "", col: None };
      let mut c = Canvas::new(300, 200);
      draw(&mut c, text, Rect::new(0, 0, 300, 200), &v, st);
      c
    };
    let (mut few, mut many) = (State::default(), State::default());
    let c = shot(&mut text, &rows(3), &mut few);
    assert!(few.bar.bar.is_none(), "it all fits: no bar");
    let line = text.line_px as i32;
    assert_eq!(c.px[((line + line / 2) * 300 + 299) as usize], theme::fg(), "no lane: the picked row runs to the edge");
    let l = rows(100);
    let c = shot(&mut text, &l, &mut many);
    let b = many.bar.bar.expect("overflowing");
    assert_eq!((b.track.w, b.track.right()), (6, 300), "a thin lane on the right edge");
    assert_eq!(b.thumb.y, b.track.y, "at the top");
    assert_eq!(c.px[((b.thumb.y + 2) * 300 + b.thumb.x + 2) as usize], theme::dim());
    assert_eq!(c.px[((b.track.bottom() - 2) * 300 + b.thumb.x + 2) as usize], theme::bg(), "the track is not drawn");
    // the picked row stops at the lane
    assert_eq!(c.px[((line + line / 2) * 300 + 293) as usize], theme::fg());

    // hot: white
    many.bar.hot = true;
    let c = shot(&mut text, &l, &mut many);
    assert_eq!(c.px[((b.thumb.y + 2) * 300 + b.thumb.x + 2) as usize], theme::fg());
    // scrolling moves the thumb; the end is the track's end
    many.wheel(-100_000, line);
    shot(&mut text, &l, &mut many);
    assert_eq!(many.bar.bar.unwrap().thumb.bottom(), b.track.bottom());
  }
}
