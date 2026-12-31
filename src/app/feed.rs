// the feed tab (ext social.js + feed-engage.js): heatsync posts newest first, read from the top.
// enter (or a click on its >>id) opens a thread, u upvotes, r replies, typing posts (a reply while a thread is open), esc or h goes back.
// logged out it still reads hot and new. following never fills itself from hot
use super::App;
use crate::i18n::{f, t};
use crate::model::engage;
use crate::model::feed::{Feed, HOT_ID, MORE_ID, VIEW_ID, View};
use crate::model::feedimport::IMPORT_ID;
use crate::model::message::Message;
use crate::model::post::{self, Post};
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::hs_ws::Cmd as HsCmd;
use crate::net::social::{self, Page};
use crate::ui::chat_view::ChatView;
use crate::ui::theme;
use crate::util::time::now_ms;

// a thread's rows at most (the OP and its replies)
const THREAD_ROWS: usize = 1000;

impl App {
  // a heatsync call came back 401: if we think we're signed in, the session is checked once, so a dead login
  // signs out now and a renewed one carries on, instead of "log in first" until the next scheduled check
  pub(super) fn lapsed(&self) {
    if self.me.is_some() {
      self.net.send(crate::net::Cmd::Unauthorized);
    }
  }
}

pub(super) fn login_first() -> &'static str {
  t("app.feed.login_first")
}

// the one way every "twitch has to allow this first" line ends
pub(super) fn allow_it() -> &'static str {
  t("app.feed.allow_it")
}
// the english copy, for tests that read the line
#[cfg(test)]
pub(super) const ALLOW_IT: &str = "allow it in your browser, then try again";

// "moderating needs a twitch permission: allow it in your browser, then try again"
// `what` is the english name of the feature the callers pass; its words come from `app.feed.what.<name>` when
// there are some (a name without them shows as given)
pub(super) fn needs_twitch(what: &str) -> String {
  let key = format!("app.feed.what.{}", what.replace(' ', "_"));
  let said = crate::i18n::lookup_in(crate::i18n::current(), &key).unwrap_or(what);
  f("app.feed.needs_twitch", &[("what", said), ("allow", allow_it())])
}
// youtube's permission opens google's consent page, so it is never opened for the user: the line points at the
// account menu and nothing happens until they choose it there
pub(super) fn youtube_menu() -> String {
  let menu = format!("ctrl-l → {}", t("app.pop.allow_youtube"));
  f("app.pop.youtube_needs", &[("allow", &menu)])
}
pub(super) fn try_again() -> &'static str {
  t("app.feed.try_again")
}

impl App {
  fn feed_tab(&self) -> Option<usize> {
    self.tab_of(Kind::Feed)
  }

  pub(super) fn my_name(&self) -> Option<Box<str>> {
    self.me.as_ref().map(|m| m.username.clone())
  }

  // the tab something (a thread, the chat logs) has taken over, if one is open
  pub(super) fn takeover_tab(&self) -> Option<usize> {
    self.tabs.iter().position(|t| t.under.is_some())
  }

  // the tab a thread has taken over (the one it was opened from), if one is open
  pub(super) fn thread_tab(&self) -> Option<usize> {
    self.takeover_tab().filter(|_| self.logs.is_none() && self.chain.is_none() && self.replay.is_none())
  }

  // the active tab reads the feed: the feed tab, or any tab a thread has taken over
  pub(super) fn feedish(&self) -> bool {
    self.kind() == Kind::Feed
      || (self.logs.is_none()
        && self.chain.is_none()
        && self.replay.is_none()
        && self.tabs.get(self.active).is_some_and(|t| t.under.is_some()))
  }

  // a feed switch flipped (the order, anonymous posts): the list is drawn again from the newest post
  pub(super) fn feed_order_follow(&mut self) {
    self.feed_show();
    let Some(i) = self.feed_tab() else { return };
    let res = &mut self.res;
    let v = self.tabs[i].chat();
    v.deselect();
    if v.top {
      v.scroll_to_top(res);
    } else {
      v.scroll_to_bottom();
    }
    self.wake();
  }

