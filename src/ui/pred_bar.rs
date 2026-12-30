// the prediction banner, one row under the tabs (ext chat banner): `prediction` label, title and each
// outcome's share, then the countdown (or locked) and a × at the right. click the row to open the whole
// view, the × to close the banner (white on hover, like the other buttons)
use super::canvas::{Canvas, Rect};
use super::text::{Ink, Span, Text};
use super::theme;
use crate::model::pred::Banner;

// two cells of air each side: a press area of 24px and more at the default size
const HIDE: &str = "  ×  ";

fn hide_w(text: &mut Text) -> i32 {
  text.layout(HIDE, &[], &[], f32::MAX).width().ceil() as i32
}

// the × cell at the right end of the row
pub fn hide_rect(text: &mut Text, area: Rect) -> Rect {
  let w = hide_w(text);
  Rect::new(area.right() - w, area.y, w, area.h)
}

// the × cell: white on black, reversed while the pointer is on it. returns the cell
pub fn draw_hide(c: &mut Canvas, text: &mut Text, area: Rect, hover: bool) -> Rect {
  let hide = hide_rect(text, area);
  let (bg, ink) = if hover { (theme::fg(), theme::bg()) } else { (theme::bg(), theme::fg()) };
  c.fill(hide, bg);
  let x = text.layout(HIDE, &[Span { range: 0..HIDE.len(), ink: Ink(ink), bold: true }], &[], f32::MAX);
  text.draw(&x, c, hide.x as f32, hide.y as f32, hide, |_, _| {});
  hide
}

pub fn draw(c: &mut Canvas, text: &mut Text, area: Rect, b: &Banner, hover: bool) {
  c.fill(area, theme::bg());
  let hide = draw_hide(c, text, area, hover);
  let area = Rect::new(area.x, area.y, area.w - hide.w, area.h);
  let tail = format!(" {} ", b.tail);
  // locked and closing are the warnings; a running clock is plain
  // a countdown starts with a digit; `locked` and `closing` (in any language) are the words
  let ink = if b.tail.starts_with(|c: char| c.is_ascii_digit()) { theme::fg() } else { theme::yellow() };
  let t = text.layout(&tail, &[Span { range: 0..tail.len(), ink: Ink(ink), bold: true }], &[], f32::MAX);
  let w = t.full_width().ceil() as i32;
  let x = Rect::new(area.right() - w, area.y, w, area.h);
  text.draw(&t, c, x.x as f32, x.y as f32, x, |_, _| {});
  let label = crate::i18n::t("ui.pred.label");
  let s = format!("{label}{}", b.body);
  let l = text.layout(&s, &[Span { range: 0..label.len(), ink: Ink(theme::dim()), bold: false }], &[], f32::MAX);
  let clip = Rect::new(area.x, area.y, (area.w - w).max(0), area.h);
  text.draw(&l, c, area.x as f32 + theme::PAD_X, area.y as f32, clip, |_, _| {});
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_banner_paints_its_row_and_keeps_the_clock_at_the_right() {
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    let mut c = Canvas::new(300, 60);
    let area = Rect::new(0, 20, 300, line);
    let b = Banner { body: "a very long title ".repeat(30), tail: "locked".into() };
    draw(&mut c, &mut text, area, &b, false);
    let lit =
      |x0: i32, x1: i32| (area.y..area.bottom()).any(|y| (x0..x1).any(|x| c.px[(y * 300 + x) as usize] != theme::bg()));
    assert!(lit(0, 100), "the label and title paint");
    assert!(lit(250, 300), "the clock paints at the right edge");
    // the x is a real press target at the right end, inside the row
    let x = hide_rect(&mut text, area);
    assert!(x.w >= 24 && x.right() == 300 && x.h == line, "{x:?}");
    // nothing leaks out of the row
    assert!((0..300).all(|x| c.px[((area.bottom() + 1) * 300 + x) as usize] == theme::bg()));
    assert!((0..300).all(|x| c.px[((area.y - 1) * 300 + x) as usize] == theme::bg()));
  }
}
