// the font picker, headless: the settings font row opens the installed families, the keys and the pointer move and pick,
// and a pick is asked of the lookup exactly as `/font name` is
use super::screen::{Page, Target};
use super::*;
use crate::net::Cmd;
use tokio::sync::mpsc::UnboundedReceiver;
use winit::keyboard::{Key, NamedKey};

fn app() -> (App, UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["aaa".into()], false);
  app.set = Settings::default();
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(640, 400);
  (app, rx)
}

fn asked(rx: &mut UnboundedReceiver<Cmd>) -> Vec<Box<str>> {
  std::iter::from_fn(|| rx.try_recv().ok()).filter_map(|c| if let Cmd::Font(n) = c { Some(n) } else { None }).collect()
}

// the picker on screen over a made-up list (the real list is this computer's)
fn open(a: &mut App, names: &[&str]) {
  a.open_screen(Page::Fonts);
  let s = a.screen.as_mut().unwrap();
  s.fonts = names.iter().map(|n| n.to_string()).collect();
}

fn key(a: &mut App, k: &'static str) {
  a.screen_key(Key::Character(k), Some(k));
}

fn shown(a: &App) -> Vec<String> {
  let (lines, _) = a.screen.as_ref().unwrap().lines(&a.set);
  lines
    .iter()
    .filter_map(|l| match l {
      crate::ui::sheet::L::Row { a, pill, .. } => Some(format!("{a}|{}", if pill.is_some() { "on" } else { "" })),
      _ => None,
    })
    .collect()
}

#[test]
fn the_font_row_opens_the_families_the_system_has_with_the_default_first() {
  let (mut a, _rx) = app();
  a.open_screen(Page::Settings);
  let at = {
    let (_, targets) = a.screen.as_ref().unwrap().lines(&a.set);
    targets.iter().position(|t| matches!(t, Target::Def(d) if d.id == "font_family")).unwrap()
  };
  a.screen.as_mut().unwrap().st.at = at;
  a.screen_pick(None);
  assert!(a.screen_is(Page::Fonts), "enter opens the picker, not a typed command");
  assert_eq!(a.line.text, "", "nothing typed into the bar");
  let s = a.screen.as_ref().unwrap();
  assert!(s.fonts.windows(2).all(|w| w[0].to_lowercase() < w[1].to_lowercase()), "sorted, each once");
  let rows = shown(&a);
  assert_eq!(rows[0], "system monospace|on", "the default leads, marked while it is the font");
  assert_eq!(rows.len(), a.screen.as_ref().unwrap().fonts.len() + 1);
}

#[test]
fn j_k_and_enter_pick_a_family_the_way_font_does() {
  let (mut a, mut rx) = app();
  open(&mut a, &["DejaVu Sans Mono", "Fira Code", "Terminus"]);
  assert_eq!(a.screen.as_ref().unwrap().st.at, 0);
  key(&mut a, "j");
  key(&mut a, "j");
  a.screen_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(asked(&mut rx), ["Fira Code".into()], "asked of the lookup like /font");
  assert_eq!(a.set.font_family.as_str(), "Fira Code");
  assert!(a.screen_is(Page::Fonts), "the screen stays so the next can be tried");
  assert_eq!(shown(&a)[2], "Fira Code|on", "the mark moves");
  assert_eq!(shown(&a)[0], "system monospace|");
  // the first row goes back to the default
  key(&mut a, "g");
  key(&mut a, "g");
  a.screen_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(a.set.font_family.as_str(), "");
  assert_eq!(shown(&a)[0], "system monospace|on");
}

#[test]
fn the_filter_keeps_families_with_every_word_and_the_pick_lands_on_the_right_one() {
  let (mut a, mut rx) = app();
  open(&mut a, &["DejaVu Sans", "DejaVu Sans Mono", "Fira Code", "Terminus"]);
  key(&mut a, "/");
  assert!(a.screen.as_ref().unwrap().typing());
  for c in "mono dej".chars() {
    a.screen.as_mut().unwrap().query_mut().insert(&c.to_string());
  }
  assert_eq!(shown(&a), ["DejaVu Sans Mono|"], "the default hides while filtering, words in any order");
  a.screen_key(Key::Named(NamedKey::Enter), None);
  a.screen_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(asked(&mut rx), ["DejaVu Sans Mono".into()], "the place in the full list, not in the filtered one");
}

#[test]
fn a_picked_row_the_lookup_refuses_is_taken_back() {
  let (mut a, mut rx) = app();
  open(&mut a, &["Fira Code", "Terminus"]);
  a.screen.as_mut().unwrap().st.at = 2;
  a.screen_pick(None);
  assert_eq!(asked(&mut rx), ["Terminus".into()]);
  a.font_found("Terminus".into(), Err("no font family called Terminus is installed".into()));
  assert_eq!(a.set.font_family.as_str(), "", "the failed name goes, the working font stays");
  assert_eq!(shown(&a)[0], "system monospace|on");
}

#[test]
fn a_family_in_use_is_where_the_cursor_starts() {
  let (mut a, _rx) = app();
  a.set.font_family.set("Fira Code");
  a.open_screen(Page::Fonts);
  a.screen.as_mut().unwrap().fonts = vec!["Fira Code".into(), "Terminus".into()];
  let (lines, _) = a.screen.as_ref().unwrap().lines(&a.set);
  assert!(matches!(&lines[1], crate::ui::sheet::L::Row { pill: Some(true), .. }));
}

#[test]
fn a_filter_that_keeps_nothing_says_so_on_a_row_that_cannot_be_picked() {
  let (mut a, mut rx) = app();
  open(&mut a, &["Fira Code", "Terminus"]);
  key(&mut a, "/");
  for c in ["z", "z", "z"] {
    key(&mut a, c);
  }
  assert_eq!(shown(&a), ["no fonts match|"]);
  a.screen_key(Key::Named(NamedKey::Enter), None);
  assert!(asked(&mut rx).is_empty(), "the notice is not a family");
}
