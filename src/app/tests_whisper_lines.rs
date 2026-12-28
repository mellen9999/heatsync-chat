// a whisper or dm that lands while you are on another tab: one cyan line in the chat on screen, each its own

use super::*;
use crate::model::message::Kind as MsgKind;
use crate::model::whisper::{self, Whisper};
use crate::ui::theme;
use serde_json::json;

fn app() -> App {
  let (net, _rx) = Net::tap();
  App::new(net, vec!["fo_one".into()], false)
}

fn dm(id: u32, from: &str, text: &str) -> Whisper {
  let v = json!({"id": id, "from_user_id": 100 + id, "from_display_name": from, "content": text});
  whisper::parse_dm(&v, None).unwrap()
}

fn lines(a: &App) -> Vec<String> {
  a.tabs[a.active].view.msgs().map(|m| m.line_text()).collect()
}

fn to_whispers(a: &mut App) {
  let i = a.tab_of(Kind::Whispers).unwrap();
  a.select(i);
}

#[test]
fn a_whisper_on_another_tab_is_one_cyan_line_with_its_words() {
  let mut a = app();
  let before = lines(&a).len();
  a.on_whispers(vec![dm(1, "Bob", &"x".repeat(200))], true);
  let got = lines(&a);
  assert_eq!(got.len(), before + 1);
  assert_eq!(got.last().unwrap(), &format!("Bob ► you: {}", "x".repeat(200)));
  let m = a.tabs[a.active].view.msgs().next_back().unwrap();
  assert_eq!(
    (m.kind, m.x.as_deref().map(|x| x.words)),
    (MsgKind::Chat, Some(theme::cyan())),
    "a real chat row, its words cyan"
  );
  assert_eq!(&*m.nick, "Bob", "the name is the person's, drawn as a name");
}

#[test]
fn a_twitch_whisper_and_a_heatsync_dm_read_the_same_arrow() {
  let mut a = app();
  let mut w = dm(1, "Bob", "psst");
  w.who.via = whisper::Via::Twitch;
  a.on_whispers(vec![w], true);
  assert_eq!(lines(&a).last().unwrap(), "Bob ► you: psst");
}

#[test]
fn every_whisper_is_its_own_line_nothing_is_folded_away() {
  let mut a = app();
  let before = lines(&a).len();
  a.on_whispers(vec![dm(1, "Bob", "one")], true);
  a.on_whispers(vec![dm(2, "Bob", "two")], true);
  a.on_whispers(vec![dm(3, "Amy", "hey")], true);
  assert_eq!(lines(&a)[before..], ["Bob ► you: one", "Bob ► you: two", "Amy ► you: hey"]);
}

#[test]
fn a_blocked_sender_gets_no_line() {
  let mut a = app();
  crate::model::filter::edit(|f| f.block("Bob"));
  let before = lines(&a).len();
  a.on_whispers(vec![dm(1, "Bob", "hi")], true);
  assert_eq!(lines(&a).len(), before);
}

#[test]
fn nothing_shows_in_a_chat_for_history_or_on_the_whispers_tab() {
  let mut a = app();
  let before = lines(&a).len();
  a.on_whispers(vec![dm(1, "Bob", "old")], false);
  assert_eq!(lines(&a).len(), before, "history is not news");
  to_whispers(&mut a);
  let mine = lines(&a).len();
  a.on_whispers(vec![dm(3, "Bob", "here")], true);
  assert_eq!(lines(&a).len(), mine + 1, "the row itself, no extra line");
  assert_eq!(lines(&a).iter().filter(|l| l.contains("here")).count(), 1, "one row, no chat copy of it");
}

// the popup switch is gone: an old settings file that still holds it loads clean (not set aside, nobody signed out),
// and the whisper is a row whatever it said
#[test]
fn an_old_config_with_the_toast_key_loads_and_the_whisper_is_still_a_row() {
  use crate::{model::settings::Settings, store};
  for old in ["whisper_toast=false\n", "vi=true\nwhisper_toast=true\n"] {
    store::write("settings", old).unwrap();
    let s = Settings::load();
    assert_eq!(s.vi, old.contains("vi=true"));
    assert!(store::take_notes().is_empty(), "not set aside, not an error: {old:?}");
    assert!(!store::read("settings").unwrap().contains("whisper_toast"), "the key is dropped from the file");
    let mut a = app();
    a.set = s;
    let before = lines(&a).len();
    a.on_whispers(vec![dm(2, "Bob", "quiet")], true);
    assert_eq!(lines(&a).len(), before + 1, "{old:?}");
  }
}

fn every_line(a: &App) -> String {
  let mut all = String::new();
  for t in &a.tabs {
    for m in t.view.msgs() {
      all.push_str(&m.line_text());
      all.push('\n');
    }
  }
  all
}

#[test]
fn streamer_mode_hides_the_line_words_in_every_tab_and_off_brings_them_back() {
  use crate::model::schema::Fx;
  use crate::model::settings::Streamer as Mode;
  let mut a = app();
  a.on_whispers(vec![dm(1, "Bob", "secretwords")], true);
  // the first line stays behind in its tab while you move on and get another in a second one
  let first = a.active;
  let other = (0..a.tabs.len()).find(|&i| i != first && a.tabs[i].kind != Kind::Whispers).unwrap();
  a.select(other);
  a.on_whispers(vec![dm(2, "Amy", "moresecret")], true);
  assert!(every_line(&a).contains("secretwords") && every_line(&a).contains("moresecret"));
  a.set.streamer = Mode::On;
  a.applied(Fx::Streamer);
  let hidden = every_line(&a);
  assert!(!hidden.contains("secretwords") && !hidden.contains("moresecret"), "{hidden}");
  assert!(hidden.contains("Bob ► you") && hidden.contains("Amy ► you"));
  a.set.streamer = Mode::Off;
  a.applied(Fx::Streamer);
  assert!(every_line(&a).contains("Bob ► you: secretwords"));
}

#[test]
fn the_row_menu_replies_in_private_and_no_mod_chip_reaches_it() {
  let mut a = app();
  let mut w = dm(1, "Bob", "psst");
  w.who.via = whisper::Via::Twitch;
  w.who.login = "bob".into();
  a.on_whispers(vec![w], true);
  let id = a.tabs[a.active].view.msgs().next_back().unwrap().id.clone();
  let (h, i) = (a.chat_area().h, a.active);
  assert!(a.tabs[i].view.select_id(&id, &mut a.res, h), "the row is on screen to pick");
  assert!(a.whisper_line_reply(None), "reply on the line is the app's own");
  assert_eq!(a.line.text, "/w bob ");
  assert_eq!(a.whisper_line_of(&id).map(|(_, l)| l), Some("bob".into()));
  assert!(a.whisper_line_of("not-a-line").is_none());
}
