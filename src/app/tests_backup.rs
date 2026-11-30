// taking a settings backup in: the file is read and checked before anything is asked, the question says what
// will happen in numbers (and whether the account is told), and a bad or missing file asks nothing
use super::App;
use crate::model::settings::Settings;
use crate::model::sync::backup::{self, FILE};
use crate::net::Net;
use crate::net::auth::Me;
use crate::store;
use winit::keyboard::{Key, NamedKey};

fn app() -> App {
  let (net, _rx) = Net::tap();
  App::new(net, vec!["forsen".into()], false)
}

fn said(a: &App) -> String {
  a.tabs[a.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
}

fn asking(a: &App) -> Option<String> {
  a.screen.as_ref()?.ask_import.as_ref().map(|p| p.ask.clone())
}

fn sign_in(a: &mut App) {
  a.me = Some(Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: Some("mellen".into()),
    twitch_id: Some(1),
    names: vec!["mellen".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  a.hs_authed = true;
}

// a file of these settings, in the config folder where the app looks
fn put(s: &Settings) {
  store::write(FILE, &backup::export(s, "2026-11-30T00:00:00Z")).unwrap();
}

#[test]
fn a_missing_file_says_where_it_should_be_and_asks_nothing() {
  let mut a = app();
  a.ask_import();
  assert!(asking(&a).is_none() && a.screen.is_none());
  let line = said(&a);
  assert!(line.starts_with("nothing changed: no backup file at ") && line.contains(FILE), "{line}");
  assert!(line.contains(&store::shown(FILE)), "the path the row shows");
}

#[test]
fn a_bad_file_says_why_and_asks_nothing() {
  let mut a = app();
  for (file, want) in [
    ("vi=true", "not a heatsync settings file"),
    (
      "{\"kind\":\"heatsync-settings\",\"version\":1,\"sync\":{\"ui_settings\":{\"zebra\":\"x\"}}}",
      "zebra holds a value",
    ),
  ] {
    store::write(FILE, file).unwrap();
    a.ask_import();
    assert!(asking(&a).is_none(), "{file}");
    assert!(said(&a).contains(want), "{}", said(&a));
  }
  store::write(FILE, &" ".repeat(backup::MAX_BYTES as usize + 1)).unwrap();
  a.ask_import();
  assert!(asking(&a).is_none() && said(&a).contains("not a heatsync settings file"));
}

#[test]
fn a_file_equal_to_your_settings_asks_nothing() {
  let mut a = app();
  put(&a.set);
  a.ask_import();
  assert!(asking(&a).is_none());
  assert_eq!(said(&a), "the file matches your settings, nothing to change");
}

#[test]
fn signed_out_the_question_says_the_account_is_not_told() {
  let mut a = app();
  // vi rides the account; the zoom is this app's own
  put(&Settings { vi: true, zoom: 150, ..Settings::default() });
  a.ask_import();
  let q = asking(&a).expect("a question");
  assert!(q.contains(" settings in the file · 2 change here, 1 of them are account settings"), "{q}");
  assert!(q.contains("you are not signed in, so the account is not told"), "{q}");
  assert!(q.contains("0 not known here, skipped") && q.ends_with("y does it · any other key keeps"), "{q}");
  assert!(!a.set.vi, "asking changes nothing");
}

#[test]
fn signed_in_the_question_says_the_account_and_other_devices_follow() {
  let mut a = app();
  sign_in(&mut a);
  put(&Settings { vi: true, zoom: 150, ..Settings::default() });
  a.ask_import();
  let q = asking(&a).unwrap();
  assert!(q.contains("2 change here, 1 of them also on your account and other devices"), "{q}");
  // and it is true: the next wake sends the synced row up
  a.screen_key(Key::Character("y"), None);
  assert!(a.set.vi && a.set.zoom == 150);
  let patch = a.acct.outbound_now(&a.set, crate::util::time::now_ms(), true).expect("the account is told");
  assert_eq!(patch["viMode"], serde_json::json!(true));
}

#[test]
fn a_change_of_this_apps_own_rows_alone_is_here_only() {
  let mut a = app();
  sign_in(&mut a);
  put(&Settings { zoom: 150, ..Settings::default() });
  a.ask_import();
  let q = asking(&a).unwrap();
  assert!(q.contains("1 change here only"), "{q}");
}

#[test]
fn unknown_entries_are_counted_in_the_question() {
  let mut a = app();
  let f = serde_json::json!({ "kind": "heatsync-settings", "version": 1,
    "sync": { "ui_settings": { "viMode": true, "someNewSetting": 1, "another": 2 } } });
  store::write(FILE, &f.to_string()).unwrap();
  a.ask_import();
  let q = asking(&a).unwrap();
  assert!(q.starts_with("1 settings in the file") && q.contains("2 not known here, skipped"), "{q}");
}

#[test]
fn n_and_escape_change_nothing_and_y_takes_the_file_in() {
  let mut a = app();
  put(&Settings { vi: true, zoom: 150, ..Settings::default() });
  let mine = a.set;
  a.ask_import();
  a.screen_key(Key::Character("n"), None);
  assert!(asking(&a).is_none() && a.set == mine);
  a.ask_import();
  a.screen_key(Key::Named(NamedKey::Escape), None);
  assert!(asking(&a).is_none() && a.set == mine);
  // after a no, there is nothing left to say y to
  a.screen_key(Key::Character("y"), None);
  assert_eq!(a.set, mine);
  a.ask_import();
  a.screen_key(Key::Character("y"), None);
  assert!(a.set.vi && a.set.zoom == 150 && asking(&a).is_none());
  let n = backup::parse(&std::fs::read_to_string(store::path_of(FILE).unwrap()).unwrap()).unwrap();
  let took = n.apply(&Settings::default()).unwrap().1.took;
  assert_eq!(said(&a), format!("took {took} settings from the file, left out 0 this app does not have"));
}

#[test]
fn y_puts_the_files_values_on_the_settings_of_that_moment() {
  let mut a = app();
  // the file knows vi and the zoom, and says nothing of zebra
  let f = serde_json::json!({ "kind": "heatsync-settings", "version": 1,
    "sync": { "ui_settings": { "viMode": true } }, "desktop": { "zoom": 150 } });
  store::write(FILE, &f.to_string()).unwrap();
  assert!(a.set.zebra);
  a.ask_import();
  assert!(asking(&a).is_some());
  // while the question is open the account pushes a row the file lacks
  let st = vec![("zebra", serde_json::json!(false))];
  a.acct.inbound(&st, &mut a.set, crate::util::time::now_ms());
  assert!(!a.set.zebra, "the account's change landed");
  a.screen_key(Key::Character("y"), None);
  assert!(a.set.vi && a.set.zoom == 150, "the file applied");
  assert!(!a.set.zebra, "the account's change is still there");
  assert_eq!(said(&a), "took 2 settings from the file, left out 0 this app does not have");
}

fn refused_plain(a: &mut App) {
  a.ask_import();
  assert!(asking(a).is_none(), "nothing is asked");
  assert!(said(a).contains("not a heatsync settings file"), "{}", said(a));
}

// the file's path with its folder made, and nothing at it
fn clear_path() -> std::path::PathBuf {
  let path = store::path_of(FILE).unwrap();
  std::fs::create_dir_all(path.parent().unwrap()).unwrap();
  let _ = std::fs::remove_file(&path);
  let _ = std::fs::remove_dir(&path);
  path
}

#[test]
fn a_folder_where_the_file_should_be_is_refused_unread() {
  let mut a = app();
  let path = clear_path();
  std::fs::create_dir(&path).unwrap();
  refused_plain(&mut a);
  std::fs::remove_dir(&path).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_or_a_pipe_is_refused_unread() {
  let mut a = app();
  let path = clear_path();
  // a link to something endless: opening and reading it would never finish
  std::os::unix::fs::symlink("/dev/zero", &path).unwrap();
  refused_plain(&mut a);
  std::fs::remove_file(&path).unwrap();
  // a link to a real, good file is a link all the same
  let good = path.with_extension("real");
  std::fs::write(&good, backup::export(&Settings { vi: true, ..Settings::default() }, "x")).unwrap();
  std::os::unix::fs::symlink(&good, &path).unwrap();
  refused_plain(&mut a);
  std::fs::remove_file(&path).unwrap();
  std::fs::remove_file(&good).unwrap();
  // a pipe nobody writes to: opening it for reading would wait forever
  assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
  refused_plain(&mut a);
  std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_second_ask_that_refuses_or_finds_nothing_leaves_no_question_for_y() {
  let mut a = app();
  put(&Settings { vi: true, ..Settings::default() });
  a.ask_import();
  assert!(asking(&a).is_some());
  // the file is replaced by a bad one, and asked again
  store::write(FILE, "vi=true").unwrap();
  a.ask_import();
  assert!(asking(&a).is_none());
  a.screen_key(Key::Character("y"), None);
  assert!(!a.set.vi, "the older read is not applied");
  // and a file with nothing to change
  put(&Settings { vi: true, ..Settings::default() });
  a.ask_import();
  assert!(asking(&a).is_some());
  put(&a.set);
  a.ask_import();
  assert!(asking(&a).is_none());
  a.screen_key(Key::Character("y"), None);
  assert!(!a.set.vi);
}

#[test]
fn the_settings_screen_has_the_two_rows_and_both_commands_reach_them() {
  use crate::app::screen::Target;
  use crate::model::settings::{Local, local_cmd};
  let mut a = app();
  a.open_screen(crate::app::screen::Page::Settings);
  let (_, targets) = a.screen.as_ref().unwrap().lines(&a.set);
  assert!(targets.iter().any(|t| matches!(t, Target::Export)) && targets.iter().any(|t| matches!(t, Target::Import)));
  assert!(matches!(local_cmd("/exportsettings"), Some(Local::SettingsOut)));
  assert!(matches!(local_cmd("/importsettings"), Some(Local::SettingsIn)));
}
