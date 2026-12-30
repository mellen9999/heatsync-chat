// the pictures a first tab is likeliest to land on, decoded before the tab: the emotes you send most, your own
// (inventory, 7tv set, subs, kept on this device) and the global sets (twitch, 7tv, bttv, ffz), so tab on "kappa"
// puts the picture in, not a square for the length of a load. the open room's own set is warmed too, short names
// first and capped (a big room is thousands of files; the next five steps of every tab are loaded as it walks,
// `prefetch_ahead`), and follows the tab: switching rooms warms the new one.
// never on a key: this runs once per set load, at idle, in small chunks a moment apart, and waits while the window
// is hidden. nothing in the key path, a tab or a frame reaches it. a picture is the file the chip draws (same url,
// same size), never one you blocked or the switches hide, and only https. a newer run keeps what it still wants, in
// its own order, within the cap, and lets the rest go back to the ordinary rules (`Images::unhold`)
use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use super::App;
use crate::emotes::Provider;
use crate::images::{ImgId, NO_IMG};
use crate::model::message::Platform;
use crate::ui::res::EMOTE_PX;
use crate::util::time::now_ms;

// files held at most: the globals and yours of a viewer are a few hundred
const MAX: usize = 600;
// and the open room's own set, on top of them: taken in turn with the globals, so neither waits behind the other
const ROOM_MAX: usize = 300;
// of them the names you send most come first
const USED: usize = 80;
// files started per slice, and the pause between slices, so a few hundred small files never arrive as one burst
const CHUNK: usize = 10;
const GAP: Duration = Duration::from_millis(150);
// after a set lands, before the first slice: short, so a first tab soon after start finds the globals warm; the first rows ask for their own pictures before it
const IDLE: Duration = Duration::from_millis(800);
// a hidden window is looked at again this often
const HIDDEN: Duration = Duration::from_secs(1);
// decoded bytes the held pictures may hold: an animated emote can be megabytes, and the 24MB the chat draws from
// is not for pictures nobody has pressed tab on yet
const HELD_BYTES: usize = 8 << 20;
// the global sets in the order a first tab is likeliest to land in them
const SETS: [Provider; 5] = [Provider::Twitch, Provider::SevenTv, Provider::Bttv, Provider::Ffz, Provider::Kick];

#[derive(Default)]
pub(super) struct TabWarm {
  // when the next slice runs
  pub(super) due: Option<Instant>,
  // a set landed (or the size changed) since the plan was made
  dirty: bool,
  // the plan the run in hand (or the last one) was made from
  sig: u64,
  // the files of the run still to start, best first
  todo: VecDeque<Box<str>>,
  // the pictures this run holds, in its order
  taken: Vec<ImgId>,
  // the pictures the last finished run holds
  held: Vec<ImgId>,
}

impl App {
  // a set landed (yours, the room's, the globals) or the size changed: the plan is looked at again at idle. nothing
  // is read here, and no key, tab or frame comes this way
  pub(super) fn tabwarm_arm(&mut self) {
    self.tabwarm.dirty = true;
    if self.tabwarm.due.is_none() && self.tabwarm.todo.is_empty() {
      self.tabwarm.due = Some(Instant::now() + IDLE);
    }
  }

