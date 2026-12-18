// picking text with the pointer and keys, end to end: a press that stays a click, a drag across lines, a double and
// a triple click, the box's mouse and key selection, ctrl+c / x / v, the primary selection, and the right-click menus.
// HSC_DUMP=$d/x.ppm ... cargo test -j2 --release headless_select_screenshot
use super::*;
use crate::app::pop::Act;
use crate::model::message::{Kind, Message};
use crate::net::Cmd;
use winit::keyboard::{Key, ModifiersState, NamedKey};

type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn said(nick: &str, body: &str) -> Message {
  let mut m = Message::system(0, Platform::Twitch, body);
  m.kind = Kind::Chat;
  m.nick = nick.into();
  m.login = nick.into();
  m.body = body.into();
  m
}

// three chat lines in a small window, drawn once so the box knows where its text is
fn room() -> (App, Rx) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(640, 240);
  app.relayout_body();
  for (n, b) in [("alice", "one two three"), ("bob", "four five six"), ("carol", "seven eight nine")] {
    app.on_chat("forsen", Chat::Msg(said(n, b)));
  }
  app.redraw();
  (app, rx)
}

fn sent(rx: &mut Rx) -> Vec<Cmd> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter(|c| matches!(c, Cmd::Copy { .. } | Cmd::Primary(_) | Cmd::Paste { .. }))
    .collect()
}

fn move_to(app: &mut App, x: i32, y: i32) {
  app.pointer_to(x, y);
  app.hover_flush();
}

fn click_at(app: &mut App, x: i32, y: i32) {
  app.picking.clicks.reset();
  move_to(app, x, y);
  app.press();
  app.release();
}

// the middle of the line `from_bottom` lines up from the chat's bottom (0 = the newest)
fn row_y(app: &App, from_bottom: i32) -> i32 {
  let area = app.chat_area();
  let line = app.res.text.line_px as i32;
  area.bottom() - line / 2 - from_bottom * line
}

fn text_x(app: &App) -> i32 {
  app.chat_area().x + 2 + crate::ui::theme::PAD_X as i32
}

fn view_picked(app: &mut App) -> Option<String> {
  let res = &mut app.res;
  app.tabs[app.active].view.pick_text(res)
}

fn drag(app: &mut App, from: (i32, i32), to: (i32, i32)) {
  app.picking.clicks.reset();
  move_to(app, from.0, from.1);
  app.press();
  move_to(app, to.0, to.1);
  app.release();
}

#[test]
fn a_press_that_barely_moves_is_still_a_click() {
  let (mut app, _rx) = room();
  let (x, y) = (text_x(&app) + 4, row_y(&app, 1));
  app.picking.clicks.reset();
  move_to(&mut app, x, y);
  app.press();
  assert!(app.tabs[app.active].view.selected().is_none(), "a click waits for the button to come up");
  move_to(&mut app, x + 2, y + 1);
  app.release();
  assert_eq!(app.tabs[app.active].view.selected().map(|m| &*m.nick), Some("bob"), "the line is picked as before");
  assert!(!app.tabs[app.active].view.picked());
}

#[test]
fn a_press_that_moves_a_few_px_is_a_pick_not_a_click() {
  let (mut app, _rx) = room();
  let (x, y) = (text_x(&app) + 4, row_y(&app, 1));
  drag(&mut app, (x, y), (x + 40, y));
  assert!(app.tabs[app.active].view.selected().is_none(), "no line is picked");
  assert!(app.tabs[app.active].view.picked());
  assert!(view_picked(&mut app).is_some_and(|t| !t.is_empty()));
}

