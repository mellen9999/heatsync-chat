// favorite emotes, the whole app headless: the account's list leads tab and the picker, a pin made here
// goes to the account whole, and the list leaves with the login
use super::*;
use crate::emotes::favorites::parse;
use crate::emotes::{Emote, Provider};
use crate::model::picker::Sec;
use crate::net::emote_ops::EmoteCmd;
use crate::net::{Cmd, NetEvent};
use serde_json::{Value, json};
use winit::keyboard::{Key, ModifiersState, NamedKey};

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

fn stv(id: &str, size: &str) -> String {
  format!("https://cdn.7tv.app/emote/{id}/{size}.webp")
}

fn emote(id: &str) -> Emote {
  Emote { url: stv(id, "1x").into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 }
}

// the room holds zqPog (and the account pinned that picture at another size), a global zqPogU; the account
// also pinned zqPogAway (held nowhere here, an overlay) and a twitch emote this login cannot use
fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.me = Some(me());
  app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("zqPog".into(), emote("ROOM"))].into());
  app.res.emotes.set(
    None,
    Provider::SevenTv,
    [("zqPogU".into(), emote("GLOB")), ("zqAaa".into(), emote("AAA"))].into(),
  );
  (app, rx)
}

fn account() -> Value {
  json!([
    { "name": "zqPogAway", "url": stv("AWAY", "2x"), "provider": "7tv", "id": "AWAY", "zeroWidth": true },
    { "name": "zqPog", "url": stv("ROOM", "2x"), "provider": "7tv", "id": "ROOM" },
    { "name": "zqSub", "url": "https://static-cdn.jtvnw.net/emoticons/v2/999/default/dark/2.0", "provider": "twitch" },
  ])
}

fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Value> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Emote(EmoteCmd::Favorites(v)) => Some(v),
      _ => None,
    })
    .collect()
}

fn tiles(app: &App) -> Vec<(Sec, String, String)> {
  let p = app.picker.as_ref().unwrap();
  (0..p.len()).filter_map(|i| p.item(i)).map(|it| (it.sec, it.name.to_string(), it.url.to_string())).collect()
}

fn favs(app: &App) -> Vec<String> {
  tiles(app).into_iter().filter(|t| t.0 == Sec::Favorite).map(|t| t.1).collect()
}

fn alt_f(app: &mut App) {
  app.mods = ModifiersState::ALT;
  app.picker_key(Key::Character("f"), Some("f"));
  app.mods = ModifiersState::empty();
}

// the law's favorites: where the name starts with what you typed, yours lead (after the exact name), in pin
// order. the one this room holds is the room's copy, said in the room's words; the one it does not is
// offered from its record; a platform's own emote you are not handed here is not offered at all
#[test]
fn tab_leads_with_the_favorites_the_word_starts() {
  let (mut app, _rx) = app();
  let before: Vec<String> =
    app.candidates("zqP", false).into_iter().filter(|c| c.emote).map(|c| c.name.into()).collect();
  assert_eq!(before, ["zqPog", "zqPogU"], "setup: the room's, then the global");
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  let got: Vec<_> = app.candidates("zqP", false).into_iter().filter(|c| c.emote).collect();
  let names: Vec<&str> = got.iter().map(|c| &*c.name).collect();
  assert_eq!(names, ["zqPogAway", "zqPog", "zqPogU"], "pin order leads, the global follows");
  assert_eq!(got[0].what, "favorites · heatsync only");
  let away = got[0].pic.as_ref().unwrap();
  assert_eq!((&*away.url, away.zero_width, away.provider), (&*stv("AWAY", "2x"), true, "7tv"));
  assert_eq!(got[1].what, "channel · 7tv users", "the room's own copy, once");
  assert_eq!(&*got[1].pic.as_ref().unwrap().url, &*stv("ROOM", "1x"));
  assert!(app.candidates("zqS", false).iter().all(|c| !c.emote), "twitch's emote is not offered where it is not held");
  // typed whole, a favorite of that name is the emote typing it sends only when nothing here holds the name
  assert_eq!(&*app.candidates("zqPog", false)[0].pic.as_ref().unwrap().url, &*stv("ROOM", "1x"));
}

