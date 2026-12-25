// the settings backup: one json file, the extension's own backup shape (its settings › export), so the
// extension reads a file written here and this reads one the extension or the site wrote:
//   { kind: "heatsync-settings", version: 1, surface, exportedAt,
//     sync: { ui_settings: { ext key: value } },      the rows that ride the account, under the ext's keys
//     settings: { site key: value },                  the same rows the site names too (settings-sync `bridged`)
//     desktop: { row id: value } }                    the rows only this app has (zoom, a few switches)
// what goes in is a short list by construction: a row's value, never a login, a token, a path, a list or
// anything you wrote. what comes in is checked row by row against the same codecs the account uses, and one bad
// value refuses the whole file: the settings are replaced entirely or not at all
use super::*;
use crate::model::settings::clamp_zoom;

// the file in the config folder, and its name in a backup the person copies elsewhere
pub const FILE: &str = "heatsync-settings.json";
pub const KIND: &str = "heatsync-settings";
pub const VERSION: u64 = 1;
// the ext's own cap on a file it will read
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
const CATALOG: &str = include_str!("../settings-sync.vectors.json");

// why a file was not taken. nothing has changed in any of them
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
  // not a settings backup (or nothing in it that this app has), or too big to be one
  NotBackup,
  // this row's value does not fit it
  Value(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Took {
  // rows taken
  pub took: usize,
  // entries this app has no row for, left out
  pub left: usize,
}

// (ext key, site key) of every setting the two carry under different names or the same: the shared ones
fn bridged() -> Vec<(String, String)> {
  let cat: Value = serde_json::from_str(CATALOG).unwrap_or_default();
  let rows = cat["bridged"].as_array().into_iter().flatten();
  rows.filter_map(|r| Some((r["ext"].as_str()?.to_owned(), r["site"].as_str()?.to_owned()))).collect()
}

// the rows only this app has, by id: a switch, a choice, the zoom, the tab bar's side and counter
fn own() -> impl Iterator<Item = &'static Def> {
  DEFS.iter().filter(|d| {
    d.wire == Wire::None
      && !d.derived()
      && (matches!(d.ctl, Ctl::Pill(..) | Ctl::Pick(..) | Ctl::Zoom | Ctl::Side | Ctl::Counter) || d.id == "theme_code")
  })
}

fn own_value(d: &Def, s: &Settings) -> Option<Value> {
  Some(match d.ctl {
    Ctl::Pill(get, _) => json!(get(s)),
    Ctl::Pick(..) => json!(d.picked(s)?),
    Ctl::Zoom => json!(s.zoom),
    Ctl::Side => json!(s.tab_side.name()),
    Ctl::Counter => json!(s.tab_counter.name()),
    // your own colours: the code is nothing private, and a custom theme is lost without it
    Ctl::Text(w) if d.id == "theme_code" => json!((w.get)(s)),
    _ => return None,
  })
}