  // the files a first tab is likeliest to land on, best first: what you send, what is yours, the globals
  fn tabwarm_files(&self) -> Vec<Box<str>> {
    let blocked = &self.res.blocked;
    let (mut out, mut seen) = (Vec::<Box<str>>::new(), HashSet::<Box<str>>::new());
    // true when the file was taken
    let mut take = |name: &str, url: &str, cap: usize| {
      let ok =
        out.len() < cap && url.starts_with("https://") && !blocked.contains(name, url) && seen.insert(url.into());
      if ok {
        out.push(url.into());
      }
      ok
    };
    for name in self.frecency.top(USED, now_ms()) {
      if let Some(url) = self.box_url(&name) {
        take(&name, &url, MAX);
      }
    }
    let res = &self.res;
    if let Some(id) = self.own_id() {
      if res.look.inventory_emotes {
        let mut mine = res.senders.entries(id, now_ms());
        mine.sort_by(|a, b| a.0.cmp(b.0));
        mine.iter().for_each(|(n, e)| {
          take(n, &e.url, MAX);
        });
      }
      res.personal.entries(id).iter().for_each(|(n, e)| {
        take(n, &e.url, MAX);
      });
    }
    res.emotes.sub_entries(self.draft_room()).iter().filter(|e| !e.1.hidden()).for_each(|(n, e)| {
      take(n, &e.url, MAX);
    });
    if res.look.inventory_emotes {
      for (i, e) in res.yours.entries().iter().enumerate() {
        take(e.word(), res.yours.url(i), MAX);
      }
    }
    let all = res.emotes.global_all();
    let mut globals = Vec::new();
    for p in SETS {
      // short names first (the ones typed most), then by name: the same order every time, whatever the map holds
      let mut set: Vec<_> = all.iter().filter(|g| g.1 == p).collect();
      set.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(b.0)));
      globals.extend(set.iter().map(|g| (g.0, &*g.2.url)));
    }
    // the open room's own set, as tab offers it on this leg, in the same order
    // (the tab's first source of a platform, never read off the line being typed or a reply)
    let mut room = Vec::new();
    if let Some(t) = self.tabs.get(self.active) {
      let at = [Platform::Twitch, Platform::Kick, Platform::Youtube]
        .into_iter()
        .find_map(|p| t.sources.iter().position(|s| s.0 == p));
      if let Some(i) = at {
        room = res.emotes.channel_entries(t.room_of(i), t.sources[i].0);
      }
    }
    room.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(b.0)));
    // one of each in turn, so a big room never waits behind the globals nor the globals behind it
    let (mut g, mut r) = (globals.into_iter(), room.into_iter().take(ROOM_MAX));
    let mut held = 0;
    loop {
      let (a, b) = (g.next(), r.next());
      if a.is_none() && b.is_none() {
        break;
      }
      if let Some((n, u)) = a {
        take(n, u, MAX + held);
      }
      if let Some((n, e)) = b {
        held += usize::from(take(n, &e.url, MAX + ROOM_MAX));
      }
    }
    out
  }

  // the plan is asked for: a new one starts a run, the same one as the last is nothing
  fn tabwarm_plan(&mut self) {
    self.tabwarm.dirty = false;
    let files = self.tabwarm_files();
    let mut h = DefaultHasher::new();
    (self.res.images.px(EMOTE_PX), &files).hash(&mut h);
    let sig = h.finish();
    if sig == self.tabwarm.sig {
      return;
    }
    self.tabwarm.sig = sig;
    self.tabwarm.taken.clear();
    self.tabwarm.todo = files.into();
  }

  // the run ended: what it did not take goes back to the ordinary rules, and a set that landed meanwhile asks again
  fn tabwarm_done(&mut self) {
    let kept: HashSet<ImgId> = self.tabwarm.taken.iter().copied().collect();
    for id in std::mem::take(&mut self.tabwarm.held) {
      if !kept.contains(&id) {
        self.res.images.unhold(id);
      }
    }
    self.tabwarm.held = std::mem::take(&mut self.tabwarm.taken);
    if self.tabwarm.dirty {
      self.tabwarm.due = Some(Instant::now() + IDLE);
    }
  }

  // the loop's turn when a slice is due: the next few files start loading
  pub(super) fn tabwarm_tick(&mut self) {
    self.tabwarm.due = None;
    if self.occluded {
      self.tabwarm.due = Some(Instant::now() + HIDDEN);
      return;
    }
    if self.tabwarm.todo.is_empty() {
      if !self.tabwarm.dirty {
        return;
      }
      self.tabwarm_plan();
      if self.tabwarm.todo.is_empty() {
        return;
      }
    }
    if self.res.images.held_bytes() >= HELD_BYTES {
      self.tabwarm.todo.clear();
    }
    let mut started = 0;
    while started < CHUNK
      && let Some(url) = self.tabwarm.todo.pop_front()
    {
      let id = self.res.images.id(&url, EMOTE_PX);
      if id == NO_IMG {
        continue;
      }
      self.tabwarm.taken.push(id);
      started += usize::from(self.res.images.hold(id));
    }
    if self.tabwarm.todo.is_empty() {
      self.tabwarm_done();
    } else {
      self.tabwarm.due = Some(Instant::now() + GAP);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::emotes::{Emote, Provider};
  use crate::net::{Cmd, Net};
  use winit::keyboard::{Key, NamedKey};

  type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

  // release builds hold the time to a few ms; the debug build runs several times slower, so its ceiling is wider
  // (the work counts below are what catches a regression on either)
  const CEILING_MS: f64 = if cfg!(debug_assertions) { 400.0 } else { 40.0 };

  fn emote(url: String) -> Emote {
    Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 }
  }

  fn url(i: usize) -> String {
    format!("https://cdn.7tv.app/emote/zzwarm{i:05}/1x.webp")
  }

  // a window with the room's 2.5k and the globals' 1.5k loaded: a twitch `Kappa` and the 7tv `Gl....Kappa`s (the
  // fixture of `a_first_tab_on_a_big_room_is_fast`)
  fn app() -> (App, Rx) {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.set.vi = false;
    app.resized(720, 480);
    let global = (0..1500).map(|i| (format!("Gl{i:04}Kappa").into(), emote(url(i)))).collect();
    app.res.emotes.set(None, Provider::SevenTv, global);
    let twitch = [("Kappa".into(), emote("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0".into()))];
    app.res.emotes.set(None, Provider::Twitch, twitch.into());
    let room = (0..2500).map(|i| (format!("Po{i:04}Room").into(), emote(url(2000 + i)))).collect();
    app.res.emotes.set(Some("fo_one"), Provider::SevenTv, room);
    app.redraw();
    while rx.try_recv().is_ok() {}
    app.res.images.take_wanted();
    (app, rx)
  }

  fn type_in(app: &mut App, s: &'static str) {
    for (i, ch) in s.char_indices() {
      let c = &s[i..i + ch.len_utf8()];
      app.on_key(Key::Character(c), Some(c));
    }
  }

  // the chip of the first emote in the box can be drawn now: its frame is decoded and in hand
  fn drawable(app: &mut App) -> bool {
    let id = app.input_chips().first().and_then(|c| c.layers.first().copied());
    id.is_some_and(|id| app.res.images.frame(id).is_some())
  }

  fn wanted(app: &mut App) -> Vec<String> {
    app.res.images.take_wanted().into_iter().map(|w| w.1.to_string()).collect()
  }

  // the first tab on "kap": (ms for the text to be in the box, the picture is ready to draw, a load was asked for)
  fn first_tab(app: &mut App) -> (f64, bool, bool) {
    type_in(app, "kap");
    let t0 = Instant::now();
    app.on_key(Key::Named(NamedKey::Tab), None);
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    assert!(app.line.text.starts_with("Kappa"), "{}", app.line.text);
    let ready = drawable(app);
    (ms, ready, !wanted(app).is_empty())
  }

  // runs the warm to its end the way the loop does, a slice when it is due: every slice's loads, in order
  fn run(app: &mut App) -> Vec<Vec<String>> {
    let mut slices = Vec::new();
    for _ in 0..200 {
      let Some(due) = app.tabwarm.due else { break };
      assert!(due > Instant::now(), "a slice waits its turn");
      app.tabwarm.due = Some(Instant::now());
      app.tabwarm_tick();
      let asked = app.res.images.take_wanted();
      slices.push(asked.iter().map(|w| w.1.to_string()).collect());
      for (id, url, h) in asked {
        app.res.images.loaded(id, h, Ok(crate::fake::picture(&url, h)));
      }
    }
    slices
  }

  // how long after a set lands the first tab on the twitch `Kappa` finds it warm (the clock is not waited: the
  // slice it starts in, times the pause, after the idle wait; loading a small file adds a few ms on top)
  fn warm_at_ms(app: &mut App) -> u64 {
    let slices = run(app);
    let slice = slices.iter().position(|s| s.iter().any(|u| u.contains("/emoticons/v2/25/"))).expect("kappa is warmed");
    IDLE.as_millis() as u64 + slice as u64 * GAP.as_millis() as u64
  }

  #[test]
  fn a_global_is_warm_about_a_second_after_the_sets_land_and_two_with_80_used_names_ahead_of_it() {
    let (mut bare, _rx) = app();
    bare.sets_landed();
    let bare_ms = warm_at_ms(&mut bare);
    let (mut used, _rx) = app();
    for i in 100..180 {
      used.frecency.record(&format!("Gl{i:04}Kappa"), now_ms());
    }
    used.sets_landed();
    let used_ms = warm_at_ms(&mut used);
    println!("kappa warm after the sets land: {bare_ms}ms bare, {used_ms}ms with 80 used names first");
    assert!(bare_ms <= 1000, "{bare_ms}");
    assert!(used_ms <= 2200, "{used_ms}");
  }

  // before: a cold first tab puts the text in at once, and the picture waits on a load it asks for then
  #[test]
  fn a_cold_first_tab_has_its_text_at_once_and_a_stand_in_for_the_picture() {
    let (mut app, _rx) = app();
    let (ms, ready, asked) = first_tab(&mut app);
    println!("cold first tab: text in {ms:.1}ms, picture ready: {ready}, load asked at the press: {asked}");
    assert!(ms < CEILING_MS, "{ms:.1}ms");
    assert!(!ready && asked, "nothing warmed it: the chip holds a stand-in until the download lands");
  }

  // a landed set arms the warm; nothing loads before idle, then 10 files a slice, yours before the globals, the
  // twitch globals before 7tv's, at most 600, each file once
  #[test]
  fn the_warm_queues_used_then_the_globals_at_idle_in_chunks_capped_and_in_order() {
    let (mut app, _rx) = app();
    app.frecency.record("Gl0007Kappa", now_ms());
    app.frecency.record("Gl0007Kappa", now_ms());
    app.frecency.record("Gl0003Kappa", now_ms());
    app.sets_landed();
    let due = app.tabwarm.due.expect("a set landing arms the warm");
    assert!(due >= Instant::now() + IDLE - Duration::from_millis(100), "at idle, not now");
    assert!(wanted(&mut app).is_empty(), "arming loads nothing");
    let slices = run(&mut app);
    let all: Vec<&String> = slices.iter().flatten().collect();
    assert!(slices.iter().all(|s| s.len() <= CHUNK), "{:?}", slices.iter().map(Vec::len).collect::<Vec<_>>());
    assert_eq!(all.len(), MAX + ROOM_MAX, "capped at {MAX} of the 1.5k globals and {ROOM_MAX} of the room's 2.5k");
    let first = |n: usize| all[n].as_str();
    assert_eq!(first(0), url(7), "what you send most leads");
    assert_eq!(first(1), url(3));
    assert!(first(2).contains("jtvnw.net"), "then the twitch globals: {}", first(2));
    let uniq: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(uniq.len(), all.len(), "each file once");
    assert!(app.tabwarm.due.is_none(), "the run ended");
    assert!(app.res.images.held_bytes() > 0);
  }

  // a first tab on a global after the warm: the picture is in hand, nothing is asked at the press, the text is as fast
  #[test]
  fn a_first_tab_after_the_warm_draws_the_picture_with_no_stand_in() {
    let (mut app, _rx) = app();
    app.sets_landed();
    run(&mut app);
    let (ms, ready, asked) = first_tab(&mut app);
    println!("first tab after the warm: text in {ms:.1}ms, picture ready: {ready}, load asked at the press: {asked}");
    assert!(ms < CEILING_MS, "{ms:.1}ms");
    assert!(ready, "the chip draws the picture, not a stand-in");
    assert!(!asked, "and the press asked for nothing");
  }

  // a key and a tab queue nothing new, however many, before or after the warm
  #[test]
  fn keys_and_a_tab_queue_nothing_and_arm_nothing() {
    let (mut app, mut rx) = app();
    app.sets_landed();
    run(&mut app);
    while rx.try_recv().is_ok() {}
    for _ in 0..3 {
      for k in ["K", "a", "p", "p", "a"] {
        app.on_key(Key::Character(k), Some(k));
        app.redraw();
      }
      assert!(app.tabwarm.due.is_none() && app.tabwarm.todo.is_empty(), "a key arms nothing");
      app.on_key(Key::Named(NamedKey::Tab), None);
      app.on_key(Key::Named(NamedKey::Escape), None);
      app.redraw();
      assert!(app.tabwarm.due.is_none() && app.tabwarm.todo.is_empty(), "a tab arms nothing");
    }
  }

  // before the warm too: keys on a fresh window leave it unarmed
  #[test]
  fn a_burst_of_keys_on_a_fresh_window_arms_nothing() {
    let (mut app, _rx) = app();
    for k in ["Z", "z", "f", "o", "o"] {
      app.on_key(Key::Character(k), Some(k));
      app.redraw();
    }
    assert!(app.tabwarm.due.is_none());
    assert!(wanted(&mut app).is_empty());
  }

  // what you blocked or the switches hide, and a plain http address, are never fetched
  #[test]
  fn blocked_hidden_and_plain_http_are_never_warmed() {
    let (mut app, _rx) = app();
    let mut set: crate::emotes::Set = (0..5).map(|i| (format!("Ok{i}").into(), emote(url(5000 + i)))).collect();
    set.insert("Plain".into(), emote("http://cdn.7tv.app/emote/zzplain/1x.webp".into()));
    set.insert("Blocked".into(), emote(url(6000)));
    let mut flagged = emote(url(6001));
    flagged.cw = 1;
    set.insert("Flagged".into(), flagged);
    app.res.emotes.set(None, Provider::SevenTv, set);
    app.res.blocked.block("Blocked", &url(6000), crate::emotes::block::Scope::Global);
    app.sets_landed();
    let all: Vec<String> = run(&mut app).into_iter().flatten().collect();
    assert!(all.contains(&url(5000)));
    for bad in [url(6000), url(6001), "http://cdn.7tv.app/emote/zzplain/1x.webp".to_string()] {
      assert!(!all.contains(&bad), "{bad}");
    }
  }

  // the same plan again is nothing; a changed one keeps what it still wants, in its own order, within the cap
  #[test]
  fn a_newer_run_keeps_what_it_wants_and_lets_the_rest_go() {
    let (mut app, _rx) = app();
    app.sets_landed();
    let first: Vec<String> = run(&mut app).into_iter().flatten().collect();
    app.sets_landed();
    assert!(run(&mut app).iter().all(Vec::is_empty), "the same set again loads nothing");
    // a new global arrives and leads the twitch list: the tail falls off the cap
    let twitch = [
      ("Kappa".into(), emote("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0".into())),
      ("Aa".into(), emote("https://static-cdn.jtvnw.net/emoticons/v2/1/default/dark/1.0".into())),
    ];
    app.res.emotes.set(None, Provider::Twitch, twitch.into());
    app.sets_landed();
    let second: Vec<String> = run(&mut app).into_iter().flatten().collect();
    assert_eq!(second.len(), 1, "only what is new loads: {second:?}");
    assert!(second[0].contains("/emoticons/v2/1/"));
    assert_eq!(app.tabwarm.held.len(), MAX + ROOM_MAX, "within the cap");
    let gone = app.res.images.id(first.last().unwrap(), EMOTE_PX);
    let kept = app.res.images.id(&first[10], EMOTE_PX);
    assert!(!app.tabwarm.held.contains(&gone), "the tail fell off the cap and is let go");
    assert!(app.tabwarm.held.contains(&kept), "what it still wants stays held");
    // fetched one size up, held under the url it is known by
    let lead = app.res.images.id(&second[0].replace("/2.0", "/1.0"), EMOTE_PX);
    assert_eq!(app.tabwarm.held[0], lead, "in its own order");
  }

  // a hidden window waits
  #[test]
  fn a_hidden_window_loads_nothing_until_it_is_shown() {
    let (mut app, _rx) = app();
    app.sets_landed();
    app.occluded = true;
    app.tabwarm.due = Some(Instant::now());
    app.tabwarm_tick();
    assert!(wanted(&mut app).is_empty());
    assert!(app.tabwarm.due.is_some(), "it looks again later");
    app.occluded = false;
    app.tabwarm.due = Some(Instant::now());
    app.tabwarm_tick();
    assert_eq!(wanted(&mut app).len(), CHUNK);
  }

  // a warmed file that fails (5xx, timeout, offline) is no failure for a row: the chip that needs it asks at once,
  // and draws it when the host answers
  #[test]
  fn a_warmed_file_that_fails_is_no_failure_for_a_row_that_needs_it() {
    let (mut app, _rx) = app();
    app.sets_landed();
    app.tabwarm.due = Some(Instant::now());
    app.tabwarm_tick();
    let first = app.res.images.take_wanted();
    assert_eq!(first.len(), CHUNK);
    for (id, _, h) in &first {
      assert!(!app.res.images.loaded(*id, *h, Err("http 503".into())), "nobody waited: no layout");
    }
    let file = &first[0].1;
    assert!(file.contains("jtvnw.net"), "{file}");
    // the url the emote is known by: the file fetched for it is the next size up
    let kappa = &file.replace("/2.0", "/1.0");
    let id = app.res.images.id(kappa, EMOTE_PX);
    assert!(!app.res.images.failed(id), "no failure on record");
    // a row now: tab on kap draws the chip, which asks again at once
    type_in(&mut app, "kap");
    app.on_key(Key::Named(NamedKey::Tab), None);
    assert!(!drawable(&mut app));
    assert!(wanted(&mut app).contains(&file.to_string()), "asked again, not waiting on a schedule");
    // the host answers
    let id = app.res.images.id(kappa, EMOTE_PX);
    let h = app.res.images.px(EMOTE_PX);
    app.res.images.loaded(id, h, Ok(crate::fake::picture(kappa, h)));
    assert!(drawable(&mut app), "drawn once the host answers");
  }

  // the room's own emote: tab on it after the warm draws the picture, asks for nothing at the press
  #[test]
  fn a_first_tab_on_the_open_rooms_own_emote_draws_the_picture_after_the_warm() {
    let (mut app, _rx) = app();
    app.sets_landed();
    let all: Vec<String> = run(&mut app).into_iter().flatten().collect();
    assert!(all.contains(&url(2003)), "the room's short names are in the run");
    type_in(&mut app, "po0003r");
    app.on_key(Key::Named(NamedKey::Tab), None);
    assert!(app.line.text.starts_with("Po0003Room"), "{}", app.line.text);
    assert!(drawable(&mut app), "the chip draws the picture, not a stand-in");
    assert!(wanted(&mut app).is_empty(), "and the press asked for nothing");
  }

  // the globals keep their share beside a big room, the room is taken in turn with them, capped, each file once
  #[test]
  fn the_room_is_taken_in_turn_with_the_globals_and_capped() {
    let (mut app, _rx) = app();
    app.sets_landed();
    let all: Vec<String> = run(&mut app).into_iter().flatten().collect();
    let room = all.iter().filter(|u| (2000..4500).any(|i| **u == url(i))).count();
    assert_eq!(room, ROOM_MAX, "{room}");
    let pos = |n: usize| all.iter().position(|u| *u == url(n)).unwrap();
    assert!(pos(2000) < 20, "the room's first is in the first slices, not behind 600 globals: {}", pos(2000));
  }

  // switching to a tab warms its room: the plan is looked at again at idle, nothing is read at the switch
  #[test]
  fn switching_tabs_asks_the_warm_to_look_again_at_idle() {
    let (mut app, _rx) = app();
    app.sets_landed();
    run(&mut app);
    assert!(app.tabwarm.due.is_none());
    app.activate(0);
    assert!(app.tabwarm.due.is_some(), "armed");
    assert!(wanted(&mut app).is_empty(), "nothing loads at the switch");
  }
}
