// the sign-ins made only to send (no heatsync account): who you send as on each platform. the net task keeps the
// tokens on this machine and tells the app only the names, here, as they come and go
use super::App;
use super::pop::Act;
use crate::i18n::f;
use crate::model::message::Platform;
use crate::net::auth::Provider;

#[derive(Default)]
pub struct SendAs {
  twitch: Option<Box<str>>,
  kick: Option<Box<str>>,
}

impl SendAs {
  // the name you send as on `p`, when you have signed in to send there
  pub fn on(&self, p: Platform) -> Option<&str> {
    match p {
      Platform::Twitch => self.twitch.as_deref(),
      Platform::Kick => self.kick.as_deref(),
      Platform::Youtube => None,
    }
  }

  fn set(&mut self, p: Platform, login: Option<Box<str>>) {
    match p {
      Platform::Twitch => self.twitch = login,
      Platform::Kick => self.kick = login,
      Platform::Youtube => {}
    }
  }
}

const SENDERS: [(Platform, Provider); 2] = [(Platform::Twitch, Provider::Twitch), (Platform::Kick, Provider::Kick)];

// a menu row to sign in to send on `p`, or (once you have) to sign out of it
pub(super) fn row(p: Platform, provider: Provider, as_name: Option<&str>) -> (Act, String) {
  match as_name {
    Some(name) => (Act::DeviceOut(p), f("app.pop.send_out", &[("name", name), ("platform", p.name())])),
    None => (Act::Device(provider), f("app.pop.send_as", &[("platform", p.name())])),
  }
}

impl App {
  // what the signed-out ctrl-l menu offers besides logging in: the heatsync login rows, then only the platforms
  // of the open tab to send on without an account (twitch, kick), and sign-out rows for the ones already in
  pub(super) fn login_menu(&self) -> Vec<(Act, String)> {
    let mut rows: Vec<(Act, String)> = [Provider::Twitch, Provider::Kick, Provider::Youtube]
      .into_iter()
      .map(|p| (Act::Login(p), p.name().to_owned()))
      .collect();
    let here = self.tabs.get(self.active).map(|t| &t.sources[..]).unwrap_or_default();
    for (p, provider) in SENDERS {
      let name = self.sendas.on(p);
      if name.is_some() || here.iter().any(|s| s.0 == p) {
        rows.push(row(p, provider, name));
      }
    }
    rows
  }

  pub(super) fn on_grant(&mut self, p: Platform, login: Option<Box<str>>) {
    self.sendas.set(p, login);
    self.account_refresh();
    self.input_dirty = true;
    self.wake();
  }
}
