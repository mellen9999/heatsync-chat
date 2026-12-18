// the system clipboard (util/clip.rs: wl-copy / wl-paste, or xclip), run off the ui thread by the net
// thread. paste = ctrl-v or shift-insert; vi yanks and ctrl-c on a selected chat line copy out; a
// picture on the clipboard (and no text) uploads like a dropped file. every failure is a status line
use crate::i18n::t;
use winit::keyboard::{Key, NamedKey};

use super::App;
use crate::model::message::Message;
use crate::model::vi::Mode;
use crate::net::Cmd;
use crate::util::clip::Paste;

// pasted text as one line: newlines and other control chars become spaces
pub fn flat(s: &str) -> String {
  crate::util::blank(s).collect()
}

// what copy message copies (menu, ctrl-c on a picked line, the hover button): the words alone, emotes as their
// names. no sender, no time, no hidden marks. a drag across rows keeps its own "name: text" (textsel::line_text)
pub fn line_text(m: &Message) -> String {
  crate::model::textsel::clean(m.body.trim()).trim().to_owned()
}

// what copy → input puts in the box: the words, one line, and a space to keep typing after (ext mcQuoteToInput)
pub fn quote_text(m: &Message) -> String {
  format!("{} ", flat(&crate::model::textsel::clean(m.body.trim())))
}

pub fn is_paste(key: &Key<&str>, ctrl: bool, shift: bool) -> bool {
  match key {
    Key::Character("v" | "V") => ctrl,
    Key::Named(NamedKey::Insert) => shift && !ctrl,
    _ => false,
  }
}

impl App {
  // text to the clipboard; `done` is said once it is there (empty = nothing said). a failure says why
  pub(super) fn copy(&mut self, text: &str, done: impl Into<String>) {
    if !text.is_empty() {
      self.net.send(Cmd::Copy { text: text.to_owned(), done: done.into() });
    }
  }

  // ctrl-c on a selected chat line: the line menu's copy message
  pub(super) fn copy_selected(&mut self) {
    let Some(m) = self.tabs.get(self.active).and_then(|t| t.view.selected()) else { return };
    let s = line_text(m);
    self.copy_message(&s);
  }

  // the hover copy button: the same copy for the line `seq`, picked or not
  pub(super) fn copy_line_at(&mut self, seq: i64) {
    let Some(m) = self.tabs.get(self.active).and_then(|t| t.view.message(seq)) else { return };
    let s = line_text(m);
    self.copy_message(&s);
  }

  // the one way a line's text goes to the clipboard, menu and hover button alike
  fn copy_message(&mut self, s: &str) {
    self.copy(s, t("app.clip.message_copied"));
  }

  // a line's public heatsync link: a feed post's page, or (ext buildRowPermalink) a chat line's log permalink: its
  // room, its id, its own utc day. only someone's chat line in a room heatsync archives has one
  pub(super) fn link_of(&self, m: &crate::model::message::Message) -> Option<String> {
    if !m.kind.said() || m.id.is_empty() {
      return None;
    }
    // a feed post's is its own page on the site (ext feed-share.js), not a chat log
    if let Some(p) = self.row_post(m) {
      return crate::model::post::link(&p.id);
    }
    crate::model::logs::permalink(m.platform, &self.room_of(m)?, &m.id, m.ts)
  }

  // copy link: the selected line's permalink
  pub(super) fn copy_link_selected(&mut self) {
    let Some(url) = self.tabs.get(self.active).and_then(|t| t.view.selected()).and_then(|m| self.link_of(m)) else {
      return;
    };
    self.copy(&url, t("app.clip.link_copied"));
  }

  // copy name: the selected line's sender
  pub(super) fn copy_name(&mut self) {
    let Some(n) = self.tabs.get(self.active).and_then(|t| t.view.selected()).map(|m| m.nick.to_string()) else {
      return;
    };
    self.copy(&n, t("app.clip.name_copied"));
  }

  // copy → input: the selected line's words into the message box
  pub(super) fn quote_selected(&mut self) {
    let Some(q) = self.tabs.get(self.active).and_then(|t| t.view.selected()).map(quote_text) else { return };
    if !q.trim().is_empty() {
      self.type_into_line(&q);
    }
  }

  // where a paste would land right now: Some(true) the picker's search box, Some(false) the form, prompt
  // or message line, None nowhere
  fn paste_dest(&self) -> Option<bool> {
    let to_picker =
      self.prompt.is_none() && self.picker.as_ref().is_some_and(|p| p.focus == crate::model::picker::Focus::Search);
    let to_line = self.prompt.is_some()
      || self.form.is_some()
      || (self.picker.is_none() && self.menu().is_none() && self.mode == Mode::Insert);
    (to_picker || to_line).then_some(to_picker)
  }

