// ctrl+k search, the pure half: the site's search answer (GET /api/search?q=..&mode=all) as rows, and the keys over
// them. the server ranks the groups (channels, people, posts, emotes, chat logs); this only reads the answer. every
// word of it is a stranger's: cut to one line, a link built from a checked piece (never taken whole), a group and a
// row capped. the extension reads the same answer by the same rules (src/multichat/omni-rows.js); both run
// omni-rows.vectors.json, held here byte for byte
use serde_json::Value;

use crate::net::ORIGIN;
use crate::util::time::parse_iso;

const KINDS: [&str; 5] = ["channels", "profiles", "posts", "emotes", "logs"];
const PLATFORMS: [&str; 3] = ["twitch", "kick", "youtube"];
pub const ROWS_PER_GROUP: usize = 12;
const NAME: usize = 40;
const LINE: usize = 140;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
  pub kind: &'static str,
  pub name: String,
  pub sub: String,
  pub line: String,
  // the platform of a channel or a chat line; "" for a person, a post, an emote
  pub plat: &'static str,
  pub live: bool,
  pub viewers: u64,
  pub ago: String,
  pub uses: u64,
  // where it opens on heatsync.org; "" = nothing safe could be built, the row shows and opens nothing
  pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
  pub kind: &'static str,
  pub degraded: bool,
  pub hint: String,
  pub rows: Vec<Row>,
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
  v.get(k).and_then(Value::as_str).unwrap_or("")
}

// the first of these that says something
fn first<'a>(v: &'a Value, keys: [&str; 2]) -> &'a str {
  keys.into_iter().map(|k| text(v, k)).find(|s| !s.is_empty()).unwrap_or("")
}

// one line of a stranger's words: control, bidi and zero-width characters and runs of space become one space, cut to `max`
fn one_line(s: &str, max: usize) -> String {
  let flat: String = s
    .chars()
    .take(max * 4)
    .map(|c| match c {
      c if c.is_control() => ' ',
      '\u{a0}'
      | '\u{200b}'..='\u{200f}'
      | '\u{2028}'
      | '\u{2029}'
      | '\u{202a}'..='\u{202e}'
      | '\u{2066}'..='\u{2069}' => ' ',
      c => c,
    })
    .collect();
  flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

// "1m" "3h" "2d" since a past time; "" when there is none or it is a week or more ago (the site then prints a date)
fn ago(iso: &str, now_ms: i64) -> String {
  let Some(then) = parse_iso(iso) else { return String::new() };
  let s = (now_ms - then) / 1000;
  match s {
    ..60 => "1m".into(),
    60..3600 => format!("{}m", s / 60),
    3600..86400 => format!("{}h", s / 3600),
    86400..604800 => format!("{}d", s / 86400),
    _ => String::new(),
  }
}

// one path piece as encodeURIComponent writes it; "" for one that is empty, too long, or holds a control, / \ ? # or %
fn seg(s: &str, max: usize) -> String {
  if s.is_empty() || s.chars().count() > max || s.chars().any(|c| c.is_control() || "/\\?#%".contains(c)) {
    return String::new();
  }
  let mut out = String::with_capacity(s.len());
  for b in s.bytes() {
    if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
      out.push(b as char);
    } else {
      out.push_str(&format!("%{b:02X}"));
    }
  }
  out
}

fn url(path: &str) -> String {
  if path.is_empty() { String::new() } else { format!("{ORIGIN}{path}") }
}

fn count(v: &Value, k: &str) -> u64 {
  v.get(k).and_then(Value::as_f64).map_or(0, |f| f.max(0.0) as u64)
}

