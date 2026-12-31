// runs src/app/box.vectors.json against the desktop app: typed keys -> what the box shows -> what the sent line
// shows. the file is the site's contract, vendored byte for byte (scripts/sync-emote-vectors.sh); the site and
// the extension run the same cases. the box is the real App (no window), the sent line the real row layout.
// a part the file says is a `gap` is asserted to STILL be one: a fix turns it red until the gap is removed. a
// field this runner does not know is a failure, never a skip
use super::*;
use crate::emotes::{Emote, Provider};
use crate::ui::chat_view::tests_big::{row_room, row_shapes};
use serde_json::{Map, Value};
use winit::keyboard::{Key, ModifiersState, NamedKey};

const FILE: &str = include_str!("box.vectors.json");
const SHA: &str = include_str!("box.vectors.sha256");

type Shape = (Option<String>, usize, Vec<String>);

fn known(o: &Map<String, Value>, allowed: &[&str], at: &str) {
  for k in o.keys() {
    assert!(allowed.contains(&k.as_str()), "{at}: \"{k}\" is not a field this runner understands");
  }
}

// one value for every app, or {site, ext, desktop, all}; None = the desktop is not asked
fn mine(v: Option<&Value>) -> Option<&Value> {
  let v = v?;
  match v
    .as_object()
    .filter(|o| !o.is_empty() && o.keys().all(|k| ["site", "ext", "desktop", "all"].contains(&k.as_str())))
  {
    Some(o) => o.get("desktop").or_else(|| o.get("all")),
    None => Some(v),
  }
}

fn shapes(v: &Value) -> Vec<Shape> {
  v.as_array()
    .expect("a list of stacks")
    .iter()
    .map(|s| {
      let o = s.as_object().expect("a stack");
      known(o, &["emoji", "pics", "over"], "a stack");
      let over = o["over"].as_array().unwrap().iter().map(|e| e.as_str().unwrap().to_owned()).collect();
      (o["emoji"].as_str().map(str::to_owned), o["pics"].as_u64().unwrap() as usize, over)
    })
    .collect()
}

fn names(world: &Value, key: &str) -> Vec<String> {
  world[key].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_owned()).collect()
}

// the room of a case: every name in room is held (an overlay when the case's zeroWidth says so)
fn the_box(world: &Value) -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let zw = names(world, "zeroWidth");
  let set = names(world, "room").into_iter().map(|n| {
    let e = Emote {
      url: format!("https://cdn.7tv.app/emote/{n}/1x.webp").into(),
      w: 28,
      h: 28,
      zero_width: zw.contains(&n),
      season: None,
      cw: 0,
    };
    (n.into(), e)
  });
  app.res.emotes.set(None, Provider::SevenTv, set.collect());
  app
}

fn press(app: &mut App, named: NamedKey, shift: bool) {
  app.mods = if shift { ModifiersState::SHIFT } else { ModifiersState::empty() };
  app.on_key(Key::Named(named), None);
  app.mods = ModifiersState::empty();
}

// (an emoji on its own is a box too, as tall as an emote, but it is no stack: the shared table says stacks)
fn drawn(app: &mut App) -> Vec<Shape> {
  let chips = app.input_chips();
  chips
    .iter()
    .filter(|c| c.glyph.as_deref() != app.line.text.get(c.range.clone()) || !c.over.is_empty() || !c.layers.is_empty())
    .map(|c| (c.glyph.as_deref().map(str::to_owned), c.layers.len(), c.over.iter().map(|o| o.1.to_string()).collect()))
    .collect()
}

