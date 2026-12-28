// restart, reconnect, sleep, lost network: no row lost, none doubled, the order kept. what a feed hands over
// after it comes back (twitch's catch-up, heatsync's copy of the room, a relay's replay, the archive) is slotted in
// by time and counted once, whichever road each line came by and whichever came first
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

const T0: i64 = 1_800_000_000_000;

// a line of `who`, said `s` seconds after T0
fn said(p: Platform, id: &str, who: &str, body: &str, s: i64) -> Message {
  let mut m = Message::system(T0 + s * 1000, p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MsgKind::Chat, id.into(), who.into(), who.into(), body.into());
  m
}

fn twitch_rows(a: &App) -> Vec<String> {
  let i = a.tabs_with(Platform::Twitch, "fo_one")[0];
  a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(|m| m.body.to_string()).collect()
}

fn live(a: &mut App, id: &str, who: &str, body: &str, s: i64) {
  a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, id, who, body, s)));
}

fn catch_up(a: &mut App, lines: &[(&str, &str, &str, i64)]) {
  let msgs = lines.iter().map(|(id, who, body, s)| said(Platform::Twitch, id, who, body, *s)).collect();
  a.on_net(NetEvent::CatchUp { platform: Platform::Twitch, key: "fo_one".into(), msgs });
}

fn room_copy(a: &mut App, id: &str, who: &str, body: &str, s: i64) {
  a.on_net(NetEvent::HsOwn { chan: "fo_one".into(), msg: Box::new(said(Platform::Twitch, id, who, body, s)) });
}

// the twitch socket drops, the room talks for half an hour, it comes back: the catch-up holds the whole gap
// and the lines already on screen again. each once, by time
#[test]
fn a_catch_up_after_a_long_gap_fills_it_in_order_and_skips_what_is_on_screen() {
  let mut a = app(&["fo_one"]);
  for s in 1..=5 {
    live(&mut a, &format!("m{s}"), "amy", &format!("before {s}"), s);
  }
  let mut gap: Vec<(String, String, i64)> = (6..=40).map(|s| (format!("m{s}"), format!("gap {s}"), s)).collect();
  // the answer holds the lines seen before the drop too
  gap.splice(0..0, (4..=5).map(|s| (format!("m{s}"), format!("before {s}"), s)));
  let lines: Vec<(&str, &str, &str, i64)> = gap.iter().map(|(i, b, s)| (&**i, "amy", &**b, *s)).collect();
  catch_up(&mut a, &lines);
  // and the socket's first line after the return
  live(&mut a, "m41", "amy", "after", 41);
  let want: Vec<String> = (1..=5)
    .map(|s| format!("before {s}"))
    .chain((6..=40).map(|s| format!("gap {s}")))
    .chain(["after".into()])
    .collect();
  assert_eq!(twitch_rows(&a), want);
}

// a line of yours typed on the phone during the outage: the catch-up has it, and heatsync's copy of the room comes
// when the other socket is back. one row, whichever is first
#[test]
fn your_line_from_the_phone_is_one_row_when_the_catch_up_comes_first() {
  let mut a = app(&["fo_one"]);
  live(&mut a, "m1", "amy", "hello", 1);
  catch_up(&mut a, &[("p1", "me_dev", "from the phone", 2)]);
  room_copy(&mut a, "p1", "me_dev", "from the phone", 2);
  a.own_copy_over();
  assert_eq!(twitch_rows(&a), ["hello", "from the phone"]);
}

#[test]
fn your_line_from_the_phone_is_one_row_when_heatsyncs_copy_comes_first() {
  let mut a = app(&["fo_one"]);
  live(&mut a, "m1", "amy", "hello", 1);
  room_copy(&mut a, "p1", "me_dev", "from the phone", 2);
  catch_up(&mut a, &[("p1", "me_dev", "from the phone", 2)]);
  a.own_copy_over();
  assert_eq!(twitch_rows(&a), ["hello", "from the phone"]);
}

