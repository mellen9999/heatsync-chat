// small keyboard-and-mouse menu drawn over the chat. square, 1px white border on black;
// the active row is reversed (white bg, black text). no motion
use super::canvas::{Canvas, Rect};
use super::input_bar::underline_in;
use super::scrollbar::{self, Bar};
use super::text::{Ink, Span, Text};
use super::theme;

const PAD: i32 = 6;

pub struct Menu<T> {
  pub items: Vec<(T, String)>,
  pub at: usize,
  // a dim line above the rows that says what they act on; never selectable
  head: Option<String>,
  // dim words under the rows (wrapped to the menu), for what the choice means; never selectable
  foot: Option<String>,
  // lines the foot took when last drawn
  foot_h: i32,
  // where it was asked for (window px), clamped into view when drawn
  anchor: (i32, i32),
  rect: Rect,
  // a menu taller than its room scrolls its rows: px hidden above, the most that can hide (set by the last
  // draw), and whether a key moved the pick since (only a key brings its row into view: a pointer resting
  // on a cut row must not scroll it, or the next cut row slides under it and the menu runs by itself)
  scroll: i32,
  max_scroll: i32,
  reveal: bool,
  // the letter that runs a row (the ext card's underlined key): drawn underlined in the row's words, and only
  // answers while the words have it
  hot: Option<fn(&T) -> Option<char>>,
  // the colour of a row's action (app/menuink.rs): its words are bold in it. None for a row = drawn plain
  ink: Option<fn(&T) -> Option<u32>>,
  // a word in an action row that is not the action (the person's name): dim, not bold
  extra: Option<String>,
  // the scrollbar as last drawn (px), and whether the pointer is on its thumb
  pub bar: scrollbar::Slot,
}

// where `key` sits in `label`, case apart: the stretch to underline
fn key_at(label: &str, key: char) -> Option<std::ops::Range<usize>> {
  label.char_indices().find(|(_, c)| c.eq_ignore_ascii_case(&key)).map(|(i, c)| i..i + c.len_utf8())
}

impl<T: Copy> Menu<T> {
  pub fn new<L: Into<String>>(items: Vec<(T, L)>, anchor: (i32, i32)) -> Self {
    let items = items.into_iter().map(|(t, l)| (t, l.into())).collect();
    Self {
      items,
      at: 0,
      head: None,
      foot: None,
      foot_h: 0,
      anchor,
      rect: Rect::new(0, 0, 0, 0),
      scroll: 0,
      max_scroll: 0,
      reveal: false,
      hot: None,
      ink: None,
      extra: None,
      bar: Default::default(),
    }
  }

  // rows whose action has a colour: the action's words are bold in it
  pub fn inked(mut self, ink: fn(&T) -> Option<u32>) -> Self {
    self.ink = Some(ink);
    self
  }

  // the name an action row can carry: drawn dim and not bold, so the action's word leads
  pub fn naming(mut self, who: impl Into<String>) -> Self {
    self.extra = Some(who.into()).filter(|w| !w.is_empty());
    self
  }

  // a row's words as spans. an action row is bold in its colour and the name in it is dim; the row under
  // the pick is one plate (bg ink on fg), whatever its action; a row with no action is as it always was
  fn spans(&self, i: usize, on: bool) -> Vec<Span> {
    let (t, label) = &self.items[i];
    let base = if on { theme::bg() } else { theme::fg() };
    let Some(tint) = self.ink.and_then(|f| f(t)) else {
      return vec![Span { range: 0..label.len(), ink: Ink(base), bold: false }];
    };
    let ink = if on { base } else { tint };
    // the name sits where the words put it: last when the row ends with it, else its first place
    let name = self.extra.as_deref().and_then(|n| {
      let at = if label.ends_with(n) { label.rfind(n) } else { label.find(n) };
      at.map(|at| at..at + n.len())
    });
    let Some(n) = name else {
      return vec![Span { range: 0..label.len(), ink: Ink(ink), bold: true }];
    };
    let quiet = if on { base } else { theme::dim() };
    [(0..n.start, ink, true), (n.clone(), quiet, false), (n.end..label.len(), ink, true)]
      .into_iter()
      .filter(|(r, ..)| !r.is_empty())
      .map(|(range, ink, bold)| Span { range, ink: Ink(ink), bold })
      .collect()
  }

