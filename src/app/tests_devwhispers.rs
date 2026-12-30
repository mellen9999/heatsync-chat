// whispers with no heatsync login, heard from twitch with this device's own sign-in (net/devwhispers.rs): what the app
// does with what the reader tells it
use super::*;
use crate::i18n::t;
use crate::model::message::Platform;
use crate::model::tabs::Kind;
use crate::model::whisper::{self, Whisper};
use crate::net::Cmd as NetCmd;
use crate::net::devwhispers::Dev;
use crate::net::{Net, NetEvent};
use serde_json::json;

fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<NetCmd>) {
  let (net, rx) = Net::tap();
  (App::new(net, vec!["fo_one".into()], false), rx)
}

fn drained(rx: &mut tokio::sync::mpsc::UnboundedReceiver<NetCmd>) -> Vec<NetCmd> {
  std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn heard(text: &str) -> Whisper {
  let e = json!({ "from_user_id": "11", "from_user_login": "alice", "from_user_name": "Alice", "to_user_id": "7",
    "whisper_id": "w-1", "whisper": { "text": text } });
  crate::model::whisper_direct::from_eventsub(&e, crate::util::time::now_ms(), "7").unwrap()
}

fn rows(a: &mut App) -> Vec<String> {
  let i = a.tab_of(Kind::Whispers).unwrap();
  a.tabs[i].chat().msgs().map(|m| m.body.to_string()).collect()
}

fn empty_says(a: &mut App) -> String {
  let i = a.tab_of(Kind::Whispers).unwrap();
  a.tabs[i].chat().empty_text().to_string()
}

// signed out, a whisper twitch tells this device is a row in the whispers tab like any other
#[test]
fn a_whisper_heard_from_twitch_is_a_row_with_no_heatsync_login() {
  let (mut a, _rx) = app();
  assert!(a.me.is_none());
  assert_eq!(empty_says(&mut a), t("app.builtin.empty_whispers"), "signed out and not listening: the way in");
  a.on_net(NetEvent::DeviceWhispers(Dev::Listening));
  assert_eq!(empty_says(&mut a), t("app.whispers.empty_device"), "listening: the tab says so");
  a.on_net(NetEvent::Whispers { items: vec![heard("hey there")], live: true, epoch: None });
  assert_eq!(rows(&mut a), ["hey there"]);
  assert_eq!(a.whisper.timeline.len(), 1);
}

// the heatsync socket's copy of the same whisper (same twitch whisper id), before or after, is not a second row
#[test]
fn a_whisper_both_roads_carry_is_shown_once() {
  let server = json!({ "from_twitch_id": "11", "from_twitch_login": "alice", "from_twitch_display": "Alice",
    "to_twitch_id": "7", "content": "hey there", "external_message_id": "w-1" });
  for device_first in [true, false] {
    let (mut a, _rx) = app();
    let theirs = whisper::parse(&server, 7, None).unwrap();
    let ours = heard("hey there");
    let (x, y) = if device_first { (ours, theirs) } else { (theirs, ours) };
    a.on_net(NetEvent::Whispers { items: vec![x], live: true, epoch: None });
    a.on_net(NetEvent::Whispers { items: vec![y], live: true, epoch: None });
    assert_eq!(rows(&mut a), ["hey there"], "device_first={device_first}");
  }
}

// a sign-in made before whispers were asked for: one quiet step, nothing opens, no line in any chat, chat untouched
#[test]
fn a_sign_in_without_the_whispers_permission_asks_once_quietly_and_touches_nothing() {
  let (mut a, mut rx) = app();
  a.on_grant(Platform::Twitch, Some("me_dev".into()));
  drained(&mut rx);
  let before: Vec<usize> = a.tabs.iter().map(|t| t.view.msgs().count()).collect();
  for _ in 0..3 {
    a.on_net(NetEvent::DeviceWhispers(Dev::NeedScope));
  }
  assert_eq!(empty_says(&mut a), t("app.reapprove"), "the empty whispers tab names the one step");
  assert_eq!(a.older, [Platform::Twitch], "ctrl-l carries the one ask, once");
  assert_eq!(a.tabs.iter().map(|t| t.view.msgs().count()).collect::<Vec<_>>(), before, "no line in any tab");
  assert!(drained(&mut rx).is_empty(), "no command: the browser opens only when ctrl-l is pressed");
  // the permission lands: the ask goes with the next login (DeviceAsk), the tab listens
  a.on_net(NetEvent::DeviceAsk { platform: Platform::Twitch, ok: true });
  a.on_net(NetEvent::DeviceWhispers(Dev::Listening));
  assert!(a.older.is_empty());
  assert_eq!(empty_says(&mut a), t("app.whispers.empty_device"));
}

// a heatsync login carries whispers itself: the device reader going quiet leaves the account's tab as it was
#[test]
fn the_account_keeps_its_own_empty_line() {
  let (mut a, _rx) = app();
  a.me = Some(crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(7),
    names: vec![],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  a.whisper_empty();
  let own = empty_says(&mut a);
  a.on_net(NetEvent::DeviceWhispers(Dev::NeedScope));
  assert_eq!(empty_says(&mut a), own);
  assert!(a.older.is_empty(), "an account's permissions are the account's to sort out");
}

// ---- sending with no heatsync login: the device's own twitch sign-in carries the whisper (net/whispersend.rs)

fn typed(a: &mut App, s: &str) {
  a.line.set_text(s.into());
  a.send();
}

fn whispers_out(rx: &mut tokio::sync::mpsc::UnboundedReceiver<NetCmd>) -> Vec<String> {
  drained(rx)
    .into_iter()
    .filter_map(|c| match c {
      NetCmd::Social(crate::net::social::Cmd::WhisperSend { login, text, .. }) => Some(format!("{login} {text}")),
      NetCmd::Social(crate::net::social::Cmd::DmSend { login, .. }) => Some(format!("dm {login}")),
      _ => None,
    })
    .collect()
}

fn last_said(a: &App) -> String {
  a.tabs[a.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
}

#[test]
fn a_twitch_sign_in_alone_sends_a_whisper() {
  let (mut a, mut rx) = app();
  a.on_grant(Platform::Twitch, Some("me_dev".into()));
  drained(&mut rx);
  typed(&mut a, "/w alice hello there");
  assert_eq!(whispers_out(&mut rx), ["alice hello there"], "the send goes out with no heatsync login");
  assert_eq!(a.whisper.timeline.len(), 1);
}

#[test]
fn no_sign_in_at_all_sends_nothing_and_says_how_in() {
  let (mut a, mut rx) = app();
  typed(&mut a, "/w alice hello");
  assert!(whispers_out(&mut rx).is_empty());
  assert!(last_said(&a).contains("log in"));
  assert!(a.whisper.timeline.is_empty(), "no row for a send that never started");
}

#[test]
fn a_dm_is_still_heatsync_only() {
  let (mut a, mut rx) = app();
  a.on_grant(Platform::Twitch, Some("me_dev".into()));
  drained(&mut rx);
  typed(&mut a, "/dm alice hello");
  assert!(whispers_out(&mut rx).is_empty());
}

// a failed send is the red row with its retry; a sign-in short of the permission also lights the one ctrl-l ask
#[test]
fn a_send_refused_for_the_permission_is_a_red_row_and_asks_once() {
  let (mut a, mut rx) = app();
  a.on_grant(Platform::Twitch, Some("me_dev".into()));
  typed(&mut a, "/w alice hello");
  drained(&mut rx);
  let key = a.whisper.timeline.iter().next().unwrap().key;
  a.on_net(NetEvent::WhisperSent { key, res: Err(whisper::Fail::Scope) });
  assert_eq!(a.older, [Platform::Twitch], "ctrl-l carries the ask");
  let w = a.whisper.timeline.iter().next().unwrap().clone();
  assert!(matches!(w.status, whisper::Status::Failed(whisper::Fail::Scope)));
  let m = whisper::message(&w, false, 0);
  assert!(m.has(crate::model::message::flag::ALERT), "the failed row wears the red fill");
  assert!(m.body.contains(t("app.reapprove")));
  // enter on the row sends it again
  a.whisper_activate();
}

#[test]
fn a_twitch_sign_in_alone_may_whisper_and_none_may_not() {
  let (mut a, _rx) = app();
  assert!(!a.can_whisper());
  a.on_grant(Platform::Twitch, Some("me_dev".into()));
  assert!(a.can_whisper());
}