  // redraw the list and the open thread from the state, keeping scroll and selection
  pub(super) fn feed_show(&mut self) {
    let me = self.my_name();
    let signed_in = self.me.is_some();
    self.feed.oldest = self.set.feed_oldest;
    self.feed.hide_anon = self.set.hide_anon;
    self.feed.import.device_empty = self.me.is_none() && self.local_follows.is_empty();
    if let Some(i) = self.feed_tab() {
      let rows = self.feed.rows(me.as_deref(), signed_in);
      let v = self.tabs[i].chat();
      v.top = !self.set.feed_oldest;
      v.set_empty(self.feed.empty_text());
      if rows.is_empty() {
        v.clear();
      } else {
        v.reload(rows);
      }
    }
    if let Some(i) = self.thread_tab() {
      let rows = self.feed.thread_rows(me.as_deref(), signed_in);
      self.tabs[i].view.reload(rows);
    }
    if self.feedish() || self.kind() == Kind::Feed {
      self.input_dirty = true;
    }
    self.wake();
  }

  fn feed_load(&mut self, page: u32) {
    if self.feed.loading {
      return;
    }
    self.feed.loading = true;
    let authors = if self.me.is_none() { self.local_follows.authors() } else { Vec::new() };
    self.net.send(Cmd::Social(social::Cmd::Feed { page, authors, view: self.feed.view }));
  }

  // who you follow changed (a follow, or a login moved them): the list is read again, now if it is in view
  pub(super) fn feed_refollowed(&mut self) {
    self.feed_reread();
  }

  // what the list holds is out of date (a post came back, who you follow moved): read again, now if it is in view,
  // else on the next look
  pub(super) fn feed_reread(&mut self) {
    self.feed.fetched = 0;
    if self.kind() == Kind::Feed {
      self.feed_entered();
    }
  }

  // the tab came into view: first load, or a refresh once it is two minutes old
  pub(super) fn feed_entered(&mut self) {
    if self.feed.thread.is_none() && self.feed.stale(now_ms()) {
      self.feed_load(1);
    }
  }

  // the `new` room (every new post on the site) is joined, signed in or out (the socket allows it), while the feed
  // tab is up or an inline feed switch is on, and let go when that stops. it also carries the reply counts and heat
  // of posts (message-updated). what it brings is sorted per use: the list takes the view's posts
  // (Feed::wants_live), the chat tabs take the people you follow and you (inline_wanted)
  pub(super) fn feed_room_sync(&mut self) {
    let inline = self.set.feed_op || self.set.feed_mop || self.set.feed_re;
    let want = self.set.shown(Kind::Feed) || inline;
    if want != self.feed_room {
      self.feed_room = want;
      self.net.send(Cmd::Hs(HsCmd::Feed("new".into(), want)));
    }
  }

  // another view of the feed (enter on its top line): the list starts empty and is read again
  pub(super) fn feed_view(&mut self, view: View) {
    self.takeover_close();
    self.edit_end();
    self.feed.set_view(view);
    self.feed_show();
    self.feed_load(1);
  }

  // a different login reads a different (following) feed
  pub(super) fn feed_reset(&mut self) {
    self.takeover_close();
    self.edit_end();
    self.feed = Feed::default();
    self.feed_show();
    if self.kind() == Kind::Feed {
      self.feed_load(1);
    }
  }

  pub(super) fn on_feed(&mut self, p: Page) {
    // an answer for a view left in the meantime is not this list's
    if p.view != self.feed.view {
      return;
    }
    self.feed.apply(p, now_ms());
    self.feed_show();
    self.marks_load();
  }

  pub(super) fn on_feed_failed(&mut self, status: u16, view: View) {
    if view != self.feed.view {
      return;
    }
    self.feed.failed(status);
    self.feed_show();
  }

