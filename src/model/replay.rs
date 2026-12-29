// a twitch vod's chat, played against a clock of our own (the site's client/replay: buffer.js, clock.js,
// view.js). the vod's facts come from heatsync's helix proxy, the lines from its archive in five-minute
// buckets. this is the pure half: the parse of what was typed and what the server said, the clock and which
// lines belong on screen. net/replay.rs asks, app/replay.rs draws. every byte of an answer is hostile
use std::collections::BTreeMap;

use serde_json::Value;

use super::ident;
use super::message::{Extra, Kind, Message, Notice, Platform, flag};
use crate::emotes::resolve::words;
use crate::i18n::{f, t};
use crate::images::url::allowed;
use crate::model::color;
use crate::util::clamp;
use crate::util::time::{parse_iso, utc_iso};

pub const BUCKET_MS: i64 = 5 * 60_000;
// lines shown at once after a jump, and kept in the view
pub const CATCH_UP: usize = 50;
pub const CAP: usize = 500;
pub const SPEEDS: [f64; 4] = [0.5, 1.0, 2.0, 4.0];
const PREFETCH_MS: i64 = 90_000;
const KEEP: usize = 6;
// how far back a jump looks for its lines
const LOOKBACK: i64 = 3;
const RETRY_MS: [i64; 3] = [3_000, 8_000, 20_000];
// the server's own cap on a bucket's lines
const MAX_LINES: usize = 6000;
const MAX_EVENTS: usize = 500;
const MAX_TEXT: usize = 2000;
const MAX_NAME: usize = 100;
const MAX_BADGES: usize = 20;
const MAX_REFS: usize = 50;
// twitch caps a broadcast at 48h
const MAX_DURATION_S: i64 = 7 * 24 * 3600;

// `h:mm:ss`, `m:ss`, bare seconds, or twitch's own `1h2m3s` → seconds
pub fn offset(s: &str) -> Option<i64> {
  let s = s.trim();
  if s.is_empty() || s.len() > 16 {
    return None;
  }
  let num = |p: &str| {
    (!p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<i64>().ok())?
  };
  if s.ends_with(['h', 'm', 's']) {
    let (mut total, mut from, mut last) = (0, 0, i64::MAX);
    for (i, c) in s.char_indices().filter(|(_, c)| !c.is_ascii_digit()) {
      let unit = match c {
        'h' => 3600,
        'm' => 60,
        's' => 1,
        _ => return None,
      };
      if unit >= last {
        return None;
      }
      total += num(&s[from..i])? * unit;
      (from, last) = (i + 1, unit);
    }
    return (from == s.len()).then_some(total);
  }
  let parts: Vec<&str> = s.split(':').collect();
  if parts.len() > 3 {
    return None;
  }
  parts.iter().try_fold(0, |a, p| Some(a * 60 + num(p)?))
}

