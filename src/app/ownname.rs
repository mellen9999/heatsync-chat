// said your name, the app's half (ext multichat/own-name.js, the site's /inbox/name): the lines heatsync read in
// chat that said your name while you were away, kept by the account. read at login and when the account says it
// changed (the push gate folds a burst into one read), listed on a screen of its own (settings › your name,
// app/lists.rs), and marked seen when that screen is looked at, here and on every other client. a login that finds
// lines waiting says how many, once. account-only: signed out there is nothing to read and nothing is sent
use super::App;
use super::lists::Kind;
use crate::i18n::{f, t};
use crate::model::livegate::Ask;
use crate::model::ownname::{Hit, State, View};
use crate::net::ownname::{Fail, Op};
use crate::net::{Cmd, social};

#[derive(Default)]
pub(super) struct Held {
  // the list as the account last said it
  view: Option<View>,
  // the count of lines waiting was said this login
  told: bool,
}

impl App {
  fn ownname_send(&self, op: Op) {
    self.net.send(Cmd::Social(social::Cmd::OwnName(op)));
  }

  // signed in: read the list
  pub(super) fn ownname_ask(&mut self) {
    if self.me.is_some() {
      self.ownname_send(Op::Load);
    }
  }

  // logged out, or another account over this one: its lines are not the next one's
  pub(super) fn ownname_forget(&mut self) {
    self.ownname = Held::default();
    self.list_sync();
  }

  // the list screen opened: lines may have landed since the last read (one ask per burst), and what is held is looked at
  pub(super) fn ownname_look(&mut self) {
    self.on_refetch(Ask::OwnName);
    self.ownname_seen();
  }

  // the lines to list: none while the account has no list to show (off, no name, setting up)
  pub(super) fn ownname_hits(&self) -> Vec<Hit> {
    self.ownname.view.as_ref().filter(|v| v.state.listed()).map(|v| v.hits.clone()).unwrap_or_default()
  }

  // what the list says when it has no rows
  pub(super) fn ownname_note(&self) -> &'static str {
    if self.me.is_none() {
      return t("settings.lists.named.login");
    }
    match self.ownname.view.as_ref().map(|v| v.state) {
      None => t("settings.lists.named.wait"),
      Some(State::Off) => t("settings.lists.named.off"),
      Some(State::NoName) => t("settings.lists.named.no_name"),
      Some(State::SettingUp) => t("settings.lists.named.wait"),
      Some(State::Pending) => t("settings.lists.named.pending"),
      Some(State::Timeout) => t("settings.lists.named.timeout"),
      Some(State::Done) => t("settings.lists.named.empty"),
    }
  }

  // "I looked": the count restarts, here at once and on the account (which tells every other client)
  fn ownname_seen(&mut self) {
    let open = self.ls().is_some_and(|l| l.kind == Kind::Named);
    let Some(v) = self.ownname.view.as_mut().filter(|v| open && v.unread > 0) else { return };
    v.unread = 0;
    self.ownname_send(Op::Seen);
  }

  pub(super) fn on_ownname(&mut self, res: Result<View, Fail>) {
    // an answer that outlived its login holds nothing
    if self.me.is_none() {
      return;
    }
    match res {
      Ok(v) => {
        let waiting = v.unread;
        self.ownname.view = Some(v);
        if self.ls().is_some_and(|l| l.kind == Kind::Named) {
          self.ownname_seen();
        } else if waiting > 0 && !self.ownname.told {
          self.ownname.told = true;
          self.say(f("app.ownname.unread", &[("n", &waiting.to_string())]));
        }
      }
      Err(Fail::Auth) => self.lapsed(),
      // what is held stays; the list says it could not read when it holds nothing
      Err(_) => {}
    }
    self.list_sync();
    self.wake();
  }
}
