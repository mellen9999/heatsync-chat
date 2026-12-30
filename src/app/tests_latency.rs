// what the viewer's own hands cost, from the input to the frame that shows the result.
//
// two halves, because a clock and a count fail differently:
//  - the tests below count the WORK an action causes (frames until the screen settles, pixels handed to the
//    compositor, rows laid out, rows drawn per drag frame). a count means the same thing on a busy ci box and on a
//    laptop, so these are the per-push gate. a budget here is measured + headroom; if one trips, something now
//    does more work for the same action. find it, don't raise the number
//  - `latency_table` is the stopwatch: median and p95 of every action in ms, printed, with a coarse ceiling per
//    action (a drift or a hang, not a grade). ignored by default, run on the release build:
//      cargo test --release latency_table -- --ignored --nocapture
//    a single sample on a shared box is a reading of the box, so each action runs many times and the ceiling is on
//    the fastest run (load only ever adds time)
//
// headless like `--bench`: no window, a net that goes nowhere, the test thread's own scratch config. the frame is
// `redraw()` into the canvas; the compositor's copy is the dirty rect `present` was handed.
use super::pop::Subject;
use super::*;
use crate::emotes::{Emote, Provider};
use crate::fake::Fake;
use crate::model::message::Message;
use crate::net::Cmd;
use crate::net::irc::Chat;
use std::time::Instant;
use winit::keyboard::{Key, NamedKey};

const W: i32 = 720;
const H: i32 = 480;
const ROWS: usize = 1000;
const FRAME_CAP: u32 = 8;

// what one action cost
#[derive(Clone, Copy, Debug, Default)]
struct Cost {
  // redraws until a redraw had nothing left to present
  frames: u32,
  // pixels handed to present across them
  px: i64,
  // rows laid out across them
  laid: u32,
  // milliseconds from the input to the last frame that drew something (the trailing empty check is not counted)
  ms: f64,
  // the screen was still changing when the frames ran out
  unsettled: bool,
}

impl Cost {
  fn add(&mut self, o: Cost) {
    self.frames += o.frames;
    self.px += o.px;
    self.laid += o.laid;
    self.ms += o.ms;
    self.unsettled |= o.unsettled;
  }
}

fn area(r: Option<Rect>) -> i64 {
  r.map_or(0, |r| r.w as i64 * r.h as i64)
}

// a fingerprint of what is on the screen: a frame that leaves it as it was showed the viewer nothing new
fn look(app: &App) -> u64 {
  use std::hash::{DefaultHasher, Hash, Hasher};
  let mut h = DefaultHasher::new();
  app.canvas.px.hash(&mut h);
  h.finish()
}

// redraw until the screen stops changing: the cost of getting the whole answer onto it. a menu over the chat repaints
// the chat under it on every frame by design, so "nothing presented" is no test of done: the pixels are
fn settle(app: &mut App) -> Cost {
  settle_from(app, Instant::now())
}

fn settle_from(app: &mut App, t0: Instant) -> Cost {
  let mut c = Cost { unsettled: true, ..Cost::default() };
  let l0 = crate::ui::chat_view::layouts();
  let mut seen = look(app);
  for _ in 0..FRAME_CAP {
    app.redraw();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let now = look(app);
    if now == seen {
      c.unsettled = false;
      break;
    }
    seen = now;
    c.frames += 1;
    c.px += area(app.damage.last);
    c.ms = ms;
  }
  c.laid = crate::ui::chat_view::layouts() - l0;
  c
}

// run the input, then settle the screen. the input's own work counts too (a row laid by a handler)
fn act(app: &mut App, f: impl FnOnce(&mut App)) -> Cost {
  let l0 = crate::ui::chat_view::layouts();
  let t0 = Instant::now();
  f(app);
  let mut c = settle_from(app, t0);
  c.laid = crate::ui::chat_view::layouts() - l0;
  c
}