// the steps against the box; Err names the first thing that was not as the file says
fn run_steps(c: &Map<String, Value>) -> Result<(), String> {
  let id = c["id"].as_str().unwrap();
  let mut app = the_box(&c["world"]);
  for (i, s) in c["steps"].as_array().into_iter().flatten().enumerate() {
    let at = format!("{id} step {}", i + 1);
    let s = s.as_object().unwrap();
    known(s, &["type", "key", "caret", "land", "box", "text", "strip"], &at);
    assert!(s.get("land").is_none() && s.get("strip").is_none(), "{at}: the desktop has no phone strip");
    if let Some(t) = s.get("type").and_then(Value::as_str) {
      for ch in t.chars() {
        let k = ch.to_string();
        if ch == ' ' {
          app.on_key(Key::Named(NamedKey::Space), Some(" "));
        } else {
          app.on_key(Key::Character(&k), Some(&k));
        }
      }
    }
    match s.get("key").and_then(Value::as_str) {
      Some("Tab") => press(&mut app, NamedKey::Tab, false),
      Some("ShiftTab") => press(&mut app, NamedKey::Tab, true),
      Some(k) => panic!("{at}: key {k} is not one this runner presses"),
      None => {}
    }
    match s.get("caret").and_then(Value::as_str) {
      Some("left") => press(&mut app, NamedKey::ArrowLeft, false),
      Some("right") => press(&mut app, NamedKey::ArrowRight, false),
      Some(k) => panic!("{at}: caret {k}"),
      None => {}
    }
    if let Some(b) = mine(s.get("box")) {
      let want = if b == "words" { vec![] } else { shapes(b) };
      let got = drawn(&mut app);
      if got != want {
        return Err(format!("{at}: the box draws {got:?}, the file says {want:?}"));
      }
    }
    if let Some(t) = mine(s.get("text")).filter(|t| app.line.text.trim_end() != t.as_str().unwrap()) {
      return Err(format!("{at}: the box says {:?}, the file says {t}", app.line.text));
    }
    if !app.wants_text() {
      return Err(format!("{at}: focus left the box"));
    }
  }
  Ok(())
}

// a pin names a spec by file and title; both must be there
fn pinned(p: &Value) {
  let (file, title) = (p["file"].as_str().unwrap(), p["title"].as_str().unwrap());
  let body = std::fs::read_to_string(file).unwrap_or_else(|_| panic!("{file} is gone: the vector names it"));
  assert!(body.replace("\\'", "'").contains(&title.replace("\\'", "'")), "{file} has no test titled \"{title}\"");
}

#[test]
fn the_vendored_box_vectors_are_the_sites() {
  let got: String =
    ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect();
  assert_eq!(got, SHA.trim(), "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh");
}

#[test]
fn the_desktop_runs_every_box_vector() {
  let file: Value = serde_json::from_str(FILE).unwrap();
  assert_eq!(file["version"], 1);
  let cases = file["cases"].as_array().unwrap();
  assert!(cases.len() >= 10);
  // every case is run, and every one that is red is said, not only the first
  let mut red: Vec<String> = vec![];
  for c in cases {
    let c = c.as_object().unwrap();
    let id = c["id"].as_str().unwrap();
    known(c, &["id", "name", "world", "steps", "sent", "apps", "native", "archive"], id);
    let app = c.get("apps").and_then(|a| a.get("desktop")).and_then(Value::as_object).cloned().unwrap_or_default();
    known(&app, &["na", "gap", "by", "neverBroken"], &format!("{id} desktop"));
    for p in app.get("by").and_then(Value::as_array).into_iter().flatten() {
      pinned(p);
    }
    if app.contains_key("na") {
      continue;
    }
    // the sent line, as the row lays it out
    if let Some(sent) = c.get("sent") {
      let world = &c["world"];
      let mut res = row_room(&names(world, "room"), &names(world, "catalog"), &names(world, "zeroWidth"));
      let (got, text) = row_shapes(&mut res, sent["line"].as_str().unwrap());
      if got != shapes(&sent["stacks"]) {
        red.push(format!("{id}: the sent line draws {got:?}, the file says {}", sent["stacks"]));
      }
      if let Some(shows) = sent.get("shows").and_then(Value::as_str).filter(|s| !text.trim().ends_with(s)) {
        red.push(format!("{id}: the row shows {text:?}, the file says it ends {shows:?}"));
      }
    }
    if c.contains_key("steps") {
      let ran = run_steps(c);
      match app.get("gap") {
        Some(why) if ran.is_ok() => red.push(format!("{id}: the gap ({why}) is closed: remove it from the file")),
        Some(_) => {}
        None => red.extend(ran.err()),
      }
    }
  }
  assert!(red.is_empty(), "{}", red.join("\n"));
}
