// holiday emotes first and a /w /dm /r line, as the tab box and the send read them (split from complete.rs's tests)
use super::tests::{asked, hit, signed_in};
use crate::app::App;
use crate::net::emote_ops::EmoteCmd;
use crate::net::{Cmd, Net};

// holiday emotes first offers the season's own picture of a name. taking it is this line's pick: the room hears it
// (the vouch). it is never saved, swapped in or added, whatever the setting says by then. what a send saves is the
// plain copy of the name it stood beside in the offer: an add only, by the usual rules (nothing you own, nothing the
// room has, a device save signed out), and none known = nothing. a plain catalog pick still swaps and adds as ever
#[test]
fn a_season_copy_is_the_lines_pick_and_its_plain_copy_is_what_is_saved() {
  use crate::law::Season;
  use crate::model::catalog::{Rec, Registry};
  use crate::model::season_variants::Variant;
  const XMAS: &str = "5f1a2b3c4d5e6f708192a3b4";
  const OTHER: &str = "60a1b2c3d4e5f60718293a4b";
  const MINE: &str = "60a1b2c3d4e5f60718293a4c";
  let url = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  let xmas = Variant { name: "oh".into(), url: url(XMAS).into(), zero_width: false };
  assert!(app.res.variants.learn(Season::Christmas, vec![("oh".into(), Some(xmas))]));
  let rec = |id: &str| Rec::of(&hit("oh", id));
  // a pick of the season copy, with the plain copy it stood beside (or none)
  let season = |plain: Option<&str>| {
    let mut picks = Registry::default();
    picks.put("oh", Some(rec(XMAS)));
    picks.set_plain("oh", plain.map(rec));
    picks
  };
  let plain_pick = || {
    let mut picks = Registry::default();
    picks.track(&hit("oh", OTHER));
    picks
  };
  let adds = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| -> Vec<(String, String, bool)> {
    asked(rx)
      .into_iter()
      .filter_map(|c| match c {
        Cmd::Emote(EmoteCmd::Add { name, url, .. }) => Some((name.to_string(), url.to_string(), false)),
        Cmd::Emote(EmoteCmd::Swap { name, url, .. }) => Some((name.to_string(), url.to_string(), true)),
        _ => None,
      })
      .collect()
  };
  // signed out: the device's list keeps the plain copy, never the season's; no plain known keeps nothing
  assert!(app.ship_picks("oh", &season(None)).is_empty());
  assert!(app.res.yours.entries().is_empty(), "no plain copy known: nothing is kept");
  app.ship_picks("oh", &season(Some(OTHER)));
  assert_eq!(app.res.yours.entries().len(), 1, "the plain copy joins this device's list");
  assert!(app.res.yours.entries()[0].key().contains(OTHER), "{:?}", app.res.yours.entries()[0].key());
  app.ship_picks("oh", &season(Some(MINE)));
  assert_eq!(app.res.yours.entries().len(), 1, "a name your list already answers is left alone");
  // signed in, nothing of that name yet: the plain copy is added
  signed_in(&mut app);
  let vouched = app.ship_picks("oh", &season(Some(OTHER)));
  // the setting is off here, so no season is in force: the season copy is not a pick now and is not told (the pinned
  // clock test in tests_season_end.rs has the in-season side); what is saved does not care, as below
  assert!(vouched.is_empty(), "no season in force: the room is told nothing of the season copy");
  let _ = adds(&mut rx);
  app.ship_picks("oh", &season(Some(OTHER)));
  assert_eq!(adds(&mut rx), [("oh".to_string(), url(OTHER), false)], "the plain copy, as an add");
  app.ship_picks("oh", &season(None));
  assert!(adds(&mut rx).is_empty(), "no plain known: nothing");
  // the setting turned off since: the same
  app.set.holiday_first = false;
  app.ship_picks("oh", &season(Some(OTHER)));
  assert_eq!(adds(&mut rx), [("oh".to_string(), url(OTHER), false)]);
  // the room already has that picture: nothing
  app.res.emotes.set(
    Some("fo_one"),
    crate::emotes::Provider::SevenTv,
    [(
      "oh".into(),
      crate::emotes::Emote { url: url(OTHER).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 },
    )]
    .into(),
  );
  app.ship_picks("oh", &season(Some(OTHER)));
  assert!(adds(&mut rx).is_empty(), "the room has it");
  app.res.emotes.drop_channel("fo_one");
  // owning a plain oh: never a swap, whatever the pick brings
  let row = serde_json::json!({"custom_name": "oh", "url": url(MINE), "width": 32, "height": 32,
  "added_at": "2026-10-30T22:26:51.099Z"});
  app.res.senders.lookup(1, "oh", 0);
  app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
  app.ship_picks("oh", &season(Some(OTHER)));
  assert!(adds(&mut rx).is_empty(), "owned: unchanged");
  // another oh picked from the catalog on purpose still swaps, as before
  app.ship_picks("oh", &plain_pick());
  assert_eq!(adds(&mut rx), [("oh".to_string(), url(OTHER), true)]);
}

