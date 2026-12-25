// the age step before an adult switch goes on: no yes, nothing adult shows and the switch asks first; a yes
// turns it on and is kept across a restart; any other key is a no; turning off never asks; signed in, the account
// has to take the yes
use super::App;
use crate::heatsync::content::{Cat, shown};
use crate::i18n::t;
use crate::model::adult;
use crate::model::schema::def;
use crate::model::settings::Settings;
use crate::net::auth::Me;
use crate::net::{Cmd, Net, NetEvent, social};
use crate::store;
use winit::keyboard::{Key, NamedKey};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn app() -> (App, Asked) {
  let (net, asked) = Net::tap();
  (App::new(net, vec!["fo_one".into()], false), asked)
}

fn said(a: &App) -> String {
  a.tabs[a.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
}

fn sign_in(a: &mut App) {
  a.me = Some(Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  a.hs_authed = true;
}

fn sent(asked: &mut Asked) -> Vec<Cmd> {
  std::iter::from_fn(|| asked.try_recv().ok()).collect()
}

fn press_pill(a: &mut App, id: &str) {
  a.flip(def(id).expect("a row"));
}

fn asking(a: &App) -> bool {
  a.screen.as_ref().is_some_and(|s| s.ask_age.is_some())
}

fn answer(a: &mut App, key: &'static str) {
  a.screen_key(Key::Character(key), None);
}

#[test]
fn the_pill_with_no_yes_shows_nothing_adult_and_asks_first() {
  let (mut a, _) = app();
  assert!(!adult::confirmed());
  press_pill(&mut a, "show_nsfw");
  assert!(!a.set.show_nsfw, "nothing changes until the yes");
  assert!(asking(&a) && a.screen_is(super::screen::Page::Settings), "the settings open on the question");
  assert!(!shown(Cat::Sexual));
  assert_eq!(t("app.adult.ask"), "are you 18 or older? y = yes, any other key = no");
}

#[test]
fn a_yes_turns_it_on_and_keeps_the_answer_on_this_device() {
  let (mut a, _) = app();
  press_pill(&mut a, "show_nsfw");
  answer(&mut a, "y");
  assert!(a.set.show_nsfw && shown(Cat::Sexual));
  assert!(adult::confirmed() && !asking(&a));
  assert_eq!(store::read("age").as_deref(), Some("18+\n"));
  assert!(Settings::load().show_nsfw, "saved");
  assert!(said(&a).starts_with("got it, remembered on this device: "), "{}", said(&a));
}

#[test]
fn a_restart_keeps_the_yes_and_the_switch() {
  let (mut a, _) = app();
  press_pill(&mut a, "show_violence");
  answer(&mut a, "y");
  drop(a);
  crate::heatsync::content::set_shown([]);
  let (b, _) = app();
  assert!(b.set.show_violence && shown(Cat::Violence), "the switch and the rule both come back");
  // and the question is not asked again for the next switch
  let mut b = b;
  press_pill(&mut b, "show_hate");
  assert!(b.set.show_hate && !asking(&b));
}

#[test]
fn any_other_key_is_a_no_and_the_switch_stays_off() {
  for key in ["n", "Y", " ", "q"] {
    let (mut a, _) = app();
    press_pill(&mut a, "show_drugs");
    assert!(asking(&a));
    answer(&mut a, key);
    assert!(!a.set.show_drugs && !shown(Cat::Drugs), "{key:?}");
    assert!(!adult::confirmed() && !asking(&a) && store::read("age").is_none(), "{key:?}");
    assert_eq!(said(&a), t("app.adult.no"));
    assert!(!Settings::load().show_drugs);
  }
  let (mut a, _) = app();
  press_pill(&mut a, "show_drugs");
  a.screen_key(Key::Named(NamedKey::Escape), None);
  assert!(!a.set.show_drugs && !adult::confirmed(), "escape is a no too");
}

#[test]
fn a_restart_keeps_a_no_and_a_hand_edited_file_cannot_grant_it() {
  store::write("settings", "show_nsfw=true\nshow_hate=true\n").unwrap();
  let (a, _) = app();
  assert!(!a.set.show_nsfw && !a.set.show_hate, "the file's on is put off with no yes on this device");
  assert!(!shown(Cat::Sexual) && !shown(Cat::Hate));
}

#[test]
fn turning_one_off_needs_no_question() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  press_pill(&mut a, "show_nsfw");
  assert!(a.set.show_nsfw);
  // the yes is gone (a new device, a cleared folder): off still asks nothing
  store::remove("age");
  press_pill(&mut a, "show_nsfw");
  assert!(!a.set.show_nsfw && !asking(&a) && !shown(Cat::Sexual));
}

#[test]
fn the_slash_switch_asks_too_and_does_not_say_it_is_on() {
  let (mut a, _) = app();
  a.set_switch(def("show_nsfw").unwrap(), true);
  assert!(asking(&a) && !a.set.show_nsfw);
  a.local(crate::model::settings::Local::Switch("show_nsfw", true));
  assert!(!a.set.show_nsfw && said(&a) != "show nsfw on", "{}", said(&a));
}

#[test]
fn a_backup_that_turns_one_on_leaves_it_off_with_no_yes() {
  let (mut a, _) = app();
  a.adopt(Settings { show_nsfw: true, zoom: 150, ..Settings::default() });
  assert!(!a.set.show_nsfw && !shown(Cat::Sexual));
  assert_eq!(a.set.zoom, 150, "the rest of the file still lands");
  assert_eq!(said(&a), t("app.adult.no"));
}

#[test]
fn signed_in_the_account_has_to_take_the_yes() {
  let (mut a, mut asked) = app();
  sign_in(&mut a);
  press_pill(&mut a, "show_nsfw");
  answer(&mut a, "y");
  assert!(sent(&mut asked).iter().any(|c| matches!(c, Cmd::Social(social::Cmd::AgeVerify))));
  assert!(!a.set.show_nsfw && !adult::confirmed(), "nothing until the account answers");
  a.on_net(NetEvent::AgeVerified(Ok(())));
  assert!(a.set.show_nsfw && shown(Cat::Sexual) && adult::confirmed());
}

#[test]
fn signed_in_a_refused_yes_keeps_it_off_and_says_the_servers_words() {
  let (mut a, mut asked) = app();
  sign_in(&mut a);
  press_pill(&mut a, "show_nsfw");
  answer(&mut a, "y");
  sent(&mut asked);
  a.on_net(NetEvent::AgeVerified(Err("set your birth year before verifying your age".into())));
  assert!(!a.set.show_nsfw && !shown(Cat::Sexual) && !adult::confirmed());
  assert!(said(&a).contains("set your birth year before verifying your age"), "{}", said(&a));
  // a late answer with nothing waiting changes nothing
  a.on_net(NetEvent::AgeVerified(Ok(())));
  assert!(!a.set.show_nsfw && !adult::confirmed());
}

#[test]
fn an_account_the_site_knows_as_adult_is_a_yes_without_asking() {
  let (mut a, _) = app();
  sign_in(&mut a);
  a.on_net(NetEvent::AgeKnown);
  assert!(adult::confirmed());
  press_pill(&mut a, "show_nsfw");
  assert!(a.set.show_nsfw && !asking(&a));
  // signed out, a stray frame is no yes
  let (mut b, _) = app();
  store::remove("age");
  b.on_net(NetEvent::AgeKnown);
  assert!(!adult::confirmed());
}

#[test]
fn the_account_saying_on_cannot_turn_one_on_here_with_no_yes() {
  let (mut a, _) = app();
  sign_in(&mut a);
  a.on_net(NetEvent::ContentPrefs(vec![
    (Cat::Sexual, crate::heatsync::content::Half::Emotes, true),
    (Cat::Sexual, crate::heatsync::content::Half::Media, true),
  ]));
  assert!(!a.set.show_nsfw && !shown(Cat::Sexual));
}

// the account wins over this device: a signed-in account the site calls under 18 (or one that cannot be verified,
// the site's `age_blocked`) keeps every adult switch off whatever the device's `18+` file says; signing out goes back
// to the device's own answer, and the file is never touched

#[test]
fn a_signed_in_minor_stays_restricted_though_the_device_says_18_plus() {
  let (mut a, mut asked) = app();
  adult::confirm().unwrap();
  sign_in(&mut a);
  a.on_net(NetEvent::AgeBlocked(true));
  assert!(!adult::confirmed(), "the account wins");
  press_pill(&mut a, "show_nsfw");
  assert!(!a.set.show_nsfw && !shown(Cat::Sexual), "it stays off");
  assert!(!asking(&a), "no question: a yes would change nothing");
  assert!(sent(&mut asked).iter().all(|c| !matches!(c, Cmd::Social(social::Cmd::AgeVerify))));
  assert_eq!(said(&a), t("app.adult.account"));
  assert_eq!(t("app.adult.account"), "mature filters unlock the year you turn 18. turn one on then and confirm 18+.");
  assert_eq!(store::read("age").as_deref(), Some("18+\n"), "the device file is left as it was");
}

#[test]
fn a_switch_already_on_goes_off_when_the_account_says_minor() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  press_pill(&mut a, "show_violence");
  assert!(a.set.show_violence && shown(Cat::Violence));
  sign_in(&mut a);
  a.on_net(NetEvent::AgeBlocked(true));
  assert!(!a.set.show_violence && !shown(Cat::Violence));
  assert!(!Settings::load().show_violence, "saved off");
  assert_eq!(said(&a), t("app.adult.account"));
  assert_eq!(store::read("age").as_deref(), Some("18+\n"));
}

