// the age step before an adult category goes on (model::adult holds the yes). turning one on with no yes on this
// device opens the settings on that row and asks "are you 18 or older?": y is a yes, any other key is a no and the
// switch stays off. signed in to heatsync, a yes is also told to the account (the site's own record,
// POST /api/user/age-verify) and counts only when the account takes it; an account the site already knows as 18+
// is a yes on this device without asking. signed out, the yes lives on this device alone. turning one off never asks
use super::App;
use super::screen::Page;
use crate::i18n::{f, t};
use crate::model::adult;
use crate::model::schema::Def;

impl App {
  // an adult switch pressed on with no yes: the settings open on its row with the question up
  pub(super) fn ask_age(&mut self, d: &'static Def) {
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
  // own copy, so the switches work before the next question and after the next restart
  pub(super) fn on_age_known(&mut self) {
    if self.me.is_some() && !adult::confirmed() {
      let _ = adult::confirm();
    }
  }
}
