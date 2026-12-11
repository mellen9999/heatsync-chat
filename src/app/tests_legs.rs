// the whole app headless, a tab that reads several channels of one platform (`forsen +xqc`): both joined, a tile on
// each row, the chip strip and where a line goes (the first channel until you choose more), a reply that stays in
// its channel, moderation scoped to the channel of the row, and what is saved
use super::tests_sendto::{me, type_and_send};
use super::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::Cmd;

type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

// forsen and xqc on twitch in one tab, signed in, both live
fn boot(lines: &[&str]) -> (App, Rx) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, lines.iter().map(|l| (*l).into()).collect(), false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(560, 300);
  app.on_net(NetEvent::Me(Some(me())));
  app.live_mark(Platform::Twitch, "forsen", true);
  app.live_mark(Platform::Twitch, "xqc", true);
  app.redraw();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

fn said(p: Platform, id: &str, who: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MsgKind::Chat, id.into(), who.into(), who.into(), body.into());
  m
}

fn line(app: &mut App, chan: &str, id: &str, body: &str) {
  app.on_net(NetEvent::Relay {
    platform: Platform::Twitch,
    key: chan.into(),
    msgs: vec![said(Platform::Twitch, id, "amy", body)],
    history: false,
  });
}

fn sent(rx: &mut Rx) -> Vec<(String, bool)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Send { chan, reply, .. } => Some((chan.to_string(), reply.is_some())),
      _ => None,
    })
    .collect()
}

fn chips(app: &App) -> Vec<(String, bool)> {
  app.leg_chips().0
}

#[test]
fn a_tab_with_two_twitch_channels_is_one_tab_that_joins_both() {
  let (net, mut rx) = Net::tap();
  let app = App::new(net, vec!["forsen +xqc".into()], false);
  let t = app.tabs.iter().find(|t| t.kind == Kind::Chat).unwrap();
  assert_eq!(&*t.name, "forsen");
  assert_eq!(t.sources.iter().map(|s| &*s.1).collect::<Vec<_>>(), ["forsen", "xqc"]);
  assert_eq!(t.ids.iter().map(|s| &**s).collect::<Vec<_>>(), ["twitch", "twitch:xqc"]);
  let joined: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| if let Cmd::Join(c) = c { Some(c.to_string()) } else { None })
    .collect();
  assert!(joined.contains(&"forsen".to_owned()) && joined.contains(&"xqc".to_owned()), "{joined:?}");
  assert_eq!(super::tabs::spec_of(t).full_line(), "forsen +xqc");
}

#[test]
fn each_row_wears_the_tile_of_its_own_channel_and_reads_its_own_room() {
  let (mut app, _rx) = boot(&["forsen +xqc"]);
  line(&mut app, "forsen", "a1", "hello");
  line(&mut app, "xqc", "a2", "world");
  let t = &app.tabs[app.active];
  let rows: Vec<_> = t
    .view
    .shown_msgs()
    .filter_map(|m| m.x.as_deref().map(|x| (x.tile, x.src.to_string(), x.leg.to_string())))
    .collect();
  assert_eq!(
    rows,
    [(1, "forsen".to_owned(), "".to_owned()), (2, "xqc".to_owned(), "xqc".to_owned())],
    "the first channel is the tab's own room, the second reads its own"
  );
  assert_eq!(t.tile(0), "T1");
  assert_eq!(t.tile(1), "T2");
}

#[test]
fn a_tab_with_one_channel_per_platform_stamps_nothing() {
  let (mut app, _rx) = boot(&["forsen"]);
  line(&mut app, "forsen", "a1", "hello");
  let t = &app.tabs[app.active];
  assert!(t.view.shown_msgs().all(|m| m.x.is_none()), "no extra allocated, no tile");
  assert!(app.leg_chips().0.is_empty());
}

#[test]
fn a_line_goes_to_the_first_channel_until_a_chip_is_lit() {
  let (mut app, mut rx) = boot(&["forsen +xqc"]);
  assert_eq!(chips(&app), [("T1".to_owned(), true), ("T2".to_owned(), false)]);
  assert_eq!(app.leg_chips().1, None);
  assert_eq!(app.hint(), "send to forsen");
  type_and_send(&mut app, "one");
  assert_eq!(sent(&mut rx), [("forsen".to_owned(), false)]);
  // alt-shift-2: xqc joins the send
  assert!(app.toggle_leg(1));
  assert_eq!(chips(&app), [("T1".to_owned(), true), ("T2".to_owned(), true)]);
  assert_eq!(app.leg_chips().1.as_deref(), Some("2 channels"));
  assert_eq!(app.hint(), "send to 2: forsen, xqc");
  type_and_send(&mut app, "two");
  assert_eq!(sent(&mut rx), [("forsen".to_owned(), false), ("xqc".to_owned(), false)]);
  // the last chip lit cannot be turned off
  assert!(app.toggle_leg(0));
  assert!(app.toggle_leg(1));
  assert_eq!(chips(&app), [("T1".to_owned(), false), ("T2".to_owned(), true)]);
  assert!(app.toggle_leg(0), "back on");
  assert!(!app.toggle_leg(5), "no sixth channel here");
}