fn emote(i: usize) -> Emote {
  Emote {
    url: format!("https://cdn.7tv.app/emote/{i:08}/1x.webp").into(),
    w: 28,
    h: 28,
    zero_width: false,
    season: None,
    cw: 0,
  }
}

// the size of the real catalogue a viewer has: ~900 global + ~990 in the room
fn catalogue(app: &mut App, chan: &str) {
  let global = (0..917).map(|i| (format!("Gl{i:03}Kappa").into(), emote(i))).collect();
  app.res.emotes.set(None, Provider::SevenTv, global);
  let room = (0..990).map(|i| (format!("Po{i:03}Room").into(), emote(1000 + i))).collect();
  app.res.emotes.set(Some(chan), Provider::SevenTv, room);
}

fn fill(app: &mut App, tab: usize, n: usize, seed: u64) {
  let mut fake = Fake::new(seed);
  for i in 0..n {
    let m: Message = fake.message(i as i64 + 1);
    app.tabs[tab].view.push(m);
  }
}

// a window with a full pane on two channels, the emote catalogue loaded, the first frame drawn
fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.set.vi = false;
  app.resized(W, H);
  catalogue(&mut app, "fo_one");
  let f = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let x = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
  fill(&mut app, f, ROWS, 7);
  fill(&mut app, x, ROWS, 9);
  app.select(f);
  settle(&mut app);
  while rx.try_recv().is_ok() {}
  (app, rx)
}

fn key(app: &mut App, k: Key<&'static str>, t: Option<&'static str>) {
  app.on_key(k, t);
}

fn type_str(app: &mut App, s: &'static str) {
  for (i, ch) in s.char_indices() {
    let c = &s[i..i + ch.len_utf8()];
    app.on_key(Key::Character(c), Some(c));
  }
}

const SIZE: i64 = W as i64 * H as i64;

// every action's name, in the order the table prints them
const ACTIONS: &[&str] = &[
  "send a line",
  "tab-complete an emote",
  "open the emote picker",
  "search the picker",
  "open a tab",
  "switch tab",
  "close a tab",
  "switch channel",
  "scroll a long chat",
  "open whispers",
  "open the inbox",
  "open a user card",
  "open the row menu",
  "resize the window",
  "drag-pick text",
];

