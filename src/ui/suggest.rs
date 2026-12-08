// what floats over the chat just above the message box: the tab cycle's tooltip ("2/14 PogU · channel ·
// 7tv users") and the `:` `@` `/` lists, boxed in a 1px white border on black
use super::canvas::{Canvas, Rect};
use super::chat_view::blit_layer;
use super::text::{Ink, Span, Text};
use super::theme;
use crate::images::{Images, ImgId};

pub fn tip(c: &mut Canvas, text: &mut Text, input: Rect, s: &str) -> Rect {
  let line = text.line_px as i32;
  let l = text.layout(s, &[], &[], (input.w as f32 - 2.0 * theme::PAD_X - 2.0).max(1.0));
  let w = ((l.full_width() + 2.0 * theme::PAD_X).ceil() as i32 + 2).min(input.w);
  let r = Rect::new(input.x, input.y - line - 2, w, line + 2);
  c.fill(r, theme::WHITE);
  let inner = Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
  c.fill(inner, theme::BLACK);
  text.draw(&l, c, inner.x as f32 + theme::PAD_X, inner.y as f32, inner, |_, _| {});
  r
}

// one row of a suggestion list: an emote's picture, or a person in their color, or a command with
// its arguments and what it does (dim, the description pushed right). an emote's row ends in one letter: who
// sees it if it is sent from here (law::mark)
pub struct Row<'a> {
  pub img: Option<ImgId>,
  pub name: &'a str,
  pub ink: u32,
  pub bold: bool,
  pub args: &'a str,
  pub desc: &'a str,
  pub mark: Option<char>,
}

// the ext's list caps at 280px tall
const MAX_H: u16 = 280;
const PREVIEW: u16 = 22;
// the most lines a command's words take under its name
const MAX_DESC_LINES: usize = 3;

// the list right above the box, as wide as it, never above `top`; the picked row is reversed and kept in
// view (the row under the pointer, if any, is the reversed one instead). returns the painted rect and each shown row's (index, rect) for clicks
pub fn list(
  c: &mut Canvas,
  text: &mut Text,
  images: &mut Images,
  input: Rect,
  top: i32,
  rows: &[Row],
  (sel, hot): (usize, Option<usize>),
) -> (Rect, Vec<(usize, Rect)>) {
  let rh = (text.line_px as i32).max(images.px(PREVIEW) as i32 + 2);
  let room = (input.y - top - 2).min(images.px(MAX_H) as i32);
  // a command whose words do not fit beside it takes a second line for them, under its name, so they are read
  // whole at any window width (a row with a picture or no words stays one line)
  let wide = |text: &mut Text, row: &Row| -> Option<Vec<String>> {
    if row.desc.is_empty() {
      return None;
    }
    let pic = if row.img.is_some() { (rh - 2) * 2 + theme::PAD_X as i32 } else { 0 };
    let mut s = String::from(row.name);
    if !row.args.is_empty() {
      s.push(' ');
      s.push_str(row.args);
    }
    let left = theme::PAD_X * 3.0 + pic as f32 + text.layout(&s, &[], &[], f32::MAX).full_width();
    let d = text.layout(row.desc, &[], &[], f32::MAX).full_width();
    if left + d <= (input.w - 2) as f32 - theme::PAD_X {
      return None;
    }
    // under the name, indented: wrapped in the room that leaves (three lines at most, then …)
    let width = ((input.w - 2) as f32 - theme::PAD_X * 4.0).max(1.0);
    let l = text.layout(row.desc, &[], &[], width);
    let mut lines: Vec<String> = l.lines().map(|x| row.desc[x.text_range()].trim().to_owned()).collect();
    if lines.len() > MAX_DESC_LINES {
      lines.truncate(MAX_DESC_LINES);
      let last = lines.pop().unwrap_or_default();
      lines.push(text.elide(&format!("{last} …"), width as i32));
    }
    Some(lines)
  };
  let two: Vec<Option<Vec<String>>> = rows.iter().map(|r| wide(text, r)).collect();
  let line_px = text.line_px as i32;
  let tall = |k: usize| rh + two[k].as_ref().map_or(0, |l| l.len() as i32 * line_px);
  // the window over the rows: the picked one at its bottom edge at the latest, then as many more as fit
  let mut first = 0;
  while first < sel && (first..=sel).map(tall).sum::<i32>() > room {
    first += 1;
  }
  let mut shown = 0;
  let mut used = 0;
  for k in first..rows.len() {
    if shown > 0 && used + tall(k) > room {
      break;
    }
    used += tall(k);
    shown += 1;
  }
  // the last page is full: pull the window up while rows above still fit
  while first > 0 && used + tall(first - 1) <= room {
    first -= 1;
    used += tall(first);
    shown += 1;
  }
  let h = used + 2;
  let r = Rect::new(input.x, input.y - h, input.w, h);
  c.fill(r, theme::WHITE);
  c.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), theme::BLACK);
  let mut hits = Vec::with_capacity(shown);
  let mut y = r.y + 1;
  for (k, row) in rows.iter().enumerate().skip(first).take(shown) {
    let rh = tall(k);
    let cell = Rect::new(r.x + 1, y, r.w - 2, rh);
    y += rh;
    let on = k == hot.unwrap_or(sel);
    if on {
      c.fill(cell, theme::WHITE);
    }
    let fg = |ink| if on { theme::BLACK } else { ink };
    let one = (text.line_px as i32).max(images.px(PREVIEW) as i32 + 2);
    let mut x = cell.x as f32 + theme::PAD_X;
    if let Some(id) = row.img {
      let ph = one - 2;
      let pw = ph * 2;
      if let Some((f, w, h, _)) = images.frame(id) {
        let dw = ((w as i32 * ph) / h.max(1) as i32).clamp(1, pw);
        let dh = ((h as i32 * dw) / w.max(1) as i32).clamp(1, ph);
        let slot = Rect::new(x as i32, cell.y + 1, dw, ph);
        blit_layer(c, &f.rgba, (w, h), (dw, dh), slot, cell);
        x += dw as f32;
      } else {
        x += ph as f32;
      }
      x += theme::PAD_X;
    }
    let mut s = String::from(row.name);
    let mut spans = vec![Span { range: 0..s.len(), ink: Ink(fg(row.ink)), bold: row.bold }];
    if !row.args.is_empty() {
      let a = s.len() + 1;
      s.push(' ');
      s.push_str(row.args);
      spans.push(Span { range: a..s.len(), ink: Ink(fg(theme::DIM)), bold: false });
    }
    let ty = cell.y as f32 + (one as f32 - text.line_px) / 2.0;
    let l = text.layout(&s, &spans, &[], f32::MAX);
    text.draw(&l, c, x, ty, cell, |_, _| {});
    // what the command does: beside it when it fits, else on the line under it (dim, indented past the name)
    if !row.desc.is_empty() {
      let span = [Span { range: 0..row.desc.len(), ink: Ink(fg(theme::DIM)), bold: false }];
      let d = text.layout(row.desc, &span, &[], f32::MAX);
      if let Some(lines) = &two[k] {
        let dx = cell.x as f32 + theme::PAD_X * 3.0;
        for (i, part) in lines.iter().enumerate() {
          let span = [Span { range: 0..part.len(), ink: Ink(fg(theme::DIM)), bold: false }];
          let l = text.layout(part, &span, &[], f32::MAX);
          text.draw(&l, c, dx, (cell.y + one + i as i32 * line_px) as f32, cell, |_, _| {});
        }
      } else {
        let dx = cell.right() as f32 - theme::PAD_X - d.full_width();
        text.draw(&d, c, dx, ty, cell, |_, _| {});
      }
    }
    // white on black at the right end, reversed with the row when it is the pick
    if let Some(m) = row.mark {
      let s = m.to_string();
      let span = [Span { range: 0..s.len(), ink: Ink(fg(theme::WHITE)), bold: true }];
      let l = text.layout(&s, &span, &[], f32::MAX);
      text.draw(&l, c, cell.right() as f32 - theme::PAD_X - l.full_width(), ty, cell, |_, _| {});
    }
    hits.push((k, cell));
  }
  (r, hits)
}

