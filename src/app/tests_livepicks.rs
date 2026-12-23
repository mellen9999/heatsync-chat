// a sender's pick, told live (`chat:refs`, net::livepicks): the line draws it over the room's emote of the same
// name. it reaches a line born after the frame and a row already on screen, by platform + room + message id, never
// by words. nobody here is signed in
use super::super::*;
use crate::emotes::resolve::find_word;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::irc::Chat;
use crate::net::livepicks;
use serde_json::json;

const XMAS: &str = "01FNXTBTSR0001BCZZ99DVHQN2";
const ROOM: &str = "01F9QA364G000FDKMANSA0PZ5D";

fn app() -> App {
  let _ = std::fs::remove_dir_all(store::folder());
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["forsen kick:xqc".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  a.own_wait.off();
  a
}

fn said(p: Platform, id: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MsgKind::Chat, id.into(), "amy".into(), "amy".into(), body.into());
  m
}

fn tw(a: &mut App, id: &str, body: &str) {
  a.on_chat("forsen", Chat::Msg(said(Platform::Twitch, id, body)));
}

fn frame(platform: &str, channel: &str, id: &str) -> NetEvent {
  let v = json!({"type": "chat:refs", "platform": platform, "channel": channel, "messageId": id,
    "refs": {"YEPPERS": {"p": "7tv", "id": XMAS}}});
  NetEvent::Picks(Box::new(livepicks::frame(&v).expect("a good frame")))
}

fn tab(a: &App) -> usize {
  a.tabs.iter().position(|t| &*t.name == "forsen").unwrap()
}

// the pick for YEPPERS each said line in the tab carries, in order
fn picks(a: &App) -> Vec<Option<String>> {
  a.tabs[tab(a)]
    .view
    .msgs()
    .filter(|m| m.kind.said())
    .map(|m| m.x.as_ref().and_then(|x| x.picks.iter().find(|p| &*p.0 == "YEPPERS").map(|p| p.1.to_string())))
    .collect()
}

fn xmas(p: &Option<String>) -> bool {
  p.as_deref().is_some_and(|u| u.contains(XMAS))
}

#[test]
fn a_row_already_on_screen_takes_the_pick_by_id() {
  let mut a = app();
  tw(&mut a, "t1", "hi YEPPERS");
  tw(&mut a, "t2", "hi YEPPERS");
  assert_eq!(picks(&a), [None, None]);
  a.on_net(frame("twitch", "forsen", "t2"));
  let got = picks(&a);
  assert!(got[0].is_none() && xmas(&got[1]), "the named line only; the same words on another line stay plain: {got:?}");
}

#[test]
fn a_pick_that_beats_its_line_is_held_and_the_line_is_born_with_it() {
  let mut a = app();
  a.on_net(frame("twitch", "forsen", "t1"));
  tw(&mut a, "t1", "hi YEPPERS");
  tw(&mut a, "t2", "hi YEPPERS");
  let got = picks(&a);
  assert!(xmas(&got[0]) && got[1].is_none(), "{got:?}");
}

#[test]
fn a_history_line_the_frame_named_is_born_with_it_too() {
  let mut a = app();
  a.on_net(frame("twitch", "forsen", "t1"));
  a.on_net(NetEvent::Backfill("forsen".into(), vec![Chat::Msg(said(Platform::Twitch, "t1", "hi YEPPERS"))]));
  assert!(xmas(&picks(&a)[0]));
}

#[test]
fn the_pick_beats_the_rooms_emote_of_the_same_name() {
  let mut a = app();
  let set = crate::emotes::providers::kick(&json!([
    {"name": "Global", "emotes": [{"id": 5, "name": "YEPPERS", "subscribers_only": false}]}
  ]));
  a.on_net(NetEvent::KickEmotes("xqc".into(), set));
  let word = |a: &mut App| {
    let m = a.tabs[tab(a)].view.last_msg().unwrap().clone();
    find_word(&mut a.res.sources(), "forsen", &m, 0, 7, "YEPPERS").map(|f| f.0.to_string())
  };
  a.on_relay(Platform::Kick, "xqc", vec![said(Platform::Kick, "k1", "YEPPERS")], false);
  assert_eq!(word(&mut a).as_deref(), Some("https://files.kick.com/emotes/5/fullsize"), "plain: the room's");
  a.on_net(frame("kick", "xqc", "k1"));
  assert!(word(&mut a).is_some_and(|u| u.contains(XMAS) && !u.contains(ROOM)), "told: the sender's pick");
}

