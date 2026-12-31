// stream state lines (ext main.js stream-event handler + lib/stream-event-text.js): "went live — game",
// "switched — game", "went offline", and the chat-spike line. pure, clock passed in, so the pairing
// and the ext's anti-wall guards are testable. the ui decides which kinds to show (ext toggles)
use super::ident;
use crate::i18n::{f, t};
use std::collections::{HashMap, HashSet};

use crate::model::message::Platform;

// the ext's guards against the "went live" wall on connect: nothing in the first 90s, one per session
const GRACE_MS: i64 = 90_000;
// a go-live arrives as stream:update (game, no previous) + stream:online: wait for its twin
const HOLD_MS: i64 = 2_000;
const ECHO_MS: i64 = 30_000;
const DEDUPE_MS: i64 = 60_000;
const MOMENT_GAP_MS: i64 = 10 * 60_000;
const MAX_KEYS: usize = 256;
const MAX_GAME: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
  Online,
  Offline,
  Switch,
  Moment,
  // the channel's own news (ext stream-event raid / sub): only in its own tab
  Raid,
  Gift,
  // a channel-point redeem: the line heads with the redeemer, not the channel
  Redeem,
  // a new twitch prediction opened (ext event-pred)
  Pred,
  // a twitch room's hype train started, moved on or ended (ext hermesEvents hype)
  Hype,
  // a twitch shoutout the room gave or got (`stream:shoutout`): olive, under the raids switch
  Shout,
}

