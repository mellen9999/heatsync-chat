// the store keeps its trouble in plain words; the app says it once, in the chat on screen

use super::*;

// the store keeps its trouble in plain words; the app puts them in the chat on screen, once
#[test]
fn a_set_aside_file_and_a_failed_save_reach_the_chat() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  let _ = store::take_notes();
  let said = |app: &App| app.tabs[app.active].view.last_msg().map(|m| m.body.to_string());
  store::write("settings", "not a settings file\n").unwrap();
  assert_eq!(Settings::load(), Settings::default());
  app.say_store_notes();
  assert_eq!(
    said(&app).as_deref(),
    Some("your settings file was unreadable; saved a copy as settings.bak and started fresh")
  );
  // a save that can't land: a file sits where the folder goes
  std::fs::remove_dir_all(store::folder()).unwrap();
  std::fs::write(store::folder(), "in the way").unwrap();
  Settings::default().save();
  store::flush();
  app.say_store_notes();
  assert!(said(&app).is_some_and(|s| s.starts_with("couldn't save your settings")), "{:?}", said(&app));
  let n = app.tabs[app.active].view.len();
  app.say_store_notes();
  assert_eq!(app.tabs[app.active].view.len(), n, "said once");
}

// the test window's made-up bans and deletes are not the user's mod log: nothing of them reaches the file, while a
// real channel opened beside it is kept as always
#[test]
fn the_test_window_keeps_only_real_mod_actions() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], true);
  app.on_chat(FLOOD_TAB, Chat::ClearUser { login: "bob".into(), secs: Some(600) });
  app.on_chat("forsen", Chat::ClearUser { login: "zed".into(), secs: Some(60) });
  store::flush();
  let file = store::read("modlog").unwrap_or_default();
  assert!(file.contains("forsen \u{b7} zed timed out"), "a real channel is kept: {file:?}");
  assert!(!file.contains("flood \u{b7}"), "made-up rows are not: {file:?}");
}

// the test window's made-up removals (its chat lines are never logged) are not written to a chat log file, even
// with chat logs on; a real channel's are
#[test]
fn the_test_window_writes_no_chat_log_for_its_made_up_channel() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], true);
  app.chatlog.set(true);
  app.on_chat(FLOOD_TAB, Chat::ClearUser { login: "bob".into(), secs: Some(600) });
  app.on_chat("forsen", Chat::ClearUser { login: "zed".into(), secs: Some(60) });
  app.chatlog.flush();
  let dir = store::logs_dir().unwrap().join("twitch");
  assert!(dir.join("forsen").exists(), "a real channel is logged");
  assert!(!dir.join("flood").exists(), "the made-up one is not");
}
