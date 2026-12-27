// auto-multichat asks for a twitch channel's linked kick/youtube once, when you make the tab. a restored or
// edited tab is what you made it: a leg you took off stays off, and sends stop going to it. and a merged send
// leaves out a feed your account isn't on, instead of a refusal line under every message

use super::*;
use crate::model::chan::Spec;
use crate::net::Cmd;

fn boot(saved: &[&str]) -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, saved.iter().map(|s| (*s).into()).collect(), false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 300);
  app.redraw();
  (app, rx)
}

fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Box<str>> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Links(ch) => Some(ch),
      _ => None,
    })
    .collect()
}

fn at(app: &App, name: &str) -> usize {
  app.tabs.iter().position(|t| &*t.name == name).unwrap()
}

fn kicks(app: &App, i: usize) -> Vec<&str> {
  app.tabs[i].sources.iter().filter(|s| s.0 == Platform::Kick).map(|s| &*s.1).collect()
}

#[test]
fn a_restored_tab_is_not_asked_again() {
  let (_app, mut rx) = boot(&["fo_one", "x_q kick:x_q"]);
  assert!(asked(&mut rx).is_empty(), "boot lays out what you saved, it does not re-merge it");
}

#[test]
fn a_new_twitch_tab_asks_once() {
  let (mut app, mut rx) = boot(&["fo_one"]);
  let _ = asked(&mut rx);
  app.add_tab(&Spec::from_line("x_q").unwrap());
  assert_eq!(asked(&mut rx), [Box::from("x_q")]);
  // every feed already named: nothing to ask
  app.add_tab(&Spec::from_line("big kick:big yt:@big").unwrap());
  assert!(asked(&mut rx).is_empty());
}

#[test]
fn the_answer_fills_the_tab_and_is_saved() {
  let (mut app, mut rx) = boot(&["fo_one"]);
  app.add_tab(&Spec::from_line("x_q").unwrap());
  let _ = asked(&mut rx);
  app.on_links("x_q", Some("x_q".into()), None);
  let i = at(&app, "x_q");
  assert_eq!(kicks(&app, i), ["x_q"]);
  let lines: Vec<String> = crate::store::load_tabs().iter().map(|l| l.to_string()).collect();
  assert!(lines.iter().any(|l| l.contains("kick:x_q")), "the leg is the tab's now: {lines:?}");
}

#[test]
fn a_kick_leg_taken_off_stays_off() {
  let (mut app, mut rx) = boot(&["x_q kick:x_q"]);
  let i = at(&app, "x_q");
  app.edit_tab(i, &Spec::from_line("x_q").unwrap());
  assert!(asked(&mut rx).is_empty(), "an edit is not a new tab");
  assert!(kicks(&app, i).is_empty());
  app.activate(i);
  let legs: Vec<Platform> = app.legs().iter().map(|l| l.0).collect();
  assert_eq!(legs, [Platform::Twitch], "nothing is sent to kick");
}

#[test]
fn a_late_answer_never_adds_a_second_kick_leg() {
  let (mut app, mut rx) = boot(&["fo_one"]);
  app.add_tab(&Spec::from_line("x_q kick:other").unwrap());
  let _ = asked(&mut rx);
  app.on_links("x_q", Some("x_q".into()), None);
  assert_eq!(kicks(&app, at(&app, "x_q")), ["other"], "the kick you named is the tab's");
}

fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Platform> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Send { platform, .. } => Some(platform),
      _ => None,
    })
    .collect()
}