#[test]
fn the_picker_leads_with_your_favorites_and_an_away_one_is_picked_from_its_record() {
  let (mut app, _rx) = app();
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  app.toggle_picker();
  let all = tiles(&app);
  assert_eq!(
    all[..2],
    [(Sec::Favorite, "zqPogAway".into(), stv("AWAY", "2x")), (Sec::Favorite, "zqPog".into(), stv("ROOM", "1x")),],
    "pin order; the one held here is the room's own tile, and twitch's is not shown"
  );
  assert_eq!(all[2].0, Sec::Channel, "then the sections");
  // HSC_DUMP=$d/x.ppm cargo test -j2 --release the_picker_leads: a "favorites 2" band above "channel 1"
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  app.redraw();
  super::tests_pickers::dump_frame(&app);
  // enter on the first tile: the away favorite is this draft's pick, with its record's overlay flag
  app.picker_key(Key::Named(NamedKey::Enter), None);
  let rec = app.line.picks.get("zqPogAway").expect("picked");
  assert_eq!((&*rec.url, rec.zero_width, rec.provider), (&*stv("AWAY", "2x"), true, "7tv"));
  assert_eq!(app.line.text.trim(), "zqPogAway");
  // a word typed: the law's list, one tile per picture (no second tile for the favorite held here)
  app.toggle_picker();
  for c in ["z", "q", "P"] {
    app.picker_key(Key::Character(c), Some(c));
  }
  let names: Vec<String> = tiles(&app).into_iter().map(|t| t.1).collect();
  assert_eq!(names, ["zqPogAway", "zqPog", "zqPogU"], "tab's order");
  assert_eq!(app.picker.as_ref().unwrap().selected_what(), Some("favorites · heatsync only"));
}

// alt-f on a tile pins its picture: the account gets the whole list, with the records it already held
// untouched, and the tile leads the grid at once. again unpins. logged out there is no list
#[test]
fn alt_f_pins_and_unpins_the_picked_tile() {
  let (mut app, mut rx) = app();
  let list = parse(&account()).unwrap();
  app.on_net(NetEvent::Favorites(list));
  app.toggle_picker();
  for c in ["z", "q", "A"] {
    app.picker_key(Key::Character(c), Some(c));
  }
  assert_eq!(tiles(&app)[0].1, "zqAaa");
  alt_f(&mut app);
  let got = sent(&mut rx);
  assert_eq!(got.len(), 1, "one write");
  let rows = got[0].as_array().unwrap();
  assert_eq!(rows.len(), 4);
  assert_eq!(rows[..3], account().as_array().unwrap()[..], "what the account held is sent back as it was");
  assert_eq!(rows[3], json!({ "name": "zqAaa", "url": stv("AAA", "2x"), "provider": "7tv", "id": "AAA" }));
  app.picker_key(Key::Named(NamedKey::Escape), None);
  assert_eq!(favs(&app), ["zqPogAway", "zqPog", "zqAaa"], "it leads the grid, last pinned last");
  // the account's older answer (a login re-check) does not undo it while the write is on its way
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  assert_eq!(favs(&app).len(), 3);
  app.on_net(NetEvent::FavoritesSaved(true));
  // unpin it from its favorites tile
  let at = tiles(&app).iter().position(|t| t.1 == "zqAaa").unwrap();
  app.picker.as_mut().unwrap().sel = at;
  alt_f(&mut app);
  let got = sent(&mut rx);
  assert_eq!(got[0].as_array().unwrap().len(), 3);
  assert_eq!(favs(&app), ["zqPogAway", "zqPog"]);
  app.on_net(NetEvent::FavoritesSaved(true));
  // refused by the account: its own list follows, and it is the list again
  alt_f(&mut app);
  assert_eq!(sent(&mut rx).len(), 1);
  app.on_net(NetEvent::FavoritesSaved(true));
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  assert_eq!(favs(&app), ["zqPogAway", "zqPog"]);
  // logged out: the account's list leaves with the login; a pin is kept on this machine and nothing is sent
  app.on_net(NetEvent::Me(None));
  assert!(favs(&app).is_empty(), "the list left with the login");
  alt_f(&mut app);
  assert!(sent(&mut rx).is_empty());
  assert_eq!(app.res.favorites.list().len(), 1, "kept here");
}

