// your own line on kick wears your twitch badges and colour (model::own_look), the whole app headless: a viewer
// sends to twitch and kick in one room, kick's echo is the row that stands, and a real twitch history line of theirs
// (tags as the history service recorded them) says what their twitch self looks like there
use super::*;
use crate::model::message::Message;
use crate::net::auth::Me;
use crate::net::irc::{self, Chat};

const REAL: &str = "@first-msg=0;color=#FF8700;returning-chatter=0;id=356aa42b-34de-4a4f-a2f2-ebbf6b77ac16;badges=moderator/1,subscriber/108;subscriber=1;rm-received-ts=1795792290209;tmi-sent-ts=1795792290049;emotes;badge-info=subscriber/110;room-id=10000002;flags;turbo=0;user-id=10000005;display-name=me_dev;mod=1;user-type=mod;historical=1 :me_dev!me_dev@me_dev.tmi.twitch.tv PRIVMSG #nl_demo1 :gm there";
const ORANGE: u32 = 0xff8700;
const KICK_GREEN: u32 = 0x75fd46;

fn app() -> App {
  app_with(vec!["nl_demo1 kick:nl_demo1".into()])
}

fn app_with(tabs: Vec<Box<str>>) -> App {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, tabs, false);
  a.dpi = 1.0;
  a.own_wait.off();
  a.res.set_scale(a.scale());
  a.resized(900, 400);
  a.on_net(NetEvent::Me(Some(Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(10000005),
    names: vec!["me_dev".into()],
    kick: Some("me_dev".into()),
    youtube: None,
    packs: vec![],
  })));
  a
}

fn kick_line(a: &mut App) {
  let mut m = Message::system(now_ms(), Platform::Kick, "x");
  (m.kind, m.id, m.login, m.nick, m.body) =
    (crate::model::message::Kind::Chat, "k1".into(), "me_dev".into(), "me_dev".into(), "or leftover tkvg".into());
  m.color = KICK_GREEN;
  a.on_relay(Platform::Kick, "nl_demo1", vec![m], false);
}

fn pixels(a: &mut App, c: u32) -> usize {
  a.redraw();
  a.canvas.px.iter().filter(|p| (**p & 0xff_ffff) == c).count()
}

fn twitch_history() -> NetEvent {
  let (_, ev) = irc::to_chat(&irc::parse(REAL).unwrap()).unwrap();
  NetEvent::Backfill("nl_demo1".into(), vec![ev])
}

#[test]
fn history_of_your_twitch_self_dresses_your_kick_line_already_on_screen() {
  let mut a = app();
  kick_line(&mut a);
  assert!(pixels(&mut a, KICK_GREEN) > 0 && pixels(&mut a, ORANGE) == 0, "kick's own colour before");
  a.on_net(twitch_history());
  let (green, orange) = (pixels(&mut a, KICK_GREEN), pixels(&mut a, ORANGE));
  assert!(green == 0 && orange > 0, "the name reads as your twitch name: green {green}, orange {orange}");
  let look = a.res.own.get("nl_demo1").expect("your twitch look in the room");
  assert_eq!((look.color, look.badges.len()), (ORANGE, 2), "mod + sub");
}

#[test]
fn a_live_twitch_line_of_yours_does_the_same_even_when_it_folds_away() {
  let mut a = app();
  // the send to both feeds: kick's echo comes first and stands, so the twitch copy is the one that folds
  a.sentfold.track(now_ms(), "or leftover tkvg", false);
  kick_line(&mut a);
  let (_, ev) = irc::to_chat(&irc::parse(REAL).unwrap()).unwrap();
  let Chat::Msg(mut m) = ev else { panic!() };
  m.flags &= !crate::model::message::flag::HISTORY;
  m.body = "or leftover tkvg".into();
  m.ts = now_ms();
  a.on_chat("nl_demo1", Chat::Msg(m));
  // the room's tab (the feed tab is first, and held no lines): of the lines people said, only kick's stands
  let room = a.tabs.iter().find(|t| t.kind == Kind::Chat).expect("the room's tab");
  assert!(
    room.view.msgs().filter(|m| m.kind.said()).all(|m| m.platform == Platform::Kick),
    "the twitch copy folded away"
  );
  assert!(a.res.own.get("nl_demo1").is_some_and(|l| l.color == ORANGE && l.badges.len() == 2));
  assert!(pixels(&mut a, KICK_GREEN) == 0 && pixels(&mut a, ORANGE) > 0);
}

