// the whole app headless, send to several feeds: which feeds a line reaches, the tightest limit, a timed-out
// feed skipped by name, and one send's echoes folding into one row

use super::*;
use crate::model::lock::{Cause, Lock};
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::Cmd;
use crate::net::auth::Me;
use crate::net::irc::Chat;
use winit::keyboard::{Key, NamedKey};

pub(super) fn me() -> Me {
  Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: None,
    names: vec!["me_dev".into()],
    kick: Some("me_devk".into()),
    youtube: Some("me_devyt".into()),
    packs: vec![],
  }
}

// a tab on all three platforms, signed in, twitch and youtube live, sending to the first live (nothing chosen yet)
pub(super) fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one kick:x_q yt:@abc".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.on_net(NetEvent::Me(Some(me())));
  // the youtube relay is connected: that feed is live and takes lines
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "connected".into() });
  // twitch is live too, and the first live feed in order takes an untouched tab's line (kick is not live)
  app.live_mark(Platform::Twitch, "fo_one", true);
  app.redraw();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

// the same tab with all three feeds chosen, as a person who switched them on has it
pub(super) fn boot_all() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (mut app, mut rx) = boot();
  assert!(app.toggle_send(Platform::Kick) && app.toggle_send(Platform::Youtube));
  while rx.try_recv().is_ok() {}
  (app, rx)
}

// the chips of the box a send reaches, as drawn: `[T][K]`
fn lit(app: &App) -> String {
  app.leg_chips().into_iter().filter(|c| c.1).map(|c| c.0).collect()
}

// what a send put on the wire: (platform, channel, text, has a reply)
fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(Platform, String, String, bool)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Send { platform, chan, text, reply, .. } => Some((platform, chan.to_string(), text, reply.is_some())),
      _ => None,
    })
    .collect()
}

pub(super) fn type_and_send(app: &mut App, text: &str) {
  app.line.set_text(text.into());
  app.send();
}

pub(super) fn own(p: Platform, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, body);
  m.kind = MsgKind::Chat;
  m.login = "me_dev".into();
  m.nick = "me_dev".into();
  m
}

fn rows(app: &App, body: &str) -> usize {
  app.tabs[app.active].view.bodies().iter().filter(|b| *b == body).count()
}

// multisends are off until you switch them on: an untouched tab sends to its first feed
#[test]
fn a_line_goes_to_one_feed_until_you_choose_more() {
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "hello");
  assert_eq!(sent(&mut rx), [(Platform::Twitch, "fo_one".to_owned(), "hello".to_owned(), false)]);
  assert_eq!(lit(&app), "[T]");
}

#[test]
fn a_line_goes_to_every_feed_you_chose() {
  let (mut app, mut rx) = boot_all();
  type_and_send(&mut app, "hello");
  let got = sent(&mut rx);
  let want = [(Platform::Twitch, "fo_one"), (Platform::Kick, "x_q"), (Platform::Youtube, "@abc")];
  assert_eq!(got.len(), 3, "{got:?}");
  for ((p, c, t, _), (wp, wc)) in got.iter().zip(want) {
    assert_eq!((*p, c.as_str(), t.as_str()), (wp, wc, "hello"));
  }
  assert_eq!(app.line.text, "", "the box empties once");
}

// the network part crashed: the line stays in the box and the user is told, nothing is "sent" into the void
#[test]
fn a_line_stays_in_the_box_when_the_network_is_gone() {
  let (mut app, rx) = boot();
  drop(rx);
  type_and_send(&mut app, "hello");
  assert_eq!(app.line.text, "hello", "not lost");
  let said = app.tabs[app.active].view.bodies();
  assert!(said.iter().any(|b| b.contains("not sent") && b.contains("restart heatsync-chat")), "{said:?}");
}

#[test]
fn ctrl_n_steps_each_alone_and_the_chip_keys_pick_a_pair() {
  let (mut app, mut rx) = boot();
  let who = |rx: &mut _| sent(rx).into_iter().map(|s| s.0).collect::<Vec<_>>();
  type_and_send(&mut app, "a");
  assert_eq!(who(&mut rx), [Platform::Twitch], "an untouched tab sends to its first");
  app.cycle_send();
  type_and_send(&mut app, "b");
  assert_eq!(who(&mut rx), [Platform::Kick]);
  app.cycle_send();
  app.cycle_send();
  type_and_send(&mut app, "c");
  assert_eq!(who(&mut rx), [Platform::Twitch], "back to the first: stepping never picks all");
  // kick on beside twitch, youtube too: all three
  assert!(app.toggle_send(Platform::Kick) && app.toggle_send(Platform::Youtube));
  type_and_send(&mut app, "all");
  assert_eq!(who(&mut rx).len(), 3);
  // kick off: twitch + youtube; the box speaks as twitch
  assert!(app.toggle_send(Platform::Kick));
  type_and_send(&mut app, "d");
  assert_eq!(who(&mut rx), [Platform::Twitch, Platform::Youtube]);
  assert_eq!(app.target().map(|t| t.0), Some(Platform::Twitch));
  // the last two can't both go
  assert!(app.toggle_send(Platform::Twitch));
  assert!(app.toggle_send(Platform::Youtube));
  type_and_send(&mut app, "e");
  assert_eq!(who(&mut rx), [Platform::Youtube], "the last feed stays on");
  // a platform the tab doesn't have is not ours to handle
  let (net, _rx) = Net::tap();
  let mut solo = App::new(net, vec!["fo_one".into()], false);
  assert!(!solo.toggle_send(Platform::Kick));
}

