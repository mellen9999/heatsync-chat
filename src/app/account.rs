// the way in and out of your heatsync account by name: /login [platform], /logout and /account. /account is a
// list screen of who you are on each platform, with the next step on a row: log in with a platform while you
// are out, link one you haven't, log out. (acct.rs is the other thing: your settings following the account)
use super::App;
use super::pop::Act;
use super::privacy::{self, State as Privacy};
use super::screen::{Page, Target};
use super::sendas::{SENDERS, SendAs};
use crate::i18n::{f, t};
use crate::model::message::Platform;
use crate::model::privacy::Pref;
use crate::net::Cmd;
use crate::net::auth::{Me, Provider};
use crate::ui::sheet::L;

const PROVIDERS: [Provider; 3] = [Provider::Twitch, Provider::Kick, Provider::Youtube];

// what picking a row of the account screen does
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Step {
  Login(Provider),
  Link(Provider),
  Logout,
  // sign in to send on a platform with no heatsync account, and out of it again
  Device(Provider),
  DeviceOut(Platform),
  // your twitch follows, picked into tabs (what /import does)
  Import,
  // your twitch chat color: types /color ready to finish
  Color,
  // one of the account's privacy switches: flips in place, the screen stays
  Privacy(Pref),
}

impl Step {
  // the dim line under the list while the row is picked
  pub(super) fn tip(self) -> &'static str {
    match self {
      Step::Login(_) => t("app.account.tip.login"),
      Step::Link(_) => t("app.account.tip.link"),
      Step::Import => t("app.account.tip.import"),
      Step::Color => t("app.account.tip.color"),
      Step::Logout => t("app.account.tip.logout"),
      Step::Privacy(p) => privacy::tip(p),
      Step::Device(_) => t("app.account.tip.send_as"),
      Step::DeviceOut(_) => t("app.account.tip.send_out"),
    }
  }
}

fn platform(p: Provider) -> Platform {
  match p {
    Provider::Twitch => Platform::Twitch,
    Provider::Kick => Platform::Kick,
    Provider::Youtube => Platform::Youtube,
  }
}

// the screen's rows and what each does. out: one way in per platform. in: your name on the account and on each
// platform (a missing one links), then the way out
pub(super) fn rows(me: Option<&Me>, sendas: &SendAs, privacy: &Privacy) -> (Vec<L>, Vec<Target>) {
  let (mut lines, mut marks) = (Vec::new(), Vec::new());
  let mut put = |l: L, t: Target| {
    lines.push(l);
    marks.push(t);
  };
  let row = |a: String, b: String| L::Row { a, b, pill: None };
  let Some(me) = me else {
    put(L::Head(t("app.account.not_logged_in").into()), Target::None);
    for p in PROVIDERS {
      put(row(f("app.account.log_in_with", &[("name", p.name())]), String::new()), Target::Account(Step::Login(p)));
    }
    // or just to send: twitch and kick keep the token on this computer and no account is made
    for (p, provider) in SENDERS {
      match sendas.on(p) {
        Some(name) => {
          let who = f("app.account.sending_as", &[("name", name), ("platform", p.name())]);
          put(row(who, t("app.account.no_account").into()), Target::None);
          put(row(t("app.account.sign_out").into(), p.name().into()), Target::Account(Step::DeviceOut(p)));
        }
        None => put(
          row(f("app.account.send_as", &[("platform", p.name())]), t("app.account.no_account").into()),
          Target::Account(Step::Device(provider)),
        ),
      }
    }
    // the privacy switches live on the account: said once, nothing to pick
    put(L::Head(t("app.privacy.head").into()), Target::None);
    put(L::Tint { a: t("app.privacy.out").into(), b: String::new(), ink: crate::ui::theme::dim() }, Target::None);
    return (lines, marks);
  };
  put(row("heatsync".into(), me.username.to_string()), Target::None);
  for p in PROVIDERS {
    match me.name_on(platform(p)) {
      Some(name) => put(row(p.name().into(), name.to_owned()), Target::None),
      None => put(row(p.name().into(), t("app.account.not_linked").into()), Target::Account(Step::Link(p))),
    }
  }
  put(row(t("app.account.import").into(), "/import".into()), Target::Account(Step::Import));
  if me.twitch.is_some() {
    put(row(t("app.account.color").into(), "/color".into()), Target::Account(Step::Color));
  }
  put(L::Head(t("app.privacy.head").into()), Target::None);
  for (p, l) in privacy.rows() {
    put(l, Target::Account(Step::Privacy(p)));
  }
  put(row(t("app.account.logout").into(), "/logout".into()), Target::Account(Step::Logout));
  (lines, marks)
}

