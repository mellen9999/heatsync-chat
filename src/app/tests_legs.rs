// the whole app headless, a tab that reads several channels of one platform (`fo_one +x_q`): both joined, a tile on
// each row, the chip strip and where a line goes (the first channel until you choose more), a reply that stays in
// its channel, moderation scoped to the channel of the row, and what is saved
use super::tests_sendto::{boot as boot_three, me, type_and_send};
use super::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::Cmd;
use crate::ui::canvas::Rect;
use crate::ui::theme;

type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

// fo_one and x_q on twitch in one tab, signed in, both live
fn boot(lines: &[&str]) -> (App, Rx) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, lines.iter().map(|l| (*l).into()).collect(), false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(560, 300);
  app.on_net(NetEvent::Me(Some(me())));
  app.live_mark(Platform::Twitch, "fo_one", true);
  app.live_mark(Platform::Twitch, "x_q", true);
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
  app.leg_chips().into_iter().map(|c| (c.0, c.1)).collect()
}

#[test]
fn a_tab_with_two_twitch_channels_is_one_tab_that_joins_both() {
  let (net, mut rx) = Net::tap();
  let app = App::new(net, vec!["fo_one +x_q".into()], false);
  let t = app.tabs.iter().find(|t| t.kind == Kind::Chat).unwrap();
  assert_eq!(&*t.name, "fo_one");
  assert_eq!(t.sources.iter().map(|s| &*s.1).collect::<Vec<_>>(), ["fo_one", "x_q"]);
  assert_eq!(t.ids.iter().map(|s| &**s).collect::<Vec<_>>(), ["twitch", "twitch:x_q"]);
  let joined: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| if let Cmd::Join(c) = c { Some(c.to_string()) } else { None })
    .collect();
  assert!(joined.contains(&"fo_one".to_owned()) && joined.contains(&"x_q".to_owned()), "{joined:?}");
  assert_eq!(super::tabs::spec_of(t).full_line(), "fo_one +x_q");
}

#[test]
fn each_row_wears_the_tile_of_its_own_channel_and_reads_its_own_room() {
  let (mut app, _rx) = boot(&["fo_one +x_q"]);
  line(&mut app, "fo_one", "a1", "hello");
  line(&mut app, "x_q", "a2", "world");
  let t = &app.tabs[app.active];
  let rows: Vec<_> = t
    .view
    .shown_msgs()
    .filter_map(|m| m.x.as_deref().map(|x| (x.tile, x.src.to_string(), x.leg.to_string())))
    .collect();
  assert_eq!(
    rows,
    [(1, "fo_one".to_owned(), "".to_owned()), (2, "x_q".to_owned(), "x_q".to_owned())],
    "the first channel is the tab's own room, the second reads its own"
  );
  assert_eq!(t.tile(0), "T1");
  assert_eq!(t.tile(1), "T2");
}

#[test]
fn a_tab_with_one_channel_per_platform_stamps_nothing() {
  let (mut app, _rx) = boot(&["fo_one"]);
  line(&mut app, "fo_one", "a1", "hello");
  let t = &app.tabs[app.active];
  assert!(t.view.shown_msgs().all(|m| m.x.is_none()), "no extra allocated, no tile");
  assert!(app.leg_chips().is_empty());
}

#[test]
fn a_line_goes_to_the_first_channel_until_a_chip_is_lit() {
  let (mut app, mut rx) = boot(&["fo_one +x_q"]);
  assert_eq!(chips(&app), [("[T1]".to_owned(), true), ("[T2]".to_owned(), false)]);
  assert_eq!(app.hint(), "send to fo_one");
  type_and_send(&mut app, "one");
  assert_eq!(sent(&mut rx), [("fo_one".to_owned(), false)]);
  // alt-shift-2: x_q joins the send
  assert!(app.toggle_leg(1));
  assert_eq!(chips(&app), [("[T1]".to_owned(), true), ("[T2]".to_owned(), true)]);
  assert_eq!(app.hint(), "send to 2: fo_one, x_q");
  type_and_send(&mut app, "two");
  assert_eq!(sent(&mut rx), [("fo_one".to_owned(), false), ("x_q".to_owned(), false)]);
  // the last chip lit cannot be turned off
  assert!(app.toggle_leg(0));
  assert!(app.toggle_leg(1));
  assert_eq!(chips(&app), [("[T1]".to_owned(), false), ("[T2]".to_owned(), true)]);
  assert!(app.toggle_leg(0), "back on");
  assert!(!app.toggle_leg(5), "no sixth channel here");
}

