// the list screens (muted & blocked people, filter rules, ban reasons…): reached from settings, x removes
// and a adds through the slash commands' own paths
use super::lists::Kind;
use super::screen::{Page, Target};
use super::*;
use crate::model::filter;
use crate::ui::sheet::L;
use winit::keyboard::{Key, NamedKey};

fn boot() -> App {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app
}

fn press(app: &mut App, k: &'static str) {
  app.on_key(Key::Character(k), Some(k));
}

fn type_in(app: &mut App, s: &str) {
  for c in s.chars() {
    let t = c.to_string();
    app.on_key(Key::Character(&t), Some(&t));
  }
}

fn rows(app: &App) -> Vec<String> {
  let s = app.screen.as_ref().unwrap();
  let (lines, _) = s.lines(&app.set);
  lines.into_iter().filter_map(|l| if let L::Row { a, b, .. } = l { Some(format!("{a}|{b}")) } else { None }).collect()
}

// settings → the row → enter, the way a person gets there
fn via_settings(app: &mut App, id: &str) {
  app.open_screen(Page::Settings);
  let s = app.screen.as_mut().unwrap();
  let (lines, targets) = s.lines(&app.set);
  let at = targets.iter().position(|t| matches!(t, Target::Def(d) if d.id == id)).expect("a settings row");
  s.st.at = at;
  s.st.settle(&lines);
  app.on_key(Key::Named(NamedKey::Enter), None);
}

#[test]
fn muted_blocked_and_hidden_people_are_listed_and_x_lets_them_back() {
  let mut app = boot();
  app.mute("ann", None);
  app.mute("bob", Some(now_ms() + 2 * 3_600_000));
  app.block("cy");
  app.filter_cmd(crate::model::filtercmd::Cmd::Hide("dee".into(), true));
  via_settings(&mut app, "people");
  assert_eq!(app.screen.as_ref().unwrap().page(), Page::List);
  assert_eq!(rows(&app), ["ann|muted · forever", "bob|muted · 2h left", "cy|blocked", "dee|hidden in this tab"]);
  // x on each, top row each time
  press(&mut app, "x");
  assert!(!filter::with(|f| f.muted("ann", now_ms())) && filter::with(|f| f.muted("bob", now_ms())));
  press(&mut app, "x");
  assert!(!filter::with(|f| f.muted("bob", now_ms())));
  press(&mut app, "x");
  assert!(!filter::with(|f| f.blocked("cy")));
  press(&mut app, "x");
  assert!(!app.tabs[app.active].view.hidden_user("dee"));
  assert_eq!(rows(&app), ["nobody muted, blocked or hidden|"]);
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.screen.is_none());
}

#[test]
fn enter_on_a_person_opens_their_card() {
  let mut app = boot();
  app.block("cy");
  app.list_open(Kind::People);
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen.is_none() && app.card().is_some_and(|c| &*c.who.login == "cy"));
}

#[test]
fn filter_rules_add_with_a_and_delete_with_x() {
  let mut app = boot();
  via_settings(&mut app, "filter_rules");
  assert_eq!(rows(&app), ["nothing yet|", "add…|a"]);
  press(&mut app, "a");
  type_in(&mut app, "highlight keyword Loot");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(filter::with(|f| f.rules().len()), 1);
  assert_eq!(rows(&app)[0], "on highlight keyword Loot|");
  // the field stays for the next one; esc, esc ends it
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(!app.screen.as_ref().unwrap().typing());
  press(&mut app, "x");
  assert_eq!(filter::with(|f| f.rules().len()), 0);
  // enter on the add row starts typing too
  press(&mut app, "j");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen.as_ref().unwrap().typing());
}

#[test]
fn rules_and_ban_reasons_each_have_a_list() {
  let mut app = boot();
  for (id, text, check) in [("ban_reasons", "spam", 0), ("filter_rules", "hide keyword nope", 1)] {
    via_settings(&mut app, id);
    press(&mut app, "a");
    type_in(&mut app, text);
    app.on_key(Key::Named(NamedKey::Enter), None);
    app.on_key(Key::Named(NamedKey::Escape), None);
    let n = filter::with(|f| [f.reasons().len(), f.rules().len()][check]);
    assert_eq!(n, 1, "{id} added");
    assert!(rows(&app).len() == 2, "{id}: {:?}", rows(&app));
    press(&mut app, "x");
    let n = filter::with(|f| [f.reasons().len(), f.rules().len()][check]);
    assert_eq!(n, 0, "{id} deleted");
    app.close_screen();
  }
}

#[test]
fn a_bad_rule_says_why_under_the_list() {
  let mut app = boot();
  app.list_open(Kind::Rules);
  press(&mut app, "a");
  type_in(&mut app, "zap");
  app.on_key(Key::Named(NamedKey::Enter), None);
  let tip = app.screen.as_ref().unwrap().ls.as_ref().unwrap().tip().to_owned();
  assert!(tip.starts_with("usage: /rule"), "{tip}");
}

