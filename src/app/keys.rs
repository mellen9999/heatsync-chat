// a key went down: the open layer takes it, else the box's mode (insert types, normal is vim on the box or the chat's own keys)

use super::{App, screen};
use crate::model::tabs::Kind;
use crate::model::vi::{Action, Mode, Vi};
use crate::net::{Cmd, Reply};
use winit::event::KeyEvent;
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

// the keys a shortcut can sit on whose letter is not latin on a cyrillic, greek, hebrew or arabic layout: where
// each is on a us keyboard, plain and with shift
const SPOTS: [(KeyCode, &str, &str); 30] = [
  (KeyCode::KeyA, "a", "A"),
  (KeyCode::KeyB, "b", "B"),
  (KeyCode::KeyC, "c", "C"),
  (KeyCode::KeyD, "d", "D"),
  (KeyCode::KeyE, "e", "E"),
  (KeyCode::KeyF, "f", "F"),
  (KeyCode::KeyG, "g", "G"),
  (KeyCode::KeyH, "h", "H"),
  (KeyCode::KeyI, "i", "I"),
  (KeyCode::KeyJ, "j", "J"),
  (KeyCode::KeyK, "k", "K"),
  (KeyCode::KeyL, "l", "L"),
  (KeyCode::KeyM, "m", "M"),
  (KeyCode::KeyN, "n", "N"),
  (KeyCode::KeyO, "o", "O"),
  (KeyCode::KeyP, "p", "P"),
  (KeyCode::KeyQ, "q", "Q"),
  (KeyCode::KeyR, "r", "R"),
  (KeyCode::KeyS, "s", "S"),
  (KeyCode::KeyT, "t", "T"),
  (KeyCode::KeyU, "u", "U"),
  (KeyCode::KeyV, "v", "V"),
  (KeyCode::KeyW, "w", "W"),
  (KeyCode::KeyX, "x", "X"),
  (KeyCode::KeyY, "y", "Y"),
  (KeyCode::KeyZ, "z", "Z"),
  (KeyCode::Comma, ",", ","),
  (KeyCode::Period, ".", "."),
  (KeyCode::Semicolon, ";", ";"),
  (KeyCode::Slash, "/", "/"),
];

// ctrl + a key whose letter the layout makes non-latin ("м" for the V spot on a russian one): the latin key at
// that spot, so ctrl-v pastes, ctrl-f finds and ctrl-t opens a tab whatever the layout. a layout that has its
// own latin letter there (azerty, dvorak) keeps it, and typing is never touched: only a chord is read this way
pub fn chord_key(key: &Key, physical: PhysicalKey, mods: ModifiersState) -> Option<&'static str> {
  let Key::Character(c) = key else { return None };
  if !mods.control_key() || c.is_ascii() {
    return None;
  }
  let PhysicalKey::Code(code) = physical else { return None };
  let (_, plain, shifted) = SPOTS.iter().find(|s| s.0 == code)?;
  Some(if mods.shift_key() { shifted } else { plain })
}

// vi normal mode on a non-latin layout: a bare letter key (or , . ; /) whose layout letter is not latin is the
// latin key at that spot, so h j k l, w b e, dd and the rest work on a russian, greek or hebrew layout. a
// shifted punctuation key is left alone (its us twin is a different symbol); ctrl/alt chords are `chord_key`'s
// the channel chip a key names with alt and shift down: the digit 1 to 6 (index 0 to 5), or what the us layout's
// shifted digit row types
fn chip_of(c: &str) -> Option<usize> {
  ["1!", "2@", "3#", "4$", "5%", "6^"].iter().position(|k| k.contains(c)).filter(|_| c.len() == 1)
}

// alt-shift with a digit key 1 to 6 by its place on the keyboard, whatever the layout types there
fn chip_digit(physical: PhysicalKey, mods: ModifiersState) -> Option<&'static str> {
  if !mods.alt_key() || !mods.shift_key() || mods.control_key() {
    return None;
  }
  let PhysicalKey::Code(code) = physical else { return None };
  use winit::keyboard::KeyCode::{Digit1, Digit2, Digit3, Digit4, Digit5, Digit6};
  [(Digit1, "1"), (Digit2, "2"), (Digit3, "3"), (Digit4, "4"), (Digit5, "5"), (Digit6, "6")]
    .iter()
    .find(|(k, _)| *k == code)
    .map(|(_, d)| *d)
}