  // rows that name their own key
  pub fn hotkeys(mut self, hot: fn(&T) -> Option<char>) -> Self {
    self.hot = Some(hot);
    self
  }

  // the row `key` runs: one whose key it is and whose words show it underlined
  pub fn key_row(&self, key: char) -> Option<usize> {
    let hot = self.hot?;
    self
      .items
      .iter()
      .position(|(t, l)| hot(t).is_some_and(|k| k.eq_ignore_ascii_case(&key)) && key_at(l, key).is_some())
  }

  pub fn anchor_to(&mut self, at: (i32, i32)) {
    self.anchor = at;
  }

  #[cfg(test)]
  pub fn head(&self) -> Option<&str> {
    self.head.as_deref()
  }

  pub fn titled(mut self, head: impl Into<String>) -> Self {
    self.head = Some(head.into());
    self
  }

  // dim words under the rows, wrapped to the menu's width (at most ~36 cells wide when the rows are narrower)
  pub fn noted(mut self, foot: impl Into<String>) -> Self {
    self.foot = Some(foot.into());
    self
  }

  pub fn step(&mut self, by: i32) {
    let n = self.items.len() as i32;
    if n > 0 {
      self.go((self.at as i32 + by).rem_euclid(n) as usize);
    }
  }

  // a key picks this row: it is brought into view at the next draw
  pub fn go(&mut self, i: usize) {
    self.at = i;
    self.reveal = true;
  }

  // the wheel over the menu: px > 0 moves toward the first row. true when the menu took it (it can scroll)
  pub fn wheel(&mut self, x: i32, y: i32, px: i32) -> bool {
    if self.max_scroll == 0 || !self.rect.contains(x, y) {
      return false;
    }
    self.pan(px);
    true
  }

  // move the rows by `px` (> 0 toward the first row): the wheel's way, and the scrollbar's
  pub fn pan(&mut self, px: i32) {
    self.scroll = (self.scroll - px).clamp(0, self.max_scroll);
  }

  // how far the rows are scrolled
  pub fn offset(&self) -> i32 {
    self.scroll
  }

  pub fn chosen(&self) -> Option<T> {
    self.items.get(self.at).map(|i| i.0)
  }

  // the row under a pointer position, if any
  pub fn row_at(&self, x: i32, y: i32, line: i32) -> Option<usize> {
    if !self.rect.contains(x, y) {
      return None;
    }
    let top = self.rect.y + 1 + if self.head.is_some() { line } else { 0 };
    let i = usize::try_from((y - top + self.scroll).div_euclid(line.max(1))).ok()?;
    (y >= top && y < self.rect.bottom() - 1 - self.foot_h && i < self.items.len()).then_some(i)
  }