// the pins the file keeps for this machine only (pinned with no account, not taken by one yet)
fn kept_names() -> Vec<String> {
  let t = crate::store::read(crate::emotes::favorites::DEVICE).unwrap_or_default();
  let v: Value = serde_json::from_str(&t).unwrap_or(json!({}));
  let rows = v["list"].as_array().cloned().unwrap_or_default();
  rows.iter().filter(|r| r["l"] == true).map(|r| r["r"]["name"].as_str().unwrap().to_owned()).collect()
}

// no account: a pin is kept in a file, comes back at the next start, and is unpinned like any other
#[test]
fn signed_out_a_pin_is_kept_on_this_machine_and_survives_a_restart() {
  let (mut app, mut rx) = app();
  app.me = None;
  app.toggle_picker();
  let at = tiles(&app).iter().position(|t| t.1 == "zqAaa").unwrap();
  app.picker.as_mut().unwrap().sel = at;
  alt_f(&mut app);
  assert!(sent(&mut rx).is_empty(), "no account: nothing goes out");
  assert_eq!(favs(&app), ["zqAaa"]);
  assert_eq!(kept_names(), ["zqAaa"]);
  assert_eq!(crate::emotes::favorites::Favorites::kept().list().len(), 1, "read back at the next start");
  alt_f(&mut app);
  assert!(favs(&app).is_empty() && crate::store::read(crate::emotes::favorites::DEVICE).is_none());
}

// a login: the account's list leads, the machine's pins follow it and go up with as many as fit; once the account
// takes the write they are its own and the file goes. refused, they stay here beside the account's list
#[test]
fn a_login_adds_the_pins_kept_here_to_the_account_and_a_refusal_keeps_them_here() {
  let (mut app, mut rx) = app();
  app.me = None;
  app.toggle_picker();
  let at = tiles(&app).iter().position(|t| t.1 == "zqAaa").unwrap();
  app.picker.as_mut().unwrap().sel = at;
  alt_f(&mut app);
  app.me = Some(me());
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  let got = sent(&mut rx);
  assert_eq!(got.len(), 1, "one write carries the account's list and this machine's pin");
  let rows = got[0].as_array().unwrap();
  assert_eq!(rows.len(), 4);
  assert_eq!(rows[3]["name"], "zqAaa");
  assert_eq!(kept_names(), ["zqAaa"], "still on this machine until the account says it took it");
  // refused: it is still here, beside the account's list
  app.on_net(NetEvent::FavoritesSaved(false));
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  assert_eq!(favs(&app), ["zqPogAway", "zqPog", "zqAaa"]);
  assert_eq!(kept_names(), ["zqAaa"]);
  // asked once per login: the reload after a refusal does not offer it again (a refusing server is not hammered)
  assert!(sent(&mut rx).is_empty());
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  assert!(sent(&mut rx).is_empty());
  // the next login offers it again, and this time the account takes it
  app.on_net(NetEvent::Me(None));
  app.me = Some(me());
  app.on_net(NetEvent::Me(Some(me())));
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  assert_eq!(sent(&mut rx).len(), 1);
  app.on_net(NetEvent::FavoritesSaved(true));
  assert!(kept_names().is_empty(), "its own now: nothing is kept for this machine only");
  assert!(app.tabs[app.active].view.msgs().any(|m| m.body.contains("1 favorites moved")));
  // and it leaves with the login like the rest of the account's list
  app.on_net(NetEvent::Me(None));
  assert!(favs(&app).is_empty());
}

