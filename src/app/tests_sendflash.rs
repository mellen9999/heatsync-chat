// the emote of a line you just sent is drawn the same from its first frame to its last (mobile site, 12-31: "when i
// send a message with an emote the emote flashes once"): a send to twitch and kick comes back from both, the first
// echo stands, and when the other feed's copy folds into it the row must not change what a word is
use super::*;
use crate::emotes::{Emote, Provider};
use crate::model::message::Message;
use crate::net::auth::Me;
use crate::net::irc::Chat;

const PIC: &str = "https://cdn.7tv.app/emote/MAN/1x.webp";

fn app() -> App {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["nl_demo1 kick:nl_demo1".into()], false);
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
  // the twitch room has a 7tv emote; kick's room does not
  let pic = Emote { url: PIC.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  a.res.emotes.set(Some("nl_demo1"), Provider::SevenTv, [("MANOFSTEEL".into(), pic)].into());
  a
}

fn echo(p: Platform, id: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) =
    (crate::model::message::Kind::Chat, id.into(), "me_dev".into(), "me_dev".into(), body.into());
  m
}

// the rows of the room's tab, drawn once so a lent room is taken
fn rows(a: &mut App) -> Vec<Message> {
  let at = a.tabs.iter().position(|t| t.sources.iter().any(|s| &*s.1 == "nl_demo1")).unwrap();
  a.active = at;
  a.redraw();
  a.tabs[at].view.msgs().filter(|m| m.kind.said()).cloned().collect()
}

// the picture the row's one word draws as
fn drawn(a: &mut App, word: &str) -> (usize, Option<String>) {
  let rows = rows(a);
  let m = rows.first().expect("a row");
  let pic = crate::emotes::resolve::find_word(&mut a.res.sources(), "nl_demo1", m, 0, word.len(), word)
    .map(|f| f.0.to_string());
  (rows.len(), pic)
}

// the send goes to twitch and kick; kick's echo lands first and stands, then twitch's folds into it. the row drew the
// word as plain text until the fold: a word that turns into a picture a moment after the line appeared
#[test]
fn kicks_echo_landing_first_draws_the_twitch_rooms_emote_from_its_first_frame() {
  let mut a = app();
  a.sentfold.track(now_ms(), "MANOFSTEEL", false);
  a.origins.note_send(now_ms(), "MANOFSTEEL".into(), "s1".into(), [Platform::Twitch, Platform::Kick].into());
  a.on_relay(Platform::Kick, "nl_demo1", vec![echo(Platform::Kick, "k1", "MANOFSTEEL")], false);
  let first = drawn(&mut a, "MANOFSTEEL");
  a.on_chat("nl_demo1", Chat::Msg(echo(Platform::Twitch, "t1", "MANOFSTEEL")));
  let last = drawn(&mut a, "MANOFSTEEL");
  assert_eq!(last, (1, Some(PIC.into())), "the fold leaves the one row drawing the room's emote");
  assert_eq!(first, last, "the same picture before the fold as after it");
}

// mellen, mobile site, 12-31: "i tabbed back and sent a msg and it appeared above a line i sent 2m ago". this app after a
// sleep: your new send's echo is a live line (the bottom row), and what the room's catch-up brings that was said
// before it goes above it by its own time
#[test]
fn a_catch_up_after_a_sleep_goes_above_the_line_you_just_sent_never_below() {
  let mut a = app();
  let at = now_ms();
  a.on_chat("nl_demo1", Chat::Msg(echo(Platform::Twitch, "t-new", "back from sleep")));
  let mut old = echo(Platform::Twitch, "t-old", "sent from the phone 2m ago");
  old.ts = at - 120_000;
  let mut other = echo(Platform::Twitch, "t-oth", "seen while it slept");
  other.ts = at - 90_000;
  other.login = "amy".into();
  other.nick = "amy".into();
  let ev = NetEvent::Backfill("nl_demo1".into(), vec![Chat::Msg(old), Chat::Msg(other)]);
  a.on_net(ev);
  let said: Vec<String> = rows(&mut a).iter().map(|m| m.body.to_string()).collect();
  assert_eq!(said, ["sent from the phone 2m ago", "seen while it slept", "back from sleep"]);
}
