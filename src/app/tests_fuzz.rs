// the whole app under a long run of random input: resizes from a sliver to wide, keys with and without
// ctrl / alt / shift, the wheel, clicks, right clicks and pointer moves over the made-up flood room, a redraw
// after each. the only thing asserted is that nothing panics (an index, a slice, an unwrap, a divide) at any
// size the window can be given. a fixed seed, so a failure replays
use super::*;
use crate::net::irc::Chat;
use winit::keyboard::{Key, ModifiersState, NamedKey};

struct Rng(u64);

impl Rng {
  fn next(&mut self) -> u64 {
    self.0 ^= self.0 << 13;
    self.0 ^= self.0 >> 7;
    self.0 ^= self.0 << 17;
    self.0
  }

  fn below(&mut self, n: usize) -> usize {
    (self.next() % n as u64) as usize
  }
}

const NAMED: [NamedKey; 16] = [
  NamedKey::Escape,
  NamedKey::Tab,
  NamedKey::ArrowUp,
  NamedKey::ArrowDown,
  NamedKey::ArrowLeft,
  NamedKey::ArrowRight,
  NamedKey::PageUp,
  NamedKey::PageDown,
  NamedKey::Home,
  NamedKey::End,
  NamedKey::Backspace,
  NamedKey::Delete,
  NamedKey::Space,
  NamedKey::F1,
  NamedKey::Enter,
  NamedKey::Escape,
];

// keys that would leave the machine or touch an account (login, upload, send): the made-up room has none of
// that, but a fuzz has no business asking
const SKIP: [&str; 4] = ["l", "o", "p", "b"];

const CHARS: &str = "abcdefghijklmnopqrstuvwxyz/;,.=-0123456789 :@?";

fn key(rng: &mut Rng, app: &mut App) {
  let mods = [
    ModifiersState::empty(),
    ModifiersState::empty(),
    ModifiersState::CONTROL,
    ModifiersState::ALT,
    ModifiersState::SHIFT,
    ModifiersState::CONTROL | ModifiersState::SHIFT,
  ];
  app.mods = mods[rng.below(mods.len())];
  if rng.below(3) == 0 {
    let k = NAMED[rng.below(NAMED.len())];
    // enter in the box would run what is typed: slash commands are local, plain words are refused signed out
    app.on_key(Key::Named(k), None);
  } else {
    let i = rng.below(CHARS.len());
    let c = &CHARS[i..i + 1];
    if app.mods.control_key() && SKIP.contains(&c) {
      return;
    }
    app.on_key(Key::Character(c), Some(c));
  }
  app.mods = ModifiersState::empty();
}

// HSC_FUZZ=200 runs 200 seeds (a long sweep before a release); the suite runs a few (the one below too)
#[test]
fn random_input_at_random_sizes_never_panics() {
  let seeds = std::env::var("HSC_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(2u64);
  for seed in 1..=seeds {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["xqc".into(), "forsen".into()], true);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(420, 800);
    app.flood_scene();
    let mut fake = crate::fake::Fake::new(seed);
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for step in 0..300 {
      match rng.below(12) {
        0 => {
          let (w, h) =
            ([40, 120, 200, 320, 420, 640, 1000, 1600][rng.below(8)], [60, 140, 300, 600, 900][rng.below(5)]);
          app.resized(w, h);
        }
        1..=3 => key(&mut rng, &mut app),
        4 => app.scroll(rng.below(600) as i32 - 300),
        5 => {
          let (w, h) = (app.canvas.w.max(1) as usize, app.canvas.h.max(1) as usize);
          app.pointer_to(rng.below(w) as i32, rng.below(h) as i32);
          app.hover_flush();
        }
        6 => {
          app.press();
          app.release();
        }
        7 => app.right_click(),
        8 => {
          for k in 0..4 {
            for c in fake.special(now_ms(), step + k) {
              app.on_chat("xqc", c);
            }
          }
        }
        _ => {
          let m = fake.message(now_ms());
          app.on_chat("forsen", Chat::Msg(m));
        }
      }
      app.redraw();
    }
  }
}

