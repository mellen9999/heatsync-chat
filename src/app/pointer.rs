// the pointer: clicks, right clicks, and what it rests on in the input bar

use super::App;
use super::overlay::Overlay;
use crate::model::feed::HOT_ID;
use crate::model::feedimport::IMPORT_ID;
use crate::model::tabs::Kind;
use crate::model::vi::Mode;
use crate::ui::canvas::Rect;
use crate::ui::input_bar;

// which of the buttons the pointer is on: the logo and upload buttons and the "log in" link in the input
// box, then the tab bar's + gear ? and update buttons
#[derive(Default)]
pub(super) struct Hover {
  // the tab under the pointer: its position among the shown tabs
  pub(super) tab: Option<usize>,
  pub(super) btn: bool,
  pub(super) up: bool,
  pub(super) link: bool,
  // the channel chip of the box under the pointer
  pub(super) leg: Option<usize>,
  // where each channel chip of the box was drawn, in the tab's order
  pub(super) legs: Vec<Rect>,
  pub(super) plus: bool,
  pub(super) gear: bool,
  pub(super) keys: bool,
  pub(super) update: bool,
  // the scrollbars' pointer side (scrollbar.rs)
  pub(super) bar: super::scrollbar::State,
}

impl App {
  // the hover work for the pointer's latest spot: a move only records it, so a burst of moves (a fast
  // mouse, a touchpad) costs one pass per batch, not one per event. a held button's drag follows at once
  pub(super) fn pointer_to(&mut self, x: i32, y: i32) {
    self.pointer = (x, y);
    self.hover_dirty = true;
    self.drag_move();
    self.bar_move();
  }

  // the show / hide / allow / deny word under the pointer reverses (white behind black)
  pub(super) fn chat_hover(&mut self) {
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    let over = self.screen.is_none()
      && self.form.is_none()
      && self.tour.is_none()
      && self.img_view.is_none()
      && chat.contains(x, y);
    let res = &mut self.res;
    let Some(t) = self.tabs.get_mut(self.active) else { return };
    let hot = if over { t.view.button_at(chat, x, y, res) } else { None };
    if t.view.set_hot(hot) {
      self.wake();
    }
  }

  // click a line to select it; click the input to type
  pub(super) fn click(&mut self) {
    self.hide_tip();
    self.hints_end();
    if self.tour.is_some() {
      return self.tour_click();
    }
    if self.form.is_some() {
      return self.form_click();
    }
    if self.screen.is_some() {
      // the tab bar stays live: a tab closes the screen first; the gear and the ? swap or close it
      if !self.bar().contains(self.pointer.0, self.pointer.1) {
        return self.screen_click();
      }
      if self.bar_screen_click() {
        return;
      }
      self.close_screen();
    }
    match self.overlay {
      Some(Overlay::Pop(_)) => return self.pop_click(),
      Some(Overlay::Card(_)) => return self.card_click(),
      Some(Overlay::Tab(_)) => return self.tab_menu_click(),
      Some(Overlay::Emote(_)) => return self.menu_click(),
      None => {}
    }
    let (x, y) = self.pointer;
    if self.bar().contains(x, y) {
      return self.bar_click();
    }
    if self.img_view.is_some() {
      // the picture is its own way out
      return self.img_close();
    }
    if self.suggest_click() {
      return;
    }
    if self.pin_click() || self.pred_click() || self.find_click() || self.refuse_click() {
      return;
    }
    let (chat, input) = (self.chat_area(), self.input_area());
    if self.over_button() {
      return self.toggle_picker();
    }
    if self.over_upload() {
      return self.pick_file();
    }
    if self.over_login() {
      return self.login();
    }
    if self.picker.is_some() {
      return self.picker_click();
    }
    if self.jump_click() {
      return;
    }
    if input.contains(x, y) {
      // a channel chip sends to that channel alone; ctrl, shift or cmd held, it goes in or out beside the rest
      if let Some(i) = self.over_leg() {
        self.press_leg(i);
        return;
      }
      // the cursor goes where you click, like any text box
      if let Some(i) = self.input_hit.as_ref().map(|h| h.byte_at(x, y)) {
        self.complete = None;
        self.line.seal();
        self.line.cursor = self.line.snap(i);
        self.input_dirty = true;
      }
      return self.enter_insert();
    }
    if !chat.contains(x, y) {
      return;
    }
    if self.modbar_click() || self.hidden_press() {
      return;
    }
    if self.vote_press()
      || self.chip_press()
      || self.held_press()
      || self.img_press()
      || self.reveal_press()
      || self.thread_press()
      || self.link_press()
      || self.tag_press()
      || self.emote_press(false)
      || self.name_press()
      || self.went_live_press()
      || self.run_press()
      || self.reply_press()
    {
      return;
    }
    let res = &mut self.res;
    let picked = self.tabs.get_mut(self.active).is_some_and(|t| t.view.select_at(chat, y, res));
    // a click on nothing, outside the lines of an open reply thread, goes back
    if !picked && self.chain_shown() {
      self.chain_close();
      return self.wake();
    }
    // a click on nothing lets a picked line go
    if !picked && let Some(v) = self.view() {
      v.deselect();
    }
    // the see-hot line under an empty following list goes to hot at a click, no second key; so does the line that
    // brings the twitch follows over
    if picked
      && self.feedish()
      && self.tabs[self.active].view.selected().is_some_and(|m| &*m.id == HOT_ID || &*m.id == IMPORT_ID)
    {
      return self.feed_activate();
    }
    if picked && self.tabs[self.active].kind == Kind::Mentions {
      self.jump_to_mention();
    } else if picked && self.set.vi && self.mode == Mode::Insert {
      // a picked line's keys (r, m, c) are normal mode's
      self.leave_insert();
    }
    self.wake();
  }