// where a hype train line stands: the start, a standing frame (level + percent, which re-words the train's one
// line), or the end. only the first two keep the line open to a rewrite
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Train {
  Running,
  Standing,
  Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  Online,
  Offline,
  Update,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ev {
  pub kind: Kind,
  pub platform: Platform,
  pub channel: Box<str>,
  pub game: Box<str>,
  pub prev_game: Box<str>,
  // the stream's title, when the frame says (a went-live row shows it after the game)
  pub title: Box<str>,
  // the streamer's helix chat color and their id on the line's platform (`userId`, checked by `user_id`),
  // when the frame says
  pub color: Option<u32>,
  pub user_id: Option<Box<str>>,
  // a followed channel's go-live (`follow:stream:online`): heatsync sends one per go-live and its
  // catch-up of the ones you just missed on connect, so the connect window doesn't hold it (ext `fresh`)
  pub fresh: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
  pub platform: Platform,
  pub channel: Box<str>,
  // the whole line as words (`[ch] ◆ went live — game`): what dedupes it and what tests read
  pub text: Box<str>,
  pub tone: Tone,
  // the line as drawn (ext .hs-mc-stream-event): the name in their own color or paint, `◆ went live — `
  // in the tone's color, the game in white
  pub name: Box<str>,
  pub color: Option<u32>,
  // the streamer's id on the platform of the line (twitch id, kick id, youtube channel id), if the frame had it
  pub user_id: Option<Box<str>>,
  pub verb: Box<str>,
  pub game: Box<str>,
  // the stream's title, drawn after a went-live line's game (empty = none)
  pub title: Box<str>,
  // a hype train line (None for every other line)
  pub train: Option<Train>,
}

impl Line {
  // `what` is the words after the diamond (`went live — game`): the verb in the tone's color, the game white
  pub fn new(platform: Platform, channel: &str, name: &str, color: Option<u32>, tone: Tone, what: &str) -> Line {
    // the verb is the words before the game in the language in use; a language that puts the game first keeps the
    // whole line in the tone's color
    let at = ["chat2.stream.went_live_game", "chat2.stream.switched_to"].iter().find_map(|k| {
      let (pre, post) = t(k).split_once("{game}")?;
      let g = what.strip_prefix(pre).filter(|_| !pre.is_empty())?.strip_suffix(post)?;
      Some((pre.len(), g))
    });
    let (verb, game) = match at {
      Some((n, g)) => (&what[..n], g),
      None => (what, ""),
    };
    Line {
      platform,
      channel: channel.into(),
      text: format!("[{channel}] ◆ {what}").into(),
      tone,
      name: if name.is_empty() { channel.into() } else { name.into() },
      color,
      user_id: None,
      verb: format!("◆ {verb}").into(),
      game: game.into(),
      title: "".into(),
      train: None,
    }
  }

  // a go-live already under way when a channel's history loads (the realtime one only comes while we run)
  pub fn went_live(platform: Platform, channel: &str, game: &str) -> Line {
    let what = body(Kind::Online, &clean(game), "").unwrap_or_default();
    Line::new(platform, channel, "", None, Tone::Online, &what)
  }

  // a channel already live that moved to another game (its poll noticed, no frame did)
  pub fn switched(platform: Platform, channel: &str, game: &str, prev: &str) -> Line {
    let what = body(Kind::Update, &clean(game), &clean(prev)).unwrap_or_default();
    Line::new(platform, channel, "", None, Tone::Switch, &what)
  }

  // a channel signed off (its poll saw it leave)
  pub fn went_offline(platform: Platform, channel: &str) -> Line {
    let what = body(Kind::Offline, "", "").unwrap_or_default();
    Line::new(platform, channel, "", None, Tone::Offline, &what)
  }

  // whose name heads the line, always the lowercase login: the redeemer for a redeem, else the channel
  pub fn person(&self) -> Box<str> {
    if self.tone == Tone::Redeem {
      self.name.to_ascii_lowercase().into()
    } else {
      self.channel.to_ascii_lowercase().into()
    }
  }
}

// `follow:colors`: followed streamers' twitch colors, {login: "#hex"}. hostile: bounded count, valid
// logins, real colors; anything else is skipped
const MAX_COLORS: usize = 2000;

pub fn follow_colors(v: &serde_json::Value) -> Vec<(Box<str>, u32)> {
  let Some(map) = v.get("colors").and_then(serde_json::Value::as_object) else { return Vec::new() };
  map
    .iter()
    .take(MAX_COLORS)
    .filter(|(k, _)| ident::twitch_login(k))
    .filter_map(|(k, c)| Some((k.to_ascii_lowercase().into(), crate::model::color::parse_hex(c.as_str()?)?)))
    .collect()
}

// a frame's `userId`: the streamer's id on the line's platform, as a string. hostile: twitch and kick
// ids are plain digits (no `kick_` / `yt_` prefix games), youtube's is `UC` + 22. anything else is dropped
pub fn user_id(platform: Platform, v: Option<&serde_json::Value>) -> Option<Box<str>> {
  use crate::cosmetics::id::PaintId;
  let s = v?.as_str().filter(|s| s.len() <= 24)?;
  match (platform, PaintId::of(platform.name(), s)?) {
    (Platform::Twitch, PaintId::Twitch(n)) | (Platform::Kick, PaintId::Kick(n))
      if s.bytes().all(|b| b.is_ascii_digit()) =>
    {
      Some(n.to_string().into())
    }
    (Platform::Youtube, PaintId::Youtube(c)) => Some(c),
    _ => None,
  }
}

// the longest the server's `follow:history` may be and how far back a row may reach
const MAX_HISTORY: usize = 200;
const HISTORY_MS: i64 = 15 * 60_000;

// `follow:history {rows}`: the last 24h of followed channels' stream news. only switched and offline rows
// under 15 minutes old come back (online is covered by the went-live line at the stream's start), each
// with the time it happened, its stored color and userId. ≤200 rows read, the rest dropped
pub fn history(now: i64, v: &serde_json::Value) -> Vec<(i64, Line)> {
  use serde_json::Value;
  let Some(rows) = v.get("events").and_then(Value::as_array) else { return Vec::new() };
  let mut out: Vec<(i64, Line)> = rows
    .iter()
    .take(MAX_HISTORY)
    .filter_map(|r| {
      let at = r.get("time").and_then(Value::as_i64).filter(|t| (now - HISTORY_MS..=now).contains(t))?;
      let platform = match r.get("platform").and_then(Value::as_str)? {
        "twitch" => Platform::Twitch,
        "kick" => Platform::Kick,
        _ => return None,
      };
      let channel: Box<str> = r.get("channel").and_then(Value::as_str)?.to_ascii_lowercase().into();
      if !ident::relay_key(&channel) {
        return None;
      }
      let text = |k: &str| clean(r.get(k).and_then(Value::as_str).unwrap_or(""));
      // the frame each row was sent as: follow:stream:update / offline / online
      let kind = r.get("type").and_then(Value::as_str)?;
      let (tone, what) = match kind.strip_prefix("follow:").unwrap_or(kind) {
        "stream:update" => (Tone::Switch, body(Kind::Update, &text("game"), &text("prevGame"))?),
        "stream:offline" => (Tone::Offline, body(Kind::Offline, "", "")?),
        _ => return None,
      };
      let color = r.get("color").and_then(Value::as_str).and_then(crate::model::color::parse_hex);
      let mut l = Line::new(platform, &channel, "", color, tone, &what);
      l.user_id = user_id(platform, r.get("userId"));
      Some((at, l))
    })
    .collect();
  out.sort_by_key(|(t, _)| *t);
  out
}

pub fn clean(s: &str) -> Box<str> {
  crate::util::one_line(s, MAX_GAME).into()
}

// a stream's title as a row keeps it: one line, capped (twitch's own cap is 140)
const MAX_TITLE: usize = 140;
pub fn title(s: &str) -> Box<str> {
  crate::util::one_line(s, MAX_TITLE).into()
}

// what a viewer typed with a redeem (kick's `user_input`, the frame's `input`): the ext and the site cut it at 500
const MAX_TYPED: usize = 500;
fn typed_words(s: &str) -> Box<str> {
  crate::util::one_line(s, MAX_TYPED).into()
}

// a whole line the server worded (a poll, a prediction): cleaned and capped, longer than a game name
const MAX_WORDS: usize = 400;
pub fn words(s: &str) -> Box<str> {
  crate::util::blank(s).take(MAX_WORDS).collect::<String>().trim().into()
}

// lib/stream-event-text.js streamEventBody
fn body(kind: Kind, game: &str, prev: &str) -> Option<String> {
  match kind {
    Kind::Update if game.is_empty() || prev == game => None,
    Kind::Update => Some(f("chat2.stream.switched_to", &[("game", game)])),
    Kind::Online if game.is_empty() => Some(t("chat2.stream.went_live").into()),
    Kind::Online => Some(f("chat2.stream.went_live_game", &[("game", game)])),
    Kind::Offline => Some(t("chat2.stream.went_offline").into()),
  }
}

// a went-live or switch into the game it names, this close to it (either order), is the go-live's own echo
pub const START_ECHO_MS: i64 = 2 * 60_000;

// one went-live or switch line of a channel: when, which kind (true = went live), and its game in lowercase
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beat {
  pub at: i64,
  pub online: bool,
  pub game: Box<str>,
}

// the switches among one channel's `beats` (any order) that only echo a go-live: the same game, inside START_ECHO_MS,
// and no other went-live or switch between the two. the line the channel last announced already says that game, so a
// switch away and back, or into any other game, is never one. returns indexes into `beats`
pub fn echoed(beats: &[Beat]) -> Vec<usize> {
  (0..beats.len())
    .filter(|&i| {
      let sw = &beats[i];
      !sw.online
        && !sw.game.is_empty()
        && beats.iter().enumerate().any(|(j, live)| {
          let (lo, hi) = (live.at.min(sw.at), live.at.max(sw.at));
          live.online
            && live.game == sw.game
            && hi - lo <= START_ECHO_MS
            && !beats.iter().enumerate().any(|(k, b)| k != i && k != j && (lo..=hi).contains(&b.at))
        })
    })
    .collect()
}

type Key = (u8, Box<str>);

fn key(e: &Ev) -> Key {
  (e.platform as u8, e.channel.clone())
}

#[derive(Default)]
pub struct Gate {
  start: Option<i64>,
  went_live: HashSet<Key>,
  held: Vec<(i64, Ev)>,
  last_online: HashMap<Key, (Box<str>, i64)>,
  shown: HashMap<String, i64>,
  // a channel's last switch line and when: only the same words again is a repeat (a switch back is news)
  last_switch: HashMap<String, (String, i64)>,
}

impl Gate {
  fn line(&mut self, now: i64, e: &Ev, tone: Tone, what: &str) -> Option<Line> {
    let text = format!("[{}] ◆ {what}", e.channel);
    // same event within a minute is one line (several sources report the same thing). per platform: the same
    // words from another platform's channel are that platform's telling of it, which joins the row (joinrow.rs)
    let k = format!("{:?} {} {text}", e.platform, e.channel);
    if tone == Tone::Switch {
      // a switch is a repeat only of the channel's last switch: a switch back to the game it left a moment ago is news
      let sk = format!("{} {:?}", e.channel, e.platform);
      if self.last_switch.get(&sk).is_some_and(|(w, t)| w == what && now - t < DEDUPE_MS) {
        return None;
      }
      if self.last_switch.len() >= MAX_KEYS {
        self.last_switch.retain(|_, (_, t)| now - *t < DEDUPE_MS);
      }
      self.last_switch.insert(sk, (what.to_string(), now));
    } else if self.shown.get(&k).is_some_and(|t| now - t < DEDUPE_MS) {
      return None;
    }
    if self.shown.len() >= MAX_KEYS {
      self.shown.retain(|_, t| now - *t < DEDUPE_MS);
    }
    self.shown.insert(k, now);
    let mut l = Line::new(e.platform, &e.channel, "", e.color, tone, what);
    l.user_id = e.user_id.clone();
    // only a go-live carries the stream's title: a switch is the streamer and the game, whatever the frame held
    if tone == Tone::Online {
      l.title = e.title.clone();
    }
    Some(l)
  }

  // a channel's news that is not about the stream itself (`stream:raid`, `stream:sub-gift`, ext main.js
  // stream-event text): same dedupe, nothing held
  pub fn news(&mut self, now: i64, platform: Platform, channel: Box<str>, tone: Tone, what: &str) -> Option<Line> {
    let e = Ev {
      kind: Kind::Update,
      platform,
      channel,
      game: "".into(),
      prev_game: "".into(),
      title: "".into(),
      color: None,
      user_id: None,
      fresh: false,
    };
    self.line(now, &e, tone, what)
  }

  // `stream:redeem` (ext: `◆ redeemed "title" (cost)` under the redeemer's name). two people taking the
  // same reward are two lines
  pub fn redeem(&mut self, now: i64, platform: Platform, channel: Box<str>, v: &serde_json::Value) -> Option<Line> {
    let who = clean(v.get("user").and_then(serde_json::Value::as_str).unwrap_or(""));
    let title = clean(v.get("title").and_then(serde_json::Value::as_str).unwrap_or(""));
    if who.is_empty() || who.contains(' ') || title.is_empty() {
      return None;
    }
    let cost = v.get("cost").and_then(serde_json::Value::as_u64).unwrap_or(0).min(100_000_000);
    let mut what = if cost > 0 {
      f("chat2.stream.redeemed_cost", &[("title", &title), ("cost", &cost.to_string())])
    } else {
      f("chat2.stream.redeemed", &[("title", &title)])
    };
    // kick sends what the viewer typed only inside the redeem, never as a chat line: it follows the cost
    // (site redeemLine, ext main.js), the words only when they typed some
    let typed = typed_words(v.get("input").and_then(serde_json::Value::as_str).unwrap_or(""));
    if !typed.is_empty() {
      what = format!("{what}: {typed}");
    }
    let e = Ev {
      kind: Kind::Update,
      platform,
      channel,
      game: "".into(),
      prev_game: "".into(),
      title: "".into(),
      color: None,
      user_id: None,
      fresh: false,
    };
    let mut l = self.line(now, &e, Tone::Redeem, &format!("{what} · {who}"))?;
    l.name = who.clone();
    l.verb = format!("◆ {what}").into();
    l.text = format!("[{}] {who} ◆ {what}", l.channel).into();
    Some(l)
  }

  // the grace clock runs from launch, like the ext's content-script load. left to the first event it
  // would start late: the first go-live of a long session would count as "just connected" and vanish
  pub fn start(&mut self, now: i64) {
    self.start.get_or_insert(now);
  }

  pub fn event(&mut self, now: i64, e: Ev) -> Option<Line> {
    let start = *self.start.get_or_insert(now);
    let k = key(&e);
    match e.kind {
      Kind::Update => {
        body(Kind::Update, &e.game, &e.prev_game)?;
        // a switch into the game a go-live just named is that go-live's echo, whatever previous game it carries
        if self.last_online.get(&k).is_some_and(|(g, at)| g.eq_ignore_ascii_case(&e.game) && now - at <= ECHO_MS) {
          return None;
        }
        // a switch to another game moves the line the channel last announced: a later switch back is news, not an echo
        self.last_online.remove(&k);
        // every switch waits a moment for the go-live it may be the echo of (the go-live can come second, and the
        // server's previous game may be the last stream's): a first game (no previous) replaces what is held for
        // the channel, a switch from a known game replaces only the same game, so two real switches both show
        self.held.retain(|(_, h)| {
          key(h) != k || (!e.prev_game.is_empty() && !h.prev_game.is_empty() && !h.game.eq_ignore_ascii_case(&e.game))
        });
        if self.held.len() < MAX_KEYS {
          self.held.push((now + HOLD_MS, e));
        }
        None
      }
      Kind::Online => {
        self.held.retain(|(_, h)| !(key(h) == k && h.game.eq_ignore_ascii_case(&e.game)));
        if self.last_online.len() >= MAX_KEYS {
          self.last_online.clear();
        }
        self.last_online.insert(k.clone(), (e.game.clone(), now));
        // once per session per channel, and never inside the connect-snapshot window
        if self.went_live.contains(&k) {
          return None;
        }
        if self.went_live.len() >= MAX_KEYS {
          self.went_live.clear();
        }
        self.went_live.insert(k);
        if !e.fresh && now - start < GRACE_MS {
          return None;
        }
        let what = body(Kind::Online, &e.game, "")?;
        self.line(now, &e, Tone::Online, &what)
      }
      Kind::Offline => {
        self.held.retain(|(_, h)| key(h) != k);
        self.last_online.remove(&k);
        self.went_live.remove(&k);
        let what = body(Kind::Offline, "", "")?;
        self.line(now, &e, Tone::Offline, &what)
      }
    }
  }

  // held game switches whose twin never came
  pub fn due(&mut self, now: i64) -> Vec<Line> {
    let (ready, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held).into_iter().partition(|(at, _)| *at <= now);
    self.held = rest;
    ready
      .into_iter()
      .filter_map(|(_, e)| {
        let what = body(Kind::Update, &e.game, &e.prev_game)?;
        self.line(now, &e, Tone::Switch, &what)
      })
      .collect()
  }

  pub fn next_due(&self) -> Option<i64> {
    self.held.iter().map(|(at, _)| *at).min()
  }
}

// `stream:raid` / `stream:sub-gift` in the ext's words; hostile: names cleaned, counts bounded
pub fn news_text(v: &serde_json::Value, raid: bool) -> Option<String> {
  let count = |k: &str| v.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0).min(10_000_000);
  let name = |k: &str| clean(v.get(k).and_then(serde_json::Value::as_str).unwrap_or(""));
  if raid {
    let to = name("target");
    (!to.is_empty()).then(|| f("chat2.stream.raided", &[("to", &to), ("viewers", &count("viewers").to_string())]))
  } else {
    let who = name("user");
    (!who.is_empty()).then(|| f("chat2.stream.gifted", &[("who", &who), ("count", &count("count").to_string())]))
  }
}

