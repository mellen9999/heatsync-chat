// the filter bar at the top of the chat, headless: shown on channel and mentions tabs only, `/` and a click
// give it the keys, typing filters live (names, words, @name, /regex/), a broken /regex/ reads as its literal text (ext), esc clears
//   cargo test --release findbar

use super::*;
use crate::model::message::{Kind as MKind, Message};
use crate::net::Cmd;
use crate::ui::theme;
use winit::keyboard::Key;
use winit::keyboard::NamedKey;

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(700, 300);
  app.redraw();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

fn say(app: &mut App, id: &str, who: &str, body: &str) {
  let mut m = Message::system(1, Platform::Twitch, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MKind::Chat, id.into(), who.into(), who.into(), body.into());
  app.on_chat("fo_one", Chat::Msg(m));
}

fn type_in(app: &mut App, s: &str) {
  for c in s.chars() {
    let t = c.to_string();
    app.find_key(Key::Character(&t), Some(&t));
  }
}

fn open(app: &mut App) {
  app.mode = crate::model::vi::Mode::Normal;
  app.on_key(Key::Character("/"), None);
}

fn px(app: &App, x: i32, y: i32) -> u32 {
  app.canvas.px[(y * app.canvas.w + x) as usize]
}

fn shown(app: &App) -> usize {
  app.tabs[app.active].view.found()
}

// the box shown always (the switch on): what the tests below read
fn chatty() -> App {
  let mut app = quiet();
  app.set.filter_bar = true;
  app.redraw();
  app
}

// the switch as it ships (off): the bar takes no row until it is wanted
fn quiet() -> App {
  let (mut app, _rx) = boot();
  say(&mut app, "1", "bob", "foo is here");
  say(&mut app, "2", "alice", "FOOOD time");
  say(&mut app, "3", "carol", "nothing");
  app.redraw();
  app
}

#[test]
fn the_bar_is_drawn_on_chat_tabs_and_not_on_the_feed() {
  let mut app = chatty();
  let a = app.find_area();
  assert!(app.find.h > 0 && a.h == app.find.h, "a row of its own on a channel tab");
  assert_eq!(px(&app, a.x, a.y), theme::fg(), "a square white box even while the keys are elsewhere");
  assert_eq!(px(&app, a.right() - 1, a.bottom() - 1), theme::fg());
  assert_eq!(app.chat_area().y, a.bottom(), "the chat starts under it");
  // the feed is not a chat: no bar, and the chat takes the row back
  let top = app.chat_area().y;
  let feed = app.tab_of(crate::model::tabs::Kind::Feed).unwrap();
  app.select(feed);
  app.redraw();
  assert_eq!(app.find.h, 0);
  assert_eq!(app.chat_area().y, top - a.h);
  assert!(!(0..a.w).any(|x| px(&app, x, a.y) == theme::fg() && px(&app, x, a.bottom() - 1) == theme::fg()));
  // mentions is a chat view: it has it
  let men = app.tab_of(crate::model::tabs::Kind::Mentions).unwrap();
  app.select(men);
  app.redraw();
  assert!(app.find.h > 0);
  // a settings screen covers the chat: not drawn under it
  app.open_screen(screen::Page::Settings);
  app.redraw();
  assert_eq!(app.find.h, 0);
  crate::bench::dump(&app.canvas);
}

// the add-channel form and the emote picker cover the chat too: the bar is not left floating over them
#[test]
fn the_bar_is_not_drawn_over_the_form_or_the_picker() {
  let mut app = chatty();
  assert!(app.find.h > 0);
  app.form = Some(crate::model::chan::Form::new(None, &crate::model::chan::Spec::default()));
  app.redraw();
  assert_eq!(app.find.h, 0, "form");
  app.form = None;
  app.redraw();
  assert!(app.find.h > 0);
  app.toggle_picker();
  app.redraw();
  assert_eq!(app.find.h, 0, "picker");
}

#[test]
fn slash_gives_the_bar_the_keys_and_clicking_it_does_too() {
  let mut app = chatty();
  open(&mut app);
  assert!(app.bar_find() && app.find.on);
  app.redraw();
  let a = app.find_area();
  assert_eq!(px(&app, a.x, a.y), theme::fg(), "a white box while it has the keys");
  assert!(app.input_area().h > 0 && app.mode_line().1.is_empty(), "the message box carries on below");
  // enter hands the keys back
  app.find_key(Key::Named(NamedKey::Enter), None);
  assert!(!app.bar_find());
  app.redraw();
  assert_eq!(px(&app, a.x, a.y), theme::fg()); // white with or without the keys, like the site's
  // a click on the bar takes them
  app.pointer = (a.x + 20, a.y + 2);
  assert!(app.find_click() && app.bar_find());
  // a click on the chat is not the bar
  app.find_key(Key::Named(NamedKey::Escape), None);
  let c = app.chat_area();
  app.pointer = (c.x + 20, c.y + 2);
  assert!(!app.find_click() && !app.bar_find());
}

