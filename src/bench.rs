// headless render gate: flood a chat view, report frame times + rss, and exit 1 over a budget.
//
// the budgets are what `--bench` measured on a dev machine (release build, 10000 messages, 480x1000 canvas, 5 runs),
// with room for a slower or busier box. a failure means something got slower or fatter: find it, don't raise the number.
//   measured:  idle rss 10.4MB   append avg 0.17ms   worst frame 3.5-11ms (a one-off spike)   full redraw 0.38-0.50ms   rss 20.1MB
//   budget:    idle rss 16MB     append avg 0.5ms     worst frame 40ms                          full redraw 1.5ms         rss 28MB
// idle = after the window's state is built, before one message is drawn
const IDLE_RSS_MB: f64 = 16.0;
const RSS_MB: f64 = 28.0;
const APPEND_AVG_MS: f64 = 0.5;
const WORST_FRAME_MS: f64 = 40.0;
const FULL_AVG_MS: f64 = 1.5;

struct Seen {
  idle_rss: f64,
  rss: f64,
  append_avg: f64,
  worst: f64,
  full_avg: f64,
}

// one line per number over its budget; empty = within budget
fn over_budget(s: &Seen) -> Vec<String> {
  [
    ("idle rss", s.idle_rss, IDLE_RSS_MB, "MB"),
    ("rss", s.rss, RSS_MB, "MB"),
    ("append avg", s.append_avg, APPEND_AVG_MS, "ms"),
    ("worst frame", s.worst, WORST_FRAME_MS, "ms"),
    ("full redraw", s.full_avg, FULL_AVG_MS, "ms"),
  ]
  .iter()
  // a NaN is not within budget
  .filter(|(_, seen, budget, _)| seen.is_nan() || *seen > *budget)
  .map(|(what, seen, budget, unit)| format!("over budget: {what} {seen:.2}{unit} (budget {budget}{unit})"))
  .collect()
}

use std::time::Instant;

use crate::fake::Fake;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::chat_view::{ChatView, Paint};
use crate::ui::res::Res;

// true = within budget
pub fn run(total: usize) -> bool {
  // HSC_BENCH_H: a shorter pane shows fewer rows (and so fewer painted names)
  let h = std::env::var("HSC_BENCH_H").ok().and_then(|v| v.parse().ok()).unwrap_or(1000);
  let w = 480;
  let mut c = Canvas::new(w, h);
  let mut res = Res::new(1.0);
  crate::fake::seed_paints(&mut res.cosmetics);
  res.heats.mute();
  res.flairs.mute();
  res.arts.set_motion(std::env::var("HSC_MOTION").as_deref() != Ok("0"));
  let mut chat = ChatView::new(1000, "bench".into());
  let mut fake = Fake::new(0x5eed);
  let area = Rect::new(0, 0, w, h);
  chat.resize(w);
  let idle_rss = crate::util::rss::kb().0 as f64 / 1024.0;

  let t0 = Instant::now();
  let mut frames = 0u32;
  let mut worst = 0f64;
  let mut ts = 0;
  while chat.len() < 1000 || frames < (total / 3) as u32 {
    for _ in 0..3 {
      ts += 1;
      chat.push(fake.message(ts));
    }
    let f = Instant::now();
    match chat.take_paint(&mut res, h) {
      Paint::Nothing => {}
      Paint::Full => chat.draw(&mut c, &mut res, area, area),
      Paint::Append { shift } => {
        c.scroll_up(area, shift);
        chat.draw(&mut c, &mut res, area, Rect::new(0, h - shift, w, shift));
      }
    }
    let dt = f.elapsed().as_secs_f64() * 1e3;
    worst = worst.max(dt);
    frames += 1;
  }
  dump(&c);
  let append_avg = t0.elapsed().as_secs_f64() * 1e3 / frames as f64;

  let f = Instant::now();
  for _ in 0..100 {
    chat.draw(&mut c, &mut res, area, area);
  }
  let full_avg = f.elapsed().as_secs_f64() * 1e3 / 100.0;

  // painted names: what one animation tick costs, and the cpu that is at the 30fps cap
  if crate::fake::painted_count() > 0 {
    chat.draw(&mut c, &mut res, area, area);
    let names = chat.animated_names();
    let f = Instant::now();
    for _ in 0..300 {
      chat.animate(&mut c, &mut res, area);
    }
    let tick = f.elapsed().as_secs_f64() * 1e3 / 300.0;
    println!("animated names on screen {names}  tick {tick:.3}ms  => ~{:.2}% cpu at 30fps", tick * 30.0 / 10.0);
  }

  let (rss, hwm, anon, file) = crate::util::rss::kb();
  println!(
    "frames {frames} rows {}  append avg {append_avg:.3}ms worst {worst:.3}ms  full {full_avg:.3}ms",
    chat.len()
  );
  let mb = |k: u64| k as f64 / 1024.0;
  println!(
    "rss {:.1}MB (anon {:.1} file {:.1})  peak {:.1}MB  idle rss {idle_rss:.1}MB",
    mb(rss),
    mb(anon),
    mb(file),
    mb(hwm)
  );
  let over = over_budget(&Seen { idle_rss, rss: mb(rss), append_avg, worst, full_avg });
  over.iter().for_each(|l| eprintln!("{l}"));
  over.is_empty()
}

// HSC_DUMP=path.ppm writes the last frame for eyeballing
pub fn dump(c: &Canvas) {
  let Ok(path) = std::env::var("HSC_DUMP") else { return };
  let mut out = format!("P6 {} {} 255\n", c.w, c.h).into_bytes();
  for p in &c.px {
    out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
  }
  if let Err(e) = std::fs::write(&path, out) {
    eprintln!("dump: {e}");
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn ok() -> Seen {
    Seen { idle_rss: 13.0, rss: 20.0, append_avg: 0.2, worst: 5.0, full_avg: 0.4 }
  }

  #[test]
  fn numbers_within_budget_pass() {
    assert!(over_budget(&ok()).is_empty());
  }

  #[test]
  fn each_number_over_its_budget_is_named() {
    let bad = |f: fn(&mut Seen), what: &str| {
      let mut s = ok();
      f(&mut s);
      let v = over_budget(&s);
      assert!(v.len() == 1 && v[0].contains(what), "{what}: {v:?}");
    };
    bad(|s| s.idle_rss = 99.0, "idle rss");
    bad(|s| s.rss = 99.0, "rss 99");
    bad(|s| s.append_avg = 9.0, "append avg");
    bad(|s| s.worst = 999.0, "worst frame");
    bad(|s| s.full_avg = 9.0, "full redraw");
  }

  #[test]
  fn a_number_that_is_not_a_number_fails() {
    let mut s = ok();
    s.append_avg = f64::NAN;
    assert_eq!(over_budget(&s).len(), 1);
  }
}