// kick's `stream:raid-in {from, viewers}`: a channel raided this room
pub fn raid_in_text(v: &serde_json::Value) -> Option<String> {
  let from = clean(v.get("from").and_then(serde_json::Value::as_str).unwrap_or(""));
  let viewers = v.get("viewers").and_then(serde_json::Value::as_u64).unwrap_or(0).min(10_000_000);
  (!from.is_empty()).then(|| f("chat2.stream.raided_in", &[("from", &from), ("viewers", &viewers.to_string())]))
}

// `stream:hype-start` / `stream:hype-end {level}`: the train's level, at least 1 and bounded
pub fn hype_text(v: &serde_json::Value, ending: bool) -> String {
  let level = v.get("level").and_then(serde_json::Value::as_u64).unwrap_or(1).clamp(1, 1000);
  f(if ending { "chat2.stream.hype_end" } else { "chat2.stream.hype_start" }, &[("level", &level.to_string())])
}

// `stream:hype-progress {level, percent}`: where the train stands. level at least 1 and bounded, percent held to 0-100;
// a frame with no percent says nothing (the start line already said the level)
pub fn hype_standing_text(v: &serde_json::Value) -> Option<String> {
  let level = v.get("level").and_then(serde_json::Value::as_u64).unwrap_or(1).clamp(1, 1000);
  let percent = v.get("percent").and_then(serde_json::Value::as_u64).filter(|p| *p <= 100)?;
  Some(f("chat2.stream.hype_standing", &[("level", &level.to_string()), ("percent", &percent.to_string())]))
}

