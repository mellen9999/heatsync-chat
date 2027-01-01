// the season ends by itself at the turn of the year on the device's own clock: dec 31 23:59 a santa copy picked in
// the box is the word's pick, jan 1 00:01 with the setting still on it is not, and nothing saved is touched. the
// clock is a parameter, pinned to the two minutes either side of midnight (local time: the test sets no zone, so
// it reads the zone the machine has, and both moments are the same wall clock there)

use super::*;
use crate::emotes::draft::Draft;
use crate::emotes::{Emote, Provider};
use crate::model::catalog::Rec;
use crate::net::Cmd;
use crate::net::Net;
use crate::util::time::{Local, now_ms};

fn url7(id: &str) -> String {
  format!("https://cdn.7tv.app/emote/{id}/1x.webp")
}

// a local wall-clock moment as ms, found by walking from now: the zone is whatever the machine has
fn at_local(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
  let mut ms = now_ms();
  for _ in 0..8 {
    let t = Local::of(ms).unwrap();
    let want = [y as i64, mo as i64, d as i64, h as i64, mi as i64];
    let have = [t.y as i64, t.mo as i64, t.d as i64, t.h as i64, t.mi as i64];
    let days = |a: [i64; 5]| {
      let (y, m, d) = (a[0], a[1], a[2]);
      let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
      let era = y2.div_euclid(400);
      let yoe = y2 - era * 400;
      let doy = (153 * m2 + 2) / 5 + d - 1;
      let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
      era * 146_097 + doe
    };
    let delta = (days(want) - days(have)) * 1440 + (want[3] - have[3]) * 60 + (want[4] - have[4]);
    if delta == 0 {
      return ms;
    }
    ms += delta * 60_000;
  }
  panic!("no local moment found");
}

fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("KEKW".into(), e("A")), ("Pog".into(), e("B"))].into());
  app.set.holiday_first = true;
  (app, rx)
}

fn learn(app: &mut App) {
  let v = crate::model::season_variants::Variant { name: "KEKW".into(), url: url7("H").into(), zero_width: false };
  assert!(app.res.variants.learn(crate::law::Season::Christmas, vec![("KEKW".into(), Some(v))]));
}

fn word_at(app: &App, ms: i64) -> Option<String> {
  let d = Draft { season: app.season_at(ms), ..app.draft() };
  d.word(Some(&app.line.picks), "KEKW").map(|(f, _)| f.0.to_string())
}

#[test]
fn a_season_pick_in_the_box_is_the_plain_word_after_new_year_and_the_setting_stays_on() {
  let (mut app, _rx) = app();
  learn(&mut app);
  app.line.picks.put("KEKW", Some(Rec { url: url7("H").into(), zero_width: false, provider: "7tv" }));
  let (eve, new_year) = (at_local(2026, 12, 31, 23, 59), at_local(2027, 1, 1, 0, 1));
  assert_eq!(word_at(&app, eve), Some(url7("H")), "dec 31 23:59: the picked santa copy is the word");
  assert_eq!(word_at(&app, new_year), Some(url7("A")), "jan 1 00:01: the room's copy");
  let told = |ms: i64| {
    let d = Draft { season: app.season_at(ms), ..app.draft() };
    d.told(&app.res.blocked, "KEKW", &app.line.picks).len()
  };
  assert_eq!((told(eve), told(new_year)), (1, 0), "the room is told the santa copy until the season ends");
  assert!(app.set.holiday_first, "the setting is not touched");
  assert!(app.line.picks.get("KEKW").is_some(), "the draft's pick is read past, not deleted");
  assert!(app.res.variants.any(crate::law::Season::Christmas), "what was fetched is kept");
}

#[test]
fn the_offer_has_no_season_copy_after_new_year_with_the_setting_on() {
  let (mut app, _rx) = app();
  learn(&mut app);
  let (eve, new_year) = (at_local(2026, 12, 31, 23, 59), at_local(2027, 1, 1, 0, 1));
  let urls =
    |ms| app.offer_at("KEKW", None, ms).0.iter().map(|p| p.pic.as_ref().map(|r| r.url.to_string())).collect::<Vec<_>>();
  assert_eq!(urls(eve), [Some(url7("H")), Some(url7("A"))]);
  assert_eq!(urls(new_year), [Some(url7("A"))]);
  assert_eq!(app.season_at(eve), Some(crate::law::Season::Christmas));
  assert_eq!(app.season_at(new_year), None);
}

#[test]
fn an_empty_whole_answer_is_plain_and_the_names_are_not_asked_again() {
  let (mut app, mut rx) = app();
  let ms = at_local(2026, 12, 15, 12, 0);
  app.ask_variants_at("KEKW", vec!["Pog".into()], ms);
  let mut asked = Vec::new();
  while let Ok(c) = rx.try_recv() {
    if let Cmd::Variants(s, n) = c {
      asked.push((s, n));
    }
  }
  assert!(!asked.is_empty());
  for (s, names) in asked {
    let found = crate::model::season_variants::parse(&serde_json::json!({ "variants": {} }), &names);
    assert_eq!(found.len(), names.len(), "each name is answered: none");
    app.on_variants(s, found);
  }
  app.ask_variants_at("KEKW", vec!["Pog".into()], ms + 600_000);
  assert!(std::iter::from_fn(|| rx.try_recv().ok()).all(|c| !matches!(c, Cmd::Variants(..))), "nothing asked again");
  assert_eq!(app.offer_at("KEKW", None, ms).0.len(), 1, "plain");
}
