// the pinned tab (ext social.js renderPinnedTab): the posts the site's admins pinned, newest pin first, read
// only. read from the server when the tab comes into view and a minute has gone, a failed ask counts too (no
// storm of asks); a failed ask keeps the list it had and says so in the tab itself
use super::App;
use crate::i18n::t;
use crate::model::message::{Message, Platform};
use crate::model::post::{self, Post};
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::social;
use crate::util::time::now_ms;

// the server caches the list for 30s: asking sooner would only hear the same answer
const STALE_MS: i64 = 60_000;

#[derive(Default)]
pub(super) struct Pinned {
  pub(super) posts: Vec<Post>,
  loading: bool,
  // the last ask failed (cleared by the next answer)
  failed: bool,
  // when the list was last asked for, answered or not (0 = never)
  at: i64,
  // a pin moved while an ask was out: that answer is older than the frame
  again: bool,
}

impl Pinned {
  fn due(&self, now: i64) -> bool {
    !self.loading && (self.at == 0 || now - self.at >= STALE_MS)
  }
}

impl App {
  // the tab came into view
  pub(super) fn pinned_entered(&mut self) {
    if !self.pinned.due(now_ms()) {
      return;
    }
    self.pinned.loading = true;
    self.net.send(Cmd::Social(social::Cmd::Pinned));
  }

  // an admin pinned or unpinned a post (a frame to every socket): an unpinned one leaves the list now; a pin has
  // nothing to draw in its frame, so the list is read again, now when the tab is up and on the next look
  // otherwise. one ask at a time (`due`), so a burst of frames is one read
  pub(super) fn pin_moved(&mut self, id: &str, on: bool) {
    if !on && self.pinned.posts.iter().any(|p| &*p.id == id) {
      self.pinned.posts.retain(|p| &*p.id != id);
      self.pinned_show();
    }
    self.pinned.at = 0;
    self.pinned.again = self.pinned.loading;
    if self.kind() == Kind::Pinned {
      self.pinned_entered();
    }
  }

  pub(super) fn on_pinned(&mut self, res: Result<Vec<Post>, u16>) {
    self.pinned.loading = false;
    self.pinned.at = now_ms();
    self.pinned.failed = res.is_err();
    // a pin moved while this ask was out: what it answers is already old
    if std::mem::take(&mut self.pinned.again) {
      self.pinned.at = 0;
    }
    // stale beats empty: a failed ask leaves the list on screen
    if let Ok(posts) = res {
      self.pinned.posts = posts;
    }
    self.pinned_show();
  }

  // what the empty box says: nothing pinned only when the server said so
  pub(super) fn pinned_empty(&mut self) {
    let said = if self.pinned.failed { t("app.pinned.failed_empty") } else { t("app.builtin.empty_pinned") };
    if let Some(i) = self.tab_of(Kind::Pinned) {
      self.tabs[i].view.set_empty(said);
    }
  }