// `stream:shoutout {dir, user}`: `out` = the room sent its audience to `user`, `in` = `user` sent theirs here.
// hostile: the name is cleaned and bounded, any other direction says nothing
pub fn shout_text(v: &serde_json::Value) -> Option<String> {
  let who = clean(v.get("user").and_then(serde_json::Value::as_str).unwrap_or(""));
  if who.is_empty() {
    return None;
  }
  let key = match v.get("dir").and_then(serde_json::Value::as_str)? {
    "out" => "chat2.stream.shout_out",
    "in" => "chat2.stream.shout_in",
    _ => return None,
  };
  Some(f(key, &[("who", &who)]))
}

// `stream:sub {user}`: someone subscribed to the channel (the gifted ones come as `stream:sub-gift`)
pub fn sub_text(v: &serde_json::Value) -> Option<String> {
  let who = clean(v.get("user").and_then(serde_json::Value::as_str).unwrap_or(""));
  (!who.is_empty()).then(|| f("chat2.stream.subbed", &[("who", &who)]))
}

// ext handleMomentSpike text: "<ch> chat is exploding — N msgs/30s (usually ~B)"
pub fn moment_text(channel: &str, rate: f64, baseline: f64) -> Option<String> {
  let ok = |x: f64| x.is_finite() && (0.0..1e7).contains(&x);
  (ok(rate) && ok(baseline)).then(|| {
    f(
      "chat2.stream.exploding",
      &[("channel", channel), ("rate", &rate.round().to_string()), ("usual", &baseline.round().max(1.0).to_string())],
    )
  })
}

