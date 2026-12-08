// visual mode: v on a picked line starts a stretch, j k (with a count) g G stretch it, o swaps its ends, y copies
// the lines, a their permalinks, m mutes their authors, esc or v leaves (the ext's row-vim.js)
use super::*;
use crate::model::filter;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::Cmd;
use crate::util::time::now_ms;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let f = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(f);
  for (i, who) in ["ann", "bob", "ann", "cy"].iter().enumerate() {
    let mut m = Message::system(i as i64 + 1, Platform::Twitch, "");
    (m.kind, m.login, m.nick, m.body) = (MsgKind::Chat, (*who).into(), (*who).into(), format!("say {}", i + 1).into());
    (m.id, m.ts) = (format!("m{}", i + 1).into(), now_ms());
    app.tabs[f].view.push(m);
  }
  // alt-r: the newest line is picked, no vi needed
  app.mods = ModifiersState::ALT;
  app.on_key(Key::Character("r"), Some("r"));
  app.mods = ModifiersState::empty();
  (app, rx)
}

fn press(app: &mut App, k: &'static str) {
  app.on_key(Key::Character(k), Some(k));
}

fn lines(app: &mut App) -> Vec<String> {
  app.tabs[app.active].view.visual_lines().iter().map(|m| m.body.to_string()).collect()
}

fn copies(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(String, String)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Copy { text, done } => Some((text, done)),
      _ => None,
    })
    .collect()
}

#[test]
fn v_starts_a_stretch_and_j_k_count_g_stretch_it() {
  let (mut app, _rx) = boot();
  press(&mut app, "v");
  assert!(app.tabs[app.active].view.visual_on());
  assert_eq!(lines(&mut app), ["say 4"]);
  press(&mut app, "k");
  assert_eq!(lines(&mut app), ["say 3", "say 4"]);
  // a count: 2k reaches two lines further
  press(&mut app, "2");
  press(&mut app, "k");
  assert_eq!(lines(&mut app), ["say 1", "say 2", "say 3", "say 4"]);
  press(&mut app, "j");
  assert_eq!(lines(&mut app), ["say 2", "say 3", "say 4"]);
  // g goes to the oldest line, G back to the newest (a stretch of one)
  press(&mut app, "g");
  assert_eq!(lines(&mut app).len(), 4);
  press(&mut app, "G");
  assert_eq!(lines(&mut app), ["say 4"]);
}

#[test]
fn o_swaps_the_ends_and_the_stretch_stays() {
  let (mut app, _rx) = boot();
  press(&mut app, "v");
  press(&mut app, "k");
  press(&mut app, "o");
  assert_eq!(lines(&mut app), ["say 3", "say 4"]);
  // the cursor is the old anchor now: k pulls it onto the old cursor line, a stretch of one
  press(&mut app, "k");
  assert_eq!(lines(&mut app), ["say 3"]);
}

// a stretch is drawn: the cursor line reversed, the lines between boxed.
// HSC_DUMP=$d/x.ppm ... cargo test -j2 --release a_stretch_is_drawn
#[test]
fn a_stretch_is_drawn() {
  let (mut app, _rx) = boot();
  press(&mut app, "v");
  press(&mut app, "2");
  press(&mut app, "k");
  assert_eq!(lines(&mut app).len(), 3);
  app.redraw();
  crate::bench::dump(&app.canvas);
  // the same lines and the box state agree: three lines picked, the stretch painted as one pick
  assert!(app.tabs[app.active].view.picked(), "the lines between are a pick");
}

#[test]
fn y_copies_the_lines_and_a_their_permalinks_then_the_stretch_is_over() {
  let (mut app, mut rx) = boot();
  press(&mut app, "v");
  press(&mut app, "2");
  press(&mut app, "k");
  press(&mut app, "y");
  let got = copies(&mut rx);
  assert_eq!(got.len(), 1);
  assert_eq!(got[0].0.lines().count(), 3, "{:?}", got[0].0);
  assert!(got[0].0.contains("say 2") && got[0].0.ends_with("say 4") && got[0].1 == "copied 3 lines");
  assert!(!app.tabs[app.active].view.visual_on());
  assert!(app.selecting(), "the cursor line stays picked");
  // links: one per line that has a public log page
  press(&mut app, "v");
  press(&mut app, "k");
  press(&mut app, "a");
  let got = copies(&mut rx);
  assert_eq!(got.len(), 1);
  let links: Vec<&str> = got[0].0.lines().collect();
  assert_eq!(links.len(), 2, "{got:?}");
  assert!(links.iter().all(|l| l.starts_with("https://heatsync.org/search/logs/twitch/forsen/")));
  assert!(links[0].ends_with("?m=m1") && links[1].ends_with("?m=m2"));
  assert_eq!(got[0].1, "copied 2 links");
}

#[test]
fn m_mutes_each_author_once_and_never_unmutes() {
  filter::edit(|f| *f = Default::default());
  let (mut app, _rx) = boot();
  let was = |who: &str| filter::with(|f| f.muted(&filter::ukey(Some(Platform::Twitch), who), now_ms()));
  press(&mut app, "v");
  press(&mut app, "3");
  press(&mut app, "k");
  assert_eq!(lines(&mut app).len(), 4);
  press(&mut app, "m");
  assert!(was("ann") && was("bob") && was("cy"));
  assert!(!app.tabs[app.active].view.visual_on());
  // a second pass finds nobody new to mute
  press(&mut app, "v");
  press(&mut app, "k");
  press(&mut app, "m");
  assert!(was("cy") && was("ann"), "still muted");
  filter::edit(|f| *f = Default::default());
}

#[test]
fn esc_leaves_the_stretch_first_and_the_pick_second() {
  let (mut app, _rx) = boot();
  press(&mut app, "v");
  press(&mut app, "k");
  // a stray letter is swallowed, it never reaches the box
  press(&mut app, "z");
  assert_eq!(app.line.text, "");
  assert!(app.tabs[app.active].view.visual_on());
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(!app.tabs[app.active].view.visual_on() && app.selecting());
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(!app.selecting());
  // v on v leaves, too
  let (mut app, _rx) = boot();
  press(&mut app, "v");
  press(&mut app, "v");
  assert!(!app.tabs[app.active].view.visual_on() && app.selecting());
}
