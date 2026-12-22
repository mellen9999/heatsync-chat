// the feed post actions (ext feed-engage.js + input.js row menu): upvote, bookmark, edit and delete
// your own, `op to feed` from a chat line, and `/op` `/re`. they all act on the line picked, wherever a
// post shows (the feed tab, an open thread, an inline line in a chat tab). logged out only bookmark and report show (no account
// needed), plus edit and delete on a post this device holds the key to. every change shows at once and a refusal puts it back with a plain line saying so
use super::App;
use super::feed::{login_first, try_again};
use super::overlay::Overlay;
use super::pop::{Act, Pop};
use crate::i18n::{f, t};
use crate::model::engage::{self, CHECK_CHUNK};
use crate::model::feed::MORE_ID;
use crate::model::message::Message;
use crate::model::post::Post;
use crate::model::postcmd::{self, Cmd as Slash};
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::social;
use crate::store;
use crate::util::time::now_ms;

// a post being edited: its words are in the box, and the draft that was there waits to come back
pub struct Edit {
  pub id: Box<str>,
  busy: bool,
  draft: String,
}

// what the post rows of the line menu depend on
pub struct PostCtx {
  // logged out: the bookmark row (kept on this device) and the report row (the site's no-account door); nothing
  // else acts without a login
  pub out: bool,
  pub own: bool,
  pub voted: bool,
  pub marked: bool,
  // ms left to edit it; None = the window is shut
  pub left: Option<i64>,
}

// after the note row: upvote (never your own post), bookmark, and report (never your own), worded as the site words them
pub fn engage_rows(c: &PostCtx) -> Vec<(Act, String)> {
  let mut rows = Vec::new();
  if !c.own && !c.out {
    rows.push((Act::Upvote, if c.voted { t("app.engage.remove_upvote") } else { t("app.engage.upvote") }.into()));
  }
  rows.push((Act::Bookmark, if c.marked { t("app.engage.remove_bookmark") } else { t("app.engage.bookmark") }.into()));
  if !c.own {
    rows.push((Act::Report, t("app.engage.report").into()));
  }
  rows
}

// last, for your own post: edit with its clock, then delete
pub fn own_rows(c: &PostCtx) -> Vec<(Act, String)> {
  if !c.own {
    return Vec::new();
  }
  let edit = match c.left {
    Some(ms) => f("app.engage.edit_left", &[("left", &engage::clock(ms))]),
    None => t("app.engage.edit_expired").into(),
  };
  vec![(Act::Edit, edit), (Act::Delete, t("app.engage.delete").into())]
}

impl App {
  // the post a line is, if it is one: a feed row, or an inline line the feed put in a chat tab (its
  // `>>id` head is what tells it from a chat line whose id happens to look like one)
  pub(super) fn row_post(&self, m: &Message) -> Option<&Post> {
    let head = m.x.as_ref()?.head.first()?;
    if m.id.is_empty() || &*m.id == MORE_ID || !head.text.starts_with(">>") {
      return None;
    }
    self.feed.find(&m.id)
  }

  fn selected_row_post(&self) -> Option<&Post> {
    let m = self.tabs.get(self.active)?.view.selected()?;
    self.row_post(m)
  }

  pub(super) fn selected_row_post_id(&self) -> Option<Box<str>> {
    self.selected_row_post().map(|p| p.id.clone())
  }

  fn is_mine(&self, p: &Post) -> bool {
    self.keyed(&p.id) || self.my_name().is_some_and(|n| n.eq_ignore_ascii_case(&p.user))
  }

  // this device holds the key to the post (made here, signed out)
  fn keyed(&self, id: &str) -> bool {
    self.post_keys.get(id).is_some()
  }

  // logged out it carries only the bookmark and report rows (see PostCtx.out), and your own post's edit and delete
  // when this device holds its key: the bookmark stays (it needs no account) and report goes (never your own)
  pub(super) fn post_ctx(&self, p: &Post) -> Option<PostCtx> {
    Some(PostCtx {
      out: self.me.is_none(),
      own: self.is_mine(p),
      voted: p.voted,
      marked: self.feed.marks.get(&p.id),
      left: engage::edit_left(p.ts, now_ms()),
    })
  }