pub fn clock_text(ms: i64) -> String {
  let s = ms.max(0) / 1000;
  let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
  if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

// `123456`, `v123456` or a twitch.tv/videos link → the vod's id, and where in it to start (the link's `?t=`)
pub fn vod_ref(text: &str) -> Option<(Box<str>, Option<i64>)> {
  let text = text.trim();
  let id =
    |s: &str| (!s.is_empty() && s.len() <= 15 && s.bytes().all(|b| b.is_ascii_digit())).then(|| Box::<str>::from(s));
  if let Some(v) = id(text.strip_prefix('v').unwrap_or(text)) {
    return Some((v, None));
  }
  let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
  let rest = rest.strip_prefix("www.").or_else(|| rest.strip_prefix("m.")).unwrap_or(rest);
  let rest = rest.strip_prefix("twitch.tv/videos/")?;
  let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
  let query = rest.split_once('?').map_or("", |(_, q)| q.split('#').next().unwrap_or(""));
  let at = query.split('&').find_map(|kv| kv.strip_prefix("t=")).and_then(offset);
  Some((id(&rest[..end])?, at))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vod {
  pub id: Box<str>,
  pub channel: Box<str>,
  // unix ms of the video's first frame
  pub start: i64,
  pub duration: i64,
  // a past broadcast: highlights and uploads have no chat of their own
  pub broadcast: bool,
}

pub fn parse_vod(v: &Value, id: &str) -> Option<Vod> {
  let s = |k: &str| v.get(k).and_then(Value::as_str);
  let channel = s("channel_login").or_else(|| s("channel"))?.to_ascii_lowercase();
  let start = s("created_at").or_else(|| s("started_at")).and_then(parse_iso).filter(|t| *t > 0)?;
  let secs = v.get("duration_seconds").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_DURATION_S);
  Some(Vod {
    id: id.into(),
    channel: ident::twitch_room(&channel).then(|| channel.into())?,
    start,
    duration: secs * 1000,
    broadcast: !matches!(s("type"), Some("highlight" | "upload")),
  })
}

pub fn bucket_start(ms: i64) -> i64 {
  ms.div_euclid(BUCKET_MS) * BUCKET_MS
}

// GET /api/replay/twitch/<channel>/<2026-12-22T15:40Z>
pub fn bucket_path(channel: &str, bucket: i64) -> String {
  let iso = utc_iso(bucket);
  format!("/api/replay/twitch/{channel}/{}Z", &iso[..16])
}

#[derive(Clone, Debug, Default)]
pub struct Bucket {
  // oldest first
  pub lines: Vec<Message>,
  // the archive kept something of this channel that day
  pub saved: bool,
}

fn text(v: Option<&Value>) -> Option<&str> {
  v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

// the stamp at the head of a line: where in the video it was said
fn stamped(m: &mut Message, vod_start: i64) {
  let at = clock_text(m.ts - vod_start);
  if m.kind == Kind::System {
    m.body = format!("{at} {}", m.body).into();
  } else {
    m.x.get_or_insert_with(Default::default).head =
      Box::new([super::message::Seg { text: format!("{at} ").into(), ink: crate::ui::theme::dim(), bold: false }]);
  }
}

// one wire line: [t_ms, user, display, color, badges, text, emote_refs, reply_to, flags, id]
fn line(r: &Value, channel: &str) -> Option<Message> {
  let r = r.as_array()?;
  let ts = r.first()?.as_i64().filter(|t| *t > 0)?;
  let login = text(r.get(1)).filter(|l| l.len() <= MAX_NAME)?;
  let body = clamp(text(r.get(5))?, MAX_TEXT);
  let (body, kind) = match body.strip_prefix("\u{1}ACTION ") {
    Some(b) => (b.trim_end_matches('\u{1}'), Kind::Action),
    None => (body, Kind::Chat),
  };
  let badges = r.get(4).and_then(Value::as_array).into_iter().flatten().take(MAX_BADGES);
  let badges = badges
    .filter_map(|b| Some((clamp(text(b.get("name"))?, 64).into(), clamp(text(b.get("version"))?, 64).into())))
    .collect();
  // twitch's own emotes, as they were said: word → picture. everything else is the emote law's
  let mut emotes = Vec::new();
  if let Some(refs) = r.get(6).and_then(|v| v.get("twitch")).and_then(Value::as_object) {
    for (a, b, word) in words(body) {
      if emotes.len() >= MAX_REFS {
        break;
      }
      if let Some(url) = text(refs.get(word)).filter(|u| allowed(u) && !crate::heatsync::inventory_url(u)) {
        emotes.push((a as u32..b as u32, Box::<str>::from(url)));
      }
    }
  }
  // the archive's bits (server lib/archive-flags.ts): first line, highlighted, redeemed
  let bits = r.get(8).and_then(Value::as_u64).unwrap_or(0);
  let mut flags = 0;
  if bits & 1 != 0 {
    flags |= flag::FIRST;
  }
  if bits & 6 != 0 {
    flags |= flag::HIGHLIGHTED;
  }
  Some(Message {
    id: clamp(text(r.get(9)).unwrap_or(""), MAX_NAME).into(),
    ts,
    platform: Platform::Twitch,
    kind,
    flags,
    login: login.into(),
    user_id: "".into(),
    nick: clamp(text(r.get(2)).unwrap_or(login), MAX_NAME).into(),
    color: text(r.get(3)).and_then(color::parse_hex).unwrap_or_else(|| color::heatsync_for(login)),
    body: body.into(),
    emotes: emotes.into(),
    hs: Box::default(),
    badges,
    reply_to: None,
    reply_text: None,
    system: None,
    x: Some(Box::new(Extra { chan: channel.into(), ..Extra::default() })),
  })
}

// one wire event: [t_ms, kind, actor, shown, text, message, amount]
fn event(e: &Value) -> Option<Message> {
  let e = e.as_array()?;
  let ts = e.first()?.as_i64().filter(|t| *t > 0)?;
  let kind = text(e.get(1))?;
  let shown = clamp(text(e.get(3)).or_else(|| text(e.get(2))).unwrap_or(""), MAX_NAME);
  let words = clamp(text(e.get(4))?, MAX_TEXT);
  let notice = match kind {
    "redeem" => Notice::Redeem,
    "raid" => Notice::Raid,
    "announcement" => Notice::Announce,
    "kicks" => Notice::Bits,
    "milestone" => Notice::Milestone,
    _ => Notice::Sub,
  };
  let mut said = match notice {
    Notice::Redeem => {
      let cost = e.get(6).and_then(Value::as_u64).filter(|n| *n > 0).map(|n| format!(" ({n})")).unwrap_or_default();
      format!("{}{cost}", f("app.vod.redeem", &[("name", shown), ("what", words)]))
    }
    _ => words.to_owned(),
  };
  if let Some(extra) = text(e.get(5)) {
    said.push_str(" — ");
    said.push_str(clamp(extra, MAX_TEXT));
  }
  let mut m = Message::system(ts, Platform::Twitch, said);
  m.extra().notice = notice;
  Some(m)
}

// None = the archive could not be read just now (or an answer we do not know): asked again, never "no chat"
pub fn parse_bucket(v: &Value, channel: &str, vod_start: i64) -> Option<Bucket> {
  if v.get("v").and_then(Value::as_u64) != Some(1) || v.get("unavailable").and_then(Value::as_bool) == Some(true) {
    return None;
  }
  let rows = v.get("lines")?.as_array()?;
  let mut lines: Vec<Message> = rows.iter().take(MAX_LINES).filter_map(|r| line(r, channel)).collect();
  let events = v.get("events").and_then(Value::as_array).into_iter().flatten().take(MAX_EVENTS);
  lines.extend(events.filter_map(event));
  lines.sort_by_key(|m| m.ts);
  for m in &mut lines {
    stamped(m, vod_start);
  }
  let saved = v.get("saved").and_then(|s| s.get("day")).and_then(Value::as_bool) == Some(true);
  Some(Bucket { lines, saved })
}

// what a tick asks of the app
#[derive(Debug, Default)]
pub struct Step {
  // buckets to ask for
  pub ask: Vec<i64>,
  // Some = the screen is drawn again with these (a jump)
  pub reset: Option<Vec<Message>>,
  // lines the clock just crossed
  pub append: Vec<Message>,
}

pub struct Replay {
  pub vod: Vod,
  // ms into the video
  pos: i64,
  // the wall time `pos` was true at, while playing
  at: Option<i64>,
  speed: usize,
  // the wall ms drawn up to; None = draw from scratch
  cursor: Option<i64>,
  loaded: BTreeMap<i64, Bucket>,
  asked: Vec<i64>,
  failed: BTreeMap<i64, (usize, i64)>,
}

impl Replay {
  pub fn new(vod: Vod, at_s: i64, now: i64) -> Self {
    let pos = at_s.saturating_mul(1000).clamp(0, vod.duration.max(0));
    Replay {
      vod,
      pos,
      at: Some(now),
      speed: 1,
      cursor: None,
      loaded: BTreeMap::new(),
      asked: Vec::new(),
      failed: BTreeMap::new(),
    }
  }

  pub fn playing(&self) -> bool {
    self.at.is_some()
  }

  pub fn rate(&self) -> f64 {
    SPEEDS[self.speed]
  }

  pub fn pos(&self, now: i64) -> i64 {
    let run = self.at.map_or(0, |a| ((now - a).max(0) as f64 * self.rate()) as i64);
    (self.pos + run).min(self.vod.duration)
  }

  // the clock is read before anything that changes how it runs
  fn settle(&mut self, now: i64) {
    self.pos = self.pos(now);
    if self.at.is_some() {
      self.at = Some(now);
    }
  }

  pub fn toggle(&mut self, now: i64) {
    self.settle(now);
    self.at = match self.at {
      Some(_) => None,
      None => {
        // play at the end starts over
        if self.pos >= self.vod.duration {
          self.pos = 0;
          self.cursor = None;
        }
        Some(now)
      }
    };
  }

  pub fn seek_to(&mut self, ms: i64, now: i64) {
    self.settle(now);
    self.pos = ms.clamp(0, self.vod.duration);
    self.cursor = None;
  }

  pub fn seek_by(&mut self, ms: i64, now: i64) {
    let to = self.pos(now).saturating_add(ms);
    self.seek_to(to, now);
  }

  // [ and ]: one step slower or faster
  pub fn speed_by(&mut self, by: i32, now: i64) {
    self.settle(now);
    self.speed = (self.speed as i32 + by).clamp(0, SPEEDS.len() as i32 - 1) as usize;
  }

  pub fn landed(&mut self, bucket: i64, res: Option<Bucket>, now: i64) {
    self.asked.retain(|b| *b != bucket);
    match res {
      Some(b) => {
        self.failed.remove(&bucket);
        self.loaded.insert(bucket, b);
        let here = bucket_start(self.vod.start + self.pos(now));
        while self.loaded.len() > KEEP {
          let far = self.loaded.keys().copied().max_by_key(|k| (k - here).abs());
          far.and_then(|k| self.loaded.remove(&k));
        }
      }
      None => {
        let n = self.failed.get(&bucket).map_or(0, |f| f.0);
        self.failed.insert(bucket, (n + 1, now + RETRY_MS[n.min(RETRY_MS.len() - 1)]));
      }
    }
  }

  // why the part under the clock shows nothing: not read, or never kept
  pub fn note(&self, now: i64) -> Option<&'static str> {
    let b = bucket_start(self.vod.start + self.pos(now));
    match self.loaded.get(&b) {
      Some(k) if !k.saved => Some(t("app.vod.none")),
      Some(_) => None,
      None if self.failed.contains_key(&b) => Some(t("app.vod.unread")),
      None => Some(t("app.vod.loading")),
    }
  }

  fn want(&mut self, bucket: i64, now: i64, out: &mut Vec<i64>) {
    let waits = self.failed.get(&bucket).is_some_and(|f| now < f.1);
    if !self.loaded.contains_key(&bucket) && !self.asked.contains(&bucket) && !waits {
      self.asked.push(bucket);
      out.push(bucket);
    }
  }

  // the last lines at or before `wall`; Err = the earlier bucket to read first
  fn before(&self, wall: i64) -> Result<Vec<Message>, i64> {
    let mut out: Vec<&Message> = Vec::new();
    let mut b = bucket_start(wall);
    for _ in 0..LOOKBACK {
      let Some(k) = self.loaded.get(&b) else {
        if self.failed.contains_key(&b) {
          break;
        }
        return Err(b);
      };
      out.extend(k.lines.iter().rev().filter(|m| m.ts <= wall).take(CATCH_UP - out.len()));
      b -= BUCKET_MS;
      if out.len() >= CATCH_UP || b + BUCKET_MS <= self.vod.start {
        break;
      }
    }
    Ok(out.into_iter().rev().cloned().collect())
  }

  pub fn tick(&mut self, now: i64) -> Step {
    let mut step = Step::default();
    let pos = self.pos(now);
    if self.at.is_some() && pos >= self.vod.duration {
      (self.pos, self.at) = (pos, None);
    }
    let wall = self.vod.start + pos;
    let here = bucket_start(wall);
    self.want(here, now, &mut step.ask);
    if here + BUCKET_MS - wall < PREFETCH_MS && here + BUCKET_MS < self.vod.start + self.vod.duration {
      self.want(here + BUCKET_MS, now, &mut step.ask);
    }
    // a move past two buckets is a jump, whoever made it (a slept laptop)
    match self.cursor.filter(|c| *c <= wall && wall - c <= 2 * BUCKET_MS) {
      None => {
        if self.loaded.contains_key(&here) {
          match self.before(wall) {
            Ok(lines) => (self.cursor, step.reset) = (Some(wall), Some(lines)),
            Err(b) => self.want(b, now, &mut step.ask),
          }
        }
      }
      Some(from) => {
        // never past a bucket that is not here: its lines would be skipped
        let mut upto = from;
        let mut b = bucket_start(from);
        while b <= wall {
          let Some(k) = self.loaded.get(&b) else {
            self.want(b, now, &mut step.ask);
            break;
          };
          upto = wall.min(b + BUCKET_MS - 1);
          step.append.extend(k.lines.iter().filter(|m| m.ts > from && m.ts <= upto).cloned());
          b += BUCKET_MS;
        }
        self.cursor = Some(upto.max(from));
      }
    }
    step
  }
}

#[cfg(test)]
mod tests;
