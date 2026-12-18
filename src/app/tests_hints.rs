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

// a seeded storm of everything a person (and a busy room) does to the window, in any order: nothing may panic
// and the pick / hint / visual state may never point at a line that is gone. HSC_FUZZ=<seeds> runs more
#[test]
fn a_storm_of_input_never_panics() {
  use winit::keyboard::NamedKey;
  let seeds: u64 = std::env::var("HSC_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(6);
  let words = [
    "hello",
    "שלום עולם",
    "https://youtu.be/dQw4w9WgXcQ",
    "@ann",
    "héllo wörld",
    "😀😀😀",
    "a\u{200B}b",
    "x".repeat(300).leak(),
  ];
  for seed in 0..seeds {
    let (mut app, _rx) = boot();
    let mut s = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut next = move |n: u64| {
      s ^= s << 13;
      s ^= s >> 7;
      s ^= s << 17;
      s % n
    };
    for step in 0..400 {
      let (w, h) = (app.canvas.w.max(1), app.canvas.h.max(1));
      let op = next(18);
      match op {
        0 => {
          let mut m = Message::system(100 + step, Platform::Twitch, "");
          let who = ["ann", "bob", "cy"][next(3) as usize];
          (m.kind, m.login, m.nick) = (MsgKind::Chat, who.into(), who.into());
          m.body = words[next(words.len() as u64) as usize].into();
          (m.id, m.ts) = (format!("s{seed}-{step}").into(), now_ms());
          let a = app.active;
          app.tabs[a].view.push(m);
        }
        1 => app.resized(40 + next(900) as i32, 30 + next(500) as i32),
        2 => app.pointer_to(next(w as u64) as i32, next(h as u64) as i32),
        3 => app.press(),
        4 => app.release(),
        5 => {
          let a = app.active;
          let px = next(400) as i32 - 200;
          let res = &mut app.res;
          app.tabs[a].view.scroll_by(px, res);
        }
        6 => app.select(next(app.tabs.len() as u64) as usize),
        7 => {
          app.mods = if next(2) == 0 { ModifiersState::ALT } else { ModifiersState::empty() };
          app.on_key(Key::Character("r"), Some("r"));
          app.mods = ModifiersState::empty();
        }
        8 => {
          let ks =
            ["f", "j", "k", "v", "y", "a", "m", "b", "g", "G", "o", "s", "c", "x", "2", "q", "h", "l", "/", "?", "$"];
          let k = ks[next(ks.len() as u64) as usize];
          app.on_key(Key::Character(k), Some(k));
        }
        9 => {
          let ks = [
            NamedKey::Escape,
            NamedKey::Enter,
            NamedKey::ArrowUp,
            NamedKey::ArrowDown,
            NamedKey::Home,
            NamedKey::End,
            NamedKey::Backspace,
            NamedKey::Tab,
          ];
          app.on_key(Key::Named(ks[next(ks.len() as u64) as usize]), None);
        }
        10 => app.redraw(),
        11 => app.click(),
        12 => {
          app.mods = ModifiersState::CONTROL;
          let ks = ["a", "c", "x", "v", "z"];
          let k = ks[next(ks.len() as u64) as usize];
          app.on_key(Key::Character(k), Some(k));
          app.mods = ModifiersState::empty();
        }
        13 => {
          let a = app.active;
          app.tabs[a].view.invalidate();
          app.redraw();
        }
        14 => {
          app.on_net(crate::net::NetEvent::Me(Some(crate::net::auth::Me {
            username: "mellen".into(),
            platform: "twitch".into(),
            twitch: Some("mellen".into()),
            twitch_id: None,
            names: vec!["mellen".into()],
            kick: None,
            youtube: None,
            packs: vec![],
          })));
        }
        15 => {
          let posts = (0..next(6))
            .filter_map(|k| {
              let id = format!("{:06x}", next(1 << 20));
              let text = words[next(words.len() as u64) as usize];
              crate::model::post::parse(&serde_json::json!({"base36_id": id, "username": "bob", "user_id": "9", "content": text, "reply_to": if k % 2 == 0 { serde_json::Value::Null } else { serde_json::json!("00004a") }}))
            })
            .collect();
          app.on_net(crate::net::NetEvent::Feed(crate::net::social::Page {
            view: Default::default(),
            page: 1,
            posts,
            hot: false,
            cold: false,
            more: next(2) == 0,
          }));
        }
        16 => {
          let text = words[next(words.len() as u64) as usize];
          let v = serde_json::json!({"external_message_id": format!("w{step}"), "from_twitch_id": "42", "from_twitch_login": "Bob", "from_twitch_display": "Bob",
            "to_twitch_id": "1", "to_twitch_login": "me", "from_color": "#ff0000", "content": text, "created_at": "2026-12-07T10:00:00.000Z"});
          if let Some(w) = crate::model::whisper::parse(&v, 0, None) {
            app.on_net(crate::net::NetEvent::Whispers { items: vec![w], live: true, epoch: None });
          }
        }
        _ => {
          let text = [
            "hi",
            "/w bob hello",
            "/r again",
            ":Kappa ",
            "@ann ",
            "/he",
            "héllo wörld ",
            "שלום ",
            "/saved",
            "/font",
            "/vi",
            "/settings",
            "/emotes",
            "/user bob",
            "/status",
            "/tablight",
          ][next(16) as usize];
          app.line.set_text(text.into());
          app.line.cursor = app.line.text.len();
          app.input_dirty = true;
          if next(2) == 0 {
            app.on_key(Key::Named(NamedKey::Enter), None);
          }
        }
      }
    }
  }
}

// the suggestion list holds byte ranges of the line it was made from: a click on it after the line was emptied
// (any edit in the same frame, before the next paint refreshed the list) must not cut a range that is gone
#[test]
fn a_click_on_a_suggestion_after_the_line_was_emptied_is_nothing() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.line.set_text("/he".into());
  app.line.cursor = 3;
  app.input_dirty = true;
  app.redraw();
  let r = app.sug.rows.first().expect("the list is drawn").1;
  app.line.set_text(String::new());
  app.pointer = (r.x + 2, r.y + 2);
  app.suggest_click();
  assert!(app.line.text.is_empty());
}