impl App {
  // /account
  pub(super) fn account_open(&mut self) {
    self.open_screen(Page::Account);
    self.privacy_load();
    self.account_refresh();
  }

  // the screen's rows, read fresh from who is logged in (a login or logout lands while it is open)
  pub(super) fn account_refresh(&mut self) {
    if self.screen.as_ref().is_none_or(|s| s.page() != Page::Account) {
      return;
    }
    let (lines, marks) = rows(self.me.as_ref(), &self.sendas, &self.privacy);
    if let Some(s) = &mut self.screen {
      (s.shown, s.marks) = (lines, marks);
      let (l, _) = s.lines(&self.set);
      s.st.settle(&l);
    }
  }

  // a picked row: the screen steps aside, the browser step or the logout shows in the chat
  pub(super) fn account_step(&mut self, step: Step) {
    // a privacy switch flips where it stands: the screen stays
    if let Step::Privacy(p) = step {
      return self.privacy_flip(p);
    }
    self.close_screen();
    match step {
      Step::Import => self.toggle_import(),
      Step::Color => {
        self.type_into_line("/color ");
        self.say(t("app.account.color_hint"));
      }
      Step::Login(p) => self.act(Act::Login(p), None, None),
      Step::Link(p) => self.act(Act::Link(p), None, None),
      Step::Logout => self.act(Act::Logout, None, None),
      Step::Device(p) => self.act(Act::Device(p), None, None),
      Step::DeviceOut(p) => self.act(Act::DeviceOut(p), None, None),
      Step::Privacy(_) => {}
    }
  }

  // /login [platform]: alone it asks which (or opens the account menu when you are in); with a platform it goes
  // straight there: log in, or link it to the account you are in
  pub(super) fn login_cmd(&mut self, arg: &str) {
    let p = match arg.trim() {
      "" => return self.login(),
      "twitch" => Provider::Twitch,
      "kick" => Provider::Kick,
      "youtube" | "yt" => Provider::Youtube,
      _ => return self.say(t("app.account.login_usage")),
    };
    let name = self.me.as_ref().map(|me| me.name_on(platform(p)).map(str::to_owned));
    match name {
      None => self.act(Act::Login(p), None, None),
      Some(None) => self.act(Act::Link(p), None, None),
      Some(Some(name)) => self.say(f("app.account.already_linked", &[("platform", p.name()), ("name", &name)])),
    }
  }

  // /logout
  pub(super) fn logout_cmd(&mut self) {
    if self.me.is_none() {
      return self.say(t("app.account.not_logged_in_hint"));
    }
    // the account's records leave this machine with the login (what was pinned with no account stays)
    self.res.favorites.forget_account();
    self.favorites_changed();
    self.net.send(Cmd::Logout);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn me(twitch: Option<&str>, kick: Option<&str>) -> Me {
    Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: twitch.map(Into::into),
      twitch_id: None,
      names: vec!["me_dev".into()],
      kick: kick.map(Into::into),
      youtube: None,
      packs: vec![],
    }
  }

  fn text(lines: &[L]) -> Vec<String> {
    lines
      .iter()
      .map(|l| match l {
        L::Head(h) => format!("# {h}"),
        L::Row { a, b, .. } | L::Tint { a, b, .. } => format!("{a} | {b}"),
      })
      .collect()
  }

  #[test]
  fn out_it_offers_each_platform_to_log_in_with() {
    let (lines, marks) = rows(None, &SendAs::default(), &Privacy::default());
    assert_eq!(lines.len(), marks.len());
    assert_eq!(text(&lines)[..2], ["# not logged in", "log in with twitch | "]);
    let steps: Vec<Step> =
      marks.iter().filter_map(|t| if let Target::Account(s) = t { Some(*s) } else { None }).collect();
    assert_eq!(
      steps,
      [
        Step::Login(Provider::Twitch),
        Step::Login(Provider::Kick),
        Step::Login(Provider::Youtube),
        Step::Device(Provider::Twitch),
        Step::Device(Provider::Kick)
      ]
    );
    // youtube has no send-only row: it needs the account
    assert!(!text(&lines).iter().any(|l| l.contains("youtube") && l.contains("no account")));
  }

