// hint mode (ext row-vim.js `f`), inside the picked-line keys: a letter over every name, link and emote on the
// screen; type one and it is pressed, as if clicked. any other key puts them away. the places are the view's
// (`chat_view/hints.rs`); this is the letters, the plates and the press
use super::App;
use crate::i18n::t;
use crate::ui::canvas::Rect;
use crate::ui::text::{Ink, Span};
use crate::ui::theme;
use winit::keyboard::Key;

// the ext's home-row first alphabet: the easy keys go to the nearest places
const KEYS: &[u8] = b"fjdkslaghrueiwoqptyvncmxzb";

// a letter belongs to a place in a line (its seq and which place), not to a spot on the screen: the lines slide
// as chat arrives, and the letter goes with its place
pub(super) struct Hints {
  pub(super) spots: Vec<(String, i64, usize)>,
  // the tab they were made on: a line's seq is its tab's own count
  tab: usize,
  pub(super) typed: String,
  // a letter was typed with shift: the place's menu opens instead of its plain press
  pub(super) menu: bool,
}

// every label the same length, so none is the start of another: one letter up to 26 places, then two
pub(super) fn labels(n: usize) -> Vec<String> {
  let two = n > KEYS.len();
  (0..n)
    .map(|i| {
      let (a, b) = (KEYS[i / KEYS.len() % KEYS.len()] as char, KEYS[i % KEYS.len()] as char);
      if two { format!("{a}{b}") } else { b.to_string() }
    })
    .collect()
}

impl App {
  // `f` on a picked line: label what can be pressed. false when nothing can
  pub(super) fn hints_begin(&mut self) -> bool {
    let area = self.chat_area();
    let res = &mut self.res;
    let Some(v) = self.tabs.get_mut(self.active).map(|t| &mut t.view) else { return false };
    let spots = v.hint_spots(area, res);
    if spots.is_empty() {
      self.say(t("app.hints.none"));
      self.wake();
      return true;
    }
    let spots = labels(spots.len()).into_iter().zip(spots).map(|(l, (seq, k, ..))| (l, seq, k)).collect();
    self.hints = Some(Hints { spots, tab: self.active, typed: String::new(), menu: false });
    self.wake();
    true
  }

  // each letter with where its place is right now (the lines slide as chat arrives); a place that scrolled out of
  // view, or was trimmed off the top, has no spot and no letter
  pub(super) fn hints_at(&mut self) -> Vec<(String, i32, i32)> {
    let area = self.chat_area();
    let res = &mut self.res;
    let (Some(h), Some(t)) = (&self.hints, self.tabs.get_mut(self.active)) else { return Vec::new() };
    if h.tab != self.active {
      return Vec::new();
    }
    let now = t.view.hint_spots(area, res);
    let at = |seq: i64, k: usize| now.iter().find(|n| n.0 == seq && n.1 == k).map(|n| (n.2, n.3));
    h.spots.iter().filter_map(|(l, seq, k)| at(*seq, *k).map(|(x, y)| (l.clone(), x, y))).collect()
  }

  // a key while the letters are up: a letter narrows or presses, anything else puts them away. always ours
  pub(super) fn hints_key(&mut self, key: &Key<&str>) -> bool {
    let Some(h) = &mut self.hints else { return false };
    let Key::Character(c) = key else { return self.hints_end() };
    if self.mods.control_key() || self.mods.alt_key() || c.len() != 1 {
      return self.hints_end();
    }
    // shift + a letter is the letter, and says "its menu" (the keys' own case does not matter to the labels)
    h.menu |= c.chars().any(|ch| ch.is_ascii_uppercase());
    h.typed.push_str(&c.to_ascii_lowercase());
    let typed = h.typed.clone();
    if h.spots.iter().any(|(l, ..)| *l == typed) {
      let menu = h.menu;
      let spot = self.hints_at().into_iter().find(|(l, ..)| *l == typed);
      self.hints_end();
      // a place that has gone from the screen is not pressed
      if let Some((_, x, y)) = spot {
        let was = self.pointer;
        self.pointer = (x, y);
        if menu {
          // the menu, never the one-press action a bare right-click on an emote may be set to: shift says so
          let held = self.mods;
          self.mods |= winit::keyboard::ModifiersState::SHIFT;
          self.right_click();
          self.mods = held;
        } else {
          self.click();
          self.pointer = was;
        }
      }
      return true;
    }
    if !h.spots.iter().any(|(l, ..)| l.starts_with(&typed)) {
      return self.hints_end();
    }
    self.wake();
    true
  }

  // put the letters away and repaint the chat under them
  pub(super) fn hints_end(&mut self) -> bool {
    if self.hints.take().is_some()
      && let Some(t) = self.tabs.get_mut(self.active)
    {
      t.view.invalidate();
    }
    self.wake();
    true
  }

  // black bold letters on a white plate, at the place each one presses
  pub(super) fn draw_hints(&mut self) -> Option<Rect> {
    let typed = self.hints.as_ref()?.typed.clone();
    let spots = self.hints_at();
    if spots.is_empty() {
      self.hints_end();
      return None;
    }
    let (canvas, text) = (&mut self.canvas, &mut self.res.text);
    let mut all: Option<Rect> = None;
    for (label, x, y) in spots.iter().filter(|(l, ..)| l.starts_with(&typed)) {
      let shown = &label[typed.len()..];
      let spans = [Span { range: 0..shown.len(), ink: Ink(theme::bg()), bold: true }];
      let l = text.layout(shown, &spans, &[], 200.0);
      let (w, ht) = (l.full_width().ceil() as i32 + 4, text.line_px as i32);
      let r = Rect::new(*x - w / 2, *y - ht / 2, w, ht).intersect(Rect::new(0, 0, canvas.w, canvas.h));
      // a black rim, so a plate on a white (picked) line still reads as a plate
      let rim = Rect::new(r.x - 1, r.y - 1, r.w + 2, r.h + 2);
      canvas.fill(rim, theme::bg());
      canvas.fill(r, theme::fg());
      text.draw(&l, canvas, (r.x + 2) as f32, r.y as f32, r, |_, _| {});
      all = Some(all.map_or(rim, |a| crate::ui::union(a, rim)));
    }
    all
  }
}