#[test]
fn a_message_nobody_has_and_a_room_nobody_is_in_are_ignored() {
  let mut a = app();
  tw(&mut a, "t1", "hi YEPPERS");
  a.on_net(frame("twitch", "forsen", "nope"));
  a.on_net(frame("twitch", "stranger", "t1"));
  a.on_net(frame("kick", "forsen", "t1"));
  assert_eq!(picks(&a), [None], "another id, another room, another platform's room");
  // and nothing was held for a room that is not open here
  tw(&mut a, "t9", "hi YEPPERS");
  a.on_net(frame("twitch", "stranger", "t9"));
  assert_eq!(a.live_picks.get(Platform::Twitch, "stranger", "t9"), None);
}

#[test]
fn a_repeat_changes_nothing_and_only_words_the_line_holds_take_a_pick() {
  let mut a = app();
  tw(&mut a, "t1", "no emote here");
  a.on_net(frame("twitch", "forsen", "t1"));
  assert_eq!(picks(&a), [None], "the word is not in the line");
  tw(&mut a, "t2", "hi YEPPERS");
  a.on_net(frame("twitch", "forsen", "t2"));
  let i = tab(&a);
  assert!(
    !a.tabs[i].view.late_live_pick(
      Platform::Twitch,
      "t2",
      &livepicks::frame(&json!({"platform": "twitch",
    "channel": "forsen", "messageId": "t2", "refs": {"YEPPERS": {"p": "7tv", "id": XMAS}}}))
      .unwrap()
      .picks
    ),
    "what the row holds is not news"
  );
}

#[test]
fn what_is_held_for_a_line_that_never_comes_is_bounded() {
  let mut a = app();
  for i in 0..400 {
    a.on_net(frame("twitch", "forsen", &format!("t{i}")));
  }
  tw(&mut a, "t0", "hi YEPPERS");
  tw(&mut a, "t399", "hi YEPPERS");
  let got = picks(&a);
  assert!(got[0].is_none() && xmas(&got[1]), "the oldest were let go: {got:?}");
}

// told ahead of its line: no message id yet, the sender's login and the hash of the exact words name the line
fn ahead(platform: &str, channel: &str, user: &str, text: &str) -> NetEvent {
  let v = json!({"type": "chat:refs", "platform": platform, "channel": channel, "user": user,
    "th": livepicks::pending_key(text), "refs": {"YEPPERS": {"p": "7tv", "id": XMAS}}});
  NetEvent::Picks(Box::new(livepicks::frame(&v).expect("a good frame")))
}

#[test]
fn a_pick_told_ahead_is_on_the_first_paint_of_the_exact_line_of_its_sender() {
  let mut a = app();
  a.on_net(ahead("twitch", "forsen", "Amy", "hi YEPPERS"));
  tw(&mut a, "t1", "hi YEPPERS");
  tw(&mut a, "t2", "@kripp hi YEPPERS");
  let got = picks(&a);
  assert!(xmas(&got[0]) && xmas(&got[1]), "born with it, a reply too: {got:?}");
}

#[test]
fn a_pick_told_ahead_never_lands_on_another_line_sender_or_room() {
  let mut a = app();
  a.on_net(ahead("twitch", "forsen", "amy", "hi YEPPERS"));
  tw(&mut a, "t1", "hi YEPPERS!");
  let mut other = said(Platform::Twitch, "t2", "hi YEPPERS");
  other.login = "bob".into();
  a.on_chat("forsen", Chat::Msg(other));
  assert_eq!(picks(&a), [None, None], "other words, another sender");
  // a room no tab here holds keeps nothing, and a kick room is its own
  a.on_net(ahead("twitch", "elsewhere", "amy", "x YEPPERS"));
  a.on_net(ahead("kick", "xqc", "amy", "k YEPPERS"));
  assert!(
    a.live_picks.get_ahead(Platform::Twitch, "elsewhere", "amy", "x YEPPERS", std::time::Instant::now()).is_none()
  );
  assert!(a.live_picks.get_ahead(Platform::Kick, "xqc", "amy", "k YEPPERS", std::time::Instant::now()).is_some());
}