#[test]
fn a_drag_across_lines_copies_them_whole_and_in_part() {
  let (mut app, mut rx) = room();
  let (x0, right) = (text_x(&app), app.chat_area().right() - 2);
  let (top, bottom) = (row_y(&app, 2), row_y(&app, 0));
  // from the start of the first line to the end of the last: every line, as the hover copy button copies it
  drag(&mut app, (x0 - 2, top), (right, bottom));
  assert_eq!(
    view_picked(&mut app).as_deref(),
    Some("alice: one two three\nbob: four five six\ncarol: seven eight nine")
  );
  // a drag upward picks the same
  drag(&mut app, (right, bottom), (x0 - 2, top));
  assert_eq!(
    view_picked(&mut app).as_deref(),
    Some("alice: one two three\nbob: four five six\ncarol: seven eight nine")
  );
  // the primary selection took it on release
  let primary: Vec<_> =
    sent(&mut rx).into_iter().filter_map(|c| if let Cmd::Primary(t) = c { Some(t) } else { None }).collect();
  assert_eq!(primary.len(), 2);
  assert!(primary[1].starts_with("alice:") && primary[1].ends_with("nine"));
  // ctrl+c copies it and says so
  app.mods = ModifiersState::CONTROL;
  app.on_key(Key::Character("c"), None);
  let got = sent(&mut rx);
  assert!(
    matches!(got.as_slice(), [Cmd::Copy { text, done }] if text.starts_with("alice:") && done == "copied"),
    "{}",
    got.len()
  );
  // the pick is still there: copying does not drop it
  assert!(app.tabs[app.active].view.picked());
}

#[test]
fn a_partial_line_copies_the_words_picked() {
  let (mut app, _rx) = room();
  let y = row_y(&app, 0);
  let x0 = text_x(&app);
  // only the first stretch of the last line
  drag(&mut app, (x0, y), (x0 + 30, y));
  let t = view_picked(&mut app).unwrap();
  assert!(t.len() < "carol: seven eight nine".len() && "carol: seven eight nine".starts_with(&t), "{t:?}");
}

#[test]
fn double_click_picks_a_word_and_triple_a_line() {
  // in the words, not on the name (a click on a name opens their card). where the words fall depends on the
  // machine's font, so walk along the line until a double click lands on one
  let (mut app, mut rx, word) = (100..260)
    .step_by(6)
    .find_map(|dx| {
      let (mut app, rx) = room();
      let (x, y) = (text_x(&app) + dx, row_y(&app, 0));
      app.picking.clicks.reset();
      move_to(&mut app, x, y);
      app.press();
      app.release();
      app.press();
      let word = view_picked(&mut app)?;
      ["seven", "eight", "nine"].contains(&word.as_str()).then_some((app, rx, word))
    })
    .expect("a double click on some word of the line picks that word");
  app.release();
  app.press();
  assert_eq!(view_picked(&mut app).as_deref(), Some("carol: seven eight nine"), "the whole line");
  app.release();
  let got = sent(&mut rx);
  assert!(got.iter().any(|c| matches!(c, Cmd::Primary(t) if t == &word)), "the word went to the primary selection");
  assert!(got.iter().any(|c| matches!(c, Cmd::Primary(t) if t.starts_with("carol:"))));
}

#[test]
fn a_click_elsewhere_lets_the_pick_go() {
  let (mut app, _rx) = room();
  let (x, y) = (text_x(&app) + 4, row_y(&app, 0));
  drag(&mut app, (x, y), (x + 50, y));
  assert!(app.tabs[app.active].view.picked());
  let y2 = row_y(&app, 2);
  click_at(&mut app, x, y2);
  assert!(!app.tabs[app.active].view.picked());
  // and esc does too
  drag(&mut app, (x, y), (x + 50, y));
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(!app.tabs[app.active].view.picked());
}

