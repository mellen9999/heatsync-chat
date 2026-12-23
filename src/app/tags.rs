// /tag, /untag and /tags: the feed tags you follow, on the account (so on every client). signed out the list is kept
// on this device and nothing is sent; a login moves it to the account. the word is checked here before it is used
use super::App;
use super::feed::login_first;
use crate::i18n::{f, t};
use crate::model::localtags::{List, Set};
use crate::model::tagfollow;
use crate::net::tags::{Fail, Op};
use crate::net::{Cmd, social};
use crate::store;

pub(super) const FILE: &str = "localtags";

pub(super) fn load() -> List {
  store::read(FILE).map(|t| List::parse(&t)).unwrap_or_default()
}

impl App {
  // /tag <name> (want) or /untag <name>
  pub(super) fn tag_follow(&mut self, word: &str, want: bool) {
    if word.is_empty() {
      return self.usage_of(if want { "/tag" } else { "/untag" });
    }
    let Some(tag) = tagfollow::tag(word) else {
      return self.say(t("app.tags.bad"));
    };
    let tag: Box<str> = tag.into();
    self.tag_ask(if want { Op::Follow(tag) } else { Op::Unfollow(tag) });
  }

  pub(super) fn tag_list(&mut self) {
    self.tag_ask(Op::List);
  }

  fn tag_ask(&mut self, op: Op) {
    if self.me.is_none() {
      return self.tag_local(op);
    }
    self.net.send(Cmd::Social(social::Cmd::Tags(op)));
  }

  // signed out: the follow is kept on this device (no request), a refused press leaves the list as it was
  fn tag_local(&mut self, op: Op) {
    let was = self.local_tags.clone();
    let (tag, on) = match &op {
      Op::List => return self.on_tags(Op::List, Ok(self.local_tags.newest())),
      Op::Follow(t) => (t, true),
      Op::Unfollow(t) => (t, false),
    };
    let set = self.local_tags.set(tag, on);
    if set != Set::Done || store::write(FILE, &self.local_tags.text()).is_err() {
      self.local_tags = was;
      self.say(if set == Set::Full { t("app.tags.local_full") } else { super::feed::try_again() });
      return self.wake();
    }
    self.on_tags(op, Ok(Vec::new()))
  }

  // a login: what was followed on this device goes to the account
  pub(super) fn merge_local_tags(&mut self) {
    if !self.local_tags.is_empty() {
      self.net.send(Cmd::Social(social::Cmd::MergeTags(self.local_tags.oldest())));
    }
  }

  pub(super) fn on_tags_merged(&mut self, done: &[Box<str>]) {
    if done.is_empty() || self.me.is_none() {
      return;
    }
    for tag in done {
      self.local_tags.remove(tag);
    }
    let _ = store::write(FILE, &self.local_tags.text());
  }

  pub(super) fn on_tags(&mut self, op: Op, res: Result<Vec<String>, Fail>) {
    match (op, res) {
      (_, Err(Fail::Auth)) => {
        self.lapsed();
        self.say(login_first());
      }
      (Op::Follow(tag), Err(Fail::Missing)) => self.say(f("app.tags.missing", &[("tag", &tag)])),
      (_, Err(_)) => self.say(t("app.tags.failed")),
      (Op::Follow(tag), Ok(_)) => self.say(f("app.tags.followed", &[("tag", &tag)])),
      (Op::Unfollow(tag), Ok(_)) => self.say(f("app.tags.unfollowed", &[("tag", &tag)])),
      (Op::List, Ok(tags)) if tags.is_empty() => self.say(t("app.tags.none")),
      (Op::List, Ok(tags)) => self.say(f("app.tags.list", &[("list", &tagfollow::line(&tags))])),
    }
    self.wake();
  }
}