#[test]
fn the_box_tag_and_limit_follow_the_feeds() {
  let (mut app, _rx) = boot_all();
  let tag = lit;
  assert_eq!(tag(&app), "[T][K][Y]");
  let legs = |app: &App| app.legs().into_iter().map(|l| l.0).collect::<Vec<_>>();
  assert_eq!(crate::model::sendto::limit(&legs(&app)), 200, "youtube is the tightest");
  app.toggle_send(Platform::Youtube);
  assert_eq!(tag(&app), "[T][K]");
  assert_eq!(crate::model::sendto::limit(&legs(&app)), 500);
  // stepping from a pair goes to the next leg alone
  app.cycle_send();
  assert_eq!(tag(&app), "[K]");
  // the box goes red past the tightest limit among the feeds
  app.toggle_send(Platform::Twitch);
  app.toggle_send(Platform::Youtube);
  assert_eq!(tag(&app), "[T][K][Y]");
  app.line.set_text("x".repeat(201));
  app.redraw();
  assert!(app.text_inked(crate::ui::theme::red()) > 0, "201 characters is over for youtube");
}

#[test]
fn a_timed_out_feed_is_skipped_by_name_and_the_others_still_get_it() {
  let (mut app, mut rx) = boot_all();
  let n = now_ms();
  app.locks.put(Platform::Kick, "x_q", Lock { cause: Cause::Timeout(60), until: Some(n + 60_000) }, n);
  type_and_send(&mut app, "hi");
  let got = sent(&mut rx);
  assert_eq!(got.iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Twitch, Platform::Youtube]);
  let said = app.tabs[app.active].view.bodies();
  assert!(said.iter().any(|b| b.starts_with("skipped kick: you are timed out")), "{said:?}");
  // every feed out: nothing goes and the words stay
  app.locks.put(Platform::Twitch, "fo_one", Lock { cause: Cause::Timeout(60), until: Some(n + 60_000) }, n);
  app.locks.put(Platform::Youtube, "@abc", Lock { cause: Cause::Timeout(60), until: Some(n + 60_000) }, n);
  type_and_send(&mut app, "again");
  assert!(sent(&mut rx).is_empty());
  assert_eq!(app.line.text, "again");
}

#[test]
fn the_echoes_of_one_send_show_once() {
  let (mut app, mut rx) = boot_all();
  type_and_send(&mut app, "gg wp");
  let _ = sent(&mut rx);
  // twitch comes back first, then kick and youtube through the relay
  app.on_chat("fo_one", Chat::Msg(own(Platform::Twitch, "gg wp")));
  app.on_net(NetEvent::Relay {
    platform: Platform::Kick,
    key: "x_q".into(),
    msgs: vec![own(Platform::Kick, "gg wp")],
    history: false,
  });
  app.on_net(NetEvent::Relay {
    platform: Platform::Youtube,
    key: "@abc".into(),
    msgs: vec![own(Platform::Youtube, "gg wp")],
    history: false,
  });
  assert_eq!(rows(&app, "gg wp"), 1);
  // someone else saying the same words is not your echo
  let mut other = own(Platform::Kick, "gg wp");
  other.login = "bob".into();
  other.nick = "bob".into();
  app.on_net(NetEvent::Relay { platform: Platform::Kick, key: "x_q".into(), msgs: vec![other], history: false });
  assert_eq!(rows(&app, "gg wp"), 2);
  // a partial return (youtube never answers) is still one row, whichever feed is first
  type_and_send(&mut app, "second");
  app.on_net(NetEvent::Relay {
    platform: Platform::Kick,
    key: "x_q".into(),
    msgs: vec![own(Platform::Kick, "second")],
    history: false,
  });
  app.on_chat("fo_one", Chat::Msg(own(Platform::Twitch, "second")));
  assert_eq!(rows(&app, "second"), 1);
  // a send to one feed is never folded: its echo shows
  app.cycle_send();
  type_and_send(&mut app, "solo");
  app.on_chat("fo_one", Chat::Msg(own(Platform::Twitch, "solo")));
  assert_eq!(rows(&app, "solo"), 1);
}

// a kick line from bob, selected and answered
fn reply_to_bob_on_kick(app: &mut App) {
  let mut m = own(Platform::Kick, "hey");
  m.login = "bob".into();
  m.nick = "bob".into();
  m.id = "kid".into();
  app.on_net(NetEvent::Relay { platform: Platform::Kick, key: "x_q".into(), msgs: vec![m], history: false });
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.reply_selected();
}

// a reply on a tab nothing was chosen on goes where the line it answers came from, instead of the default
#[test]
fn a_reply_to_a_kick_row_on_an_untouched_tab_sends_kick_only() {
  let (mut app, mut rx) = boot();
  reply_to_bob_on_kick(&mut app);
  assert_eq!(lit(&app), "[K]", "the box says so before you send");
  type_and_send(&mut app, "yes");
  assert_eq!(sent(&mut rx), [(Platform::Kick, "x_q".to_owned(), "yes".to_owned(), true)]);
  // the next line is no longer a reply: back to the default
  type_and_send(&mut app, "after");
  assert_eq!(sent(&mut rx).iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Twitch]);
}

// a reply on a chosen set adds the answered line's platform to it
#[test]
fn a_reply_adds_its_platform_to_a_chosen_set() {
  let (mut app, mut rx) = boot();
  assert!(app.toggle_send(Platform::Youtube));
  while rx.try_recv().is_ok() {}
  reply_to_bob_on_kick(&mut app);
  type_and_send(&mut app, "yes");
  assert_eq!(
    sent(&mut rx).iter().map(|s| s.0).collect::<Vec<_>>(),
    [Platform::Twitch, Platform::Kick, Platform::Youtube]
  );
}

// a reply threads on its own platform; youtube gets the @name; the rest send plain
#[test]
fn a_reply_reaches_each_feed_in_its_own_way() {
  let (mut app, mut rx) = boot_all();
  reply_to_bob_on_kick(&mut app);
  type_and_send(&mut app, "yes");
  let got = sent(&mut rx);
  assert_eq!(got.len(), 3);
  assert_eq!((got[0].2.as_str(), got[0].3), ("yes", false), "twitch can't thread a kick line");
  assert_eq!((got[1].2.as_str(), got[1].3), ("yes", true), "kick threads it");
  assert_eq!((got[2].2.as_str(), got[2].3), ("@bob yes", false), "youtube opens with the @name");
}

