// a tab in a window of its own: it leaves the main window's bar, the window has its own box, size and scroll over the
// same connection and settings, and closing it (or alt-o in it) puts the tab back. and what a screen reader is told:
// new lines, once, to the window that shows their tab, by the setting. no os window here: a pop is made by hand with
// no handle, and the swap that runs its events is the one the real windows use
use super::*;
use crate::a11y::tree::{self, Target};
use crate::model::message::Kind as MsgKind;
use crate::model::message::{Message, flag};
use crate::model::popwin::Geo;
use crate::model::settings::SrAnnounce;
use win::{Pop, Win};
use winit::keyboard::{Key, ModifiersState};

fn boot() -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(640, 400);
  app.relayout_body();
  let i = tab(&app, "fo_one");
  app.select(i);
  for _ in 0..3 {
    app.redraw();
  }
  app
}

fn tab(app: &App, name: &str) -> usize {
  app.tabs.iter().position(|t| &*t.name == name).unwrap()
}

// the pop-out the loop would make, minus the window
fn pop(app: &mut App, name: &str) -> usize {
  let i = tab(app, name);
  let (uid, key) = (app.tabs[i].uid, tabs::spec_of(&app.tabs[i]).line());
  let mut w = Win::blank();
  w.canvas.resize(300, 300);
  w.mode = Mode::Insert;
  app.pops.push(Pop { id: None, uid, key, other: Some(w), geo: Geo::first(), closing: false });
  let p = app.pops.len() - 1;
  assert!(app.enter_pop(p));
  app.resized(300, 300);
  app.leave_pop();
  app.fix_active();
  p
}

fn chat(who: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), Platform::Twitch, "");
  (m.kind, m.login, m.nick, m.body) = (MsgKind::Chat, who.into(), who.into(), body.into());
  m
}

fn say(app: &mut App, room: &str, m: Message) {
  app.on_chat(room, Chat::Msg(m));
}

fn alt_o(app: &mut App) {
  app.mods = ModifiersState::ALT;
  app.on_key(Key::Character("o"), None);
  app.mods = ModifiersState::empty();
}

#[test]
fn a_popped_tab_leaves_the_main_bar_and_the_main_window_moves_on() {
  let mut app = boot();
  let (fo_one, x_q) = (tab(&app, "fo_one"), tab(&app, "x_q"));
  assert_eq!(app.active, fo_one);
  pop(&mut app, "fo_one");
  assert!(app.is_popped(fo_one) && !app.visible(fo_one), "the main window no longer lists it");
  assert_eq!(app.active, x_q, "the main window left the tab that went out");
  app.bar_dirty = true;
  app.redraw();
  assert!(!app.bar_map.contains(&fo_one) && app.bar_map.contains(&x_q));
}

#[test]
fn the_popped_window_has_its_own_box_one_tab_no_bar_and_cannot_leave_it() {
  let mut app = boot();
  let fo_one = tab(&app, "fo_one");
  pop(&mut app, "fo_one");
  app.line.insert("main draft");
  assert!(app.enter_pop(0));
  assert_eq!(app.active, fo_one);
  assert!(app.line.text.is_empty(), "the popped window's box starts empty and is its own");
  assert_eq!(app.bar().h + app.bar().w, 0, "no tab bar in it");
  assert_eq!((0..app.tabs.len()).filter(|&i| app.visible(i)).collect::<Vec<_>>(), [fo_one]);
  app.line.insert("pop draft");
  app.select(tab(&app, "x_q"));
  assert_eq!(app.active, fo_one, "a popped window holds its one tab");
  app.leave_pop();
  assert_eq!(app.line.text, "main draft", "the main box was not touched");
  assert_eq!(app.pops[0].other.as_ref().unwrap().line.text, "pop draft", "the popped box is kept for its next event");
  assert_eq!(app.tabs[app.active].name.as_ref(), "x_q");
  assert!(app.cur.is_none());
}