#[cfg(test)]
mod tests {
  use super::*;

  // a narrow window: the command's description ends in … inside the box instead of running to its edge
  #[test]
  fn a_long_description_stays_off_the_boxs_edge() {
    let mut c = Canvas::new(300, 200);
    c.fill(c.bounds(), theme::BLACK);
    let mut t = Text::new(1.0);
    let mut im = Images::new(1.0);
    let rows = [
      Row {
        img: None,
        name: "/dm",
        ink: theme::WHITE,
        bold: false,
        args: "<user> [text]",
        desc: "mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm",
        mark: None,
      },
      Row {
        img: None,
        name: "/r",
        ink: theme::WHITE,
        bold: false,
        args: "<text>",
        desc: "answer the last whisper or dm",
        mark: None,
      },
    ];
    let (_, hits) = list(&mut c, &mut t, &mut im, Rect::new(0, 190, 300, 10), 0, &rows, (1, None));
    let cell = hits[0].1;
    for y in cell.y..cell.bottom() {
      for x in (cell.right() - theme::PAD_X as i32 + 1)..(cell.right() - 1) {
        assert_eq!(c.px[(y * c.w + x) as usize], theme::BLACK, "text reached the edge at {x},{y}");
      }
    }
  }

  // a command whose words don't fit beside it keeps them: they go on the line under its name (no … at 300px),
  // a short one stays one line, and the pick stays on view among rows of different heights
  #[test]
  fn long_words_take_a_second_line_and_the_pick_stays_in_view() {
    let mut c = Canvas::new(300, 400);
    c.fill(c.bounds(), theme::BLACK);
    let mut t = Text::new(1.0);
    let mut im = Images::new(1.0);
    let line = t.line_px as i32;
    let long = "heatsync dm, needs a follow back from them";
    let mk =
      |name, desc| Row { img: None, name, ink: theme::WHITE, bold: false, args: "<user> [text]", desc, mark: None };
    let rows: Vec<Row> = (0..8).map(|i| if i % 2 == 0 { mk("/dm", long) } else { mk("/w", "whisper") }).collect();
    let input = Rect::new(0, 390, 300, 10);
    let (r, hits) = list(&mut c, &mut t, &mut im, input, 0, &rows, (0, None));
    let one = hits[1].1.h;
    assert!(
      one >= line && hits[0].1.h >= one + line,
      "the long one has its words on lines under it, the short one stays one"
    );
    assert_eq!(r.h, hits.iter().map(|h| h.1.h).sum::<i32>() + 2);
    // the whole second line is drawn, to the last word's end (not cut)
    let cell = hits[0].1;
    assert!(
      (cell.y + one..cell.bottom())
        .any(|y| (cell.x..cell.right()).any(|x| c.px[(y * 300 + x) as usize] != theme::BLACK))
    );
    // a small room: the picked row is still among those shown
    for sel in 0..rows.len() {
      let mut c = Canvas::new(300, 400);
      let (_, hits) = list(&mut c, &mut t, &mut im, Rect::new(0, 100, 300, 10), 40, &rows, (sel, None));
      assert!(hits.iter().any(|h| h.0 == sel), "row {sel} is shown");
    }
  }
}