// one run of an action from a fresh window (the setup is not timed or counted): one entry per input and the frame
// it caused. an action with one answer (a send and its echo) is one entry; a drag or a scroll is one per step
fn run(name: &str) -> Vec<Cost> {
  let (mut app, mut rx) = boot();
  let me = Subject {
    platform: Platform::Twitch,
    chan: "fo_one".into(),
    login: "ann".into(),
    nick: "ann".into(),
    user_id: "1".into(),
    msg_id: "".into(),
    color: 0,
    own: false,
    paint: None,
  };
  let x = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
  let mut out = Vec::new();
  match name {
    "send a line" => {
      type_str(&mut app, "hello chat this is a test message");
      settle(&mut app);
      while rx.try_recv().is_ok() {}
      let t0 = Instant::now();
      key(&mut app, Key::Named(NamedKey::Enter), None);
      let mut c = settle_from(&mut app, t0);
      // the echo comes back from the room: the line is drawn when it lands
      let mut own = Fake::new(3).message(5000);
      own.body = "hello chat this is a test message".into();
      app.on_chat("fo_one", Chat::Msg(own));
      let e = settle_from(&mut app, t0);
      c.add(e);
      c.ms = e.ms;
      out.push(c);
    }
    "tab-complete an emote" => {
      type_str(&mut app, "hello Po");
      settle(&mut app);
      for _ in 0..12 {
        out.push(act(&mut app, |a| key(a, Key::Named(NamedKey::Tab), None)));
      }
    }
    "open the emote picker" => out.push(act(&mut app, |a| a.toggle_picker())),
    "search the picker" => {
      app.toggle_picker();
      settle(&mut app);
      for ch in ["p", "o", "0", "1"] {
        out.push(act(&mut app, |a| a.picker_key(Key::Character(ch), Some(ch))));
      }
    }
    "open a tab" => {
      let spec = crate::model::chan::Spec::from_line("kick:newroom").unwrap();
      out.push(act(&mut app, |a| a.add_tab(&spec)));
    }
    // the first look at a channel that took a thousand lines while it was behind
    "switch tab" => out.push(act(&mut app, |a| a.select(x))),
    "close a tab" => {
      app.select(x);
      settle(&mut app);
      out.push(act(&mut app, |a| a.close_tab()));
    }
    "switch channel" => {
      // there and back once, so both channels have been looked at: what a hand does all day
      let f = app.active;
      app.select(x);
      settle(&mut app);
      app.select(f);
      settle(&mut app);
      out.push(act(&mut app, |a| a.select(x)));
      out.push(act(&mut app, |a| a.select(f)));
    }
    "scroll a long chat" => {
      for _ in 0..30 {
        out.push(act(&mut app, |a| a.scroll(60)));
      }
    }
    "open whispers" => out.push(act(&mut app, |a| a.set_shown(Kind::Whispers, true))),
    "open the inbox" => out.push(act(&mut app, |a| a.set_shown(Kind::Mentions, true))),
    "open a user card" => out.push(act(&mut app, |a| a.open_card(me))),
    "open the row menu" => {
      let chat = app.chat_area();
      app.pointer = (chat.x + 40, chat.y + chat.h - 30);
      out.push(act(&mut app, |a| a.right_click()));
    }
    // the window's edge dragged: every step is a new size, each one a whole repaint
    "resize the window" => {
      for i in 1..=30 {
        let (w, h) = (W - i * 4, H);
        out.push(act(&mut app, |a| a.resized(w, h)));
      }
    }
    // a pick dragged down the chat: one frame per pointer step
    "drag-pick text" => {
      let chat = app.chat_area();
      app.pointer = (chat.x + 30, chat.y + 40);
      app.press();
      for i in 0..30 {
        out.push(act(&mut app, |a| a.pointer_to(chat.x + 30 + i * 8, chat.y + 40 + i * 8)));
      }
    }
    _ => panic!("no such action: {name}"),
  }
  out
}

// the worst single step of an action: the frame a hand feels is the worst one, not the average
fn worst(steps: &[Cost]) -> Cost {
  let mut w = Cost::default();
  for c in steps {
    w.frames = w.frames.max(c.frames);
    w.px = w.px.max(c.px);
    w.laid = w.laid.max(c.laid);
    w.unsettled |= c.unsettled;
  }
  w
}

// per action, for its worst step: frames to settle, percent of the window repainted, rows laid out. measured on the
// headless window above (720x480, two full channels) plus headroom for a font that wraps one more line. a number past
// it is more work for the same hands, never a slower box: find it, don't raise it
// (a drag or a scroll step may lay out the rows a pane shows, and a smaller font shows more: 40-60 is a pane, a
// thousand is the whole ring)
const BUDGETS: &[(&str, u32, i64, u32)] = &[
  ("send a line", 2, 190, 5),
  ("tab-complete an emote", 1, 100, 4),
  ("open the emote picker", 1, 100, 4),
  ("search the picker", 1, 100, 4),
  ("open a tab", 1, 100, 4),
  // the first look at a channel that took a thousand lines while it was behind: the whole ring is laid out in one
  // frame (~32ms). the number is the ring, so it can not get worse; making it lazy would take it to a pane
  ("switch tab", 1, 100, 1000),
  ("close a tab", 1, 100, 4),
  ("switch channel", 1, 100, 4),
  ("scroll a long chat", 1, 100, 40),
  ("open whispers", 1, 100, 4),
  ("open the inbox", 1, 100, 4),
  ("open a user card", 1, 100, 4),
  ("open the row menu", 1, 100, 4),
  ("resize the window", 1, 100, 60),
  ("drag-pick text", 1, 100, 40),
];

