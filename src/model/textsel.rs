// picking text with the pointer: what counts as a drag, a double or triple click, the word under a click,
// how fast a drag past the edge scrolls, and the plain text a pick copies. pure, so the rules are tested
// without a window
use super::message::Message;
use std::ops::Range;
use std::time::{Duration, Instant};

// a second press this soon, this near the first, is a double click (a third, a triple)
const MULTI: Duration = Duration::from_millis(400);

// the pointer must move this many px (before the screen's scale) from the press before it is a drag: a click
// that wobbles a pixel stays a click
pub const SLOP: i32 = 4;

// is `to` far enough from `from` to be a drag
pub fn dragged(from: (i32, i32), to: (i32, i32), slop: i32) -> bool {
  let (dx, dy) = ((to.0 - from.0) as i64, (to.1 - from.1) as i64);
  dx * dx + dy * dy > (slop as i64) * (slop as i64)
}

// how many presses in a row this is: 1 a click, 2 a word, 3 a row (then it starts over)
#[derive(Default)]
pub struct Clicks {
  last: Option<(Instant, (i32, i32))>,
  n: u8,
}

impl Clicks {
  pub fn press(&mut self, now: Instant, at: (i32, i32), slop: i32) -> u8 {
    let again = self.last.is_some_and(|(t, p)| now.saturating_duration_since(t) <= MULTI && !dragged(p, at, slop));
    self.n = if again && self.n < 3 { self.n + 1 } else { 1 };
    self.last = Some((now, at));
    self.n
  }

  // a drag or any other press breaks the run
  pub fn reset(&mut self) {
    self.last = None;
    self.n = 0;
  }
}

// the word around byte `at`: a run of non-space, or of the spaces between words. at the end, the last one
pub fn word_at(s: &str, at: usize) -> Range<usize> {
  let mut at = at.min(s.len());
  while !s.is_char_boundary(at) {
    at -= 1;
  }
  let here = s[at..].chars().next().map(|c| (at, c));
  let Some((i, c)) = here.or_else(|| s[..at].char_indices().next_back()) else { return 0..0 };
  let ws = c.is_whitespace();
  let start = s[..i].char_indices().rev().take_while(|(_, c)| c.is_whitespace() == ws).last().map_or(i, |(j, _)| j);
  let end = i + s[i..].char_indices().find(|(_, c)| c.is_whitespace() != ws).map_or(s.len() - i, |(j, _)| j);
  start..end
}

// px a drag scrolls per step when the pointer is `past` px beyond the list's edge (0 = inside: still)
pub fn edge_speed(past: i32, line: i32) -> i32 {
  if past <= 0 { 0 } else { (past / 2 + 2).min(line * 3) }
}

// what the hover copy button and ctrl-c on a picked line copy: the sender, then the words (a line with no sender
// is its words alone)
pub fn line_text(m: &Message) -> String {
  if m.nick.is_empty() { m.body.to_string() } else { format!("{}: {}", m.nick, m.body) }
}

// invisible marks that ride on a line (tag characters, zero-width space, direction marks, the byte order mark, the
// soft hyphen): never part of what a person picked. the zero-width joiner and non-joiner are not marks: they glue
// an emoji family together and are letters of persian, hindi and more, so a copy keeps them
pub fn is_mark(c: char) -> bool {
  matches!(c, '\u{E0000}'..='\u{E01EF}' | '\u{200B}' | '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
    | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}')
}

// the three flags of 🏴 that are a tag run (england, scotland, wales): the one place tag characters are text. any
// other run after a black flag is a hidden message and goes with the rest
const FLAG_TAGS: [&str; 3] = [
  "\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
  "\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
  "\u{E0067}\u{E0062}\u{E0077}\u{E006C}\u{E0073}\u{E007F}",
];

