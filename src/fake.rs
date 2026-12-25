// deterministic synthetic chat for the render gate and flood testing
use crate::images::decode::{Decoded, Frame};
use crate::model::message::{Kind, Message, Notice, Platform, flag};
use crate::model::whisper::{Status, Via, Whisper, Who};
use crate::net::irc::Chat;
use crate::ui::theme;

const NICKS: &[&str] =
  &["x_qow", "po_demo1", "fo_one", "heatsync", "a_very_long_username_25", "ny_a", "ty_ex1", "so_example"];
const COLORS: &[u32] = &[0xff0000, 0x00ff00, 0xffff00, 0x8888ff, 0xff00ff, 0x00ffff, theme::HEATSYNC];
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
  // a real picture has a size of its own and is never decoded past it: asked for more (the viewer's zoom fits
  // the pane to the size it was given, so each answer asks for a bigger one) the made-up square stops at 1024
  let h = h.clamp(1, 1024);
  let name = url.strip_prefix(PIC).unwrap_or("");
  let (w, inks): (u32, &[u32]) = match name {
    "wide" => (h * 3, &[theme::magenta()]),
    "anim" => (h, &[theme::red(), theme::yellow()]),
    "green" => (h, &[theme::green()]),
    _ => (h, &[theme::cyan()]),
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
      let mut m = said(tw, id("typed"), "ny_a", theme::magenta(), line);
      m.system = Some(text.into());
      m.extra().notice = notice;
      m
    };
    let one = |m: Message| vec![Chat::Msg(m)];
    match k % SPECIALS {
      0 => {
        let mut m = said(tw, id("reply"), "heatsync", theme::cyan(), "@po_demo1 yes it was, clip it");
        m.reply_to = Some("po_demo1".into());
        m.reply_text = Some("that was actually insane".into());
        one(m)
      }
      1 => {
        let mut m = said(tw, id("you"), "ty_ex1", theme::yellow(), "@viewer look at this");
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
        let mut m = said(tw, id("first"), "so_example", theme::green(), "hi first time here");
        m.flags |= flag::FIRST;
        one(m)
      }
      7 => one(typed("★ ny_a is watching a 5 stream streak", "five in a row", Notice::Streak)),
      8 => {
        let m = said(tw, id("del"), "x_qow", theme::red(), "this line is about to be deleted");
        let (mid, login) = (m.id.clone(), m.login.clone());
        vec![Chat::Msg(m), Chat::ClearMsg(mid, login)]
      }
      9 => {
        let a = said(tw, id("to1"), "fo_one", theme::blue(), "a line before the timeout");
        let b = said(tw, id("to2"), "fo_one", theme::blue(), "and another one, still readable");
        vec![Chat::Msg(a), Chat::Msg(b), Chat::ClearUser { login: "fo_one".into(), secs: Some(600) }]
      }
      10 => {
        let mut m = said(tw, id("me"), "ny_a", theme::magenta(), "waves at everyone in chat");
        m.kind = Kind::Action;
        one(m)
      }
      11 => {
        let mut m = said(tw, id("badges"), "po_demo1", theme::cyan(), "badges: moderator, subscriber, vip");
        m.badges =
          Box::new([("moderator".into(), "1".into()), ("subscriber".into(), "12".into()), ("vip".into(), "1".into())]);
        one(m)
      }
      12 => {
        one(said(Platform::Kick, id("kick"), "bmac2525", theme::green(), "kick: prob a break until a new contract"))
      }
      13 => one(said(Platform::Youtube, id("yt"), "tubeviewer", theme::yellow(), "youtube: the stream looks great")),
      14 => {
        let mut m = said(tw, id("emotes"), "fo_one", theme::blue(), "kek kek kek");
        m.emotes = Box::new([(0..3, sq("green")), (4..7, sq("green")), (8..11, sq("green"))]);
        one(m)
      }
      15 => {
        let mut m = said(tw, id("mixed"), "x_qow", theme::red(), "wide anim then text sq");
        m.emotes = Box::new([(0..4, sq("wide")), (5..9, sq("anim")), (20..22, sq("green"))]);
        one(m)
      }
      16 => one(said(tw, id("long"), "ty_ex1", theme::yellow(), &"supercalifragilisticexpialidocious".repeat(5))),
      17 => {
        let mut m = said(tw, id("zero"), "a_very_long_username_25", theme::magenta(), "kek");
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

// what the card of a chatter says, as the server tells it (parsed by model::card): old account, a following,
// this channel's followage, a deep archive
pub fn card_json() -> serde_json::Value {
  serde_json::json!({
    "profile": {"twitch_created_at": "2019-03-02T10:00:00Z", "twitch_broadcaster_type": "affiliate",
      "stats": {"user_heat": 12400, "op_count": 31, "followers": 5200, "following": 310},
      "relationship": {"isFollowing": true, "followedAt": "2023-05-01T10:00:00Z"}},
    "followage": {"followedAt": "2024-01-10T10:00:00Z"},
    "corpus": {"messages": 48210, "firstDay": "2022-02-14"}
  })
}

// what the window shows before the first flood line: rows that need a past (a thread, a run of timeouts), and
// the whispers and mentions tabs, whose rows the stream never makes. `viewer` is the self name the mentions use
pub struct Scene {
  pub chat: Vec<Chat>,
  pub mentions: Vec<Message>,
  pub whispers: Vec<Whisper>,
  // whose card is known up front (a mention's author)
  pub people: Vec<(Platform, String)>,
}

pub fn scene(ts: i64) -> Scene {
  let tw = Platform::Twitch;
  let sq = |name: &str| (format!("{PIC}{name}")).into_boxed_str();
  let mut chat = Vec::new();
  // a reply thread: a root, an answer to it, an answer to that one (open it with `t` on a picked line)
  let mut root = said(tw, "thread-1".into(), "heatsync", theme::cyan(), "anyone know what the new patch changes");
  root.extra().root = "thread-1".into();
  let mut a = said(tw, "thread-2".into(), "po_demo1", theme::magenta(), "@heatsync they nerfed the shotgun");
  (a.reply_to, a.reply_text) = (Some("heatsync".into()), Some(root.body.clone()));
  (a.extra().parent, a.extra().root) = ("thread-1".into(), "thread-1".into());
  let mut b = said(tw, "thread-3".into(), "fo_one", theme::blue(), "@po_demo1 and the reload is slower now");
  (b.reply_to, b.reply_text) = (Some("po_demo1".into()), Some(a.body.clone()));
  (b.extra().parent, b.extra().root) = ("thread-2".into(), "thread-1".into());
  chat.extend([root, a, b].map(Chat::Msg));
  // five people timed out in a row (the folded `5 people timed out` row: no line of chat between them)
  let hits = [("bob", Some(600)), ("amy", Some(60)), ("cat", Some(10)), ("dan", None), ("eve", Some(300))];
  for (i, (who, _)) in hits.iter().enumerate() {
    chat.push(Chat::Msg(said(tw, format!("fake-run-{i}"), who, theme::green(), "a line before the timeout")));
  }
  chat.extend(hits.iter().map(|(who, secs)| Chat::ClearUser { login: (*who).into(), secs: *secs }));
  // then a delete
  chat.push(Chat::ClearMsg("fake-run-0".into(), "bob".into()));
  // overlay emotes: one base with two stacked on it (the second wider than the first)
  let mut z = said(tw, "fake-zw".into(), "ny_a", theme::magenta(), "kek zwa zwb");
  z.hs =
    Box::new([("kek".into(), sq("green"), false), ("zwa".into(), sq("anim"), true), ("zwb".into(), sq("wide"), true)]);
  chat.push(Chat::Msg(z));
  // emote-only lines: five (drawn big), six (small), two emoji
  let only = |n: usize, id: &str| {
    let mut m = said(tw, id.into(), "x_qow", theme::red(), &["kek"; 6][..n].join(" "));
    m.emotes = (0..n as u32).map(|i| (i * 4..i * 4 + 3, sq("green"))).collect();
    Chat::Msg(m)
  };
  chat.extend([only(5, "fake-big5"), only(6, "fake-big6")]);
  chat.push(Chat::Msg(said(tw, "fake-emoji".into(), "fo_one", theme::blue(), "\u{1f525} \u{1f525}")));
  // a name paint on a filled row (needs HSC_PAINTS=1 or more: the first painted chatter)
  let mut p = said(tw, "fake-paint".into(), "painted0", theme::cyan(), "paint on a filled row");
  p.user_id = "1".into();
  p.system = Some("\u{2605} painted0 subscribed at Tier 1".into());
  p.extra().notice = Notice::Sub;
  chat.push(Chat::Msg(p));
  let mention = |plat: Platform, who: &str, body: &str| {
    let mut m = said(plat, format!("fake-men-{who}"), who, theme::yellow(), body);
    m.flags |= flag::ALERT;
    m.ts = ts;
    m.extra().chan = "flood".into();
    m
  };
  let mentions = vec![
    mention(tw, "ty_ex1", "@viewer you there"),
    mention(Platform::Kick, "bmac2525", "@viewer check the clip i sent"),
    mention(Platform::Youtube, "tubeviewer", "@viewer great stream"),
  ];
  let who =
    |via, name: &str, color| Who { via, id: "7".into(), login: name.to_lowercase().into(), name: name.into(), color };
  let w = |key, out, via, name, text: &str| Whisper {
    key,
    ext: "".into(),
    ts: ts - 60_000 * (5 - key as i64),
    out,
    who: who(via, name, theme::magenta()),
    text: text.into(),
    status: Status::Sent,
    refs: Box::default(),
  };
  let whispers = vec![
    w(1, false, Via::Twitch, "po_demo1", "hey, are you live later?"),
    w(2, true, Via::Twitch, "po_demo1", "yes, around nine"),
    w(
      3,
      false,
      Via::Heatsync,
      "ny_a",
      "dm: a much longer line to see how a whisper wraps across more than one row at a narrow width",
    ),
    w(4, true, Via::Heatsync, "ny_a", "got it"),
  ];
  let people = mentions.iter().map(|m| (m.platform, m.login.to_string())).collect();
  Scene { chat, mentions, whispers, people }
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

  // the opening scene holds what the stream cannot: a thread, a run of five timeouts, overlay emotes, whispers
  // each way, three mentions
  #[test]
  fn the_scene_holds_a_thread_a_run_whispers_and_mentions() {
    let sc = scene(1_000_000);
    let msgs: Vec<&Message> =
      sc.chat.iter().filter_map(|c| if let Chat::Msg(m) = c { Some(m) } else { None }).collect();
    let found = crate::model::chain::find(&msgs, "thread-3").expect("the thread");
    assert_eq!(found.lines.len(), 3, "root, answer, answer to the answer");
    let run = sc.chat.windows(5).any(|w| w.iter().all(|c| matches!(c, Chat::ClearUser { .. })));
    assert!(run, "five people timed out, back to back");
    let zw = msgs.iter().find(|m| m.hs.iter().filter(|h| h.2).count() == 2).expect("two overlays");
    assert!(zw.hs.iter().any(|h| !h.2), "on a base");
    assert!(msgs.iter().any(|m| m.emotes.len() == 5) && msgs.iter().any(|m| m.emotes.len() == 6), "5 big, 6 small");
    assert!(msgs.iter().any(|m| m.notice() == Notice::Sub && &*m.user_id == "1"), "a painted name on a fill");
    assert_eq!(sc.mentions.len(), 3);
    assert!(sc.mentions.iter().all(|m| m.has(flag::ALERT) && m.body.contains("@viewer")));
    assert!(sc.whispers.iter().any(|w| w.out) && sc.whispers.iter().any(|w| !w.out), "both ways");
    assert!(sc.whispers.iter().any(|w| w.who.via == Via::Heatsync), "a dm too");
  }
}
