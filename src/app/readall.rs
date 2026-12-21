// /readall: every dm and every whisper read, on the account. the server tells every client (`inbox:read`), so the
// whispers dot goes everywhere; it goes here at once when the account took both. account-only: the dms are the
// account's, signed out there is nothing to mark and nothing is sent
use super::App;
use super::feed::login_first;
use crate::i18n::t;
use crate::model::unseen::Surface;
use crate::net::readall::Fail;
use crate::net::{Cmd, social};
use crate::util::time::now_ms;

impl App {
  pub(super) fn read_all(&mut self) {
    if self.me.is_none() {
      return self.say(login_first());
    }
    self.net.send(Cmd::Social(social::Cmd::ReadAll));
  }

  pub(super) fn on_read_all(&mut self, res: Result<(), Fail>) {
    match res {
      Ok(()) => {
        self.on_seen(Surface::Whispers, now_ms());
        self.say(t("app.readall.done"));
      }
      Err(Fail::Auth) => {
        self.lapsed();
        self.say(login_first());
      }
      Err(Fail::Other) => self.say(t("app.readall.failed")),
    }
    self.wake();
  }
}
