// the emote ticket a line carries, end to end through this app (net::dupe::ticket, app/tickets.rs): a sender signed
// out of heatsync files their picks and the line comes back with a number; the app reads the number off every line
// on every platform, asks heatsync once, and draws the pictures as the line's picks. nobody here is signed in
use super::super::*;
use crate::emotes::resolve::find_word;
use crate::model::message::Message;
use crate::net::Cmd;
use crate::net::irc;
use crate::net::tickets::Answer;
use serde_json::json;

// ticket 12345, as it rides a line
const TK: &str = " \u{E0100}\u{E0133}\u{E0169}";
const PICK: &str = "https://cdn.7tv.app/emote/01SANTA/1x.webp";

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut a = App::new(net, vec!["forsen kick:xqc yt:@abc".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  a.own_wait.off();
  while rx.try_recv().is_ok() {}
  (a, rx)
}

fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<u32> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Ticket(n) => Some(n),
      _ => None,
    })
    .collect()
}

fn twitch(a: &mut App, id: &str, text: &str) {
  let raw = format!("@id={id};display-name=Bob;user-id=7 :bob!bob@bob.tmi.twitch.tv PRIVMSG #forsen :{text}");
  a.on_chat("forsen", irc::to_chat(&irc::parse(&raw).unwrap()).unwrap().1);
}

fn kick(a: &mut App, id: &str, text: &str) {
  let m = crate::net::relay::kick(&json!({"id": id, "username": "bob", "content": text})).unwrap();
  a.on_relay(Platform::Kick, "xqc", vec![m], false);
}

fn youtube(a: &mut App, id: &str, text: &str) {
  let m = crate::net::relay::youtube(&json!({"id": id, "user": "Bob", "text": text})).unwrap();
  a.on_relay(Platform::Youtube, "@abc", vec![m], false);
}

fn santa() -> Answer {
  Answer::Found(Box::new([("santa".into(), PICK.into(), false), ("other".into(), PICK.into(), false)]))
}

// youtube's lines drip out at their real pace: all that wait are shown now
fn settle(a: &mut App) {
  let waiting = a.pacer.flush("@abc");
  a.relay_show(Platform::Youtube, "@abc", waiting, false);
}

// the rows the tab shows: (body, the pick for "santa")
fn rows(a: &App) -> Vec<(String, Option<String>)> {
  let i = a.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  a.tabs[i]
    .view
    .msgs()
    .filter(|m| m.kind.said())
    .map(|m| {
      let pick = m.x.as_ref().and_then(|x| x.picks.iter().find(|p| &*p.0 == "santa").map(|p| p.1.to_string()));
      (m.body.to_string(), pick)
    })
    .collect()
}

#[test]
fn a_ticketed_line_on_each_platform_waits_once_then_draws_clean_with_its_pick() {
  for (n, put) in [twitch as fn(&mut App, &str, &str), kick, youtube].into_iter().enumerate() {
    let (mut a, mut rx) = boot();
    put(&mut a, "1", &format!("hello santa{TK}"));
    assert_eq!(asked(&mut rx), [12345], "platform {n}: asked once");
    assert!(rows(&a).is_empty(), "platform {n}: held for the answer, not drawn plain first");
    assert!(a.tickets.due().is_some(), "a wake is asked for");
    // a second line with the same ticket does not ask again
    put(&mut a, "2", &format!("santa again{TK}"));
    assert!(asked(&mut rx).is_empty(), "one request per ticket");
    a.on_net(NetEvent::Ticket(12345, santa()));
    settle(&mut a);
    let drawn = rows(&a);
    assert_eq!(drawn.len(), 2, "platform {n}: both drawn, once each");
    assert_eq!(drawn[0], ("hello santa".to_string(), Some(PICK.to_string())), "clean body, the pick");
    assert_eq!(drawn[1].0, "santa again");
    assert!(a.tickets.due().is_none());
    // a later line with a known ticket draws at once, with no wait and no ask
    put(&mut a, "3", &format!("santa{TK}"));
    settle(&mut a);
    assert_eq!((rows(&a).len(), asked(&mut rx)), (3, vec![]));
    assert_eq!(rows(&a)[2].1.as_deref(), Some(PICK));
  }
}

#[test]
fn only_the_words_the_line_holds_take_a_pick() {
  let (mut a, _rx) = boot();
  twitch(&mut a, "1", &format!("hello santa{TK}"));
  a.on_net(NetEvent::Ticket(12345, santa()));
  let i = a.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  let m = a.tabs[i].view.last_msg().unwrap();
  let words: Vec<&str> = m.x.as_ref().unwrap().picks.iter().map(|p| &*p.0).collect();
  assert_eq!(words, ["santa"], "`other` is not in the line: a copied ticket draws nothing on another word");
  twitch(&mut a, "2", &format!("nothing to see{TK}"));
  assert_eq!(rows(&a)[1].1, None);
}

#[test]
fn a_pick_beats_the_rooms_copy_of_the_same_word() {
  let (mut a, _rx) = boot();
  let set = crate::emotes::providers::kick(&json!([
    {"name": "Global", "emotes": [{"id": 5, "name": "santa", "subscribers_only": false}]}
  ]));
  a.on_net(NetEvent::KickEmotes("xqc".into(), set));
  let word = |a: &mut App, text: &str| {
    kick(a, text, text);
    let i = a.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
    let m = a.tabs[i].view.last_msg().unwrap().clone();
    find_word(&mut a.res.sources(), "forsen", &m, 0, 5, "santa").map(|f| f.0.to_string())
  };
  assert_eq!(word(&mut a, "santa").as_deref(), Some("https://files.kick.com/emotes/5/fullsize"), "plain: the room's");
  a.on_net(NetEvent::Ticket(12345, santa()));
  assert_eq!(word(&mut a, &format!("santa{TK}")).as_deref(), Some(PICK), "ticketed: the sender's pick");
}