fn row(kind: &'static str, r: &Value, now_ms: i64) -> Option<Row> {
  if !r.is_object() {
    return None;
  }
  let plat = PLATFORMS.into_iter().find(|p| *p == text(r, "platform")).unwrap_or("");
  let mut o = Row { kind, ..Row::default() };
  match kind {
    "channels" => {
      let (chan, name) = (seg(text(r, "channel"), 100), one_line(first(r, ["label", "channel"]), NAME));
      if plat.is_empty() || chan.is_empty() || name.is_empty() {
        return None;
      }
      o.name = format!("#{name}");
      o.plat = plat;
      o.live = r.get("isLive").and_then(Value::as_bool) == Some(true);
      o.viewers = count(r, "viewerCount");
      o.ago = ago(text(r, "lastActive"), now_ms);
      o.url = url(&format!("/search/logs/{plat}/{chan}"));
    }
    "profiles" => {
      let (user, name) = (seg(text(r, "username"), NAME), one_line(first(r, ["displayName", "username"]), NAME));
      if user.is_empty() || name.is_empty() {
        return None;
      }
      o.name = name;
      o.sub = format!("@{}", one_line(text(r, "username"), NAME));
      o.url = url(&format!("/profile/{user}"));
    }
    "posts" => {
      let id = text(r, "base36_id");
      let (line, name) = (one_line(text(r, "content"), LINE), one_line(first(r, ["display_name", "username"]), NAME));
      if !(1..=32).contains(&id.len())
        || !id.bytes().all(|b| b.is_ascii_alphanumeric())
        || line.is_empty()
        || name.is_empty()
      {
        return None;
      }
      let id = id.trim_start_matches('0');
      o.name = name;
      o.line = line;
      o.url = url(&format!("/thread/{}", if id.is_empty() { "0" } else { id }));
    }
    "emotes" => {
      let (hash, name) = (text(r, "hash"), one_line(text(r, "name"), NAME));
      if !(1..=64).contains(&hash.len())
        || !hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        || name.is_empty()
      {
        return None;
      }
      o.name = name;
      o.uses = count(r, "uses");
      o.url = url(&format!("/search/emotes/{hash}"));
    }
    _ => {
      let (line, chan, who) = (
        one_line(text(r, "message"), LINE),
        one_line(text(r, "channel"), NAME),
        one_line(first(r, ["display_name", "username"]), NAME),
      );
      if line.is_empty() || chan.is_empty() || who.is_empty() {
        return None;
      }
      let link = text(r, "permalink");
      let ok = link.starts_with("/search/logs/")
        && (14..=313).contains(&link.len())
        && link.bytes().all(|b| b.is_ascii_alphanumeric() || b"_%.-/".contains(&b))
        && !link.contains("//")
        && !link.contains("..");
      o.name = format!("#{chan} · {who}");
      o.line = line;
      o.plat = plat;
      o.url = if ok { url(link) } else { String::new() };
    }
  }
  Some(o)
}

// the server's answer as groups, in its own order. a group stays when it has rows, or timed out (silence would read as
// "nothing here"), or is the unscoped chat-log group with its hint. None = no groups in the answer: a failure, never an
// empty list
pub fn parse(v: &Value, now_ms: i64) -> Option<Vec<Group>> {
  let list = v.get("groups")?.as_array()?;
  let mut out: Vec<Group> = Vec::new();
  for g in list {
    let Some(kind) = KINDS.into_iter().find(|k| *k == text(g, "type")) else { continue };
    if out.iter().any(|o| o.kind == kind) {
      continue;
    }
    let rows: Vec<Row> = g
      .get("results")
      .and_then(Value::as_array)
      .map(|l| l.iter().filter_map(|r| row(kind, r, now_ms)).take(ROWS_PER_GROUP).collect())
      .unwrap_or_default();
    let degraded = g.get("degraded").and_then(Value::as_bool) == Some(true);
    let hint = if kind == "logs" && g.get("scoped").and_then(Value::as_bool) != Some(true) {
      one_line(text(g, "hint"), LINE)
    } else {
      String::new()
    };
    if !rows.is_empty() || degraded || !hint.is_empty() {
      out.push(Group { kind, degraded, hint, rows });
    }
  }
  Some(out)
}

// the list the keys move over
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct St {
  // rows you can step over
  pub n: usize,
  // the picked one, -1 none
  pub at: i32,
  // the query box has the keys (a letter is text); else the list does (j k g G move)
  pub field: bool,
  // when a first g was pressed (ms), 0 none
  pub armed_g: i64,
  // the box has words
  pub q: bool,
}

// what a key did. took false = not the list's: the key goes where it was going
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
  pub at: i32,
  pub field: bool,
  // the row to open, -1 none
  pub open: i32,
  pub armed_g: i64,
  pub took: bool,
  // esc in the box with words: wipe them
  pub clear: bool,
  // esc in an empty box: leave the search
  pub close: bool,
}