#[test]
fn a_signed_in_adult_is_allowed() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  sign_in(&mut a);
  a.on_net(NetEvent::AgeBlocked(false));
  assert!(adult::confirmed());
  press_pill(&mut a, "show_nsfw");
  assert!(a.set.show_nsfw && shown(Cat::Sexual) && !asking(&a));
}

#[test]
fn signed_out_the_device_answer_is_back_and_the_file_was_never_touched() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  sign_in(&mut a);
  a.on_net(NetEvent::AgeBlocked(true));
  assert!(!adult::confirmed());
  a.me = None;
  a.on_net(NetEvent::Me(None));
  assert!(adult::confirmed(), "signed out: the device's own 18+");
  assert_eq!(store::read("age").as_deref(), Some("18+\n"));
  press_pill(&mut a, "show_nsfw");
  assert!(a.set.show_nsfw && shown(Cat::Sexual));
  // a late word from the account after signing out changes nothing
  a.on_net(NetEvent::AgeBlocked(true));
  assert!(adult::confirmed());
}

#[test]
fn a_signed_in_minor_with_no_device_file_is_not_given_a_yes_either() {
  let (mut a, _) = app();
  sign_in(&mut a);
  a.on_net(NetEvent::AgeBlocked(true));
  press_pill(&mut a, "show_nsfw");
  assert!(!a.set.show_nsfw && !asking(&a) && store::read("age").is_none());
  assert_eq!(said(&a), t("app.adult.account"));
  // the account's own yes cannot reach a blocked one either
  a.on_net(NetEvent::AgeKnown);
  assert!(!adult::confirmed());
}