// what twitch's irc (or a hostile server posing as it) can say: random tags and params of every command,
// through the parser, into the app and onto a canvas at three widths. wrong ranges, odd unicode, huge and
// negative numbers, empty and repeated tags: it may drop a line, it may not panic
const COMMANDS: [&str; 11] = [
  "PRIVMSG",
  "PRIVMSG",
  "PRIVMSG",
  "USERNOTICE",
  "CLEARCHAT",
  "CLEARMSG",
  "NOTICE",
  "ROOMSTATE",
  "WHISPER",
  "USERSTATE",
  "HOSTTARGET",
];
const KEYS: [&str; 24] = [
  "badge-info",
  "badges",
  "color",
  "display-name",
  "emotes",
  "id",
  "mod",
  "room-id",
  "tmi-sent-ts",
  "user-id",
  "reply-parent-msg-id",
  "reply-parent-msg-body",
  "reply-parent-display-name",
  "reply-thread-parent-msg-id",
  "msg-id",
  "system-msg",
  "msg-param-months",
  "msg-param-sub-plan",
  "msg-param-viewerCount",
  "first-msg",
  "bits",
  "ban-duration",
  "target-msg-id",
  "login",
];
const VALUES: [&str; 20] = [
  "",
  "0",
  "-1",
  "99999999999999999999",
  "#ff00ff",
  "#zzz",
  "moderator/1,subscriber/12,bits/100",
  "/,,,//1",
  "25:0-4,6-10/1902:12-20",
  "25:5-2",
  "25:0-99999",
  "25:-1-3",
  "a\\sb\\:c\\\\d\\n",
  "日本語\\s名前",
  "👍🏽\\s👨\u{200d}👩\u{200d}👧",
  "שלום",
  "e\u{301}\u{301}\u{301}",
  "sub",
  "resub",
  "subgift",
];
const PIECES: [&str; 14] = [
  "kekw ",
  " ",
  "\u{1}ACTION waves\u{1}",
  "\u{1}ACTION",
  "日本語 ",
  "👍🏽",
  "@name ",
  "@",
  "https://heatsync.org/x?y=1 ",
  "https://",
  ">>123456 ",
  "🇯🇵🇯",
  "\u{202e}rtl\u{202c}",
  "e\u{301}",
];

fn irc_line(rng: &mut Rng) -> String {
  let mut raw = String::new();
  let tags = rng.below(9);
  if tags > 0 {
    raw.push('@');
    for i in 0..tags {
      if i > 0 {
        raw.push(';');
      }
      raw.push_str(KEYS[rng.below(KEYS.len())]);
      raw.push('=');
      raw.push_str(VALUES[rng.below(VALUES.len())]);
    }
    raw.push(' ');
  }
  if rng.below(5) > 0 {
    raw.push_str(":nick!nick@nick.tmi.twitch.tv ");
  }
  raw.push_str(COMMANDS[rng.below(COMMANDS.len())]);
  raw.push_str(if rng.below(4) == 0 { " forsen :" } else { " #xqc :" });
  for _ in 0..rng.below(12) {
    raw.push_str(PIECES[rng.below(PIECES.len())]);
  }
  raw
}

#[test]
fn hostile_irc_lines_are_dropped_or_drawn_never_a_panic() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["xqc".into(), "forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  let mut rng = Rng(0x1234_5678_9abc_def1);
  for step in 0..6000 {
    let raw = irc_line(&mut rng);
    if let Some(l) = crate::net::irc::parse(&raw)
      && let Some((ch, chat)) = crate::net::irc::to_chat(&l)
    {
      app.on_chat(&ch, chat);
    }
    if step % 50 == 0 {
      let w = [60, 420, 1200][rng.below(3)];
      app.resized(w, 700);
      app.redraw();
    }
  }
  app.redraw();
}