#[test]
fn the_next_channel_steps_alone_and_wraps() {
  let (mut app, mut rx) = boot(&["fo_one +x_q"]);
  assert!(app.cycle_send());
  type_and_send(&mut app, "to x_q");
  assert_eq!(sent(&mut rx), [("x_q".to_owned(), false)]);
  assert_eq!(chips(&app), [("[T1]".to_owned(), false), ("[T2]".to_owned(), true)]);
  assert!(app.cycle_send());
  type_and_send(&mut app, "to fo_one");
  assert_eq!(sent(&mut rx), [("fo_one".to_owned(), false)]);
}

// answering a line in one channel goes there and nowhere else, whatever is lit, and says so in the hint
#[test]
fn a_reply_goes_to_the_channel_of_its_row_alone() {
  let (mut app, mut rx) = boot(&["fo_one +x_q"]);
  assert!(app.toggle_leg(1));
  line(&mut app, "fo_one", "a1", "first");
  line(&mut app, "x_q", "a2", "second");
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.reply_selected();
  assert_eq!(app.hint(), "reply to @amy in x_q");
  type_and_send(&mut app, "yes");
  assert_eq!(sent(&mut rx), [("x_q".to_owned(), true)], "both chips were lit; the answer stays in x_q");
  // the next line is no longer a reply: both chips again
  type_and_send(&mut app, "after");
  assert_eq!(sent(&mut rx), [("fo_one".to_owned(), false), ("x_q".to_owned(), false)]);
  // and a row of the first channel answers there
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.select_move(-1);
  app.reply_selected();
  type_and_send(&mut app, "no");
  assert_eq!(sent(&mut rx), [("fo_one".to_owned(), true)]);
}

// a ban from a row acts in that row's channel
#[test]
fn a_moderation_subject_is_the_channel_of_its_row() {
  let (mut app, _rx) = boot(&["fo_one +x_q"]);
  line(&mut app, "fo_one", "a1", "first");
  line(&mut app, "x_q", "a2", "second");
  let rooms: Vec<Box<str>> = app.tabs[app.active].view.shown_msgs().map(|m| app.room_of(m).unwrap()).collect();
  assert_eq!(rooms.iter().map(|r| &**r).collect::<Vec<_>>(), ["fo_one", "x_q"]);
}

// the box reads a word against the channel the line goes to
#[test]
fn the_box_reads_its_emotes_in_the_channel_the_line_goes_to() {
  let (mut app, _rx) = boot(&["fo_one +x_q"]);
  assert_eq!(app.draft_room(), "fo_one");
  assert!(app.cycle_send());
  assert_eq!(app.draft_room(), "x_q");
}

#[test]
fn the_tab_saves_both_ways_and_is_named_by_its_first_channel() {
  let _ = std::fs::remove_dir_all(store::folder());
  let (mut app, _rx) = boot(&["fo_one +x_q", "kick:k1 +kick:k2"]);
  app.save_tabs();
  let saved = store::load_tabs();
  assert_eq!(saved.iter().map(|l| &**l).collect::<Vec<_>>(), ["fo_one +x_q", "kick:k1 +kick:k2"]);
  // the file an older build reads is the plain lines
  let plain = std::fs::read_to_string(store::folder().join("tabs")).unwrap();
  assert_eq!(plain, "fo_one\nkick:k1\n");
}

