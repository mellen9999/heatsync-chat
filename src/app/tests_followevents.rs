// follow events: the row menu's "hide events from <channel>" and the settings screen that lists every followed
// channel. the server holds the rule; these watch what goes out and what the screen shows of the answer
use super::lists::Kind;
use super::screen::{Page, Target};
use super::*;
use crate::model::followevents::Channels;
use crate::model::stream_events::{Line, Tone};
use crate::net::followevents::{Got, Op};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use tokio::sync::mpsc::UnboundedReceiver;
use winit::keyboard::{Key, NamedKey};

fn boot() -> (App, UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  (app, rx)
}

fn me() -> crate::net::auth::Me {
  crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

// what went out to follow events, in order
fn ops(rx: &mut UnboundedReceiver<Cmd>) -> Vec<Op> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(social::Cmd::FollowEvents(op)) => Some(op),
      _ => None,
    })
    .collect()
}

fn live(ch: &str) -> Line {
  Line {
    platform: Platform::Twitch,
    channel: ch.into(),
    text: format!("[{ch}] ◆ went live").into(),
    tone: Tone::Online,
    name: ch.into(),
    color: None,
    user_id: None,
    verb: "◆ went live".into(),
    game: "".into(),
    title: "".into(),
    train: None,
  }
}

fn follows(names: &[&str]) -> Got {
  Got::Loaded {
    follows: Ok(names.iter().map(|n| (n.to_string(), n.to_string())).collect()),
    channels: Some(Channels::default()),
    games: Some(vec![]),
  }
}

fn open(app: &mut App) {
  app.open_screen(Page::Settings);
  let s = app.screen.as_mut().unwrap();
  let (lines, targets) = s.lines(&app.set);
  let at = targets.iter().position(|t| matches!(t, Target::Def(d) if d.id == "follow_events")).expect("a settings row");
  s.st.at = at;
  s.st.settle(&lines);
  app.on_key(Key::Named(NamedKey::Enter), None);
}

fn rows(app: &App) -> Vec<String> {
  let s = app.screen.as_ref().unwrap();
  let (lines, _) = s.lines(&app.set);
  lines
    .into_iter()
    .filter_map(|l| match l {
      L::Row { a, pill, .. } => Some(format!("{a}{}", pill.map_or("", |p| if p { " [x]" } else { " [ ]" }))),
      _ => None,
    })
    .collect()
}

fn press(app: &mut App, k: &'static str) {
  app.on_key(Key::Character(k), Some(k));
}

// the row for this slot becomes the one the cursor is on
fn go_to(app: &mut App, key: &str) {
  let s = app.screen.as_mut().unwrap();
  let slots = s.ls.as_ref().unwrap().fe.slots();
  let n = slots.iter().position(|x| matches!(x, super::followevents::Slot::Chan(k) if k == key)).unwrap();
  let (lines, _) = s.lines(&app.set);
  s.st.at = s.lines(&app.set).1.iter().position(|t| matches!(t, Target::Item(i) if *i == n)).unwrap();
  s.st.settle(&lines);
}

#[test]
fn a_went_live_line_offers_to_hide_its_channels_events_and_the_server_takes_it() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  app.on_stream(live("x_q"));
  app.redraw();
  let area = app.chat_area();
  let mut asked = false;
  for y in (area.y..area.bottom()).step_by(2) {
    app.tabs[app.active].view.deselect();
    (app.overlay, app.pointer) = (None, (area.x + 200, y));
    app.right_click();
    if app.pop().is_some() {
      asked = true;
      break;
    }
  }
  assert!(asked, "a right-click on the line opens its menu");
  let labels: Vec<String> = app.pop().unwrap().menu.items.iter().map(|i| i.1.clone()).collect();
  assert_eq!(labels, ["hide events from x_q"]);
  app.on_key(Key::Named(NamedKey::Enter), None);
  let sent = ops(&mut rx);
  assert!(matches!(sent.as_slice(), [Op::Hide(Platform::Twitch, c)] if &**c == "x_q"));
  // the answer: its lines already here go
  app.on_net(NetEvent::FollowEvents(Ok(Got::Hidden("x_q".into()))));
  let v = &app.tabs[app.active].view;
  assert!(!v.msgs().any(|m| m.hideable()), "its event lines are gone");
  assert!(v.msgs().any(|m| m.body.contains("x_q")), "and the line says so");
}