// one spike line per channel per 10 minutes (the server's own cooldown), bounded
#[derive(Default)]
pub struct Moments(HashMap<Key, i64>);

impl Moments {
  pub fn allow(&mut self, now: i64, platform: Platform, channel: &str) -> bool {
    let k = (platform as u8, Box::<str>::from(channel));
    if self.0.get(&k).is_some_and(|t| now - t < MOMENT_GAP_MS) {
      return false;
    }
    if self.0.len() >= 200 {
      self.0.retain(|_, t| now - *t < MOMENT_GAP_MS);
    }
    self.0.insert(k, now);
    true
  }
}

#[cfg(test)]
mod tests {
  use serde_json::json;

  #[test]
  fn the_same_words_from_two_platforms_are_two_tellings_not_one_repeat() {
    use super::*;
    let mut g = Gate::default();
    let said = |p| Ev {
      kind: Kind::Online,
      platform: p,
      channel: "peanut".into(),
      game: "Chat".into(),
      prev_game: "".into(),
      title: "".into(),
      color: None,
      user_id: None,
      fresh: true,
    };
    assert!(g.event(1000, said(Platform::Kick)).is_some());
    assert!(g.event(2000, said(Platform::Twitch)).is_some(), "the other platform's telling reaches the row");
    assert!(g.event(3000, said(Platform::Twitch)).is_none(), "the same platform's repeat is still one");
  }

  #[test]
  fn a_hype_standing_says_level_and_percent_and_a_shoutout_names_who() {
    assert_eq!(hype_standing_text(&json!({"level": 3, "percent": 62})).unwrap(), "hype train — level 3 · 62%");
    assert_eq!(
      hype_standing_text(&json!({"percent": 0})).unwrap(),
      "hype train — level 1 · 0%",
      "no level is the first"
    );
    assert_eq!(
      hype_standing_text(&json!({"level": u64::MAX, "percent": 100})).unwrap(),
      "hype train — level 1000 · 100%"
    );
    for bad in [
      json!({"level": 2}),
      json!({"level": 2, "percent": 101}),
      json!({"level": 2, "percent": "5"}),
      json!({"level": 2, "percent": -1}),
    ] {
      assert!(hype_standing_text(&bad).is_none(), "{bad}");
    }
    assert_eq!(shout_text(&json!({"dir": "out", "user": "Beta"})).unwrap(), "shoutout to Beta");
    assert_eq!(shout_text(&json!({"dir": "in", "user": "Gamma"})).unwrap(), "Gamma shouted us out");
    assert_eq!(shout_text(&json!({"dir": "out", "user": "a\nb"})).unwrap(), "shoutout to a b");
    for bad in [
      json!({"dir": "out"}),
      json!({"dir": "out", "user": " "}),
      json!({"dir": "up", "user": "x"}),
      json!({"user": "x"}),
    ] {
      assert!(shout_text(&bad).is_none(), "{bad}");
    }
  }

  #[test]
  fn a_hype_train_says_its_level_clamped() {
    use super::*;
    use serde_json::json;
    assert_eq!(hype_text(&json!({"level": 2}), false), "hype train — level 2");
    assert_eq!(hype_text(&json!({"level": 5}), true), "hype train ended — level 5");
    assert_eq!(hype_text(&json!({}), false), "hype train — level 1", "no level is the first");
    assert_eq!(hype_text(&json!({"level": 0}), false), "hype train — level 1");
    assert_eq!(hype_text(&json!({"level": u64::MAX}), true), "hype train ended — level 1000");
    assert_eq!(hype_text(&json!({"level": "9"}), false), "hype train — level 1", "a word is no level");
  }

