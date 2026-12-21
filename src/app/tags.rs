// /tag, /untag and /tags: the feed tags you follow, on the account (so on every client). account-only: signed out
// there is no list to change and nothing is sent. the word is checked here before it is sent
use super::App;
use super::feed::login_first;
use crate::i18n::{f, t};
use crate::model::tagfollow;
use crate::net::tags::{Fail, Op};
use crate::net::{Cmd, social};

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
      return self.say(login_first());
    }
    self.net.send(Cmd::Social(social::Cmd::Tags(op)));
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
