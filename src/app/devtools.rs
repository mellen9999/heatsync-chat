// a mod tool with no heatsync account runs on this machine's own sign-in (net/devtools.rs). that sign-in is made once
// and asks for everything (net/auth.rs device_url). one made before that, which finds a permission missing, asks once
// more with the whole list: the browser step is one, whatever was missing, and a "no" is not asked again this run
use super::App;
use super::blocked::Asking;
use crate::i18n::{f, t};
use crate::model::message::Platform;
use crate::model::modes::Set;
use crate::net::Cmd as NetCmd;
use crate::net::auth::Provider;
use crate::net::blocked::Op;

// what was asked for, to run again once twitch says yes
pub(super) enum Again {
  Send(NetCmd),
  Modes(Box<str>, Set),
  Blocked(Asking, Op),
}

impl App {
  // neither a heatsync account nor a twitch sign-in of this machine's own
  pub(super) fn no_mod_login(&self) -> bool {
    self.me.is_none() && self.sendas.on(Platform::Twitch).is_none()
  }

  // a platform's login is asked once a run for more permissions. false = already asked: said plainly, no window
  fn ask_more(&mut self, p: Platform, words: &str) -> bool {
    if self.asked_more.contains(&p) {
      self.say(f("mod.tool.off", &[("what", words)]));
      return false;
    }
    self.asked_more.push(p);
    self.say(f("mod.tool.ask", &[("what", words)]));
    let provider = if p == Platform::Kick { Provider::Kick } else { Provider::Twitch };
    self.net.send(NetCmd::DeviceLogin(provider, false));
    true
  }

  // a permission was missing. false = an account's to sort out (the caller relinks it)
  pub(super) fn ask_tool(&mut self, words: &str, again: Again) -> bool {
    if self.me.is_some() {
      return false;
    }
    if self.ask_more(Platform::Twitch, words) {
      self.tool_pending = Some((words.into(), again));
    }
    true
  }

  // a sign-in made to send has no mod permission yet: the first mod action asks once, in the browser; the person
  // types the action again when it lands
  pub(super) fn ask_device_mod(&mut self, p: Platform) {
    self.ask_more(p, t("app.feed.what.mod_tools"));
  }

  // a sign-in from before the one login (twitch says what it holds): the person is told and asked once, in the browser,
  // with everything this time. a heatsync account is never sent here, and a "no" is not asked again this run
  pub(super) fn ask_older_login(&mut self) {
    if self.me.is_some() || self.asked_more.contains(&Platform::Twitch) {
      return;
    }
    self.asked_more.push(Platform::Twitch);
    self.say(t("app.reapprove").to_string());
    self.net.send(NetCmd::DeviceLogin(Provider::Twitch, false));
  }

  pub(super) fn on_device_ask(&mut self, ok: bool) {
    let Some((words, again)) = self.tool_pending.take() else { return };
    if !ok {
      self.say(f("mod.tool.off", &[("what", &words)]));
      self.wake();
      return;
    }
    match again {
      Again::Send(cmd) => self.net.send(cmd),
      Again::Modes(chan, set) => self.modes_set(chan, set),
      Again::Blocked(asking, op) => self.blocked_again(asking, op),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::modes::{Mode, Set};
  use crate::net::Net;
  use crate::net::modact::Fail;

  fn drained(rx: &mut tokio::sync::mpsc::UnboundedReceiver<NetCmd>) -> Vec<NetCmd> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
  }

  // a tool finding its permission missing asks once for the whole login; a "no" is said and not asked again this run,
  // and a "yes" runs what was held back
  #[test]
  fn a_missing_tool_permission_asks_for_the_whole_login_once_then_a_no_stays_a_no() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.on_grant(Platform::Twitch, Some("me_dev".into()));
    app.on_chat("fo_one", crate::net::irc::Chat::Mod(true));
    drained(&mut rx);
    let set = Set::new(Mode::Emote, Some(0));
    app.on_modes_done("fo_one".into(), set, Err(Fail::Relink));
    let sent = drained(&mut rx);
    assert!(matches!(sent.as_slice(), [NetCmd::DeviceLogin(Provider::Twitch, false)]), "{}", sent.len());
    // a "no": said once, nothing runs
    app.on_device_ask(false);
    assert!(drained(&mut rx).is_empty());
    // the same tool again, or another one: no second browser window this run
    app.on_modes_done("fo_one".into(), set, Err(Fail::Relink));
    app.on_modes_done("fo_one".into(), Set::new(Mode::Subs, Some(0)), Err(Fail::Relink));
    assert!(drained(&mut rx).is_empty(), "not asked again this run");
    assert!(app.tool_pending.is_none());
  }

  #[test]
  fn a_yes_runs_what_the_tool_held_back() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.on_grant(Platform::Twitch, Some("me_dev".into()));
    app.on_chat("fo_one", crate::net::irc::Chat::Mod(true));
    drained(&mut rx);
    app.on_modes_done("fo_one".into(), Set::new(Mode::Emote, Some(0)), Err(Fail::Relink));
    drained(&mut rx);
    app.on_device_ask(true);
    let sent = drained(&mut rx);
    assert!(matches!(sent.as_slice(), [NetCmd::Modes(..)]), "{}", sent.len());
  }

  // twitch says the held sign-in is older than the one login: one browser step, once a run, never for an account
  #[test]
  fn an_older_sign_in_is_asked_once_and_never_again_this_run() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.on_grant(Platform::Twitch, Some("me_dev".into()));
    drained(&mut rx);
    app.ask_older_login();
    let sent = drained(&mut rx);
    assert!(matches!(sent.as_slice(), [NetCmd::DeviceLogin(Provider::Twitch, false)]), "{}", sent.len());
    app.on_device_ask(false);
    app.ask_older_login();
    assert!(drained(&mut rx).is_empty(), "a no is not asked twice");
  }

  // an account's tools are the account's to sort out: no device login is asked for
  #[test]
  fn an_account_is_never_sent_to_the_device_login() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    drained(&mut rx);
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("fo_one".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    assert!(!app.ask_tool("shield mode", Again::Send(NetCmd::Recheck)));
    assert!(drained(&mut rx).is_empty());
  }
}