// what a kick or youtube frame (or a twitch line from a server that ignores irc's limit) can carry: lines far
// past any chat's limit with no space to break at, runs of zero-width and direction marks, emoji joined by
// zero-width joiners, stacks of combining marks, a 500-char youtube line, emote codes cut across each other or
// cut short. through the relay parsers and the app, at slivers to wide windows, the tabs switched between lines
const RUNS: [&str; 18] = [
  "W",
  "w ",
  "\u{200b}",
  "\u{200d}",
  "\u{200f}",
  "\u{202e}ab",
  "\u{2066}",
  "👨\u{200d}👩\u{200d}👧\u{200d}👦",
  "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
  "e\u{301}\u{302}\u{303}",
  "שלום ",
  "مرحبا\u{200c}بك ",
  "日本語",
  "[emote:123:KEKW]",
  "[emote:",
  ":_a::_a:",
  "https://a.b/",
  "@",
];

fn stress(rng: &mut Rng) -> String {
  let mut s = String::new();
  for _ in 0..1 + rng.below(4) {
    let run = RUNS[rng.below(RUNS.len())];
    // a few of a piece, or hundreds: a 500-char line, or one of 5000
    let n = [1, 3, 20, 120, 500, 2500][rng.below(6)];
    for _ in 0..n {
      s.push_str(run);
    }
    if rng.below(3) == 0 {
      s.push(' ');
    }
  }
  s
}

#[test]
fn hostile_kick_and_youtube_frames_and_endless_lines_never_panic() {
  let seeds = std::env::var("HSC_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(1u64);
  for seed in 1..=seeds {
    hostile_frames(seed);
  }
}

fn hostile_frames(seed: u64) {
  use crate::model::message::{Kind, Message, Platform};
  use crate::net::relay;
  use serde_json::json;
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["xqc kick:xqc yt:@big".into(), "forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(420, 800);
  let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2468_ace0_1357_9bdf);
  for step in 0..1500 {
    match rng.below(4) {
      0 => {
        let v = json!({"id": format!("k{step}"), "username": stress(&mut rng).chars().take(30).collect::<String>(),
          "content": stress(&mut rng), "senderId": 7,
          "replyTo": {"username": "amy", "content": stress(&mut rng), "messageId": format!("k{}", step / 2)}});
        if let Some(m) = relay::kick(&v) {
          app.on_relay(Platform::Kick, "xqc", vec![m], false);
        }
      }
      1 => {
        let alt = [":_a:", "KEKW", "", "é", "a b"][rng.below(5)];
        let v = json!({"id": format!("y{step}"), "user": "Amy", "text": stress(&mut rng).chars().take(500).collect::<String>(),
          "emotes": [{"alt": alt, "url": "https://yt3.ggpht.com/x=s24"}, {"alt": ":_a:", "url": "https://yt3.ggpht.com/y"}],
          "systemMsg": stress(&mut rng)});
        if let Some(m) = relay::youtube(&v) {
          app.on_relay(Platform::Youtube, "@big", vec![m], false);
        }
      }
      _ => {
        let mut m = Message::system(now_ms(), Platform::Twitch, stress(&mut rng));
        m.kind = Kind::Chat;
        m.nick = stress(&mut rng).chars().take(25).collect::<String>().into();
        m.login = "bob".into();
        app.on_chat(["xqc", "forsen"][rng.below(2)], Chat::Msg(m));
      }
    }
    // the window, and the tab, change under the lines
    if step % 7 == 0 {
      app.resized([40, 120, 300, 420, 900][rng.below(5)], [90, 300, 800][rng.below(3)]);
    }
    if step % 3 == 0 {
      let n = app.tabs.len();
      app.select(rng.below(n));
    }
    app.redraw();
  }
}