// your own line, as an echo of `p` says it
fn echo(p: Platform, id: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) =
    (crate::model::message::Kind::Chat, id.into(), "me_dev".into(), "me_dev".into(), body.into());
  m
}

// which said rows of the tab that has this feed read their words in the twitch room (the fold lent it): (platform, lent)
fn legs(a: &mut App, key: &str) -> Vec<(Platform, bool)> {
  let at = a.tabs.iter().position(|t| t.sources.iter().any(|s| &*s.1 == key)).unwrap();
  // a row takes the room when its tab is next drawn
  a.active = at;
  a.redraw();
  let said = a.tabs[at].view.msgs().filter(|m| m.kind.said());
  said.map(|m| (m.platform, m.x.as_ref().is_some_and(|x| x.twitch_leg))).collect()
}

// the send to twitch and kick: kick's echo stands, and when twitch's echo folds away the row stands for both
// legs and reads its words in the twitch room. a tab with no twitch feed never had the twitch copy, so a row
// of yours there is kick's alone and reads kick's room
#[test]
fn your_twitch_echo_folding_into_kicks_row_lends_it_the_twitch_room_in_the_tabs_with_that_feed() {
  let mut a = app_with(vec!["nl_demo1 kick:nl_demo1".into(), "kick:x_q".into()]);
  a.sentfold.track(now_ms(), "MANOFSTEEL", false);
  a.on_relay(Platform::Kick, "nl_demo1", vec![echo(Platform::Kick, "k1", "MANOFSTEEL")], false);
  a.on_relay(Platform::Kick, "x_q", vec![echo(Platform::Kick, "k2", "MANOFSTEEL")], false);
  assert_eq!(
    (legs(&mut a, "nl_demo1"), legs(&mut a, "x_q")),
    (vec![(Platform::Kick, false)], vec![(Platform::Kick, false)])
  );
  a.on_chat("nl_demo1", Chat::Msg(echo(Platform::Twitch, "t1", "MANOFSTEEL")));
  assert_eq!(
    legs(&mut a, "nl_demo1"),
    [(Platform::Kick, true)],
    "twitch's copy folded; the row that stands reads its room"
  );
  assert_eq!(
    legs(&mut a, "x_q"),
    [(Platform::Kick, false)],
    "a tab with no twitch feed draws kick's copy as kick sent it"
  );
}

#[test]
fn twitchs_echo_standing_lends_nothing_and_a_send_to_kick_alone_has_no_twitch_leg() {
  let mut a = app();
  a.sentfold.track(now_ms(), "gg", false);
  a.on_chat("nl_demo1", Chat::Msg(echo(Platform::Twitch, "t1", "gg")));
  a.on_relay(Platform::Kick, "nl_demo1", vec![echo(Platform::Kick, "k1", "gg")], false);
  assert_eq!(
    legs(&mut a, "nl_demo1"),
    [(Platform::Twitch, false)],
    "twitch stands in its own room; kick's copy folded"
  );
  // never tracked as a send to several feeds: nothing folds, so nothing is lent
  a.on_relay(Platform::Kick, "nl_demo1", vec![echo(Platform::Kick, "k2", "kick only")], false);
  a.on_chat("nl_demo1", Chat::Msg(echo(Platform::Twitch, "t2", "kick only")));
  let rows = legs(&mut a, "nl_demo1");
  assert_eq!(rows, [(Platform::Twitch, false), (Platform::Kick, false), (Platform::Twitch, false)]);
}

// your own twitch row has no emote positions (twitch's USERSTATE names none): the sub emotes and twitch globals in it
// are put on the row when it is made, so what later happens to the sets (a logout, an empty answer) does not take
// the picture back, and a row made before the sets landed takes it when they do
const SUB: &str = "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_dellor/default/dark/1.0";

