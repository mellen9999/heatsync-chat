// the long-run soak: a busy fake chat for most of an hour, memory + cpu + frame time every minute, and what a typed
// key and a Tab cost every five. ignored by default (HS_SOAK_MINUTES, 45 unless told).
//
//   bun scripts/soak-frames.ts /tmp/soak.jsonl 160000 1            (the heatsync-extension repo)
//   bun scripts/soak-frames.ts --emotes > /tmp/soak-emotes.json
//   cargo test --release --no-run
//   HS_SOAK_FRAMES=/tmp/soak.jsonl HS_SOAK_EMOTES=/tmp/soak-emotes.json HS_SOAK_OUT=/tmp/soak-out \
//     unshare -rn <the test binary> soak_run --ignored --nocapture
//
// unshare -rn = a net namespace with no route out: nothing leaves the box, no real chat is touched.
//
// the app headless as `tests_latency` runs it, fed the way the net would: twitch lines as raw irc through the
// irc reader (heatsync's copy of the line through the socket's reader, for its emote refs), kick and youtube
// frames through the socket's reader, six tabs (one merged). what the app asks the net for is answered here: a
// picture is made at the size asked (animated ones have 24 frames), a paint lookup answers "none". the frame is
// `redraw()` when something changed, as the window's loop does. what it cannot say: how a compositor takes it.
use super::*;
use crate::emotes::{Emote, Provider};
use crate::images::decode::{Decoded, Frame};
use crate::net::irc;
use crate::net::{Cmd, NetEvent, Out};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};

const W: i32 = 640;
const H: i32 = 900;
const LINES_PER_SEC: f64 = 50.0;
const SAMPLE: Duration = Duration::from_secs(60);
const KEYS_EVERY: Duration = Duration::from_secs(300);
const KEY_GAP: Duration = Duration::from_millis(90);
const ROOMS: &[(&str, &str)] = &[
  ("twitch", "soaktwa"),
  ("twitch", "soaktwb"),
  ("twitch", "soakmix"),
  ("kick", "soakkka"),
  ("kick", "soakkkb"),
  ("kick", "soakmix"),
];

fn env(name: &str) -> Option<String> {
  std::env::var(name).ok().filter(|v| !v.is_empty())
}

// resident, anonymous, file-backed kilobytes and the thread count, from /proc
fn mem() -> (u64, u64, u64, u64) {
  let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
  let kb = |k: &str| {
    s.lines()
      .find(|l| l.starts_with(k))
      .and_then(|l| l.split_whitespace().nth(1))
      .and_then(|v| v.parse().ok())
      .unwrap_or(0)
  };
  (kb("VmRSS:"), kb("RssAnon:"), kb("RssFile:"), kb("Threads:"))
}

// cpu seconds this process has used (user + system, every thread)
fn cpu_secs() -> f64 {
  let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
  let after = s.rsplit(") ").next().unwrap_or("");
  let f: Vec<&str> = after.split_whitespace().collect();
  let t = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
  (t(11) + t(12)) / 100.0
}

fn pct(v: &[f64], q: f64) -> f64 {
  if v.is_empty() {
    return 0.0;
  }
  let mut s = v.to_vec();
  s.sort_by(|a, b| a.partial_cmp(b).unwrap());
  s[((s.len() as f64 * q) as usize).min(s.len() - 1)]
}

// a picture at the height asked: animated ones (a "-a" in the address, or a heatsync name that is every fourth) have
// 24 frames, a wide one (a "-w") is 2.3x as wide, the rest are one square frame
fn picture(url: &str, h: u32) -> Decoded {
  let h = h.clamp(1, 256);
  let animated = url.contains("-a/")
    || url.rsplit('/').next().is_some_and(|n| n.starts_with("Hs") && n[2..5].parse::<u32>().is_ok_and(|n| n % 4 == 1));
  let w = if url.contains("-w/") { h * 23 / 10 } else { h };
  let n = if animated { 24 } else { 1 };
  let frames = (0..n)
    .map(|i| Frame {
      rgba: [(i * 9) as u8, 120, 200, 255].repeat((w * h) as usize).into(),
      delay_ms: if n > 1 { 40 } else { 0 },
    })
    .collect();
  Decoded { w, h, frames }
}

struct Soak {
  app: App,
  rx: tokio::sync::mpsc::UnboundedReceiver<Cmd>,
  wire: crate::net::hs_ws::Wire,
  draws: Vec<f64>,
  last_draw: Instant,
  dirty: bool,
  images: u64,
}