  #[test]
  fn raids_and_gifts_read_like_the_ext_and_dedupe() {
    use super::*;
    use serde_json::json;
    let raid = news_text(&json!({"target": "zbra", "viewers": 120}), true).unwrap();
    assert_eq!(raid, "raided zbra with 120 viewers");
    assert_eq!(news_text(&json!({"user": "bob", "count": 5}), false).unwrap(), "bob gifted 5 subs");
    assert!(news_text(&json!({"user": "", "count": 5}), false).is_none());
    assert_eq!(news_text(&json!({"target": "z\nb", "viewers": -1}), true).unwrap(), "raided z b with 0 viewers");
    let mut g = Gate::default();
    let l = g.news(0, Platform::Twitch, "x_q".into(), Tone::Raid, &raid).unwrap();
    assert_eq!(
      (&*l.text, &*l.name, &*l.verb, l.tone),
      ("[x_q] ◆ raided zbra with 120 viewers", "x_q", "◆ raided zbra with 120 viewers", Tone::Raid)
    );
    assert!(g.news(1000, Platform::Twitch, "x_q".into(), Tone::Raid, &raid).is_none(), "one line a minute");
  }

  #[test]
  fn a_redeem_heads_with_the_redeemer() {
    use super::*;
    use serde_json::json;
    let mut g = Gate::default();
    let f = |who: &str| json!({"user": who, "title": "hydrate", "cost": 500});
    let l = g.redeem(0, Platform::Twitch, "x_q".into(), &f("Bob")).unwrap();
    assert_eq!(
      (&*l.name, &*l.person(), &*l.verb, l.tone),
      ("Bob", "bob", "◆ redeemed \"hydrate\" (500)", Tone::Redeem)
    );
    assert_eq!(&*l.text, "[x_q] Bob ◆ redeemed \"hydrate\" (500)");
    assert!(g.redeem(10, Platform::Twitch, "x_q".into(), &f("Amy")).is_some(), "another person, another line");
    assert!(g.redeem(20, Platform::Twitch, "x_q".into(), &f("Bob")).is_none(), "the same one twice is one");
    assert!(g.redeem(30, Platform::Twitch, "x_q".into(), &f("a b")).is_none());
    assert!(g.redeem(30, Platform::Twitch, "x_q".into(), &json!({"user": "c", "title": ""})).is_none());
  }

  // kick sends what the viewer typed with a redeem only inside the redeem frame: the site's redeemLine
  // puts it after the cost (`<user> redeemed <title> (<cost>): <input>`), the words only when they typed some
  #[test]
  fn a_redeem_carries_what_the_viewer_typed() {
    use super::*;
    use serde_json::json;
    let mut g = Gate::default();
    let v = json!({"user": "Bob", "title": "hydrate", "cost": 500, "input": "  drink up\n now "});
    let l = g.redeem(0, Platform::Kick, "x_q".into(), &v).unwrap();
    assert_eq!(&*l.verb, "◆ redeemed \"hydrate\" (500): drink up  now");
    assert_eq!(&*l.text, "[x_q] Bob ◆ redeemed \"hydrate\" (500): drink up  now");
    // no cost known: the words still follow the title
    let v = json!({"user": "Amy", "title": "hydrate", "input": "hi"});
    let l = g.redeem(1, Platform::Kick, "x_q".into(), &v).unwrap();
    assert_eq!(&*l.verb, "◆ redeemed \"hydrate\": hi");
    // nothing typed (empty, blank, missing, not a string): the line is the old one
    for (i, input) in [json!(""), json!("   \n "), json!(null), json!(7)].into_iter().enumerate() {
      let v = json!({"user": format!("u{i}"), "title": "hydrate", "cost": 5, "input": input});
      let l = g.redeem(2, Platform::Kick, "x_q".into(), &v).unwrap();
      assert_eq!(&*l.verb, "◆ redeemed \"hydrate\" (5)", "input {i}");
    }
    // hostile: cut at 500 characters on a character boundary
    let v = json!({"user": "Cy", "title": "t", "input": "é".repeat(900)});
    let l = g.redeem(3, Platform::Kick, "x_q".into(), &v).unwrap();
    assert_eq!(l.verb.chars().count(), "◆ redeemed \"t\": ".chars().count() + 500);
    // two typed texts on one reward are two lines; the same one again within a minute is one
    let a = json!({"user": "Di", "title": "t", "input": "one"});
    let b = json!({"user": "Di", "title": "t", "input": "two"});
    assert!(g.redeem(4, Platform::Kick, "x_q".into(), &a).is_some());
    assert!(g.redeem(5, Platform::Kick, "x_q".into(), &b).is_some());
    assert!(g.redeem(6, Platform::Kick, "x_q".into(), &a).is_none());
  }

  #[test]
  fn follow_colors_survive_hostile_frames() {
    use serde_json::json;
    let got = super::follow_colors(
      &json!({"colors": {"Knut": "#ff0000", "bad name": "#00ff00", "x": "nope", "y": 5, "": "#fff", "ok_1": "#8888ff"}}),
    );
    let mut got: Vec<_> = got.into_iter().map(|(k, c)| (k.to_string(), c)).collect();
    got.sort();
    assert_eq!(got, vec![("knut".to_string(), 0xff0000), ("ok_1".to_string(), 0x8888ff)]);
    for v in [json!({}), json!({"colors": []}), json!({"colors": "x"}), json!({"colors": null}), json!(7)] {
      assert!(super::follow_colors(&v).is_empty());
    }
    let big: serde_json::Map<String, serde_json::Value> =
      (0..5000).map(|i| (format!("u{i}"), json!("#ff0000"))).collect();
    assert_eq!(super::follow_colors(&json!({"colors": big})).len(), 2000);
  }

