// a line of yours typed on another device (the extension, the site) reaches this app as an irc line from your own
// login, with nothing sent from here to explain it. it is a line nobody here has drawn: it must be drawn.
use super::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::auth::Me;
use crate::net::irc::Chat;

fn me() -> Me {
  Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: Some("me_dev".into()),
    youtube: None,
    packs: vec![],
  }
}

fn app(tabs: &[&str]) -> App {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, tabs.iter().map(|t| (*t).into()).collect(), false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  a.on_net(NetEvent::Me(Some(me())));
  a
}

fn said(p: Platform, id: &str, who: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MsgKind::Chat, id.into(), who.into(), who.into(), body.into());
  m
}

fn tw(a: &mut App, id: &str, who: &str, body: &str) {
  a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, id, who, body)));
}

fn kick(a: &mut App, id: &str, who: &str, body: &str) {
  a.on_relay(Platform::Kick, "x_q", vec![said(Platform::Kick, id, who, body)], false);
}

// the tab that carries this room
fn drawn(a: &App, tab: &str) -> Vec<String> {
  let p = if tab == "fo_one" { Platform::Twitch } else { Platform::Kick };
  let key = if tab == "fo_one" { "fo_one" } else { "x_q" };
  let i = a.tabs_with(p, key)[0];
  a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(|m| m.body.to_string()).collect()
}

#[test]
fn your_line_from_another_device_is_drawn_in_a_twitch_tab() {
  let mut a = app(&["fo_one"]);
  tw(&mut a, "t1", "me_dev", "from the ext");
  assert_eq!(drawn(&a, "fo_one"), ["from the ext"]);
}

#[test]
fn your_line_from_another_device_is_drawn_in_a_merged_tab_once_the_wait_is_up() {
  let mut a = app(&["fo_one kick:x_q"]);
  tw(&mut a, "t1", "me_dev", "from the ext");
  a.own_wait_over();
  assert_eq!(drawn(&a, "fo_one"), ["from the ext"]);
}

// the site's send went to twitch and kick, and this app has them as two tabs: each tab must have its line. one
// feed's copy only folds into a row that feed's tab is drawing
#[test]
fn a_send_to_two_feeds_is_a_line_in_each_separate_tab() {
  let mut a = app(&["fo_one", "kick:x_q"]);
  a.on_net(NetEvent::Origin("gg".into()));
  kick(&mut a, "k1", "me_dev", "gg");
  tw(&mut a, "t1", "me_dev", "gg");
  assert_eq!(drawn(&a, "kick:x_q"), ["gg"]);
  assert_eq!(drawn(&a, "fo_one"), ["gg"], "twitch's tab had no copy: kick's line was drawn in another tab");
}

#[test]
fn the_same_two_tabs_with_twitch_first() {
  let mut a = app(&["fo_one", "kick:x_q"]);
  a.on_net(NetEvent::Origin("gg".into()));
  tw(&mut a, "t1", "me_dev", "gg");
  kick(&mut a, "k1", "me_dev", "gg");
  assert_eq!(drawn(&a, "fo_one"), ["gg"]);
  assert_eq!(drawn(&a, "kick:x_q"), ["gg"], "kick's tab had no copy: twitch's line was drawn in another tab");
}

#[test]
fn a_merged_tab_still_folds_the_two_copies_into_one() {
  let mut a = app(&["fo_one kick:x_q"]);
  a.on_net(NetEvent::Origin("gg".into()));
  kick(&mut a, "k1", "me_dev", "gg");
  tw(&mut a, "t1", "me_dev", "gg");
  a.own_wait_over();
  assert_eq!(drawn(&a, "fo_one").len(), 1);
}

// the catch-up after a restart or a dropped socket hands back lines too, yours among them
#[test]
fn history_keeps_your_lines_from_other_devices() {
  let mut a = app(&["fo_one"]);
  let lines = ["site", "ext", "someone"].into_iter().zip(["me_dev", "me_dev", "amy"]);
  let history: Vec<Chat> =
    lines.enumerate().map(|(i, (b, who))| Chat::Msg(said(Platform::Twitch, &format!("h{i}"), who, b))).collect();
  a.on_net(NetEvent::Backfill("fo_one".into(), history));
  assert_eq!(drawn(&a, "fo_one"), ["site", "ext", "someone"]);
}