#[test]
fn dragging_past_the_top_scrolls_and_the_pick_keeps_its_lines() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(640, 240);
  app.relayout_body();
  for n in 0..60 {
    app.on_chat("forsen", Chat::Msg(said("bob", &format!("line {n}"))));
  }
  app.redraw();
  let (x, y) = (app.chat_area().right() - 2, row_y(&app, 0));
  app.picking.clicks.reset();
  move_to(&mut app, x, y);
  app.press();
  // up past the chat's top edge: the head goes there and the list scrolls on its own tick
  let above = app.chat_area().y - 6;
  move_to(&mut app, x, above);
  assert!(app.picking.due.is_some(), "a tick is waiting to scroll");
  let before = app.tabs[app.active].view.scroll_px();
  for _ in 0..5 {
    // the tick's time has come
    app.pick_tick(std::time::Instant::now() + std::time::Duration::from_secs(1));
  }
  assert!(app.tabs[app.active].view.scroll_px() > before, "the list scrolled up");
  app.release();
  app.redraw();
  let t = view_picked(&mut app).unwrap();
  assert!(t.contains("line 59") && t.lines().count() > 8, "{} lines", t.lines().count());
  // scroll back to the bottom: the pick is still the same lines
  let n = t.lines().count();
  app.tabs[app.active].view.scroll_to_bottom();
  app.redraw();
  assert_eq!(view_picked(&mut app).unwrap().lines().count(), n);
  // the tick stops once the pointer is back inside
  app.picking.due = None;
}

#[test]
fn a_right_click_inside_the_pick_offers_copy() {
  let (mut app, mut rx) = room();
  let (x, y) = (text_x(&app) + 4, row_y(&app, 0));
  drag(&mut app, (x, y), (x + 50, y));
  let _ = sent(&mut rx);
  app.right_click();
  let rows: Vec<Act> = app.pop().unwrap().menu.items.iter().map(|i| i.0).collect();
  assert_eq!(rows, [Act::PickCopy]);
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { done, .. }] if done == "copied"));
  // outside the pick it lets go and the line's own menu opens
  let y2 = row_y(&app, 2);
  move_to(&mut app, x, y2);
  app.right_click();
  assert!(!app.tabs[app.active].view.picked());
  assert!(app.pop().unwrap().menu.items.iter().any(|i| i.0 == Act::CopyMessage));
}

#[test]
fn a_line_with_links_has_an_open_and_a_copy_row_for_each_one() {
  let (mut app, mut rx) = room();
  // wide enough that the link line is one row with any font, so the row above it is carol's
  app.canvas.resize(1600, 240);
  app.relayout_body();
  app.on_chat(
    "forsen",
    Chat::Msg(said("dave", "see heatsync.org/live and https://www.example.org/a?b=1 and heatsync.org/live")),
  );
  app.redraw();
  let (x, y) = (text_x(&app) + 4, row_y(&app, 0));
  click_at(&mut app, x, y);
  app.line_menu_key();
  let rows: Vec<(Act, String)> = app.pop().unwrap().menu.items.iter().map(|i| (i.0, i.1.to_string())).collect();
  let at = |a: Act| rows.iter().position(|r| r.0 == a).unwrap();
  assert_eq!(rows[at(Act::OpenUrl(0))].1, "open heatsync.org");
  assert_eq!(rows[at(Act::CopyUrl(1))].1, "copy example.org");
  assert!(!rows.iter().any(|r| r.0 == Act::OpenUrl(2)), "the same address twice is one pair of rows");
  assert!(at(Act::CopyUrl(1)) < at(Act::Quote), "the link rows sit before quote");
  let _ = sent(&mut rx);
  app.act(Act::CopyUrl(1), None, None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { text, .. }] if &**text == "https://www.example.org/a?b=1"));
  assert_eq!(app.nth_link(0).as_deref(), Some("https://heatsync.org/live"));
  // a line with none has no such rows
  let y1 = row_y(&app, 1);
  app.close_pop();
  click_at(&mut app, x, y1);
  app.line_menu_key();
  assert!(!app.pop().unwrap().menu.items.iter().any(|i| matches!(i.0, Act::OpenUrl(_) | Act::CopyUrl(_))));
}

// ---- the message box ----

fn typed(app: &mut App, s: &str) {
  app.enter_insert();
  app.line.insert(s);
  app.input_dirty = true;
  app.redraw();
}