#[test]
fn a_ticket_heatsync_does_not_know_draws_plain() {
  let (mut a, mut rx) = boot();
  kick(&mut a, "1", &format!("santa{TK}"));
  assert_eq!(asked(&mut rx), [12345]);
  a.on_net(NetEvent::Ticket(12345, Answer::Missing));
  assert_eq!(rows(&a), [("santa".to_string(), None)], "drawn, clean, no picture");
  // remembered: the next line with it neither waits nor asks
  kick(&mut a, "2", &format!("santa{TK}"));
  assert_eq!((rows(&a).len(), asked(&mut rx)), (2, vec![]));
}

#[test]
fn a_failed_ask_draws_plain_and_leaves_the_app_quiet_for_a_while() {
  let (mut a, mut rx) = boot();
  twitch(&mut a, "1", &format!("santa{TK}"));
  assert_eq!(asked(&mut rx), [12345]);
  a.on_net(NetEvent::Ticket(12345, Answer::Failed));
  assert_eq!(rows(&a), [("santa".to_string(), None)]);
  // offline: later lines draw at once, nothing waits, nothing is asked
  twitch(&mut a, "2", &format!("santa{TK}"));
  assert_eq!((rows(&a).len(), asked(&mut rx)), (2, vec![]));
  assert!(a.tickets.due().is_none());
}

#[test]
fn a_late_answer_puts_the_pick_on_the_row_already_drawn() {
  let (mut a, _rx) = boot();
  kick(&mut a, "1", &format!("santa{TK}"));
  std::thread::sleep(std::time::Duration::from_millis(tickets::WAIT_MS as u64 + 30));
  a.ticket_tick();
  assert_eq!(rows(&a), [("santa".to_string(), None)], "the wait is up: drawn plain, once");
  assert!(a.tickets.due().is_none());
  a.on_net(NetEvent::Ticket(12345, santa()));
  assert_eq!(rows(&a), [("santa".to_string(), Some(PICK.to_string()))], "the same row, now with its picture");
}

#[test]
fn history_asks_and_repaints_and_a_shipped_record_needs_no_ticket() {
  let (mut a, mut rx) = boot();
  let raw = format!("@id=h1;display-name=Bob;user-id=7 :bob!bob@bob.tmi.twitch.tv PRIVMSG #forsen :santa{TK}");
  let ev = irc::to_chat(&irc::parse(&raw).unwrap()).unwrap().1;
  a.on_net(NetEvent::Backfill("forsen".into(), vec![ev]));
  assert_eq!(rows(&a), [("santa".to_string(), None)], "history is never held");
  assert_eq!(asked(&mut rx), [12345]);
  a.on_net(NetEvent::Ticket(12345, santa()));
  assert_eq!(rows(&a), [("santa".to_string(), Some(PICK.to_string()))]);
}

#[test]
fn lines_waiting_are_bounded_and_a_plain_line_is_never_held() {
  let (mut a, mut rx) = boot();
  twitch(&mut a, "1", "no ticket here");
  assert_eq!((rows(&a).len(), asked(&mut rx)), (1, vec![]));
  let m: Message = Message::system(now_ms(), Platform::Twitch, "x");
  assert!(!a.ticket_wait(&m), "a system line has no ticket");
}

#[test]
fn a_hello_ticket_with_no_refs_makes_its_sender_known_and_is_asked_once() {
  let (mut a, mut rx) = boot();
  twitch(&mut a, "1", &format!("hi{TK}"));
  assert_eq!(asked(&mut rx), [12345]);
  assert!(!a.res.senders.known(7));
  a.on_net(NetEvent::Ticket(12345, Answer::Empty));
  assert!(a.res.senders.known(7), "a 200 even with empty refs: they use heatsync");
  assert_eq!(rows(&a).len(), 1, "the held line draws");
  twitch(&mut a, "2", &format!("again{TK}"));
  assert!(asked(&mut rx).is_empty(), "cached, not a miss: never asked again");
}

#[test]
fn a_hello_answer_marks_a_sender_whose_line_was_already_drawn() {
  let (mut a, _rx) = boot();
  a.tickets.down = Some(std::time::Instant::now());
  twitch(&mut a, "1", &format!("hi{TK}"));
  assert_eq!(rows(&a).len(), 1, "drawn plain, no wait");
  assert!(!a.res.senders.known(7));
  a.on_net(NetEvent::Ticket(12345, Answer::Empty));
  assert!(a.res.senders.known(7));
}

#[test]
fn a_missing_or_failed_ticket_marks_nobody() {
  let (mut a, _rx) = boot();
  twitch(&mut a, "1", &format!("hi{TK}"));
  a.on_net(NetEvent::Ticket(12345, Answer::Missing));
  assert!(!a.res.senders.known(7));
}

#[test]
fn a_batch_present_makes_a_sender_known_and_a_later_bare_answer_keeps_them() {
  let (mut a, _rx) = boot();
  a.on_net(NetEvent::Senders(vec![(7, Default::default(), true)], 0));
  assert!(a.res.senders.known(7));
  a.on_net(NetEvent::Senders(vec![(7, Default::default(), false), (8, Default::default(), false)], 0));
  assert!(a.res.senders.known(7), "never un-known on a later answer");
  assert!(!a.res.senders.known(8));
}
