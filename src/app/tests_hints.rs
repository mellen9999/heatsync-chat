// hint mode: f on a picked line puts a letter over every name, link and person named on screen; type one and it
// is pressed like a click, any other key puts them away (the ext's row-vim.js rowHintEnter)
use super::overlay::Overlay;
use super::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::Cmd;
use crate::util::time::now_ms;
use winit::keyboard::{Key, ModifiersState};

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let f = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(f);
  for (i, (who, body)) in
    [("ann", "plain words"), ("bob", "watch https://youtu.be/dQw4w9WgXcQ now"), ("cy", "hi @ann")].iter().enumerate()
  {
    let mut m = Message::system(i as i64 + 1, Platform::Twitch, "");
    (m.kind, m.login, m.nick, m.body) = (MsgKind::Chat, (*who).into(), (*who).into(), (*body).into());
    (m.id, m.ts) = (format!("m{}", i + 1).into(), now_ms());
    app.tabs[f].view.push(m);
  }
  app.redraw();
  app.mods = ModifiersState::ALT;
  app.on_key(Key::Character("r"), Some("r"));
  app.mods = ModifiersState::empty();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

fn press(app: &mut App, k: &'static str) {
  app.on_key(Key::Character(k), Some(k));
}

fn labels(app: &App) -> Vec<String> {
  app.hints.as_ref().map(|h| h.spots.iter().map(|(l, ..)| l.clone()).collect()).unwrap_or_default()
}

#[test]
fn labels_stay_one_length_and_none_starts_another() {
  assert_eq!(hints::labels(3), ["f", "j", "d"]);
  let two = hints::labels(30);
  assert!(two.iter().all(|l| l.len() == 2));
  assert!(two.iter().enumerate().all(|(i, a)| two.iter().enumerate().all(|(j, b)| i == j || a != b)));
}

#[test]
fn f_labels_every_name_link_and_person_newest_first() {
  let (mut app, _rx) = boot();
  press(&mut app, "f");
  // 3 names + 1 link + 1 @ann
  assert_eq!(labels(&app), ["f", "j", "d", "k", "s"]);
  let spots = &app.hints.as_ref().unwrap().spots;
  assert_eq!(spots[0].1, 3, "newest line first");
  // every place is inside the chat area, and newest is lowest on screen
  let area = app.chat_area();
  let at = app.hints_at();
  assert_eq!(at.len(), 5);
  assert!(at.iter().all(|(_, x, y)| area.contains(*x, *y)));
  assert!(at[0].2 > at[4].2);
}

#[test]
fn a_letter_presses_its_place_and_any_other_key_leaves() {
  let (mut app, mut rx) = boot();
  press(&mut app, "f");
  // the newest line's name is the first label: it opens that person's card
  press(&mut app, "f");
  assert!(app.hints.is_none());
  assert!(matches!(app.overlay, Some(Overlay::Card(_))), "the name opened a card");
  app.overlay = None;
  // the link on bob's line: a video plays
  press(&mut app, "f");
  assert_eq!(app.hints.as_ref().unwrap().spots[3].0, "k");
  press(&mut app, "k");
  assert!(app.hints.is_none());
  let sent: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
  assert!(sent.iter().any(|c| matches!(c, Cmd::Play(u) if u.contains("dQw4w9WgXcQ"))), "the link was pressed");
  // a key that is no label puts them away and does nothing else
  press(&mut app, "f");
  assert!(app.hints.is_some());
  app.on_key(Key::Named(winit::keyboard::NamedKey::Escape), None);
  assert!(app.hints.is_none());
}

#[test]
fn nothing_to_press_says_so() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let mut m = Message::system(1, Platform::Twitch, "");
  (m.kind, m.login, m.nick, m.body) = (MsgKind::Chat, "".into(), "".into(), "x".into());
  app.tabs[app.active].view.push(m);
  app.redraw();
  app.mods = ModifiersState::ALT;
  app.on_key(Key::Character("r"), Some("r"));
  app.mods = ModifiersState::empty();
  press(&mut app, "f");
  assert!(app.hints.is_none());
}

// the letters are drawn: white plates, black letters. HSC_DUMP=$d/x.ppm ... cargo test --release hints_are_drawn
#[test]
fn hints_are_drawn() {
  let (mut app, _rx) = boot();
  press(&mut app, "f");
  app.redraw();
  crate::bench::dump(&app.canvas);
  let r = app.over_last.expect("the plates are the overlay");
  assert!(r.w > 0 && r.h > 0);
}

// chat keeps arriving while the letters are up: each letter goes with its place, and a press lands on it
#[test]
fn a_letter_follows_its_place_when_a_new_line_slides_the_chat() {
  let (mut app, mut rx) = boot();
  press(&mut app, "f");
  let before = app.hints_at();
  let link = before.iter().find(|(l, ..)| l == "k").cloned().unwrap();
  let f = app.active;
  let mut m = Message::system(9, Platform::Twitch, "");
  (m.kind, m.login, m.nick, m.body) = (MsgKind::Chat, "dan".into(), "dan".into(), "newer".into());
  (m.id, m.ts) = ("m9".into(), now_ms());
  app.tabs[f].view.push(m);
  app.redraw();
  let after = app.hints_at();
  let moved = after.iter().find(|(l, ..)| l == "k").cloned().expect("the link's letter is still up");
  assert_eq!(moved.1, link.1);
  assert!(moved.2 < link.2, "the link slid up with its line");
  // the new line's name has no letter (it was not there when they went up)
  assert_eq!(after.len(), before.len());
  press(&mut app, "k");
  let sent: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
  assert!(
    sent.iter().any(|c| matches!(c, Cmd::Play(u) if u.contains("dQw4w9WgXcQ"))),
    "the link opened, not what slid under it"
  );
}
