// ctrl-k, headless: the box opens ready to type, asks the site's search 300ms after the last key with no login, lists the
// answer by group, the keys move and pick, a late answer is dropped, a failure says so; ctrl-k clears to the end only
// mid-line
use std::time::{Duration, Instant};

use super::screen::{Page, Target};
use super::*;
use crate::model::omni::{self, Group};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use crate::util::time::now_ms;
use serde_json::json;
use winit::keyboard::{Key, NamedKey};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn boot() -> (App, Asked) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.focused = true;
  (app, asked)
}

fn ctrl_k(app: &mut App) {
  app.mods = winit::keyboard::ModifiersState::CONTROL;
  app.on_key(Key::Character("k"), Some("k"));
  app.mods = winit::keyboard::ModifiersState::empty();
}

fn type_in(app: &mut App, words: &str) {
  for c in words.chars() {
    let s = c.to_string();
    app.on_key(Key::Character(&s), Some(&s));
  }
}

// the search asks among what was sent: (number, words)
fn asks(asked: &mut Asked) -> Vec<(u32, String)> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| if let Cmd::Social(social::Cmd::Omni { id, q }) = c { Some((id, q)) } else { None })
    .collect()
}

fn answer() -> Vec<Group> {
  let v = json!({"groups": [
    {"type": "channels", "results": [
      {"platform": "twitch", "channel": "amy", "label": "Amy", "isLive": true, "viewerCount": 1234},
      {"platform": "kick", "channel": "amyplays", "label": "AmyPlays", "isLive": false}]},
    {"type": "profiles", "results": [{"username": "amy", "displayName": "Amy"}]},
    {"type": "posts", "results": [], "degraded": true},
    {"type": "emotes", "results": [{"hash": "abc123", "name": "AmyHype", "uses": 4210}]},
    {"type": "logs", "scoped": false, "results": [], "hint": "add from:user or in:channel"}]});
  omni::parse(&v, now_ms()).unwrap()
}

fn shown(app: &App) -> Vec<String> {
  let s = app.screen.as_ref().expect("a screen is open");
  s.lines(&app.set)
    .0
    .iter()
    .map(|l| match l {
      L::Head(h) => format!("# {h}"),
      L::Row { a, b, .. } | L::Tint { a, b, .. } => format!("{a}|{b}"),
    })
    .collect()
}

// the box is open and has asked for "amy", the answer in
fn answered() -> (App, Asked) {
  let (mut app, mut asked) = boot();
  ctrl_k(&mut app);
  type_in(&mut app, "amy");
  app.omni_tick(Instant::now() + Duration::from_millis(400));
  let id = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Omni { id, res: Ok(answer()) });
  (app, asked)
}

fn picked(app: &App) -> Option<usize> {
  match app.screen.as_ref().and_then(|s| s.target()) {
    Some(Target::Omni(i)) => Some(i),
    _ => None,
  }
}

#[test]
fn ctrl_k_opens_the_box_ready_to_type_and_asks_after_a_rest_with_no_login() {
  let (mut app, mut asked) = boot();
  assert!(app.me.is_none(), "signed out");
  ctrl_k(&mut app);
  assert!(app.screen_is(Page::Omni));
  assert!(app.screen.as_ref().unwrap().typing(), "the box has the keys");
  type_in(&mut app, "am");
  app.omni_tick(Instant::now());
  assert!(asks(&mut asked).is_empty(), "300ms of rest first");
  type_in(&mut app, "y");
  assert!(app.omni.due().is_some());
  app.omni_tick(Instant::now() + Duration::from_millis(400));
  let sent = asks(&mut asked);
  assert_eq!(sent.len(), 1, "one ask for the words as typed");
  assert_eq!(sent[0].1, "amy");
}

#[test]
fn the_answer_is_listed_by_group_in_the_servers_order() {
  let (app, _) = answered();
  assert_eq!(
    shown(&app),
    [
      "# channels",
      "t #Amy|live · 1,234 watching",
      "k #AmyPlays|archived",
      "# people",
      "Amy|@amy",
      "# posts · degraded",
      "couldn't load — try again|",
      "# emotes",
      "AmyHype|4,210 uses",
      "# chat logs",
      "add from:user or in:channel|",
    ]
    .map(String::from)
  );
  assert_eq!(picked(&app), Some(0), "the top hit is picked");
}

#[test]
fn arrows_move_from_the_box_and_tab_hands_the_keys_to_the_list() {
  let (mut app, _) = answered();
  app.on_key(Key::Named(NamedKey::ArrowDown), None);
  assert_eq!(picked(&app), Some(1));
  app.on_key(Key::Named(NamedKey::ArrowDown), None);
  app.on_key(Key::Named(NamedKey::ArrowUp), None);
  assert_eq!(picked(&app), Some(1));
  // a letter in the box is text, not a move
  type_in(&mut app, "j");
  assert_eq!(picked(&app), Some(0), "typing re-asks and goes back to the top");
  assert_eq!(app.screen.as_ref().unwrap().q.text, "amyj");
  // tab leaves the box: j k g G move, / comes back
  app.on_key(Key::Named(NamedKey::Tab), None);
  assert!(!app.screen.as_ref().unwrap().typing());
}