// the account with no kick link: a reply to a kick row can't go there, and is not lost on it
fn without_kick(app: &mut App) {
  app.on_net(NetEvent::Me(Some(Me { kick: None, ..me() })));
}

const NOT_LINKED: &str = "sent on twitch · kick isn't linked";

// answering a kick row with no kick link: the line goes to the feed that can, as a plain line with the @name, and
// a row says where it went and why
#[test]
fn a_reply_to_a_kick_row_with_no_kick_link_goes_to_twitch_with_the_name() {
  let (mut app, mut rx) = boot();
  without_kick(&mut app);
  reply_to_bob_on_kick(&mut app);
  assert_eq!(lit(&app), "[T]", "the box says so before you send");
  type_and_send(&mut app, "yes");
  assert_eq!(sent(&mut rx), [(Platform::Twitch, "fo_one".to_owned(), "@bob yes".to_owned(), false)]);
  assert_eq!(rows(&app, NOT_LINKED), 1);
  assert!(app.reply.is_none());
  // the next line is no longer a reply: plain, and nothing more said
  type_and_send(&mut app, "after");
  assert_eq!(sent(&mut rx), [(Platform::Twitch, "fo_one".to_owned(), "after".to_owned(), false)]);
  assert_eq!(rows(&app, NOT_LINKED), 1);
}

// a /me reply keeps its action: the name goes inside it
#[test]
fn a_me_reply_with_no_kick_link_takes_the_name_inside_the_action() {
  let (mut app, mut rx) = boot();
  without_kick(&mut app);
  reply_to_bob_on_kick(&mut app);
  type_and_send(&mut app, "/me waves");
  assert_eq!(sent(&mut rx), [(Platform::Twitch, "fo_one".to_owned(), "/me @bob waves".to_owned(), false)]);
}

// a chosen set is the set: the answered kick is not added, and a feed turned off gets nothing
#[test]
fn a_reply_with_no_kick_link_keeps_a_chosen_set_and_never_reaches_a_feed_turned_off() {
  let (mut app, mut rx) = boot();
  assert!(app.toggle_send(Platform::Youtube));
  without_kick(&mut app);
  while rx.try_recv().is_ok() {}
  reply_to_bob_on_kick(&mut app);
  type_and_send(&mut app, "yes");
  let got = sent(&mut rx);
  assert_eq!(got.iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Twitch, Platform::Youtube]);
  assert!(got.iter().all(|s| s.2 == "@bob yes" && !s.3), "both carry the name and no reply: {got:?}");
}

// signed in on kick, a reply is what it was: kick threads it, no name, nothing said
#[test]
fn a_reply_to_a_kick_row_with_a_kick_link_is_untouched() {
  let (mut app, mut rx) = boot();
  reply_to_bob_on_kick(&mut app);
  type_and_send(&mut app, "yes");
  assert_eq!(sent(&mut rx), [(Platform::Kick, "x_q".to_owned(), "yes".to_owned(), true)]);
  assert_eq!(rows(&app, NOT_LINKED), 0);
}

// no feed of the tab can take the line: the reply stays a reply to kick and the send says how to link
#[test]
fn a_reply_that_no_feed_can_carry_stays_and_fails_loud() {
  let (mut app, mut rx) = boot();
  app.on_net(NetEvent::Me(Some(Me { platform: "heatsync".into(), twitch: None, kick: None, youtube: None, ..me() })));
  reply_to_bob_on_kick(&mut app);
  type_and_send(&mut app, "yes");
  assert_eq!(sent(&mut rx), [(Platform::Kick, "x_q".to_owned(), "yes".to_owned(), true)]);
  assert_eq!(rows(&app, NOT_LINKED), 0);
}

// the choice rides in the tab's entry in the ext's shape: ctrl-n goes up to the account, and a choice made on
// another client lays onto the tab even when the list of tabs is the same:
//   cargo test -j2 --release headless_send_targets_sync
#[test]
fn headless_send_targets_sync() {
  use crate::model::tabsync::frame;
  use crate::net::hs_ws::Cmd as HsCmd;
  use serde_json::json;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one kick:x_q".into()], false);
  app.me = Some(me());
  app.hs_authed = true;
  let push = |app: &mut App, v: serde_json::Value| app.on_net(NetEvent::TabSync(frame(&v).unwrap()));
  push(
    &mut app,
    json!({"type": "multichat:config", "rev": 1, "channels": [
      {"id": "fo_one", "twitch": "fo_one", "kick": "x_q", "sendTargets": {"kick": false}, "preview": true},
    ]}),
  );
  assert_eq!(app.legs().into_iter().map(|l| l.0).collect::<Vec<_>>(), [Platform::Twitch], "the account's choice");
  while asked.try_recv().is_ok() {}
  // ctrl-n: twitch alone -> kick alone, written back with the other fields kept
  app.cycle_send();
  let up: Vec<_> = std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Hs(HsCmd::TabSync(list)) => Some(list),
      _ => None,
    })
    .collect();
  assert_eq!(up.len(), 1, "one list goes up");
  assert_eq!(up[0][0]["sendTargets"], json!({"twitch": false, "kick": true}));
  assert_eq!(up[0][0]["preview"], json!(true));
  // another client turns twitch off: same tabs, new choice
  push(
    &mut app,
    json!({"type": "multichat:config", "rev": 2, "channels": [
      {"id": "fo_one", "twitch": "fo_one", "kick": "x_q", "sendTargets": {"twitch": false, "kick": true}},
    ]}),
  );
  assert_eq!(app.legs().into_iter().map(|l| l.0).collect::<Vec<_>>(), [Platform::Kick]);
  assert_eq!(app.target().map(|t| t.0), Some(Platform::Kick));
}