#[test]
fn a_click_in_the_box_places_the_caret_and_a_drag_picks() {
  let (mut app, _rx) = room();
  typed(&mut app, "hello brave world");
  let r = app.input_area();
  let y = r.y + r.h / 2;
  let hit = app.input_hit.as_ref().unwrap();
  let a = hit.byte_at(r.x + 60, y);
  assert!(a > 0 && a < 17);
  click_at(&mut app, r.x + 60, y);
  assert_eq!(app.line.cursor, a);
  assert_eq!(app.line.selection(), None);
  // drag to the right end
  drag(&mut app, (r.x + 60, y), (r.x + 600, y));
  assert_eq!(app.line.selection(), Some(a..17));
  assert_eq!(app.line.selected_text().as_deref(), Some(&"hello brave world"[a..]));
  // the box draws it: white behind the picked letters
  app.redraw();
  assert!(app.canvas.inked(0xffffff) > 100);
}

#[test]
fn double_click_in_the_box_picks_a_word_and_triple_all() {
  let (mut app, _rx) = room();
  typed(&mut app, "hello brave world");
  let r = app.input_area();
  let y = r.y + r.h / 2;
  let hit = app.input_hit.as_ref().unwrap();
  // somewhere inside "brave"
  let x = (r.x..r.right()).find(|&x| hit.byte_at(x, y) == 9).unwrap();
  app.picking.clicks.reset();
  move_to(&mut app, x, y);
  app.press();
  app.release();
  app.press();
  assert_eq!(app.line.selected_text().as_deref(), Some("brave"));
  app.release();
  app.press();
  assert_eq!(app.line.selected_text().as_deref(), Some("hello brave world"));
}

#[test]
fn keys_pick_in_the_box_and_typing_replaces() {
  let (mut app, mut rx) = room();
  typed(&mut app, "hello brave world");
  app.mods = ModifiersState::SHIFT;
  for _ in 0..5 {
    app.on_key(Key::Named(NamedKey::ArrowLeft), None);
  }
  assert_eq!(app.line.selected_text().as_deref(), Some("world"));
  app.mods = ModifiersState::SHIFT | ModifiersState::CONTROL;
  app.on_key(Key::Named(NamedKey::ArrowLeft), None);
  assert_eq!(app.line.selected_text().as_deref(), Some("brave world"));
  app.mods = ModifiersState::SHIFT;
  app.on_key(Key::Named(NamedKey::Home), None);
  assert_eq!(app.line.selected_text().as_deref(), Some("hello brave world"), "the far end stays where it began");
  // ctrl+a: all of it. ctrl+c copies, the box keeps it
  app.mods = ModifiersState::CONTROL;
  app.on_key(Key::Character("a"), None);
  assert_eq!(app.line.selected_text().as_deref(), Some("hello brave world"));
  let _ = sent(&mut rx);
  app.on_key(Key::Character("c"), None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { text, .. }] if text == "hello brave world"));
  assert_eq!(app.line.text, "hello brave world");
  // ctrl+x takes it out
  app.on_key(Key::Character("x"), None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { text, .. }] if text == "hello brave world"));
  assert_eq!(app.line.text, "");
  // undo brings it back
  app.on_key(Key::Character("z"), None);
  assert_eq!(app.line.text, "hello brave world");
  // typing over a pick replaces it
  app.mods = ModifiersState::empty();
  app.line.select(0, 5);
  app.on_key(Key::Character("j"), Some("j"));
  assert_eq!(app.line.text, "j brave world");
  // and backspace takes only the pick
  app.line.select(2, 8);
  app.on_key(Key::Named(NamedKey::Backspace), None);
  assert_eq!(app.line.text, "j world");
}

#[test]
fn paste_over_a_pick_replaces_it() {
  let (mut app, mut rx) = room();
  typed(&mut app, "hello world");
  app.line.select_word(8);
  app.mods = ModifiersState::CONTROL;
  app.on_key(Key::Character("v"), None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Paste { to_picker: false }]));
  app.on_pasted(false, Ok(crate::util::clip::Paste::Text("there".into())));
  assert_eq!(app.line.text, "hello there");
}

