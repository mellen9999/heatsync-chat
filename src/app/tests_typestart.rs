// two opt-in switches for vi normal mode with the input bar hidden: `type_start` (a printable key opens the box with
// that key typed, no `i` first) and `hjkl_tabs` (j l next tab, k h previous, like the terminal app)

use super::*;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn boot(type_start: bool, hjkl_tabs: bool) -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into(), "xqc".into(), "nl_kripp".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(640, 400);
  app.relayout_body();
  app.set.vi = true;
  app.set.auto_hide = true;
  app.set.type_start = type_start;
  app.set.hjkl_tabs = hjkl_tabs;
  app.mode = Mode::Normal;
  let i = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(i);
  for _ in 0..3 {
    app.redraw();
  }
  app
}

fn press(app: &mut App, c: &'static str) {
  app.on_key(Key::Character(c), Some(c));
}

fn name(app: &App) -> String {
  app.tabs[app.active].name.to_string()
}

#[test]
fn off_by_default_a_letter_is_a_vim_key_and_j_walks_the_history() {
  let mut app = boot(false, false);
  assert!(app.hidden());
  press(&mut app, "x");
  assert_eq!(app.mode, Mode::Normal, "x on an empty box is vim's delete, not typing");
  assert!(app.line.text.is_empty());
  let before = name(&app);
  press(&mut app, "j");
  assert_eq!(name(&app), before, "j is the history, not a tab");
}

#[test]
fn type_start_opens_the_box_with_the_key_that_opened_it() {
  let mut app = boot(true, false);
  assert!(app.hidden());
  press(&mut app, "h");
  assert_eq!(app.mode, Mode::Insert);
  assert_eq!(app.line.text, "h");
  press(&mut app, "i");
  assert_eq!(app.line.text, "hi");
  assert!(!app.hidden());
}

#[test]
fn type_start_leaves_space_the_leader_and_ctrl_chords_alone() {
  let mut app = boot(true, false);
  app.on_key(Key::Named(NamedKey::Space), None);
  assert_eq!(app.mode, Mode::Normal, "space arms the chat leader");
  assert_eq!(app.mode_line().1, "space");
  press(&mut app, "]");
  assert_eq!(name(&app), "xqc", "space then ] is still the next tab");
  assert_eq!(app.mode, Mode::Normal);
  app.mods = ModifiersState::CONTROL;
  press(&mut app, "d");
  app.mods = ModifiersState::empty();
  assert_eq!(app.mode, Mode::Normal, "ctrl-d scrolls, it does not type");
  assert!(app.line.text.is_empty());
}

#[test]
fn type_start_does_nothing_once_the_box_holds_text() {
  let mut app = boot(true, false);
  app.line.insert("hey");
  Vi::settle(&mut app.line);
  assert!(!app.hidden());
  press(&mut app, "x");
  assert_eq!(app.mode, Mode::Normal);
  assert_eq!(app.line.text, "he", "with text in the box a letter is a vim key again");
}

#[test]
fn hjkl_walk_the_tabs_when_the_box_is_empty() {
  let mut app = boot(false, true);
  assert_eq!(name(&app), "forsen");
  press(&mut app, "j");
  assert_eq!(name(&app), "xqc");
  press(&mut app, "l");
  assert_eq!(name(&app), "nl_kripp");
  press(&mut app, "k");
  assert_eq!(name(&app), "xqc");
  press(&mut app, "h");
  assert_eq!(name(&app), "forsen");
  assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn hjkl_are_vim_motions_again_with_text_in_the_box() {
  let mut app = boot(false, true);
  app.line.insert("hey you");
  Vi::settle(&mut app.line);
  let before = name(&app);
  press(&mut app, "h");
  press(&mut app, "j");
  press(&mut app, "k");
  press(&mut app, "l");
  assert_eq!(name(&app), before);
  assert_eq!(app.line.text, "hey you");
}

#[test]
fn with_both_on_hjkl_are_tabs_and_every_other_letter_starts_the_message() {
  let mut app = boot(true, true);
  press(&mut app, "j");
  assert_eq!(name(&app), "xqc");
  assert_eq!(app.mode, Mode::Normal, "j is a tab, it never starts a message");
  press(&mut app, "y");
  assert_eq!(app.mode, Mode::Insert);
  assert_eq!(app.line.text, "y");
  // inside the message h j k l are letters again
  press(&mut app, "k");
  assert_eq!(app.line.text, "yk");
  assert_eq!(name(&app), "xqc");
}