// a pin made on heatsync.org or in the extension shows in the open picker at once, and another account's
// login starts with its own list
#[test]
fn the_accounts_list_follows_the_account() {
  let (mut app, _rx) = app();
  app.toggle_picker();
  assert!(favs(&app).is_empty());
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  assert_eq!(favs(&app), ["zqPogAway", "zqPog"]);
  app.on_net(NetEvent::Me(Some(crate::net::auth::Me { username: "other".into(), ..me() })));
  assert!(favs(&app).is_empty(), "another account: not its list");
  // a list that arrives with nobody logged in is nobody's
  app.on_net(NetEvent::Me(None));
  app.on_net(NetEvent::Favorites(parse(&account()).unwrap()));
  assert!(app.res.favorites.list().is_empty());
}

// the emote menu (a right-click on an emote in chat or in the box) pins the exact picture under the pointer
#[test]
fn the_emote_menu_pins_the_picture_clicked() {
  let (mut app, mut rx) = app();
  app.fav_toggle("zqPog", &stv("ROOM", "1x"), false);
  let got = sent(&mut rx);
  assert_eq!(got[0], json!([{ "name": "zqPog", "url": stv("ROOM", "2x"), "provider": "7tv", "id": "ROOM" }]));
  assert!(app.res.favorites.has("zqPog", &stv("ROOM", "4x")));
  assert!(!app.res.favorites.has("zqPog", &stv("OTHER", "1x")), "another zqPog is not the favorite");
}

// an account whose copy is already 32 newer pins: nothing can come in, nothing is sent, and the pin made here stays on
// this machine beside it (up to 300 are kept), with no "full" and no line about it
#[test]
fn a_pin_the_accounts_copy_has_no_room_for_stays_here_and_nothing_is_said() {
  let (mut app, mut rx) = app();
  app.me = None;
  app.toggle_picker();
  let at = tiles(&app).iter().position(|t| t.1 == "zqAaa").unwrap();
  app.picker.as_mut().unwrap().sel = at;
  alt_f(&mut app);
  // the account's pins are newer than this one
  std::thread::sleep(std::time::Duration::from_millis(3));
  app.me = Some(me());
  let full: Vec<Value> = (0..32)
    .map(|i| json!({ "name": format!("full{i}"), "url": stv(&format!("ID{i:02}"), "2x"), "provider": "7tv" }))
    .collect();
  app.on_net(NetEvent::Favorites(parse(&Value::Array(full.clone())).unwrap()));
  assert!(sent(&mut rx).is_empty(), "the copy would be the same 32: nothing is sent");
  assert_eq!(app.res.favorites.list().len(), 33, "shown beside the account's list");
  assert!(
    app.tabs[app.active].view.msgs().all(|m| !m.body.contains("stay on this device") && !m.body.contains("full"))
  );
  app.on_net(NetEvent::Favorites(parse(&Value::Array(full)).unwrap()));
  assert_eq!(app.res.favorites.list().len(), 33, "and it stays through the next reload");
  // pinned again from here past 32: the account is sent its newest 32, this machine keeps all 34
  if app.picker.is_none() {
    app.toggle_picker();
  }
  let at = tiles(&app).iter().position(|t| t.1 == "zqPogU").unwrap();
  app.picker.as_mut().unwrap().sel = at;
  alt_f(&mut app);
  let got = sent(&mut rx);
  assert_eq!(got.len(), 1);
  assert_eq!(got[0].as_array().unwrap().len(), 32);
  assert_eq!(got[0][31]["name"], "zqPogU", "the new pin is last");
  assert_eq!(app.res.favorites.list().len(), 34);
}

