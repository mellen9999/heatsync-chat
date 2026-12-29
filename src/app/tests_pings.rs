// per-channel notification rules, headless: the go-live bell (default / on / off) and muted pings,
// reachable from the tab's edit panel, kept between runs
use super::*;
use crate::model::message::Message;
use crate::model::pings::Bell;
use crate::model::stream_events::Line;

fn app() -> App {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  a.mentions.set(["me_dev"]);
  a.set.mention_volume = crate::model::settings::Volume::V0;
  a.set.title_flash = true;
  a.focused = false;
  a
}

fn fresh() {
  let _ = std::fs::remove_dir_all(store::folder());
}

fn ping(a: &mut App, room: &str) {
  let mut m = Message::system(1, Platform::Twitch, "x");
  (m.kind, m.login, m.nick, m.body) =
    (crate::model::message::Kind::Chat, "bob".into(), "bob".into(), "hi @me_dev".into());
  a.scan_mention(Platform::Twitch, room, &mut m);
}

const MUTE_OFF: &str = "mute sound and alerts here:off";

fn menu(a: &mut App) -> Vec<String> {
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  a.edit_labels(i)
}

fn pick(a: &mut App, label: &str) {
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  a.edit_pick(i, label);
}

#[test]
fn the_edit_panel_has_a_go_live_toast_row_and_a_mute_row_and_they_stick() {
  fresh();
  let mut a = app();
  let m = menu(&mut a);
  assert!(m.contains(&"go-live toast:default".to_string()) && m.contains(&MUTE_OFF.to_string()), "{m:?}");
  pick(&mut a, "go-live toast:default");
  assert_eq!(a.pings.bell(Platform::Twitch, "fo_one"), Bell::On);
  assert!(menu(&mut a).contains(&"go-live toast:on".to_string()), "the go-live toast reads on");
  pick(&mut a, "go-live toast:on");
  assert_eq!(a.pings.bell(Platform::Twitch, "fo_one"), Bell::Off);
  pick(&mut a, MUTE_OFF);
  assert!(a.pings.muted(Platform::Twitch, "Fo_one"));
  assert!(menu(&mut a).contains(&"mute sound and alerts here:on".to_string()), "the mute row now reads on");
  // a restart keeps both
  let b = app();
  assert_eq!(b.pings.bell(Platform::Twitch, "fo_one"), Bell::Off);
  assert!(b.pings.muted(Platform::Twitch, "fo_one"));
}

#[test]
fn a_muted_tab_still_gets_the_mention_but_no_flash() {
  fresh();
  let mut a = app();
  ping(&mut a, "fo_one");
  assert!(a.flash.is_some(), "away and not muted: the title flashes");
  a.flash = None;
  a.pings.set_mute(Platform::Twitch, "fo_one", true);
  ping(&mut a, "fo_one");
  assert!(a.flash.is_none(), "muted: silent");
  let t = a.tabs.iter().find(|t| t.kind == Kind::Mentions).unwrap();
  assert_eq!(t.view.msgs().count(), 2, "both landed in the mentions tab");
  ping(&mut a, "other");
  assert!(a.flash.is_some(), "another room still pings");
}

// the taskbar entry lights up for a mention while the window is away, through the one door the ping and the
// popup use, so it holds the same rules: not while you look, not for a muted channel, not while streamer mode
// holds sounds back, not when the flash switch is off (the one switch of the title too), and once per time away
#[test]
fn a_mention_while_away_lights_the_taskbar_by_the_ping_rules() {
  use crate::model::schema::Fx;
  use crate::model::settings::Streamer as Mode;
  fresh();
  let mut a = app();
  assert!(a.set.title_flash, "on by default");
  a.focused = true;
  ping(&mut a, "fo_one");
  assert!(!a.attention, "you are looking: nothing to light");
  a.focused = false;
  a.pings.set_mute(Platform::Twitch, "fo_one", true);
  ping(&mut a, "fo_one");
  assert!(!a.attention, "a muted channel stays dark");
  a.pings.set_mute(Platform::Twitch, "fo_one", false);
  a.set.title_flash = false;
  ping(&mut a, "fo_one");
  assert!(!a.attention && a.flash.is_none(), "the one flash switch is off: no taskbar light, no title flash");
  a.set.title_flash = true;
  ping(&mut a, "fo_one");
  assert!(a.attention && a.flash.is_some(), "on: the one switch lights both");
  a.attention = false;
  a.flash = None;
  a.set.streamer = Mode::On;
  a.applied(Fx::Streamer);
  ping(&mut a, "fo_one");
  assert!(!a.attention, "streamer mode holds it like the sound");
  a.set.streamer_sounds = true;
  ping(&mut a, "fo_one");
  assert!(a.attention, "keep sounds lets the ping and the flash through");
  // coming back puts it down, and the next time away lights it again
  a.attention = false;
  a.set.streamer = Mode::Off;
  a.applied(Fx::Streamer);
  let mut m = Message::system(1, Platform::Twitch, "x");
  (m.kind, m.login, m.nick, m.body) =
    (crate::model::message::Kind::Chat, "bob".into(), "bob".into(), "hi @me_dev".into());
  m.flags |= crate::model::message::flag::HISTORY;
  a.scan_mention(Platform::Twitch, "fo_one", &mut m);
  assert!(!a.attention, "backlog is not a new ping");
  ping(&mut a, "fo_one");
  assert!(a.attention);
  a.on_window_focus(true);
  assert!(!a.attention, "looking at it again puts the flag down");
  a.on_window_focus(false);
  ping(&mut a, "fo_one");
  assert!(a.attention, "away again: lit again");
}

#[test]
fn the_bell_decides_a_go_live_popup_per_channel() {
  fresh();
  let mut a = app();
  a.set.notify = false;
  let live = |n: &str| Line::went_live(Platform::Twitch, n, "chess");
  assert!(a.stream_alert(&live("x_q")).is_none(), "default follows the global switch");
  a.pings.set_bell(Platform::Twitch, "x_q", Bell::On);
  assert!(a.stream_alert(&live("x_q")).is_some(), "on: this channel always tells you");
  a.set.notify = true;
  a.pings.set_bell(Platform::Twitch, "x_q", Bell::Off);
  assert!(a.stream_alert(&live("x_q")).is_none(), "off: never");
  assert!(a.stream_alert(&live("po_demo1")).is_some(), "others follow the global switch");
  a.focused = true;
  a.pings.set_bell(Platform::Twitch, "x_q", Bell::On);
  assert!(a.stream_alert(&live("x_q")).is_none(), "you are looking at the window");
}

#[test]
fn a_muted_tab_wears_a_mark() {
  fresh();
  let mut a = app();
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  assert!(!a.tab_muted(i));
  a.pings.set_mute(Platform::Twitch, "fo_one", true);
  assert!(a.tab_muted(i));
}