#[test]
fn a_backup_cannot_turn_one_on_for_a_minor_and_says_why() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  sign_in(&mut a);
  a.on_net(NetEvent::AgeBlocked(true));
  a.adopt(Settings { show_nsfw: true, zoom: 150, ..Settings::default() });
  assert!(!a.set.show_nsfw && !shown(Cat::Sexual));
  assert_eq!(a.set.zoom, 150);
  assert_eq!(said(&a), t("app.adult.account"));
}

#[test]
fn the_account_growing_up_lets_the_next_flip_through() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  sign_in(&mut a);
  a.on_net(NetEvent::AgeBlocked(true));
  a.on_net(NetEvent::AgeBlocked(false));
  press_pill(&mut a, "show_nsfw");
  assert!(a.set.show_nsfw);
}

// the account's word cannot be read (the settings read failed, or the server left `age_blocked` out): the last word
// this device heard from that account decides, and with none the adult switches stay off for the session. only the
// account id, a yes/no and a time are kept; the switches on disk are not touched

use crate::model::agecheck;

fn signed_in_as(a: &mut App, id: &str) {
  sign_in(a);
  a.hs_uid = Some(id.into());
}

#[test]
fn a_failed_read_with_a_saved_blocked_word_keeps_it_off() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  signed_in_as(&mut a, "77");
  agecheck::put("77", true, 1);
  a.on_net(NetEvent::AgeUnknown);
  assert!(!adult::confirmed() && adult::blocked());
  press_pill(&mut a, "show_nsfw");
  assert!(!a.set.show_nsfw && !shown(Cat::Sexual) && !asking(&a));
  assert_eq!(said(&a), t("app.adult.account"));
  assert_eq!(store::read("age").as_deref(), Some("18+\n"));
}

#[test]
fn a_failed_read_with_a_saved_adult_word_is_the_device_answer() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  signed_in_as(&mut a, "77");
  agecheck::put("77", false, 1);
  a.on_net(NetEvent::AgeUnknown);
  assert!(adult::confirmed() && !adult::blocked());
  press_pill(&mut a, "show_nsfw");
  assert!(a.set.show_nsfw && shown(Cat::Sexual));
}

