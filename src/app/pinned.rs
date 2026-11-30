// the pinned tab (ext social.js renderPinnedTab): the posts the site's admins pinned, newest pin first, read
// only. read from the server when the tab comes into view and a minute has gone; a failed ask keeps what it had
use super::App;
use crate::i18n::t;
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
  // when the list last came in (0 = never)
  at: i64,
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

  pub(super) fn on_pinned(&mut self, res: Result<Vec<Post>, u16>) {
    self.pinned.loading = false;
    match res {
      Ok(posts) => {
        self.pinned.posts = posts;
        self.pinned.at = now_ms();
        self.pinned_show();
      }
      // stale beats empty: the list on screen stays, the next visit asks again
      Err(_) => self.say(t("app.pinned.failed")),
    }
  }

  fn pinned_show(&mut self) {
    let me = self.my_name();
    let rows: Vec<_> = self.pinned.posts.iter().map(|p| post::message(p, me.as_deref(), false)).collect();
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
    App::new(net, vec!["forsen".into()], false)
  }

  fn post(id: &str) -> Post {
    post::parse(&serde_json::json!({"base36_id": id, "content": "read this", "username": "mellen", "user_id": 1}))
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

  #[test]
  fn the_answer_fills_the_tab_and_a_failure_keeps_it() {
    let mut a = app();
    a.pinned_entered();
    assert!(a.pinned.loading);
    a.on_net(NetEvent::Pinned(Ok(vec![post("abc"), post("abd")])));
    let i = a.tab_of(Kind::Pinned).unwrap();
    assert!(!a.pinned.loading);
    assert_eq!(a.tabs[i].view.len(), 2);
    a.on_net(NetEvent::Pinned(Err(500)));
    assert_eq!(a.tabs[i].view.len(), 2, "stale beats empty");
    a.on_net(NetEvent::Pinned(Ok(Vec::new())));
    assert_eq!(a.tabs[i].view.len(), 0);
  }

  #[test]
  fn show_and_slash_tab_reach_it() {
    let mut a = app();
    a.set_shown(Kind::Pinned, true);
    assert_eq!(a.kind(), Kind::Pinned);
    assert!(a.pinned.loading, "opening it asks");
    a.goto_tab("forsen");
    a.goto_tab("pinned");
    assert_eq!(a.kind(), Kind::Pinned);
  }
}
