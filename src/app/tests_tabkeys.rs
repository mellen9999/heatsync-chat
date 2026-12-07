// the tab's menu (edit, remove) and its edit panel, from the keyboard alone: alt-m opens the menu of the tab you
// are on, j k enter pick, esc backs out; in the panel tab walks the fields and the buttons

use super::*;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn boot() -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into(), "xqc".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(640, 400);
  app.relayout_body();
  let i = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(i);
  for _ in 0..3 {
    app.redraw();
  }
  app
}

fn key(app: &mut App, k: Key<&'static str>) {
  app.on_key(k, None);
}

fn alt_m(app: &mut App) {
  app.mods = ModifiersState::ALT;
  key(app, Key::Character("m"));
  app.mods = ModifiersState::empty();
}

#[test]
fn alt_m_opens_the_menu_and_enter_on_edit_opens_the_panel() {
  let mut app = boot();
  assert!(app.tab_menu().is_none());
  alt_m(&mut app);
  let m = app.tab_menu().expect("alt-m opens the menu of the tab you are on");
  assert_eq!(m.labels(), ["edit", "watch", "remove"]);
  key(&mut app, Key::Named(NamedKey::Enter));
  let f = app.form.as_ref().expect("edit opens the panel");
  assert_eq!(app.form_tab(), Some(app.active));
  // tab walks every field and every button, round to the start; esc backs out
  let n = 3 + f.acts.len();
  let mut seen = std::collections::HashSet::new();
  for _ in 0..n {
    seen.insert(app.form.as_ref().unwrap().focus);
    key(&mut app, Key::Named(NamedKey::Tab));
  }
  assert_eq!(seen.len(), n, "every field and button is reached");
  assert_eq!(app.form.as_ref().unwrap().focus, 0);
  key(&mut app, Key::Named(NamedKey::Escape));
  assert!(app.form.is_none(), "esc backs out");
}

#[test]
fn the_menu_removes_the_tab_at_once_and_esc_closes_it_untouched() {
  let mut app = boot();
  alt_m(&mut app);
  key(&mut app, Key::Named(NamedKey::Escape));
  assert!(app.tab_menu().is_none());
  assert!(app.tabs.iter().any(|t| &*t.name == "forsen"), "esc changed nothing");
  alt_m(&mut app);
  key(&mut app, Key::Character("j"));
  key(&mut app, Key::Character("j"));
  key(&mut app, Key::Named(NamedKey::Enter));
  assert!(!app.tabs.iter().any(|t| &*t.name == "forsen"), "remove is instant");
}

#[test]
fn a_built_in_tab_offers_hide_and_a_tab_with_no_feed_offers_nothing() {
  let mut app = boot();
  let i = app.tab_of(Kind::Mentions).unwrap();
  app.select(i);
  alt_m(&mut app);
  assert_eq!(app.tab_menu().unwrap().labels(), ["hide"]);
  key(&mut app, Key::Named(NamedKey::Escape));
  let (net, _asked) = Net::tap();
  let mut flood = App::new(net, Vec::new(), true);
  let f = flood.tabs.iter().position(|t| t.name.as_ref() == "flood").unwrap();
  flood.select(f);
  alt_m(&mut flood);
  assert!(flood.tab_menu().is_none(), "no feed, no menu");
}