#[test]
fn lines_for_the_popped_tab_still_arrive_and_its_window_draws_them() {
  let mut app = boot();
  pop(&mut app, "fo_one");
  say(&mut app, "fo_one", chat("ann", "hello popped window"));
  let i = tab(&app, "fo_one");
  assert_eq!(app.tabs[i].view.msgs().count(), 1, "one connection, one view of the room");
  assert!(app.enter_pop(0));
  app.canvas.fill(app.canvas.bounds(), crate::ui::theme::bg());
  let blank = app.canvas.px.clone();
  app.damage.expose = true;
  app.redraw();
  assert_ne!(app.canvas.px, blank, "the popped window's canvas shows the room");
  assert_eq!(app.canvas.w, 300, "at its own size");
  app.leave_pop();
}

#[test]
fn closing_the_window_or_alt_o_in_it_brings_the_tab_back_and_remembers_the_window() {
  let mut app = boot();
  let fo_one = tab(&app, "fo_one");
  pop(&mut app, "fo_one");
  app.pops[0].geo = Geo { x: Some(40), y: Some(50), w: 500, h: 700 };
  // alt-o in the popped window closes it
  assert!(app.enter_pop(0));
  alt_o(&mut app);
  app.leave_pop();
  assert!(app.pops[0].closing);
  app.reap_pops();
  assert!(app.pops.is_empty() && app.visible(fo_one), "the tab is in the main bar again");
  assert_eq!(app.active, fo_one, "and open");
  let key = tabs::spec_of(&app.tabs[fo_one]).line();
  assert_eq!(crate::model::popwin::Book::load().get(&key), Some(Geo { x: Some(40), y: Some(50), w: 500, h: 700 }));
}

#[test]
fn a_tab_removed_while_popped_takes_its_window_with_it() {
  let mut app = boot();
  pop(&mut app, "fo_one");
  let i = tab(&app, "fo_one");
  app.tabs.remove(i);
  app.fix_active();
  app.reap_pops();
  assert!(app.pops.is_empty());
}

#[test]
fn the_edit_panel_offers_popout_and_alt_o_asks_for_it_on_the_open_tab() {
  let mut app = boot();
  let i = tab(&app, "fo_one");
  assert!(app.form_acts(i).iter().any(|a| a.0 == crate::model::chan::Act::Popout), "the edit panel has it");
  app.open_form(Some(i));
  let at = app.form.as_ref().unwrap().acts.iter().position(|a| a.0 == crate::model::chan::Act::Popout).unwrap();
  app.form.as_mut().unwrap().go(crate::model::chan::Stop::Act(at));
  app.form_act();
  assert_eq!(app.pop_ask, Some(app.tabs[i].uid));
  app.pop_ask = None;
  alt_o(&mut app);
  assert_eq!(app.pop_ask, Some(app.tabs[i].uid), "alt-o on the open tab");
  // not offered inside a popped window
  pop(&mut app, "fo_one");
  assert!(app.enter_pop(0));
  assert!(!app.form_acts(app.active).iter().any(|a| a.0 == crate::model::chan::Act::Popout));
  app.leave_pop();
}

#[test]
fn a_look_change_in_one_window_repaints_the_other() {
  let mut app = boot();
  pop(&mut app, "fo_one");
  app.redraw();
  let seen = app.seen_look;
  app.relayout_all();
  assert_ne!(app.look_gen, seen, "a zoom or theme change marks every window stale");
  app.damage.expose = false;
  app.redraw();
  assert_eq!(app.seen_look, app.look_gen);
  assert!(app.pops[0].other.as_ref().unwrap().seen_look != app.look_gen, "the popped window has not drawn it yet");
}

// ---- what a screen reader is told

fn reader(app: &mut App) {
  app.voice.connected(true);
  for p in &mut app.pops {
    p.other.as_mut().unwrap().voice.connected(true);
  }
  app.ax_seed();
}

fn heard(app: &mut App, w: ax::Where) -> String {
  app.ax_hear();
  app.ax_win(w).map(|v| v.said.clone()).unwrap_or_default().trim_end_matches('\u{200b}').to_owned()
}