fn twitch_only(app: &mut App) {
  app.me = Some(crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.hs_authed = true;
}

#[test]
fn a_merged_send_leaves_out_a_feed_you_are_not_on() {
  let (mut app, mut rx) = boot(&["x_q kick:x_q"]);
  twitch_only(&mut app);
  app.activate(at(&app, "x_q"));
  let _ = sent(&mut rx);
  app.line.set_text("hello".into());
  app.send();
  assert_eq!(sent(&mut rx), [Platform::Twitch], "no kick leg to bounce");
}

#[test]
fn a_feed_sent_to_alone_still_goes_so_the_reason_shows() {
  let (mut app, mut rx) = boot(&["kick:x_q"]);
  twitch_only(&mut app);
  let i = app.tabs.iter().position(|t| t.sources == [(Platform::Kick, "x_q".into())]).unwrap();
  app.activate(i);
  let _ = sent(&mut rx);
  app.line.set_text("hello".into());
  app.send();
  assert_eq!(sent(&mut rx), [Platform::Kick]);
}

// a chat taken out of a tab stays out (model/legs_off.rs): the account's list carries it, and neither the
// streamer's linked chats being filled in nor a check dropping a guessed leg puts one back or marks one cleared
mod legsoff {
  use super::*;
  use crate::net::hs_ws::Cmd as HsCmd;
  use serde_json::{Value, json};

  type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

  fn boot_acct(entries: Value) -> (App, Rx) {
    let (net, rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.hs_authed = true;
    app.on_tab_sync(crate::model::tabsync::frame(&json!({"channels": entries, "rev": 1})).unwrap());
    (app, rx)
  }

  fn put(rx: &mut Rx) -> Option<Vec<Value>> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Hs(HsCmd::TabSync(l)) => Some(l),
        _ => None,
      })
      .last()
  }

  fn plats(app: &App, name: &str) -> Vec<Platform> {
    app.tabs[at(app, name)].sources.iter().map(|s| s.0).collect()
  }

  #[test]
  fn a_chat_taken_out_in_the_edit_goes_up_marked_and_naming_it_again_clears_it() {
    let (mut app, mut rx) = boot_acct(json!([{"id": "x_q", "twitch": "x_q", "kick": "x_q", "kickExplicit": true,
      "legsOff": ["tiktok"]}]));
    let i = at(&app, "x_q");
    app.edit_tab(i, &Spec::from_line("x_q").unwrap());
    let l = put(&mut rx).expect("the list went up");
    assert_eq!(l[0]["legsOff"], json!(["kick", "tiktok"]), "kick added, the word this app does not know kept");
    assert_eq!(app.tabsync.legs_off(&Spec::from_line("x_q").unwrap()), ["kick", "tiktok"]);
    // the account's copy comes back as it went: it stays marked
    app.on_tab_sync(crate::model::tabsync::frame(&json!({"channels": l, "rev": 2})).unwrap());
    assert_eq!(app.tabsync.legs_off(&Spec::from_line("x_q").unwrap()), ["kick", "tiktok"]);
    let i = at(&app, "x_q");
    app.edit_tab(i, &Spec::from_line("x_q kick:x_q").unwrap());
    let l = put(&mut rx).expect("the list went up");
    assert_eq!(l[0]["legsOff"], json!(["tiktok"]), "named again: out of the list");
    assert_eq!(l[0]["kick"], "x_q");
  }

  #[test]
  fn every_entry_goes_up_with_the_key_and_a_new_tab_with_an_empty_one() {
    let (mut app, mut rx) = boot_acct(json!([{"id": "a_q", "twitch": "a_q"}]));
    app.add_tab(&Spec::from_line("b_q").unwrap());
    let l = put(&mut rx).expect("the list went up");
    assert_eq!(l.len(), 2);
    assert!(l.iter().all(|e| e["legsOff"] == json!([])), "{l:?}");
  }

  #[test]
  fn a_frame_without_the_key_keeps_the_chats_we_hold_as_taken_out() {
    let (mut app, _rx) = boot_acct(json!([{"id": "x_q", "twitch": "x_q", "legsOff": ["kick"]}]));
    // an older app's save: the same tab, no key
    app.on_tab_sync(
      crate::model::tabsync::frame(&json!({"channels": [{"id": "x_q", "twitch": "x_q", "youtube": "x_q"}], "rev": 2}))
        .unwrap(),
    );
    assert_eq!(app.tabsync.legs_off(&Spec::parse("x_q", "", "@x_q").unwrap()), ["kick"]);
    // a frame with the key is taken as written
    app.on_tab_sync(
      crate::model::tabsync::frame(&json!({"channels": [{"id": "x_q", "twitch": "x_q", "legsOff": []}], "rev": 3}))
        .unwrap(),
    );
    assert!(app.tabsync.legs_off(&Spec::from_line("x_q").unwrap()).is_empty());
  }

  #[test]
  fn the_streamers_linked_chats_never_fill_in_a_chat_the_account_says_was_taken_out() {
    let (mut app, _rx) = boot_acct(json!([{"id": "x_q", "twitch": "x_q", "legsOff": ["kick"]}]));
    app.on_links("x_q", Some("x_q".into()), Some(("x_q".into(), None)));
    assert_eq!(plats(&app, "x_q"), [Platform::Twitch, Platform::Youtube], "youtube comes, kick stays out");
    // both out: nothing to add
    let (mut app, _rx) = boot_acct(json!([{"id": "y_q", "twitch": "y_q", "legsOff": ["youtube", "kick"]}]));
    app.on_links("y_q", Some("y_q".into()), Some(("y_q".into(), None)));
    assert_eq!(plats(&app, "y_q"), [Platform::Twitch]);
    // a tab nothing was taken out of is filled as before
    let (mut app, _rx) = boot_acct(json!([{"id": "z_q", "twitch": "z_q", "legsOff": []}]));
    app.on_links("z_q", Some("z_q".into()), None);
    assert_eq!(plats(&app, "z_q"), [Platform::Twitch, Platform::Kick]);
  }

  #[test]
  fn a_leg_a_check_dropped_is_not_marked_as_taken_out() {
    let (mut app, mut rx) = boot_acct(json!([{"id": "x_q", "twitch": "x_q", "kick": "x_q", "legsOff": []}]));
    app.on_kick_leg("x_q", Some(false));
    let l = put(&mut rx).expect("the list went up");
    assert_eq!(l[0]["kick"], "");
    assert_eq!(l[0]["legsOff"], json!([]), "a person did not take it out");
  }
}
