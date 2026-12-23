// the age step before an adult category goes on (model::adult holds the yes). turning one on with no yes on this
// device opens the settings on that row and asks "are you 18 or older?": y is a yes, any other key is a no and the
// switch stays off. signed in to heatsync, a yes is also told to the account (the site's own record,
// POST /api/user/age-verify) and counts only when the account takes it; an account the site already knows as 18+
// is a yes on this device without asking. signed out, the yes lives on this device alone. an account the site calls
// under 18 (or cannot verify) wins over the device's yes: every adult switch stays off and the site's words say why.
// turning one off never asks. when the account's word cannot be read, its last kept word (model::agecheck) stands,
// and with none the adult switches stay off for the session (the switches themselves untouched) and it is said
use super::App;
use super::screen::Page;
use crate::i18n::{f, t};
use crate::model::adult;
use crate::model::schema::{Def, Fx};

impl App {
  // an adult switch pressed on with no yes: the settings open on its row with the question up
  pub(super) fn ask_age(&mut self, d: &'static Def) {
    // an account the site calls under 18 (or one it cannot be asked about) is not asked: a yes here changes nothing
    if adult::blocked() {
      return self.say(t(adult::why()));
    }
    if !self.screen_is(Page::Settings) {
      self.open_screen(Page::Settings);
      if let Some(s) = self.screen.as_mut() {
        s.query_mut().set_text(d.id.to_owned());
      }
    }
    if let Some(s) = self.screen.as_mut() {
      s.ask_age = Some(d);
      let (lines, _) = s.lines(&self.set);
      s.st.settle(&lines);
    }
    self.screen_changed();
  }

  // the key after the question: only y is a yes
  pub(super) fn answer_age(&mut self, d: &'static Def, yes: bool) {
    if !yes {
      return self.say(t("app.adult.no"));
    }
    // signed in: the account has to take it, or this device would say yes where the site says no
    if self.me.is_some() && self.hs_authed {
      self.age_wait = Some(d);
      return self.net.send(crate::net::Cmd::Social(crate::net::social::Cmd::AgeVerify));
    }
    self.age_yes(d);
  }

  // the account's answer to the yes just given
  pub(super) fn on_age_verified(&mut self, res: Result<(), Box<str>>) {
    let Some(d) = self.age_wait.take() else { return };
    match res {
      Ok(()) => self.age_yes(d),
      Err(why) => self.say(f("app.adult.save_failed", &[("why", &why)])),
    }
  }

  // the yes is kept on this device and the switch goes on
  fn age_yes(&mut self, d: &'static Def) {
    if let Err(e) = adult::confirm() {
      return self.say(f("app.adult.save_failed", &[("why", &e.to_string())]));
    }
    d.put(&mut self.set, true);
    self.applied(d.fx);
    self.set.save();
    self.say(f("app.adult.yes", &[("what", d.label_t())]));
  }

  // the account says it is 18+ (the settings read at login): this device keeps that as its yes, like the site's
  // own copy, so the switches work before the next question and after the next restart. an account the site
  // cannot verify gets no yes from here
  pub(super) fn on_age_known(&mut self) {
    if self.me.is_some() && !adult::blocked() && !adult::device() {
      let _ = adult::confirm();
    }
  }

  // the signed-in account's own word on age (the settings read at login), kept for the next time a read fails. under
  // 18 or unverifiable: the account wins over this device's file, every adult switch goes off and the site's own
  // words say why. the device's file is never touched, so signing out is the device's answer again
  pub(super) fn on_age_blocked(&mut self, blocked: bool) {
    if self.me.is_none() {
      return;
    }
    if let Some(id) = self.hs_uid.as_deref() {
      crate::model::agecheck::put(id, blocked, crate::util::time::now_ms() / 1000);
    }
    self.age_word(blocked);
  }

  // the read of that word failed or left it out: this account's last word, else off for the session (the switches
  // themselves are left as they are, on disk too)
  pub(super) fn on_age_unknown(&mut self) {
    if self.me.is_none() {
      return;
    }
    match self.hs_uid.as_deref().and_then(crate::model::agecheck::get) {
      Some(blocked) => self.age_word(blocked),
      None if adult::unknown() => {}
      None => {
        adult::account_unknown();
        self.applied(Fx::Content);
        self.say(t(adult::why()));
      }
    }
  }

  // the account's word, heard or remembered
  fn age_word(&mut self, blocked: bool) {
    if adult::blocked() == blocked && !adult::unknown() {
      return;
    }
    adult::account_blocks(blocked);
    let held = blocked && adult::hold(&mut self.set);
    self.applied(Fx::Content);
    if held {
      self.set.save();
      self.say(t(adult::why()));
    }
  }

  // signed out: no account to answer for, the device's file decides again
  pub(super) fn on_age_signed_out(&mut self) {
    if adult::blocked() {
      adult::account_blocks(false);
      self.applied(Fx::Content);
    }
  }
}