// right-click down the chat until a line's menu opens
fn open_menu(app: &mut App) -> bool {
  app.redraw();
  let area = app.chat_area();
  for y in (area.y..area.bottom()).step_by(2) {
    app.tabs[app.active].view.deselect();
    (app.overlay, app.pointer) = (None, (area.x + 200, y));
    app.right_click();
    if app.pop().is_some() {
      return true;
    }
  }
  false
}

// no account to hold the rule: the same menu keeps the channel on this device, its lines go, and nothing is asked
#[test]
fn signed_out_the_menu_hides_the_channel_on_this_device_and_asks_nobody() {
  let (mut app, mut rx) = boot();
  app.on_stream(live("x_q"));
  assert!(open_menu(&mut app));
  let labels: Vec<String> = app.pop().unwrap().menu.items.iter().map(|i| i.1.clone()).collect();
  assert_eq!(labels, ["hide events from x_q"]);
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(ops(&mut rx).is_empty(), "no account: nothing goes out");
  assert_eq!(app.fe.device.list, ["x_q"]);
  assert!(crate::store::read("followeventshidden").is_some_and(|t| t.contains("x_q")), "kept in a file");
  let v = &app.tabs[app.active].view;
  assert!(!v.msgs().any(|m| m.hideable()), "its event lines are gone");
  assert!(v.msgs().any(|m| m.body.contains("hidden on this device")), "and the line says where");
}

// the settings screen signed out is the list of what this device hides, each row one press from shown again
#[test]
fn signed_out_the_screen_lists_what_this_device_hides_and_a_toggle_shows_it_again() {
  let (mut app, mut rx) = boot();
  app.fe.device = Channels { only: false, list: vec!["x_q".into(), "kick/tr_example".into()] };
  open(&mut app);
  assert!(ops(&mut rx).is_empty(), "nothing to load with no account");
  let r = rows(&app);
  assert!(r.contains(&"x_q [ ]".to_owned()) && r.contains(&"kick/tr_example [ ]".to_owned()), "{r:?}");
  go_to(&mut app, "x_q");
  press(&mut app, " ");
  assert_eq!(app.fe.device.list, ["kick/tr_example"]);
  assert!(ops(&mut rx).is_empty());
  go_to(&mut app, "kick/tr_example");
  press(&mut app, "c");
  assert!(app.fe.device.list.is_empty(), "check all shows every one again");
  assert!(crate::store::read("followeventshidden").is_some_and(|t| t == "[]"));
}

// a login: what the device hid goes to the account one channel at a time, and what the account took leaves the device
#[test]
fn a_login_moves_the_hidden_channels_to_the_account_and_a_refusal_keeps_the_rest() {
  let (mut app, mut rx) = boot();
  app.fe.device = Channels { only: false, list: vec!["x_q".into(), "kick/tr_example".into()] };
  app.me = Some(me());
  app.fe_merge_device();
  let sent = ops(&mut rx);
  assert!(
    matches!(sent.as_slice(), [Op::Merge(k)] if k.iter().map(|k| &**k).collect::<Vec<_>>() == ["x_q", "kick/tr_example"])
  );
  // the account took the first, then refused: the second waits for the next login
  app.on_net(NetEvent::FollowEvents(Ok(Got::Merged(vec!["x_q".into()]))));
  assert_eq!(app.fe.device.list, ["kick/tr_example"]);
  assert!(app.tabs[app.active].view.msgs().any(|m| m.body.contains("1 hidden channels moved")));
  app.on_net(NetEvent::FollowEvents(Ok(Got::Merged(vec!["kick/tr_example".into()]))));
  assert!(app.fe.device.list.is_empty() && crate::store::read("followeventshidden").is_none());
}