// the hints lead with plain words; the kind words and the regex syntax wait behind ?
#[test]
fn list_hints_lead_with_plain_words_and_keep_the_syntax_behind_a_question_mark() {
  let mut app = boot();
  let tip = |app: &App| app.screen.as_ref().unwrap().ls.as_ref().unwrap().tip().to_owned();
  app.list_open(Kind::Rules);
  assert!(tip(&app).starts_with("type hide or highlight, then a word: hide spoilers"), "{}", tip(&app));
  assert!(!tip(&app).contains("msgtype"));
  press(&mut app, "?");
  assert!(app.screen_is(Page::List), "? stays in the list");
  assert!(tip(&app).contains("msgtype") && tip(&app).contains("regex"), "{}", tip(&app));
  app.list_open(Kind::Alerts);
  assert!(!tip(&app).contains("regex") && tip(&app).contains("a word or phrase"), "{}", tip(&app));
  press(&mut app, "?");
  assert!(tip(&app).contains("regex ^hi") && tip(&app).contains("#channel"), "{}", tip(&app));
  // a list with nothing more to say hands ? on to the settings
  app.list_open(Kind::Reasons);
  press(&mut app, "?");
  assert!(app.screen_is(Page::Settings));
}

// a word with no kind in front is a keyword; a kind word alone is not
#[test]
fn a_rule_typed_in_plain_words_is_a_keyword_rule() {
  let mut app = boot();
  app.list_open(Kind::Rules);
  press(&mut app, "a");
  type_in(&mut app, "hide big spoiler");
  app.on_key(Key::Named(NamedKey::Enter), None);
  let described = filter::with(|f| f.rules().describe());
  assert!(described.iter().any(|d| d.contains("hide keyword big spoiler")), "{described:?}");
  filter::edit(|f| f.rules_mut().remove("1"));
}

// the mod toolbar's buttons: enter on the row opens a list, enter on a button turns it on or off and saves
#[test]
fn the_mod_buttons_row_opens_a_list_of_buttons_to_switch() {
  use crate::model::modbar;
  let mut app = boot();
  app.set.mod_buttons = 0;
  via_settings(&mut app, "mod_buttons");
  assert!(app.screen_is(Page::List), "the screen stays and shows the buttons");
  let list = rows(&app);
  assert_eq!(list.len(), modbar::CATALOG.len());
  assert_eq!(list[0], "x \u{b7} delete the line|off");
  assert!(list.iter().all(|r| r.ends_with("|off")));
  // enter switches the picked one on; the next one on too
  app.on_key(Key::Named(NamedKey::Enter), None);
  press(&mut app, "j");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(app.set.mod_buttons, 0b11);
  assert!(rows(&app)[0].ends_with("|on") && rows(&app)[1].ends_with("|on") && rows(&app)[2].ends_with("|off"));
  // and off again
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(app.set.mod_buttons, 0b01);
  // nothing to add, nothing to delete
  press(&mut app, "x");
  press(&mut app, "a");
  assert_eq!(app.set.mod_buttons, 0b01);
  assert!(!app.screen.as_ref().unwrap().ls.as_ref().unwrap().adding);
}

// a block outlives its emote: once it stops drawing nothing on screen offers the unblock, so the emote
// settings list every block by name and x lets one draw again
#[test]
fn blocked_emotes_are_listed_by_name_and_x_lets_one_draw_again() {
  use crate::emotes::block::Scope;
  let mut app = boot();
  app.res.blocked.block("Zed", "https://cdn.7tv.app/emote/ZED/1x.webp", Scope::Channel);
  app.res.blocked.block("Abe", "https://cdn.betterttv.net/emote/ABE/1x.webp", Scope::Channel);
  via_settings(&mut app, "blocked_emotes");
  assert_eq!(rows(&app), ["Abe|", "Zed|"], "by name, nothing to add");
  press(&mut app, "x");
  assert!(!app.res.blocked.contains("Abe", "https://cdn.betterttv.net/emote/ABE/1x.webp"));
  assert!(app.res.blocked.contains("Zed", "https://cdn.7tv.app/emote/ZED/1x.webp"), "the other stays");
  assert_eq!(rows(&app), ["Zed|"]);
  press(&mut app, "x");
  assert_eq!(rows(&app), ["no emotes blocked|"]);
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.screen.is_none());
}

// the account's list is hashes only: a block made on another device shows by the start of its key, x frees
// it and tells the account, and the account's refusal puts it back in the list
#[test]
fn a_block_from_another_device_is_listed_and_freed_through_the_account() {
  use crate::emotes::block::Entry;
  use crate::net::emote_ops::EmoteCmd;
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.me = Some(crate::net::auth::Me {
    username: "m".into(),
    platform: "twitch".into(),
    twitch: Some("m".into()),
    twitch_id: Some(1),
    names: vec!["m".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.res.blocked.set_server(vec!["OTHERDEVICEKEY".into()]);
  via_settings(&mut app, "blocked_emotes");
  let sent = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::net::Cmd>| -> Vec<EmoteCmd> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let crate::net::Cmd::Emote(e) = c { Some(e) } else { None })
      .collect()
  };
  assert!(sent(&mut rx).iter().any(|c| matches!(c, EmoteCmd::Blocked)), "opening it asks the account again");
  assert_eq!(rows(&app), ["OTHERDEV|from your account"]);
  press(&mut app, "x");
  assert_eq!(rows(&app), ["no emotes blocked|"]);
  assert!(matches!(&sent(&mut rx)[..], [EmoteCmd::Unblock { hashes, .. }] if hashes == &["OTHERDEVICEKEY"]));
  // refused: the block is back, and the open list shows it again
  app.on_net(crate::net::NetEvent::EmoteUndone {
    block: false,
    name: "OTHERDEV".into(),
    hashes: vec!["OTHERDEVICEKEY".into()],
  });
  assert!(app.res.blocked.entries().iter().any(|(e, _)| *e == Entry::Key("OTHERDEVICEKEY".into())));
  assert_eq!(rows(&app), ["OTHERDEV|"]);
}