#[test]
fn a_youtube_feed_that_isnt_live_is_left_out_of_a_merged_send_quietly() {
  let (mut app, mut rx) = boot_all();
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "not-live".into() });
  let before = app.tabs[app.active].view.bodies().len();
  type_and_send(&mut app, "hi");
  let got = sent(&mut rx);
  assert_eq!(got.iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Twitch, Platform::Kick]);
  let after = app.tabs[app.active].view.bodies();
  assert!(!after[before..].iter().any(|b| b.contains("youtube")), "no notice: {after:?}");
  // sent to youtube alone it still goes, so its refusal can say why
  app.cycle_send();
  app.cycle_send();
  type_and_send(&mut app, "yo");
  assert_eq!(sent(&mut rx).iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Youtube]);
}

// the row a youtube leg that is not live leaves in its tab: the words and the key, as a plain system line (drawn dim
// gray with no fill: ui/chat_view/tests.rs), and said once per change by the socket (net/hs_ws/tests.rs)
#[test]
fn a_youtube_leg_that_is_not_live_says_so_once_in_its_tab_as_a_system_line() {
  let (mut app, _rx) = boot_all();
  let before = app.tabs[app.active].view.bodies().len();
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "not-live".into() });
  let after = app.tabs[app.active].view.bodies();
  assert_eq!(after.len(), before + 1, "one row");
  assert_eq!(after.last().unwrap(), "youtube: not live right now (@abc)");
  let last = app.tabs[app.active].view.last_msg().expect("the row");
  assert_eq!((last.kind, last.color, last.platform), (MsgKind::System, 0, Platform::Youtube), "no colour of its own");
}

// what was told to heatsync as `chat:origin_tag`: (room, text, send id)
fn origins(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(String, String, String)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Hs(crate::net::hs_ws::Cmd::Origin(c, t, id, _)) => Some((c.to_string(), t.to_string(), id.to_string())),
      _ => None,
    })
    .collect()
}

// the site tells heatsync once per send, not once per feed; the twitch room is the one named, else kick, else youtube
#[test]
fn a_send_is_told_to_heatsync_once_whatever_the_feeds() {
  let (mut app, mut rx) = boot_all();
  type_and_send(&mut app, "hello");
  let got = origins(&mut rx);
  assert_eq!(got.len(), 1, "{got:?}");
  assert_eq!((got[0].0.as_str(), got[0].1.as_str()), ("fo_one", "hello"));
  assert!(got[0].2.starts_with("hsc-"));
  type_and_send(&mut app, "/me waves");
  assert_eq!(origins(&mut rx)[0].1, "waves", "the platforms echo a /me line bare");
  // one feed at a time: the step from twitch goes to kick, then youtube, then round to twitch
  for room in ["x_q", "@abc", "fo_one"] {
    app.cycle_send();
    type_and_send(&mut app, "solo");
    let got = origins(&mut rx);
    assert_eq!(got.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(), [room]);
  }
}

// a kick emote named in a merged tab: kick gets its token (or kick shows everyone the word), twitch and
// youtube the word. a line draws its own room's emotes (the emote law): the tab's kick lines draw it, a
// twitch line is the word everyone on twitch sees; and it goes with the tab's kick leg
#[test]
fn a_kick_emote_is_a_token_on_kick_a_word_elsewhere_and_drawn_on_kick_lines_only() {
  let (mut app, mut rx) = boot_all();
  let set = crate::emotes::providers::kick(&serde_json::json!([
    {"name": "Global", "emotes": [{"id": 37245, "name": "peepoDJ", "subscribers_only": false}]}
  ]));
  app.on_net(NetEvent::KickEmotes("x_q".into(), set));
  type_and_send(&mut app, "peepoDJ turn it up");
  let got = sent(&mut rx);
  let text = |p| got.iter().find(|g| g.0 == p).map(|g| g.2.as_str());
  assert_eq!(text(Platform::Kick), Some("[emote:37245:peepoDJ] turn it up"));
  assert_eq!(text(Platform::Twitch), Some("peepoDJ turn it up"));
  assert_eq!(text(Platform::Youtube), Some("peepoDJ turn it up"));
  let drawn = |app: &mut App, p: Platform| {
    let line = own(p, "peepoDJ");
    crate::emotes::resolve::find_word(&mut app.res.sources(), "fo_one", &line, 0, 7, "peepoDJ").map(|f| f.0.to_string())
  };
  assert_eq!(drawn(&mut app, Platform::Kick).as_deref(), Some("https://files.kick.com/emotes/37245/fullsize"));
  assert_eq!(drawn(&mut app, Platform::Twitch), None, "twitch shows the word, so the twitch line is the word");
  let spec = crate::model::chan::Spec::parse("fo_one", "", "@abc").unwrap();
  app.edit_tab(app.active, &spec);
  assert_eq!(drawn(&mut app, Platform::Kick), None, "the kick leg is gone, and its emotes with it");
}

// one line is one send: every leg and the origin tag carry the same id, so heatsync ties the kick leg (which
// carries it to the server) to the twitch one, and the site folds them into one row
#[test]
fn every_leg_of_a_line_carries_its_one_send_id() {
  let (mut app, mut rx) = boot_all();
  type_and_send(&mut app, "hello");
  let cmds: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
  let legs: Vec<Option<Box<str>>> = cmds
    .iter()
    .filter_map(|c| match c {
      Cmd::Send { send, .. } => Some(send.clone()),
      _ => None,
    })
    .collect();
  let tag = cmds.iter().find_map(|c| match c {
    Cmd::Hs(crate::net::hs_ws::Cmd::Origin(_, _, id, _)) => Some(id.clone()),
    _ => None,
  });
  assert_eq!(legs.len(), 3, "{legs:?}");
  let id = tag.expect("the origin tag went out");
  assert!(id.starts_with("hsc-"), "{id}");
  assert!(legs.iter().all(|l| l.as_deref() == Some(&*id)), "{legs:?} vs {id}");
  // the next line is another send
  type_and_send(&mut app, "again");
  let next = std::iter::from_fn(|| rx.try_recv().ok()).find_map(|c| match c {
    Cmd::Send { send, .. } => send,
    _ => None,
  });
  assert!(next.is_some());
}