#[test]
fn editing_a_tab_adds_and_drops_channels_and_numbers_the_rows_again() {
  let (mut app, mut rx) = boot(&["fo_one +x_q"]);
  line(&mut app, "fo_one", "a1", "first");
  line(&mut app, "x_q", "a2", "second");
  while rx.try_recv().is_ok() {}
  let i = app.active;
  // x_q out, a third channel in: the row of the dropped channel goes, the rest are numbered for the new set
  let spec = crate::model::chan::Spec::from_line("fo_one +other").unwrap();
  app.edit_tab(i, &spec);
  let cmds: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Join(c) => Some(format!("join {c}")),
      Cmd::Part(c) => Some(format!("part {c}")),
      _ => None,
    })
    .collect();
  assert!(cmds.contains(&"join other".to_owned()) && cmds.contains(&"part x_q".to_owned()), "{cmds:?}");
  let t = &app.tabs[i];
  assert_eq!(t.view.bodies().iter().filter(|b| *b == "second").count(), 0, "x_q's line left with x_q");
  assert_eq!(t.view.bodies().iter().filter(|b| *b == "first").count(), 1);
  // down to one channel: nothing is numbered any more
  app.edit_tab(i, &crate::model::chan::Spec::from_line("fo_one").unwrap());
  assert!(app.tabs[i].view.shown_msgs().all(|m| m.x.as_ref().is_none_or(|x| x.tile == 0)));
  assert!(app.leg_chips().is_empty());
}

// a name two tabs cannot both read: the second tab's extra clashes with the first tab's own channel
#[test]
fn a_channel_open_in_another_tab_cannot_be_added_as_an_extra() {
  let (app, _rx) = boot(&["fo_one", "other"]);
  let spec = crate::model::chan::Spec::from_line("other +fo_one").unwrap();
  assert_eq!(spec.check(&app.other_specs(None)), Err(crate::model::chan::Err::TwitchExists));
}

fn labels(app: &App) -> Vec<String> {
  app.leg_chips().into_iter().map(|c| c.0).collect()
}

fn lit(app: &App) -> Vec<bool> {
  app.leg_chips().into_iter().map(|c| c.1).collect()
}

fn press_chip(app: &mut App, i: usize) {
  press_chip_with(app, i, winit::keyboard::ModifiersState::empty());
}

// the chip clicked with ctrl, shift or cmd held: the add path
fn add_chip(app: &mut App, i: usize) {
  press_chip_with(app, i, winit::keyboard::ModifiersState::CONTROL);
}

fn press_chip_with(app: &mut App, i: usize, mods: winit::keyboard::ModifiersState) {
  app.redraw();
  let r = app.hover.legs[i];
  app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
  app.input_hover();
  app.mods = mods;
  app.click();
  app.mods = winit::keyboard::ModifiersState::empty();
  app.redraw();
}

// a tab with more than one channel always wears one chip each, in the tab's order, as the row's own tile; a tab
// with one channel wears none
#[test]
fn a_tab_with_more_than_one_channel_shows_a_chip_for_each_in_its_order() {
  let (net, _rx) = Net::tap();
  let one = App::new(net, vec!["fo_one".into()], false);
  assert!(one.leg_chips().is_empty(), "one channel: no chips");
  // one channel of each platform (the case that had none: only a one-letter tag)
  let (mut three, _rx) = boot_three();
  assert_eq!(
    (labels(&three), lit(&three)),
    (["[T]", "[K]", "[Y]"].map(String::from).to_vec(), vec![true, false, false])
  );
  three.line.insert("typed");
  three.redraw();
  assert_eq!(three.hover.legs.len(), 3, "typing does not take them away");
  // two twitch channels and a kick: numbered where a platform has two, in the tab's order
  let (net, _rx) = Net::tap();
  let mixed = App::new(net, vec!["fo_one kick:x_q +abc".into()], false);
  assert_eq!(labels(&mixed), ["[T1]", "[K]", "[T2]"]);
  assert!(labels(&mixed).iter().all(|l| l.len() <= 4), "short enough for six");
}

