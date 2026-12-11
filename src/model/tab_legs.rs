// the channels a chat tab holds, one rule for every app (shared/tab-legs.ts, vendored as tab-legs.vectors.json). a
// tab has primary legs (the synced entry's `twitch`, `kick`, `youtube`) and may carry `more`: an ordered array of
// extra legs, each an object with exactly one key of twitch | kick | youtube valued like that platform's primary
// (`{"twitch": "xqc"}`). a tab is at most MAX_LEGS legs in all and at most MAX_YOUTUBE_LEGS of them youtube. an extra
// is always asked for by a person: it is never guessed, healed or judged. in a /m/ link the extras follow the
// primaries as `t2:<login>`, `k2:<slug>`, `y2:<id>`; a parser that only knows t, k and y skips the codes it does not
// know, so an old client opens the same link as the tab's primaries
use serde_json::{Map, Value};

use super::message::Platform;

pub const MAX_LEGS: usize = 6;
pub const MAX_YOUTUBE_LEGS: usize = 2;

const ORDER: [Platform; 3] = [Platform::Twitch, Platform::Kick, Platform::Youtube];

// one leg as the entry holds it: its platform, what two legs are compared by (`twitch:xqc`), the value as stored
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
  pub platform: Platform,
  pub key: String,
  pub value: String,
}

fn word(s: &str, max: usize, extra: &[u8]) -> bool {
  (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || extra.contains(&b))
}

fn is_channel_id(s: &str) -> bool {
  super::ident::yt_channel_id(s)
}

// the shapes a leg may take, per platform: the sync check on a primary, and on an extra
pub fn value_ok(platform: Platform, v: &str) -> bool {
  match platform {
    Platform::Twitch => word(v, 30, b""),
    Platform::Kick => word(v, 30, b"-"),
    Platform::Youtube => {
      let bare = word(v.strip_prefix('@').unwrap_or(v), 100, b".-");
      let url = v.get(..8).filter(|h| h.eq_ignore_ascii_case("https://")).map(|_| &v[8..]).is_some_and(|rest| {
        let low = rest.to_ascii_lowercase();
        let low = low.strip_prefix("www.").or_else(|| low.strip_prefix("m.")).unwrap_or(&low);
        let host_len = ["youtube.com/", "youtu.be/"].iter().find(|h| low.starts_with(**h)).map(|h| h.len());
        host_len.is_some_and(|n| (1..=300).contains(&(low.len() - n)) && !low[n..].contains(char::is_whitespace))
      });
      bare || url
    }
  }
}

// what a youtube leg points at, for telling two apart: the @handle lowercased, a channel id as is (it is case
// sensitive), anything else the url itself. a pasted handle, a bare handle, a `/@handle/live` url and a share link's
// `y:handle` are one channel
pub fn yt_key(v: &str) -> String {
  let s = v.trim();
  if s.is_empty() {
    return String::new();
  }
  if is_channel_id(s) {
    return s.into();
  }
  if let Some(i) = s.find('@') {
    let h: String = s[i + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || "_.-".contains(*c)).collect();
    if !h.is_empty() {
      return format!("@{}", h.to_ascii_lowercase());
    }
  }
  if let Some(i) = s.find("/channel/") {
    let id: String = s[i + 9..].chars().take(24).collect();
    let after = s[i + 9..].chars().nth(24);
    if is_channel_id(&id) && after.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
      return id;
    }
  }
  if s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)) {
    return format!("@{}", s.to_ascii_lowercase());
  }
  s.into()
}

// `platform:normalized`: logins lowercased, youtube by yt_key. empty when there is nothing to compare
pub fn leg_key(platform: Platform, value: &str) -> String {
  let norm = if platform == Platform::Youtube { yt_key(value) } else { value.trim().to_ascii_lowercase() };
  if norm.is_empty() { String::new() } else { format!("{}:{norm}", platform.name()) }
}

// the extra legs of a `more` that is probably an array, as written, malformed items already gone
fn more_items(more: Option<&Value>) -> Vec<(Platform, String)> {
  let Some(items) = more.and_then(Value::as_array) else { return Vec::new() };
  let mut out = Vec::new();
  for item in items {
    let Some(o) = item.as_object().filter(|o| o.len() == 1) else { continue };
    let (k, v) = o.iter().next().expect("one key");
    let (Some(platform), Some(raw)) = (Platform::from_name(k).filter(|_| k != "yt"), v.as_str()) else { continue };
    let value = raw.trim();
    if value_ok(platform, value) {
      out.push((platform, value.to_owned()));
    }
  }
  out
}

fn collect(entry: &Value) -> (Vec<Leg>, usize) {
  entry.as_object().map_or((Vec::new(), 0), collect_map)
}