  use super::*;

  fn ev(kind: Kind, game: &str, prev: &str) -> Ev {
    Ev {
      kind,
      platform: Platform::Twitch,
      channel: "cyr".into(),
      game: game.into(),
      prev_game: prev.into(),
      title: "".into(),
      color: None,
      user_id: None,
      fresh: false,
    }
  }
  const T0: i64 = 1_000_000;
  const LATE: i64 = T0 + GRACE_MS + 1;

  #[test]
  fn go_live_pairs_with_its_starting_game() {
    let mut g = Gate::default();
    g.event(T0, ev(Kind::Offline, "", "")); // starts the clock
    // update (no previous game) is held; the online for the same game replaces it
    assert!(g.event(LATE, ev(Kind::Update, "Chess", "")).is_none());
    assert_eq!(g.next_due(), Some(LATE + HOLD_MS));
    let l = g.event(LATE + 10, ev(Kind::Online, "Chess", "")).unwrap();
    assert_eq!(&*l.text, "[cyr] ◆ went live — Chess");
    assert_eq!((&*l.name, &*l.verb, &*l.game), ("cyr", "◆ went live — ", "Chess"), "drawn in three parts");
    assert_eq!(l.tone, Tone::Online);
    assert!(g.due(LATE + 5000).is_empty());
    // an update echoing the go-live right after is dropped
    assert!(g.event(LATE + 20, ev(Kind::Update, "Chess", "")).is_none());
    assert!(g.next_due().is_none());
  }

  #[test]
  fn first_go_live_of_a_long_session_shows() {
    let mut g = Gate::default();
    g.start(T0);
    // nothing for ten minutes, then riotgames goes live: that is the first event, and it must show
    let l = g.event(T0 + 600_000, ev(Kind::Online, "Valorant", "")).unwrap();
    assert_eq!(&*l.text, "[cyr] ◆ went live — Valorant");
    // inside the first 90s it is still the connect snapshot
    let mut early = Gate::default();
    early.start(T0);
    assert!(early.event(T0 + 30_000, ev(Kind::Online, "Valorant", "")).is_none());
  }

  #[test]
  fn lone_first_game_and_real_switch_show_after_the_hold() {
    let mut g = Gate::default();
    g.event(T0, ev(Kind::Offline, "", ""));
    assert!(g.event(LATE, ev(Kind::Update, "Chess", "")).is_none());
    assert!(g.due(LATE + 1999).is_empty());
    let l = g.due(LATE + 2000);
    assert_eq!(&*l[0].text, "[cyr] ◆ switched — Chess");
    assert_eq!(l[0].tone, Tone::Switch);
    // a real switch waits the same moment for a go-live it could be the echo of, and then shows
    assert!(g.event(LATE + 100_000, ev(Kind::Update, "Go", "Chess")).is_none());
    let l = g.due(LATE + 100_000 + HOLD_MS);
    assert_eq!(&*l[0].text, "[cyr] ◆ switched — Go");
    // same game as before = nothing to say
    assert!(g.event(LATE + 200_000, ev(Kind::Update, "Go", "Go")).is_none());
    assert!(g.event(LATE + 200_000, ev(Kind::Update, "", "Go")).is_none());
    assert!(g.next_due().is_none());
  }

  // itsaident 12-31: a stream start told as a switch (the server's previous game was the last stream's) and a go-live,
  // both for the one game: the go-live is the only line, whichever comes first
  #[test]
  fn a_switch_into_the_go_live_game_is_one_line_with_the_go_live_either_way() {
    let mut g = Gate::default();
    g.start(T0);
    assert!(g.event(LATE, ev(Kind::Update, "Just Chatting", "Valorant")).is_none(), "held for its twin");
    let l = g.event(LATE + 300, ev(Kind::Online, "just chatting", "")).unwrap();
    assert_eq!(&*l.text, "[cyr] ◆ went live — just chatting");
    assert!(g.due(LATE + 10_000).is_empty(), "the switch was the go-live's echo: it never shows");
    // the other way round: the go-live first, the switch after it (its previous game stale)
    let mut h = Gate::default();
    h.start(T0);
    assert!(h.event(LATE, ev(Kind::Online, "Just Chatting", "")).is_some());
    assert!(h.event(LATE + 400, ev(Kind::Update, "Just Chatting", "Valorant")).is_none());
    assert!(h.due(LATE + 10_000).is_empty());
    assert!(h.next_due().is_none());
  }

  #[test]
  fn a_real_switch_is_never_hidden_by_a_go_live() {
    let mut g = Gate::default();
    g.start(T0);
    assert!(g.event(LATE, ev(Kind::Online, "Just Chatting", "")).is_some());
    // another game, soon after: its own line
    assert!(g.event(LATE + 500, ev(Kind::Update, "Elden Ring", "Just Chatting")).is_none());
    assert_eq!(&*g.due(LATE + 500 + HOLD_MS)[0].text, "[cyr] ◆ switched — Elden Ring");
    // two real switches inside one hold: both show, in order
    assert!(g.event(LATE + 60_000, ev(Kind::Update, "Chess", "Elden Ring")).is_none());
    assert!(g.event(LATE + 60_500, ev(Kind::Update, "Go", "Chess")).is_none());
    let both: Vec<_> = g.due(LATE + 70_000).into_iter().map(|l| l.text.to_string()).collect();
    assert_eq!(both, ["[cyr] ◆ switched — Chess", "[cyr] ◆ switched — Go"]);
    // the go-live's game, after another game: a switch back, not an echo (the go-live is older than the echo window)
    assert!(g.event(LATE + 300_000, ev(Kind::Update, "Just Chatting", "Go")).is_none());
    assert_eq!(&*g.due(LATE + 310_000)[0].text, "[cyr] ◆ switched — Just Chatting");
  }