// a chip is struck through in the box when the line cannot go there: the account cannot send on its platform (a send
// found it unlinked, or the login lapsed), or it is a youtube channel the relay said is not on air (not live, ended).
// a feed with no answer yet, a connected one and an upcoming one are plain. the chips keep their place and size
#[test]
fn a_chip_is_struck_when_unlinked_or_youtube_is_not_live_and_plain_when_linked_and_live() {
  let (mut app, _rx) = boot_three();
  let struck = |app: &App| app.leg_chips().into_iter().map(|c| c.2).collect::<Vec<_>>();
  let key: Box<str> = app.tabs[app.active].sources.iter().find(|s| s.0 == Platform::Youtube).unwrap().1.clone();
  let said = |app: &mut App, status: &str| {
    app.on_net(NetEvent::YtStatus { key: key.clone(), status: status.into() });
    app.input_dirty = true;
    app.redraw();
  };
  app.redraw();
  let size = app.hover.legs.clone();
  assert_eq!(struck(&app), [false, false, false], "nothing said yet: nobody is struck");
  said(&mut app, "not-live");
  assert_eq!(struck(&app), [false, false, true], "youtube not on air: [Y] struck, twitch and kick never for that");
  assert_eq!(app.hover.legs, size, "the chips did not move or change size");
  said(&mut app, "connected");
  assert_eq!(struck(&app), [false, false, false], "linked and live: plain");
  said(&mut app, "ended");
  assert_eq!(struck(&app), [false, false, true], "ended: struck");
  said(&mut app, "upcoming");
  assert_eq!(struck(&app), [false, false, false], "upcoming is connected, not off air");
  app.lapsed.insert(Platform::Kick);
  app.input_dirty = true;
  app.redraw();
  assert_eq!(struck(&app), [false, true, false], "kick unlinked: [K] struck");
  assert_eq!(app.hover.legs, size, "same size struck or not");
  app.lapsed.clear();
  said(&mut app, "not-live");
  assert_eq!(struck(&app), [false, false, true], "not live again: struck again");
}

// ctrl+click on a chip does what alt-shift-N does: that channel in or out, never the last one out
#[test]
fn a_ctrl_click_on_a_chip_switches_that_channel_like_the_key() {
  let (mut app, _rx) = boot_three();
  app.redraw();
  assert_eq!(app.hover.legs.len(), 3);
  add_chip(&mut app, 1);
  assert_eq!(lit(&app), [true, true, false], "kick joins");
  add_chip(&mut app, 2);
  assert_eq!(lit(&app), [true, true, true]);
  add_chip(&mut app, 1);
  assert_eq!(lit(&app), [true, false, true], "kick leaves");
  // the key and the click land on the same state
  let by_click = app.legs();
  let (mut keyed, _rx) = boot_three();
  assert!(keyed.toggle_leg(1) && keyed.toggle_leg(2) && keyed.toggle_leg(1));
  assert_eq!(keyed.legs(), by_click);
  // the last channel on stays on, and says so
  add_chip(&mut app, 0);
  assert_eq!(lit(&app), [false, false, true]);
  add_chip(&mut app, 2);
  assert_eq!(lit(&app), [false, false, true], "never the last one off");
  assert!(app.input_h > 0 && app.hover.legs.len() == 3);
}

// a plain click on a chip sends to that channel alone: the ones that were on go off
#[test]
fn a_plain_click_on_a_chip_sends_to_that_channel_alone() {
  let (mut app, _rx) = boot_three();
  press_chip(&mut app, 1);
  assert_eq!(lit(&app), [false, true, false], "kick alone, twitch out");
  press_chip(&mut app, 2);
  assert_eq!(lit(&app), [false, false, true], "youtube alone");
  // two on, one plain click on one of them: the other leaves
  add_chip(&mut app, 0);
  assert_eq!(lit(&app), [true, false, true]);
  press_chip(&mut app, 0);
  assert_eq!(lit(&app), [true, false, false]);
  // the only one on, clicked again: nothing moves, nothing is said
  let said = app.tabs[app.active].view.len();
  press_chip(&mut app, 0);
  assert_eq!(lit(&app), [true, false, false]);
  assert_eq!(app.tabs[app.active].view.len(), said);
}

