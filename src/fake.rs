// deterministic synthetic chat for the render gate and flood testing
use crate::images::decode::{Decoded, Frame};
use crate::model::message::{Kind, Message, Notice, Platform, flag};
use crate::net::irc::Chat;
use crate::ui::theme;

const NICKS: &[&str] =
  &["xqcow", "pokimane", "forsen", "heatsync", "a_very_long_username_25", "nymn", "tyler1", "sodapoppin"];
const COLORS: &[u32] =
  &[theme::RED, theme::GREEN, theme::YELLOW, theme::BLUE, theme::MAGENTA, theme::CYAN, theme::HEATSYNC];
const BODIES: &[&str] = &[
  "LULW",
  "that was actually insane",
  "OMEGALUL OMEGALUL OMEGALUL clip it",
  "first time here, what game is this",
  "日本語のチャットも大丈夫かな 🔥",
  "مرحبا بالجميع في البث",
  "emoji test 😂😂😂 👍🏽 🇯🇵 🌇 🌆 ❤️ 1️⃣ 👨‍👩‍👧 🏳️‍🌈 ☺️ ✔️",
  "a much longer message that should wrap across multiple lines when the chat pane is narrow enough, which it usually is in a sidebar layout like this one",
  "@heatsync gg",
  "https://heatsync.org/thread/abc123",
];

// HSC_PAINTS=n: the first n fake chatters wear animated heatsync paints (render gate + flood only)
pub fn painted_count() -> u64 {
  std::env::var("HSC_PAINTS").ok().and_then(|v| v.parse().ok()).unwrap_or(0).min(64)
}

// a spread of specs: every base kind, scenes with and without weather, paint/motion/letter effects
pub fn paint_spec(i: u64) -> serde_json::Value {
  use serde_json::json;
  const BACKDROPS: &[&str] =
    &["synth", "dawn", "graveyard", "ocean", "skyline", "orbit", "furnace", "circuit", "arcade", "nightfall"];
  const WEATHERS: &[&str] =
    &["petals", "rain", "snow", "embers", "glyphs", "storm", "fireflies", "confetti", "meteors", "fog"];
  const PAINT_FX: &[&str] = &["pan", "conic", "hue", "glint", "stripes", "stardust", "pulse", "reveal"];
  const MOTION: &[&str] = &["twirl", "coin", "wave", "hop", "float", "heart", "tumble", "heli", "wobble", "swing"];
  let k = i as usize;
  let base = match k % 3 {
    0 => {
      json!({"type": "linear", "angle": 90, "stops": [{"pos": 0, "color": "#ff4040"}, {"pos": 100, "color": "#4040ff"}]})
    }
    1 => {
      json!({"type": "conic", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}, {"pos": 50, "color": "#00ffd7"}, {"pos": 100, "color": "#ff40af"}]})
    }
    _ => json!({"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]}),
  };
  json!({"v": 2, "base": base, "glow": null,
    "scene": {"backdrop": {"id": BACKDROPS[k % BACKDROPS.len()], "tint": "#3080c0"},
              "weather": {"id": WEATHERS[(k * 3) % WEATHERS.len()], "tint": "#ffffff", "density": 2}},
    "effects": [{"id": PAINT_FX[k % PAINT_FX.len()]}, {"id": MOTION[(k * 7) % MOTION.len()]}]})
}

pub struct Fake(u64, usize);

impl Fake {
  pub fn new(seed: u64) -> Self {
    Fake(seed | 1, 0)
  }

  fn next(&mut self) -> usize {
    // xorshift64
    self.0 ^= self.0 << 13;
    self.0 ^= self.0 >> 7;
    self.0 ^= self.0 << 17;
    self.0 as usize
  }

  pub fn message(&mut self, ts: i64) -> Message {
    let n = painted_count();
    let (nick, uid): (String, String) = if n > 0 {
      let u = self.next() as u64 % n;
      (format!("painted{u}"), (u + 1).to_string())
    } else {
      (NICKS[self.next() % NICKS.len()].into(), String::new())
    };
    let nick = nick.as_str();
    Message {
      id: format!("fake-{ts}").into(),
      ts,
      platform: Platform::Twitch,
      kind: Kind::Chat,
      flags: 0,
      login: nick.into(),
      user_id: uid.into(),
      nick: nick.into(),
      color: COLORS[self.next() % COLORS.len()],
      body: BODIES[self.next() % BODIES.len()].into(),
      emotes: Box::new([]),
      hs: Box::new([]),
      badges: Box::new([]),
      reply_to: None,
      reply_text: None,
      system: None,
      x: None,
    }
  }
}

