// picking text with the mouse and keyboard: a drag across the chat's lines, a drag or double click in the
// message box, shift+arrows and ctrl+a / c / x there, and the box's right-click menu. a plain click in the chat
// still does what it did (pick the line, open a link, a name, an emote): it just waits for the button to come
// back up, so a press that turns into a drag is a pick and never a click
use super::App;
use super::overlay::Overlay;
use super::pop::{Act, Pop};
use crate::i18n::t;
use crate::model::line::Line;
use crate::model::textsel::{self, Clicks, SLOP};
use crate::net::Cmd;
use std::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};

// a drag past the chat's edge scrolls this often
const SCROLL_EVERY: Duration = Duration::from_millis(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Where {
  Chat,
  Input,
}

// a button held down in the chat or the box: where it went down, and whether it has moved far enough to be a pick
pub(super) struct Drag {
  to: Where,
  press: (i32, i32),
  pub(super) live: bool,
  // the box's byte the press landed on: a drag in the box picks from here
  anchor: usize,
}

#[cfg(test)]
impl Drag {
  // a press in the box that has not moved yet, at byte `anchor`
  pub(super) fn test_box(anchor: usize) -> Self {
    Drag { to: Where::Input, press: (0, 0), live: false, anchor }
  }
}

#[derive(Default)]
pub(super) struct Picking {
  pub(super) drag: Option<Drag>,
  pub(super) clicks: Clicks,
  // when a drag held past the chat's edge scrolls next
  pub(super) due: Option<Instant>,
}

impl App {
  // px the pointer must move before a press is a drag, at this screen's scale
  fn slop(&self) -> i32 {
    ((SLOP as f32) * self.dpi).round().max(SLOP as f32) as i32
  }

  // nothing is open over the chat and the box: a press there is the pick's
  fn pickable(&self) -> bool {
    self.tour.is_none()
      && self.form.is_none()
      && self.screen.is_none()
      && self.overlay.is_none()
      && self.img_view.is_none()
      && self.picker.is_none()
  }

  // the left button went down
  pub(super) fn press(&mut self) {
    if self.bar_press() {
      return;
    }
    let (x, y) = self.pointer;
    let n = self.picking.clicks.press(Instant::now(), (x, y), self.slop());
    self.picking.drag = None;
    self.picking.due = None;
    if !self.pickable() || self.bar().contains(x, y) || self.hover_button() {
      self.picking.clicks.reset();
      return self.click();
    }
    if self.input_h > 0 && self.input_area().contains(x, y) {
      return self.press_input(n);
    }
    if !self.chat_area().contains(x, y) {
      return self.click();
    }
    match n {
      2 | 3 => {
        self.line.drop_selection();
        let (chat, res) = (self.chat_area(), &mut self.res);
        let did = self
          .tabs
          .get_mut(self.active)
          .is_some_and(|t| if n == 2 { t.view.pick_word(chat, x, y, res) } else { t.view.pick_row(chat, x, y, res) });
        if did {
          self.pick_primary();
          self.wake();
        }
      }
      _ => self.picking.drag = Some(Drag { to: Where::Chat, press: (x, y), live: false, anchor: 0 }),
    }
  }

  // the pointer is on a button of the box or the bar's: those are clicks, never the start of a pick
  fn hover_button(&self) -> bool {
    self.over_button() || self.over_upload() || self.over_login()
  }

  fn press_input(&mut self, n: u8) {
    let (x, y) = self.pointer;
    let at = self.input_hit.as_ref().map(|h| h.byte_at(x, y));
    self.drop_pick();
    match (n, at) {
      (2, Some(i)) => {
        self.enter_insert();
        self.line.seal();
        self.line.select_word(i);
        self.input_changed();
        self.pick_primary();
      }
      (3.., _) => {
        self.enter_insert();
        self.line.select_all();
        self.input_changed();
        self.pick_primary();
      }
      _ => {
        self.line.drop_selection();
        self.click();
        self.picking.drag = Some(Drag { to: Where::Input, press: (x, y), live: false, anchor: self.line.cursor });
      }
    }
  }

  fn input_changed(&mut self) {
    self.complete = None;
    self.input_dirty = true;
    self.wake();
  }

  // the chat's picked text lets go
  fn drop_pick(&mut self) {
    if self.tabs.get_mut(self.active).is_some_and(|t| t.view.pick_clear()) {
      self.wake();
    }
  }

  // the pointer moved with the button down
  pub(super) fn drag_move(&mut self) {
    let slop = self.slop();
    let (x, y) = self.pointer;
    let Some(d) = &mut self.picking.drag else { return };
    if !d.live {
      if !textsel::dragged(d.press, (x, y), slop) {
        return;
      }
      d.live = true;
      let (to, press) = (d.to, d.press);
      // a pick in one place ends the one in the other
      match to {
        Where::Chat => {
          self.line.drop_selection();
          self.input_dirty = true;
          let (chat, res) = (self.chat_area(), &mut self.res);
          if !self.tabs.get_mut(self.active).is_some_and(|t| t.view.pick_begin(chat, press.0, press.1, res)) {
            self.picking.drag = None;
            return;
          }
        }
        Where::Input => self.drop_pick(),
      }
    }
    let to = self.picking.drag.as_ref().map(|d| d.to);
    match to {
      Some(Where::Chat) => self.pick_follow(),
      Some(Where::Input) => self.input_follow(),
      None => {}
    }
  }

  // the chat's picked end goes to the pointer; past the top or bottom the list scrolls on its own
  fn pick_follow(&mut self) {
    let (x, y) = self.pointer;
    let (chat, line) = (self.chat_area(), self.res.text.line_px as i32);
    let res = &mut self.res;
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.pick_to(chat, x, y, res);
    }
    let past = if y < chat.y { chat.y - y } else { y - chat.bottom() + 1 };
    self.picking.due = (textsel::edge_speed(past, line) > 0).then(|| Instant::now() + SCROLL_EVERY);
    self.wake();
  }

  fn input_follow(&mut self) {
    let (x, y) = self.pointer;
    let Some(anchor) = self.picking.drag.as_ref().map(|d| d.anchor) else { return };
    let Some(i) = self.input_hit.as_ref().map(|h| h.byte_at(x, y)) else { return };
    self.line.select(anchor, i);
    self.input_changed();
  }

  // the held drag scrolls the list while the pointer is past its edge
  pub(super) fn pick_tick(&mut self, now: Instant) {
    if self.picking.due.is_none_or(|t| t > now) {
      return;
    }
    self.picking.due = None;
    if !self.picking.drag.as_ref().is_some_and(|d| d.live && d.to == Where::Chat) {
      return;
    }
    let (_, y) = self.pointer;
    let (chat, line) = (self.chat_area(), self.res.text.line_px as i32);
    let up = y < chat.y;
    let step = textsel::edge_speed(if up { chat.y - y } else { y - chat.bottom() + 1 }, line);
    if step == 0 {
      return;
    }
    let res = &mut self.res;
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.scroll_by(if up { step } else { -step }, res);
    }
    self.pick_follow();
    self.picking.due = Some(now + SCROLL_EVERY);
  }

  // the window lost focus with a button maybe held: the release may never come, so the drag ends here, its pick kept
  pub(super) fn drag_cancel(&mut self) {
    self.bar_cancel();
    self.picking.drag = None;
    self.picking.due = None;
    self.picking.clicks.reset();
  }

  // the left button came up
  pub(super) fn release(&mut self) {
    if self.bar_release() {
      return;
    }
    let Some(d) = self.picking.drag.take() else { return };
    self.picking.due = None;
    match (d.to, d.live) {
      (_, true) => {
        self.picking.clicks.reset();
        self.pick_primary();
      }
      // never moved: it was a click after all
      (Where::Chat, false) => {
        self.drop_pick();
        self.click();
      }
      (Where::Input, false) => {}
    }
  }

  // what is picked, in the box or the chat
  fn picked_text(&mut self) -> Option<String> {
    if let Some(t) = self.line.selected_text() {
      return Some(t);
    }
    let res = &mut self.res;
    self.tabs.get_mut(self.active).and_then(|t| t.view.pick_text(res))
  }

  // a pick is the primary selection (middle-click pastes it), where the desktop has one
  fn pick_primary(&mut self) {
    if let Some(t) = self.picked_text() {
      self.net.send(Cmd::Primary(t));
    }
  }

  pub(super) fn copy_pick(&mut self) {
    if let Some(t) = self.picked_text() {
      self.copy(&t, t_copied());
    }
  }

  fn cut_pick(&mut self) {
    if let Some(t) = self.line.cut() {
      self.copy(&t, t_copied());
      self.input_changed();
    }
  }

  // keys that pick and take text: ctrl+a/c/x, shift+arrows. true = handled
  pub(super) fn select_key(&mut self, key: &Key<&str>) -> bool {
    let (ctrl, shift) = (self.mods.control_key(), self.mods.shift_key());
    let insert = self.mode == crate::model::vi::Mode::Insert;
    let boxed = self.line.selection().is_some();
    let chat = !boxed && self.tabs.get(self.active).is_some_and(|t| t.view.picked());
    match key {
      Key::Character(c) if ctrl && c.eq_ignore_ascii_case("c") && (boxed || chat) => self.copy_pick(),
      Key::Named(NamedKey::Insert) if ctrl && !shift && (boxed || chat) => self.copy_pick(),
      Key::Character(c) if ctrl && c.eq_ignore_ascii_case("x") && boxed => self.cut_pick(),
      Key::Named(NamedKey::Delete) if shift && !ctrl && boxed => self.cut_pick(),
      Key::Character("a") if ctrl && insert && !shift => {
        self.drop_pick();
        self.line.select_all();
        self.input_changed();
      }
      Key::Named(k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End))
        if shift && insert && !self.line.text.is_empty() =>
      {
        let go: fn(&mut Line) = match (k, ctrl) {
          (NamedKey::ArrowLeft, false) => Line::left,
          (NamedKey::ArrowLeft, true) => Line::word_left,
          (NamedKey::ArrowRight, false) => Line::right,
          (NamedKey::ArrowRight, true) => Line::word_right,
          (NamedKey::Home, _) => Line::home,
          _ => Line::end,
        };
        self.line.seal();
        self.line.extend(go);
        self.drop_pick();
        self.input_changed();
      }
      Key::Named(NamedKey::Escape) => {
        // esc lets a chat pick go and carries on with what esc does
        self.drop_pick();
        return false;
      }
      _ => return false,
    }
    true
  }

  // right-click in the message box: cut, copy, paste, select all
  pub(super) fn input_menu(&mut self) {
    let (x, y) = self.pointer;
    let at = self.input_hit.as_ref().map(|h| h.byte_at(x, y));
    // inside what is picked the pick stays; elsewhere the caret goes there, like a click
    let inside = at.is_some_and(|i| self.line.selection().is_some_and(|r| r.start <= i && i <= r.end));
    if !inside {
      self.line.drop_selection();
      if let Some(i) = at {
        self.line.seal();
        self.line.cursor = self.line.snap(i);
      }
    }
    self.drop_pick();
    self.enter_insert();
    self.overlay =
      Some(Overlay::Pop(Pop::plain(input_rows(self.line.selection().is_some(), !self.line.text.is_empty()), (x, y))));
    self.input_changed();
    self.pop_changed();
  }

  // right-click on lines of picked chat text: copy it. elsewhere the pick lets go and the line's own menu opens
  pub(super) fn pick_menu(&mut self) -> bool {
    let (x, y) = self.pointer;
    let (chat, res) = (self.chat_area(), &mut self.res);
    let Some(over) = self.tabs.get_mut(self.active).map(|t| t.view.picked_at(chat, y, res)) else { return false };
    match over {
      Some(true) => {
        self.overlay = Some(Overlay::Pop(Pop::plain(vec![(Act::PickCopy, t("app.pop.copy").to_owned())], (x, y))));
        self.pop_changed();
        true
      }
      Some(false) => {
        self.drop_pick();
        false
      }
      None => false,
    }
  }

  // what a row of the box's menu does
  pub(super) fn input_act(&mut self, act: Act) {
    match act {
      Act::BoxCut => self.cut_pick(),
      Act::BoxCopy | Act::PickCopy => self.copy_pick(),
      Act::BoxPaste => self.paste_here(),
      Act::BoxSelectAll => {
        self.line.select_all();
        self.input_changed();
      }
      _ => {}
    }
  }
}

fn t_copied() -> String {
  t("app.clip.copied").to_owned()
}

// the rows the box's menu offers: cut and copy need something picked, select all something to pick
pub(super) fn input_rows(picked: bool, text: bool) -> Vec<(Act, String)> {
  let mut rows = Vec::with_capacity(4);
  if picked {
    rows.push((Act::BoxCut, t("app.pop.cut").to_owned()));
    rows.push((Act::BoxCopy, t("app.pop.copy").to_owned()));
  }
  rows.push((Act::BoxPaste, t("app.pop.paste").to_owned()));
  if text {
    rows.push((Act::BoxSelectAll, t("app.pop.select_all").to_owned()));
  }
  rows
}