#[test]
fn the_next_channel_steps_alone_and_wraps() {
  let (mut app, mut rx) = boot(&["forsen +xqc"]);
  assert!(app.cycle_send());
  type_and_send(&mut app, "to xqc");
  assert_eq!(sent(&mut rx), [("xqc".to_owned(), false)]);
  assert_eq!(chips(&app), [("T1".to_owned(), false), ("T2".to_owned(), true)]);
  assert!(app.cycle_send());
  type_and_send(&mut app, "to forsen");
  assert_eq!(sent(&mut rx), [("forsen".to_owned(), false)]);
}

// answering a line in one channel goes there and nowhere else, whatever is lit, and says so in the hint
#[test]
fn a_reply_goes_to_the_channel_of_its_row_alone() {
  let (mut app, mut rx) = boot(&["forsen +xqc"]);
  assert!(app.toggle_leg(1));
  line(&mut app, "forsen", "a1", "first");
  line(&mut app, "xqc", "a2", "second");
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.reply_selected();
  assert_eq!(app.hint(), "reply to @amy in xqc");
  type_and_send(&mut app, "yes");
  assert_eq!(sent(&mut rx), [("xqc".to_owned(), true)], "both chips were lit; the answer stays in xqc");
  // the next line is no longer a reply: both chips again
  type_and_send(&mut app, "after");
  assert_eq!(sent(&mut rx), [("forsen".to_owned(), false), ("xqc".to_owned(), false)]);
  // and a row of the first channel answers there
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.select_move(-1);
  app.reply_selected();
  type_and_send(&mut app, "no");
  assert_eq!(sent(&mut rx), [("forsen".to_owned(), true)]);
}

// a ban from a row acts in that row's channel
#[test]
fn a_moderation_subject_is_the_channel_of_its_row() {
  let (mut app, _rx) = boot(&["forsen +xqc"]);
  line(&mut app, "forsen", "a1", "first");
  line(&mut app, "xqc", "a2", "second");
  let rooms: Vec<Box<str>> = app.tabs[app.active].view.shown_msgs().map(|m| app.room_of(m).unwrap()).collect();
  assert_eq!(rooms.iter().map(|r| &**r).collect::<Vec<_>>(), ["forsen", "xqc"]);
}

// the box reads a word against the channel the line goes to
#[test]
fn the_box_reads_its_emotes_in_the_channel_the_line_goes_to() {
  let (mut app, _rx) = boot(&["forsen +xqc"]);
  assert_eq!(app.draft_room(), "forsen");
  assert!(app.cycle_send());
  assert_eq!(app.draft_room(), "xqc");
}

#[test]
fn the_tab_saves_both_ways_and_is_named_by_its_first_channel() {
  let _ = std::fs::remove_dir_all(store::folder());
  let (mut app, _rx) = boot(&["forsen +xqc", "kick:k1 +kick:k2"]);
  app.save_tabs();
  let saved = store::load_tabs();
  assert_eq!(saved.iter().map(|l| &**l).collect::<Vec<_>>(), ["forsen +xqc", "kick:k1 +kick:k2"]);
  // the file an older build reads is the plain lines
  let plain = std::fs::read_to_string(store::folder().join("tabs")).unwrap();
  assert_eq!(plain, "forsen\nkick:k1\n");
}

#[test]
fn editing_a_tab_adds_and_drops_channels_and_numbers_the_rows_again() {
  let (mut app, mut rx) = boot(&["forsen +xqc"]);
  line(&mut app, "forsen", "a1", "first");
  line(&mut app, "xqc", "a2", "second");
  while rx.try_recv().is_ok() {}
  let i = app.active;
  // xqc out, a third channel in: the row of the dropped channel goes, the rest are numbered for the new set
  let spec = crate::model::chan::Spec::from_line("forsen +other").unwrap();
  app.edit_tab(i, &spec);
  let cmds: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Join(c) => Some(format!("join {c}")),
      Cmd::Part(c) => Some(format!("part {c}")),
      _ => None,
    })
    .collect();
  assert!(cmds.contains(&"join other".to_owned()) && cmds.contains(&"part xqc".to_owned()), "{cmds:?}");
  let t = &app.tabs[i];
  assert_eq!(t.view.bodies().iter().filter(|b| *b == "second").count(), 0, "xqc's line left with xqc");
  assert_eq!(t.view.bodies().iter().filter(|b| *b == "first").count(), 1);
  // down to one channel: nothing is numbered any more
  app.edit_tab(i, &crate::model::chan::Spec::from_line("forsen").unwrap());
  assert!(app.tabs[i].view.shown_msgs().all(|m| m.x.as_ref().is_none_or(|x| x.tile == 0)));
  assert!(app.leg_chips().0.is_empty());
}

// a name two tabs cannot both read: the second tab's extra clashes with the first tab's own channel
#[test]
fn a_channel_open_in_another_tab_cannot_be_added_as_an_extra() {
  let (app, _rx) = boot(&["forsen", "other"]);
  let spec = crate::model::chan::Spec::from_line("other +forsen").unwrap();
  assert_eq!(spec.check(&app.other_specs(None)), Err(crate::model::chan::Err::TwitchExists));
}