// gives the fake chatters their paints, known up front so nothing is fetched
pub fn seed_paints(cosmetics: &mut crate::cosmetics::Cosmetics) {
  for u in 0..painted_count() {
    if let Some(p) = crate::cosmetics::paint::Paint::from_hs(&paint_spec(u)) {
      cosmetics.seed(
        crate::cosmetics::id::PaintId::Twitch(u + 1),
        crate::cosmetics::Cosmetic { paint: Some(std::sync::Arc::new(p)), badge: None, ..Default::default() },
      );
    }
  }
}

// the rows plain chat cannot make: flood shows one of these every few lines, in rotation, so a run of the
// synthetic stream draws every kind of row. the pictures are in-memory squares (`picture`), nothing is fetched
pub const SPECIALS: usize = 19;
const PIC: &str = "https://static-cdn.jtvnw.net/flood/";

pub fn is_picture(url: &str) -> bool {
  url.starts_with(PIC)
}

fn said(plat: Platform, id: String, nick: &str, color: u32, body: &str) -> Message {
  let mut m = Message::system(0, plat, body);
  m.kind = Kind::Chat;
  m.id = id.into();
  m.nick = nick.into();
  m.login = nick.to_lowercase().into();
  m.color = color;
  m
}

// the badge art the flood's badge row asks for (moderator green, subscriber yellow, vip magenta squares)
pub fn seed_badges(b: &mut crate::badges::Badges) {
  let set = ["moderator", "subscriber", "vip"]
    .iter()
    .zip(["green", "anim", "cyan"])
    .map(|(s, p)| {
      (
        crate::badges::key(s, if *s == "subscriber" { "12" } else { "1" }),
        crate::badges::Badge { url: format!("{PIC}{p}").into(), bg: None },
      )
    })
    .collect();
  b.set_twitch(None, set);
}

// a palette square `h` tall: "wide" is 3:1, "anim" blinks between two colors, the rest are 1:1
pub fn picture(url: &str, h: u32) -> Decoded {
  let name = url.strip_prefix(PIC).unwrap_or("");
  let (w, inks): (u32, &[u32]) = match name {
    "wide" => (h * 3, &[theme::MAGENTA]),
    "anim" => (h, &[theme::RED, theme::YELLOW]),
    "green" => (h, &[theme::GREEN]),
    _ => (h, &[theme::CYAN]),
  };
  let frames = inks
    .iter()
    .map(|c| {
      let px = [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255];
      Frame { rgba: px.repeat((w * h) as usize).into(), delay_ms: if inks.len() > 1 { 400 } else { 0 } }
    })
    .collect();
  Decoded { w, h, frames }
}

