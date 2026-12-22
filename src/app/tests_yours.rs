// your emotes kept on this device, the whole app headless: a saved picture and the word you gave it, what a line
// ships, what a ticket carries, what a sent pick saves, and the one question a sign-in asks
use super::*;
use crate::emotes::list::{State, encode_code};
use crate::emotes::yours::entry_of;
use crate::model::catalog::{Hit, Registry, Source};
use crate::model::message::Platform;
use crate::net::ticketmint::Pick;
use crate::net::{Cmd, Net};

const CAT: &str = "https://cdn.7tv.app/emote/60ae958e229664e8667aea38/1x.webp";
const DOG: &str = "https://cdn.7tv.app/emote/60ae958e229664e8667aea39/1x.webp";

fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.on_grant(Platform::Twitch, Some("mellen".into()));
  (app, rx)
}

fn me() -> crate::net::auth::Me {
  crate::net::auth::Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: Some("mellen".into()),
    twitch_id: Some(1),
    names: vec!["mellen".into()],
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
  let to = [(Platform::Twitch, Box::<str>::from("forsen"))];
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
