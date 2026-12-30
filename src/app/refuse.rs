// a send that was turned away for want of a sign-in, pinned in a strip right above the message box. the same words
// also land in the chat as a dim row, but a busy room scrolls that away in seconds; this stays until it is dismissed
// (the ×, a click on it, esc) or the thing it asks for is done (a send goes through, a login lands)
use super::App;
use crate::model::message::Platform;
use crate::ui::canvas::Rect;
use crate::ui::refuse_bar;

// what the strip last drew: its words, the width, the line height, the box under it, and the pointer on its ×
type Sig = (Option<String>, i32, i32, i32, bool);

#[derive(Default)]
pub(super) struct RefuseBar {
  // the words and the platform they are about
  pub(super) said: Option<(Platform, String)>,
  // the strip's height now (0 = none)
  pub(super) h: i32,
  sig: Sig,
}

impl RefuseBar {
  // the window was exposed or re-laid out: it paints again at the next sync
  pub(super) fn sig_reset(&mut self) {
    self.sig = Default::default();
  }
}

impl App {
  // the strip's place: the rows just above the input bar
  pub(super) fn refuse_area(&self) -> Rect {
    let b = self.body();
    Rect::new(b.x, (b.bottom() - self.input_h - self.refuse.h).max(b.y), b.w, self.refuse.h)
  }

  // a refusal that needs a sign-in: pin its words above the box
  pub(super) fn pin_refusal(&mut self, p: Platform, words: &str) {
    self.refuse.said = Some((p, words.to_owned()));
    self.wake();
  }

  // dismissed: gone until the next refusal
  pub(super) fn refuse_clear(&mut self) {
    if self.refuse.said.take().is_some() {
      self.wake();
    }
  }

  // what it asked for is done: a login that can send on that platform (a heatsync account, or a send-only sign-in)
  fn refuse_done(&self) -> bool {
    self
      .refuse
      .said
      .as_ref()
      .is_some_and(|(p, _)| self.me.as_ref().is_some_and(|me| me.name_on(*p).is_some()) || self.sendas.on(*p).is_some())
  }

  fn over_refuse_x(&mut self) -> bool {
    let (x, y) = self.pointer;
    let area = Rect { h: self.res.text.line_px as i32, ..self.refuse_area() };
    crate::ui::pred_bar::hide_rect(&mut self.res.text, area).contains(x, y)
  }

  // the strip's repaint, when what it shows changed; the chat above it takes the height it gives up
  pub(super) fn sync_refuse(&mut self) -> Option<Rect> {
    if self.refuse_done() {
      self.refuse.said = None;
    }
    if self.refuse.said.is_none() && self.refuse.h == 0 {
      return None;
    }
    let words = self.refuse.said.as_ref().map(|(_, w)| w.clone());
    let w = self.body().w;
    let hover = words.is_some() && self.over_refuse_x();
    let sig = (words.clone(), w, self.res.text.line_px as i32, self.input_h, hover);
    if sig == self.refuse.sig {
      return None;
    }
    self.refuse.sig = sig;
    let old = self.refuse_area();
    self.refuse.h = words.as_deref().map_or(0, |s| refuse_bar::height(&mut self.res.text, s, w));
    let area = self.refuse_area();
    // wherever it was or is now: a strip that moved with the box leaves no ghost
    let b = self.body();
    let top = old.y.min(area.y).max(b.y);
    let bottom = (old.bottom()).max(area.bottom()).min(b.bottom());
    let paint = Rect::new(b.x, top, b.w, (bottom - top).max(0));
    self.canvas.fill(paint, crate::ui::theme::bg());
    if let Some(s) = &words {
      refuse_bar::draw(&mut self.canvas, &mut self.res.text, area, s, hover);
    }
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    Some(paint)
  }

  // the pointer moved: the × lights up while it is on it
  pub(super) fn refuse_hover(&mut self) {
    if self.refuse.h > 0 && self.over_refuse_x() != self.refuse.sig.4 {
      self.wake();
    }
  }

  // a click on the strip dismisses it (true: it was the strip's)
  pub(super) fn refuse_click(&mut self) -> bool {
    let (x, y) = self.pointer;
    if self.refuse.h == 0 || !self.refuse_area().contains(x, y) {
      return false;
    }
    self.refuse_clear();
    true
  }
}