  // ctrl-v / shift-insert. true when the key was a paste and is handled (even if it pastes nothing).
  // the clipboard is read off the ui thread: `on_pasted` gets it
  pub(super) fn paste_key(&mut self, key: &Key<&str>) -> bool {
    if !is_paste(key, self.mods.control_key(), self.mods.shift_key()) {
      return false;
    }
    match self.paste_dest() {
      Some(to_picker) => self.net.send(Cmd::Paste { to_picker }),
      None => return self.picker.is_some() || self.menu().is_some() || self.mode == Mode::Insert,
    }
    true
  }

  // the box's menu: paste into the message line
  pub(super) fn paste_here(&mut self) {
    if self.paste_dest() == Some(false) {
      self.net.send(Cmd::Paste { to_picker: false });
    }
  }

  // what the clipboard held. dropped if the box it was for has gone since (esc, another screen)
  pub(super) fn on_pasted(&mut self, to_picker: bool, got: Result<Paste, String>) {
    if self.paste_dest() != Some(to_picker) {
      return;
    }
    match got {
      Ok(Paste::Text(t)) => self.paste_text(&t, to_picker),
      Ok(Paste::Image(bytes)) if !to_picker => self.paste_picture(bytes),
      Ok(Paste::Image(_) | Paste::Nothing) => self.say(t("app.clip.nothing_to_paste")),
      Err(e) => self.say(e),
    }
  }

  fn paste_text(&mut self, t: &str, to_picker: bool) {
    if to_picker {
      if let Some(p) = &mut self.picker {
        p.type_str(&flat(t));
      }
      self.picker_reveal();
      self.picker_changed();
      return;
    }
    if let Some(f) = &mut self.form {
      // one line per field
      if let Some(l) = f.field_mut() {
        l.insert(t);
        f.err = None;
      }
      return self.wake();
    }
    match self.prompt.as_mut() {
      Some(l) => {
        l.insert(t);
        if self.find.on {
          self.find_live();
        }
      }
      None => {
        self.line.checkpoint(false);
        self.line.enter(t);
        self.complete = None;
      }
    }
    self.input_dirty = true;
    self.wake();
  }