#[test]
fn the_screen_lists_every_follow_and_a_toggle_sends_one_write_at_a_time() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  assert_eq!(app.screen.as_ref().unwrap().ls.as_ref().unwrap().kind, Kind::Follows);
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Load]));
  app.on_net(NetEvent::FollowEvents(Ok(follows(&["alice", "bob", "cy"]))));
  let r = rows(&app);
  assert!(r.contains(&"alice [x]".to_owned()) && r.contains(&"cy [x]".to_owned()), "{r:?}");
  // two toggles before the first answer: one write out, the second waits behind it
  go_to(&mut app, "alice");
  app.on_key(Key::Named(NamedKey::Enter), None);
  go_to(&mut app, "bob");
  app.on_key(Key::Named(NamedKey::Enter), None);
  let sent = ops(&mut rx);
  assert_eq!(sent.len(), 1, "one write at a time");
  let Op::Channels(c) = &sent[0] else { panic!("channels") };
  assert_eq!(c.list, ["alice"]);
  // its answer sends what changed since, as one
  app.on_net(NetEvent::FollowEvents(Ok(Got::Saved { channels: Some(c.clone()), games: None })));
  let Some(Op::Channels(c)) = ops(&mut rx).pop() else { panic!("the second write") };
  assert_eq!(c.list, ["alice", "bob"]);
  let r = rows(&app);
  assert!(
    r.contains(&"alice [ ]".to_owned()) && r.contains(&"bob [ ]".to_owned()) && r.contains(&"cy [x]".to_owned()),
    "{r:?}"
  );
}

#[test]
fn check_all_and_uncheck_all_act_on_what_the_search_shows() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  app.on_net(NetEvent::FollowEvents(Ok(follows(&["alice", "alan", "bob"]))));
  let _ = ops(&mut rx);
  press(&mut app, "/");
  for c in ["a", "l"] {
    press(&mut app, c);
  }
  app.on_key(Key::Named(NamedKey::Enter), None);
  press(&mut app, "u");
  let Some(Op::Channels(c)) = ops(&mut rx).pop() else { panic!("a write") };
  assert_eq!(c.list, ["alan", "alice"]);
  assert!(!c.only);
}

#[test]
fn a_game_is_added_and_the_failed_write_reads_the_server_back() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  app.on_net(NetEvent::FollowEvents(Ok(follows(&["alice"]))));
  let _ = ops(&mut rx);
  press(&mut app, "a");
  for c in ["c", "h", "e", "s", "s"] {
    press(&mut app, c);
  }
  app.on_key(Key::Named(NamedKey::Enter), None);
  let Some(Op::Games(g)) = ops(&mut rx).pop() else { panic!("a games write") };
  assert_eq!(g, ["chess"]);
  // the write failed: the screen asks what the server really holds
  app.on_net(NetEvent::FollowEvents(Err(crate::net::followevents::Fail::Other)));
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Load]));
}

#[test]
fn a_refused_load_does_not_ask_again_forever() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  let _ = ops(&mut rx);
  app.on_net(NetEvent::FollowEvents(Err(crate::net::followevents::Fail::Auth)));
  assert!(ops(&mut rx).is_empty());
}

// ---- a channel hidden on the account (the phone's "hide events from <channel>") stays quiet here ----

fn hidden(keys: &[&str]) -> NetEvent {
  NetEvent::FollowEvents(Ok(Got::Lists {
    channels: Some(Channels { only: false, list: keys.iter().map(|k| k.to_string()).collect() }),
    games: None,
  }))
}

fn all_lines(app: &App) -> usize {
  app.tabs[app.active].view.msgs().count()
}

fn tone(ch: &str, tone: Tone) -> Line {
  Line { tone, ..live(ch) }
}

// the room's frame for the channel you have open, the server's frame for one you only follow: one door, one answer
#[test]
fn a_channel_the_account_hides_draws_no_yellow_line_by_any_door() {
  let (mut app, _rx) = boot();
  app.me = Some(me());
  app.on_net(hidden(&["fo_one", "x_q"]));
  let before = all_lines(&app);
  for ch in ["fo_one", "x_q"] {
    for t in [Tone::Online, Tone::Switch, Tone::Offline, Tone::Raid, Tone::Shout] {
      app.on_stream(tone(ch, t));
    }
  }
  assert_eq!(all_lines(&app), before, "nothing drawn for a hidden channel, its own tab included");
  // the control: a channel that is not hidden still speaks, and so does what the list never covers
  app.on_stream(live("other_ch"));
  assert_eq!(all_lines(&app), before + 1, "every real switch still shows");
  app.on_stream(tone("fo_one", Tone::Redeem));
  assert_eq!(all_lines(&app), before + 2, "a channel's own redeems are not its event lines");
}

