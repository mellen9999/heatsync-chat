// kick moderation, headless: the app learns it moderates a kick room from the badge on our own
// line, then a kick line's delete / timeout / ban reach the net as kick mod requests

use super::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::model::modcmd::Verb;
use crate::net::Cmd;
use crate::net::auth::Me;

// kick against twitch and youtube with no account, in its own file (app.rs is at its line ceiling)
mod kickcross;

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one kick:x_q yt:@abc".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.on_net(NetEvent::Me(Some(Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: None,
    names: vec!["me_dev".into()],
    kick: Some("me_dev_k".into()),
    youtube: Some("me_devyt".into()),
    packs: vec![],
  })));
  app.redraw();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

fn line(p: Platform, login: &str, id: &str, badges: &[&str]) -> Message {
  let mut m = Message::system(now_ms(), p, "hi");
  m.kind = MsgKind::Chat;
  m.login = login.into();
  m.nick = login.into();
  m.id = id.into();
  m.badges = badges.iter().map(|b| ((*b).into(), "1".into())).collect();
  m
}

fn relay(app: &mut App, m: Message) {
  let (platform, key) =
    if m.platform == Platform::Kick { (Platform::Kick, "x_q") } else { (Platform::Youtube, "@abc") };
  app.on_net(NetEvent::Relay { platform, key: key.into(), msgs: vec![m], history: false });
}

fn mods(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<crate::net::modact::Req> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Mod(r) => Some(r),
      _ => None,
    })
    .collect()
}

#[test]
fn our_own_badge_says_whether_we_moderate_a_kick_room() {
  let (mut app, _rx) = boot();
  assert!(!app.can_mod(Platform::Kick, "x_q"));
  // someone else's moderator badge is not ours
  relay(&mut app, line(Platform::Kick, "bob", "1", &["moderator"]));
  assert!(!app.can_mod(Platform::Kick, "x_q"));
  // our line (kick folds `_` into `-`) with the badge
  relay(&mut app, line(Platform::Kick, "me-dev-k", "2", &["moderator"]));
  assert!(app.can_mod(Platform::Kick, "x_q"));
  // not youtube (it has its own room and role), and the twitch room of the same tab is its own question
  assert!(!app.can_mod(Platform::Youtube, "@abc"));
  assert!(!app.can_mod(Platform::Twitch, "fo_one"));
  // a later line without the badge: we were unmodded
  relay(&mut app, line(Platform::Kick, "me-dev-k", "3", &["subscriber"]));
  assert!(!app.can_mod(Platform::Kick, "x_q"));
  // our own channel is ours before any line
  assert!(app.can_mod(Platform::Kick, "me-dev-k"));
  // logging out takes it all
  app.on_net(NetEvent::Me(None));
  assert!(!app.can_mod(Platform::Kick, "me-dev-k"));
}

#[test]
fn a_kick_lines_actions_become_kick_requests() {
  let (mut app, mut rx) = boot();
  relay(&mut app, line(Platform::Kick, "me-dev-k", "2", &["broadcaster"]));
  let bob = line(Platform::Kick, "bob", "m1", &[]);
  relay(&mut app, bob.clone());
  let who = app.subject_of(&bob).expect("a kick line has a person");
  assert_eq!((who.platform, &*who.chan), (Platform::Kick, "x_q"));
  // the menu offers delete + timeouts + ban + unban, no purge or blocked terms
  let rows: Vec<String> = app.person_rows(&who).into_iter().map(|r| r.1).collect();
  assert!(rows.iter().any(|r| r == "delete message") && rows.iter().any(|r| r == "timeout 10m"));
  assert!(rows.iter().any(|r| r == "ban") && rows.iter().any(|r| r == "unban"));
  assert!(!rows.iter().any(|r| r == "purge" || r == "blocked terms"));
  app.mod_run(Verb::Delete, vec![who.clone()], None);
  app.mod_run(Verb::Timeout(600), vec![who], None);
  let got = mods(&mut rx);
  assert_eq!(got.len(), 2);
  assert!(got.iter().all(|r| r.platform == Platform::Kick && &*r.chan == "x_q" && r.room.is_none()));
  assert_eq!((got[0].verb, got[0].msg_id.as_deref()), (Verb::Delete, Some("m1")));
  assert_eq!((got[1].verb, &*got[1].login), (Verb::Timeout(600), "bob"));
}