  #[test]
  fn out_a_send_only_sign_in_shows_who_you_send_as_and_how_to_leave_it() {
    let mut sa = SendAs::default();
    sa.set(Platform::Twitch, Some("me_dev_tv".into()));
    let (lines, marks) = rows(None, &sa, &Privacy::default());
    assert_eq!(lines.len(), marks.len());
    let t = text(&lines);
    assert!(t.contains(&"sending as me_dev_tv on twitch | no account".to_owned()), "{t:?}");
    assert!(t.contains(&"send with kick | no account".to_owned()), "{t:?}");
    assert!(marks.iter().any(|m| matches!(m, Target::Account(Step::DeviceOut(Platform::Twitch)))));
    assert!(!marks.iter().any(|m| matches!(m, Target::Account(Step::Device(Provider::Twitch)))));
  }

  #[test]
  fn in_it_names_you_on_each_platform_and_offers_to_link_the_rest_and_to_log_out() {
    let m = me(Some("me_dev_tv"), None);
    let (lines, marks) = rows(Some(&m), &SendAs::default(), &Privacy::default());
    assert_eq!(lines.len(), marks.len());
    let t = text(&lines);
    assert!(t.contains(&"heatsync | me_dev".to_owned()) && t.contains(&"twitch | me_dev_tv".to_owned()));
    assert!(t.contains(&"kick | not linked · enter links it".to_owned()));
    let steps: Vec<Step> =
      marks.iter().filter_map(|t| if let Target::Account(s) = t { Some(*s) } else { None }).collect();
    assert_eq!(
      steps,
      [
        Step::Link(Provider::Kick),
        Step::Link(Provider::Youtube),
        Step::Import,
        Step::Color,
        Step::Privacy(Pref::PublicCrossPlatform),
        Step::Privacy(Pref::HideChatterStats),
        Step::Privacy(Pref::HideChatLogs),
        Step::Privacy(Pref::DelistChannelLogs),
        Step::Privacy(Pref::OwnNameAlerts),
        Step::Logout
      ]
    );
  }

  #[test]
  fn an_account_founded_on_a_platform_is_linked_there_under_its_own_name() {
    let mut m = me(None, None);
    m.platform = "kick".into();
    let (lines, _) = rows(Some(&m), &SendAs::default(), &Privacy::default());
    assert!(text(&lines).contains(&"kick | me_dev".to_owned()), "{:?}", text(&lines));
  }

  // a 401 while signed in checks the login (once); signed out there is nothing to check
  #[test]
  fn a_401_while_signed_in_asks_for_a_login_check() {
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = crate::app::App::new(net, vec![], false);
    while rx.try_recv().is_ok() {}
    app.on_bookmarked("p1".into(), true, Err(401));
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).all(|c| !matches!(c, crate::net::Cmd::Unauthorized)));
    app.me = Some(me(Some("me_dev"), None));
    app.on_bookmarked("p1".into(), true, Err(401));
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|c| matches!(c, crate::net::Cmd::Unauthorized)));
    app.on_bookmarked("p1".into(), true, Err(500));
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).all(|c| !matches!(c, crate::net::Cmd::Unauthorized)));
  }

  // the typed heatsync failures all end in the one login check
  #[test]
  fn every_heatsync_401_answer_asks_for_the_login_check() {
    use crate::net::Cmd;
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = crate::app::App::new(net, vec![], false);
    app.me = Some(me(Some("me_dev"), None));
    let mut asked = |app: &mut crate::app::App| {
      let any = std::iter::from_fn(|| rx.try_recv().ok()).any(|c| matches!(c, Cmd::Unauthorized));
      let _ = app;
      any
    };
    while asked(&mut app) {}
    app.on_followed(
      crate::model::message::Platform::Twitch,
      "x".into(),
      true,
      Err(crate::net::social::FollowFail::Auth),
    );
    assert!(asked(&mut app), "follow");
    app.on_suite("x".into(), crate::model::modsuite::Cmd::Shield(Some(true)), Err(crate::net::blocked::Fail::Auth));
    assert!(asked(&mut app), "mod suite");
    app.on_held_acted("x".into(), "1".into(), true, Err(crate::net::held::Fail::Auth));
    assert!(asked(&mut app), "held");
  }

  // heatsync says the account changed (linked or unlinked elsewhere): it is read again
  #[test]
  fn a_changed_account_is_read_again() {
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = crate::app::App::new(net, vec![], false);
    while rx.try_recv().is_ok() {}
    app.on_net(crate::net::NetEvent::AccountChanged);
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|c| matches!(c, crate::net::Cmd::Recheck)));
  }
}