#[test]
fn a_hot_chat_call_for_a_hidden_channel_is_not_made_either() {
  let (mut app, _rx) = boot();
  app.me = Some(me());
  app.set.moments = true;
  app.on_net(hidden(&["fo_one"]));
  let before = all_lines(&app);
  app.on_net(NetEvent::Moment { platform: Platform::Twitch, key: "fo_one".into(), text: "chat is going off".into() });
  assert_eq!(all_lines(&app), before);
  app.on_net(hidden(&[]));
  app.on_net(NetEvent::Moment { platform: Platform::Twitch, key: "fo_one".into(), text: "chat is going off".into() });
  assert_eq!(all_lines(&app), before + 1, "shown again, the next call is told");
}

#[test]
fn a_hide_made_on_another_device_stops_new_lines_and_leaves_the_drawn_ones_and_an_unhide_brings_back_future_ones() {
  let (mut app, _rx) = boot();
  app.me = Some(me());
  app.on_stream(live("x_q"));
  let drawn = app.tabs[app.active].view.msgs().filter(|m| m.hideable()).count();
  assert_eq!(drawn, 1);
  app.on_net(hidden(&["x_q"]));
  assert_eq!(
    app.tabs[app.active].view.msgs().filter(|m| m.hideable()).count(),
    drawn,
    "what is drawn stays where it is: nothing moves under the reader"
  );
  app.on_stream(tone("x_q", Tone::Offline));
  app.on_stream(live("x_q"));
  assert_eq!(app.tabs[app.active].view.msgs().filter(|m| m.hideable()).count(), drawn, "no new line while hidden");
  app.on_net(hidden(&[]));
  app.on_stream(tone("x_q", Tone::Offline));
  app.on_stream(live("x_q"));
  assert!(app.tabs[app.active].view.msgs().filter(|m| m.hideable()).count() > drawn, "future lines are back");
}

#[test]
fn mode_only_hides_whatever_is_not_on_the_list() {
  let (mut app, _rx) = boot();
  app.me = Some(me());
  app.on_net(NetEvent::FollowEvents(Ok(Got::Lists {
    channels: Some(Channels { only: true, list: vec!["x_q".into()] }),
    games: None,
  })));
  let before = all_lines(&app);
  app.on_stream(live("fo_one"));
  assert_eq!(all_lines(&app), before);
  app.on_stream(live("x_q"));
  assert_eq!(all_lines(&app), before + 1);
}

#[test]
fn signed_out_the_channels_this_device_hides_stay_quiet_on_the_room_door_too() {
  let (mut app, _rx) = boot();
  app.me = None;
  app.fe.device = Channels { only: false, list: vec!["fo_one".into()] };
  let before = all_lines(&app);
  app.on_stream(live("fo_one"));
  assert_eq!(all_lines(&app), before);
}

// the list is read at sign-in, again when the socket is back, and when another copy of the account saved it
#[test]
fn the_lists_are_read_at_sign_in_on_a_reconnect_and_when_another_device_changes_them() {
  let (mut app, mut rx) = boot();
  app.on_net(NetEvent::Me(Some(me())));
  assert!(ops(&mut rx).iter().any(|o| matches!(o, Op::Lists)), "read at sign-in");
  app.on_net(NetEvent::HsUp);
  assert!(ops(&mut rx).iter().any(|o| matches!(o, Op::Lists)), "read again when the socket is back");
  std::thread::sleep(std::time::Duration::from_millis(5));
  app.pushed = Default::default();
  app.on_net(NetEvent::Refetch(crate::model::livegate::Ask::EventLists));
  assert!(ops(&mut rx).iter().any(|o| matches!(o, Op::Lists)), "read when another device saved it");
  // signed out there is no account to ask
  app.on_net(NetEvent::Me(None));
  let _ = ops(&mut rx);
  app.on_net(NetEvent::Refetch(crate::model::livegate::Ask::EventLists));
  assert!(ops(&mut rx).is_empty());
}