#[test]
fn youtube_lines_get_no_mod_rows_until_we_moderate_the_room() {
  let (mut app, _rx) = boot();
  let m = line(Platform::Youtube, "bob", "y1", &["moderator"]);
  relay(&mut app, m.clone());
  let who = app.subject_of(&m).expect("person");
  let rows: Vec<String> = app.person_rows(&who).into_iter().map(|r| r.1).collect();
  assert!(!rows.iter().any(|r| r == "ban" || r == "delete message"));
}

// youtube: our own line's moderator badge makes the room ours, the menu offers the youtube-capable rows (no
// purge), and a delete / timeout names the room, the chatter's UC id and (delete) the line's time and words
#[test]
fn a_youtube_lines_actions_become_youtube_requests() {
  let (mut app, mut rx) = boot();
  assert!(!app.can_mod(Platform::Youtube, "@abc"));
  // someone else's badge is not ours; our line with one is
  relay(&mut app, line(Platform::Youtube, "bob", "y0", &["moderator"]));
  assert!(!app.can_mod(Platform::Youtube, "@abc"));
  relay(&mut app, line(Platform::Youtube, "me_devyt", "y1", &["moderator"]));
  assert!(app.can_mod(Platform::Youtube, "@abc") && app.can_mod(Platform::Youtube, "@ABC"));
  let mut bob = line(Platform::Youtube, "bob", "y2", &[]);
  bob.user_id = "UCabcdefghijklmnopqrstuv".into();
  bob.body = "buy followers".into();
  let ts = bob.ts;
  // (youtube's lines drip out at their own pace: this one goes straight onto the tab)
  let chat = app.tabs.iter().position(|t| t.kind == crate::model::tabs::Kind::Chat).unwrap();
  app.tabs[chat].chat().push(bob.clone());
  let who = app.subject_of(&bob).expect("a person");
  let rows: Vec<String> = app.person_rows(&who).into_iter().map(|r| r.1).collect();
  assert!(rows.iter().any(|r| r == "delete message") && rows.iter().any(|r| r == "timeout 10m"));
  assert!(rows.iter().any(|r| r == "ban") && !rows.iter().any(|r| r == "purge" || r == "blocked terms"));
  app.mod_run(Verb::Delete, vec![who.clone()], None);
  app.mod_run(Verb::Timeout(600), vec![who], None);
  let got = mods(&mut rx);
  assert_eq!(got.len(), 2);
  assert!(got.iter().all(|r| r.platform == Platform::Youtube && &*r.chan == "@abc" && r.room.is_none()));
  assert!(got.iter().all(|r| r.user_id.as_deref() == Some("UCabcdefghijklmnopqrstuv")));
  assert_eq!((got[0].verb, got[0].msg_id.as_deref()), (Verb::Delete, Some("y2")));
  assert_eq!((got[0].msg_ts, got[0].msg_text.as_deref()), (Some(ts), Some("buy followers")));
  assert_eq!((got[1].verb, got[1].msg_ts), (Verb::Timeout(600), None));
  // our line without the badge: unmodded
  relay(&mut app, line(Platform::Youtube, "me_devyt", "y3", &[]));
  assert!(!app.can_mod(Platform::Youtube, "@abc"));
  // our own channel is ours before any line
  assert!(app.can_mod(Platform::Youtube, "@me_devyt"));
}

// the line menu opens with the mod rows (line_rows puts them first); a room you don't mod has none
#[test]
fn the_split_keeps_mod_rows_apart_from_a_persons_own() {
  let (mut app, _rx) = boot();
  let bob = line(Platform::Kick, "bob", "m1", &[]);
  relay(&mut app, bob.clone());
  let who = app.subject_of(&bob).expect("person");
  let (mods, own) = app.person_split(&who);
  assert!(mods.is_empty() && !own.is_empty(), "not a mod here: only the person's own rows");
  relay(&mut app, line(Platform::Kick, "me-dev-k", "2", &["broadcaster"]));
  let (mods, own) = app.person_split(&who);
  let m: Vec<&str> = mods.iter().map(|r| r.1.as_str()).collect();
  assert!(m.contains(&"delete message") && m.contains(&"ban"), "{m:?}");
  assert!(!own.iter().any(|r| r.1 == "ban"), "mod rows are not in the person's list");
}

