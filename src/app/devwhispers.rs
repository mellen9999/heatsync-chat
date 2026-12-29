// whispers heard straight from twitch with this device's own sign-in, no heatsync login (net/devwhispers.rs). the
// rows come through the same `NetEvent::Whispers` the account's socket uses, so a whisper both roads carry is one row
// (`Timeline::add`). what lives here is only what the empty whispers tab says, and the one quiet ask when the sign-in
// held is older than the one login: nothing opens by itself, nothing is said in a chat, ctrl-l offers the step
use super::App;
use crate::i18n::t;
use crate::model::message::Platform;
use crate::net::devwhispers::Dev;

impl App {
  // what the empty tab says with no heatsync login: the listening sign-in says so, an older one names the one step,
  // none names the way in
  pub(super) fn device_empty(&self) -> &'static str {
    match self.whisper.device {
      Dev::Listening => t("app.whispers.empty_device"),
      Dev::NeedScope => t("app.reapprove"),
      Dev::Off => t("app.builtin.empty_whispers"),
    }
  }

  pub(super) fn on_device_whispers(&mut self, d: Dev) {
    if self.whisper.device == d {
      return;
    }
    self.whisper.device = d;
    // ctrl-l carries the one combined ask for an older sign-in, until it is given
    if d == Dev::NeedScope && self.me.is_none() {
      self.older(Platform::Twitch);
    }
    self.whisper_empty();
    self.wake();
  }
}

#[cfg(test)]
#[path = "tests_devwhispers.rs"]
mod tests;