#[test]
fn a_saved_word_is_that_accounts_own() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  agecheck::put("5", true, 1);
  signed_in_as(&mut a, "77");
  a.on_net(NetEvent::AgeUnknown);
  assert!(!adult::confirmed(), "another account's word is no word: unknown, off");
  assert!(adult::unknown());
}

#[test]
fn a_failed_read_with_no_saved_word_keeps_it_off_says_why_and_leaves_the_switches_on_disk() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  press_pill(&mut a, "show_violence");
  assert!(Settings::load().show_violence);
  signed_in_as(&mut a, "77");
  a.on_net(NetEvent::AgeUnknown);
  assert!(!adult::confirmed() && adult::unknown());
  assert_eq!(said(&a), t("app.adult.unchecked"));
  assert_eq!(t("app.adult.unchecked"), "couldn't check your account's age setting — try again later");
  assert!(!shown(Cat::Violence), "nothing adult shows");
  assert!(a.set.show_violence && Settings::load().show_violence, "the switch itself is unchanged, here and on disk");
  press_pill(&mut a, "show_nsfw");
  assert!(!a.set.show_nsfw && !asking(&a));
  assert_eq!(said(&a), t("app.adult.unchecked"));
  assert_eq!(store::read("age").as_deref(), Some("18+\n"));
}

#[test]
fn a_failed_read_with_no_account_id_yet_is_unknown_too() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  sign_in(&mut a);
  a.hs_uid = None;
  a.on_net(NetEvent::AgeUnknown);
  assert!(!adult::confirmed() && adult::unknown());
  a.on_net(NetEvent::AgeBlocked(false));
  assert!(adult::confirmed(), "a good read clears it");
  assert!(store::read("agecheck").is_none(), "with no id there is nothing to key a word by");
}

#[test]
fn a_good_read_clears_unknown_and_signing_out_is_the_device_answer() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  signed_in_as(&mut a, "77");
  a.on_net(NetEvent::AgeUnknown);
  assert!(!adult::confirmed());
  a.on_net(NetEvent::AgeBlocked(false));
  assert!(adult::confirmed() && !adult::unknown());
  a.on_net(NetEvent::AgeUnknown);
  assert!(agecheck::get("77") == Some(false), "the good word was kept: adult");
  assert!(adult::confirmed(), "so the next failed read is the device answer");
  agecheck::put("77", true, 2);
  a.on_net(NetEvent::AgeUnknown);
  assert!(!adult::confirmed());
  a.me = None;
  a.on_net(NetEvent::Me(None));
  assert!(adult::confirmed() && !adult::unknown() && !adult::blocked());
  assert_eq!(store::read("age").as_deref(), Some("18+\n"));
  a.on_net(NetEvent::AgeUnknown);
  assert!(adult::confirmed(), "a late word after signing out changes nothing");
}

#[test]
fn every_good_read_overwrites_the_saved_word_and_the_file_holds_nothing_else() {
  let (mut a, _) = app();
  signed_in_as(&mut a, "77");
  a.on_net(NetEvent::AgeBlocked(true));
  assert_eq!(agecheck::get("77"), Some(true));
  a.on_net(NetEvent::AgeBlocked(false));
  assert_eq!(agecheck::get("77"), Some(false), "an account that grew up is saved as adult");
  a.on_net(NetEvent::AgeBlocked(true));
  assert_eq!(agecheck::get("77"), Some(true));
  let raw = store::read("agecheck").unwrap();
  let cols: Vec<&str> = raw.trim().split('\t').collect();
  assert_eq!(cols.len(), 3, "{raw:?}: id, yes/no, time");
  assert_eq!((cols[0], cols[1]), ("77", "1"));
  assert!(cols[2].bytes().all(|b| b.is_ascii_digit()));
}

#[test]
fn a_switch_on_goes_off_in_memory_only_when_the_saved_word_is_blocked() {
  let (mut a, _) = app();
  adult::confirm().unwrap();
  press_pill(&mut a, "show_hate");
  signed_in_as(&mut a, "77");
  agecheck::put("77", true, 1);
  a.on_net(NetEvent::AgeUnknown);
  assert!(!a.set.show_hate && !Settings::load().show_hate, "a known minor's switches go off, as with a read");
}