// the line menu as a moderator sees it, drawn: every action's row carries its own colour and no other action's
// (the one map every heatsync app holds, menuink.rs), the picked row is a plain plate, and the person's name in
// a row is the dim. HSC_DUMP=path.ppm keeps the picture
#[test]
fn the_line_menus_rows_are_drawn_in_their_actions_colour() {
  use crate::ui::theme;
  let (mut app, _rx) = boot();
  app.resized(520, 900);
  let chat = app.tabs.iter().position(|t| t.kind == crate::model::tabs::Kind::Chat).unwrap();
  app.select(chat);
  let bob = line(Platform::Kick, "bob", "m1", &[]);
  relay(&mut app, bob);
  relay(&mut app, line(Platform::Kick, "me-dev-k", "2", &["broadcaster"]));
  app.redraw();
  app.row_mode();
  // the pick starts on the newest line (ours): one up is bob's
  if app.tabs[app.active].view.selected().is_some_and(|m| &*m.login != "bob") {
    app.select_move(-1);
  }
  assert_eq!(app.tabs[app.active].view.selected().map(|m| m.login.to_string()).as_deref(), Some("bob"));
  app.open_line_menu((10, 10));
  app.redraw();
  let r = app.draw_pop().expect("the menu is up");
  crate::bench::dump(&app.canvas);
  let line_h = app.res.text.line_px as i32;
  let rows: Vec<crate::app::pop::Act> = app.pop().unwrap().menu.items.iter().map(|r| r.0).collect();
  let labels: Vec<String> = app.pop().unwrap().menu.items.iter().map(|r| r.1.clone()).collect();
  assert!(r.h >= (rows.len() as i32 + 1) * line_h, "every row is on view: {} rows in {}px", rows.len(), r.h);
  let w = app.canvas.w;
  let px = |i: usize| -> Vec<u32> {
    let y0 = r.y + 1 + line_h + i as i32 * line_h;
    (y0..y0 + line_h)
      .flat_map(|y| (r.x + 1..r.right() - 1).map(move |x| (x, y)))
      .map(|(x, y)| app.canvas.px[(y * w + x) as usize])
      .collect()
  };
  let accents = [theme::blue(), theme::magenta(), theme::green(), theme::cyan(), theme::yellow(), theme::red()];
  let mut seen = std::collections::BTreeSet::new();
  for (i, act) in rows.iter().enumerate() {
    let ink = crate::app::menuink::ink(act).unwrap_or_else(|| panic!("{act:?} ({}) has no colour", labels[i]));
    let got = px(i);
    if i == 0 {
      // the picked row: a plate in the text colour, no action colour on it
      assert!(got.contains(&theme::fg()) && accents.iter().all(|a| !got.contains(a)), "the pick is a plain plate");
      continue;
    }
    assert!(got.contains(&ink), "{} is drawn in its colour", labels[i]);
    for other in accents.iter().filter(|a| **a != ink) {
      assert!(!got.contains(other), "{} wears another action's colour", labels[i]);
    }
    seen.insert(ink);
  }
  // a moderator's menu shows every kind but the pick's own: reply, mention, copy, open, mod, danger, plain
  for (ink, what) in [
    (theme::blue(), "reply"),
    (theme::magenta(), "mention"),
    (theme::green(), "copy"),
    (theme::cyan(), "open"),
    (theme::yellow(), "mod"),
    (theme::red(), "danger"),
    (theme::fg(), "plain"),
  ] {
    assert!(seen.contains(&ink), "no {what} row in {labels:?}");
  }
  // the name in a row is the dim, beside the action's own colour: gray ink in a cyan row can only be the name
  // (a thin unbold stroke may never reach the full dim, so any gray counts), and a cyan row that names no one has none
  let gray = |i: usize| {
    px(i).into_iter().any(|p| (p >> 16) & 0xff == (p >> 8) & 0xff && (p >> 8) & 0xff == p & 0xff && p & 0xff > 0x30)
  };
  let row = |l: &str| labels.iter().position(|x| x == l).unwrap_or_else(|| panic!("no row {l:?} in {labels:?}"));
  assert!(px(row("filter to bob")).contains(&theme::cyan()) && gray(row("filter to bob")), "the name is dim");
  assert!(!gray(row("chat logs")), "a row that names no one has no dim in it");
}