// stepping onto the season copy in a tab cycle files the plain copy it stands beside with the pick
#[test]
fn tab_files_the_plain_copy_beside_a_season_pick() {
  use crate::law::Season;
  use crate::model::complete::{Complete, Pick};
  use crate::model::season_variants::Variant;
  let url = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  let xmas = Variant { name: "oh".into(), url: url("X").into(), zero_width: false };
  assert!(app.res.variants.learn(Season::Christmas, vec![("oh".into(), Some(xmas))]));
  let p = |id: &str| Pick {
    name: "oh".into(),
    what: "x",
    emote: true,
    code: None,
    pic: Some(crate::model::catalog::Rec { url: url(id).into(), zero_width: false, provider: "7tv" }),
    mark: None,
  };
  app.line.insert("oh");
  app.complete = Some(Complete {
    start: 0,
    end: 2,
    matches: vec![p("X"), p("P")],
    typed: "oh".into(),
    at: 0,
    chipped: None,
    passed: None,
    remote: None,
  });
  app.show_pick();
  assert_eq!(app.line.picks.get("oh").map(|r| r.url.to_string()), Some(url("X")));
  assert_eq!(app.line.picks.plain("oh").map(|r| r.url.to_string()), Some(url("P")));
  // stepping on to the plain copy: that is the pick, with no plain beside it
  app.complete.as_mut().unwrap().at = 1;
  app.show_pick();
  assert_eq!(app.line.picks.get("oh").map(|r| r.url.to_string()), Some(url("P")));
  assert!(app.line.picks.plain("oh").is_none());
}

// a /w, /dm or /r line goes to a person, not a room: tab offers what the sent whisper draws (yours), never the
// room's emote of the open tab
#[test]
fn a_whisper_line_in_a_room_reads_no_room() {
  use crate::emotes::{Emote, Provider};
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  signed_in(&mut app);
  let url = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
  let e = |id: &str| Emote { url: url(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("Pepe".into(), e("ROOM"))].into());
  let row = serde_json::json!({"custom_name": "Pepe", "url": url("MINE"), "width": 32, "height": 32,
  "added_at": "2026-10-30T22:26:51.099Z"});
  app.res.senders.lookup(1, "Pepe", 0);
  app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
  let urls = |app: &App| -> Vec<String> {
    app.candidates("pepe", false).iter().filter_map(|p| p.pic.as_ref().map(|r| r.url.to_string())).collect()
  };
  app.line.insert("hi pepe");
  assert_eq!(urls(&app), [url("ROOM")], "a chat line reads the room");
  for line in ["/w amy pepe", "/dm amy pepe", "/r pepe", "/WHISPER amy pepe"] {
    (app.complete, app.line) = (None, Default::default());
    app.line.insert(line);
    assert!(app.leg().is_none(), "{line}: no room");
    assert_eq!(urls(&app), [url("MINE")], "{line}: what the whisper draws");
  }
  (app.complete, app.line) = (None, Default::default());
  app.line.insert("/me pepe");
  assert_eq!(urls(&app), [url("ROOM")], "/me is a room's line");
}