pub fn normal_key(key: &Key, physical: PhysicalKey, mods: ModifiersState) -> Option<&'static str> {
  let Key::Character(c) = key else { return None };
  if mods.control_key() || mods.alt_key() || mods.super_key() || c.is_ascii() {
    return None;
  }
  let PhysicalKey::Code(code) = physical else { return None };
  let (_, plain, shifted) = SPOTS.iter().find(|s| s.0 == code)?;
  // shifted: a letter's capital, never punctuation (its plain and shifted spots are the same string here)
  match (mods.shift_key(), plain == shifted) {
    (false, _) => Some(plain),
    (true, false) => Some(shifted),
    (true, true) => None,
  }
}

// shift, ctrl, alt or super down on its own is not a key press: it only changes what the next key means, and that
// is read from the held state (`mods`). taken as "any other key" it ended the tab cycle before shift-tab could step
// back (the ext and the site skip a bare modifier the same way)
pub fn bare_modifier<S>(key: &Key<S>) -> bool {
  matches!(
    key,
    Key::Named(
      NamedKey::Shift
        | NamedKey::Control
        | NamedKey::Alt
        | NamedKey::AltGraph
        | NamedKey::Super
        | NamedKey::Meta
        | NamedKey::Hyper
        | NamedKey::Fn
        | NamedKey::FnLock
        | NamedKey::CapsLock
        | NamedKey::NumLock
        | NamedKey::ScrollLock
        | NamedKey::Symbol
        | NamedKey::SymbolLock
    )
  )
}

impl App {
  // a key press from the window: its text and the key it names
  pub(super) fn on_key_event(&mut self, ev: &KeyEvent) {
    if bare_modifier(&ev.logical_key) {
      return;
    }
    self.hide_tip();
    let text = ev.text.as_deref();
    if let Some(d) = chip_digit(ev.physical_key, self.mods) {
      return self.on_key(Key::Character(d), None);
    }
    if let Some(c) = chord_key(&ev.logical_key, ev.physical_key, self.mods) {
      return self.on_key(Key::Character(c), text);
    }
    // typing is never rewritten: only normal mode with no text field up, and not while a printable key
    // starts the message (type to start)
    let commands = self.mode == Mode::Normal && !self.wants_text() && !(self.set.type_start && self.hidden());
    match normal_key(&ev.logical_key, ev.physical_key, self.mods).filter(|_| commands) {
      Some(c) => self.on_key(Key::Character(c), text),
      None => self.on_key(ev.logical_key.as_ref(), text),
    }
  }