fn collect_map(entry: &Map<String, Value>) -> (Vec<Leg>, usize) {
  let mut legs: Vec<Leg> = Vec::new();
  let mut youtube = 0;
  let mut take = |legs: &mut Vec<Leg>, platform: Platform, raw: &str| {
    let value = raw.trim();
    if legs.len() >= MAX_LEGS || !value_ok(platform, value) {
      return;
    }
    let key = leg_key(platform, value);
    if legs.iter().any(|l| l.key == key) || (platform == Platform::Youtube && youtube >= MAX_YOUTUBE_LEGS) {
      return;
    }
    if platform == Platform::Youtube {
      youtube += 1;
    }
    legs.push(Leg { platform, key, value: value.to_owned() });
  };
  for p in ORDER {
    if let Some(raw) = entry.get(p.name()).and_then(Value::as_str) {
      take(&mut legs, p, raw);
    }
  }
  let primaries = legs.len();
  for (p, v) in more_items(entry.get("more")) {
    take(&mut legs, p, &v);
  }
  (legs, primaries)
}

// every leg of a tab, in order: the primaries (twitch, kick, youtube), then `more` as written. an extra that repeats
// a primary or an earlier extra, a malformed item and anything past the caps is left out
#[cfg(test)]
pub fn legs_of(entry: &Value) -> Vec<Leg> {
  collect(entry).0
}

// the extra legs of a tab only (what `more` keeps)
pub fn extras_of(entry: &Value) -> Vec<Leg> {
  let (mut legs, primaries) = collect(entry);
  legs.split_off(primaries)
}

// `legs_of` for an entry already held as a map (no copy)
pub fn legs_of_map(entry: &Map<String, Value>) -> Vec<Leg> {
  collect_map(entry).0
}

// `extras_of` for an entry already held as a map
pub fn extras_of_map(entry: &Map<String, Value>) -> Vec<Leg> {
  let (mut legs, primaries) = collect_map(entry);
  legs.split_off(primaries)
}

// the canonical `more` for a writer: the extra legs legs_of keeps, as `{platform: value}` items, logins lowercased.
// always an array: `[]` is how a tab says it has none (an entry without the key is an older client's)
pub fn clean_more(entry: &Value) -> Vec<Value> {
  extras_of(entry)
    .into_iter()
    .map(|l| {
      let v = if l.platform == Platform::Youtube { l.value } else { l.value.to_ascii_lowercase() };
      serde_json::json!({ l.platform.name(): v })
    })
    .collect()
}

// ---- the /m/ link form ----

// the platform a link code names when it is an extra's (`t2`..`t9`), else None (`t`, `k`, `y` and the unknown are not)
pub fn extra_code_platform(code: &str) -> Option<Platform> {
  let b = code.as_bytes();
  match b {
    [c @ (b't' | b'k' | b'y'), d @ b'2'..=b'9'] => {
      let _ = d;
      Some(match c {
        b't' => Platform::Twitch,
        b'k' => Platform::Kick,
        _ => Platform::Youtube,
      })
    }
    _ => None,
  }
}

fn code_of(p: Platform) -> char {
  match p {
    Platform::Twitch => 't',
    Platform::Kick => 'k',
    Platform::Youtube => 'y',
  }
}

// a leg's value as a link carries it: a login lowercased, a youtube handle bare and lowercased, a channel id exact.
// empty when the link grammar cannot hold it
pub fn link_value(platform: Platform, raw: &str) -> String {
  let s = raw.trim();
  let s = s.strip_prefix('@').unwrap_or(s);
  if platform != Platform::Youtube {
    let v = s.to_ascii_lowercase();
    return if (1..=30).contains(&v.len())
      && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
    {
      v
    } else {
      String::new()
    };
  }
  if is_channel_id(s) {
    return s.into();
  }
  let v = s.to_ascii_lowercase();
  if (1..=40).contains(&v.len())
    && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
  {
    v
  } else {
    String::new()
  }
}

// the `t2:x` segments for a tab's extra legs, in order; one the link cannot hold is left out
pub fn extra_link_segments(entry: &Value) -> Vec<String> {
  let mut count = [1usize; 3];
  let mut segs = Vec::new();
  for l in extras_of(entry) {
    let source = if l.platform == Platform::Youtube {
      let k = yt_key(&l.value);
      k.strip_prefix('@').map_or_else(|| k.clone(), str::to_owned)
    } else {
      l.value.clone()
    };
    let value = link_value(l.platform, &source);
    if value.is_empty() {
      continue;
    }
    let slot = ORDER.iter().position(|p| *p == l.platform).unwrap_or(0);
    count[slot] += 1;
    segs.push(format!("{}{}:{value}", code_of(l.platform), count[slot]));
  }
  segs
}

#[cfg(test)]
mod tests;