impl Soak {
  fn new() -> Soak {
    let (net, rx) = Net::tap();
    let yta = "UCsoakyta00000000000000a";
    let ytm = "UCsoakmix000000000000000";
    let tabs = vec![
      "soaktwa".to_string(),
      "soaktwb".into(),
      "kick:soakkka".into(),
      format!("yt:{yta}"),
      format!("soakmix kick:soakmix yt:{ytm}"),
      "kick:soakkkb".into(),
    ];
    let mut app = App::new(net, tabs.into_iter().map(Into::into).collect(), false);
    app.set = Settings::default();
    app.set.vi = false;
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(W, H);
    catalogue(&mut app);
    // the forty painted chatters, known up front as the render gate has them
    for u in 0..40u64 {
      if let Some(p) = crate::cosmetics::paint::Paint::from_hs(&crate::fake::paint_spec(u)) {
        app.res.cosmetics.seed(
          crate::cosmetics::id::PaintId::Twitch(u + 1),
          crate::cosmetics::Cosmetic { paint: Some(std::sync::Arc::new(p)), badge: None, ..Default::default() },
        );
      }
    }
    app.select(app.tabs.iter().position(|t| &*t.name == "soakmix").unwrap_or(0));
    app.redraw();
    Soak {
      app,
      rx,
      wire: crate::net::hs_ws::Wire::new(ROOMS),
      draws: Vec::new(),
      last_draw: Instant::now(),
      dirty: true,
      images: 0,
    }
  }

