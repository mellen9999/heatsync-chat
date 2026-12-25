// your emotes kept on this device, the whole app headless: a saved picture and the word you gave it, what a line
// ships, what a ticket carries, what a sent pick saves, and the one question a sign-in asks
use super::*;
use crate::emotes::list::{State, encode_code};
use crate::emotes::yours::entry_of;
use crate::i18n::{f, t};
use crate::model::catalog::{Hit, Registry, Source};
use crate::model::message::Platform;
use crate::net::ticketmint::Pick;
use crate::net::{Cmd, Net};

const CAT: &str = "https://cdn.7tv.app/emote/60ae958e229664e8667aea38/1x.webp";
const DOG: &str = "https://cdn.7tv.app/emote/60ae958e229664e8667aea39/1x.webp";

fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.on_grant(Platform::Twitch, Some("me_dev".into()));
  (app, rx)
}

fn me() -> crate::net::auth::Me {
  crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

fn picked(name: &str, url: &str) -> Registry {
  let mut r = Registry::default();
  r.track(&Hit { name: name.into(), url: url.into(), source: Source::SevenTv, zero_width: false });
  r
}

fn cmds(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> {
  std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

// signed out: a save, then a word of your own for it. the line ships the picture's own name, and the ticket the
// line carries files that picture under that name, so another heatsync app draws it
#[test]
fn a_signed_out_save_and_rename_ships_the_real_name_and_files_it_for_a_ticket() {
  let (mut app, mut rx) = app();
  app.yours_save("zzcatLol", CAT, false);
  app.yours_rename("zzcatLol", "kek");
  assert_eq!(app.res.yours.entries().len(), 1);
  assert_eq!(app.res.yours.entries()[0].word(), "kek");
  let (text, yours) = app.ship_text("kek hi kek".into(), &Registry::default());
  assert_eq!(text, "zzcatLol hi zzcatLol");
  assert_eq!(yours.len(), 1);
  assert_eq!((&*yours[0].0, &*yours[0].1), ("zzcatLol", CAT));
  let to = [(Platform::Twitch, Box::<str>::from("fo_one"))];
  app.mint_ticket(&to, &text, &Registry::default(), &yours, "hsc-1");
  let asked: Vec<_> =
    cmds(&mut rx).into_iter().filter_map(|c| if let Cmd::Mint(a) = c { Some(a) } else { None }).collect();
  assert_eq!(asked.len(), 1);
  assert_eq!(
    asked[0].picks,
    [Pick { name: "zzcatLol".into(), provider: "7tv", id: "60ae958e229664e8667aea38".into() }]
  );
}

// a line with nothing of yours in it goes out as typed
#[test]
fn a_line_with_no_word_of_yours_ships_as_typed() {
  let (mut app, _rx) = app();
  app.yours_save("zzcatLol", CAT, false);
  app.yours_rename("zzcatLol", "kek");
  let (text, yours) = app.ship_text("zzcatLol hello kekw".into(), &Registry::default());
  assert_eq!(text, "zzcatLol hello kekw");
  assert!(yours.is_empty());
}

// only a sent CATALOG pick saves, and only when it went out: a pick that never left the box saves nothing
#[test]
fn a_sent_catalog_pick_saves_signed_out_and_nothing_else_does() {
  let (mut app, _rx) = app();
  assert!(app.ship_picks("zzdogLol hi", &Registry::default()).is_empty());
  assert!(app.res.yours.is_empty(), "no pick, nothing saved");
  let vouched = app.ship_picks("zzdogLol hi", &picked("zzdogLol", DOG));
  assert!(vouched.is_empty(), "signed out vouches nothing");
  assert_eq!(app.res.yours.entries().iter().map(|e| e.word()).collect::<Vec<_>>(), ["zzdogLol"]);
  // the same picture again is no second entry
  app.ship_picks("zzdogLol again", &picked("zzdogLol", DOG));
  assert_eq!(app.res.yours.len(), 1);
}

// a code another device made joins this list, and the list's own code reads back to the same list
#[test]
fn a_code_loads_into_the_list() {
  let (mut app, _rx) = app();
  let cat = entry_of("zzcatLol", CAT, false).unwrap();
  let dog = entry_of("zzdogLol", DOG, false).unwrap().named("woof");
  let code = encode_code(&State { entries: vec![cat, dog], favs: vec![] });
  app.on_code_pasted(Ok(code));
  assert_eq!(app.res.yours.entries().iter().map(|e| e.word()).collect::<Vec<_>>(), ["zzcatLol", "woof"]);
  app.on_code_pasted(Ok("not a code".into()));
  assert_eq!(app.res.yours.len(), 2, "a bad code changes nothing");
}

// signing in with a list asks once and sends nothing before the yes
#[test]
fn a_sign_in_with_a_list_asks_and_posts_nothing_before_yes() {
  let (mut app, mut rx) = app();
  app.yours_save("zzcatLol", CAT, false);
  cmds(&mut rx);
  app.me = Some(me());
  app.yours_offer();
  assert!(app.overlay.is_some(), "the question is up");
  assert!(cmds(&mut rx).iter().all(|c| !matches!(c, Cmd::Bring(_) | Cmd::Emote(_))), "nothing sent yet");
  app.yours_bring();
  let sent = cmds(&mut rx);
  let brought: Vec<_> = sent.iter().filter_map(|c| if let Cmd::Bring(l) = c { Some(l.len()) } else { None }).collect();
  assert_eq!(brought, [1]);
}

// "keep on this device" is asked once per account
#[test]
fn keep_on_this_device_is_not_asked_again() {
  let (mut app, _rx) = app();
  app.yours_save("zzcatLol", CAT, false);
  app.me = Some(me());
  app.yours_offer();
  assert!(app.overlay.is_some());
  app.overlay = None;
  app.yours_keep();
  app.yours_offer();
  assert!(app.overlay.is_none(), "answered once: not asked again");
}

fn run(app: &mut App, text: &str) -> String {
  app.line.set_text(text.into());
  app.send();
  app.tabs[app.active].view.msgs().last().map(|m| m.body.to_string()).unwrap_or_default()
}

fn words(app: &App) -> Vec<String> {
  app.res.yours.entries().iter().map(|e| e.word().to_owned()).collect()
}

// signed out, with no account: undo and redo walk the list, a removed picture comes back by its word, and every line
// says what happened
#[test]
fn signed_out_undo_redo_and_a_removed_picture_back() {
  let (mut app, _rx) = app();
  app.me = None;
  assert_eq!(run(&mut app, "/emotes undo"), t("app.yours.nothing"));
  app.yours_save("zzcatLol", CAT, false);
  app.yours_save("zzdogLol", DOG, false);
  app.yours_remove(&crate::emotes::yours::picture_url(&entry_of("zzdogLol", DOG, false).unwrap()));
  assert_eq!(words(&app), ["zzcatLol"]);
  assert!(run(&mut app, "/emotes removed").contains("zzdogLol"));
  assert_eq!(run(&mut app, "/emotes undo"), t("app.yours.undone"));
  assert_eq!(words(&app), ["zzcatLol", "zzdogLol"]);
  assert_eq!(run(&mut app, "/emotes redo"), t("app.yours.redone"));
  assert_eq!(words(&app), ["zzcatLol"]);
  assert_eq!(run(&mut app, "/emotes restore zzdogLol"), f("app.yours.restored", &[("name", "zzdogLol")]));
  assert_eq!(words(&app), ["zzcatLol", "zzdogLol"]);
  assert_eq!(run(&mut app, "/emotes restore nope"), f("app.yours.restore_gone", &[("name", "nope")]));
  // a restart reads the same trail
  let again = crate::emotes::yours::Yours::load();
  assert_eq!(again.entries().len(), 2);
  assert_eq!(again.removed().len(), 0, "the restored picture is no longer removed");
}

// a set is a copy of the list under a name; applying it adds what the list lacks and replaces nothing
#[test]
fn signed_out_a_named_set_is_kept_and_applied_as_a_union() {
  let (mut app, _rx) = app();
  app.me = None;
  assert_eq!(run(&mut app, "/emotes sets"), t("app.yours.sets_none"));
  assert_eq!(run(&mut app, "/emotes set save mix"), t("app.yours.set_bad"), "an empty list is no set");
  app.yours_save("zzcatLol", CAT, false);
  assert_eq!(run(&mut app, "/emotes set save mix"), f("app.yours.set_saved", &[("name", "mix"), ("n", "1")]));
  assert_eq!(run(&mut app, "/emotes set save MIX"), f("app.yours.set_exists", &[("name", "MIX")]));
  app.yours_save("zzdogLol", DOG, false);
  app.yours_remove(&crate::emotes::yours::picture_url(&entry_of("zzcatLol", CAT, false).unwrap()));
  assert_eq!(words(&app), ["zzdogLol"]);
  let said = run(&mut app, "/emotes set use mix");
  assert_eq!(said, f("app.yours.set_applied", &[("name", "mix"), ("added", "1"), ("have", "0")]));
  assert_eq!(words(&app), ["zzdogLol", "zzcatLol"], "added after what was there, nothing replaced");
  assert_eq!(run(&mut app, "/emotes set use gone"), f("app.yours.set_missing", &[("name", "gone")]));
  assert_eq!(run(&mut app, "/emotes sets"), f("app.yours.sets_list", &[("names", "mix")]));
  assert_eq!(run(&mut app, "/emotes set rm mix"), f("app.yours.set_deleted", &[("name", "mix")]));
  assert_eq!(run(&mut app, "/emotes sets"), t("app.yours.sets_none"));
  assert_eq!(words(&app).len(), 2, "forgetting a set keeps its pictures");
}

// entries that left for the account are not the device's to bring back: undo does not return them
#[test]
fn what_left_for_the_account_cannot_be_undone_back() {
  let (mut app, _rx) = app();
  app.yours_save("zzcatLol", CAT, false);
  app.yours_save("zzdogLol", DOG, false);
  let rest = vec![app.res.yours.entries()[1].clone()];
  assert!(app.res.yours.leave(rest));
  assert_eq!(words(&app), ["zzdogLol"]);
  assert_eq!(run(&mut app, "/emotes undo"), t("app.yours.nothing"));
  assert!(app.res.yours.removed().is_empty());
}