// a key over the list: arrows move from the box; j k g G only once the keys left it (a letter there is part of the
// search, so tab leaves). enter opens the picked row, or the top hit when none is picked. a held key is a move or nothing
pub fn key(st: St, key: &str, now: i64, repeat: bool) -> Out {
  let none = Out { at: st.at, field: st.field, open: -1, armed_g: 0, took: false, clear: false, close: false };
  let r = Out { took: true, ..none };
  // esc, one rule in every app: from the list back to the box; in the box a first esc clears the words, with none it closes
  if key == "Escape" {
    return match (st.field, st.q) {
      (false, _) => Out { field: true, ..r },
      (true, true) => Out { clear: true, ..r },
      (true, false) => Out { close: true, ..r },
    };
  }
  let n = st.n as i32;
  let down = key == "ArrowDown" || (!st.field && key == "j");
  let up = key == "ArrowUp" || (!st.field && key == "k");
  if !st.field && key == "g" {
    return if st.armed_g > 0 && now - st.armed_g < 1000 {
      Out { at: if n > 0 { 0 } else { -1 }, ..r }
    } else {
      Out { armed_g: now.max(1), ..r }
    };
  }
  if !st.field && key == "G" {
    return Out { at: n - 1, ..r };
  }
  if down || up {
    if n == 0 {
      return r;
    }
    let at = if st.at < 0 { if down { 0 } else { n - 1 } } else { (st.at + if down { 1 } else { -1 }).clamp(0, n - 1) };
    return Out { at, ..r };
  }
  match key {
    "Enter" if repeat || n == 0 => r,
    "Enter" => Out { open: st.at.max(0), ..r },
    "Tab" => Out { field: !st.field, ..r },
    "/" | "i" if !st.field => Out { field: true, ..r },
    _ => none,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  const VECTORS: &str = include_str!("omni-rows.vectors.json");

  fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
  }

  fn row_json(r: &Row) -> Value {
    json!({"kind": r.kind, "name": r.name, "sub": r.sub, "line": r.line, "plat": r.plat, "live": r.live,
      "viewers": r.viewers, "ago": r.ago, "uses": r.uses, "url": r.url})
  }

  fn groups_json(g: &[Group]) -> Value {
    Value::Array(
      g.iter()
        .map(|g| json!({"kind": g.kind, "degraded": g.degraded, "hint": g.hint, "rows": g.rows.iter().map(row_json).collect::<Vec<_>>()}))
        .collect(),
    )
  }

  #[test]
  fn every_parse_vector_reads_as_the_extension_reads_it() {
    let v = vectors();
    let now = parse_iso(v["now"].as_str().unwrap()).unwrap();
    for c in v["parse"].as_array().unwrap() {
      let got = parse(&c["data"], now).map(|g| groups_json(&g));
      let want = if c["out"].is_null() { None } else { Some(c["out"].clone()) };
      assert_eq!(got, want, "{}", c["name"]);
    }
  }

  #[test]
  fn every_key_vector_moves_as_the_extension_moves() {
    for c in vectors()["keys"].as_array().unwrap() {
      let s = &c["st"];
      let st = St {
        n: s["n"].as_u64().unwrap() as usize,
        at: s["at"].as_i64().unwrap() as i32,
        field: s["field"].as_bool().unwrap(),
        armed_g: s["armedG"].as_i64().unwrap(),
        q: s["q"].as_bool().unwrap(),
      };
      let o = key(st, c["key"].as_str().unwrap(), c["now"].as_i64().unwrap(), c["repeat"].as_bool().unwrap());
      let got = json!({"at": o.at, "field": o.field, "open": o.open, "armedG": o.armed_g, "took": o.took, "clear": o.clear, "close": o.close});
      assert_eq!(got, c["out"], "{}", c["name"]);
    }
  }

  #[test]
  fn a_group_keeps_at_most_twelve_rows() {
    let results: Vec<Value> = (0..30).map(|i| json!({"platform": "twitch", "channel": format!("c{i}")})).collect();
    let g = parse(&json!({"groups": [{"type": "channels", "results": results}]}), 0).unwrap();
    assert_eq!(g[0].rows.len(), ROWS_PER_GROUP);
    assert_eq!(g[0].rows[0].name, "#c0");
  }

  #[test]
  fn hostile_shapes_never_panic() {
    for v in [
      json!(null),
      json!(7),
      json!("x"),
      json!([]),
      json!({"groups": "x"}),
      json!({"groups": [null, 3, {"type": "posts", "results": "x"}]}),
    ] {
      let _ = parse(&v, 0);
    }
    let g = parse(&json!({"groups": [{"type": "emotes", "results": [null, 4, "x", {"hash": "ok", "name": "N"}]}]}), 0)
      .unwrap();
    assert_eq!(g[0].rows.len(), 1);
  }
}
