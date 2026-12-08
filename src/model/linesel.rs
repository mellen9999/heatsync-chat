// a stretch of the message box picked with the keyboard (shift+arrows, ctrl+a) or the pointer: the
// bytes it covers, cut / copied / typed over. an emote word is never cut in half: the stretch grows to hold it
use super::line::Line;
use std::ops::Range;

impl Line {
  // the picked bytes (never empty). None while nothing is picked, or once the caret or the text moved on
  pub fn selection(&self) -> Option<Range<usize>> {
    let (anchor, head, len) = self.sel?;
    let n = self.text.len();
    if head != self.cursor || len != n || anchor == head || anchor > n {
      return None;
    }
    let (mut lo, mut hi) = (anchor.min(head), anchor.max(head));
    if !self.text.is_char_boundary(lo) || !self.text.is_char_boundary(hi) {
      return None;
    }
    for r in self.chip_ranges() {
      if r.start < lo && lo < r.end {
        lo = r.start;
      }
      if r.start < hi && hi < r.end {
        hi = r.end;
      }
    }
    Some(lo..hi)
  }

  // the nearest place between letters at or before byte `i`, never past the end: a spot read off a paint of an
  // older line (the box's hit map is the last frame's) may fall inside a letter of this one
  pub fn snap(&self, i: usize) -> usize {
    let mut i = i.min(self.text.len());
    while !self.text.is_char_boundary(i) {
      i -= 1;
    }
    i
  }

  // pick from `anchor` to `head`; the caret goes to `head`
  pub fn select(&mut self, anchor: usize, head: usize) {
    let n = self.text.len();
    let (anchor, head) = (self.snap(anchor), self.snap(head));
    self.cursor = head;
    self.sel = Some((anchor, head, n));
  }

  // move the caret with `mv` and keep the stretch from where it started: shift+arrow is `extend(Line::left)`
  pub fn extend(&mut self, mv: impl FnOnce(&mut Line)) {
    let from = self.sel.filter(|_| self.selection().is_some()).map_or(self.cursor, |s| s.0);
    // the move is a plain one: a left on a picked stretch would only fold it to its start
    self.sel = None;
    mv(self);
    self.select(from, self.cursor);
  }

  pub fn select_all(&mut self) {
    self.select(0, self.text.len());
  }

  // the word around byte `at` (a double click)
  pub fn select_word(&mut self, at: usize) {
    let w = super::textsel::word_at(&self.text, at);
    self.select(w.start, w.end);
  }

  pub fn drop_selection(&mut self) {
    self.sel = None;
  }

  pub fn selected_text(&self) -> Option<String> {
    self.selection().map(|r| self.text[r].to_owned())
  }

  // take the picked bytes out (a step ctrl-z undoes); true when there were some
  pub fn delete_selection(&mut self) -> bool {
    let Some(r) = self.selection() else {
      self.sel = None;
      return false;
    };
    self.checkpoint(false);
    self.text.replace_range(r.clone(), "");
    self.cursor = r.start;
    self.sel = None;
    self.browsing_ends();
    true
  }