// the copy is replayed after every reconnect of the heatsync socket: a flapping line replays it again and again
#[test]
fn heatsyncs_copy_replayed_over_and_over_is_one_row() {
  let mut a = app(&["fo_one"]);
  for _ in 0..3 {
    room_copy(&mut a, "p1", "me_dev", "from the phone", 2);
    a.own_copy_over();
  }
  assert_eq!(twitch_rows(&a), ["from the phone"]);
}

// the restart: the archive seeds the tab, then the socket's lines arrive, some of them in the archive too
#[test]
fn after_a_restart_the_archive_and_the_live_socket_share_lines_once() {
  let mut a = app(&["fo_one"]);
  let history: Vec<Chat> =
    (1..=5).map(|s| Chat::Msg(said(Platform::Twitch, &format!("m{s}"), "amy", &format!("said {s}"), s))).collect();
  a.on_net(NetEvent::Backfill("fo_one".into(), history));
  live(&mut a, "m5", "amy", "said 5", 5);
  live(&mut a, "m6", "amy", "said 6", 6);
  live(&mut a, "m6", "amy", "said 6", 6);
  assert_eq!(twitch_rows(&a), ["said 1", "said 2", "said 3", "said 4", "said 5", "said 6"]);
}

// a relay (kick) that hands its replay again after the socket came back
#[test]
fn a_relay_replay_after_a_reconnect_is_never_a_second_row() {
  let mut a = app(&["kick:x_q"]);
  let kick = |id: &str, s: i64| said(Platform::Kick, id, "amy", &format!("k {id}"), s);
  a.on_relay(Platform::Kick, "x_q", vec![kick("k1", 1), kick("k2", 2)], false);
  // the relay resends what it holds, the lines already seen among them
  a.on_relay(Platform::Kick, "x_q", vec![kick("k1", 1), kick("k2", 2), kick("k3", 3)], false);
  let i = a.tabs_with(Platform::Kick, "x_q")[0];
  let rows: Vec<String> = a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(|m| m.body.to_string()).collect();
  assert_eq!(rows, ["k k1", "k k2", "k k3"]);
}

fn mention_rows(a: &App) -> usize {
  a.tabs.iter().find(|t| t.kind == Kind::Mentions).map_or(0, |t| t.view.msgs().count())
}

// the catch-up wins the race for a line that pings you (the fetch held it before the socket handed it over): the
// row is drawn once and tinted, and the live copy still earns its ping, once: the mentions tab, the flash
#[test]
fn a_line_that_pings_you_still_pings_once_when_the_catch_up_won_the_race() {
  let mut a = app(&["fo_one"]);
  a.focused = false;
  catch_up(&mut a, &[("p9", "amy", "hey @me_dev", 3)]);
  assert_eq!(mention_rows(&a), 0, "history pings nobody");
  a.flash = None;
  live(&mut a, "p9", "amy", "hey @me_dev", 3);
  assert_eq!(twitch_rows(&a), ["hey @me_dev"], "one row");
  assert_eq!(mention_rows(&a), 1, "the ping it was owed");
  assert!(a.flash.is_some(), "and the away window is told");
  let i = a.tabs_with(Platform::Twitch, "fo_one")[0];
  assert!(
    a.tabs[i].view.msgs().filter(|m| m.kind.said()).all(|m| m.has(crate::model::message::flag::ALERT)),
    "the red edge stays"
  );
  a.flash = None;
  live(&mut a, "p9", "amy", "hey @me_dev", 3);
  assert_eq!((mention_rows(&a), a.flash.is_some()), (1, false), "a second copy pings nothing");
  assert_eq!(twitch_rows(&a).len(), 1);
}

// the same for the archive after a restart
#[test]
fn a_line_that_pings_you_still_pings_once_when_the_archive_won_the_race() {
  let mut a = app(&["fo_one"]);
  a.focused = false;
  let history = vec![Chat::Msg(said(Platform::Twitch, "p7", "amy", "yo @me_dev", 2))];
  a.on_net(NetEvent::Backfill("fo_one".into(), history));
  assert_eq!(mention_rows(&a), 0);
  live(&mut a, "p7", "amy", "yo @me_dev", 2);
  assert_eq!((twitch_rows(&a).len(), mention_rows(&a)), (1, 1));
  assert!(a.flash.is_some());
}