  pub(super) fn key_insert(&mut self, key: Key<&str>, text: Option<&str>) {
    // an Enter that commits an IME candidate is not a send (the ext's isComposing / keyCode 229 guard): the
    // half-typed line stays in the box
    if key == Key::Named(NamedKey::Enter) && self.ime.composing() {
      return;
    }
    let ctrl = self.mods.control_key();
    if self.global_key(key.clone()) {
      return;
    }
    if self.row_key(&key) {
      return;
    }
    // an empty box has no caret to move: home and end go to the list (the ext's rule); with text they stay the caret's
    if let Key::Named(e @ (NamedKey::Home | NamedKey::End)) = key
      && self.line.text.trim().is_empty()
    {
      return self.list_edge(e == NamedKey::Home);
    }
    self.sync_suggest();
    if self.suggest_key(&key) {
      return;
    }
    if key == Key::Named(NamedKey::Tab) {
      return self.tab_complete(self.mods.shift_key());
    }
    // any other key commits the current candidate; an emote pick joins the recents. esc only ends
    // the cycle (and a reply), keeping the pick. with vi on it goes on to normal mode
    let cycling = self.complete.is_some();
    if let Some((name, url)) = self.complete.take().and_then(|c| c.emote().map(|(n, u)| (n.to_owned(), u.to_owned()))) {
      self.used_emote(&name, &url);
    }
    if cycling && !self.set.vi && key == Key::Named(NamedKey::Escape) {
      self.reply = None;
      self.input_dirty = true;
      return self.wake();
    }
    let recall = matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown));
    let space = key == Key::Named(NamedKey::Space) || text == Some(" ");
    // an edit leaves a ctrl-z step (a run of typed letters is one); anything else ends the run
    let alt = self.mods.alt_key();
    match &key {
      Key::Named(NamedKey::Backspace | NamedKey::Delete) => self.line.checkpoint(false),
      Key::Character("w" | "u" | "k") if ctrl => self.line.checkpoint(false),
      Key::Character(_) | Key::Named(NamedKey::Space) if !ctrl && !alt => self.line.checkpoint(!space),
      _ => self.line.seal(),
    }
    if self.set.vi && key == Key::Named(NamedKey::Escape) {
      self.sync_overlays();
    }
    let whispers = self.kind() == Kind::Whispers;
    let l = &mut self.line;
    match key {
      Key::Named(NamedKey::Escape) if self.set.vi => {
        let empty = l.text.is_empty();
        if empty {
          self.refuse_clear();
          self.reply = None;
          self.edit_end();
        }
        return self.leave_insert();
      }
      Key::Named(NamedKey::Escape) => {
        self.refuse_clear();
        self.reply = None;
        self.edit_end();
        self.find_clear();
        if let Some(v) = self.view() {
          v.deselect();
        }
      }
      Key::Named(NamedKey::Enter) => self.send(),
      Key::Named(NamedKey::Backspace) if ctrl => l.delete_word_back(),
      Key::Named(NamedKey::Backspace) => l.backspace(),
      Key::Named(NamedKey::Delete) => l.delete(),
      Key::Named(NamedKey::ArrowLeft) if ctrl => l.word_left(),
      Key::Named(NamedKey::ArrowRight) if ctrl => l.word_right(),
      Key::Named(NamedKey::ArrowLeft) => l.left(),
      Key::Named(NamedKey::ArrowRight) => l.right(),
      Key::Named(NamedKey::Home) => l.home(),
      Key::Named(NamedKey::End) => l.end(),
      Key::Named(NamedKey::ArrowUp) => {
        l.whispering = whispers;
        l.older();
      }
      Key::Named(NamedKey::ArrowDown) => {
        l.whispering = whispers;
        l.newer();
      }
      Key::Character("e") if ctrl => l.end(),
      Key::Character("w") if ctrl => l.delete_word_back(),
      Key::Character("u") if ctrl => l.clear_to_start(),
      Key::Character("k") if ctrl => l.clear_to_end(),
      Key::Character("z") if ctrl => l.undo(),
      Key::Character("Z" | "y") if ctrl => l.redo(),
      Key::Character("n") if ctrl => {
        self.cycle_send();
      }
      Key::Character(_) | Key::Named(NamedKey::Space) if !ctrl && !alt => {
        // mid-composition the input method owns the text; its commit arrives as an ime event
        if let Some(t) = text.filter(|_| self.ime.accepts_key_text()) {
          l.enter(t);
        }
      }
      _ => return,
    }
    if recall {
      self.chip_recalled();
    } else if space {
      self.chip_spaced();
    }
    self.warm_key();
    self.input_dirty = true;
    self.wake();
  }

  // the list's far ends: the top asks for older lines like reaching it by wheel does, the tail is live again
  fn list_edge(&mut self, top: bool) {
    if top {
      let res = &mut self.res;
      if let Some(t) = self.tabs.get_mut(self.active) {
        t.view.scroll_to_top(res);
      }
      self.logs_edge();
    } else if let Some(v) = self.view() {
      v.scroll_to_bottom();
    }
    self.wake();
  }

  // keys that work in every mode: login, tab switching, page scroll
  pub(super) fn global_key(&mut self, key: Key<&str>) -> bool {
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    let half = self.chat_area().h / 2;
    match key {
      Key::Character("o") if ctrl => self.pick_file(),
      Key::Character("f") if ctrl => self.find_open(),
      Key::Character("g") if ctrl && self.find_on() => self.find_step(1),
      Key::Character("G") if ctrl && self.find_on() => self.find_step(-1),
      Key::Character("t") if ctrl => self.open_form(None),
      Key::Character("p") if ctrl => self.inv_open(),
      // the site's ctrl+k (cmd+k on a mac): the search box. at the end of a line (or in an empty one) ctrl-k has nothing to clear, so it is free; mid-line it still clears to the end
      Key::Character("k") if (ctrl || self.mods.super_key()) && !alt && self.line.cursor >= self.line.text.len() => {
        self.omni_open()
      }
      Key::Character("l") if ctrl => self.login(),
      Key::Character("L") if ctrl => self.net.send(Cmd::Logout),
      Key::Named(NamedKey::Tab) if ctrl => self.select(self.step_tab(self.active, self.mods.shift_key())),
      // alt-shift-1 .. 6: that channel's chip, in or out of the send (a layout that shifts the digit row to symbols
      // still says the same: `chip_digit` names the key by where it sits)
      Key::Character(c) if alt && !ctrl && self.mods.shift_key() && chip_of(c).is_some() => {
        return chip_of(c).is_some_and(|n| self.toggle_leg(n));
      }
      Key::Character(d) if alt && d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
        let n = (d.as_bytes()[0] - b'0') as usize;
        if let Some(i) = self.nth_visible(if n == 0 { 9 } else { n - 1 }) {
          self.select(i);
        }
      }
      Key::Character(c @ ("[" | "]")) if alt && !ctrl => self.select(self.step_tab(self.active, c == "[")),
      Key::Named(NamedKey::Enter) if alt && !ctrl => return self.retry_send(),
      Key::Character("r") if alt && !ctrl => self.row_mode(),
      // alt-o: the open tab in a window of its own; in that window, back where it was
      Key::Character("o") if alt && !ctrl => self.pop_toggle(),
      Key::Character("m") if alt && !ctrl => self.tab_menu_key_open(),
      // alt-t: the next channel alone (ctrl-n does the same)
      Key::Character("t") if alt && !ctrl => return self.cycle_send(),
      Key::Named(NamedKey::PageDown) => self.scroll(-half * 2),
      Key::Named(NamedKey::PageUp) => self.scroll(half * 2),
      _ => return false,
    }
    true
  }

  // a key went down; a dm being written then tells its other side (typingout.rs)
  pub(super) fn on_key(&mut self, k: Key<&str>, t: Option<&str>) {
    self.key_down(k, t);
    self.dm_typing_out(std::time::Instant::now());
  }

  // the open layer first (form, screen, picture, prompt, picker, menus, the chat logs), then the box's mode
  fn key_down(&mut self, k: Key<&str>, t: Option<&str>) {
    if bare_modifier(&k) {
      return;
    }
    if self.zoom_key(&k) {
      return;
    }
    if self.tour.is_some() {
      return self.tour_key(k);
    }
    if self.form.is_some() {
      if self.paste_key(&k) {
        return;
      }
      return self.form_key(k, t);
    }
    if self.mods.control_key() && k == Key::Character(",") {
      return self.toggle_screen(screen::Page::Settings);
    }
    if self.mods.control_key() && k == Key::Character("b") {
      return self.toggle_following();
    }
    if k == Key::Named(NamedKey::F1) || (self.mods.control_key() && k == Key::Character("/")) {
      return self.toggle_screen(screen::Page::Keys);
    }
    if self.screen.is_some() {
      return self.screen_key(k, t);
    }
    if self.img_view.is_some() {
      return self.img_key(k);
    }
    if self.mods.control_key() && k == Key::Character(";") {
      return self.toggle_picker();
    }
    if self.paste_key(&k) {
      return;
    }
    if self.prompt.is_some() {
      return self.prompt_key(k, t);
    }
    // a tile's menu opened over the picker takes the keys first
    if self.picker.is_some() && self.menu().is_some() {
      return self.menu_key(k);
    }
    if self.picker.is_some() {
      return self.picker_key(k, t);
    }
    if self.pop().is_some() {
      return self.pop_key(k);
    }
    if self.card().is_some() {
      return self.card_key(k);
    }
    if self.tab_menu().is_some() {
      return self.tab_menu_key(k);
    }
    if self.rover.is_some() {
      return self.rover_key(k);
    }
    if self.menu().is_some() {
      return self.menu_key(k);
    }
    if self.select_key(&k) {
      return;
    }
    if self.replay_key(k.clone()) {
      return;
    }
    if self.logs_key(k.clone()) {
      return;
    }
    if self.login_esc(&k) {
      return;
    }
    match self.mode {
      Mode::Insert => self.key_insert(k, t),
      // type to start: the key that opens the box is the first one typed in it
      Mode::Normal if self.types_to_start(&k) => {
        self.enter_insert();
        self.key_insert(k, t)
      }
      Mode::Normal => self.key_normal(k),
    }
  }

  // vi normal mode with the bar hidden and `type_start` on: a printable key starts the message. space stays the
  // chat leader (a message never opens with one), hjkl stay the tabs' when `hjkl_tabs` lends them, ctrl/alt chords
  // and a picked line or half-typed leader are the chat's
  fn types_to_start(&self, k: &Key<&str>) -> bool {
    let Key::Character(c) = k else { return false };
    self.set.type_start
      && self.hidden()
      && self.chord.is_none()
      && !self.selecting()
      && !self.mods.control_key()
      && !self.mods.alt_key()
      && self.hjkl_tab_key(c).is_none()
  }

  // `hjkl_tabs`: which way a key steps the tabs (false = next, true = previous), only while the box is empty
  fn hjkl_tab_key(&self, c: &str) -> Option<bool> {
    if !self.set.hjkl_tabs || !self.line.text.is_empty() {
      return None;
    }
    match c {
      "j" | "l" => Some(false),
      "k" | "h" => Some(true),
      _ => None,
    }
  }

  // vi normal mode: a picked line's keys first, then the space leader's chat commands, then vim on the box
  pub(super) fn key_normal(&mut self, key: Key<&str>) {
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    if self.global_key(key.clone()) {
      return;
    }
    if self.chord.take() == Some(' ') {
      self.leader_key(key);
      return self.wake();
    }
    if self.selecting() && self.pick_key(key.clone()) {
      return;
    }
    let idle = self.vi.idle();
    let half = self.chat_area().h / 2;
    match key {
      Key::Named(NamedKey::Space) if idle && !ctrl && !alt => {
        self.chord = Some(' ');
        return self.wake();
      }
      Key::Character("t" | "T") if self.vi.g_pending() => {
        self.vi.abort();
        return self.select(self.step_tab(self.active, key == Key::Character("T")));
      }
      Key::Character(c @ ("h" | "j" | "k" | "l")) if idle && !ctrl && !alt && self.hjkl_tab_key(c).is_some() => {
        return self.select(self.step_tab(self.active, self.hjkl_tab_key(c) == Some(true)));
      }
      Key::Character("v") if idle && !ctrl => return self.select_start(),
      Key::Character("?") if idle => return self.open_screen(screen::Page::Keys),
      // vim's own / n N search the box, which is one line: here they search the chat
      Key::Character("/") if idle && !ctrl => return self.find_open(),
      Key::Character("n") if idle && !ctrl && self.find_on() => return self.find_step(1),
      Key::Character("N") if idle && !ctrl && self.find_on() => return self.find_step(-1),
      Key::Character("d") if ctrl => return self.scroll(-half),
      Key::Character("u") if ctrl => return self.scroll(half),
      Key::Character("w") if ctrl => return self.close_tab(),
      Key::Named(NamedKey::Escape) if idle && self.feed_back() => return,
      _ => {}
    }
    let name = match key {
      Key::Character("r") if ctrl => "<c-r>",
      _ if ctrl || alt => return,
      Key::Character(c) => c,
      Key::Named(NamedKey::Space) => " ",
      Key::Named(NamedKey::Escape) => "Esc",
      Key::Named(NamedKey::Enter) => "Enter",
      Key::Named(NamedKey::Backspace) => "Backspace",
      Key::Named(NamedKey::Delete) => "Delete",
      Key::Named(NamedKey::ArrowUp) => "Up",
      Key::Named(NamedKey::ArrowDown) => "Down",
      Key::Named(NamedKey::ArrowLeft) => "Left",
      Key::Named(NamedKey::ArrowRight) => "Right",
      Key::Named(NamedKey::Home) => "Home",
      Key::Named(NamedKey::End) => "End",
      _ => return,
    };
    self.sync_overlays();
    let act = self.vi.key(&mut self.line, name);
    if let Some(y) = self.vi.take_fresh() {
      self.copy(&y, "");
    }
    match act {
      Action::None => {}
      Action::Insert => self.mode = Mode::Insert,
      Action::Send => {
        self.mode = Mode::Insert;
        self.send();
      }
      Action::HistoryOlder => {
        self.line.whispering = self.kind() == Kind::Whispers;
        self.line.older();
        Vi::settle(&mut self.line);
        self.chip_recalled();
      }
      Action::HistoryNewer => {
        self.line.whispering = self.kind() == Kind::Whispers;
        self.line.newer();
        Vi::settle(&mut self.line);
        self.chip_recalled();
      }
      Action::Leave => {
        if !self.find_clear() {
          self.reply = None;
          self.edit_end();
        }
      }
    }
    self.complete = None;
    self.input_dirty = true;
    self.wake();
  }

  // `r` on the selected line: reply to it on its own platform
  pub(super) fn reply_selected(&mut self) {
    self.reply_to(None);
  }

  // reply to the line `seq` (None: the picked one) on its own platform: the line menu's reply, and the
  // hover button's
  pub(super) fn reply_to(&mut self, seq: Option<i64>) {
    // a whisper or dm line answers in private
    if self.whisper_line_reply(seq) {
      return;
    }
    let Some(t) = self.tabs.get(self.active).filter(|t| t.kind == Kind::Chat) else { return };
    let Some(m) = (match seq {
      Some(s) => t.view.message(s),
      None => t.view.selected(),
    }) else {
      return;
    };
    // a feed post a chat tab holds: the answer is a post in its thread, not a line on a platform
    if let Some(p) = self.row_post(m).cloned() {
      self.feed.answer(&p);
      return self.type_into_line("/re ");
    }
    let Some(t) = self.tabs.get_mut(self.active) else { return };
    let Some(m) = (match seq {
      Some(s) => t.view.message(s),
      None => t.view.selected(),
    }) else {
      return;
    };
    if m.id.is_empty() {
      return self.say(crate::i18n::t("keys.reply.cannot"));
    }
    let p = m.platform;
    // the channel the line was said in: stamped when the tab reads several of its platform, else the tab's own
    let stamped = m.x.as_deref().map(|x| &x.src).filter(|c| !c.is_empty()).cloned();
    let chan = stamped.or_else(|| t.sources.iter().find(|s| s.0 == p).map(|s| s.1.clone())).unwrap_or_default();
    let reply = Reply { platform: p, chan: chan.clone(), id: m.id.clone(), nick: m.nick.clone(), text: m.body.clone() };
    if let Some(i) = t.source_at(p, &chan) {
      t.target = i;
    }
    self.reply = Some(reply);
    self.enter_insert();
  }

  pub(super) fn select_start(&mut self) {
    let h = self.chat_area().h;
    let res = &mut self.res;
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.select_start(res, h);
    }
    self.wake();
  }

  pub(super) fn select_move(&mut self, by: i32) {
    let h = self.chat_area().h;
    let res = &mut self.res;
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.select_move(by, res, h);
    }
    self.wake();
  }

  pub(super) fn selecting(&self) -> bool {
    self.tabs.get(self.active).is_some_and(|t| t.view.selected().is_some() || t.view.picked_run())
  }

  // alt-r: the pick cursor without vi (the ext's row mode). the keys are a picked line's own (`pick_key`); letters
  // that mean nothing there are swallowed so they never land in the box; esc, or any way of letting go, ends it
  pub(super) fn row_mode(&mut self) {
    if self.set.vi && self.mode == Mode::Insert {
      self.leave_insert();
    }
    self.select_start();
    self.rows = self.selecting() && !self.set.vi;
  }

  fn row_key(&mut self, key: &Key<&str>) -> bool {
    if !self.rows {
      return false;
    }
    if !self.selecting() {
      self.rows = false;
      return false;
    }
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    // g / G / home / end: first and last line, as the ext's row mode
    let edge = match key {
      Key::Character("g") | Key::Named(NamedKey::Home) => Some(true),
      Key::Character("G") | Key::Named(NamedKey::End) => Some(false),
      _ => None,
    };
    if let Some(first) = edge.filter(|_| !ctrl && !alt) {
      let h = self.chat_area().h;
      let res = &mut self.res;
      if let Some(t) = self.tabs.get_mut(self.active) {
        t.view.select_edge(first, res, h);
      }
      self.wake();
      return true;
    }
    let mut took = self.pick_key(key.clone());
    // enter on a plain chat line opens its menu, as in the ext
    if !took && *key == Key::Named(NamedKey::Enter) && self.kind() == Kind::Chat {
      self.line_menu_key();
      took = true;
    }
    self.rows = self.selecting();
    took || (matches!(key, Key::Character(_) | Key::Named(NamedKey::Space)) && !ctrl && !alt)
  }

  // a picked line's keys: j/k move it, r replies, esc lets go. false = not one of them (vi gets it)
  pub(super) fn pick_key(&mut self, key: Key<&str>) -> bool {
    if self.hints.is_some() && self.hints_key(&key) {
      return true;
    }
    if self.view().is_some_and(|v| v.visual_on()) && self.visual_key(&key) {
      return true;
    }
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    match key {
      Key::Character("j") | Key::Named(NamedKey::ArrowDown) if !ctrl => self.select_move(1),
      Key::Character("k") | Key::Named(NamedKey::ArrowUp) if !ctrl => self.select_move(-1),
      Key::Named(NamedKey::Enter) if self.view().is_some_and(|v| v.picked_run()) => {
        if let Some(v) = self.view() {
          v.toggle_run_picked();
        }
        self.wake();
      }
      Key::Named(NamedKey::Enter) if self.kind() == Kind::Mentions => self.jump_to_mention(),
      Key::Named(NamedKey::Enter) if self.feedish() => self.feed_activate(),
      Key::Character("u") if !ctrl && self.feedish() => self.feed_vote(),
      Key::Character("r") if !ctrl && self.feedish() => self.feed_reply(),
      Key::Character("h") | Key::Named(NamedKey::Escape) | Key::Named(NamedKey::Backspace)
        if !ctrl && self.feed_back() => {}
      Key::Named(NamedKey::Enter) if self.kind() == Kind::Whispers => self.whisper_activate(),
      Key::Character("r") if !ctrl && self.kind() == Kind::Whispers => self.whisper_reply_selected(),
      Key::Character("x") if !ctrl && self.kind() == Kind::Whispers => self.dm_delete_ask(),
      Key::Character("t") if self.chain_wanted(&key) => self.chain_key(),
      Key::Character("r") if !ctrl => self.reply_selected(),
      Key::Character("m") if !ctrl => self.line_menu_key(),
      Key::Character("c") if !ctrl => self.card_selected(),
      Key::Character("s") if !ctrl && !alt && self.feedish() => self.copy_link_selected(),
      Key::Character("o") if !ctrl && !alt => self.open_selected_link(),
      Key::Character("c") if ctrl => self.copy_selected(),
      Key::Character("f") if !ctrl && !alt && self.hints_begin() => {}
      Key::Character("v") if !ctrl && !alt && self.visual_begin() => {}
      Key::Named(NamedKey::Escape) | Key::Character("v") if !ctrl => {
        if let Some(v) = self.view() {
          v.deselect();
        }
        self.wake();
      }
      _ => return false,
    }
    true
  }

  // space then a key (the ext's leader): chat commands that vim's keys would otherwise take
  pub(super) fn leader_key(&mut self, key: Key<&str>) {
    let Key::Character(c) = key else { return };
    match c {
      "/" => self.find_open(),
      "n" if self.find_on() => self.find_step(1),
      "N" if self.find_on() => self.find_step(-1),
      "]" => self.select(self.step_tab(self.active, false)),
      "[" => self.select(self.step_tab(self.active, true)),
      "s" => self.streamer_reveal(),
      // the pin's × first; with none up, the prediction banner's
      "x" if self.pin_bar.h > 0 => self.pin_x(),
      "x" => self.pred_x(),
      "p" => self.pred_here(),
      "t" => self.rover_open(),
      "w" => self.watch_here(),
      "$" => self.sub_here(),
      "b" => self.toggle_saved(),
      "g" => {
        let res = &mut self.res;
        if let Some(t) = self.tabs.get_mut(self.active) {
          t.view.scroll_to_top(res);
        }
        self.whispers_edge();
      }
      "G" => {
        if let Some(v) = self.view() {
          v.scroll_to_bottom();
        }
      }
      "r" => {
        let res = &mut self.res;
        if let Some(t) = self.tabs.get_mut(self.active) {
          t.view.jump_read(res);
        }
      }
      "R" => {
        if let Some(v) = self.view() {
          v.clear_read();
        }
      }
      d if d.len() == 1 && (b'1'..=b'9').contains(&d.as_bytes()[0]) => {
        if let Some(i) = self.nth_visible((d.as_bytes()[0] - b'1') as usize) {
          self.select(i);
        }
      }
      _ => {}
    }
  }
}

