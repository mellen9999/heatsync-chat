// the message box under a long run of random edits over text that is not plain ascii (emoji, joined families,
// combining marks, right-to-left, wide glyphs): whatever the keys do, the caret stays on a char boundary inside
// the text, a pick stays inside it, and nothing panics. a fixed seed, so a failure replays
use super::line::{Line, MAX_CHARS};

struct Rng(u64);

impl Rng {
  fn next(&mut self) -> u64 {
    self.0 ^= self.0 << 13;
    self.0 ^= self.0 >> 7;
    self.0 ^= self.0 << 17;
    self.0
  }

  fn below(&mut self, n: usize) -> usize {
    (self.next() % n as u64) as usize
  }
}

const PIECES: [&str; 14] = [
  "a",
  "word ",
  " ",
  "  ",
  "😀",
  "👍🏽",
  "👨\u{200d}👩\u{200d}👧",
  "🇯🇵",
  "e\u{301}",
  "日本語",
  "שלום ",
  "x\u{200b}y",
  "\u{fe0f}",
  "kekw ",
];

fn check(l: &Line, step: &str) {
  assert!(l.cursor <= l.text.len(), "{step}: cursor {} past {}", l.cursor, l.text.len());
  assert!(l.text.is_char_boundary(l.cursor), "{step}: cursor {} inside a char of {:?}", l.cursor, l.text);
  assert!(l.text.chars().count() <= MAX_CHARS, "{step}: past the cap");
  if let Some(r) = l.selection() {
    assert!(
      r.end <= l.text.len() && l.text.is_char_boundary(r.start) && l.text.is_char_boundary(r.end),
      "{step}: pick {r:?}"
    );
  }
}

#[test]
fn random_edits_over_unicode_never_break_the_box() {
  for seed in 1..=40u64 {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut l = Line::default();
    for i in 0..400 {
      let op = rng.below(26);
      let what = format!("seed {seed} step {i} op {op}");
      match op {
        0..=5 => l.insert(PIECES[rng.below(PIECES.len())]),
        6 => l.left(),
        7 => l.right(),
        8 => l.home(),
        9 => l.end(),
        10 => l.backspace(),
        11 => l.delete(),
        12 => l.delete_word_back(),
        13 => l.word_left(),
        14 => l.word_right(),
        15 => l.clear_to_start(),
        16 => l.clear_to_end(),
        17 => l.undo(),
        18 => l.redo(),
        19 => l.extend(Line::left),
        20 => l.extend(Line::right),
        21 => l.extend(Line::word_left),
        22 => {
          l.cut();
        }
        23 => l.select_word(rng.below(l.text.len() + 1)),
        24 => {
          let r = l.word_around();
          l.replace(r, PIECES[rng.below(PIECES.len())]);
        }
        _ => l.select_all(),
      }
      check(&l, &what);
    }
  }
}