// the file's text for these settings
pub fn export(s: &Settings, at: &str) -> String {
  let mut ui = Map::new();
  for d in mapped() {
    let (Some(key), Some(cell)) = (d.wire.key(), get_cell(d, s)) else { continue };
    let base = ui.get(key).cloned();
    if let Some(v) = put(d, cell, base) {
      ui.insert(key.to_owned(), v);
    }
  }
  let site: Map<String, Value> = bridged().into_iter().filter_map(|(e, w)| Some((w, ui.get(&e)?.clone()))).collect();
  let desktop: Map<String, Value> = own().filter_map(|d| Some((d.id.to_owned(), own_value(d, s)?))).collect();
  let file = json!({
    "kind": KIND,
    "version": VERSION,
    "surface": "desktop",
    "exportedAt": at,
    "sync": { "ui_settings": ui },
    "settings": site,
    "desktop": desktop,
  });
  serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

// one value of an ext key, onto `s`: Ok(true) = taken, Ok(false) = the entry is not in a map that is there
fn take(key: &'static str, v: &Value, s: &mut Settings) -> Result<usize, Refused> {
  if !small(v) {
    return Err(Refused::Value(key.to_owned()));
  }
  let mut n = 0;
  for d in mapped().filter(|d| d.wire.key() == Some(key)) {
    if !shaped(d, v) {
      return Err(Refused::Value(key.to_owned()));
    }
    let Some(cell) = decode(d, v) else {
      // a map without this row's flag says nothing about it
      if matches!(d.wire, Wire::Flag(..)) && v.as_object().is_some_and(|o| !o.contains_key(flag(d))) {
        continue;
      }
      return Err(Refused::Value(key.to_owned()));
    };
    if !set_cell(d, s, cell) {
      return Err(Refused::Value(key.to_owned()));
    }
    n += 1;
  }
  Ok(n)
}

// one row of the `desktop` section, onto `s`. a value of the wrong kind is refused, never bent to fit
fn take_own(d: &Def, v: &Value, s: &mut Settings) -> bool {
  match (d.ctl, v) {
    (Ctl::Pill(..), Value::Bool(on)) => d.put(s, *on),
    (Ctl::Pick(c, ..), Value::String(n)) => c.names.contains(&n.as_str()) && d.pick(s, n),
    (Ctl::Zoom, Value::Number(z)) => z.as_i64().is_some_and(|z| {
      let ok = z >= i64::from(i32::MIN) && z <= i64::from(i32::MAX) && i64::from(clamp_zoom(z as i32)) == z;
      if ok {
        s.zoom = z as u16;
      }
      ok
    }),
    (Ctl::Side, Value::String(n)) => Side::parse(n).filter(|v| v.name() == n).map(|v| s.tab_side = v).is_some(),
    (Ctl::Text(w), Value::String(code)) if d.id == "theme_code" => (w.put)(s, code),
    (Ctl::Counter, Value::String(n)) => {
      Counter::parse(n).filter(|v| v.name() == n).map(|v| s.tab_counter = v).is_some()
    }
    _ => false,
  }
}

// how many rows `to` would change from `from`, and how many of those ride the account (the rest are this app's)
pub fn changes(from: &Settings, to: &Settings) -> (usize, usize) {
  let synced = mapped().filter(|d| get_cell(d, from) != get_cell(d, to)).count();
  let own = own().filter(|d| own_value(d, from) != own_value(d, to)).count();
  (synced + own, synced)
}

fn object<'a>(v: &'a Value, key: &str) -> Result<Option<&'a Map<String, Value>>, Refused> {
  match v.get(key) {
    None | Some(Value::Null) => Ok(None),
    Some(Value::Object(o)) => Ok(Some(o)),
    Some(_) => Err(Refused::NotBackup),
  }
}

