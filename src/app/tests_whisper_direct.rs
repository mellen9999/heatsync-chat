// whispers with no heatsync account: what the tab says, what a send does, and the one press that asks twitch
use super::App;
use crate::i18n::t;
use crate::model::message::Platform;
use crate::model::tabs::Kind;
use crate::model::whisper::{Cmd as Slash, Fail, Via};
use crate::net::whisperdirect::State;
use crate::net::{Cmd, Net, social};

fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut a = App::new(net, vec!["forsen".into()], false);
  let tab = a.tab_of(Kind::Whispers).expect("a whispers tab");
  a.select(tab);
  (a, rx)
}

fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<String> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::DeviceWhispers => Some("ask".into()),
      Cmd::Social(social::Cmd::WhisperSend { login, text, .. }) => Some(format!("send {login} {text}")),
      _ => None,
    })
    .collect()
}

fn empty(a: &mut App) -> String {
  let i = a.tab_of(Kind::Whispers).unwrap();
  a.tabs[i].chat().empty_text().to_owned()
}

#[test]
fn with_no_login_the_tab_says_how_and_one_press_logs_in_for_whispers() {
  let (mut a, mut rx) = app();
  a.whisper_empty();
  assert_eq!(empty(&mut a), t("app.whispers.direct_off"));
  a.whisper_slash(Slash::To(Via::Twitch, "zed".into(), Some("hi".into())));
  assert!(sent(&mut rx).is_empty(), "nobody to send as");
  a.whisper_activate();
  assert_eq!(sent(&mut rx), ["ask"]);
}

#[test]
fn a_twitch_sign_in_alone_sends_and_is_asked_for_the_permission_only_when_it_lacks_it() {
  let (mut a, mut rx) = app();
  a.on_grant(Platform::Twitch, Some("mellen".into()));
  assert_eq!(empty(&mut a), t("app.whispers.direct_ready"));
  a.whisper_slash(Slash::To(Via::Twitch, "zed".into(), Some("hi".into())));
  assert_eq!(sent(&mut rx), ["send zed hi"]);
  // a heatsync dm still needs the account
  a.whisper_slash(Slash::To(Via::Heatsync, "zed".into(), Some("hi".into())));
  assert!(sent(&mut rx).is_empty());
  a.on_whisper_direct(Some(State::NeedsScope));
  assert_eq!(empty(&mut a), t("app.whispers.direct_scope"));
  a.whisper_activate();
  assert_eq!(sent(&mut rx), ["ask"]);
  // once it is reading, a press on nothing asks nothing
  a.on_whisper_direct(Some(State::Reading));
  a.whisper_activate();
  assert!(sent(&mut rx).is_empty());
  assert!(crate::model::whisper::fail_text(&Fail::Scope) == t("app.whispers.direct_scope"));
}

#[test]
fn signing_out_of_twitch_takes_its_whispers_off_the_screen() {
  let (mut a, _rx) = app();
  a.on_grant(Platform::Twitch, Some("mellen".into()));
  a.whisper_slash(Slash::To(Via::Twitch, "zed".into(), Some("hi".into())));
  assert!(!a.whisper.timeline.is_empty());
  a.on_grant(Platform::Twitch, None);
  assert!(a.whisper.timeline.is_empty());
  assert_eq!(empty(&mut a), t("app.whispers.direct_off"));
}