// an Enter that picks an IME candidate is not a send: the line waits for the next one
#[test]
fn enter_while_an_ime_composes_does_not_send() {
  let (mut app, mut rx) = boot();
  app.line.set_text("hello".into());
  app.ime.set("にほ", Some((0, 6)));
  app.key_insert(Key::Named(NamedKey::Enter), None);
  assert!(sent(&mut rx).is_empty());
  assert_eq!(app.line.text, "hello");
  app.ime.clear();
  app.key_insert(Key::Named(NamedKey::Enter), None);
  assert_eq!(sent(&mut rx).len(), 1);
}

// the id the last send left with
fn last_send(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Box<str> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Send { send, .. } => send,
      _ => None,
    })
    .last()
    .unwrap()
}

// a feed that says it never took a line gives the words back, only into an empty box on that feed's tab
#[test]
fn a_refused_line_comes_back_into_an_empty_box_and_never_over_newer_text() {
  let (mut app, mut rx) = boot();
  app.cycle_send();
  type_and_send(&mut app, "first words");
  assert!(app.line.text.is_empty());
  let id = last_send(&mut rx);
  app.on_net(NetEvent::Unsent("someone-else".into()));
  assert!(app.line.text.is_empty(), "another send's refusal is not ours");
  app.on_net(NetEvent::Unsent(id.clone()));
  assert_eq!(app.line.text, "first words");
  assert_eq!(app.line.cursor, "first words".len());
  // the line is spent: a second word of the same refusal gives nothing
  app.line.set_text(String::new());
  app.on_net(NetEvent::Unsent(id));
  assert!(app.line.text.is_empty());
  // newer typing wins
  type_and_send(&mut app, "second");
  let id = last_send(&mut rx);
  app.line.set_text("already typing".into());
  app.on_net(NetEvent::Unsent(id));
  assert_eq!(app.line.text, "already typing");
  // a merged send went to other feeds too: nothing to take back
  assert!(app.toggle_send(Platform::Kick) && app.toggle_send(Platform::Youtube));
  type_and_send(&mut app, "everywhere");
  let id = last_send(&mut rx);
  app.on_net(NetEvent::Unsent(id));
  assert!(app.line.text.is_empty());
}

// kick says its link is missing: a known state, said once, then the feed sits out merged sends quietly
#[test]
fn an_unlinked_feed_is_said_once_then_skipped_and_logging_in_brings_it_back() {
  let (mut app, mut rx) = boot_all();
  let why = "link kick on heatsync.org first";
  let line = format!("not sent to kick: {why}");
  let kicked =
    |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| sent(rx).iter().filter(|(p, ..)| *p == Platform::Kick).count();
  let tag = lit;
  assert_eq!(tag(&app), "[T][K][Y]");
  for n in 1..=3 {
    type_and_send(&mut app, &format!("line {n}"));
    let went = kicked(&mut rx);
    assert_eq!(went, usize::from(n == 1), "kick is asked on the first send only (send {n})");
    app.on_net(NetEvent::NeedsLink(Platform::Kick, "x_q".into(), why.into()));
  }
  assert_eq!(rows(&app, &line), 1, "said once");
  assert_eq!(tag(&app), "[T][Y]", "the box stops naming kick");
  // logging in again (the account event) brings the leg back with no reload
  app.on_net(NetEvent::Me(Some(me())));
  assert_eq!(tag(&app), "[T][K][Y]");
  type_and_send(&mut app, "back");
  assert_eq!(kicked(&mut rx), 1);
  // a kick-only tab has nothing else to carry the line: it still says why, every time
  app.cycle_send();
  for _ in 0..2 {
    app.on_net(NetEvent::NeedsLink(Platform::Kick, "x_q".into(), why.into()));
  }
  assert!(app.legs().iter().any(|(p, _)| *p == Platform::Kick));
}

// every Cmd::Filed the app asked for: (room, message id, send id)
fn filed(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(String, String, String)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Filed(ch, id, send) => Some((ch.to_string(), id.to_string(), send.to_string())),
      _ => None,
    })
    .collect()
}

fn twitch_echo(id: &str, who: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), Platform::Twitch, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MsgKind::Chat, id.into(), who.into(), who.into(), body.into());
  m
}

// the server's witness of the tag missed every send from this app (one [T] row beside the kick leg's [H] on
// the extension): the app files its own twitch echo under the send's id itself, once, as the site and extension do
#[test]
fn your_twitch_echo_is_filed_under_its_send_id_once_and_only_yours() {
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "dankhug");
  let tag = std::iter::from_fn(|| rx.try_recv().ok())
    .find_map(|c| match c {
      Cmd::Hs(crate::net::hs_ws::Cmd::Origin(_, _, id, _)) => Some(id.to_string()),
      _ => None,
    })
    .expect("the send is told to heatsync");
  // somebody else saying the same words, and a line that is not a send of this app, are not filed
  app.on_chat("fo_one", Chat::Msg(twitch_echo("t0", "amy", "dankhug")));
  app.on_chat("fo_one", Chat::Msg(twitch_echo("t9", "me_dev", "something else")));
  assert!(filed(&mut rx).is_empty());
  app.on_chat("fo_one", Chat::Msg(twitch_echo("t1", "me_dev", "dankhug")));
  assert_eq!(filed(&mut rx), [("fo_one".to_owned(), "t1".to_owned(), tag)]);
  // the same line handed over again is not filed twice
  app.on_chat("fo_one", Chat::Msg(twitch_echo("t1", "me_dev", "dankhug")));
  assert!(filed(&mut rx).is_empty());
}