  // a feed post as a chat line: its kind's edge (ext injectInlineNotif), no ▲
  pub(super) fn inline_line(&self, p: &Post) -> Message {
    let edge = if p.thread_op {
      theme::magenta()
    } else if p.is_op {
      theme::red()
    } else {
      theme::cyan()
    };
    let mut m = post::message(p, self.my_name().as_deref(), false);
    if let Some(x) = &mut m.x {
      x.edge = edge;
    }
    m
  }

  // a post shows as a chat row for the people you follow and for you, by its kind's switch: a top-level post
  // (op), the thread starter answering in their own thread (mop), any other reply (re). never an anonymous one
  fn inline_wanted(&self, p: &Post) -> bool {
    let kind_on = if p.thread_op {
      self.set.feed_mop
    } else if p.is_op {
      self.set.feed_op
    } else {
      self.set.feed_re
    };
    let mine = self.my_name().is_some_and(|n| n.eq_ignore_ascii_case(&p.user));
    kind_on && !p.anon && (mine || self.feed.follows_user(&p.user))
  }

  // a feed post as a line in every chat tab (ext injectInlineNotif): the >>id opens its thread right
  // there. your own post too (a receipt, not news)
  pub(super) fn feed_inline(&mut self, p: &Post) {
    if !self.inline_wanted(p) || !self.feed.heard(p) {
      return;
    }
    let m = self.inline_line(p);
    for i in 0..self.tabs.len() {
      if self.tabs[i].kind == Kind::Chat && !self.tabs[i].sources.is_empty() {
        self.tabs[i].chat().push(m.clone());
      }
    }
    // news about the feed, not about the channel: no tab turns unread over it
    self.wake();
  }

  pub(super) fn on_feed_live(&mut self, p: Post) {
    self.feed_inline(&p);
    let mine = self.my_name().is_some_and(|n| n.eq_ignore_ascii_case(&p.user));
    let top = p.is_op;
    if !self.feed.live(p) {
      return;
    }
    self.feed_show();
    if top && !mine {
      self.unseen_note(crate::model::unseen::Surface::Live);
    }
  }

  pub(super) fn on_thread(&mut self, id: Box<str>, res: Result<(Post, Vec<Post>), u16>) {
    if !self.feed.thread_loaded(&id, res) {
      return;
    }
    self.feed_show();
    self.marks_load();
    let Some(focus) = self.feed.thread.as_mut().and_then(|t| t.focus.take()) else { return };
    let (Some(i), h) = (self.thread_tab(), self.chat_area().h) else { return };
    let res = &mut self.res;
    self.tabs[i].view.select_id(&focus, res, h);
    self.wake();
  }

  pub(super) fn on_voted(&mut self, id: Box<str>, res: Result<(bool, Option<u32>), u16>) {
    let prior = self.feed.end_vote(&id);
    match res {
      Ok((voted, heat)) => self.feed.voted(&id, voted, heat),
      Err(status) => {
        // the press showed at once: a refusal puts your vote back
        if let Some(was) = prior {
          self.feed.voted(&id, was, None);
        }
        if status == 401 {
          self.lapsed();
        }
        self.say(if status == 401 { login_first() } else { try_again() });
      }
    }
    self.refresh_inline(&id);
    self.feed_show();
  }

  pub(super) fn on_posted(&mut self, res: Result<Post, u16>, key: Option<Box<str>>) {
    // the words go back only to the tab they left from: a refusal that lands after you moved on says so, and
    // leaves your box alone
    let (from, text) = self.pending_post.take().unzip();
    let text = text.unwrap_or_default();
    let here = self.tabs.get(self.active).is_some_and(|t| Some(&t.name) == from.as_ref());
    match res {
      Ok(p) => {
        // signed out the site hands back the key to the post: kept on this device, it is how the post is edited or
        // deleted, and only this device has it
        match key.filter(|k| self.me.is_none() && self.post_keys.keep(&p.id, k)) {
          Some(_) => {
            self.save_post_keys();
            self.say(t("app.engage.device_key"));
          }
          None => self.say(t("app.feed.posted")),
        }
        self.feed_inline(&p);
        self.feed.live(p);
        self.feed_show();
      }
      Err(status) => {
        // the words stay in the box so a failed post is never lost
        if here && self.line.text.is_empty() && !text.is_empty() {
          self.line.set_text(text);
        }
        self.input_dirty = true;
        if status == 401 {
          self.lapsed();
        }
        self.say(match status {
          401 => t("app.feed.post_login"),
          429 => t("app.feed.post_slow"),
          409 => t("app.feed.post_duplicate"),
          crate::net::social::LOCKED => t("app.feed.post_locked"),
          _ => t("app.feed.post_failed"),
        });
      }
    }
  }