fn sub_set() -> crate::emotes::Set {
  let e = crate::emotes::Emote { url: SUB.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  [("dellorEat".into(), e)].into()
}

// your own twitch line as `own_message` makes it: no positions, the OWN flag
fn own_row(id: &str, body: &str) -> Message {
  let mut m = echo(Platform::Twitch, id, body);
  m.flags |= crate::model::message::flag::OWN;
  m
}

// the rows of the room's tab
fn rows(a: &mut App) -> Vec<Message> {
  let at = a.tabs.iter().position(|t| t.sources.iter().any(|s| &*s.1 == "nl_demo1")).unwrap();
  a.tabs[at].view.msgs().cloned().collect()
}

// what the row `id` of the tab draws `word` as (the word is the whole body here)
fn drawn(a: &mut App, id: &str, word: &str) -> Option<String> {
  let m = rows(a).into_iter().find(|m| &*m.id == id).expect("the row");
  crate::emotes::resolve::find_word(&mut a.res.sources(), "nl_demo1", &m, 0, word.len(), word).map(|f| f.0.to_string())
}

#[test]
fn own_twitch_row_keeps_its_sub_emote_when_the_sub_set_empties() {
  let mut a = app();
  a.res.emotes.set_subs(sub_set());
  a.on_chat("nl_demo1", Chat::Msg(own_row("o1", "dellorEat")));
  assert_eq!(drawn(&mut a, "o1", "dellorEat").as_deref(), Some(SUB), "drawn when sent");
  // a site logout ends the session: no account, no sub list
  a.on_net(NetEvent::Me(None));
  assert!(a.res.emotes.sub("nl_demo1", "dellorEat").is_none(), "the set is gone");
  a.redraw();
  assert_eq!(drawn(&mut a, "o1", "dellorEat").as_deref(), Some(SUB), "the row keeps its picture");
}

#[test]
fn own_row_made_before_subs_land_gains_its_picture_and_keeps_it() {
  let mut a = app();
  a.on_chat("nl_demo1", Chat::Msg(own_row("o1", "dellorEat")));
  assert_eq!(drawn(&mut a, "o1", "dellorEat"), None, "no list yet: a word");
  a.on_net(NetEvent::SubEmotes(sub_set()));
  assert_eq!(drawn(&mut a, "o1", "dellorEat").as_deref(), Some(SUB), "the list landed: the row takes it");
  a.on_net(NetEvent::SubEmotes(Default::default()));
  a.redraw();
  assert_eq!(drawn(&mut a, "o1", "dellorEat").as_deref(), Some(SUB), "an empty answer takes nothing back");
}

#[test]
fn only_your_own_twitch_rows_take_your_sub_emotes() {
  use crate::model::message::flag;
  let mut a = app();
  a.res.emotes.set_subs(sub_set());
  let mut theirs = echo(Platform::Twitch, "t1", "dellorEat");
  theirs.login = "other".into();
  a.on_chat("nl_demo1", Chat::Msg(theirs));
  // kick shows the word as text: the flag alone does not make a kick or youtube row twitch's
  let mut kick = echo(Platform::Kick, "k1", "dellorEat");
  kick.flags |= flag::OWN;
  a.on_relay(Platform::Kick, "nl_demo1", vec![kick], false);
  a.on_net(NetEvent::SubEmotes(sub_set()));
  let placed: Vec<_> = rows(&mut a).iter().filter(|m| m.kind.said()).map(|m| m.emotes.len()).collect();
  assert_eq!(placed, [0, 0], "someone else's line and your kick line have no placed emote");
  assert_eq!(drawn(&mut a, "t1", "dellorEat"), None, "someone else's word stays a word");
}

#[test]
fn placing_your_own_emotes_twice_adds_nothing_and_never_overwrites() {
  use crate::emotes::resolve::place_own;
  let mut a = app();
  a.res.emotes.set_subs(sub_set());
  let mut m = own_row("o1", "hi dellorEat dellorEat");
  assert!(place_own(&a.res.emotes, "nl_demo1", &mut m));
  let first = m.emotes.clone();
  assert_eq!(first.iter().map(|(r, _)| (r.start, r.end)).collect::<Vec<_>>(), [(3, 12), (13, 22)]);
  assert!(!place_own(&a.res.emotes, "nl_demo1", &mut m), "the second call changes nothing");
  assert_eq!(m.emotes, first);
  // a placement already there is the platform's word on it
  let mut m = own_row("o2", "dellorEat");
  m.emotes = Box::new([(0..9, "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0".into())]);
  assert!(!place_own(&a.res.emotes, "nl_demo1", &mut m));
  assert_eq!(&*m.emotes[0].1, "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0");
}