// a button held while the window loses focus may never report its release: the drag must not stay armed and
// keep picking under a pointer that is only passing over
#[test]
fn a_drag_does_not_survive_the_window_losing_focus() {
  let (mut app, _rx) = boot();
  let chat = app.chat_area();
  app.pointer_to(chat.x + 30, chat.bottom() - 10);
  app.press();
  app.pointer_to(chat.x + 200, chat.bottom() - 10);
  assert!(app.picking.drag.as_ref().is_some_and(|d| d.live), "a pick is under way");
  app.on_window_focus(false);
  assert!(app.picking.drag.is_none() && app.picking.due.is_none(), "the drag ended with the focus");
}

// the letters belong to the tab they went up on: another tab's lines count from their own seq, so a letter made
// there must not land on a line here
#[test]
fn the_letters_leave_with_the_tab_they_were_made_on() {
  let (mut app, _rx) = boot();
  press(&mut app, "f");
  assert!(!app.hints_at().is_empty());
  let other = (0..app.tabs.len()).find(|&i| i != app.active).unwrap();
  app.select(other);
  assert!(app.hints_at().is_empty());
  app.redraw();
  assert!(app.hints.is_none(), "the next frame puts them away");
}

// a click in the box lands the caret between letters, never inside one (typing there would split it)
#[test]
fn a_click_in_the_box_never_lands_inside_a_letter() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let mut looked = 0;
  for w in [520, 300, 200, 120, 80] {
    app.resized(w, 300);
    for text in
      ["héllo wörld r", "שלום עולם", "日本語のテキスト", "😀 a 😀", "e\u{301}x", "héllo wörld héllo wörld héllo wörld"]
    {
      app.line.set_text(text.into());
      app.line.cursor = text.len();
      app.input_dirty = true;
      app.redraw();
      let r = app.input_area();
      for y in (r.y..r.bottom()).step_by(3) {
        for x in r.x..r.right() {
          if let Some(i) = app.input_hit.as_ref().map(|h| h.byte_at(x, y)) {
            looked += 1;
            assert!(text.is_char_boundary(i), "{text:?} at width {w}: a click at ({x},{y}) gave byte {i}");
          }
        }
      }
    }
  }
  assert!(looked > 1000, "the box was really asked: {looked}");
}

// the box's hit map is the last paint's: an edit in the same frame (before the next paint) leaves it describing the
// old text, so what it says is a byte of the OLD line. the caret must still land between letters of the new one
#[test]
fn a_click_before_the_box_repaints_still_lands_the_caret_between_letters() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.line.set_text("abcdefghij".into());
  app.line.cursor = 10;
  app.input_dirty = true;
  app.redraw();
  app.line.set_text("éééééé".into());
  let r = app.input_area();
  for x in r.x..r.x + 120 {
    app.pointer = (x, r.y + 4);
    app.click();
    assert!(app.line.text.is_char_boundary(app.line.cursor), "x={x}: caret at byte {}", app.line.cursor);
    // and a drag from there
    let a = app.line.cursor;
    app.picking.drag = Some(super::select::Drag::test_box(a));
    app.pointer_to(x + 40, r.y + 4);
    app.release();
    assert!(app.line.text.is_char_boundary(app.line.cursor), "drag x={x}: caret at byte {}", app.line.cursor);
  }
}

// a tab cycle holds the word's place in the line it began on: a different line put in the box mid-cycle (a post
// to edit, a command's text) must end it, not cut at places that are not there
#[test]
fn a_tab_cycle_ends_when_another_line_is_put_in_the_box() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.line.set_text("/he".into());
  app.line.cursor = 3;
  app.on_key(Key::Named(winit::keyboard::NamedKey::Tab), None);
  assert!(app.complete.is_some(), "the cycle began");
  app.line.set_text("שלום ".into());
  app.line.cursor = app.line.text.len();
  app.on_key(Key::Named(winit::keyboard::NamedKey::Tab), None);
  assert_eq!(app.line.text, "שלום ", "nothing was cut");
}

// shift + a label letter opens that place's menu instead of pressing it: the same name that opens a card on a plain
// press opens the line's menu
#[test]
fn shift_and_a_letter_open_the_places_menu() {
  let (mut app, _rx) = boot();
  press(&mut app, "f");
  app.mods = ModifiersState::SHIFT;
  app.on_key(Key::Character("F"), Some("F"));
  app.mods = ModifiersState::empty();
  assert!(app.hints.is_none());
  assert!(matches!(app.overlay, Some(Overlay::Pop(_))), "the name's menu, not its card");
}
