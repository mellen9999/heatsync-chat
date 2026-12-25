// the colour theme in the whole app: a code typed recolours the window, a bad one is refused in plain words,
// a light one is clamped and says so. HSC_DUMP=$d/x.ppm cargo test --release a_theme_recolours also writes
// $d/x.ppm.<preset>.ppm for each preset
use super::*;
use crate::model::message::{Kind as MsgKind, Message, flag};
use crate::net::Cmd;
use crate::ui::theme;
use crate::util::time::now_ms;

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let f = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(f);
  let mut line = |i: i64, who: &str, color: u32, body: &str, mark: u16, kind: MsgKind| {
    let mut m = Message::system(i, Platform::Twitch, "");
    (m.kind, m.login, m.nick, m.body, m.color) = (kind, who.into(), who.into(), body.into(), color);
    (m.id, m.ts) = (format!("m{i}").into(), now_ms());
    m.flags |= mark;
    app.tabs[f].view.push(m);
  };
  line(1, "ann", 0xff7a7a, "a plain line, the name lifted to read", 0, MsgKind::Chat);
  line(2, "bob", 0x202020, "a name too dark for any ground", 0, MsgKind::Chat);
  line(3, "cy", 0x69a8ff, "first message of the session", flag::FIRST, MsgKind::Chat);
  line(4, "dee", 0x5fd75f, "says your name", flag::ALERT, MsgKind::Chat);
  line(5, "sys", 0xffffff, "a stream event", 0, MsgKind::Event);
  line(6, "eve", 0xb3e833, "and a last plain line", 0, MsgKind::Chat);
  app.redraw();
  (app, rx)
}

fn said(app: &App) -> String {
  app.tabs[app.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
}

fn dump(app: &App, id: &str) {
  let Some(path) = std::env::var_os("HSC_DUMP") else { return };
  let c = &app.canvas;
  let mut out = format!("P6 {} {} 255\n", c.w, c.h).into_bytes();
  c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
  let mut p = path.to_string_lossy().into_owned();
  p.push_str(&format!(".{id}.ppm"));
  let _ = std::fs::write(p, out);
}

// the colour that fills the most of the window: the chat ground
fn ground(app: &App) -> u32 {
  let mut seen = std::collections::HashMap::new();
  for p in &app.canvas.px {
    *seen.entry(*p & 0xffffff).or_insert(0u32) += 1;
  }
  seen.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c).unwrap()
}

#[test]
fn a_theme_recolours_the_window_and_heatsync_puts_it_back() {
  let (mut app, _rx) = boot();
  let d = crate::model::schema::def("theme_code").unwrap();
  assert_eq!((ground(&app), theme::bg()), (0x000000, 0x000000));
  for id in ["gruvbox", "soft", "tokyonight", "catppuccin"] {
    app.text_to(d, id);
    app.redraw();
    let want = crate::ui::theme_engine::preset(id);
    assert_eq!((theme::bg(), theme::fg(), theme::zebra()), (want.base[0], want.base[1], want.zebra), "{id}");
    assert_eq!(ground(&app), want.base[0], "{id}: the window is on the theme's ground");
    assert_eq!(app.set.theme_code(), id);
    dump(&app, id);
  }
  app.text_to(d, "heatsync");
  app.redraw();
  assert_eq!((ground(&app), theme::fg()), (0x000000, 0xffffff));
  dump(&app, "heatsync");
  // the pick row steps the presets the same way
  let pick = crate::model::schema::def("theme").unwrap();
  app.pick_to(pick, 2);
  assert_eq!((theme::bg(), app.set.theme_code()), (0x282828, "gruvbox"));
}

#[test]
fn a_bad_code_is_refused_in_plain_words_and_changes_nothing() {
  let (mut app, _rx) = boot();
  let d = crate::model::schema::def("theme_code").unwrap();
  app.text_to(d, "nord");
  let before = app.set;
  for bad in
    ["monokai", "hs1:", "hs1:000000.ffffff.ff0000", "hs1:zzzzzz.ffffff.ff0000.00ff00.ffff00.8888ff.ff00ff.00ffff"]
  {
    app.text_to(d, bad);
    assert_eq!(said(&app), "that is not a theme code", "{bad}");
    assert_eq!(app.set, before, "{bad}");
    assert_eq!(theme::bg(), 0x2e3440, "{bad}");
  }
}