// a line another device told us of (no send id of its own here) has nothing to file
#[test]
fn a_line_another_device_sent_is_not_filed_by_this_app() {
  let (mut app, mut rx) = boot();
  app.on_net(NetEvent::HsOrigin { platform: Platform::Twitch, key: "fo_one".into(), ids: vec![] });
  app.origins.note(now_ms(), "from the phone".into());
  app.on_chat("fo_one", Chat::Msg(twitch_echo("t1", "me_dev", "from the phone")));
  assert!(filed(&mut rx).is_empty());
}

// the tag leaves before either feed's line: heatsync tells your other devices, and registers the line for its
// own witness, before any echo can come back (the ext once drew [T] and [K] rows and folded them a second later)
#[test]
fn the_tag_leaves_before_the_lines() {
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "dankhug");
  let order: Vec<&str> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Hs(crate::net::hs_ws::Cmd::Origin(..)) => Some("tag"),
      Cmd::Send { .. } => Some("line"),
      _ => None,
    })
    .collect();
  assert_eq!(order.first(), Some(&"tag"), "{order:?}");
  assert_eq!(order.iter().filter(|o| **o == "tag").count(), 1);
}

// an untouched tab sends to the first live feed it can send on (the site's rule): a kick stream opened beside its
// offline twitch namesake talks to kick, and the box's tag says so. live never overrides a choice
#[test]
fn an_untouched_tab_follows_the_live_feed_and_a_choice_ignores_it() {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one kick:x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.on_net(NetEvent::Me(Some(me())));
  let tag = lit;
  let who = |rx: &mut _| sent(rx).into_iter().map(|s| s.0).collect::<Vec<_>>();
  while rx.try_recv().is_ok() {}
  assert_eq!(tag(&app), "[T]", "nothing live: the first");
  app.live_mark(Platform::Kick, "x_q", true);
  assert_eq!(tag(&app), "[K]", "only kick is live");
  type_and_send(&mut app, "a");
  assert_eq!(who(&mut rx), [Platform::Kick]);
  app.live_mark(Platform::Twitch, "fo_one", true);
  assert_eq!(tag(&app), "[T]", "both live: the order");
  type_and_send(&mut app, "b");
  assert_eq!(who(&mut rx), [Platform::Twitch]);
  // twitch offline, kick live: switching twitch on keeps the live kick the tab was sending to
  app.live_mark(Platform::Twitch, "fo_one", false);
  assert!(app.toggle_send(Platform::Twitch));
  assert_eq!(tag(&app), "[T][K]");
  // then kick off: twitch is chosen, and a live kick does not change that
  assert!(app.toggle_send(Platform::Kick));
  assert_eq!(tag(&app), "[T]");
  while rx.try_recv().is_ok() {}
  type_and_send(&mut app, "c");
  assert_eq!(who(&mut rx), [Platform::Twitch], "kick is live, twitch was chosen");
}

// /watch and space w play a stream that is on: the send focus when it is, else the first live feed in the tab's
// order, else the focus as before. a youtube waiting room (chat open, broadcast not started) is none of those
//   cargo test -j2 --release headless_watch_plays_a_live_leg
#[test]
fn headless_watch_plays_a_live_leg() {
  use crate::model::video;
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one kick:x_q yt:@abc".into()], false);
  app.on_net(NetEvent::Me(Some(me())));
  let played = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::Play(u) = c { Some(u) } else { None })
      .collect::<Vec<_>>()
  };
  let url = |p, k: &str| -> Box<str> { video::stream(p, k).unwrap().into() };
  while rx.try_recv().is_ok() {}
  // a waiting room: chat connected, no live dot, and nothing in the tab is on
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "upcoming".into() });
  assert!(!app.live.has(Platform::Youtube, "@abc"), "upcoming is not live");
  app.watch_here();
  assert_eq!(played(&mut rx), [url(Platform::Twitch, "fo_one")], "nothing live: the focus, as before");
  // the show starts
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "connected".into() });
  assert!(app.live.has(Platform::Youtube, "@abc"));
  // kick is live; youtube was picked to send to and is the box's focus, but it is not on: kick plays
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "not-live".into() });
  app.live_mark(Platform::Kick, "x_q", true);
  assert!(app.toggle_send(Platform::Youtube));
  let i = app.active;
  app.tabs[i].target = 2;
  assert_eq!(app.tabs[i].focus(&app.live), 2, "the box still speaks as youtube");
  app.watch_here();
  assert_eq!(played(&mut rx), [url(Platform::Kick, "x_q")], "the live feed, not the focus that is off");
  // the focus is live: it plays, even with an earlier feed live too
  app.live_mark(Platform::Twitch, "fo_one", true);
  app.live_mark(Platform::Youtube, "@abc", true);
  app.watch_here();
  assert_eq!(played(&mut rx), [url(Platform::Youtube, "@abc")], "the focus, while it is on");
}

// a youtube waiting room's `upcoming` keeps the leg connected without lighting it: no dot, the channel's emotes
// asked for as on `connected`, and the status line said once
#[test]
fn headless_upcoming_connects_without_the_dot() {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["yt:@abc".into()], false);
  while rx.try_recv().is_ok() {}
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "upcoming".into() });
  assert!(!app.live.has(Platform::Youtube, "@abc"));
  let asked: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
  assert!(
    asked.iter().any(|c| matches!(c, Cmd::LegEmotes((Platform::Youtube, k), true) if &**k == "@abc")),
    "emotes asked"
  );
  let said = |app: &App| app.tabs[app.active].view.len();
  let before = said(&app);
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "connected".into() });
  assert!(app.live.has(Platform::Youtube, "@abc"), "connected lights it");
  assert_eq!(said(&app), before, "connected says nothing");
}