#[cfg(test)]
mod chord_tests {
  use super::*;

  const CTRL: ModifiersState = ModifiersState::CONTROL;

  fn chord(c: &str, code: KeyCode, mods: ModifiersState) -> Option<&'static str> {
    chord_key(&Key::Character(c.into()), PhysicalKey::Code(code), mods)
  }

  #[test]
  fn ctrl_on_a_cyrillic_or_greek_layout_is_the_latin_key_at_that_spot() {
    assert_eq!(chord("м", KeyCode::KeyV, CTRL), Some("v"));
    assert_eq!(chord("с", KeyCode::KeyC, CTRL), Some("c"));
    assert_eq!(chord("ψ", KeyCode::KeyC, CTRL), Some("c"), "greek");
    assert_eq!(chord("א", KeyCode::KeyT, CTRL), Some("t"), "hebrew");
    assert_eq!(chord("б", KeyCode::Comma, CTRL), Some(","), "ctrl-, opens settings");
    assert_eq!(chord("ж", KeyCode::Semicolon, CTRL), Some(";"), "ctrl-; opens the picker");
    // redo is ctrl-shift-z: the shifted letter, as a latin layout names it
    assert_eq!(chord("Я", KeyCode::KeyZ, CTRL | ModifiersState::SHIFT), Some("Z"));
  }

  #[test]
  fn nothing_else_is_rewritten() {
    // a latin letter is the layout's own word (azerty's ctrl-a sits on the Q spot)
    assert_eq!(chord("a", KeyCode::KeyQ, CTRL), None);
    // typing is typing: no ctrl, no change; alt alone neither
    assert_eq!(chord("м", KeyCode::KeyV, ModifiersState::empty()), None);
    assert_eq!(chord("м", KeyCode::KeyV, ModifiersState::ALT), None);
    // a spot with no latin twin, and a key with no place at all
    assert_eq!(chord("ё", KeyCode::Backquote, CTRL), None);
    let unknown = PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified);
    assert_eq!(chord_key(&Key::Character("м".into()), unknown, CTRL), None);
    assert_eq!(chord_key(&Key::Named(NamedKey::Enter), PhysicalKey::Code(KeyCode::KeyV), CTRL), None);
  }

  const NONE: ModifiersState = ModifiersState::empty();

  fn normal(c: &str, code: KeyCode, mods: ModifiersState) -> Option<&'static str> {
    normal_key(&Key::Character(c.into()), PhysicalKey::Code(code), mods)
  }

  #[test]
  fn normal_mode_letters_are_the_latin_key_at_that_spot_on_a_non_latin_layout() {
    assert_eq!(normal("о", KeyCode::KeyJ, NONE), Some("j"), "russian j");
    assert_eq!(normal("р", KeyCode::KeyH, NONE), Some("h"));
    assert_eq!(normal("л", KeyCode::KeyK, NONE), Some("k"));
    assert_eq!(normal("д", KeyCode::KeyL, NONE), Some("l"));
    assert_eq!(normal("ξ", KeyCode::KeyJ, NONE), Some("j"), "greek");
    assert_eq!(normal("ח", KeyCode::KeyJ, NONE), Some("j"), "hebrew");
    assert_eq!(normal("п", KeyCode::KeyG, ModifiersState::SHIFT), Some("G"), "G jumps to the end");
    assert_eq!(normal("ю", KeyCode::Period, NONE), Some("."));
  }

  #[test]
  fn normal_mode_leaves_everything_else_alone() {
    // a latin letter is the layout's own (azerty, dvorak)
    assert_eq!(normal("j", KeyCode::KeyJ, NONE), None);
    // chords belong to chord_key, not here
    assert_eq!(normal("о", KeyCode::KeyJ, ModifiersState::CONTROL), None);
    assert_eq!(normal("о", KeyCode::KeyJ, ModifiersState::ALT), None);
    // a shifted punctuation key is a different symbol than its us twin
    assert_eq!(normal("Б", KeyCode::Comma, ModifiersState::SHIFT), None);
    // no place on the keyboard, no latin twin, not a character
    assert_eq!(normal("ё", KeyCode::Backquote, NONE), None);
    assert_eq!(
      normal_key(
        &Key::Character("о".into()),
        PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
        NONE
      ),
      None
    );
    assert_eq!(normal_key(&Key::Named(NamedKey::Enter), PhysicalKey::Code(KeyCode::KeyJ), NONE), None);
  }
}