  fn pinned_show(&mut self) {
    let me = self.my_name();
    let mut rows: Vec<Message> = self.pinned.posts.iter().map(|p| post::message(p, me.as_deref(), false)).collect();
    if self.pinned.failed && !rows.is_empty() {
      rows.push(Message::system(now_ms(), Platform::Twitch, t("app.pinned.failed_stale")));
    }
    self.pinned_empty();
    if let Some(i) = self.tab_of(Kind::Pinned) {
      let v = self.tabs[i].chat();
      if rows.is_empty() {
        v.clear();
      } else {
        v.reload(rows);
      }
    }
    self.wake();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::{Net, NetEvent};

  fn app() -> App {
    let (net, _rx) = Net::tap();
    App::new(net, vec!["fo_one".into()], false)
  }

  fn post(id: &str) -> Post {
    post::parse(&serde_json::json!({"base36_id": id, "content": "read this", "username": "me_dev", "user_id": 1}))
      .unwrap()
  }

  #[test]
  fn hidden_until_shown_and_asks_once_per_minute() {
    let mut a = app();
    assert!(!a.set.shown(Kind::Pinned), "off like the ext's default hiddenTabs");
    assert!(a.pinned.due(1_000_000));
    a.pinned.loading = true;
    assert!(!a.pinned.due(1_000_000), "one ask at a time");
    a.pinned.loading = false;
    a.pinned.at = 1_000_000;
    assert!(!a.pinned.due(1_000_000 + STALE_MS - 1) && a.pinned.due(1_000_000 + STALE_MS));
  }

  fn asks(rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::net::Cmd>) -> usize {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter(|c| matches!(c, crate::net::Cmd::Social(crate::net::social::Cmd::Pinned)))
      .count()
  }

  fn pin_frame(a: &mut App, ty: &str, id: &str) {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = crate::net::Out::Pipe(tx);
    crate::net::hs_ws::feed_frame(&serde_json::json!({"type": ty, "message_id": id}), &out);
    for ev in rx.try_iter() {
      a.on_net(ev);
    }
  }

  #[test]
  fn a_pin_that_moves_leaves_or_rereads_the_list_without_waiting_out_the_minute() {
    let (net, mut rx) = Net::tap();
    let mut a = App::new(net, vec!["fo_one".into()], false);
    a.on_net(NetEvent::Pinned(Ok(vec![post("abc"), post("abd")])));
    let i = a.tab_of(Kind::Pinned).unwrap();
    assert_eq!(a.tabs[i].view.len(), 2);
    asks(&mut rx);
    // unpinned: gone from the tab at once, nothing asked while the tab is not up
    pin_frame(&mut a, "message-unpinned", "ABC");
    assert_eq!(a.tabs[i].view.len(), 1);
    assert_eq!(asks(&mut rx), 0);
    // a pin: nothing to draw in the frame, so the next look reads the list, inside the minute too
    pin_frame(&mut a, "message-pinned", "abe");
    assert!(a.pinned.due(now_ms()));
    // the tab up: asked now, once for a burst
    a.select(i);
    a.pinned.at = 0;
    for _ in 0..3 {
      pin_frame(&mut a, "message-pinned", "abe");
    }
    assert_eq!(asks(&mut rx), 1);
    // a pin that moved while that ask was out: its answer is old, the list is read again
    pin_frame(&mut a, "message-pinned", "abf");
    a.on_net(NetEvent::Pinned(Ok(vec![post("abd")])));
    assert!(a.pinned.due(now_ms()) && asks(&mut rx) == 0);
    // a frame without a post id, or a hostile one, does nothing
    a.pinned.at = now_ms();
    pin_frame(&mut a, "message-pinned", "x y");
    assert!(!a.pinned.due(now_ms()));
  }

  #[test]
  fn a_failed_ask_waits_out_the_minute_like_an_answer() {
    let mut a = app();
    a.pinned_entered();
    a.on_net(NetEvent::Pinned(Err(429)));
    let now = now_ms();
    assert!(!a.pinned.loading && a.pinned.at > 0);
    assert!(!a.pinned.due(now), "re-entering the tab does not ask again at once");
    assert!(a.pinned.due(a.pinned.at + STALE_MS), "a minute on it asks again");
  }

  #[test]
  fn the_answer_fills_the_tab_and_a_failure_says_so_in_it() {
    let mut a = app();
    a.pinned_entered();
    assert!(a.pinned.loading);
    a.on_net(NetEvent::Pinned(Ok(vec![post("abc"), post("abd")])));
    let i = a.tab_of(Kind::Pinned).unwrap();
    assert_eq!(a.tabs[i].view.len(), 2);
    // with rows: the list stays and a line under it says it is the last one
    a.on_net(NetEvent::Pinned(Err(500)));
    assert_eq!(a.tabs[i].view.len(), 3);
    assert_eq!(&*a.tabs[i].view.last_msg().unwrap().body, t("app.pinned.failed_stale"));
    // the next answer clears it
    a.on_net(NetEvent::Pinned(Ok(vec![post("abc")])));
    assert_eq!(a.tabs[i].view.len(), 1);
    // a 200 with nothing is the only time the box says nothing is pinned
    a.on_net(NetEvent::Pinned(Ok(Vec::new())));
    assert_eq!(a.tabs[i].view.len(), 0);
    assert_eq!(a.tabs[i].view.empty_text(), t("app.builtin.empty_pinned"));
  }

  #[test]
  fn a_first_failure_says_could_not_load_never_nothing_pinned() {
    let mut a = app();
    a.pinned_entered();
    a.on_net(NetEvent::Pinned(Err(0)));
    let i = a.tab_of(Kind::Pinned).unwrap();
    assert_eq!(a.tabs[i].view.len(), 0);
    assert_eq!(a.tabs[i].view.empty_text(), t("app.pinned.failed_empty"));
    a.on_net(NetEvent::Pinned(Ok(Vec::new())));
    assert_eq!(a.tabs[i].view.empty_text(), t("app.builtin.empty_pinned"));
  }

  #[test]
  fn show_and_slash_tab_reach_it() {
    let mut a = app();
    a.set_shown(Kind::Pinned, true);
    assert_eq!(a.kind(), Kind::Pinned);
    assert!(a.pinned.loading, "opening it asks");
    a.goto_tab("fo_one");
    a.goto_tab("pinned");
    assert_eq!(a.kind(), Kind::Pinned);
  }
}