#[test]
fn every_action_settles_and_stays_inside_its_work_budget() {
  let mut over = Vec::new();
  for name in ACTIONS {
    let steps = run(name);
    let w = worst(&steps);
    let pct = w.px * 100 / SIZE;
    println!(
      "{name:<24} steps {:>2}  worst step: frames {:>2}  repaint {:>3}%  laid {:>4}",
      steps.len(),
      w.frames,
      pct,
      w.laid
    );
    // an action that never draws anything proved nothing, and one that never stops asking for frames never answers
    assert!(steps.iter().any(|c| c.frames > 0), "{name} drew no frame at all");
    assert!(!w.unsettled, "{name} did not settle");
    let Some(&(_, frames, repaint, laid)) = BUDGETS.iter().find(|b| b.0 == *name) else {
      panic!("{name} has no work budget: measure it and add its row");
    };
    if w.frames > frames || pct > repaint || w.laid > laid {
      over
        .push(format!("{name}: {} frames / {pct}% / {} laid, budget {frames} / {repaint}% / {laid}", w.frames, w.laid));
    }
  }
  assert!(over.is_empty(), "more work than its budget:\n{}", over.join("\n"));
}

fn pct(v: &[f64], q: f64) -> f64 {
  let mut s = v.to_vec();
  s.sort_by(|a, b| a.partial_cmp(b).unwrap());
  s[((s.len() as f64 * q) as usize).min(s.len() - 1)]
}

// the fastest run of each action on the release build, in ms (2026-12-24, idle box). the ceiling a run is
// held to is 4x this plus 10ms: a drift, never a grade. the fastest of many runs is the only number that belongs to
// the code, because load and a neighbour only ever add time
const FASTEST_MS: &[(&str, f64)] = &[
  ("send a line", 2.0),
  ("tab-complete an emote", 2.4),
  ("open the emote picker", 4.5),
  ("search the picker", 7.9),
  ("open a tab", 0.55),
  ("switch tab", 31.4),
  ("close a tab", 0.78),
  ("switch channel", 0.61),
  ("scroll a long chat", 0.58),
  ("open whispers", 0.55),
  ("open the inbox", 0.59),
  ("open a user card", 0.74),
  ("open the row menu", 1.11),
  ("resize the window", 1.8),
  ("drag-pick text", 0.96),
];

#[test]
#[ignore]
fn latency_table() {
  const RUNS: usize = 12;
  let mut over = Vec::new();
  for name in ACTIONS {
    // every run of every step; and each step's own fastest run: the number held to the ceiling is the slowest step's
    // best, so a cheap step beside a dear one can not hide it
    let (mut ms, mut best_of_step) = (Vec::new(), Vec::new());
    let mut w = Cost::default();
    for _ in 0..RUNS {
      let steps = run(name);
      w = worst(&steps);
      for (i, c) in steps.iter().enumerate().filter(|(_, c)| c.frames > 0) {
        ms.push(c.ms);
        if best_of_step.len() <= i {
          best_of_step.resize(i + 1, f64::MAX);
        }
        best_of_step[i] = best_of_step[i].min(c.ms);
      }
    }
    let best = best_of_step.iter().copied().filter(|b| *b < f64::MAX).fold(0.0, f64::max);
    println!(
      "{name:<24} n {:>3}  min {:>7.2}  median {:>7.2}  p95 {:>7.2}  max {:>7.2} ms   worst step: frames {} repaint {}% laid {}",
      ms.len(),
      best,
      pct(&ms, 0.5),
      pct(&ms, 0.95),
      pct(&ms, 1.0),
      w.frames,
      w.px * 100 / SIZE,
      w.laid
    );
    if let Some(&(_, base)) = FASTEST_MS.iter().find(|b| b.0 == *name)
      && best > base * 4.0 + 10.0
    {
      over.push(format!("{name}: fastest {best:.2}ms, recorded {base}ms"));
    }
  }
  assert!(over.is_empty(), "slower than its recorded fastest run, past the margin:\n{}", over.join("\n"));
}