  // ctrl-x: the picked text, gone from the box
  pub fn cut(&mut self) -> Option<String> {
    let t = self.selected_text()?;
    self.delete_selection();
    Some(t)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn line(s: &str) -> Line {
    let mut l = Line::default();
    l.insert(s);
    l
  }

  #[test]
  fn shift_arrows_grow_the_pick_from_where_it_started() {
    let mut l = line("hello world");
    l.extend(Line::left);
    l.extend(Line::left);
    assert_eq!(l.selection(), Some(9..11));
    assert_eq!(l.selected_text().as_deref(), Some("ld"));
    l.extend(Line::right);
    assert_eq!(l.selected_text().as_deref(), Some("d"));
    l.extend(Line::right);
    assert_eq!(l.selection(), None, "back where it began is nothing picked");
  }

  #[test]
  fn ctrl_shift_arrows_pick_by_word() {
    let mut l = line("one two three");
    l.extend(Line::word_left);
    assert_eq!(l.selected_text().as_deref(), Some("three"));
    l.extend(Line::word_left);
    assert_eq!(l.selected_text().as_deref(), Some("two three"));
    l.home();
    l.extend(Line::word_right);
    assert_eq!(l.selected_text().as_deref(), Some("one"));
  }

  #[test]
  fn home_and_end_pick_to_the_ends() {
    let mut l = line("abc def");
    l.left();
    l.left();
    l.extend(Line::home);
    assert_eq!(l.selected_text().as_deref(), Some("abc d"));
    let mut l = line("abc def");
    l.home();
    l.right();
    l.extend(Line::end);
    assert_eq!(l.selected_text().as_deref(), Some("bc def"));
  }

  #[test]
  fn select_all_and_a_word() {
    let mut l = line("hi there you");
    l.select_all();
    assert_eq!(l.selected_text().as_deref(), Some("hi there you"));
    l.select_word(5);
    assert_eq!(l.selected_text().as_deref(), Some("there"));
    assert_eq!(l.cursor, 8, "the caret is at the end of what is picked");
  }

  #[test]
  fn typing_replaces_the_pick() {
    let mut l = line("hello world");
    l.select_word(8);
    l.enter("there");
    assert_eq!(l.text, "hello there");
    assert_eq!(l.cursor, 11);
    assert_eq!(l.selection(), None);
  }

  #[test]
  fn backspace_and_delete_take_only_the_pick() {
    let mut l = line("hello world");
    l.select(0, 6);
    l.backspace();
    assert_eq!(l.text, "world");
    let mut l = line("hello world");
    l.select(6, 11);
    l.delete();
    assert_eq!(l.text, "hello ");
    // nothing picked: the ordinary one-character edit
    l.backspace();
    assert_eq!(l.text, "hello");
  }

  #[test]
  fn cut_hands_back_the_text_and_undo_brings_it_back() {
    let mut l = line("keep this");
    l.select(5, 9);
    assert_eq!(l.cut().as_deref(), Some("this"));
    assert_eq!(l.text, "keep ");
    l.undo();
    assert_eq!(l.text, "keep this");
    assert_eq!(l.cut(), None, "nothing picked, nothing cut");
  }

  #[test]
  fn left_and_right_collapse_the_pick_to_its_ends() {
    let mut l = line("abcdef");
    l.select(1, 4);
    l.left();
    assert_eq!((l.cursor, l.selection()), (1, None));
    l.select(1, 4);
    l.home();
    l.select(1, 4);
    l.right();
    assert_eq!((l.cursor, l.selection()), (4, None));
  }

  #[test]
  fn any_other_move_or_edit_drops_the_pick() {
    let mut l = line("abcdef");
    l.select(1, 4);
    l.end();
    assert_eq!(l.selection(), None);
    l.select(1, 4);
    l.set_text("abcdeg".into());
    assert_eq!(l.selection(), None, "same length, but it is another text now: only the caret rule keeps it");
  }

  #[test]
  fn a_pick_never_cuts_an_emote_in_half() {
    let mut l = line("hi Kappa yo");
    l.chips.insert("Kappa".into());
    l.select(5, 11);
    assert_eq!(l.selection(), Some(3..11), "it grows to hold the whole word");
    assert_eq!(l.selected_text().as_deref(), Some("Kappa yo"));
  }

  #[test]
  fn a_pick_in_wide_letters_stays_on_boundaries() {
    let mut l = line("héllo");
    l.select(0, 4);
    assert_eq!(l.selected_text().as_deref(), Some("hél"));
    // a stale offset inside a letter is nothing, not a panic
    l.sel = Some((0, 2, 6));
    l.cursor = 2;
    assert_eq!(l.selection(), None);
  }
}