  fn paste_picture(&mut self, bytes: Vec<u8>) {
    if !self.upload_ok() {
      return;
    }
    self.uploading = true;
    self.say(t("app.clip.uploading_pasted"));
    self.net.send(Cmd::Picture(bytes));
    self.input_dirty = true;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  use crate::net::Net;
  use winit::keyboard::ModifiersState;

  type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

  fn room() -> (App, Rx) {
    let (net, rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.mode = Mode::Insert;
    app.mods = ModifiersState::CONTROL;
    (app, rx)
  }

  fn said(app: &App) -> String {
    app.tabs[app.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
  }

  fn sent(rx: &mut Rx) -> Vec<Cmd> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter(|c| matches!(c, Cmd::Copy { .. } | Cmd::Paste { .. } | Cmd::Picture(_)))
      .collect()
  }

  #[test]
  fn a_copy_goes_to_the_net_thread_with_its_done_line() {
    let (mut app, mut rx) = room();
    app.copy("hello", "name copied");
    app.copy("", "nothing to copy");
    assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { text, done }] if text == "hello" && done == "name copied"));
  }

  #[test]
  fn ctrl_v_asks_for_the_clipboard_and_the_answer_lands_in_the_line() {
    let (mut app, mut rx) = room();
    assert!(app.paste_key(&Key::Character("v")));
    assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Paste { to_picker: false }]));
    assert_eq!(app.line.text, "", "nothing is typed until the clipboard answers");
    app.on_pasted(false, Ok(Paste::Text("hi there".into())));
    assert_eq!(app.line.text, "hi there");
  }

  #[test]
  fn an_answer_for_a_box_that_has_gone_is_dropped() {
    let (mut app, mut rx) = room();
    assert!(app.paste_key(&Key::Character("v")));
    let _ = sent(&mut rx);
    // esc in between: normal mode takes no paste
    app.mode = Mode::Normal;
    app.on_pasted(false, Ok(Paste::Text("late".into())));
    assert_eq!(app.line.text, "");
    // and a paste meant for the line is not the picker's
    app.mode = Mode::Insert;
    app.on_pasted(true, Ok(Paste::Text("wrong box".into())));
    assert_eq!(app.line.text, "");
  }

  #[test]
  fn a_pasted_picture_uploads_only_when_logged_in() {
    let (mut app, mut rx) = room();
    app.on_pasted(false, Ok(Paste::Image(vec![1, 2, 3])));
    assert_eq!(said(&app), "log in to upload (ctrl-l)");
    assert!(sent(&mut rx).is_empty() && !app.uploading);
    app.me = Some(crate::net::auth::Me {
      username: "mellen".into(),
      platform: "twitch".into(),
      twitch: Some("mellen".into()),
      twitch_id: Some(1),
      names: vec!["mellen".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.on_pasted(false, Ok(Paste::Image(vec![1, 2, 3])));
    assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Picture(b)] if b == &[1, 2, 3]));
    assert!(app.uploading);
  }

  #[test]
  fn an_empty_or_failed_clipboard_says_so() {
    let (mut app, _rx) = room();
    app.on_pasted(false, Ok(Paste::Nothing));
    assert_eq!(said(&app), "nothing to paste");
    app.on_pasted(false, Err("pasting needs wl-clipboard: paru -S wl-clipboard".into()));
    assert_eq!(said(&app), "pasting needs wl-clipboard: paru -S wl-clipboard");
    assert_eq!(app.line.text, "");
  }

  #[test]
  fn newlines_flatten() {
    assert_eq!(flat("a\nb\r\nc\td"), "a b  c d");
    assert_eq!(flat("plain"), "plain");
  }

  #[test]
  fn paste_keys() {
    assert!(is_paste(&Key::Character("v"), true, false));
    assert!(is_paste(&Key::Character("V"), true, true));
    assert!(!is_paste(&Key::Character("v"), false, false));
    assert!(is_paste(&Key::Named(NamedKey::Insert), false, true));
    assert!(!is_paste(&Key::Named(NamedKey::Insert), false, false));
  }

  #[test]
  fn copy_message_is_the_words_alone() {
    let mut m = Message::system(0, crate::model::message::Platform::Twitch, "x");
    m.nick = "bob".into();
    m.body = "hi there".into();
    assert_eq!(line_text(&m), "hi there");
    m.body = " hi \u{E0100}there\u{200B} ".into();
    assert_eq!(line_text(&m), "hi there");
    // but what the line is made of stays: a zero-width joiner holds an emoji family together
    m.body = "\u{1F468}\u{200D}\u{1F469} \u{E0000}".into();
    assert_eq!(line_text(&m), "\u{1F468}\u{200D}\u{1F469}");
  }

  #[test]
  fn quoting_a_line_is_its_words_flat_with_a_space_after() {
    let mut m = Message::system(0, crate::model::message::Platform::Twitch, "");
    m.body = " hi\nthere  ".into();
    assert_eq!(quote_text(&m), "hi there ");
    // what is quoted goes out again from the box: no hidden marks ride along
    m.body = " hi \u{E0100}there\u{200B}\u{202E} ".into();
    assert_eq!(quote_text(&m), "hi there ");
  }

  // a feed post's link: s on a picked post (and copy link in its row menu) copies the post's own page on the site,
  // built from its id alone with the storage zeros off (ext feed-share.js feedPostLink)
  #[test]
  fn a_post_link_is_its_thread_page_without_the_storage_zeros() {
    assert_eq!(crate::model::post::link("00004a").as_deref(), Some("https://heatsync.org/thread/4a"));
    assert_eq!(crate::model::post::link("000000").as_deref(), Some("https://heatsync.org/thread/0"));
    assert_eq!(crate::model::post::link("abc123").as_deref(), Some("https://heatsync.org/thread/abc123"));
    assert!(
      crate::model::post::link("").is_none()
        && crate::model::post::link("a/b").is_none()
        && crate::model::post::link("0123456789abc").is_none()
    );
  }

  #[test]
  fn s_copies_the_picked_posts_link_and_the_menu_offers_it() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.canvas.resize(720, 360);
    for t in &mut app.tabs {
      t.view.resize(720);
    }
    let feed = app.tabs.iter().position(|t| t.kind == crate::model::tabs::Kind::Feed).expect("a feed tab");
    app.select(feed);
    let mut p = crate::model::post::parse(
      &serde_json::json!({"base36_id": "00004a", "username": "bob", "user_id": "9", "content": "hello feed"}),
    )
    .unwrap();
    p.ts = crate::util::time::now_ms() - 5000;
    app.on_net(crate::net::NetEvent::Feed(crate::net::social::Page {
      view: Default::default(),
      page: 1,
      posts: vec![p],
      hot: false,
      cold: false,
      more: false,
    }));
    app.redraw();
    let h = app.chat_area().h;
    let res = &mut app.res;
    assert!(app.tabs[feed].view.select_id("00004a", res, h));
    while rx.try_recv().is_ok() {}
    app.line_menu_key();
    let rows: Vec<String> = app.pop().map(|p| p.menu.items.iter().map(|r| r.1.clone()).collect()).unwrap_or_default();
    assert!(rows.contains(&"copy link".to_owned()), "{rows:?}");
    app.close_pop();
    let res = &mut app.res;
    app.tabs[feed].view.select_id("00004a", res, h);
    assert!(app.pick_key(winit::keyboard::Key::Character("s")));
    let copied: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        crate::net::Cmd::Copy { text, .. } => Some(text),
        _ => None,
      })
      .collect();
    assert_eq!(copied, ["https://heatsync.org/thread/4a"]);
  }
}