  pub fn draw(&mut self, c: &mut Canvas, text: &mut Text, bounds: Rect) -> Rect {
    let line = text.line_px as i32;
    // rows are measured as they are drawn (a bold word can be wider), the head as plain words
    let rows_w = (0..self.items.len())
      .map(|i| text.layout(&self.items[i].1, &self.spans(i, false), &[], 1000.0).full_width().ceil() as i32)
      .max()
      .unwrap_or(0);
    let head_w = self.head.as_deref().map_or(0, |h| text.layout(h, &[], &[], 1000.0).full_width().ceil() as i32);
    let mut w = rows_w.max(head_w) + 2 * PAD + 2;
    // a foot widens a narrow menu up to ~36 cells (never past the room), then wraps within it
    let mut foot_lines = Vec::new();
    if let Some(foot) = &self.foot {
      let em = text.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
      w = w.max((36 * em + 2 * PAD + 2).min(bounds.w));
      let l = text.layout(foot, &[], &[], (w - 2 * PAD - 2) as f32);
      foot_lines = l.lines().map(|x| foot[x.text_range()].trim().to_owned()).collect();
    }
    self.foot_h = foot_lines.len() as i32 * line;
    let head_h = if self.head.is_some() { line } else { 0 };
    let rows_h = line * self.items.len() as i32;
    let h = (rows_h + head_h + self.foot_h + 2).min(bounds.h.max(0));
    let view_h = (h - head_h - self.foot_h - 2).max(0);
    self.max_scroll = (rows_h - view_h).max(0);
    // a menu that scrolls grows by the scrollbar's lane, so the bar never sits on a row's words
    let lane = if self.max_scroll > 0 { scrollbar::lane(line) } else { 0 };
    let w = (w + lane).min(bounds.w);
    if self.reveal {
      self.reveal = false;
      let (top, bottom) = (self.at as i32 * line, (self.at as i32 + 1) * line);
      if top < self.scroll {
        self.scroll = top;
      } else if bottom > self.scroll + view_h {
        self.scroll = bottom - view_h;
      }
    }
    self.scroll = self.scroll.clamp(0, self.max_scroll);
    let x = self.anchor.0.min(bounds.right() - w).max(bounds.x);
    let y = self.anchor.1.min(bounds.bottom() - h).max(bounds.y);
    let r = Rect::new(x, y, w, h);
    self.rect = r;
    c.fill(r, theme::fg());
    c.fill(Rect::new(x + 1, y + 1, w - 2, h - 2), theme::bg());
    if let Some(head) = &self.head {
      let l = text.layout(head, &[Span { range: 0..head.len(), ink: Ink(theme::dim()), bold: false }], &[], 1000.0);
      let row = Rect::new(x + 1, y + 1, w - 2, line);
      text.draw(&l, c, (row.x + PAD) as f32, row.y as f32, row, |_, _| {});
    }
    let view = Rect::new(x + 1, y + 1 + head_h, w - 2 - lane, view_h);
    self.bar.bar = Bar::new(Rect::new(view.right(), view.y, lane, view_h), rows_h, view_h, self.scroll);
    for (i, words) in foot_lines.iter().enumerate() {
      let l = text.layout(words, &[Span { range: 0..words.len(), ink: Ink(theme::dim()), bold: false }], &[], 1000.0);
      let row = Rect::new(x + 1, view.bottom() + i as i32 * line, w - 2, line);
      text.draw(
        &l,
        c,
        (row.x + PAD) as f32,
        row.y as f32,
        row.intersect(Rect::new(x + 1, y + 1, w - 2, h - 2)),
        |_, _| {},
      );
    }
    for (i, (_, label)) in self.items.iter().enumerate() {
      let full = Rect::new(x + 1, view.y + i as i32 * line - self.scroll, view.w, line);
      let row = full.intersect(view);
      if row.is_empty() {
        continue;
      }
      let on = i == self.at;
      if on {
        c.fill(row, theme::fg());
      }
      let spans = self.spans(i, on);
      // the hot letter's underline wears the ink of the words it sits in
      let ink = spans.first().map_or(theme::fg(), |s| s.ink.0);
      let l = text.layout(label, &spans, &[], 1000.0);
      text.draw(&l, c, (full.x + PAD) as f32, full.y as f32, row, |_, _| {});
      if let Some(u) = self.hot.and_then(|h| h(&self.items[i].0)).and_then(|k| key_at(label, k)) {
        underline_in(c, &l, u, (full.x + PAD) as f32, full.y as f32, row, ink);
      }
    }
    if let Some(b) = &self.bar.bar {
      scrollbar::draw(c, b, self.bar.hot);
    }
    r
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // a note under the rows wraps inside the menu, is drawn dim, and is not a row
  #[test]
  fn a_note_under_the_rows_wraps_and_is_not_a_row() {
    use crate::ui::text::Text;
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    let note = "a heatsync login adds dms, mention rules and youtube sending, and keeps your emotes, settings and follows on every device";
    let mut m = Menu::new(vec![(1, "twitch"), (2, "kick")], (0, 0)).noted(note);
    let mut c = Canvas::new(420, 300);
    let r = m.draw(&mut c, &mut text, Rect::new(0, 0, 420, 300));
    assert!(r.w <= 420 && r.h > 2 * line + 2 + line, "the note took lines: {}", r.h);
    assert_eq!(m.row_at(r.x + 5, r.y + 1, line), Some(0));
    assert_eq!(m.row_at(r.x + 5, r.y + 1 + line, line), Some(1));
    assert_eq!(m.row_at(r.x + 5, r.y + 1 + 2 * line + 2, line), None, "the note is not pickable");
    // dim ink was drawn under the rows
    let under = (r.y + 2 * line + 2..r.bottom() - 1)
      .any(|y| (r.x..r.right()).any(|x| c.px[(y * 420 + x) as usize] != theme::bg()));
    assert!(under);
  }

  // an action row is bold in its colour and the name in it is dim; the picked row is one plate; a row with no
  // action is as it always was
  #[test]
  fn an_action_row_is_bold_in_its_colour_and_its_name_is_dim() {
    fn ink(t: &i32) -> Option<u32> {
      (*t == 1).then(theme::blue)
    }
    let m = Menu::new(vec![(1, "filter to bob"), (2, "plain"), (1, "bob’s paint"), (1, "reply")], (0, 0))
      .inked(ink)
      .naming("bob");
    let got = |i, on| m.spans(i, on).into_iter().map(|s| (s.range, s.ink.0, s.bold)).collect::<Vec<_>>();
    assert_eq!(got(0, false), [(0..10, theme::blue(), true), (10..13, theme::dim(), false)]);
    assert_eq!(got(1, false), [(0..5, theme::fg(), false)]);
    assert_eq!(got(2, false), [(0..3, theme::dim(), false), (3..13, theme::blue(), true)]);
    assert_eq!(got(3, false), [(0..5, theme::blue(), true)]);
    // under the pick every ink is the plate's, and the action's word stays bold
    assert_eq!(got(0, true), [(0..10, theme::bg(), true), (10..13, theme::bg(), false)]);
    assert_eq!(got(1, true), [(0..5, theme::bg(), false)]);
    // no name given: the whole row is the action
    let m = Menu::new(vec![(1, "filter to bob")], (0, 0)).inked(ink).naming("");
    assert_eq!(m.spans(0, false).len(), 1);
  }

  // the blue of an action row reaches the canvas, and the picked row is black on white with none of it
  #[test]
  fn an_action_rows_colour_is_drawn() {
    use crate::ui::text::Text;
    fn ink(_: &i32) -> Option<u32> {
      Some(theme::blue())
    }
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    let mut m = Menu::new(vec![(1, "reply"), (2, "reply")], (0, 0)).inked(ink);
    let mut c = Canvas::new(200, 120);
    let r = m.draw(&mut c, &mut text, Rect::new(0, 0, 200, 120));
    let row = |i: i32| {
      let (y0, y1) = (r.y + 1 + i * line, r.y + 1 + (i + 1) * line);
      (y0..y1)
        .flat_map(|y| (r.x + 1..r.right() - 1).map(move |x| (x, y)))
        .map(|(x, y)| c.px[(y * 200 + x) as usize])
        .collect::<Vec<_>>()
    };
    // row 0 is the pick: only the plate's two inks (and the blends between them), never blue
    assert!(row(0).iter().all(|p| *p != theme::blue()), "the picked row gave up its colour");
    assert!(row(0).contains(&theme::fg()));
    assert!(row(1).contains(&theme::blue()), "the other row is drawn in its action's colour");
  }

  #[test]
  fn steps_wrap_and_rows_map() {
    let mut m = Menu::new(vec![(1, "a"), (2, "b"), (3, "c")], (0, 0));
    assert_eq!(m.chosen(), Some(1));
    m.step(-1);
    assert_eq!(m.chosen(), Some(3));
    m.step(1);
    assert_eq!(m.chosen(), Some(1));
    m.rect = Rect::new(10, 10, 50, 62);
    assert_eq!(m.row_at(20, 11, 20), Some(0));
    assert_eq!(m.row_at(20, 51, 20), Some(2));
    assert_eq!(m.row_at(5, 11, 20), None);
  }

  // a menu of 10 rows in a room that shows 4: capped, scrolls by wheel, keys keep their row in view, the
  // pointer never moves it
  #[test]
  fn a_menu_taller_than_its_room_scrolls() {
    use crate::ui::text::Text;
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    let rows: Vec<_> = (0..10).map(|i| (i, format!("row {i}"))).collect();
    let mut m = Menu::new(rows, (10, 10));
    let mut c = Canvas::new(300, 400);
    let room = Rect::new(0, 0, 300, line * 4 + 2);
    let r = m.draw(&mut c, &mut text, room);
    assert_eq!(r.h, room.h, "capped to the room");
    assert!(m.wheel(r.x + 5, r.y + 5, -line * 3), "the wheel scrolls it");
    m.draw(&mut c, &mut text, room);
    assert_eq!(m.row_at(r.x + 5, r.y + 1, line), Some(3), "the first row on view is the fourth");
    assert!(!m.wheel(2000, 2000, -line), "off the menu is not its wheel");
    // a pointer's pick never scrolls it
    m.at = 9;
    m.draw(&mut c, &mut text, room);
    assert_eq!(m.row_at(r.x + 5, r.y + 1, line), Some(3));
    // a key's pick does
    m.step(0);
    m.draw(&mut c, &mut text, room);
    assert_eq!(m.row_at(r.x + 5, r.y + r.h - 3, line), Some(9), "the keyed row is the last on view");
    m.step(1);
    m.draw(&mut c, &mut text, room);
    assert_eq!(m.row_at(r.x + 5, r.y + 1, line), Some(0), "wrapping to row 0 scrolls back to the top");
    // a menu that fits never takes the wheel
    let mut small = Menu::new(vec![(1, "a")], (10, 10));
    let r = small.draw(&mut c, &mut text, Rect::new(0, 0, 300, 300));
    assert!(!small.wheel(r.x + 2, r.y + 2, line));
  }

  #[test]
  fn a_head_line_is_not_a_row() {
    let mut m = Menu::new(vec![(1, "a"), (2, "b")], (0, 0)).titled("who");
    m.rect = Rect::new(10, 10, 50, 62);
    assert_eq!(m.row_at(20, 15, 20), None);
    assert_eq!(m.row_at(20, 31, 20), Some(0));
    assert_eq!(m.row_at(20, 51, 20), Some(1));
  }

  // a menu taller than its room grows by the scrollbar's lane and shows a bar; one that fits shows none
  #[test]
  fn a_menu_taller_than_its_room_shows_a_bar_beside_its_rows() {
    use crate::ui::text::Text;
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    let rows = |n: usize| (0..n).map(|i| (i, format!("row {i}"))).collect::<Vec<_>>();
    let mut short = Menu::new(rows(3), (0, 0));
    let mut c = Canvas::new(300, 10 * line);
    let fit = short.draw(&mut c, &mut text, Rect::new(0, 0, 300, 10 * line));
    assert!(short.bar.bar.is_none());
    let mut long = Menu::new(rows(40), (0, 0));
    let r = long.draw(&mut c, &mut text, Rect::new(0, 0, 300, 10 * line));
    let b = long.bar.bar.expect("40 rows do not fit 10 lines");
    assert_eq!(r.h, 10 * line, "as tall as the room");
    assert_eq!(b.track.right(), r.right() - 1, "inside the border, on the right");
    assert!(r.w >= fit.w + b.track.w, "the lane is extra width, not taken from the words");
    assert_eq!(c.px[((b.thumb.y + 1) * 300 + b.thumb.x + 1) as usize], theme::dim());
    // the wheel and the bar move the same rows
    assert_eq!(long.offset(), 0);
    long.pan(-3 * line);
    assert_eq!(long.offset(), 3 * line);
    long.pan(-100_000);
    long.draw(&mut c, &mut text, Rect::new(0, 0, 300, 10 * line));
    assert_eq!(long.bar.bar.unwrap().thumb.bottom(), b.track.bottom());
  }
}
