// a mod tool with no heatsync account runs on this machine's own sign-in (net/devtools.rs). that sign-in is made once
// and asks for everything (net/auth.rs device_url). one made before that, which finds a permission missing, never
// opens the browser by itself: a quiet line names the key (ctrl-l), where one row does the one combined ask
use super::App;
use crate::i18n::{f, t};
use crate::model::message::Platform;

impl App {
  // neither a heatsync account nor a twitch sign-in of this machine's own
  pub(super) fn no_mod_login(&self) -> bool {
    self.me.is_none() && self.sendas.on(Platform::Twitch).is_none()
  }

  // this platform's login lacks permissions: ctrl-l offers the one combined ask from now on
  pub(super) fn older(&mut self, p: Platform) {
    if !self.older.contains(&p) {
      self.older.push(p);
    }
  }

  // a tool found its permission missing. false = an account's to sort out (the caller relinks it). said each time the
  // tool is used, quietly: nothing opens
  pub(super) fn ask_tool(&mut self, words: &str) -> bool {
    if self.me.is_some() {
      return false;
    }
    self.older(Platform::Twitch);
    self.say(f("mod.tool.ask", &[("what", words)]));
    true
  }

  // a sign-in made to send has no mod permission yet: the action says so, quietly
  pub(super) fn ask_device_mod(&mut self, p: Platform) {
    self.older(p);
    self.say(f("mod.tool.ask", &[("what", t("app.feed.what.mod_tools"))]));
  }

  // twitch says the held sign-in is older than the one login: one quiet line, once a run, never for an account, and
  // only ever with a twitch sign-in held (a kick-only or youtube-only person never hears of twitch)
  pub(super) fn ask_older_login(&mut self) {
    if self.me.is_some() || self.older.contains(&Platform::Twitch) {
      return;
    }
    self.older(Platform::Twitch);
    self.say(t("app.reapprove").to_string());
  }

  // a login landed or was turned down: given, the platform's ctrl-l row goes
  pub(super) fn on_device_ask(&mut self, p: Platform, ok: bool) {
    if ok {
      self.older.retain(|x| *x != p);
      self.wake();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::modes::{Mode, Set};
  use crate::net::Cmd as NetCmd;
  use crate::net::Net;
  use crate::net::modact::Fail;

  fn drained(rx: &mut tokio::sync::mpsc::UnboundedReceiver<NetCmd>) -> Vec<NetCmd> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
  }

  fn said(app: &App) -> String {
    app.tabs[app.active].view.msgs().next_back().map(|m| m.body.to_string()).unwrap_or_default()
  }

  fn room() -> (App, tokio::sync::mpsc::UnboundedReceiver<NetCmd>) {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.on_grant(Platform::Twitch, Some("me_dev".into()));
    app.on_chat("fo_one", crate::net::irc::Chat::Mod(true));
    drained(&mut rx);
    (app, rx)
  }

  // a tool finding its permission missing says so and sends nothing: no browser opens by itself, however often it is used
  #[test]
  fn a_missing_tool_permission_is_said_quietly_and_opens_nothing() {
    let (mut app, mut rx) = room();
    let set = Set::new(Mode::Emote, Some(0));
    for _ in 0..2 {
      app.on_modes_done("fo_one".into(), set, Err(Fail::Relink));
      assert_eq!(said(&app), f("mod.tool.ask", &[("what", set.mode.label())]));
    }
    assert!(drained(&mut rx).is_empty(), "no login command, so no browser");
    assert_eq!(app.older, [Platform::Twitch], "ctrl-l now offers the one ask");
  }

  // twitch says the held sign-in is older: exactly one quiet line a run, and nothing opens
  #[test]
  fn an_older_twitch_sign_in_gets_exactly_one_line_and_opens_nothing() {
    let (mut app, mut rx) = room();
    let before = app.tabs[app.active].view.msgs().count();
    app.ask_older_login();
    app.ask_older_login();
    app.on_net(crate::net::NetEvent::NeedsMore);
    let lines: Vec<String> = app.tabs[app.active].view.msgs().skip(before).map(|m| m.body.to_string()).collect();
    assert_eq!(lines, [t("app.reapprove")]);
    assert!(drained(&mut rx).is_empty());
  }

  // the refusal says "sign in with twitch to send, no account needed (ctrl-l)": the menu it points at leads with exactly
  // that row, and the heatsync-account logins come after it
  #[test]
  fn ctrl_l_leads_with_the_no_account_send_row_of_the_open_tab() {
    let (net, mut rx) = Net::tap();
    let app = App::new(net, vec!["fo_one".into()], false);
    drained(&mut rx);
    let rows = app.login_menu();
    assert_eq!(rows[0].1, f("app.pop.send_as", &[("platform", "twitch")]), "{rows:?}");
    assert!(matches!(rows[0].0, crate::app::pop::Act::Device(_)));
    let first_login = rows.iter().position(|r| matches!(r.0, crate::app::pop::Act::Login(_))).unwrap();
    assert!(first_login > 0, "{rows:?}");
    // a tab with no sender platform still offers the account logins first
    let (net, mut rx) = Net::tap();
    let app = App::new(net, vec!["yt:@fo_one".into()], false);
    drained(&mut rx);
    assert!(matches!(app.login_menu()[0].0, crate::app::pop::Act::Login(_)));
  }

  // a person on kick only, or youtube only, with no twitch sign-in, never sees a twitch login line: twitch is not
  // asked about, and a kick action missing its permission names kick, not twitch
  #[test]
  fn a_person_with_no_twitch_login_is_never_pointed_at_twitch() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.on_grant(Platform::Kick, Some("me_kick".into()));
    drained(&mut rx);
    let before = app.tabs[app.active].view.msgs().count();
    app.on_net(crate::net::NetEvent::DeviceAsk { platform: Platform::Twitch, ok: false });
    assert_eq!(app.tabs[app.active].view.msgs().count(), before, "nothing about twitch");
    assert!(app.older.is_empty());
    assert!(drained(&mut rx).is_empty());
    let menu: Vec<String> = app.login_menu().into_iter().map(|r| r.1).collect();
    assert!(!menu.iter().any(|r| r.contains("allow everything")), "{menu:?}");
  }

  // ctrl-l carries the one combined ask for a platform whose login lacks permissions, and it goes when that is given
  #[test]
  fn ctrl_l_offers_the_one_ask_for_an_older_login_until_it_is_given() {
    let (mut app, mut rx) = room();
    app.ask_older_login();
    let rows = app.login_menu();
    let ask = f("app.pop.allow_more", &[("platform", "twitch")]);
    assert!(rows.iter().any(|r| r.1 == ask && matches!(r.0, crate::app::pop::Act::Device(_))), "{rows:?}");
    assert!(drained(&mut rx).is_empty(), "showing the row opens nothing");
    app.on_device_ask(Platform::Twitch, true);
    assert!(app.older.is_empty());
    assert!(!app.login_menu().iter().any(|r| r.1 == ask));
  }

  // an account's tools are the account's to sort out: no device line, no command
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
    assert!(!app.ask_tool("shield mode"));
    app.ask_older_login();
    assert!(app.older.is_empty() && drained(&mut rx).is_empty());
  }
}
