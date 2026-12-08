// the picker reopens where it was left: tab, text (picked, so typing starts over), pick and scroll. in memory only

use super::*;
use crate::model::picker::Tab;
use crate::net::Cmd;
use winit::keyboard::{Key, NamedKey};

fn boot() -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.toggle_picker();
  app
}

fn type_str(app: &mut App, s: &'static str) {
  for ch in s.char_indices() {
    let c = &s[ch.0..ch.0 + ch.1.len_utf8()];
    app.picker_key(Key::Character(c), Some(c));
  }
}

fn query(app: &App) -> String {
  app.picker.as_ref().map(|p| p.query.clone()).unwrap_or_default()
}

fn reopen(app: &mut App) {
  app.toggle_picker();
  assert!(app.picker.is_none(), "closed");
  app.toggle_picker();
  assert!(app.picker.is_some(), "open");
}

#[test]
fn a_first_open_is_empty() {
  let app = boot();
  let p = app.picker.as_ref().unwrap();
  assert_eq!((p.tab, p.query.as_str(), p.sel_all, p.scroll), (Tab::Emotes, "", false, 0));
}

#[test]
fn reopening_brings_the_text_back_picked_and_typing_replaces_it() {
  let mut app = boot();
  type_str(&mut app, "kap");
  reopen(&mut app);
  assert_eq!(query(&app), "kap");
  assert!(app.picker.as_ref().unwrap().sel_all, "picked, so the next key starts over");
  type_str(&mut app, "x");
  assert_eq!(query(&app), "x");
  assert!(!app.picker.as_ref().unwrap().sel_all);
  type_str(&mut app, "y");
  assert_eq!(query(&app), "xy", "only the first key replaces");
}

#[test]
fn backspace_on_the_picked_text_clears_it() {
  let mut app = boot();
  type_str(&mut app, "kap");
  reopen(&mut app);
  app.picker_key(Key::Named(NamedKey::Backspace), None);
  assert_eq!(query(&app), "");
  reopen(&mut app);
  assert_eq!(query(&app), "", "what was cleared stays cleared");
}

#[test]
fn escape_in_the_box_is_the_clear() {
  let mut app = boot();
  type_str(&mut app, "kap");
  app.picker_key(Key::Named(NamedKey::Escape), None);
  assert_eq!(query(&app), "");
  assert!(app.picker.is_some(), "the first escape only clears");
  reopen(&mut app);
  assert_eq!(query(&app), "");
  assert!(!app.picker.as_ref().unwrap().sel_all);
}

#[test]
fn the_tab_the_text_and_the_scroll_come_back() {
  let mut app = boot();
  app.picker_tab(Some(Tab::Emoji));
  let g = app.picker_geo();
  app.picker.as_mut().unwrap().scroll_by(600, g.m, g.grid.h);
  let (sel, scroll) = {
    let p = app.picker.as_mut().unwrap();
    p.sel = p.len() / 3;
    p.scroll = p.scroll.max(1);
    (p.sel, p.scroll)
  };
  assert!(scroll > 1 && sel > 0, "the emoji list is long enough to scroll");
  reopen(&mut app);
  let p = app.picker.as_ref().unwrap();
  assert_eq!(p.tab, Tab::Emoji);
  assert_eq!((p.sel, p.scroll), (sel, scroll));
  // the other tab kept its own text
  app.picker_tab(Some(Tab::Emotes));
  assert_eq!(query(&app), "");
}

#[test]
fn a_pick_keeps_the_text() {
  let mut app = boot();
  app.picker_tab(Some(Tab::Emoji));
  type_str(&mut app, "smile");
  app.picker_key(Key::Named(NamedKey::Enter), None);
  assert!(app.picker.is_none(), "an unshifted pick closes the picker");
  app.toggle_picker();
  assert_eq!(app.picker.as_ref().unwrap().tab, Tab::Emoji);
  assert_eq!(query(&app), "smile");
  assert!(app.picker.as_ref().unwrap().len() > 0, "the restored results are there to arrow through");
}

#[test]
fn every_tab_keeps_its_own_text() {
  let mut app = boot();
  type_str(&mut app, "pog");
  app.picker_tab(Some(Tab::Emoji));
  type_str(&mut app, "cat");
  reopen(&mut app);
  assert_eq!((app.picker.as_ref().unwrap().tab, query(&app).as_str()), (Tab::Emoji, "cat"));
  app.picker_tab(Some(Tab::Emotes));
  assert_eq!(query(&app), "pog");
}

#[test]
fn the_gifs_tab_comes_back_asking() {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.resized(720, 400);
  app.toggle_picker();
  app.picker_tab(Some(Tab::Gifs));
  type_str(&mut app, "cat");
  while asked.try_recv().is_ok() {}
  reopen(&mut app);
  assert_eq!((app.picker.as_ref().unwrap().tab, query(&app).as_str()), (Tab::Gifs, "cat"));
  let cmds: Vec<Cmd> = std::iter::from_fn(|| asked.try_recv().ok()).collect();
  assert!(
    cmds.iter().any(|c| matches!(c, Cmd::Social(crate::net::social::Cmd::Gifs { q, .. }) if &**q == "cat")),
    "the tab is entered, not just shown: it asks for the box's words"
  );
}

#[test]
fn nothing_is_written_to_disk() {
  let at = |f: &str| std::fs::read_to_string(format!("{}/src/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
  assert!(!at("model/picker/memory.rs").contains("store::"), "kept in memory only");
}