  // one line, as it comes in: twitch's own irc line, then heatsync's copy of every line through the socket's reader
  fn line(&mut self, rec: &str) {
    let v: Value = serde_json::from_str(rec).expect("a line of the frames file");
    if let Some(raw) = v.get("i").and_then(Value::as_str) {
      let raw = raw.replace("@T@", &crate::util::time::now_ms().to_string());
      if let Some(l) = irc::parse(&raw)
        && let Some((chan, chat)) = irc::to_chat(&l)
      {
        self.app.on_chat(&chan, chat);
      }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    self.wire.frame(&v["f"], &Out::Pipe(tx));
    for ev in rx.try_iter() {
      self.app.on_net(ev);
    }
    self.dirty = true;
  }

  // what the app asked the net for, answered
  fn serve(&mut self) {
    while let Ok(cmd) = self.rx.try_recv() {
      match cmd {
        Cmd::Image(id, url, h) => {
          self.images += 1;
          self.app.on_net(NetEvent::Image(id, h, Ok(picture(&url, h))));
          self.dirty = true;
        }
        Cmd::Cosmetics(id) => self.app.on_net(NetEvent::Cosmetics(vec![(id, None)])),
        _ => {}
      }
    }
  }

  // one pass of the loop: answers, then a frame when something changed or an animation is due
  fn pass(&mut self) {
    self.serve();
    let now = Instant::now();
    let anim = self.app.next_anim.is_some_and(|t| t <= now);
    if (self.dirty || anim) && now.duration_since(self.last_draw) >= Duration::from_millis(16) {
      self.draw();
    }
  }

  fn draw(&mut self) {
    let t = Instant::now();
    self.app.redraw();
    self.draws.push(t.elapsed().as_secs_f64() * 1e3);
    self.last_draw = Instant::now();
    self.dirty = false;
  }

  // a key, from the press to the frame that shows it
  fn key(&mut self, k: Key<&'static str>, t: Option<&'static str>) -> f64 {
    let t0 = Instant::now();
    self.app.on_key(k, t);
    self.app.redraw();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    self.dirty = true;
    ms
  }
}

// the room catalogue: 24 names per third-party provider, a picture of its own per room
fn catalogue(app: &mut App) {
  let raw: Vec<Value> = serde_json::from_str(
    &std::fs::read_to_string(env("HS_SOAK_EMOTES").expect("HS_SOAK_EMOTES = `bun scripts/soak-frames.ts --emotes`"))
      .unwrap(),
  )
  .unwrap();
  let rooms = ["soaktwa", "soaktwb", "soakmix", "soakkka", "soakkkb"];
  for (r, room) in rooms.iter().enumerate() {
    for (p, provider, host) in [
      ("7tv", Provider::SevenTv, "cdn.7tv.app/emote"),
      ("bttv", Provider::Bttv, "cdn.betterttv.net/emote"),
      ("ffz", Provider::Ffz, "cdn.frankerfacez.com/emote"),
    ] {
      let set = raw
        .iter()
        .enumerate()
        .filter(|(_, e)| e["provider"] == p)
        .map(|(i, e)| {
          let a = e["animated"].as_bool().unwrap_or(false);
          let wide = i % 6 == 5;
          let url = format!(
            "https://{host}/{r}{}{}{}/1x.webp",
            e["id"].as_str().unwrap_or(""),
            if a { "-a" } else { "" },
            if wide { "-w" } else { "" }
          );
          let em = Emote {
            url: url.into(),
            w: if wide { 64 } else { 28 },
            h: 28,
            zero_width: e["zw"].as_bool().unwrap_or(false),
            season: None,
            cw: Default::default(),
          };
          (e["name"].as_str().unwrap_or("").into(), em)
        })
        .collect();
      app.res.emotes.set(Some(room), provider, set);
    }
  }
}

#[test]
#[ignore]
fn soak_run() {
  let frames = env("HS_SOAK_FRAMES").expect("HS_SOAK_FRAMES = a frames file from scripts/soak-frames.ts");
  let out = env("HS_SOAK_OUT").expect("HS_SOAK_OUT = a folder for the csv files");
  let minutes: f64 = env("HS_SOAK_MINUTES").and_then(|v| v.parse().ok()).unwrap_or(45.0);
  let rate: f64 = env("HS_SOAK_RATE").and_then(|v| v.parse().ok()).unwrap_or(LINES_PER_SEC);
  std::fs::create_dir_all(&out).unwrap();
  let mut soak = Soak::new();
  let mut min_csv = File::create(format!("{out}/minutes.csv")).unwrap();
  writeln!(
    min_csv,
    "t_s,rss_kb,anon_kb,file_kb,threads,cpu_pct,lines,draws,draw_mean_ms,draw_p99_ms,draw_max_ms,images_served,image_bytes,rows"
  )
  .unwrap();
  let mut key_csv = File::create(format!("{out}/keys.csv")).unwrap();
  writeln!(key_csv, "t_s,kind,ms").unwrap();

  let mut src = BufReader::new(File::open(&frames).unwrap()).lines();
  let began = Instant::now();
  let total = Duration::from_secs_f64(minutes * 60.0);
  let (mut fed, mut fed_min) = (0u64, 0u64);
  let keys_every = env("HS_SOAK_KEYS_SECS").and_then(|v| v.parse().ok()).map_or(KEYS_EVERY, Duration::from_secs);
  let (mut next_sample, mut next_keys) = (SAMPLE, keys_every);
  let (mut cpu0, mut t0) = (cpu_secs(), Instant::now());
  let mut feed = |soak: &mut Soak, fed: &mut u64, fed_min: &mut u64| {
    let due = (began.elapsed().as_secs_f64() * rate) as u64;
    while *fed < due {
      let Some(Ok(l)) = src.next() else { panic!("the frames file ran out at line {fed}: make it longer") };
      soak.line(&l);
      *fed += 1;
      *fed_min += 1;
    }
  };
  while began.elapsed() < total {
    let el = began.elapsed();
    feed(&mut soak, &mut fed, &mut fed_min);
    soak.pass();
    if el >= next_keys {
      next_keys += keys_every;
      // 50 keys typed in the box while the chat flows, and the Tabs between them
      let t = el.as_secs();
      let mut plain = 0;
      while plain < 50 {
        for (i, ch) in "hi Sv0".char_indices() {
          let c = &"hi Sv0"[i..i + ch.len_utf8()];
          let ms = soak.key(Key::Character(c), Some(c));
          writeln!(key_csv, "{t},key,{ms:.3}").unwrap();
          plain += 1;
          let until = Instant::now() + KEY_GAP;
          while Instant::now() < until {
            feed(&mut soak, &mut fed, &mut fed_min);
            soak.pass();
            std::thread::sleep(Duration::from_millis(6));
          }
        }
        for _ in 0..2 {
          let ms = soak.key(Key::Named(NamedKey::Tab), None);
          writeln!(key_csv, "{t},tab,{ms:.3}").unwrap();
          let until = Instant::now() + KEY_GAP;
          while Instant::now() < until {
            feed(&mut soak, &mut fed, &mut fed_min);
            soak.pass();
            std::thread::sleep(Duration::from_millis(6));
          }
        }
        // the box emptied, as a sent line would
        for _ in 0..40 {
          soak.app.on_key(Key::Named(NamedKey::Backspace), None);
        }
        soak.app.redraw();
      }
      key_csv.flush().unwrap();
    }
    if el >= next_sample {
      next_sample += SAMPLE;
      let (rss, anon, file, threads) = mem();
      let (cpu1, now) = (cpu_secs(), Instant::now());
      let cpu = (cpu1 - cpu0) / now.duration_since(t0).as_secs_f64() * 100.0;
      (cpu0, t0) = (cpu1, now);
      let mean = soak.draws.iter().sum::<f64>() / soak.draws.len().max(1) as f64;
      writeln!(
        min_csv,
        "{},{rss},{anon},{file},{threads},{cpu:.1},{fed_min},{},{mean:.3},{:.3},{:.3},{},{},{}",
        el.as_secs(),
        soak.draws.len(),
        pct(&soak.draws, 0.99),
        pct(&soak.draws, 1.0),
        soak.images,
        soak.app.res.images.bytes(),
        soak.app.tabs.iter().map(|t| t.view.msgs().count()).sum::<usize>(),
      )
      .unwrap();
      min_csv.flush().unwrap();
      soak.draws.clear();
      fed_min = 0;
    }
    std::thread::sleep(Duration::from_millis(6));
  }
  println!("soak done: {fed} lines in {:.0}s", began.elapsed().as_secs_f64());
}