#[test]
fn typing_filters_live_and_esc_clears_it() {
  let mut app = chatty();
  open(&mut app);
  type_in(&mut app, "foo");
  assert_eq!(shown(&app), 2, "alice's FOOOD too: plain text ignores case");
  assert_eq!(app.find.note, "2 found");
  type_in(&mut app, "o");
  assert_eq!(shown(&app), 1, "fooo");
  // enter keeps the filter, n walks it, esc clears it and it is all back
  app.find_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(shown(&app), 1);
  assert!(app.find_on());
  assert!(app.find_clear());
  assert_eq!(shown(&app), 3);
  assert!(!app.find_on() && app.find.query.is_empty() && app.find.note.is_empty());
  // esc while typing clears too
  open(&mut app);
  type_in(&mut app, "@car");
  assert_eq!(shown(&app), 1, "@name keeps one person");
  app.find_key(Key::Named(NamedKey::Escape), None);
  assert_eq!(shown(&app), 3);
  assert!(!app.bar_find());
  // new lines respect the filter as they land
  open(&mut app);
  type_in(&mut app, "zzz");
  say(&mut app, "4", "dave", "zzz!");
  say(&mut app, "5", "erin", "no");
  assert_eq!(shown(&app), 1);
}

#[test]
fn a_regex_filters_by_pattern_and_a_broken_one_reads_as_text() {
  let mut app = chatty();
  open(&mut app);
  type_in(&mut app, "/fo+/");
  assert_eq!(shown(&app), 1, "case-sensitive: bob's foo, not FOOOD");
  type_in(&mut app, "i");
  assert_eq!(shown(&app), 2, "`/fo+/i`");
  // half-typed, then broken: read as its literal text, like the ext (no line has a `[`)
  for _ in 0..6 {
    app.find_key(Key::Named(NamedKey::Backspace), None);
  }
  type_in(&mut app, "/[/");
  assert_eq!(shown(&app), 0);
  assert_eq!(app.find.note, "no match");
  app.find_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(app.find.query, "/[/");
  app.redraw();
  assert!(app.find_clear());
  assert!(app.find.note.is_empty());
}

#[test]
fn a_regex_in_the_bar_paints_for_a_look() {
  let mut app = chatty();
  open(&mut app);
  type_in(&mut app, "/fo+/i");
  app.redraw();
  let a = app.find_area();
  let lit = |x0, x1| (a.y + 1..a.bottom() - 1).any(|y| (x0..x1).any(|x| px(&app, x, y) != theme::bg()));
  assert!(lit(a.x + 2, a.x + 80), "the query");
  assert!(lit(a.right() - 80, a.right() - 1), "the count");
  crate::bench::dump(&app.canvas);
}

// the box is a row nobody asked for: off by default, and the chat has it
#[test]
fn the_bar_is_hidden_by_default_and_the_chat_takes_the_row() {
  let mut app = quiet();
  assert!(!app.set.filter_bar);
  assert_eq!(app.find.h, 0);
  assert_eq!(app.find_area().h, 0);
  let top = app.chat_area().y;
  app.set.filter_bar = true;
  app.redraw();
  assert!(app.find.h > 0 && app.chat_area().y == top + app.find.h, "on, the row is back");
  // flipping it off takes effect at once, on the next frame
  app.set.filter_bar = false;
  app.redraw();
  assert_eq!(app.find.h, 0);
  assert_eq!(app.chat_area().y, top);
}

#[test]
fn ctrl_f_and_slash_bring_it_up_with_the_keys_and_a_kept_filter_keeps_it_there() {
  let mut app = quiet();
  let all = shown(&app);
  assert_eq!(all, 3);
  assert_eq!(app.find.h, 0);
  // ctrl-f anywhere
  app.mods = winit::keyboard::ModifiersState::CONTROL;
  app.on_key(Key::Character("f"), None);
  app.mods = winit::keyboard::ModifiersState::empty();
  app.redraw();
  assert!(app.bar_find() && app.find.h > 0, "ctrl-f shows it and gives it the keys");
  assert_eq!(app.find_area().h, app.find.h);
  // esc clears and hides it again
  app.find_key(Key::Named(NamedKey::Escape), None);
  app.redraw();
  assert!(!app.bar_find() && app.find.h == 0, "esc hides it");
  // `/` in vi normal mode; leaving with nothing typed hides it
  open(&mut app);
  app.redraw();
  assert!(app.bar_find() && app.find.h > 0, "/ shows it");
  app.find_key(Key::Named(NamedKey::Enter), None);
  app.redraw();
  assert!(!app.bar_find() && app.find.h == 0, "an empty filter leaves with the keys");
  // a kept filter stays shown, so the missing lines are explained
  open(&mut app);
  type_in(&mut app, "foo");
  app.find_key(Key::Named(NamedKey::Enter), None);
  app.redraw();
  assert!(!app.bar_find() && app.find_on());
  assert!(app.find.h > 0, "kept filter: the bar stays after the keys leave");
  assert_eq!(shown(&app), 2, "bob and alice, not carol");
  // esc clears the filter and the bar goes
  assert!(app.find_clear());
  app.redraw();
  assert_eq!(app.find.h, 0);
  assert_eq!(shown(&app), all);
}

#[test]
fn a_click_on_the_hidden_bar_finds_nothing_and_the_mentions_tab_follows_the_switch() {
  let mut app = quiet();
  app.pointer = (app.body().x + 20, app.body().y + 2);
  assert!(!app.find_click() && !app.bar_find());
  let men = app.tab_of(crate::model::tabs::Kind::Mentions).unwrap();
  app.select(men);
  app.redraw();
  assert_eq!(app.find.h, 0);
  open(&mut app);
  app.redraw();
  assert!(app.find.h > 0, "the mentions search comes up on /");
  app.find_key(Key::Named(NamedKey::Escape), None);
  app.redraw();
  assert_eq!(app.find.h, 0);
}