  // the pointer moved: the box's buttons light up while it is on them
  pub(super) fn input_hover(&mut self) {
    let (over, up, link, leg) = (self.over_button(), self.over_upload(), self.over_login(), self.over_leg());
    if over != self.hover.btn || up != self.hover.up || link != self.hover.link || leg != self.hover.leg {
      (self.hover.btn, self.hover.up, self.hover.link, self.hover.leg) = (over, up, link, leg);
      self.input_dirty = true;
      self.wake();
    }
  }

  // the pointer is on the empty box's "ctrl-l log in"
  pub(super) fn over_login(&self) -> bool {
    let (x, y) = self.pointer;
    self.input_h > 0 && self.login_link.is_some_and(|r| r.contains(x, y))
  }

  // the pointer is on a channel chip of the box: which (its place among the tab's channels)
  pub(super) fn over_leg(&self) -> Option<usize> {
    let (x, y) = self.pointer;
    if self.input_h == 0 {
      return None;
    }
    self.hover.legs.iter().position(|r| r.contains(x, y))
  }

  pub(super) fn over_button(&self) -> bool {
    let (x, y) = self.pointer;
    self.input_h > 0 && input_bar::button(self.input_area(), self.res.text.last_row()).contains(x, y)
  }

  pub(super) fn right_click(&mut self) {
    if self.form.is_some() || self.tour.is_some() {
      return;
    }
    if self.picker.is_some() {
      return self.picker_right_click();
    }
    if self.screen.is_some() {
      return self.close_screen();
    }
    if self.pop().is_some() {
      self.close_pop();
      return self.pop_changed();
    }
    if self.card().is_some() {
      self.close_card();
      return self.pop_changed();
    }
    if self.tab_menu().is_some() {
      self.close_tab_menu();
      return self.tab_menu_changed();
    }
    if self.bar().contains(self.pointer.0, self.pointer.1) {
      return self.bar_right_click();
    }
    if self.menu().is_some() {
      self.close_menu();
      return self.menu_changed();
    }
    if self.emote_press(true) {
      return;
    }
    let (x, y) = self.pointer;
    if self.input_h > 0 && self.input_area().contains(x, y) && !self.over_button() && !self.over_upload() {
      return self.input_menu();
    }
    self.line_right_click();
  }
}