#[test]
fn a_light_theme_is_kept_dark_and_says_what_it_changed() {
  let (mut app, _rx) = boot();
  let d = crate::model::schema::def("theme_code").unwrap();
  app.text_to(d, "hs1:ffffff.000000.ff0000.00ff00.ffff00.0000ff.ff00ff.00ffff");
  assert_eq!(theme::bg(), 0x363636);
  assert_eq!(theme::fg(), 0xc6c6c6);
  let s = said(&app);
  assert!(s.contains("background darkened") && s.contains("text lightened") && s.contains("colours lightened"), "{s}");
  assert!(app.set.theme_code().starts_with("hs1:363636.c6c6c6."), "{}", app.set.theme_code());
}

#[test]
fn the_theme_code_copies_as_the_account_holds_it() {
  let (mut app, mut rx) = boot();
  let d = crate::model::schema::def("theme_code").unwrap();
  app.text_to(d, "hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff");
  app.theme_copy();
  let got: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Copy { text, .. } => Some(text),
      _ => None,
    })
    .collect();
  assert_eq!(got, ["hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff"]);
}

// the code has no row of its own: y and p on the theme row copy and paste it, /themecode still takes it typed
#[test]
fn y_and_p_on_the_theme_row_copy_and_paste_the_code() {
  use winit::keyboard::Key;
  let (mut app, mut rx) = boot();
  let d = crate::model::schema::def("theme_code").unwrap();
  assert!(!d.has_row(), "the theme row holds the code now");
  let cmds =
    |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
  let code = "hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff";
  app.text_to(d, code);
  app.open_screen(screen::Page::Settings);
  let row = |app: &App, id: &str| {
    let (_, targets) = app.screen.as_ref().unwrap().lines(&app.set);
    targets.iter().position(|t| matches!(t, screen::Target::Def(d) if d.id == id)).unwrap()
  };
  cmds(&mut rx);
  // on another row the two keys are nothing
  let zebra = row(&app, "zebra");
  app.screen.as_mut().unwrap().st.at = zebra;
  app.on_key(Key::Character("y"), Some("y"));
  app.on_key(Key::Character("p"), Some("p"));
  assert!(cmds(&mut rx).iter().all(|c| !matches!(c, Cmd::Copy { .. } | Cmd::PasteTheme)));
  // on the theme row y copies the code, p asks for the clipboard
  let theme_row = row(&app, "theme");
  app.screen.as_mut().unwrap().st.at = theme_row;
  app.on_key(Key::Character("y"), Some("y"));
  let sent = cmds(&mut rx);
  assert!(sent.iter().any(|c| matches!(c, Cmd::Copy { text, .. } if text == code)), "y copies the whole code");
  app.on_key(Key::Character("p"), Some("p"));
  assert!(cmds(&mut rx).iter().any(|c| matches!(c, Cmd::PasteTheme)), "p reads the clipboard");
  assert!(app.screen.is_some(), "the screen stays up");
  // what the clipboard held: someone else's code is worn (a preset id too), anything else changes nothing
  app.on_theme_pasted(Ok("  hs1:000000.ffffff.ff0000.00ff00.ffff00.8888ff.ff00ff.00ffff\n".into()));
  assert_eq!(app.set.theme_code(), "hs1:000000.ffffff.ff0000.00ff00.ffff00.8888ff.ff00ff.00ffff");
  app.on_theme_pasted(Ok("nord".into()));
  assert_eq!((app.set.theme_code(), theme::bg()), ("nord", 0x2e3440));
  let before = app.set;
  for junk in ["hello", "off", "none", "", "  ", "hs1:zzzzzz.ffffff.ff0000.00ff00.ffff00.8888ff.ff00ff.00ffff"] {
    app.on_theme_pasted(Ok(junk.into()));
    assert_eq!(said(&app), "that is not a theme code", "{junk:?}");
    assert_eq!(app.set, before, "{junk:?}");
  }
  app.on_theme_pasted(Err("couldn't paste: no clipboard".into()));
  assert_eq!(said(&app), "couldn't paste: no clipboard");
  assert_eq!(app.set, before);
}

// reset and an imported file go through `adopt`: the palette follows
#[test]
fn reset_puts_the_house_look_back() {
  let (mut app, _rx) = boot();
  let d = crate::model::schema::def("theme_code").unwrap();
  app.text_to(d, "dracula");
  assert_eq!(theme::bg(), 0x282a36);
  app.reset_settings();
  assert_eq!((theme::bg(), theme::fg()), (0x000000, 0xffffff));
}

// the settings screen is a layer over the chat: it repaints on the new ground the moment the theme row moves
#[test]
fn the_open_settings_screen_follows_the_theme_row() {
  let (mut app, _rx) = boot();
  app.open_screen(screen::Page::Settings);
  app.redraw();
  assert_eq!(ground(&app), 0x000000);
  app.pick_to(crate::model::schema::def("theme").unwrap(), 2);
  app.redraw();
  assert_eq!(ground(&app), 0x282828, "the screen is on gruvbox's ground");
  dump(&app, "settings");
}

