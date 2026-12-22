// saved posts with no heatsync account (the site's deviceSaved, the ext's saved-local.js): the ids live in a file
// on this device (model/localsaved.rs), the saved screen reads the posts back by id, and a login moves them to the
// account. signed in nothing here runs: the account's own routes do it all
use super::App;
use crate::i18n::t;
use crate::model::localsaved::{List, Set};
use crate::net::{Cmd, social};
use crate::store;
use crate::util::time::now_ms;

pub(super) const FILE: &str = "localsaved";

pub(super) fn load() -> List {
  store::read(FILE).map(|t| List::parse(&t)).unwrap_or_default()
}

impl App {
  // a save or an unsave press: the account's route, or this device's list when signed out
  pub(super) fn bookmark_send(&mut self, id: Box<str>, on: bool) {
    if self.me.is_some() {
      return self.net.send(Cmd::Social(social::Cmd::Bookmark { id, on }));
    }
    let was = self.local_saved.clone();
    let set = self.local_saved.set(&id, on, now_ms());
    let ok = set == Set::Done && store::write(FILE, &self.local_saved.text()).is_ok();
    // a refused press (full, unwritable) leaves the list as it was
    if !ok {
      self.local_saved = was;
    }
    self.feed.marks.end(&id, on, ok);
    self.saved_settled(&id, on, ok);
    self.say(match (ok, on) {
      (true, true) => t("app.engage.bookmarked"),
      (true, false) => t("app.engage.bookmark_removed"),
      (false, _) if set == Set::Full => t("app.saved.local_full"),
      (false, _) => super::feed::try_again(),
    });
    self.wake();
  }

  // the posts on screen that are saved on this device (the signed-in ask goes to the server)
  pub(super) fn marks_local(&mut self) {
    let ids = self.feed.marks_wanted();
    let known = ids.iter().map(|i| (i.clone(), self.local_saved.has(i))).collect();
    self.feed.marks.checked(&ids, Some(known));
  }

  // a login: what was saved on this device goes to the account
  pub(super) fn merge_local_saved(&mut self) {
    if !self.local_saved.is_empty() {
      self.net.send(Cmd::Social(social::Cmd::MergeSaved(self.local_saved.oldest())));
    }
  }

  pub(super) fn on_saved_merged(&mut self, done: &[Box<str>]) {
    if done.is_empty() || self.me.is_none() {
      return;
    }
    for id in done {
      self.local_saved.remove(id);
      self.feed.marks.pushed(id, true);
    }
    let _ = store::write(FILE, &self.local_saved.text());
    self.wake();
  }

  // posts the public read says are gone leave the device's list
  pub(super) fn on_saved_gone(&mut self, ids: &[Box<str>]) {
    if self.me.is_some() {
      return;
    }
    for id in ids {
      self.local_saved.remove(id);
      self.feed.marks.pushed(id, false);
    }
    let _ = store::write(FILE, &self.local_saved.text());
  }
}