impl Fake {
  // the `k`th kind of special row (wraps): the lines it takes, in the order they arrive
  pub fn special(&mut self, ts: i64, k: usize) -> Vec<Chat> {
    self.1 += 1;
    let n = self.1;
    let tw = Platform::Twitch;
    let id = |t: &str| format!("fake-{t}-{n}");
    let sq = |name: &str| (format!("{PIC}{name}")).into_boxed_str();
    let sys = |p: Platform, text: &str, notice: Notice| {
      let mut m = Message::system(ts, p, text);
      m.id = format!("fake-sys-{n}").into();
      m.extra().notice = notice;
      m
    };
    let typed = |text: &str, line: &str, notice: Notice| {
      let mut m = said(tw, id("typed"), "nymn", theme::MAGENTA, line);
      m.system = Some(text.into());
      m.extra().notice = notice;
      m
    };
    let one = |m: Message| vec![Chat::Msg(m)];
    match k % SPECIALS {
      0 => {
        let mut m = said(tw, id("reply"), "heatsync", theme::CYAN, "@pokimane yes it was, clip it");
        m.reply_to = Some("pokimane".into());
        m.reply_text = Some("that was actually insane".into());
        one(m)
      }
      1 => {
        let mut m = said(tw, id("you"), "tyler1", theme::YELLOW, "@viewer look at this");
        m.flags |= flag::ALERT;
        one(m)
      }
      2 => one(sys(tw, "★ tico_xo subscribed at Tier 1. They've subscribed for 19 months!", Notice::Sub)),
      3 => one(typed("★ bob resubscribed at Tier 1 for 7 months", "thanks for the streams", Notice::Sub)),
      // a raid and a sub straight after it: two filled rows that touch
      4 => vec![
        Chat::Msg(sys(tw, "★ 120 raiders from somechannel have joined!", Notice::Raid)),
        Chat::Msg(sys(tw, "★ tico_xo subscribed at Tier 1. They've subscribed for 2 months!", Notice::Sub)),
      ],
      5 => one(typed("announcement", "subs are on until midnight", Notice::Announce)),
      6 => {
        let mut m = said(tw, id("first"), "sodapoppin", theme::GREEN, "hi first time here");
        m.flags |= flag::FIRST;
        one(m)
      }
      7 => one(typed("★ nymn is watching a 5 stream streak", "five in a row", Notice::Streak)),
      8 => {
        let m = said(tw, id("del"), "xqcow", theme::RED, "this line is about to be deleted");
        let (mid, login) = (m.id.clone(), m.login.clone());
        vec![Chat::Msg(m), Chat::ClearMsg(mid, login)]
      }
      9 => {
        let a = said(tw, id("to1"), "forsen", theme::BLUE, "a line before the timeout");
        let b = said(tw, id("to2"), "forsen", theme::BLUE, "and another one, still readable");
        vec![Chat::Msg(a), Chat::Msg(b), Chat::ClearUser { login: "forsen".into(), secs: Some(600) }]
      }
      10 => {
        let mut m = said(tw, id("me"), "nymn", theme::MAGENTA, "waves at everyone in chat");
        m.kind = Kind::Action;
        one(m)
      }
      11 => {
        let mut m = said(tw, id("badges"), "pokimane", theme::CYAN, "badges: moderator, subscriber, vip");
        m.badges =
          Box::new([("moderator".into(), "1".into()), ("subscriber".into(), "12".into()), ("vip".into(), "1".into())]);
        one(m)
      }
      12 => one(said(Platform::Kick, id("kick"), "bmac2525", theme::GREEN, "kick: prob a break until a new contract")),
      13 => one(said(Platform::Youtube, id("yt"), "tubeviewer", theme::YELLOW, "youtube: the stream looks great")),
      14 => {
        let mut m = said(tw, id("emotes"), "forsen", theme::BLUE, "kek kek kek");
        m.emotes = Box::new([(0..3, sq("green")), (4..7, sq("green")), (8..11, sq("green"))]);
        one(m)
      }
      15 => {
        let mut m = said(tw, id("mixed"), "xqcow", theme::RED, "wide anim then text sq");
        m.emotes = Box::new([(0..4, sq("wide")), (5..9, sq("anim")), (20..22, sq("green"))]);
        one(m)
      }
      16 => one(said(tw, id("long"), "tyler1", theme::YELLOW, &"supercalifragilisticexpialidocious".repeat(5))),
      17 => {
        let mut m = said(tw, id("zero"), "a_very_long_username_25", theme::MAGENTA, "kek");
        m.emotes = Box::new([(0..3, sq("anim"))]);
        one(m)
      }
      _ => {
        let mut m = said(tw, id("hs"), "heatsync", theme::HEATSYNC, "heatsync-orange name, plain line");
        m.flags |= flag::HIGHLIGHTED;
        one(m)
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // the synthetic stream draws every kind of row, not only plain chat
  #[test]
  fn the_special_rows_cover_every_kind() {
    let mut f = Fake::new(1);
    let rows: Vec<Chat> = (0..SPECIALS).flat_map(|k| f.special(1, k)).collect();
    let msgs: Vec<&Message> = rows.iter().filter_map(|c| if let Chat::Msg(m) = c { Some(m) } else { None }).collect();
    let has = |f: &dyn Fn(&Message) -> bool| msgs.iter().any(|m| f(m));
    assert!(has(&|m| m.reply_to.is_some() && m.reply_text.is_some()), "reply");
    assert!(has(&|m| m.has(flag::ALERT)), "names you");
    assert!(has(&|m| m.has(flag::FIRST)), "first message");
    for n in [Notice::Sub, Notice::Raid, Notice::Announce, Notice::Streak] {
      assert!(has(&|m| m.notice() == n), "{n:?}");
    }
    assert!(has(&|m| m.kind == Kind::Chat && m.system.is_some() && !m.body.is_empty()), "event with a typed line");
    assert!(has(&|m| m.kind == Kind::Action), "/me");
    assert!(has(&|m| !m.badges.is_empty()), "badges");
    assert!(has(&|m| m.platform == Platform::Kick) && has(&|m| m.platform == Platform::Youtube), "[K] [Y]");
    assert!(
      has(&|m| !m.emotes.is_empty() && m.emotes.iter().all(|(r, _)| is_picture(&m.emotes[0].1) && r.end > r.start)),
      "emotes"
    );
    assert!(has(&|m| m.body.len() > 100 && !m.body.contains(' ')), "long unbroken word");
    assert!(rows.iter().any(|c| matches!(c, Chat::ClearMsg(..))), "deleted");
    assert!(rows.iter().any(|c| matches!(c, Chat::ClearUser { secs: Some(_), .. })), "timed out");
    // the pictures: a wide one, an animated one, a square
    assert_eq!(picture(&format!("{PIC}wide"), 28).w, 84);
    assert_eq!(picture(&format!("{PIC}anim"), 28).frames.len(), 2);
    assert_eq!(picture(&format!("{PIC}green"), 28).frames.len(), 1);
  }
}