  // a post's line in a chat tab changed (a vote, an edit): redraw it where it sits
  pub(super) fn refresh_inline(&mut self, id: &str) {
    let Some(p) = self.feed.find(id).cloned() else { return };
    let m = self.inline_line(&p);
    for t in self.tabs.iter_mut().filter(|t| t.kind == Kind::Chat) {
      t.chat().replace(id, m.clone());
    }
    self.wake();
  }

  // ask the server which of the posts on screen you bookmarked (once each, at most 100 a trip)
  pub(super) fn marks_load(&mut self) {
    if self.me.is_none() {
      return self.marks_local();
    }
    let ids = self.feed.marks_wanted();
    for c in ids.chunks(CHECK_CHUNK) {
      self.net.send(Cmd::Social(social::Cmd::BookmarkCheck { ids: c.to_vec() }));
    }
  }

  pub(super) fn on_marks(&mut self, ids: Vec<Box<str>>, res: Result<Vec<(Box<str>, bool)>, u16>) {
    self.feed.marks.checked(&ids, res.ok());
  }

  pub(super) fn feed_bookmark(&mut self) {
    let Some(id) = self.selected_row_post_id() else { return };
    if let Some(on) = self.feed.marks.begin(&id) {
      self.bookmark_send(id, on);
    }
  }

  pub(super) fn on_bookmarked(&mut self, id: Box<str>, on: bool, res: Result<(), u16>) {
    self.feed.marks.end(&id, on, res.is_ok());
    self.saved_settled(&id, on, res.is_ok());
    match res {
      Ok(()) => self.say(if on { t("app.engage.bookmarked") } else { t("app.engage.bookmark_removed") }),
      Err(401) => {
        self.lapsed();
        self.say(login_first())
      }
      Err(_) => self.say(try_again()),
    }
  }

  // edit: the post's words go into the box, enter saves, esc drops it (like a reply)
  pub(super) fn edit_begin(&mut self) {
    let Some(p) = self.selected_row_post().cloned() else { return };
    if !self.is_mine(&p) {
      return;
    }
    if engage::edit_left(p.ts, now_ms()).is_none() {
      return self.say(t("app.engage.edit_too_late"));
    }
    let draft = match self.edit.take() {
      Some(e) => e.draft,
      None => std::mem::take(&mut self.line.text),
    };
    self.line.load(p.text.replace('\n', " "));
    self.edit = Some(Edit { id: p.id, busy: false, draft });
    self.complete = None;
    self.reply = None;
    self.enter_insert();
    self.input_dirty = true;
    self.wake();
  }

  // out of edit mode, the draft that was in the box coming back
  pub(super) fn edit_end(&mut self) {
    if let Some(e) = self.edit.take() {
      self.line.load(e.draft);
      self.after_send();
    }
  }

  // enter while editing
  pub(super) fn edit_send(&mut self) {
    let Some(e) = self.edit.as_mut().filter(|e| !e.busy) else { return };
    let id = e.id.clone();
    let text = self.line.text.trim().to_owned();
    if text.is_empty() {
      return self.say(t("app.engage.empty"));
    }
    if engage::too_long(&text) {
      return self.say(t("app.engage.too_long"));
    }
    if self.feed.find(&id).is_some_and(|p| p.text.replace('\n', " ") == text) {
      return self.edit_end();
    }
    if let Some(e) = &mut self.edit {
      e.busy = true;
    }
    let key = self.post_keys.get(&id).map(Into::into);
    self.net.send(Cmd::Social(social::Cmd::Edit { id, text, key }));
  }