// a line that goes out with a favorite in it counts it as used: after the send, and the account hears of it only when
// an older favorite came back into its copy of 32
#[test]
fn a_sent_line_uses_the_favorites_in_it_and_never_slows_the_send() {
  let (mut app, mut rx) = app();
  app.on_net(NetEvent::Me(Some(me())));
  let list: Vec<Value> = (0..40)
    .map(|i| json!({ "name": format!("zqF{i:02}"), "url": stv(&format!("F{i:02}"), "2x"), "provider": "7tv", "id": format!("F{i:02}") }))
    .collect();
  // the account holds 32; 8 more are pinned here after them, so the 8 oldest are in this machine's list only
  app.on_net(NetEvent::Favorites(parse(&Value::Array(list[8..].to_vec())).unwrap()));
  std::thread::sleep(std::time::Duration::from_millis(3));
  for i in 0..8 {
    app.fav_toggle(&format!("zqF{i:02}"), &stv(&format!("F{i:02}"), "2x"), false);
    app.on_net(NetEvent::FavoritesSaved(true));
  }
  let _ = sent(&mut rx);
  assert_eq!(app.res.favorites.list().len(), 40);
  std::thread::sleep(std::time::Duration::from_millis(3));
  let pic = |i: usize| (format!("zqF{i:02}"), stv(&format!("F{i:02}"), "2x"));
  app.fav_used = vec![pic(30)];
  app.favorites_used();
  assert!(sent(&mut rx).is_empty(), "it was in the copy already: a clock moved, nothing is sent");
  std::thread::sleep(std::time::Duration::from_millis(3));
  app.fav_used = vec![pic(8)];
  app.favorites_used();
  let got = sent(&mut rx);
  assert_eq!(got.len(), 1, "an old favorite came back into the copy");
  let names: Vec<&str> = got[0].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
  assert_eq!(names.len(), 32);
  assert!(names.contains(&"zqF08") && !names.contains(&"zqF09"), "the one used longest ago made room");
  assert_eq!(app.res.favorites.list().len(), 40, "nothing was lost");
}

// a tile has the emote menu a line's emote has, the pin first; alt-m reaches it from the keyboard, a right-click on
// the tile from the mouse; its keys are the menu's while it is up, and escape closes only it
#[test]
fn a_picker_tile_has_the_emote_menu_with_the_pin_first_and_keys_to_reach_it() {
  use super::emote::Act;
  let (mut app, mut rx) = app();
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.toggle_picker();
  for c in ["z", "q", "A"] {
    app.picker_key(Key::Character(c), Some(c));
  }
  app.redraw();
  assert_eq!(tiles(&app)[0].1, "zqAaa");
  let acts = |app: &App| app.menu().map(|o| o.menu.items.iter().map(|r| r.0).collect::<Vec<_>>());
  assert_eq!(acts(&app), None);
  app.mods = ModifiersState::ALT;
  app.on_key(Key::Character("m"), Some("m"));
  app.mods = ModifiersState::empty();
  let rows = acts(&app).expect("alt-m opens the tile's menu");
  assert_eq!(rows[0], Act::Pin, "the pin leads");
  assert!(rows.contains(&Act::Block) && rows.contains(&Act::Copy) && rows.contains(&Act::Add), "{rows:?}");
  // escape closes the menu and leaves the picker
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.menu().is_none() && app.picker.is_some());
  // the mouse: a right-click on the first tile
  let g = app.picker_geo();
  let m = g.m;
  let at = (0..g.grid.h)
    .step_by(3)
    .flat_map(|y| (0..g.grid.w).step_by(3).map(move |x| (x, y)))
    .find(|&(x, y)| app.picker.as_ref().and_then(|p| p.cell_at(x, y, m)).is_some())
    .expect("a point on a tile");
  app.pointer = (g.grid.x + at.0, g.grid.y + at.1);
  app.right_click();
  assert_eq!(acts(&app).and_then(|r| r.first().copied()), Some(Act::Pin), "a right-click opens it too");
  // a second right-click closes it; reopen and pick the pin with enter: the favorite is written
  app.right_click();
  assert!(app.menu().is_none());
  app.right_click();
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.menu().is_none(), "the pick closed the menu");
  assert_eq!(sent(&mut rx).len(), 1, "the pin went to the account");
  assert!(app.picker.is_some());
}