mod paintperf;

// key to picture, with a slow net: a word typed at a key every 90ms, tab pressed 90ms after the last key, and the
// time from that tab to the chip's picture being drawable. the net here answers on a clock instead of at once: the
// catalog is 90ms late and every picture fetch 150ms late, a word asked while it is out joins that ask (as
// net/catalog.rs does), and the real key, frame and event paths run in real time. run on the release build:
//   cargo test --release tab_to_picture -- --ignored --nocapture
mod slow {
  use super::*;
  use crate::model::catalog::{Hit, Page, Source};
  use crate::net::NetEvent;
  use std::collections::HashMap;
  use std::time::Duration;

  const KEY_EVERY: Duration = Duration::from_millis(90);
  const CATALOG_LATE: Duration = Duration::from_millis(90);
  const PICTURE_LATE: Duration = Duration::from_millis(150);

  enum Due {
    Image(u32, Box<str>, u32),
    Catalog(Box<str>, u32),
    Warm(Box<str>),
  }

  // the net that goes nowhere, made late: what the app sent is held until its time, then answered
  struct Slow {
    late: Vec<(Instant, Due)>,
    // when each word's catalog answer is ready (a word out is joined, never asked twice)
    ready: HashMap<String, Instant>,
    // the one emote only the catalogs have (None: they have nothing)
    only: Option<&'static str>,
    // its picture is past the first five results of every shorter word (a short word matches a crowd): only the
    // whole word finds it in front
    buried: bool,
    rx: tokio::sync::mpsc::UnboundedReceiver<Cmd>,
  }

  impl Slow {
    fn take(&mut self) {
      while let Ok(c) = self.rx.try_recv() {
        let now = Instant::now();
        match c {
          Cmd::Image(id, url, h) => self.late.push((now + PICTURE_LATE, Due::Image(id, url, h))),
          Cmd::CatalogWarm(q) => {
            let at = *self.ready.entry(q.to_string()).or_insert(now + CATALOG_LATE);
            self.late.push((at, Due::Warm(q)));
          }
          Cmd::Catalog { q, epoch, page: 1, .. } => {
            let at = *self.ready.entry(q.to_string()).or_insert(now + CATALOG_LATE);
            self.late.push((at, Due::Catalog(q, epoch)));
          }
          _ => {}
        }
      }
    }

    fn page(&self, q: &str) -> Option<Page> {
      let name = self.only?;
      let hit = Hit {
        name: name.into(),
        url: "https://cdn.7tv.app/emote/zzonly0001/1x.webp".into(),
        source: Source::SevenTv,
        zero_width: false,
      };
      let (full, q) = (name.to_lowercase(), q.to_lowercase());
      let mut hits = Vec::new();
      if !full.contains(&q) {
        return Some(Page { hits, more: false });
      }
      if self.buried && q != full {
        hits.extend((0..6).map(|i| Hit {
          name: format!("{q}decoy{i}").into(),
          url: format!("https://cdn.7tv.app/emote/zzdecoy{i}/1x.webp").into(),
          ..hit.clone()
        }));
      }
      hits.push(hit);
      Some(Page { hits, more: false })
    }

    fn deliver(&mut self, app: &mut App) {
      let now = Instant::now();
      let mut i = 0;
      while i < self.late.len() {
        if self.late[i].0 > now {
          i += 1;
          continue;
        }
        let ev = match self.late.swap_remove(i).1 {
          Due::Image(id, url, h) => NetEvent::Image(id, h, Ok(crate::fake::picture(&url, h))),
          Due::Catalog(q, epoch) => NetEvent::Catalog { epoch, stv: self.page(&q), ffz: None, bttv: None },
          Due::Warm(q) => {
            NetEvent::Warmed(crate::net::catalog::Warmed { stv: self.page(&q), q, ffz: None, bttv: None })
          }
        };
        app.on_net(ev);
      }
    }