  pub(super) fn on_edited(&mut self, id: Box<str>, res: Result<Box<str>, u16>) {
    let mine = self.edit.as_ref().is_some_and(|e| e.id == id);
    match res {
      Ok(text) => {
        self.feed.edited(&id, &text);
        self.refresh_inline(&id);
        self.feed_show();
        if mine {
          self.edit_end();
        }
        self.say(t("app.engage.edited"));
      }
      Err(status) => {
        // the words stay in the box so a refused edit is never lost
        if let Some(e) = self.edit.as_mut().filter(|e| e.id == id) {
          e.busy = false;
        }
        if status == 401 {
          self.lapsed();
        }
        let keyed = self.keyed(&id);
        if keyed && matches!(status, 404 | 410) {
          self.forget_key(&id);
        }
        self.say(match status {
          401 => login_first(),
          400 => t("app.engage.edit_refused"),
          // inside the ten minutes a refusal is the key the site does not take: it is what only this device has
          403 if keyed && self.edit_window_open(&id) => t("app.engage.device_key"),
          403 => t("app.engage.edit_late"),
          404 | 410 => t("app.engage.edit_gone"),
          429 => t("app.engage.edit_slow"),
          _ => try_again(),
        });
      }
    }
  }

  // delete asks first: it can't be undone
  pub(super) fn delete_ask(&mut self) {
    let Some(p) = self.selected_row_post().cloned() else { return };
    if !self.is_mine(&p) {
      return;
    }
    self.pending_delete = Some(p.id);
    let chat = self.chat_area();
    let rows = vec![(Act::DeletePost, t("app.engage.yes_delete").to_owned()), (Act::No, t("app.cancel").to_owned())];
    self.overlay =
      Some(Overlay::Pop(Pop::ask(t("app.engage.delete_ask").into(), (chat.x + 24, chat.y + chat.h / 4), rows)));
    self.pop_changed();
  }

  pub(super) fn delete_go(&mut self) {
    if let Some(id) = self.pending_delete.take() {
      let key = self.post_keys.get(&id).map(Into::into);
      self.net.send(Cmd::Social(social::Cmd::Delete { id, key }));
    }
  }

  pub(super) fn on_deleted(&mut self, id: Box<str>, res: Result<(), u16>) {
    match res {
      Ok(()) => {
        self.forget_key(&id);
        // an inline line in a chat tab reads "message deleted"
        self.post_gone(&id, true);
        self.say(t("app.engage.deleted"));
      }
      Err(401) => {
        self.lapsed();
        self.say(login_first())
      }
      Err(403) if self.keyed(&id) => self.say(t("app.engage.device_key")),
      Err(403) => self.say(t("app.engage.not_yours")),
      Err(_) => self.say(t("app.engage.delete_failed")),
    }
  }

  // the post is gone: its key is no use
  pub(super) fn forget_key(&mut self, id: &str) {
    if self.post_keys.forget(id) {
      self.save_post_keys();
    }
  }

  pub(super) fn save_post_keys(&self) {
    let name = crate::model::postkeys::FILE;
    if self.post_keys.is_empty() {
      store::remove(name);
    } else {
      let _ = store::write(name, &self.post_keys.text());
    }
  }

  // the ten minutes are still open for this post (as far as this device's clock says)
  fn edit_window_open(&self, id: &str) -> bool {
    self.feed.find(id).is_some_and(|p| engage::edit_left(p.ts, now_ms()).is_some())
  }

  // op to feed on a chat line: `/op @name: words` in the box, to read and send
  pub(super) fn op_to_feed(&mut self) {
    let Some(m) = self.tabs.get(self.active).and_then(|t| t.view.selected()) else { return };
    match engage::op_line(&m.nick, &m.body) {
      Some(line) => self.type_into_line(&line),
      None => self.say(t("app.engage.nothing")),
    }
  }

  // `/op <text>` and `/re <text>`; the line stays recoverable in the box if the post fails
  pub(super) fn post_slash(&mut self, cmd: Slash) {
    let (word, text, usage) = match cmd {
      Slash::Op(t) => ("/op", t, postcmd::OP_USAGE),
      Slash::Re(t) => ("/re", t, postcmd::RE_USAGE),
    };
    if text.is_empty() {
      return self.say(crate::i18n::t(usage));
    }
    let reply_to = if word == "/re" {
      match self.feed.last_op() {
        Some(id) => Some(id),
        None => return self.say(t("app.engage.no_post")),
      }
    } else {
      None
    };
    self.publish(text.clone(), reply_to, format!("{word} {text}"));
  }
}