// what a file says, checked and kept as values: applied onto whatever the settings are when it is applied, so
// a change made after the file was read is not lost
pub struct Plan {
  // ext key, value
  ui: Vec<(&'static str, Value)>,
  // row id, value
  desk: Vec<(&'static Def, Value)>,
  // entries this app has no row for
  left: usize,
}

impl Plan {
  // the file's rows set onto a copy of `onto`. all of it fits or it is refused and nothing is built
  pub fn apply(&self, onto: &Settings) -> Result<(Settings, Took), Refused> {
    let mut out = *onto;
    let mut took = 0;
    for (key, v) in &self.ui {
      took += take(key, v, &mut out)?;
    }
    for (d, v) in &self.desk {
      if !take_own(d, v, &mut out) {
        return Err(Refused::Value(d.id.to_owned()));
      }
      took += 1;
    }
    // nothing in it this app has, though it held entries: not a file for this app
    if took == 0 && self.left > 0 {
      return Err(Refused::NotBackup);
    }
    Ok((out, Took { took, left: self.left }))
  }
}

// the file's text read into a plan. every value is checked here (against the defaults), so a plan that comes
// back applies onto any settings
pub fn parse(text: &str) -> Result<Plan, Refused> {
  if text.len() as u64 > MAX_BYTES {
    return Err(Refused::NotBackup);
  }
  let file: Value = serde_json::from_str(text).map_err(|_| Refused::NotBackup)?;
  if file.get("kind").and_then(Value::as_str) != Some(KIND)
    || file.get("version").and_then(Value::as_u64) != Some(VERSION)
  {
    return Err(Refused::NotBackup);
  }
  let ui = match file.get("sync") {
    None | Some(Value::Null) => None,
    Some(sync) => object(sync, "ui_settings")?,
  };
  let site = object(&file, "settings")?;
  let desk = object(&file, "desktop")?;
  // the ext keys the file holds: its own, then the site's by the names the two share. a key the ext's part
  // already has is not read twice
  let mut incoming: Vec<(&'static str, Value)> = Vec::new();
  let mut left = 0;
  for (k, v) in ui.into_iter().flatten() {
    match mapped().find_map(|d| d.wire.key().filter(|w| w == k)) {
      Some(key) => incoming.push((key, v.clone())),
      None => left += 1,
    }
  }
  let shared = bridged();
  for (k, v) in site.into_iter().flatten() {
    let ext = shared.iter().find(|(_, w)| w == k).map(|(e, _)| e.as_str());
    let key = ext.and_then(|e| mapped().find_map(|d| d.wire.key().filter(|w| *w == e)));
    match key {
      Some(key) if incoming.iter().any(|(i, _)| *i == key) => {}
      Some(key) => incoming.push((key, v.clone())),
      None => left += usize::from(!ext.is_some_and(|e| ui.is_some_and(|u| u.contains_key(e)))),
    }
  }
  let mut own_rows = Vec::new();
  for (k, v) in desk.into_iter().flatten() {
    match own().find(|d| d.id == k) {
      Some(d) => own_rows.push((d, v.clone())),
      None => left += 1,
    }
  }
  let plan = Plan { ui: incoming, desk: own_rows, left };
  plan.apply(&Settings::default())?;
  Ok(plan)
}

// the settings the file would leave you with, built beside the ones you have: they are replaced only when
// all of it fits
#[cfg(test)]
pub fn import(text: &str, now: &Settings) -> Result<(Settings, Took), Refused> {
  parse(text)?.apply(now)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::settings::{Animate, Counter, Motion, Side};

  // a settings value that differs from the default in a row of every kind the file carries
  fn changed() -> Settings {
    Settings {
      zoom: 130,
      vi: true,
      zebra: false,
      fold_emotes: true,
      animate_emotes: Animate::Never,
      animate_paints: Motion::Never,
      tab_side: Side::Left,
      tab_counter: Counter::Heat,
      tab_feed: false,
      ..Settings::default()
    }
  }

  fn text(s: &Settings) -> String {
    export(s, "2026-11-30T00:00:00Z")
  }

  #[test]
  fn export_then_import_on_a_blank_install_gives_the_same_settings() {
    let s = changed();
    let (got, took) = import(&text(&s), &Settings::default()).unwrap();
    assert_eq!(got, s);
    assert!(took.took > 10 && took.left == 0, "{took:?}");
    // and again on top of itself: nothing moves
    assert_eq!(import(&text(&got), &got).unwrap().0, got);
  }

  #[test]
  fn the_file_is_the_exts_backup_shape_with_the_site_names_beside_it() {
    let f: Value = serde_json::from_str(&text(&changed())).unwrap();
    assert_eq!((f["kind"].as_str(), f["version"].as_u64()), (Some("heatsync-settings"), Some(1)));
    // the ext reads `sync.ui_settings`
    assert_eq!(f["sync"]["ui_settings"]["viMode"], json!(true));
    assert_eq!(f["sync"]["ui_settings"]["caseInsensitiveEmotes"], json!(true));
    assert_eq!(f["sync"]["ui_settings"]["animateEmotes"], json!("never"));
    // the site reads `settings`, under its own names for the shared rows
    assert_eq!(f["settings"]["alternatingLines"], json!(false));
    assert_eq!(f["settings"]["viMode"], json!(true));
    assert!(f["settings"].get("animateEmotes").is_none(), "a row the site keeps another way is not offered to it");
    assert_eq!(f["desktop"]["zoom"], json!(130));
  }

  #[test]
  fn the_renamed_rows_are_the_ones_the_shared_catalog_names() {
    let mut renamed: Vec<_> = bridged().into_iter().filter(|(e, w)| e != w).collect();
    renamed.sort();
    let want = [
      ("linksEnabled", "clickableLinks"),
      ("modBanReasons", "banReasons"),
      ("modConfirmBan", "confirmBan"),
      ("showPlatformBadges", "platformBadges"),
      ("timestamps", "chatTimestamps"),
      ("wysiwygEnabled", "emoteWysiwyg"),
      ("zebra", "alternatingLines"),
    ];
    assert_eq!(renamed, want.map(|(e, w)| (e.to_string(), w.to_string())), "the shared catalog's renamed rows moved");
  }

  // a file the site wrote: its names, its shape
  #[test]
  fn a_site_made_file_gives_its_shared_rows_and_counts_the_rest() {
    let site = json!({
      "kind": "heatsync-settings", "version": 1, "surface": "site", "exportedAt": "2026-11-30T00:00:00Z",
      "settings": { "viMode": true, "alternatingLines": false, "chatTimestamps": true, "emoteScale": 2,
                    "sevenTvPaints": false },
      "extra": { "chatTileWidth": 300 },
    });
    let (got, took) = import(&site.to_string(), &Settings::default()).unwrap();
    assert!(got.vi && !got.zebra && got.timestamps && !got.paints);
    assert_eq!(took, Took { took: 4, left: 1 }, "emoteScale is the site's own; the tile size is not read");
  }

  #[test]
  fn a_file_the_ext_made_is_read_and_its_other_parts_are_left_alone() {
    let ext = json!({
      "kind": "heatsync-settings", "version": 1, "exportedAt": "x",
      "sync": { "ui_settings": { "viMode": true, "caseInsensitiveEmotes": true, "tabOpensEmoteList": true,
                                 "hiddenTabs": ["modlog"], "chatFilterRules": "[]", "notARow": 1 } },
      "local": { "hs_whatever": 1 },
    });
    let (got, took) = import(&ext.to_string(), &Settings::default()).unwrap();
    assert!(got.vi && got.fold_emotes && got.tab_list && got.tab_pinned && !got.tab_modlog);
    assert_eq!(took.left, 2, "the rules ride the filters screen, and one name nobody knows");
  }

  // every refusal leaves the settings exactly as they were: the new ones are built beside them
  #[test]
  fn a_file_that_does_not_fit_is_refused_whole() {
    let mine = changed();
    let good = |extra: Value| {
      let mut f = json!({ "kind": "heatsync-settings", "version": 1, "sync": { "ui_settings": { "viMode": false } } });
      f.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
      f.to_string()
    };
    let ui = |k: &str, v: Value| json!({ "sync": { "ui_settings": { "viMode": false, k: v } } });
    let cases: Vec<(&str, String, Refused)> = vec![
      ("empty", String::new(), Refused::NotBackup),
      ("cut off", good(json!({}))[..30].to_owned(), Refused::NotBackup),
      ("not json", "vi=true\nzebra=false\n".into(), Refused::NotBackup),
      ("an array", "[1,2]".into(), Refused::NotBackup),
      ("another kind", json!({ "kind": "something", "version": 1 }).to_string(), Refused::NotBackup),
      ("another version", json!({ "kind": "heatsync-settings", "version": 2 }).to_string(), Refused::NotBackup),
      ("a section of the wrong type", good(json!({ "settings": [1] })), Refused::NotBackup),
      ("a huge file", format!("{}{}", good(json!({})), " ".repeat(MAX_BYTES as usize)), Refused::NotBackup),
      ("a switch holding text", good(ui("zebra", json!("yes"))), Refused::Value("zebra".into())),
      ("a choice not on offer", good(ui("animateEmotes", json!("sideways"))), Refused::Value("animateEmotes".into())),
      ("a choice holding a number", good(ui("animateEmotes", json!(3))), Refused::Value("animateEmotes".into())),
      ("a list where a map goes", good(ui("inlineNotifs", json!([1]))), Refused::Value("inlineNotifs".into())),
      ("a value too long", good(ui("tabPosition", json!("x".repeat(500)))), Refused::Value("tabPosition".into())),
      ("a desktop switch holding text", good(json!({ "desktop": { "zoom": "130" } })), Refused::Value("zoom".into())),
      ("a zoom out of range", good(json!({ "desktop": { "zoom": 5000 } })), Refused::Value("zoom".into())),
      ("a zoom with a fraction", good(json!({ "desktop": { "zoom": 130.5 } })), Refused::Value("zoom".into())),
      (
        "nothing in it this app has",
        json!({ "kind": "heatsync-settings", "version": 1, "settings": { "x": 1 } }).to_string(),
        Refused::NotBackup,
      ),
    ];
    for (name, file, want) in cases {
      assert_eq!(import(&file, &mine).map(|_| ()), Err(want), "{name}");
    }
    // one bad value among good ones takes nothing: the good ones are not applied either
    let mixed = json!({ "kind": "heatsync-settings", "version": 1,
      "sync": { "ui_settings": { "viMode": false, "zebra": "yes", "heatBars": false } } });
    assert_eq!(import(&mixed.to_string(), &mine).map(|_| ()), Err(Refused::Value("zebra".into())));
  }

  #[test]
  fn a_file_with_no_entries_at_all_is_a_good_file_that_changes_nothing() {
    let f = json!({ "kind": "heatsync-settings", "version": 1, "sync": { "ui_settings": {} } });
    let (got, took) = import(&f.to_string(), &changed()).unwrap();
    assert_eq!((got, took), (changed(), Took { took: 0, left: 0 }));
  }

  // nothing that is not a settings row can be written, and nothing secret-shaped can be read back
  #[test]
  fn no_login_token_path_or_list_is_written_and_none_is_read() {
    let mut s = changed();
    s.ping_file.set("/home/someone/private/ding.wav");
    s.font_family.set("My Private Font");
    let out = text(&s);
    for secret in ["someone", "private", "Private", "ding.wav"] {
      assert!(!out.contains(secret), "{secret} is in the file");
    }
    // every key in it is a row of the table: a mapped ext key, a site name for one, or a row id of ours
    let f: Value = serde_json::from_str(&out).unwrap();
    let ext: Vec<&str> = keys();
    let site = bridged();
    for k in f["sync"]["ui_settings"].as_object().unwrap().keys() {
      assert!(ext.contains(&k.as_str()) && text_cap(k).is_none(), "{k}");
    }
    for k in f["settings"].as_object().unwrap().keys() {
      assert!(site.iter().any(|(_, w)| w == k), "{k}");
    }
    for k in f["desktop"].as_object().unwrap().keys() {
      assert!(own().any(|d| d.id == k), "{k}");
    }
    // a file that carries them anyway: not one is read, each is counted as no row of ours
    let sneaky = json!({ "kind": "heatsync-settings", "version": 1,
      "sync": { "ui_settings": { "viMode": true, "access_token": "x", "password": "y", "chatFilterRules": "[]" } },
      "desktop": { "ping_file": "/etc/passwd", "login": "me", "token": "t" } });
    let (got, took) = import(&sneaky.to_string(), &Settings::default()).unwrap();
    assert_eq!((got, took), (Settings { vi: true, ..Settings::default() }, Took { took: 1, left: 6 }));
  }
}