#[test]
fn vi_mode_keeps_working_beside_picks() {
  let (mut app, _rx) = room();
  app.set.vi = true;
  typed(&mut app, "hello world");
  app.line.select_all();
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert_eq!(app.mode, Mode::Normal);
  // normal mode: the vi keys move and edit as ever (a stale pick is gone the moment the caret moves)
  app.on_key(Key::Character("0"), None);
  assert_eq!(app.line.cursor, 0);
  assert_eq!(app.line.selection(), None);
  app.on_key(Key::Character("x"), None);
  assert_eq!(app.line.text, "ello world");
  // a click puts the box back in insert, as before
  let r = app.input_area();
  click_at(&mut app, r.x + 60, r.y + r.h / 2);
  assert_eq!(app.mode, Mode::Insert);
}

#[test]
fn the_boxes_menu_lists_what_applies_and_does_it() {
  let (mut app, mut rx) = room();
  typed(&mut app, "hello world");
  let r = app.input_area();
  let y = r.y + r.h / 2;
  // nothing picked: paste and select all
  move_to(&mut app, r.x + 300, y);
  app.right_click();
  let rows = |app: &App| app.pop().unwrap().menu.items.iter().map(|i| i.1.clone()).collect::<Vec<_>>();
  assert_eq!(rows(&app), ["paste", "select all"]);
  // j/k move, esc closes
  app.on_key(Key::Character("j"), None);
  assert_eq!(app.pop().unwrap().menu.chosen(), Some(Act::BoxSelectAll));
  app.on_key(Key::Character("k"), None);
  assert_eq!(app.pop().unwrap().menu.chosen(), Some(Act::BoxPaste));
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.pop().is_none());
  // select all through the menu, then the full set
  move_to(&mut app, r.x + 300, y);
  app.right_click();
  app.on_key(Key::Character("j"), None);
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(app.line.selected_text().as_deref(), Some("hello world"));
  app.right_click();
  assert_eq!(rows(&app), ["cut", "copy", "paste", "select all"]);
  // copy
  let _ = sent(&mut rx);
  app.on_key(Key::Character("j"), None);
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { text, .. }] if text == "hello world"));
  assert_eq!(app.line.text, "hello world");
  // cut
  app.line.select_all();
  app.right_click();
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { text, .. }] if text == "hello world"));
  assert_eq!(app.line.text, "");
  // paste: asks the clipboard, the answer lands in the box
  app.right_click();
  assert_eq!(rows(&app), ["paste"], "an empty box has nothing to select");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Paste { to_picker: false }]));
  app.on_pasted(false, Ok(crate::util::clip::Paste::Text("back".into())));
  assert_eq!(app.line.text, "back");
}

#[test]
fn a_click_on_a_row_of_the_menu_picks_it() {
  let (mut app, mut rx) = room();
  typed(&mut app, "hello");
  app.line.select_all();
  let r = app.input_area();
  move_to(&mut app, r.x + 200, r.y + r.h / 2);
  app.right_click();
  app.redraw();
  let line = app.res.text.line_px as i32;
  let first = {
    let p = app.pop().unwrap();
    // the first row's middle: the menu was drawn where it fits
    (0..app.canvas.h).find_map(|y| (0..app.canvas.w).find(|&x| p.menu.row_at(x, y, line) == Some(1)).map(|x| (x, y)))
  };
  let (x, y) = first.expect("the copy row is on screen");
  let _ = sent(&mut rx);
  move_to(&mut app, x, y);
  app.press();
  app.release();
  assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Copy { text, .. }] if text == "hello"));
}

// the screenshot: a pick across lines and a pick in the box. HSC_DUMP=$d/select.ppm
#[test]
fn headless_select_screenshot() {
  let (mut app, _rx) = room();
  typed(&mut app, "hello brave world");
  app.line.select(6, 11);
  let (x0, right) = (text_x(&app), app.chat_area().right() - 80);
  let (top, bottom) = (row_y(&app, 2), row_y(&app, 0));
  drag(&mut app, (x0 + 30, top), (right, bottom));
  app.line.select(6, 11);
  app.redraw();
  crate::bench::dump(&app.canvas);
  assert!(app.canvas.inked(0xffffff) > 400);
}