// shift (or cmd) adds like ctrl does, and the keys stay the add path: alt-shift-N adds, alt-t / ctrl-n step alone
#[test]
fn shift_adds_and_the_keys_are_unchanged() {
  let (mut app, _rx) = boot_three();
  press_chip_with(&mut app, 1, winit::keyboard::ModifiersState::SHIFT);
  assert_eq!(lit(&app), [true, true, false]);
  press_chip_with(&mut app, 2, winit::keyboard::ModifiersState::SUPER);
  assert_eq!(lit(&app), [true, true, true]);
  press_chip(&mut app, 0);
  assert_eq!(lit(&app), [true, false, false]);
  assert!(app.toggle_leg(1));
  assert_eq!(lit(&app), [true, true, false], "the key adds");
  assert!(app.cycle_send());
  assert_eq!(lit(&app).iter().filter(|b| **b).count(), 1, "the step key sends to one alone");
}

// a chip struck through (the account cannot send there, or youtube is not on air) is switched as it always was,
// plain click or not: in or out beside the rest
#[test]
fn a_struck_chip_still_switches_in_and_out_on_a_plain_click() {
  let (mut app, _rx) = boot_three();
  let key: Box<str> = app.tabs[app.active].sources.iter().find(|s| s.0 == Platform::Youtube).unwrap().1.clone();
  app.on_net(NetEvent::YtStatus { key, status: "not-live".into() });
  app.input_dirty = true;
  app.redraw();
  assert_eq!(app.leg_chips().into_iter().map(|c| c.2).collect::<Vec<_>>(), [false, false, true]);
  press_chip(&mut app, 2);
  assert_eq!(lit(&app), [true, false, true], "youtube joins twitch, nothing goes out");
  press_chip(&mut app, 2);
  assert_eq!(lit(&app), [true, false, false], "and leaves again");
}

// resting on a chip says what a click does, once, until the pointer leaves
#[test]
fn resting_on_a_chip_says_click_sends_here_only_and_ctrl_shift_adds() {
  let (mut app, _rx) = boot_three();
  app.redraw();
  let r = app.hover.legs[1];
  app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
  app.input_hover();
  app.tip_hover();
  let tip = app.tip.as_ref().expect("a card for the chip");
  assert!(tip.says(crate::i18n::t("app.sendto.hint_add")), "kick is off: ctrl/shift+click adds");
  app.pointer = (1, 1);
  app.input_hover();
  app.tip_hover();
  assert!(app.tip.is_none(), "gone with the pointer");
  let r = app.hover.legs[0];
  app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
  app.input_hover();
  app.tip_hover();
  assert!(app.tip.as_ref().unwrap().says(crate::i18n::t("app.sendto.hint_only")), "the only one on");
}

// a struck chip says why in plain words on hover: a youtube channel off air says so, a platform the account is not on says how
// to link it. a plain chip keeps its click words
#[test]
fn resting_on_a_struck_chip_says_why_it_cannot_be_sent_on() {
  let (mut app, _rx) = boot_three();
  let key: Box<str> = app.tabs[app.active].sources.iter().find(|s| s.0 == Platform::Youtube).unwrap().1.clone();
  app.on_net(NetEvent::YtStatus { key, status: "not-live".into() });
  app.lapsed.insert(Platform::Kick);
  app.input_dirty = true;
  app.redraw();
  let rest = |app: &mut App, i: usize| {
    app.pointer = (1, 1);
    app.input_hover();
    app.tip_hover();
    let r = app.hover.legs[i];
    app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
    app.input_hover();
    app.tip_hover();
  };
  rest(&mut app, 2);
  assert!(app.tip.as_ref().expect("a card for the struck [Y]").says(crate::i18n::t("app.net.yt_not_live")));
  rest(&mut app, 1);
  assert!(
    app
      .tip
      .as_ref()
      .expect("a card for the struck [K]")
      .says(&crate::i18n::f("app.input.not_linked", &[("platform", "kick")]))
  );
  rest(&mut app, 0);
  assert!(app.tip.as_ref().unwrap().says(crate::i18n::t("app.sendto.hint_only")), "a plain chip keeps its words");
}