    // frames and answers, in real time, until `until`
    fn run_until(&mut self, app: &mut App, until: Instant) {
      while Instant::now() < until {
        self.step(app);
        std::thread::sleep(Duration::from_millis(1));
      }
    }

    fn step(&mut self, app: &mut App) {
      // the loop's own turn: the typing rest, when it is over
      if app.warm.due.is_some_and(|t| t <= Instant::now()) {
        app.warm_tick();
      }
      self.take();
      self.deliver(app);
      app.redraw();
      self.take();
    }
  }

  // the chip's picture can be drawn: its frame is decoded and in hand
  fn drawable(app: &mut App) -> bool {
    let id = app.input_chips().first().and_then(|c| c.layers.first().copied());
    id.is_some_and(|id| app.res.images.frame(id).is_some())
  }

  // ms from the tab key to the picture of `word`, typed a key at a time and tabbed 90ms after the last. `room`: the
  // room has an emote of that name (never drawn in chat); else only the catalogs have it
  pub fn tab_to_picture(word: &'static str, room: bool, buried: bool, pause: Duration) -> f64 {
    let (mut app, rx) = boot();
    if room {
      let mut set: crate::emotes::Set = (0..990).map(|i| (format!("Po{i:03}Room").into(), emote(1000 + i))).collect();
      set.insert(word.into(), emote(99_999));
      app.res.emotes.set(Some("fo_one"), Provider::SevenTv, set);
    }
    let mut net = Slow { late: Vec::new(), ready: HashMap::new(), only: (!room).then_some(word), buried, rx };
    let start = Instant::now();
    let mut last = start;
    for (i, ch) in word.char_indices() {
      last = start + KEY_EVERY * i as u32;
      net.run_until(&mut app, last);
      let c = &word[i..i + ch.len_utf8()];
      app.on_key(Key::Character(c), Some(c));
    }
    net.run_until(&mut app, last + pause);
    let t0 = Instant::now();
    app.on_key(Key::Named(NamedKey::Tab), None);
    while !drawable(&mut app) {
      assert!(t0.elapsed() < Duration::from_secs(3), "{word}: the picture never became drawable");
      net.step(&mut app);
      std::thread::sleep(Duration::from_millis(1));
    }
    t0.elapsed().as_secs_f64() * 1e3
  }
}

#[test]
#[ignore]
fn tab_to_picture_table() {
  use std::time::Duration;
  const RUNS: usize = 5;
  let (quick, rested) = (Duration::from_millis(90), Duration::from_millis(400));
  // (what is typed, the room has it, only whole-word answers put it in front, the pause before tab, ceiling in ms)
  // the catalog is asked once typing rests (250ms): a tab 90ms after the last key finds nothing asked yet
  let cases = [
    ("room emote, never drawn", "Zzquux", true, false, quick, 30.0),
    ("catalog-only, tab at 90ms", "Zzonlyx", false, true, quick, 300.0),
    ("catalog-only, tab at 400ms", "Zzearly", false, true, rested, 200.0),
  ];
  for (label, word, room, buried, pause, cap) in cases {
    let mut ms: Vec<f64> = (0..RUNS).map(|_| slow::tab_to_picture(word, room, buried, pause)).collect();
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
      "tab to picture, {label:<28} min {:>6.1}  median {:>6.1}  max {:>6.1} ms",
      ms[0],
      ms[RUNS / 2],
      ms[RUNS - 1]
    );
    assert!(ms[0] <= cap, "{label}: the best of {RUNS} runs was {:.1}ms, past {cap}ms", ms[0]);
  }
}
