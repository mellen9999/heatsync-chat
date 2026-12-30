// the pinned refusal, a strip right above the message box: why the line you sent did not go (a sign-in to send is
// missing), in the platform's own words, wrapped over at most three lines, with a × at the right. it stays until it is
// dismissed (the ×, a click on it, esc) or a send goes through, so a busy room cannot scroll it away
use super::canvas::{Canvas, Rect};
use super::pred_bar::{draw_hide, hide_rect};
use super::text::{Ink, Span, Text};
use super::theme;

// the most lines the strip takes: a translation runs longer than the english line
pub const MAX_LINES: i32 = 3;

// the strip's height for `words` in a window `w` wide: its wrapped lines, one to three
pub fn height(text: &mut Text, words: &str, w: i32) -> i32 {
  let line = text.line_px as i32;
  let room = (w - hide_rect(text, Rect::new(0, 0, w, line)).w - 2 * theme::PAD_X as i32).max(line) as f32;
  let h = text.layout(words, &[], &[], room).height().ceil() as i32;
  h.clamp(line, line * MAX_LINES)
}

// the words in the warning colour beside a × cell
pub fn draw(c: &mut Canvas, text: &mut Text, area: Rect, words: &str, hover: bool) {
  c.fill(area, theme::bg());
  let line = text.line_px as i32;
  let hide = draw_hide(c, text, Rect::new(area.x, area.y, area.w, line), hover);
  let room = Rect::new(area.x, area.y, area.w - hide.w, area.h);
  let l = text.layout(
    words,
    &[Span { range: 0..words.len(), ink: Ink(theme::yellow()), bold: false }],
    &[],
    (room.w - 2 * theme::PAD_X as i32).max(1) as f32,
  );
  text.draw(&l, c, room.x as f32 + theme::PAD_X, room.y as f32, room, |_, _| {});
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_short_refusal_is_one_line_and_a_long_one_wraps_but_never_past_three() {
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    assert_eq!(height(&mut text, "sign in to send", 420), line);
    let long = "sign in with twitch to send, no account needed (ctrl-l) ".repeat(12);
    assert_eq!(height(&mut text, &long, 420), line * MAX_LINES);
    let mid = height(&mut text, "sign in with twitch to send, no account needed (ctrl-l)", 300);
    assert!(mid >= line && mid <= line * MAX_LINES, "{mid}");
  }

  #[test]
  fn the_strip_paints_its_words_and_a_press_target_and_nothing_outside_it() {
    let mut text = Text::new(1.0);
    let line = text.line_px as i32;
    let mut c = Canvas::new(300, 80);
    let area = Rect::new(0, 20, 300, line);
    draw(&mut c, &mut text, area, "sign in to send", false);
    let lit =
      |x0: i32, x1: i32| (area.y..area.bottom()).any(|y| (x0..x1).any(|x| c.px[(y * 300 + x) as usize] != theme::bg()));
    assert!(lit(0, 120), "the words paint at the left");
    assert!(lit(260, 300), "the x paints at the right edge");
    assert!((0..300).all(|x| c.px[((area.bottom() + 1) * 300 + x) as usize] == theme::bg()));
    assert!((0..300).all(|x| c.px[((area.y - 1) * 300 + x) as usize] == theme::bg()));
  }
}