#[test]
fn every_new_line_is_said_once_to_the_window_that_shows_it_and_history_is_not_news() {
  let mut app = boot();
  reader(&mut app);
  assert_eq!(app.set.sr_announce, SrAnnounce::All, "the site's default");
  say(&mut app, "fo_one", chat("ann", "hi chat"));
  say(&mut app, "x_q", chat("bob", "other tab"));
  assert_eq!(heard(&mut app, ax::Where::Main), "ann: hi chat", "the open tab only: the other tab is not on screen");
  assert_eq!(heard(&mut app, ax::Where::Main), "ann: hi chat", "and nothing new is nothing said again");
  let mut old = chat("cat", "from before");
  old.flags |= flag::HISTORY;
  say(&mut app, "fo_one", old);
  app.voice.said.clear();
  assert_eq!(heard(&mut app, ax::Where::Main), "", "a backfill is not read out");
}

#[test]
fn a_mention_in_another_tab_is_said_and_a_popped_tab_speaks_through_its_own_window() {
  let mut app = boot();
  pop(&mut app, "x_q");
  reader(&mut app);
  let mut ping = chat("boss", "look at this @me");
  ping.flags |= flag::ALERT;
  say(&mut app, "fo_one", chat("ann", "plain"));
  say(&mut app, "x_q", chat("bob", "in the popped window"));
  say(&mut app, "x_q", ping);
  let main = heard(&mut app, ax::Where::Main);
  assert_eq!(main, "ann: plain");
  let popped = heard(&mut app, ax::Where::Pop(0));
  assert_eq!(popped, "bob: in the popped window\nboss mentioned you: look at this @me");
}

#[test]
fn mentions_only_says_pings_and_whispers_and_off_says_nothing() {
  let mut app = boot();
  reader(&mut app);
  app.set.sr_announce = SrAnnounce::Mentions;
  let mut ping = chat("boss", "hey @me");
  ping.flags |= flag::ALERT;
  say(&mut app, "fo_one", chat("ann", "plain"));
  say(&mut app, "fo_one", ping);
  assert_eq!(heard(&mut app, ax::Where::Main), "boss mentioned you: hey @me");
  app.set.sr_announce = SrAnnounce::Off;
  let mut ping = chat("boss", "again @me");
  ping.flags |= flag::ALERT;
  say(&mut app, "fo_one", ping);
  app.voice.said.clear();
  assert_eq!(heard(&mut app, ax::Where::Main), "", "off is off");
}

#[test]
fn nothing_is_built_or_heard_while_no_reader_is_connected() {
  let mut app = boot();
  say(&mut app, "fo_one", chat("ann", "hello"));
  app.ax_tick();
  assert!(app.voice.said.is_empty() && app.ax_due().is_none());
  assert!(app.ax_seen.is_empty(), "no cursors kept either");
}

#[test]
fn the_tree_hands_over_the_open_tabs_lines_with_who_said_what_and_the_typed_text() {
  let mut app = boot();
  say(&mut app, "fo_one", chat("ann", "first"));
  say(&mut app, "fo_one", chat("bob", "second"));
  app.line.insert("draft");
  let (snap, sig) = app.ax_snapshot(ax::Where::Main).unwrap();
  assert_eq!(snap.log, "fo_one");
  assert_eq!(snap.rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["ann: first", "bob: second"]);
  assert_eq!(snap.typed, "draft");
  assert_eq!(snap.tabs.iter().map(|t| t.0.as_str()).filter(|n| *n == "fo_one" || *n == "x_q").count(), 2);
  assert!(snap.tabs.iter().any(|t| t.0 == "fo_one" && t.1), "the open tab is marked");
  let (_, again) = app.ax_snapshot(ax::Where::Main).unwrap();
  assert_eq!(sig, again, "an unchanged window is not sent twice");
  say(&mut app, "fo_one", chat("cat", "third"));
  assert_ne!(sig, app.ax_snapshot(ax::Where::Main).unwrap().1);
  // a popped window has its own box and no tab list
  pop(&mut app, "x_q");
  app.pops[0].other.as_mut().unwrap().line.insert("pop draft");
  let (p, _) = app.ax_snapshot(ax::Where::Pop(0)).unwrap();
  assert_eq!((p.log.as_str(), p.typed.as_str(), p.tabs.len()), ("x_q", "pop draft", 0));
  assert_eq!(tree::target(tree::row_id(5)), Some(Target::Row(5)));
}
