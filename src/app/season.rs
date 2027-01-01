// holiday emotes first, the app's end of the fetched half (model/season_variants.rs): ask heatsync for the
// season's own picture of the word typed, of the names its offer lists, and (once per room) of the room's own
// names; keep what comes back; and when a late answer teaches something, let the open list and the open tab
// cycle take it in. nothing here waits: tab answers at once from what is known
use std::collections::{HashMap, HashSet};

use super::App;
use crate::emotes::draft::Pic;
use crate::law::Season;
use crate::model::season_variants::{BATCH, Variant, WARM, valid_name};
use crate::net::Cmd;
use crate::util::time::now_ms;

impl App {
  // the season's pictures kept for it, as the law's emotes: one per name. built per offer from what was learned
  pub(super) fn variant_pics(&self, season: Season) -> HashMap<&str, Pic<'_>> {
    self.res.variants.all(season).map(|v| (&*v.name, Pic::variant(&v.name, &v.url, v.zero_width, season))).collect()
  }

  // ask for the pictures of `word` and of the names its offer lists (`near`), then, once per room and season,
  // of the room's own names (the ones you use first, up to WARM). only with the setting on, in a season
  pub(super) fn ask_variants(&mut self, word: &str, near: Vec<Box<str>>) {
    self.ask_variants_at(word, near, now_ms());
  }

  // the same at a given moment: the clock is a parameter so a test can be in december
  pub(super) fn ask_variants_at(&mut self, word: &str, near: Vec<Box<str>>, now: i64) {
    let Some(season) = self.season_at(now) else { return };
    let word = word.strip_prefix(':').unwrap_or(word);
    let names = std::iter::once(word).chain(near.iter().map(|n| &**n)).take(BATCH);
    let batches = self.res.variants.due(season, names, now);
    for b in batches {
      self.net.send(Cmd::Variants(season, b));
    }
    self.warm_room_at(season, now);
  }

  // a bare word being typed: the season copies of the emotes it could finish to are asked while you type, so the
  // first tab already has them (asked on the tab itself, the answer lands after the cursor and the plain copy
  // leads). only the names it offers, never the half-typed word, so a keystroke asks nothing it asked before
  pub(super) fn prewarm_word(&mut self) {
    self.prewarm_word_at(now_ms());
  }

  fn prewarm_word_at(&mut self, now: i64) {
    if self.season_at(now).is_none() {
      return;
    }
    let (text, cur) = (&self.line.text, self.line.cursor.min(self.line.text.len()));
    let run = text.as_bytes()[..cur].iter().rev().take_while(|b| crate::model::ident::name_byte(**b)).count();
    if run < 3 || !text.is_char_boundary(cur - run) {
      return;
    }
    let word = text[cur - run..cur].to_string();
    let near: Vec<Box<str>> =
      self.candidates_in(&word, false, None).into_iter().filter(|p| p.emote).map(|p| p.name).take(BATCH).collect();
    self.ask_variants_at("", near, now);
  }

  // the open room's own names are asked for as soon as its set is here, before any offer: the first tab then
  // already knows the season's copies. the same once-per-room warm the first offer does (a room with no names
  // yet is not counted as warmed). only with the setting on, in a season
  pub(super) fn warm_variants(&mut self) {
    self.warm_variants_at(now_ms());
  }

  fn warm_variants_at(&mut self, now: i64) {
    if let Some(season) = self.season_at(now) {
      self.warm_room_at(season, now);
      self.warm_own_at(season, now);
    }
  }

  // your own 7tv set, asked once per season as it lands: its names are in no room, so the room's warm never
  // covers them, and a name of yours (`okayga`) must lead with its santa copy on the first tab, not the second
  fn warm_own_at(&mut self, season: Season, now: i64) {
    let Some(id) = self.own_id() else { return };
    let mut names: Vec<(f64, Box<str>)> = {
      let d = self.draft();
      let names = self.res.personal.entries(id).into_iter().map(|(n, _)| n.to_string());
      names.filter(|n| valid_name(n)).map(|n| (self.frecency.score(&n, d.now), n.into())).collect()
    };
    if names.is_empty() || !self.res.variants.warm(season, &format!("own:{id}")) {
      return;
    }
    names.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let rest = names.iter().take(WARM).map(|(_, n)| &**n);
    for b in self.res.variants.due(season, rest, now) {
      self.net.send(Cmd::Variants(season, b));
    }
  }

  // the open room's names, the ones you use first, up to WARM, asked once per room and season
  fn warm_room_at(&mut self, season: Season, now: i64) {
    let (room, mut names): (Option<String>, Vec<(f64, Box<str>)>) = {
      let d = self.draft();
      let w = d.world(&self.res.blocked, &[]);
      let names = w.room.iter().flat_map(|r| r.names.keys());
      let names = names.filter(|n| valid_name(n)).map(|n| (self.frecency.score(n, d.now), n.as_str().into()));
      (d.leg.map(|p| format!("{}:{}", p.name(), d.chan)), names.collect())
    };
    if names.is_empty() || !room.is_some_and(|r| self.res.variants.warm(season, &r)) {
      return;
    }
    names.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let rest = names.iter().take(WARM).map(|(_, n)| &**n);
    for b in self.res.variants.due(season, rest, now) {
      self.net.send(Cmd::Variants(season, b));
    }
  }

  // the route answered. what it taught joins what is open: a `:` list is made again, a tab cycle takes the
  // fresh offer after its cursor (nothing up to it moves)
  pub(super) fn on_variants(&mut self, season: Season, found: Vec<(Box<str>, Option<Variant>)>) {
    if !self.res.variants.learn(season, found) {
      return;
    }
    self.sug.at.1 = usize::MAX;
    self.merge_offer();
    self.input_dirty = true;
    self.wake();
  }

  // the offer was made again (a late season answer, an emote set that landed after the tab) and what the open tab
  // cycle holds takes it in. nothing up to the cursor moves, except the first pick while the cycle is still on it:
  //  - the season's copy of that very name now leads the offer: it takes the first slot, so the name in the box
  //    stays and only its picture changes (the ext's lawSwapFirstPick)
  //  - the pick is one the local offer does not hold (a catalog look-alike shown because nothing local was here
  //    yet): the local offer takes the slot, the catalogs' picks follow it
  //  - the first tab found nothing to show and the local offer is here now: the tab lands on its first
  pub(super) fn merge_offer(&mut self) {
    let Some(c) = self.complete.as_ref().filter(|c| !c.typed.is_empty()) else { return };
    let fresh = self.candidates(&c.typed, false);
    let Some(c) = self.complete.as_mut() else { return };
    let key = |p: &crate::model::complete::Pick| (p.name.clone(), p.pic.as_ref().map(|r| r.url.clone()));
    let local: HashSet<_> = fresh.iter().map(key).collect();
    let pending = c.at == usize::MAX && c.matches.is_empty();
    let swap = c.at == 0
      && match (c.matches.first(), fresh.first()) {
        (Some(a), Some(b)) => {
          key(a) != key(b) && (a.name == b.name && local.contains(&key(a)) || a.emote && !local.contains(&key(a)))
        }
        _ => false,
      };
    let kept = if swap || c.at == usize::MAX { 0 } else { (c.at + 1).min(c.matches.len()) };
    let tail = c.matches.split_off(kept);
    let mut have: HashSet<_> = c.matches.iter().map(key).collect();
    for p in fresh {
      if have.insert(key(&p)) {
        c.matches.push(p);
      }
    }
    // what a catalog page added after the local offer stays at the end
    for p in tail {
      if !local.contains(&key(&p)) && have.insert(key(&p)) {
        c.matches.push(p);
      }
    }
    let land = pending && !c.matches.is_empty();
    if land {
      c.at = 0;
    }
    if swap || land {
      self.show_pick();
    }
  }

  // an emote set landed (a room's, yours, the globals): a tab cycle still on its first pick, or still waiting on the
  // catalogs because the first tab found nothing, asks for the season's copies of what the offer now holds and
  // takes the offer in. a tab pressed in the first seconds of a launch is the case: the room's set is not here yet
  pub(super) fn sets_landed(&mut self) {
    // the pictures a first tab lands on are looked at again, at idle
    self.tabwarm_arm();
    // the `:` list of the text as it stands is made again with what landed
    self.sug.at.1 = usize::MAX;
    self.input_dirty |= !self.line.text.is_empty();
    let Some(c) = self.complete.as_ref().filter(|c| !c.typed.is_empty() && matches!(c.at, 0 | usize::MAX)) else {
      return;
    };
    let typed = c.typed.clone();
    let near = self.candidates(&typed, false).into_iter().filter(|p| p.emote).map(|p| p.name).take(BATCH).collect();
    self.ask_variants(&typed, near);
    self.merge_offer();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::emotes::{Emote, Provider};
  use crate::model::complete::{Complete, Pick};
  use crate::net::Net;
  use crate::util::time::parse_iso;

  const DEC: &str = "2026-12-15T12:00:00Z";
  const JUN: &str = "2026-06-15T12:00:00Z";

  fn url7(id: &str) -> String {
    format!("https://cdn.7tv.app/emote/{id}/1x.webp")
  }

  fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(
      Some("fo_one"),
      Provider::SevenTv,
      [("KEKW".into(), e("A")), ("Pog".into(), e("B")), ("Zed".into(), e("Z"))].into(),
    );
    app.set.holiday_first = true;
    (app, rx)
  }

  fn learn(app: &mut App) {
    let v = Variant { name: "KEKW".into(), url: url7("H").into(), zero_width: false };
    assert!(app.res.variants.learn(Season::Christmas, vec![("KEKW".into(), Some(v))]));
  }

  fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(Season, Vec<Box<str>>)> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::Variants(s, n) = c { Some((s, n)) } else { None })
      .collect()
  }

  #[test]
  fn the_fetched_picture_stands_before_the_plain_copy_and_is_picked_as_its_own_url() {
    let (mut app, _rx) = app();
    learn(&mut app);
    let at = |app: &App, ms: &str| app.offer_at("KEKW", None, parse_iso(ms).unwrap()).0;
    let dec = at(&app, DEC);
    let urls: Vec<_> = dec.iter().map(|p| p.pic.as_ref().map(|r| r.url.to_string())).collect();
    assert_eq!(urls, [Some(url7("H")), Some(url7("A"))], "the fetched picture, then the room's");
    assert_eq!(dec[0].mark, Some('H'), "a pin: heatsync users only");
    assert_eq!(at(&app, JUN).len(), 1, "no season, no picture");
    app.set.holiday_first = false;
    assert_eq!(at(&app, DEC).len(), 1, "setting off, no picture");
  }

  #[test]
  fn names_are_asked_for_in_season_only_once_and_the_room_warms_once() {
    let (mut app, mut rx) = app();
    let ms = parse_iso(DEC).unwrap();
    app.ask_variants_at("KEKW", vec!["Pog".into()], ms);
    let got = asked(&mut rx);
    assert_eq!(got.len(), 2, "the word and what it offers, then the room's other names");
    assert_eq!(got[0], (Season::Christmas, vec!["KEKW".into(), "Pog".into()]));
    assert_eq!(got[1], (Season::Christmas, vec!["Zed".into()]));
    app.ask_variants_at("KEKW", vec!["Pog".into()], ms + 1000);
    assert!(asked(&mut rx).is_empty(), "nothing is asked twice in a minute, a room is warmed once");
    app.ask_variants_at("KEKW", vec![], parse_iso(JUN).unwrap());
    assert!(asked(&mut rx).is_empty(), "out of season nothing is asked");
    app.set.holiday_first = false;
    app.ask_variants_at("Pog", vec![], ms + 900_000);
    assert!(asked(&mut rx).is_empty(), "setting off, nothing is asked");
  }

  #[test]
  fn the_room_is_asked_for_as_its_set_lands_before_any_offer_and_only_once() {
    let (mut app, mut rx) = app();
    let ms = parse_iso(DEC).unwrap();
    app.warm_variants_at(ms);
    let got: Vec<_> = asked(&mut rx).into_iter().flat_map(|(_, n)| n).collect();
    assert_eq!(got.len(), 3, "every name of the room, before anything was typed: {got:?}");
    assert!(got.iter().any(|n| &**n == "KEKW"));
    app.warm_variants_at(ms + 1000);
    assert!(asked(&mut rx).is_empty(), "a room is warmed once");
  }

  #[test]
  fn a_room_with_no_names_yet_is_not_counted_as_warmed() {
    let (mut app, mut rx) = app();
    let ms = parse_iso(DEC).unwrap();
    app.res.emotes.drop_channel("fo_one");
    app.warm_variants_at(ms);
    assert!(asked(&mut rx).is_empty());
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("KEKW".into(), e("A"))].into());
    app.warm_variants_at(ms + 1000);
    assert_eq!(asked(&mut rx).len(), 1, "its names arrived: now it is asked");
  }

  #[test]
  fn setting_off_or_out_of_season_the_room_is_not_asked() {
    let (mut app, mut rx) = app();
    app.warm_variants_at(parse_iso(JUN).unwrap());
    assert!(asked(&mut rx).is_empty(), "out of season");
    app.set.holiday_first = false;
    app.warm_variants_at(parse_iso(DEC).unwrap());
    assert!(asked(&mut rx).is_empty(), "setting off");
  }

  #[test]
  fn the_first_offer_after_a_warm_answer_leads_with_the_santa_copy() {
    let (mut app, _rx) = app();
    let ms = parse_iso(DEC).unwrap();
    app.warm_variants_at(ms);
    learn(&mut app);
    let offer = app.offer_at("KEKW", None, ms).0;
    assert_eq!(offer[0].pic.as_ref().map(|r| r.url.to_string()), Some(url7("H")));
  }

  #[test]
  fn a_late_answer_keeps_what_the_cursor_passed_and_a_catalog_tail() {
    let (mut app, _rx) = app();
    let p = |n: &str, id: &str| Pick {
      name: n.into(),
      what: "x",
      emote: true,
      code: None,
      pic: Some(crate::model::catalog::Rec { url: url7(id).into(), zero_width: false, provider: "7tv" }),
      mark: None,
    };
    let (head, step, tail) = (p("Zed", "Z"), p("Pog", "B"), p("Catalog", "Q"));
    app.complete = Some(Complete {
      start: 0,
      end: 4,
      matches: vec![head.clone(), step.clone(), tail.clone()],
      typed: "KEKW".into(),
      at: 1,
      chipped: None,
      passed: None,
      remote: None,
    });
    learn(&mut app);
    app.merge_offer();
    let names: Vec<_> = app.complete.as_ref().unwrap().matches.iter().map(|m| m.name.to_string()).collect();
    assert_eq!(names[..2], ["Zed", "Pog"], "up to the cursor nothing moves");
    assert!(names.contains(&"KEKW".to_string()) && names.contains(&"Catalog".to_string()), "{names:?}");
  }

  #[test]
  fn your_own_set_is_asked_for_as_it_lands_and_only_once() {
    use crate::emotes::personal::Ev;
    use crate::net::NetEvent;
    let (mut app, mut rx) = app();
    app.on_net(NetEvent::Me(Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(42),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    })));
    let ms = parse_iso(DEC).unwrap();
    app.warm_variants_at(ms);
    asked(&mut rx);
    let own: crate::emotes::Set =
      [("Okayga".into(), Emote { url: url7("O").into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into();
    app.on_net(NetEvent::Personal(Ev::Grant { users: vec![42], set: "s".into() }));
    app.on_net(NetEvent::Personal(Ev::Set("s".into(), own)));
    app.warm_variants_at(ms + 1000);
    let got: Vec<_> = asked(&mut rx).into_iter().flat_map(|(_, n)| n).collect();
    assert!(got.iter().any(|n| &**n == "Okayga"), "a name of yours is asked before you type it: {got:?}");
    app.warm_variants_at(ms + 2000);
    assert!(asked(&mut rx).is_empty(), "once per season");
  }
  #[test]
  fn your_set_landing_before_your_login_is_asked_for_when_the_login_lands() {
    use crate::emotes::personal::Ev;
    use crate::net::NetEvent;
    let (mut app, mut rx) = app();
    // the login's own warm reads the real clock: out of season there is nothing to ask for
    if app.season_at(now_ms()).is_none() {
      return;
    }
    let own: crate::emotes::Set =
      [("Okayga".into(), Emote { url: url7("O").into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into();
    app.on_net(NetEvent::Personal(Ev::Grant { users: vec![42], set: "s".into() }));
    app.on_net(NetEvent::Personal(Ev::Set("s".into(), own)));
    asked(&mut rx);
    app.on_net(NetEvent::Me(Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(42),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    })));
    let got: Vec<_> = asked(&mut rx).into_iter().flat_map(|(_, n)| n).collect();
    assert!(got.iter().any(|n| &**n == "Okayga"), "the login finds the set already here: {got:?}");
  }
  #[test]
  fn a_lowercase_word_finds_the_santa_copy_of_the_rooms_capitalised_name() {
    let (mut app, _rx) = app();
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("Okayga".into(), e("P"))].into());
    let v = |n: &str| Variant { name: n.into(), url: url7("S").into(), zero_width: false };
    app
      .res
      .variants
      .learn(Season::Christmas, vec![("okayga".into(), Some(v("okayga"))), ("Okayga".into(), Some(v("Okayga")))]);
    let ms = parse_iso(DEC).unwrap();
    let offer = app.offer_at("okayga", None, ms).0;
    let urls: Vec<_> = offer.iter().map(|p| p.pic.as_ref().map(|r| r.url.to_string())).collect();
    assert_eq!(urls.first(), Some(&Some(url7("S"))), "the santa copy leads: {urls:?}");
  }
  #[test]
  fn typing_a_word_asks_for_the_copies_of_what_it_could_finish_to_before_any_tab() {
    let (mut app, mut rx) = app();
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("Okayga".into(), e("P"))].into());
    let ms = parse_iso(DEC).unwrap();
    app.line.insert("ok");
    app.prewarm_word_at(ms);
    assert!(asked(&mut rx).into_iter().flat_map(|(_, n)| n).all(|n| &*n != "Okayga"), "two letters are too few");
    app.line.insert("ay");
    app.prewarm_word_at(ms);
    let got: Vec<_> = asked(&mut rx).into_iter().flat_map(|(_, n)| n).collect();
    assert!(got.iter().any(|n| &**n == "Okayga"), "the name it could finish to is asked: {got:?}");
    assert!(got.iter().all(|n| &**n != "okay"), "never the half-typed word itself: {got:?}");
    app.line.insert("g");
    app.prewarm_word_at(ms + 1000);
    assert!(asked(&mut rx).iter().all(|(_, n)| n.iter().all(|x| &**x != "Okayga")), "nothing asked twice");
    app.prewarm_word_at(parse_iso(JUN).unwrap());
    assert!(asked(&mut rx).is_empty(), "out of season nothing is asked");
  }
  #[test]
  fn tab_on_a_lowercase_word_puts_the_santa_copy_of_the_rooms_name_in_the_box_whichever_answer_lands_first() {
    for answer_before_tab in [true, false] {
      let (mut app, _rx) = app();
      let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
      app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("Okayga".into(), e("P"))].into());
      let v = |n: &str| Variant { name: n.into(), url: url7("S").into(), zero_width: false };
      let found = vec![("okayga".into(), Some(v("okayga"))), ("Okayga".into(), Some(v("Okayga")))];
      if app.season_at(now_ms()).is_none() {
        return;
      }
      app.line.insert("okayga");
      if answer_before_tab {
        app.on_variants(Season::Christmas, found.clone());
      }
      app.tab_complete(false);
      if !answer_before_tab {
        app.on_variants(Season::Christmas, found);
      }
      assert_eq!(app.line.text, "Okayga ");
      assert_eq!(
        app.box_url("Okayga").as_deref(),
        Some(&*url7("S")),
        "the santa copy is in the box (answer before the tab: {answer_before_tab})"
      );
      let n = app.complete.as_ref().unwrap().matches.len();
      assert_eq!(n, 2, "the plain copy is still one tab away");
    }
  }

  // a launch: the room's set is not here when the first tab is pressed, so the tab found nothing local and went to
  // the catalogs; the set lands a moment later. the tab must end on the room's own emote, santa copy first
  #[test]
  fn a_tab_pressed_before_the_rooms_set_lands_takes_the_offer_when_it_does() {
    use crate::net::NetEvent;
    let (mut app, _rx) = app();
    app.res.emotes.drop_channel("fo_one");
    app.res.emotes.stamp("fo_one", Default::default());
    app.line.insert("okayga");
    app.tab_complete(false);
    assert_eq!(app.line.text, "okayga", "nothing local to put in the box yet");
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.on_net(NetEvent::Emotes(Some("fo_one".into()), Provider::SevenTv, [("Okayga".into(), e("P"))].into()));
    assert_eq!(app.line.text, "Okayga ", "the tab lands on the set's emote the moment it is here");
    assert_eq!(app.complete.as_ref().map(|c| c.at), Some(0));
    if app.season_at(now_ms()).is_none() {
      return;
    }
    let v = |n: &str| Variant { name: n.into(), url: url7("S").into(), zero_width: false };
    app.on_variants(Season::Christmas, vec![("Okayga".into(), Some(v("Okayga")))]);
    assert_eq!(app.box_url("Okayga").as_deref(), Some(&*url7("S")), "and its santa copy takes the picture");
  }

  // the catalogs answered first (their look-alike is in the box), then the room's set lands: the room's emote
  // takes the first slot and the look-alike is one tab away
  #[test]
  fn a_catalog_pick_in_the_box_gives_way_to_the_rooms_emote_when_its_set_lands() {
    use crate::net::NetEvent;
    let (mut app, _rx) = app();
    app.res.emotes.drop_channel("fo_one");
    app.res.emotes.stamp("fo_one", Default::default());
    let rec = |id: &str| crate::model::catalog::Rec { url: url7(id).into(), zero_width: false, provider: "7tv" };
    let catalog = Pick { name: "okayga".into(), what: "x", emote: true, code: None, pic: Some(rec("Q")), mark: None };
    app.line.insert("okayga");
    app.complete = Some(Complete {
      start: 0,
      end: 6,
      matches: vec![catalog],
      typed: "okayga".into(),
      at: 0,
      chipped: None,
      passed: None,
      remote: None,
    });
    app.show_pick();
    assert_eq!(app.line.text, "okayga ");
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.on_net(NetEvent::Emotes(Some("fo_one".into()), Provider::SevenTv, [("Okayga".into(), e("P"))].into()));
    assert_eq!(app.line.text, "Okayga ", "the room's emote is in the box");
    let c = app.complete.as_ref().unwrap();
    assert_eq!((c.at, &*c.matches[0].name), (0, "Okayga"));
    assert!(c.matches.iter().any(|m| &*m.name == "okayga"), "the catalog's pick is still one tab away");
  }

  // past the first pick nothing moves: a set landing under a cycle the user has stepped on leaves it alone
  #[test]
  fn a_set_landing_leaves_a_cycle_the_user_stepped_on_alone() {
    use crate::net::NetEvent;
    let (mut app, _rx) = app();
    app.line.insert("ze");
    app.tab_complete(false);
    app.tab_complete(false);
    let before = app.complete.as_ref().map(|c| (c.at, c.matches.len()));
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.on_net(NetEvent::Emotes(Some("fo_one".into()), Provider::SevenTv, [("Zebra".into(), e("ZB"))].into()));
    assert_eq!(app.complete.as_ref().map(|c| c.at), before.map(|b| b.0));
  }

  // the `:` list opened on a word before the room's set was here is made again when the set lands
  #[test]
  fn a_colon_list_with_nothing_to_show_fills_when_the_rooms_set_lands() {
    use crate::net::NetEvent;
    let (mut app, _rx) = app();
    app.res.emotes.drop_channel("fo_one");
    app.res.emotes.stamp("fo_one", Default::default());
    app.line.insert(":okayg");
    app.sync_suggest();
    assert!(app.sug.list.is_none(), "nothing to list yet");
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.on_net(NetEvent::Emotes(Some("fo_one".into()), Provider::SevenTv, [("Okayga".into(), e("P"))].into()));
    app.sync_suggest();
    let list = app.sug.list.as_ref().expect("the list is made again");
    assert!(list.items.iter().any(|p| &*p.name == "Okayga"));
  }

  // a santa copy you saved to your own inventory (a pick you sent) carries no 7tv tag, and the plain copy of its
  // name in your own 7tv set or the room's sent first: the picture the season fetched is the season's, held or not
  #[test]
  fn a_held_copy_of_the_fetched_picture_leads_the_plain_copies_of_its_name() {
    let (mut app, _rx) = app();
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
    let row = serde_json::json!({"custom_name": "KEKW", "url": url7("H"), "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(1, "KEKW", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    learn(&mut app);
    let dec = app.offer_at("kekw", None, parse_iso(DEC).unwrap()).0;
    let urls: Vec<_> = dec.iter().map(|p| p.pic.as_ref().map(|r| r.url.to_string())).collect();
    assert_eq!(urls.first(), Some(&Some(url7("H"))), "the season's picture leads, held or not: {urls:?}");
  }
}