// what one send of a clicked emote put out: its sends' texts, the emote changes, the vouched names, the
// names the origin tag carried, and the picks the echo of your own row would wear
struct Shipped {
  texts: Vec<String>,
  emotes: usize,
  vouched: Vec<String>,
  origin: Vec<String>,
  own: usize,
}

fn click_and_send(app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>, word: &str, url: &str) -> Shipped {
  let rec = app.pick_of(word, url);
  app.insert_pick(word, rec);
  app.send();
  let cmds: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
  let names = |v: &[crate::net::hs_ws::Vouch]| v.iter().map(|v| v.name.to_string()).collect::<Vec<_>>();
  Shipped {
    texts: cmds.iter().filter_map(|c| if let Cmd::Send { text, .. } = c { Some(text.clone()) } else { None }).collect(),
    emotes: cmds.iter().filter(|c| matches!(c, Cmd::Emote(_))).count(),
    vouched: cmds
      .iter()
      .filter_map(|c| if let Cmd::Hs(crate::net::hs_ws::Cmd::Used(_, _, v)) = c { Some(names(v)) } else { None })
      .flatten()
      .collect(),
    origin: cmds
      .iter()
      .filter_map(|c| if let Cmd::Hs(crate::net::hs_ws::Cmd::Origin(_, _, _, v)) = c { Some(names(v)) } else { None })
      .flatten()
      .collect(),
    own: app.origins.picks_of(now_ms(), word, false).len(),
  }
}

// a platform's emote you cannot use is never a pick (emote law, send rule 2): the platform sends the word as
// text, so nothing is vouched, nothing joins your inventory, and your own row draws the word
#[test]
fn a_platform_emote_you_cannot_use_is_sent_as_its_word_and_saved_nowhere() {
  for (word, url) in [
    ("KappaRare", "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0"),
    ("KickOnly", "https://files.kick.com/emotes/4242/fullsize"),
    ("ytSmile", "https://yt3.ggpht.com/abc=w24-h24-c-k-nd"),
  ] {
    let (mut app, mut rx) = boot_all();
    let s = click_and_send(&mut app, &mut rx, word, url);
    assert_eq!(s.texts, [word, word, word], "{word}: the bare word on every leg");
    assert_eq!((s.emotes, s.vouched.len(), s.origin.len(), s.own), (0, 0, 0, 0), "{word}: no add, vouch or own pick");
  }
}

// the same emote you CAN use is the platform's own: sent as its word, drawn by the platform, vouched and saved nowhere
#[test]
fn a_twitch_emote_you_can_use_is_still_the_platforms_own() {
  let sub = "https://static-cdn.jtvnw.net/emoticons/v2/999/default/dark/2.0";
  let (mut app, mut rx) = boot();
  let e = crate::emotes::Emote { url: sub.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set_subs([("zqSub".into(), e)].into());
  let s = click_and_send(&mut app, &mut rx, "zqSub", sub);
  assert_eq!(s.texts, ["zqSub"]);
  assert_eq!((s.emotes, s.vouched.len(), s.own), (0, 0, 0));
  assert_eq!(app.box_url("zqSub").as_deref(), Some(sub), "the box draws it natively");
}

// a third-party or heatsync emote clicked in a chat line still goes to the room and joins your inventory
#[test]
fn a_third_party_emote_you_click_is_still_vouched_and_saved() {
  for url in [
    "https://cdn.7tv.app/emote/AAA/1x.webp",
    "https://cdn.betterttv.net/emote/BBB/1x.webp",
    "https://cdn.frankerfacez.com/emote/CCC/1",
    "https://cdn.heatsync.org/e/zqpick.webp",
  ] {
    let (mut app, mut rx) = boot();
    let s = click_and_send(&mut app, &mut rx, "zqPick", url);
    assert_eq!(s.texts, ["zqPick"], "{url}");
    assert_eq!((s.emotes, s.vouched, s.origin, s.own), (1, vec!["zqPick".into()], vec!["zqPick".into()], 1), "{url}");
  }
}

// signed out the line files a ticket for its picks: a platform's emote is not one of them either
#[test]
fn a_signed_out_send_files_no_ticket_pick_for_a_platform_emote() {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  let to = [(Platform::Twitch, Box::<str>::from("fo_one"))];
  app.on_grant(Platform::Twitch, Some("me_dev".into()));
  let mut picks = crate::model::catalog::Registry::default();
  picks
    .put("KappaRare", Some(app.pick_of("KappaRare", "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0")));
  app.mint_ticket(&to, "KappaRare", &picks, &[], "hsc-1");
  let asked: Vec<usize> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| if let Cmd::Mint(a) = c { Some(a.picks.len()) } else { None })
    .collect();
  assert_eq!(asked, [0], "the ticket is asked for, with no pick in it");
}

// nothing that arrives saves an emote or vouches one: only your own send does. a line of someone else's, the echo
// of a line this instance did not send (a second sign-in in the same room, another device), the tag another device
// tells, and the room's pick frame only draw; the app never answers them with an inventory write or a vouch
#[test]
fn nothing_that_arrives_saves_an_emote_or_vouches_one() {
  let (mut app, mut rx) = boot_all();
  let said = |login: &str, id: &str| {
    let mut m = own(Platform::Twitch, "KappaRare hi");
    (m.id, m.login, m.nick) = (id.into(), login.into(), login.into());
    m
  };
  // somebody else's line, then a line in your own name this instance did not send
  app.on_chat("fo_one", Chat::Msg(said("amy", "t1")));
  app.on_chat("fo_one", Chat::Msg(said("me_dev", "t2")));
  // the other device says it sent that line, and the room's frame names pictures for both
  app.on_net(NetEvent::Origin("KappaRare hi".into()));
  for (id, p, pic) in [("t1", "twitch", "555"), ("t2", "7tv", "60ae958e229664e8667aea38")] {
    let v = serde_json::json!({"type": "chat:refs", "platform": "twitch", "channel": "fo_one", "messageId": id,
      "refs": {"KappaRare": {"p": p, "id": pic}}});
    if let Some(f) = crate::net::livepicks::frame(&v) {
      app.on_net(NetEvent::Picks(Box::new(f)));
    }
  }
  app.on_chat("fo_one", Chat::Msg(said("me_dev", "t3")));
  app.redraw();
  let out: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
  assert!(
    out.iter().all(|c| !matches!(c, Cmd::Emote(_) | Cmd::Hs(crate::net::hs_ws::Cmd::Used(..)))),
    "an arrival is only drawn"
  );
}