  fn beat(at: i64, online: bool, game: &str) -> Beat {
    Beat { at, online, game: game.to_lowercase().into() }
  }

  #[test]
  fn a_switch_beside_its_go_live_is_the_echo_in_either_order_and_only_then() {
    assert_eq!(echoed(&[beat(0, true, "Just Chatting"), beat(1500, false, "just chatting")]), [1]);
    assert_eq!(echoed(&[beat(1500, false, "Just Chatting"), beat(0, true, "Just Chatting")]), [0]);
    // another game, past the window, a go-live that named no game: a real switch
    assert!(echoed(&[beat(0, true, "Just Chatting"), beat(1500, false, "Elden Ring")]).is_empty());
    assert!(echoed(&[beat(0, true, "Just Chatting"), beat(START_ECHO_MS + 1, false, "Just Chatting")]).is_empty());
    assert!(echoed(&[beat(0, true, ""), beat(10, false, "Just Chatting")]).is_empty());
    // away and back: the back-to-it switch has another line between it and the go-live
    let rows =
      [beat(0, true, "Just Chatting"), beat(30_000, false, "Elden Ring"), beat(60_000, false, "Just Chatting")];
    assert!(echoed(&rows).is_empty());
    assert!(echoed(&[]).is_empty());
  }

  #[test]
  fn a_go_live_keeps_the_streams_title_and_a_switch_never_does() {
    let mut g = Gate::default();
    let mut switch = ev(Kind::Update, "Go", "Chess");
    switch.title = "opening theory".into();
    assert!(g.event(LATE, switch).is_none(), "a switch waits a moment for a go-live it may echo");
    assert_eq!(&*g.due(LATE + HOLD_MS)[0].title, "");
    // the held first-game switch drops it too
    let mut first = ev(Kind::Update, "Chess", "");
    first.channel = "x_q".into();
    first.title = "opening theory".into();
    assert!(g.event(LATE + 1000, first).is_none());
    assert_eq!(&*g.due(LATE + 4000)[0].title, "");
    let mut live = ev(Kind::Online, "Go", "");
    live.channel = "y_q".into();
    live.title = "rated blitz".into();
    assert_eq!(&*g.event(LATE + 300_000, live).unwrap().title, "rated blitz");
  }

  #[test]
  fn online_waits_out_the_grace_and_shows_once_per_session() {
    let mut g = Gate::default();
    // the connect-time snapshot
    assert!(g.event(T0, ev(Kind::Online, "Chess", "")).is_none());
    // later re-broadcast of the same go-live: already seen this session
    assert!(g.event(LATE, ev(Kind::Online, "Chess", "")).is_none());
    // a real offline then a real go-live shows again
    assert!(g.event(LATE + 1000, ev(Kind::Offline, "", "")).is_some());
    let l = g.event(LATE + 200_000, ev(Kind::Online, "", "")).unwrap();
    assert_eq!(&*l.text, "[cyr] ◆ went live");
    // a fresh channel after the grace shows at once
    let mut other = ev(Kind::Online, "Go", "");
    other.channel = "x_q".into();
    assert!(g.event(LATE + 300_000, other).is_some());
  }

  #[test]
  fn identical_lines_dedupe_for_a_minute() {
    let mut g = Gate::default();
    g.event(T0, ev(Kind::Offline, "", ""));
    assert!(g.event(LATE, ev(Kind::Offline, "", "")).is_some());
    assert!(g.event(LATE + 1000, ev(Kind::Offline, "", "")).is_none());
    assert!(g.event(LATE + 61_000, ev(Kind::Offline, "", "")).is_some());
  }

  #[test]
  fn moments_text_and_cooldown() {
    assert_eq!(moment_text("cyr", 120.4, 0.2).as_deref(), Some("cyr chat is exploding — 120 msgs/30s (usually ~1)"));
    assert!(moment_text("cyr", f64::NAN, 3.0).is_none());
    assert!(moment_text("cyr", 1e12, 3.0).is_none());
    let mut m = Moments::default();
    assert!(m.allow(0, Platform::Twitch, "cyr"));
    assert!(!m.allow(MOMENT_GAP_MS - 1, Platform::Twitch, "cyr"));
    assert!(m.allow(0, Platform::Kick, "cyr"));
    assert!(m.allow(MOMENT_GAP_MS, Platform::Twitch, "cyr"));
  }

  #[test]
  fn a_followed_go_live_is_not_held_by_the_connect_window_but_still_says_it_once() {
    let mut g = Gate::default();
    g.start(T0);
    // a tabbed room's go-live inside the window: the snapshot, dropped
    assert!(g.event(T0 + 1, ev(Kind::Online, "chess", "")).is_none());
    let mut f = ev(Kind::Online, "art", "");
    f.channel = "other".into();
    f.fresh = true;
    assert!(g.event(T0 + 2, f.clone()).is_some(), "followed: heatsync vetted it, it shows");
    assert!(g.event(LATE, f).is_none(), "once a session");
  }
}