  // the thread a post belongs to: itself, or its parent when it is a reply
  fn feed_root(&self, id: &str) -> Box<str> {
    self.feed.find(id).and_then(|p| p.reply_to.clone()).unwrap_or_else(|| id.into())
  }

  fn selected_post_id(&self) -> Option<Box<str>> {
    let t = self.tabs.get(self.active).filter(|_| self.feedish())?;
    let id = t.view.selected()?.id.clone();
    (!id.is_empty()).then_some(id)
  }

  // a reply opens its parent's thread, picked out once it lands (ext openThread's highlightId). it
  // takes over the tab it was opened from, which reads `← back` until it closes
  pub(super) fn feed_open(&mut self, id: &str) {
    if self.logs_shown().is_some() || self.chain_shown() || self.replay_shown().is_some() {
      return;
    }
    let root = self.feed_root(id);
    self.heat_click(&root);
    // one takeover at a time: a thread or the logs left on another tab go back first
    if self.takeover_tab().is_some_and(|i| i != self.active) {
      self.takeover_close();
    }
    let w = self.body().w;
    if let Some(t) = self.tabs.get_mut(self.active)
      && t.under.is_none()
    {
      let mut v = ChatView::new(THREAD_ROWS, "".into());
      v.top = true;
      v.timestamps = false;
      v.resize(w);
      t.under = Some(std::mem::replace(&mut t.view, v));
      self.bar_dirty = true;
    }
    self.feed.open(&root, (*root != *id).then_some(id));
    self.thread_room(Some(root.clone()));
    self.net.send(Cmd::Social(social::Cmd::Thread { id: root }));
    self.feed_show();
    let res = &mut self.res;
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.deselect();
      t.view.scroll_to_top(res);
    }
  }

  // back out of whatever took the active tab over: its own lines return as they were left
  pub(super) fn takeover_close(&mut self) -> bool {
    let Some(i) = self.takeover_tab() else { return false };
    self.logs = None;
    self.logs_room_sync();
    self.chain = None;
    self.replay = None;
    self.replay_due = None;
    let t = &mut self.tabs[i];
    let Some(under) = t.under.take() else { return false };
    t.view = under;
    t.view.invalidate();
    if self.feed.thread.is_some() {
      self.thread_room(None);
    }
    self.feed.close();
    self.bar_dirty = true;
    self.input_dirty = true;
    self.feed_show();
    true
  }

  // enter on a row: a post opens its thread, "more" loads the next page
  pub(super) fn feed_activate(&mut self) {
    let Some(id) = self.selected_post_id() else { return };
    if &*id == MORE_ID {
      return self.feed_load(self.feed.page + 1);
    }
    if &*id == VIEW_ID {
      return self.feed_view(self.feed.view.next());
    }
    // the see-hot line under an empty following list
    if &*id == HOT_ID {
      return self.feed_view(View::Hot);
    }
    // the line under an empty signed-out list that brings the twitch follows over
    if &*id == IMPORT_ID {
      return self.feed_import_press();
    }
    if self.feed.thread.is_none() {
      self.feed_open(&id);
    }
    self.wake();
  }

  // r: read the thread and answer it
  pub(super) fn feed_reply(&mut self) {
    let Some(id) =
      self.selected_post_id().filter(|i| &**i != MORE_ID && &**i != VIEW_ID && &**i != HOT_ID && &**i != IMPORT_ID)
    else {
      return;
    };
    if self.feed.thread.is_none() {
      self.feed_open(&id);
    }
    self.enter_insert();
    self.wake();
  }

  // a click on a post's own >>id opens its thread; on the open thread's own, back to the list
  // (ext toggleThread). true = the click was spent
  pub(super) fn thread_press(&mut self) -> bool {
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    let res = &mut self.res;
    let Some(id) = self.tabs.get_mut(self.active).and_then(|t| t.view.thread_at(chat, x, y, res)) else {
      return false;
    };
    if self.feed.thread.as_ref().is_some_and(|t| t.id == id) {
      self.feed_back();
    } else {
      self.feed_open(&id);
    }
    self.wake();
    true
  }

  // a click on a held post's show / hide / retry. true = the click was spent
  pub(super) fn reveal_press(&mut self) -> bool {
    if !self.feedish() {
      return false;
    }
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    let res = &mut self.res;
    let Some(id) = self.tabs.get_mut(self.active).and_then(|t| t.view.reveal_at(chat, x, y, res)) else {
      return false;
    };
    if let Some(id) = self.feed.toggle_reveal(&id) {
      self.net.send(Cmd::Social(social::Cmd::Media { id }));
    }
    self.feed_show();
    true
  }

  // a click on a row's ▲ votes on that row. true = the click was a vote press (spent either way)
  pub(super) fn vote_press(&mut self) -> bool {
    if !self.feedish() {
      return false;
    }
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    let res = &mut self.res;
    let Some(t) = self.tabs.get_mut(self.active) else { return false };
    if t.view.vote_at(chat, x, y, res).is_none() {
      return false;
    }
    t.view.select_at(chat, y, res);
    self.feed_vote();
    self.wake();
    true
  }

  // u, the ▲, or the menu: flip your vote now; the answer settles it
  pub(super) fn feed_vote(&mut self) {
    let Some(id) = self.selected_row_post_id() else { return };
    if self.me.is_none() {
      return self.say(login_first());
    }
    let own = self.feed.find(&id).is_some_and(|p| self.my_name().is_some_and(|n| n.eq_ignore_ascii_case(&p.user)));
    if own || !self.feed.begin_vote(&id) {
      return;
    }
    self.net.send(Cmd::Social(social::Cmd::Vote { id: id.clone() }));
    self.refresh_inline(&id);
    self.feed_show();
  }

  // esc / h / the `← back` tab: out of the thread, back to where it was opened. false = nothing to leave
  pub(super) fn feed_back(&mut self) -> bool {
    if self.tabs.get(self.active).is_none_or(|t| t.under.is_none()) {
      return false;
    }
    self.takeover_close()
  }

  // a typed line in the feed tab: a new post, or a reply to the open thread
  pub(super) fn feed_post(&mut self) {
    let Some(text) = self.line.take() else { return };
    let reply_to = self.feed.thread.as_ref().map(|t| t.id.clone());
    self.publish(crate::model::slash::said(&text).into_owned(), reply_to, text);
  }

  // send a post. `restore` is what goes back in the box if it can't go (logged out, too long) or fails
  pub(super) fn publish(&mut self, text: String, reply_to: Option<Box<str>>, restore: String) {
    // signed out it is the site's anonymous post: no login needed
    let why = if engage::too_long(&text) { Some(t("app.engage.too_long")) } else { None };
    if let Some(why) = why {
      self.line.load(restore);
      self.input_dirty = true;
      return self.say(why);
    }
    let from = self.tabs.get(self.active).map(|t| t.name.clone()).unwrap_or_default();
    self.pending_post = Some((from, restore));
    self.net.send(Cmd::Social(social::Cmd::Post { text, reply_to }));
  }

  pub(super) fn feed_hint(&self) -> String {
    match (&self.feed.thread, &self.me) {
      (Some(t), _) => f("app.feed.hint_reply", &[("id", crate::model::post::short(&t.id))]),
      (None, None) => t("app.feed.hint_login").into(),
      (None, Some(_)) => t("app.feed.hint_post").into(),
    }
  }
}