// signed out: the same three-platform tab as `boot`, twitch and youtube live, with sign-ins made only to send
fn boot_out(device: &[Platform]) -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one kick:x_q yt:@abc".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "connected".into() });
  app.live_mark(Platform::Twitch, "fo_one", true);
  for p in device {
    app.on_grant(*p, Some("me_dev".into()));
  }
  app.redraw();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

fn who(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Platform> {
  sent(rx).into_iter().map(|s| s.0).collect()
}

// signed out with only a kick sign-in: the untouched default sits twitch and youtube out and the first line goes to
// kick (kx-desk-default-leg), instead of bouncing off twitch
#[test]
fn signed_out_with_only_a_kick_sign_in_an_untouched_tab_sends_to_kick() {
  let (mut app, mut rx) = boot_out(&[Platform::Kick]);
  assert_eq!(lit(&app), "[K]");
  type_and_send(&mut app, "hello");
  assert_eq!(who(&mut rx), [Platform::Kick]);
}

#[test]
fn signed_out_with_only_a_twitch_sign_in_an_untouched_tab_sends_to_twitch() {
  let (mut app, mut rx) = boot_out(&[Platform::Twitch]);
  assert_eq!(lit(&app), "[T]");
  type_and_send(&mut app, "hello");
  assert_eq!(who(&mut rx), [Platform::Twitch]);
}

// both sign-ins: neither sits out, so the untouched default is as ever (the first live one); both chosen = both
// legs, and youtube (account-only) never joins them
#[test]
fn signed_out_with_both_sign_ins_neither_sits_out_and_youtube_always_does() {
  let (mut app, mut rx) = boot_out(&[Platform::Twitch, Platform::Kick]);
  assert_eq!(app.unable(), ["youtube"]);
  type_and_send(&mut app, "one");
  assert_eq!(who(&mut rx), [Platform::Twitch]);
  assert!(app.toggle_send(Platform::Kick));
  type_and_send(&mut app, "two");
  assert_eq!(who(&mut rx), [Platform::Twitch, Platform::Kick]);
}

// no sign-in at all: nothing sits out (every feed reads alike) and the send still goes out to be held with the hint
#[test]
fn signed_out_with_no_sign_in_nothing_sits_out_and_the_line_goes_to_say_how_to_log_in() {
  let (mut app, mut rx) = boot_out(&[]);
  assert!(app.unable().is_empty());
  type_and_send(&mut app, "hello");
  assert_eq!(who(&mut rx), [Platform::Twitch]);
}

// a feed you picked by hand is honoured: a leg with no sign-in sits out beside a chosen one that can carry the line,
// but chosen alone it still goes (to be held with the hint), and a leg stepped to with ctrl-n goes
#[test]
fn signed_out_a_feed_chosen_by_hand_is_still_honoured() {
  let (mut app, mut rx) = boot_out(&[Platform::Kick]);
  assert!(app.toggle_send(Platform::Twitch));
  type_and_send(&mut app, "hand");
  assert_eq!(who(&mut rx), [Platform::Kick], "twitch sits out beside a chosen kick that can send");
  assert!(app.toggle_send(Platform::Kick));
  type_and_send(&mut app, "twitch alone");
  assert_eq!(who(&mut rx), [Platform::Twitch], "the person chose twitch only: it goes there to say how to log in");
  let (mut app, mut rx) = boot_out(&[Platform::Twitch, Platform::Kick]);
  app.cycle_send();
  type_and_send(&mut app, "kick by hand");
  assert_eq!(who(&mut rx), [Platform::Kick]);
}

// a tab on youtube alone with a kick sign-in has no leg that can send: the line goes where it is, to say how to log in
#[test]
fn signed_out_a_tab_with_no_leg_that_can_send_still_sends_to_say_how_to_log_in() {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one yt:@abc".into()], false);
  app.on_grant(Platform::Kick, Some("me_dev".into()));
  while rx.try_recv().is_ok() {}
  type_and_send(&mut app, "hello");
  assert_eq!(who(&mut rx), [Platform::Twitch]);
}

// a youtube send that did not land is a red row in the tab, again on every refusal, never a dim note said once;
// the not-linked answer then only stops the box naming the feed (it adds no row of its own)
#[test]
fn a_refused_youtube_send_draws_red_each_time_and_not_linked_adds_no_second_row() {
  let (mut app, _rx) = boot_all();
  let why = "link youtube at heatsync.org first";
  let row = format!("✗ not sent to youtube: {why} · \"hello\"");
  app.redraw();
  let before = app.text_inked(crate::ui::theme::red());
  for n in 1..=2usize {
    let m = crate::model::message::Message::refused(
      n as i64,
      Platform::Youtube,
      &format!("not sent to youtube: {why}"),
      "hello",
    );
    app.on_net(NetEvent::Relay { platform: Platform::Youtube, key: "@abc".into(), msgs: vec![m], history: false });
    app.on_net(NetEvent::NeedsLink(Platform::Youtube, "@abc".into(), why.into()));
    app.redraw();
    assert_eq!(rows(&app, &row), n, "a row each time");
  }
  assert!(app.text_inked(crate::ui::theme::red()) > before, "drawn in red");
  assert_eq!(app.legs().iter().filter(|(p, _)| *p == Platform::Youtube).count(), 0, "the box leaves the feed out");
}