// the pointer on a chip lights it (white behind black), and a chip flipping moves nothing: the text stays put
#[test]
fn a_chip_under_the_pointer_lights_and_flipping_one_moves_no_text() {
  let (mut app, _rx) = boot_three();
  app.line.insert("hello");
  app.redraw();
  let rects = app.hover.legs.clone();
  let white = |app: &App, r: Rect| {
    (r.y..r.y + r.h)
      .flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y)))
      .filter(|&(x, y)| app.canvas.px[(y * app.canvas.w + x) as usize] == theme::fg())
      .count()
  };
  let off = white(&app, rects[2]);
  app.pointer = (rects[2].x + 2, rects[2].y + 2);
  app.input_hover();
  app.redraw();
  assert_eq!(app.hover.leg, Some(2));
  assert!(white(&app, rects[2]) > off + 20, "the chip under the pointer is filled");
  app.pointer = (0, 0);
  app.input_hover();
  assert_eq!(app.hover.leg, None);
  // flipping chips changes where nothing is
  assert!(app.toggle_leg(1) && app.toggle_leg(2));
  app.redraw();
  assert_eq!(app.hover.legs, rects, "fixed chips: the typed text does not jump");
}

// the gray "not live right now" line of a youtube leg wears youtube's logo like a chat row, in the tab as the app
// lays it out (the tab's channel is where its icon links)
#[test]
fn the_youtube_not_live_line_wears_the_logo_in_the_app() {
  let (mut app, _rx) = boot_three();
  app.tabs[app.active].chat().tags = true;
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "not-live".into() });
  let mut res = crate::ui::res::Res::new(1.0);
  let v = app.tabs[app.active].chat();
  assert!(v.last_msg().unwrap().body.contains("not live right now"));
  assert_eq!(v.last_pictures(&mut res), 1, "the logo, not [Y]");
}

// the yellow and olive youtube notices (a hot-chat callout, went live, switched, offline) wear youtube's logo in a tab
// that has no youtube channel of its own: the notice names its channel, so the logo links there and [Y] stands nowhere
#[test]
fn a_youtube_callout_and_stream_lines_wear_the_logo_in_a_tab_with_no_youtube_channel() {
  use crate::model::stream_events::Line;
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["x_q".into(), "fo_one yt:@abc".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.active = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
  let plain = app.active;
  app.tabs[plain].chat().tags = true;
  let mut res = crate::ui::res::Res::new(1.0);
  let mut shown = |app: &mut App| {
    let v = app.tabs[plain].chat();
    let m = v.last_msg().expect("a line").clone();
    (v.last_pictures(&mut res), m.body.to_string())
  };
  app.on_moment(Platform::Youtube, "@abc", "abc chat is exploding — 24 msgs/30s (usually ~3)");
  assert_eq!(shown(&mut app).0, 1, "the hot-chat callout: the logo, not [Y]");
  app.on_stream(Line::went_live(Platform::Youtube, "@abc", "Chess"));
  assert_eq!(shown(&mut app).0, 1, "went live: the logo, not [Y]");
  app.on_stream(Line::switched(Platform::Youtube, "@abc", "Go", "Chess"));
  assert_eq!(shown(&mut app).0, 1, "switched: the logo, not [Y]");
  app.on_stream(Line::new(
    Platform::Youtube,
    "@abc",
    "",
    None,
    crate::model::stream_events::Tone::Offline,
    "went offline",
  ));
  assert_eq!(shown(&mut app).0, 1, "offline: the logo, not [Y]");
  // a twitch go-live that a youtube channel joins is one row wearing both logos, youtube's linking the channel that told it
  app.on_stream(Line::went_live(Platform::Twitch, "peanut", "Chat"));
  assert_eq!(shown(&mut app).0, 1, "the twitch row: its logo");
  app.on_stream(Line::went_live(Platform::Youtube, "@peanut", "Chat"));
  assert_eq!(shown(&mut app).0, 2, "twitch and youtube joined: both logos, no [Y]");
}
