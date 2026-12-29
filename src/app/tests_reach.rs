// features that used to be slash-only, reached from the account screen and the tab menu
use super::screen::{Page, Target};
use super::*;
use crate::app::account::Step;
use crate::net::Cmd;
use winit::keyboard::{Key, NamedKey};

fn me(twitch: &str) -> crate::net::auth::Me {
  crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some(twitch.into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  (app, rx)
}

fn tab_menu(app: &mut App) -> Vec<String> {
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.edit_labels(i)
}

// the streamer tools used to be buttons on the tab's edit panel; they are commands now (the ext has them as slash
// commands too), and the panel holds only the ext's rows
#[test]
fn every_streamer_tool_is_a_command_and_none_is_a_panel_button() {
  let (mut app, mut rx) = boot();
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let l = tab_menu(&mut app);
  for gone in ["status", "predictions", "summary", "popout", "announce…", "poll…", "prediction…"] {
    assert!(!l.iter().any(|x| x == gone), "{gone} is not on the panel: {l:?}");
  }
  assert!(l.contains(&"go-live toast:default".to_string()), "the bell is the ext's go-live toast row: {l:?}");
  app.close_form();
  app.select(i);
  app.me = Some(me("fo_one"));
  while rx.try_recv().is_ok() {}
  let said = |app: &mut App, text: &str| {
    app.line.set_text(text.into());
    app.on_key(Key::Named(NamedKey::Enter), None);
  };
  // /summary, /status, /predictions open their pages
  for (cmd, page) in [("/summary", Page::Summary), ("/status", Page::Status), ("/predictions", Page::Pred)] {
    said(&mut app, cmd);
    assert!(app.screen_is(page), "{cmd} opens its page");
    app.close_screen();
  }
  // /announce, /poll, /prediction reach the room
  said(&mut app, "/announce hello");
  said(&mut app, "/poll best | a | b | 60");
  said(&mut app, "/prediction win? | yes | no");
  let sent: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| if let Cmd::Chan(room, cmd) = c { Some(format!("{room} {cmd:?}")) } else { None })
    .collect();
  for want in ["Announce", "Poll", "Prediction"] {
    assert!(sent.iter().any(|c| c.contains(want)), "{want} was sent: {sent:?}");
  }
  // alt-o asks for the open tab in a window of its own
  app.mods = winit::keyboard::ModifiersState::ALT;
  app.on_key(Key::Character("o"), None);
  app.mods = winit::keyboard::ModifiersState::empty();
  assert_eq!(app.pop_ask, Some(app.tabs[i].uid));
}

// share and layout are commands, typed in the box; the tab menu does not carry them
#[test]
fn share_layout_and_clear_lines_are_commands() {
  let (mut app, mut rx) = boot();
  while rx.try_recv().is_ok() {}
  app.line.set_text("/sharelayout".into());
  app.on_key(Key::Named(NamedKey::Enter), None);
  let copied: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| if let Cmd::Copy { text, .. } = c { Some(text) } else { None })
    .collect();
  assert!(copied.iter().any(|t| t.contains("/m/")), "{copied:?}");
  app.say("hello");
  assert!(app.tabs[app.active].view.msgs().count() > 0);
  app.line.set_text("/lclear".into());
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(app.tabs[app.active].view.msgs().filter(|m| &*m.body == "hello").count(), 0);
}

#[test]
fn the_account_screen_imports_follows_and_sets_a_color() {
  let (mut app, _rx) = boot();
  app.me = Some(me("me_dev"));
  let go = |app: &mut App, step: Step| {
    app.account_open();
    let s = app.screen.as_mut().unwrap();
    let (lines, targets) = s.lines(&app.set);
    s.st.at = targets.iter().position(|t| matches!(t, Target::Account(x) if *x == step)).expect("a row");
    s.st.settle(&lines);
    app.on_key(Key::Named(NamedKey::Enter), None);
  };
  go(&mut app, Step::Import);
  assert!(app.screen_is(Page::Import));
  app.close_screen();
  go(&mut app, Step::Color);
  assert!(app.screen.is_none() && app.line.text == "/color ");
}