// the account carries the theme both ways: its word replaces ours without going back up, and yours goes up once
#[test]
fn the_account_theme_comes_in_and_a_pick_goes_up_once() {
  use crate::net::hs_ws::Cmd as Hs;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), false);
  app.canvas.resize(640, 240);
  app.me = Some(crate::net::auth::Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: None,
    twitch_id: None,
    names: vec!["mellen".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.hs_authed = true;
  let sent = |asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
    std::iter::from_fn(|| asked.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Hs(Hs::UiSync(p)) => Some(p),
        _ => None,
      })
      .collect::<Vec<_>>()
  };
  let (inb, _) = crate::model::sync::pluck(&serde_json::json!({"theme": "nord"}));
  app.on_net(NetEvent::UiState(inb));
  assert_eq!((app.set.theme_code(), theme::bg()), ("nord", 0x2e3440));
  assert!(Settings::load().theme_code() == "nord", "saved");
  app.ui_state_tick();
  std::thread::sleep(std::time::Duration::from_millis(150));
  app.ui_state_tick();
  assert!(sent(&mut asked).is_empty(), "the account's own word goes nowhere");
  // a code of your own goes up as the account holds it, once
  let d = crate::model::schema::def("theme_code").unwrap();
  app.text_to(d, "hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff");
  app.ui_state_tick();
  std::thread::sleep(std::time::Duration::from_millis(150));
  app.ui_state_tick();
  let out = sent(&mut asked);
  assert_eq!(out.len(), 1);
  assert_eq!(out[0]["theme"], "hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff");
  // a pick of a preset goes up as its id
  app.pick_to(crate::model::schema::def("theme").unwrap(), 4);
  app.ui_state_tick();
  std::thread::sleep(std::time::Duration::from_millis(150));
  app.ui_state_tick();
  let out = sent(&mut asked);
  assert_eq!(out.len(), 1);
  assert_eq!(out[0]["theme"], "dracula");
  // a word from the account that is not a code changes nothing
  let (inb, _) = crate::model::sync::pluck(&serde_json::json!({"theme": "monokai"}));
  app.on_net(NetEvent::UiState(inb));
  assert_eq!(app.set.theme_code(), "dracula");
}

// a feed post and an inbox row made before a theme change: marks, edge and no-colour name take the new palette
#[test]
fn rows_made_before_a_theme_change_recolour_with_it() {
  use crate::model::{inbox, post};
  use serde_json::json;
  let (mut app, _rx) = boot();
  let p = post::parse(&json!({
    "base36_id": "00abc1", "username": "bob", "user_id": "7", "content": "hi",
    "created_at": "2026-01-02T03:04:05Z", "heat": 1500, "reply_count": 3, "user_vote": 1,
  }))
  .unwrap();
  let note = inbox::parse(&json!({"kind": "reply", "message_id": "x1", "content": "lol"}), 5).unwrap();
  let v = &mut app.tabs[app.active].view;
  v.push(post::message(&p, Some("alice"), true));
  v.push(inbox::message(&note));
  let was_edge = |v: &crate::ui::chat_view::ChatView| {
    v.shown_msgs().filter_map(|m| m.x.as_ref().map(|x| x.edge)).collect::<Vec<_>>()
  };
  assert_eq!(was_edge(&app.tabs[app.active].view), [0xff0000, 0x00ffff], "heat tier red, a reply cyan");
  app.text_to(crate::model::schema::def("theme_code").unwrap(), "gruvbox");
  let v = &app.tabs[app.active].view;
  let g = crate::ui::theme_engine::preset("gruvbox");
  assert_eq!(was_edge(v), [g.base[2], g.base[7]], "edges follow");
  let rows: Vec<_> = v.shown_msgs().filter(|m| m.x.as_ref().is_some_and(|x| x.edge != 0)).collect();
  let (post_row, note_row) = (rows[0], rows[1]);
  assert_eq!(note_row.color, g.base[1], "the notification's name is the text colour");
  let x = post_row.x.as_ref().unwrap();
  assert_eq!(x.head[0].ink, g.base[4], ">>id yellow");
  assert_eq!(x.head[1].ink, g.base[2], "[OP] red");
  assert!(x.tail.iter().any(|s| s.ink == g.dim), "the reply count wears the dim grey");
  assert!(
    note_row.x.as_ref().unwrap().head.iter().any(|s| s.ink == crate::ui::theme::HEATSYNC),
    "the brand mark stays"
  );
}