pub fn clean(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  let mut it = s.char_indices();
  while let Some((i, c)) = it.next() {
    if c == '\u{1F3F4}' {
      out.push(c);
      if let Some(tags) = FLAG_TAGS.iter().find(|t| s[i + c.len_utf8()..].starts_with(**t)) {
        out.push_str(tags);
        it.nth(tags.chars().count() - 1);
      }
    } else if !is_mark(c) {
      out.push(c);
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_wobble_is_a_click_and_a_few_px_is_a_drag() {
    assert!(!dragged((10, 10), (10, 10), SLOP));
    assert!(!dragged((10, 10), (13, 12), SLOP));
    assert!(!dragged((10, 10), (14, 10), SLOP), "exactly the slop is still a click");
    assert!(dragged((10, 10), (15, 10), SLOP));
    assert!(dragged((10, 10), (10, 3), SLOP));
    assert!(dragged((0, 0), (3, 3), SLOP), "the diagonal counts by its length");
  }

  #[test]
  fn presses_count_up_to_three_then_start_over() {
    let mut c = Clicks::default();
    let t = Instant::now();
    assert_eq!(c.press(t, (5, 5), SLOP), 1);
    assert_eq!(c.press(t + Duration::from_millis(200), (6, 5), SLOP), 2);
    assert_eq!(c.press(t + Duration::from_millis(400), (6, 5), SLOP), 3);
    assert_eq!(c.press(t + Duration::from_millis(600), (6, 5), SLOP), 1, "a fourth starts over");
  }

  #[test]
  fn a_slow_or_far_second_press_is_a_new_click() {
    let mut c = Clicks::default();
    let t = Instant::now();
    c.press(t, (5, 5), SLOP);
    assert_eq!(c.press(t + Duration::from_millis(900), (5, 5), SLOP), 1);
    assert_eq!(c.press(t + Duration::from_millis(1000), (60, 5), SLOP), 1);
    c.press(t + Duration::from_millis(1100), (60, 5), SLOP);
    c.reset();
    assert_eq!(c.press(t + Duration::from_millis(1200), (60, 5), SLOP), 1, "a drag in between breaks the run");
  }

  #[test]
  fn the_word_is_what_a_space_does_not_split() {
    let s = "hi  Kappa https://x.y/z end";
    assert_eq!(&s[word_at(s, 0)], "hi");
    assert_eq!(&s[word_at(s, 4)], "Kappa");
    assert_eq!(&s[word_at(s, 8)], "Kappa", "its last letter");
    assert_eq!(&s[word_at(s, 12)], "https://x.y/z");
    assert_eq!(&s[word_at(s, 2)], "  ", "the gap between two words is its own run");
    assert_eq!(&s[word_at(s, s.len())], "end", "past the end is the last word");
    assert_eq!(word_at("", 3), 0..0);
  }

  #[test]
  fn a_word_with_wide_letters_lands_on_boundaries() {
    let s = "héllo wörld";
    let r = word_at(s, 2);
    assert_eq!(&s[r], "héllo");
    let r = word_at(s, 8);
    assert_eq!(&s[r], "wörld");
  }

  #[test]
  fn past_the_edge_scrolls_faster_the_further_it_is() {
    assert_eq!(edge_speed(0, 20), 0);
    assert_eq!(edge_speed(-5, 20), 0);
    assert!(edge_speed(4, 20) > 0);
    assert!(edge_speed(40, 20) > edge_speed(4, 20));
    assert_eq!(edge_speed(10_000, 20), 60, "never faster than three lines a step");
  }

  #[test]
  fn invisible_marks_do_not_travel() {
    assert_eq!(clean("hi \u{E0000}there\u{200B}!"), "hi there!");
    assert_eq!(clean("a\u{FEFF}b\u{202E}c"), "abc");
    assert_eq!(clean("plain ✓ ünï"), "plain ✓ ünï");
  }

  // a copy is the words as written: an emoji family stays one picture, persian keeps its half-space, and the
  // flags of england, scotland and wales stay flags, while tag characters hiding anywhere else go
  #[test]
  fn what_a_line_is_made_of_survives_a_copy() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(clean(family), family);
    assert_eq!(clean("می\u{200C}خواهم"), "می\u{200C}خواهم");
    let eng = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
    assert_eq!(clean(&format!("gg {eng} gg")), format!("gg {eng} gg"));
    // a black flag with a message in tag characters is a flag and nothing else
    let hidden = "\u{1F3F4}\u{E0069}\u{E0067}\u{E006E}\u{E007F}";
    assert_eq!(clean(hidden), "\u{1F3F4}");
    assert_eq!(
      clean("\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}"),
      "\u{1F3F4}",
      "an unfinished run is not a flag"
    );
    assert_eq!(clean("\u{1F3F4}"), "\u{1F3F4}");
    assert_eq!(clean(""), "");
  }
}
