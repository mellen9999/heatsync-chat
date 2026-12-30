// what an animated 7tv picture paint costs the viewer's hands and an idle window. run by hand on the release build with
// every visible chatter wearing it (HSC_PAINTS=12 puts a chatter on each row; the paint below replaces theirs):
//   HSC_PAINTS=12 cargo test --release paintperf -- --ignored --nocapture --exact <name>
// the same file runs on a tree without the animation (a picture paint holds its first frame there), so a binary of each
// can be run side by side. a report, not a gate: the numbers belong to the machine
use super::*;
use crate::cosmetics::{Cosmetic, id::PaintId, paint::Paint as P};
use crate::images::decode::{Decoded, Frame};
use std::sync::Arc;

const PAINTED: u64 = 12;

fn paint() -> Arc<P> {
  let row: serde_json::Value =
    serde_json::from_str(include_str!("../../../tests/fixtures/stv_paint_animated_url.json")).unwrap();
  Arc::new(P::parse(&row).unwrap())
}

// the shine's `1x.webp`: 24 frames of 20ms; its still is its first frame
fn decoded(url: &str, h: u32) -> Decoded {
  let (w, h) = (h * 2, h);
  let frame = |i: u32| {
    let px = [(i * 10) as u8, 255 - (i * 10) as u8, 128, 255];
    Frame { rgba: px.repeat((w * h) as usize).into(), delay_ms: 20 }
  };
  let n = if url.ends_with("_static.webp") { 1 } else { 24 };
  Decoded { w, h, frames: (0..n).map(frame).collect() }
}

fn pump(app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  while let Ok(c) = rx.try_recv() {
    if let Cmd::Image(id, url, h) = c {
      app.on_net(crate::net::NetEvent::Image(id, h, Ok(decoded(&url, h))));
    }
  }
}

// a window whose chatters all wear the picture paint, the pictures landed, the first frames drawn
fn dressed() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  assert_eq!(crate::fake::painted_count(), PAINTED, "run with HSC_PAINTS={PAINTED}");
  let (mut app, mut rx) = boot();
  for u in 1..=PAINTED {
    app.res.cosmetics.seed(PaintId::Twitch(u), Cosmetic { paint: Some(paint()), ..Default::default() });
  }
  app.res.arts.set_motion(true);
  for t in &mut app.tabs {
    for u in 1..=PAINTED {
      t.view.touch_sender(&u.to_string());
    }
  }
  for _ in 0..4 {
    app.redraw();
    pump(&mut app, &mut rx);
  }
  (app, rx)
}

// one input and the frame it causes: ms. the picture has moved on a frame by the time of each (the clock jumps 20ms), and
// a tick runs when the loop's own timer says (the natural case: a key rarely lands on one). HSC_FORCE_TICK=1 makes every
// input land on a tick, the most one can add
fn step(app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>, f: impl FnOnce(&mut App)) -> f64 {
  app.res.images.fast_forward(20);
  if std::env::var_os("HSC_FORCE_TICK").is_some() {
    app.next_anim = Some(Instant::now());
  }
  let t0 = Instant::now();
  f(app);
  app.redraw();
  let ms = t0.elapsed().as_secs_f64() * 1e3;
  pump(app, rx);
  ms
}

fn med(v: &mut [f64]) -> f64 {
  v.sort_by(|a, b| a.partial_cmp(b).unwrap());
  v[v.len() / 2]
}

fn report(name: &str, mut v: Vec<f64>) {
  let p95 = {
    let mut s = v.clone();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[(s.len() * 95 / 100).min(s.len() - 1)]
  };
  let mean = v.iter().sum::<f64>() / v.len() as f64;
  println!("PERF {name} n {} median {:.3} mean {mean:.3} p95 {p95:.3}", v.len(), med(&mut v));
}

#[test]
#[ignore]
fn paintperf_actions() {
  // send: the line's own frame, then its echo
  let mut send = Vec::new();
  for _ in 0..10 {
    let (mut app, mut rx) = dressed();
    type_str(&mut app, "hello chat this is a test message");
    app.redraw();
    while rx.try_recv().is_ok() {}
    let a = step(&mut app, &mut rx, |a| key(a, Key::Named(NamedKey::Enter), None));
    let mut own = Fake::new(3).message(5000);
    own.body = "hello chat this is a test message".into();
    let b = step(&mut app, &mut rx, |a| a.on_chat("fo_one", Chat::Msg(own)));
    send.push(a + b);
  }
  report("send a line", send);
  let mut tab = Vec::new();
  for _ in 0..8 {
    let (mut app, mut rx) = dressed();
    type_str(&mut app, "hello Po");
    app.redraw();
    for _ in 0..12 {
      tab.push(step(&mut app, &mut rx, |a| key(a, Key::Named(NamedKey::Tab), None)));
    }
  }
  report("tab-complete an emote", tab);
  let mut scroll = Vec::new();
  for _ in 0..6 {
    let (mut app, mut rx) = dressed();
    for _ in 0..30 {
      scroll.push(step(&mut app, &mut rx, |a| a.scroll(60)));
    }
  }
  report("scroll a long chat", scroll);
}

// cpu seconds this process has used, user and system: utime + stime of /proc/self/stat, in clock ticks (100 a second)
fn cpu_secs() -> f64 {
  let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
  // the fields after the name's closing paren: state is field 3, utime 14, stime 15
  let rest: Vec<&str> = stat.rsplit(')').next().unwrap_or("").split_whitespace().collect();
  let tick = |i: usize| rest.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
  (tick(11) + tick(12)) / 100.0
}

// the window as the loop runs it: a frame when something asked for one (the animation's own time), otherwise asleep.
// the pictures advance on the real clock
#[test]
#[ignore]
fn paintperf_idle() {
  let (mut app, mut rx) = dressed();
  let secs: u64 = std::env::var("HSC_IDLE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
  let (c0, t0) = (cpu_secs(), Instant::now());
  let mut frames = 0u32;
  while t0.elapsed() < std::time::Duration::from_secs(secs) {
    let now = Instant::now();
    match app.next_anim {
      Some(t) if t <= now => {
        app.redraw();
        pump(&mut app, &mut rx);
        frames += 1;
      }
      Some(t) => std::thread::sleep(t - now),
      None => std::thread::sleep(std::time::Duration::from_millis(200)),
    }
  }
  let wall = t0.elapsed().as_secs_f64();
  let cpu = cpu_secs() - c0;
  println!("PERF idle {secs}s: {frames} frames  cpu {cpu:.3}s  = {:.2}% of one core", cpu / wall * 100.0);
}