#[test]
fn j_k_and_gg_move_in_the_list_and_slash_brings_the_box_back() {
  let (mut app, _) = answered();
  app.on_key(Key::Named(NamedKey::Tab), None);
  app.on_key(Key::Character("j"), Some("j"));
  app.on_key(Key::Character("j"), Some("j"));
  assert_eq!(picked(&app), Some(2));
  app.on_key(Key::Character("G"), Some("G"));
  assert_eq!(picked(&app), Some(3));
  app.on_key(Key::Character("g"), Some("g"));
  app.on_key(Key::Character("g"), Some("g"));
  assert_eq!(picked(&app), Some(0));
  app.on_key(Key::Character("k"), Some("k"));
  assert_eq!(picked(&app), Some(0), "stops at the first");
  app.on_key(Key::Character("/"), Some("/"));
  assert!(app.screen.as_ref().unwrap().typing());
}

#[test]
fn a_row_opens_its_page_on_heatsync_org_and_esc_is_one_rule() {
  let (mut app, _) = answered();
  let urls: Vec<String> = app.omni.rows.iter().map(|r| r.url.clone()).collect();
  assert_eq!(
    urls,
    [
      "https://heatsync.org/search/logs/twitch/amy",
      "https://heatsync.org/search/logs/kick/amyplays",
      "https://heatsync.org/profile/amy",
      "https://heatsync.org/search/emotes/abc123",
    ]
  );
  // esc in the box with words clears them and stays; from the list it goes back to the box; in an empty box it closes
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.screen_is(Page::Omni));
  assert!(app.screen.as_ref().unwrap().q.text.is_empty());
  assert!(shown(&app).is_empty(), "the results went with the words");
  app.on_key(Key::Named(NamedKey::Tab), None);
  assert!(!app.screen.as_ref().unwrap().typing());
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.screen.as_ref().unwrap().typing(), "from the list: back to the box");
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.screen.is_none(), "an empty box: esc closes");
}

#[test]
fn cmd_k_opens_the_box_like_ctrl_k() {
  let (mut app, _) = boot();
  app.mods = winit::keyboard::ModifiersState::SUPER;
  app.on_key(Key::Character("k"), Some("k"));
  app.mods = winit::keyboard::ModifiersState::empty();
  assert!(app.screen_is(Page::Omni));
}

#[test]
fn a_row_with_no_safe_link_opens_nothing_and_keeps_the_box() {
  let (mut app, _) = answered();
  app.omni.rows[0].url.clear();
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen_is(Page::Omni), "nothing to open: the box stays");
}

#[test]
fn a_late_answer_is_dropped_a_failure_says_so_an_empty_box_clears() {
  let (mut app, mut asked) = boot();
  ctrl_k(&mut app);
  type_in(&mut app, "am");
  app.omni_tick(Instant::now() + Duration::from_millis(400));
  let first = asks(&mut asked)[0].0;
  type_in(&mut app, "y");
  app.on_net(NetEvent::Omni { id: first, res: Ok(answer()) });
  assert!(!shown(&app).iter().any(|l| l.contains("Amy")), "words changed since: the old answer is nothing now");
  app.omni_tick(Instant::now() + Duration::from_millis(800));
  let second = asks(&mut asked)[0].0;
  assert_ne!(second, first);
  app.on_net(NetEvent::Omni { id: second, res: Err(429) });
  assert_eq!(shown(&app)[0], "search failed|");
  app.on_net(NetEvent::Omni { id: second, res: Ok(vec![]) });
  assert_eq!(shown(&app)[0], "no results|");
  // wiping the box clears the list and asks nothing
  for _ in 0..3 {
    app.on_key(Key::Named(NamedKey::Backspace), None);
  }
  assert!(shown(&app).is_empty());
  app.omni_tick(Instant::now() + Duration::from_secs(5));
  assert!(asks(&mut asked).is_empty());
}

#[test]
fn ctrl_k_still_clears_to_the_end_of_a_line_it_is_in_the_middle_of() {
  let (mut app, _) = boot();
  app.line.set_text("hello world".into());
  app.line.cursor = 5;
  ctrl_k(&mut app);
  assert!(app.screen.is_none(), "mid-line ctrl-k is the line's");
  assert_eq!(app.line.text, "hello");
  // at the end it has nothing to clear: it opens the box, the draft kept
  ctrl_k(&mut app);
  assert!(app.screen_is(Page::Omni));
  assert_eq!(app.line.text, "hello");
}

// the box drawn: the typed words, the groups, the picked row. HSC_DUMP=$d/x.ppm ... cargo test --release the_search_box_is_drawn
#[test]
fn the_search_box_is_drawn() {
  let (mut app, _) = answered();
  app.on_key(Key::Named(NamedKey::ArrowDown), None);
  app.redraw();
  crate::bench::dump(&app.canvas);
  assert_eq!(picked(&app), Some(1));
}
