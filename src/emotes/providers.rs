// fetch + parse 7tv / bttv / ffz / kick sets. every response is hostile: bounded, urls allowlisted
use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use super::{Emote, MAX_SET, Provider, Set, valid_name};
use crate::heatsync::content::{Cw, cw_mask};
use crate::images::url::allowed;
use crate::net::http;

// bttv's overlay globals carry no zero-width flag in the api; every client hardcodes them
// a channel or global emote set (7tv / bttv / ffz): thousands of emotes, a few MiB at most
const MAX_SET_BODY: usize = 4 << 20;

const BTTV_ZERO_WIDTH: [&str; 8] =
  ["SoSnowy", "IceCold", "SantaHat", "TopHat", "ReinDeer", "CandyCane", "cvMask", "cvHazmat"];

fn put(set: &mut Set, name: &str, e: Emote) {
  if set.len() < MAX_SET && valid_name(name) && allowed(&e.url) {
    set.entry(name.into()).or_insert(e);
  }
}

// `more` under `set`: a name already there keeps its emote, and the whole stays within MAX_SET
pub fn merge(set: &mut Set, more: Set) {
  for (n, e) in more {
    if set.len() >= MAX_SET {
      break;
    }
    set.entry(n).or_insert(e);
  }
}

pub async fn fetch(http: &reqwest::Client, url: &str) -> Result<Value, String> {
  let r = http.get(url).send().await.map_err(|e| e.to_string())?;
  http::slowed(&r);
  if r.status() == reqwest::StatusCode::NOT_FOUND {
    // channel simply doesn't use this provider
    return Ok(Value::Null);
  }
  if !r.status().is_success() {
    return Err(format!("http {}", r.status().as_u16()));
  }
  http::capped_json(Ok(r), MAX_SET_BODY).await
}

// ---- 7tv: v3 emote set { emotes: [{ name, flags, data: { host: { url, files } } }] }

#[derive(Deserialize)]
struct StvEmote {
  name: String,
  #[serde(default)]
  flags: u32,
  data: Option<StvData>,
}

#[derive(Deserialize)]
struct StvData {
  host: StvHost,
  #[serde(default)]
  flags: u32,
  // uploader-written, noisy and untrusted: only a season word in it is ever read (law::seasons)
  #[serde(default)]
  tags: Option<Vec<Value>>,
}

#[derive(Deserialize)]
struct StvHost {
  url: String,
  #[serde(default)]
  files: Vec<StvFile>,
}

#[derive(Deserialize)]
struct StvFile {
  name: String,
  #[serde(default)]
  width: u16,
  #[serde(default)]
  height: u16,
}

pub fn seventv(set: &Value) -> Set {
  let mut out = Set::new();
  let Some(list) = set.get("emotes").and_then(Value::as_array) else {
    return out;
  };
  for v in list.iter().take(MAX_SET) {
    let Ok(e) = StvEmote::deserialize(v) else { continue };
    let Some(d) = e.data else { continue };
    // 1x.webp: always present, decodes everywhere (avif doesn't)
    let file = d.host.files.iter().find(|f| f.name == "1x.webp");
    let (w, h) = file.map_or((0, 0), |f| (f.width, f.height));
    let base = d.host.url.strip_prefix("//").unwrap_or(&d.host.url);
    // zero-width: active-emote flag bit 0 or the emote's own flag bit 8 (ext checks flags & 257)
    let zero_width = e.flags & 1 != 0 || d.flags & 256 != 0;
    let tags: Vec<&str> = d.tags.iter().flatten().filter_map(Value::as_str).collect();
    let season = crate::law::seasons::season_of_tags(&tags);
    let (url, cw) = (format!("https://{base}/1x.webp").into(), seventv_cw(d.flags as u64));
    put(&mut out, &e.name, Emote { url, w, h, zero_width, season, cw });
  }
  out
}

// the emote's own flags (`data.flags`, never the set entry's): 7tv's moderators marked it sexual (bit 16).
// the only flag 7tv has; heatsync's scanner adds the rest (`stamp`)
pub fn seventv_cw(flags: u64) -> crate::heatsync::content::Cw {
  const SEXUAL: u64 = 1 << 16;
  if flags & SEXUAL != 0 { crate::heatsync::content::Cat::Sexual.bit() } else { 0 }
}

// the id of the channel's active 7tv set (inline, or named when 7tv left the inline copy null)
pub fn seventv_set_id(user: &Value) -> Option<Box<str>> {
  let id = user.get("emote_set").and_then(|s| s.get("id")).or_else(|| user.get("emote_set_id"))?.as_str()?;
  super::live::valid_id(id).then(|| id.into())
}

// the broadcaster's 7tv user id
pub fn seventv_user_id(user: &Value) -> Option<Box<str>> {
  let id = user.get("user")?.get("id")?.as_str()?;
  super::live::valid_id(id).then(|| id.into())
}

pub fn seventv_user(user: &Value) -> Set {
  user.get("emote_set").map(seventv).unwrap_or_default()
}

// ---- bttv: [{ id, code }] (global) / { channelEmotes, sharedEmotes } (channel)

fn bttv_list(list: Option<&Value>, out: &mut Set) {
  let Some(list) = list.and_then(Value::as_array) else {
    return;
  };
  for v in list {
    let (Some(id), Some(code)) = (v.get("id").and_then(Value::as_str), v.get("code").and_then(Value::as_str)) else {
      continue;
    };
    if !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
      continue;
    }
    let zero_width = BTTV_ZERO_WIDTH.contains(&code);
    let e = Emote {
      url: format!("https://cdn.betterttv.net/emote/{id}/1x.webp").into(),
      w: 0,
      h: 0,
      zero_width,
      season: None,
      cw: 0,
    };
    put(out, code, e);
  }
}

pub fn bttv_global(v: &Value) -> Set {
  let mut out = Set::new();
  bttv_list(Some(v), &mut out);
  out
}

pub fn bttv_channel(v: &Value) -> Set {
  let mut out = Set::new();
  bttv_list(v.get("channelEmotes"), &mut out);
  bttv_list(v.get("sharedEmotes"), &mut out);
  out
}

// ---- ffz: { sets: { "<id>": { emoticons: [{ name, width, height, urls, animated, modifier }] } } }

pub fn ffz(v: &Value, only: Option<&[u64]>) -> Set {
  let mut out = Set::new();
  let Some(sets) = v.get("sets").and_then(Value::as_object) else {
    return out;
  };
  for (id, set) in sets {
    if let Some(only) = only
      && !id.parse().is_ok_and(|n: u64| only.contains(&n))
    {
      continue;
    }
    let Some(list) = set.get("emoticons").and_then(Value::as_array) else {
      continue;
    };
    for e in list {
      // modifier emotes (ffzX…) are tokens, not images
      if e.get("modifier").and_then(Value::as_bool) == Some(true) {
        continue;
      }
      let Some(name) = e.get("name").and_then(Value::as_str) else {
        continue;
      };
      let url = e
        .get("animated")
        .and_then(|a| a.get("1"))
        .or_else(|| e.get("urls").and_then(|u| u.get("1")))
        .and_then(Value::as_str);
      let Some(url) = url else { continue };
      let url = if let Some(r) = url.strip_prefix("//") { format!("https://{r}") } else { url.to_owned() };
      let dim = |k| e.get(k).and_then(Value::as_u64).unwrap_or(0).min(u16::MAX as u64) as u16;
      put(
        &mut out,
        name,
        Emote { url: url.into(), w: dim("width"), h: dim("height"), zero_width: false, season: None, cw: 0 },
      );
    }
  }
  out
}

// heatsync's global catalog (`/api/emotes`): only its twitch rows, the globals + unlocks twitch
// itself serves no anonymous api for
pub fn twitch_global(v: &Value) -> Set {
  let mut out = Set::new();
  // the catalog answers `{"emotes": [...]}`; a bare array is accepted too
  let Some(rows) = v.get("emotes").unwrap_or(v).as_array() else { return out };
  for e in rows.iter().take(5000).filter(|e| e.get("provider").and_then(Value::as_str) == Some("twitch")) {
    let (Some(name), Some(url)) = (e.get("name").and_then(Value::as_str), e.get("url").and_then(Value::as_str)) else {
      continue;
    };
    // 1.0 is the 28px size; the catalog lists 3.0
    let url = url.strip_suffix("/3.0").map_or_else(|| url.to_owned(), |b| format!("{b}/1.0"));
    // the catalog lists the light-theme art; this window is dark
    let url = url.replace("/light/", "/dark/");
    put(&mut out, name, Emote { url: url.into(), w: 0, h: 0, zero_width: false, season: None, cw: 0 });
  }
  out
}

// ---- kick: [{ slug, emotes }, { name: "Global", emotes }, { name: "Emojis", emotes }], each emote
// { id, name, subscribers_only }. "Emojis" is kick's unicode reskin, skipped as every provider skips
// emoji; a sub-only emote is no one's to send, so it is not offered (the ext's pool drops it too)
pub fn kick(v: &Value) -> Set {
  let mut out = Set::new();
  let sets = v.as_array().into_iter().flatten().filter(|s| s.get("name").and_then(Value::as_str) != Some("Emojis"));
  for e in sets.filter_map(|s| s.get("emotes")?.as_array()).flatten() {
    if e.get("subscribers_only").and_then(Value::as_bool) == Some(true) {
      continue;
    }
    let (Some(id), Some(name)) = (e.get("id").and_then(Value::as_u64), e.get("name").and_then(Value::as_str)) else {
      continue;
    };
    put(&mut out, name, Emote { url: super::kick_url(id).into(), w: 0, h: 0, zero_width: false, season: None, cw: 0 });
  }
  out
}

// the slug is checked by the caller (`ident::relay_key`): it goes in a path
pub fn kick_url(slug: &str) -> String {
  format!("https://kick.com/emotes/{slug}")
}

pub fn ffz_global(v: &Value) -> Set {
  let defaults: Vec<u64> = v
    .get("default_sets")
    .and_then(Value::as_array)
    .map(|a| a.iter().filter_map(Value::as_u64).collect())
    .unwrap_or_default();
  ffz(v, Some(&defaults))
}

pub const HEATSYNC_GLOBAL: &str = "https://heatsync.org/api/emotes";
pub const TWITCH_GLOBAL: &str = "https://heatsync.org/api/emotes/twitch/global";
pub const SEVENTV_GLOBAL: &str = "https://7tv.io/v3/emote-sets/global";
pub const BTTV_GLOBAL: &str = "https://api.betterttv.net/3/cached/emotes/global";
pub const FFZ_GLOBAL: &str = "https://api.frankerfacez.com/v1/set/global";

pub fn channel_urls(room_id: &str) -> [(Provider, String); 3] {
  [
    (Provider::SevenTv, format!("https://7tv.io/v3/users/twitch/{room_id}")),
    (Provider::Bttv, format!("https://api.betterttv.net/3/cached/users/twitch/{room_id}")),
    (Provider::Ffz, format!("https://api.frankerfacez.com/v1/room/id/{room_id}")),
  ]
}

// heatsync's copy of a channel's 7tv/bttv/ffz emotes (`/api/channel/<login>/emotes`): what each provider
// last confirmed there, kept through its outages. None for a name that is no twitch login: it goes in a path
pub fn kept_url(origin: &str, ch: &str) -> Option<String> {
  crate::model::ident::twitch_room(ch).then(|| format!("{origin}/api/channel/{ch}/emotes"))
}

// one provider's rows out of that copy: `{ emotes: [{ name, url, provider, zeroWidth }] }`, behind the same
// gates as any heatsync row (name, host, hidden categories). it stands in while the provider itself is not
// answering, and the provider's own answer replaces it. each picture is named as that answer names it (the
// 1x file: the copy lists ffz at 2x, bttv with no format, 7tv at 2x where it saw no 1x), so the swap back
// reloads nothing; the copy's sizes are another file's, so the size is read off the picture
pub fn kept(p: Provider, v: &Value, origin: &str) -> Set {
  let tag = match p {
    Provider::SevenTv => "7tv",
    Provider::Bttv => "bttv",
    Provider::Ffz => "ffz",
    Provider::Twitch | Provider::Kick => return Set::new(),
  };
  let rows = v.get("emotes").and_then(Value::as_array).into_iter().flatten();
  let mine: Vec<&Value> =
    rows.filter(|r| r.get("provider").and_then(Value::as_str) == Some(tag)).take(MAX_SET).collect();
  let mut set = crate::heatsync::senders::parse_owner(&serde_json::json!({ "emotes": mine }), origin);
  for (name, e) in &mut set {
    let (dir, file) = e.url.rsplit_once('/').unwrap_or((&e.url, ""));
    let same = match p {
      Provider::SevenTv if file != "1x.webp" => Some(format!("{dir}/1x.webp")),
      Provider::Bttv if file == "1x" => Some(format!("{dir}/1x.webp")),
      Provider::Ffz if file == "2" => Some(format!("{dir}/1")),
      _ => None,
    };
    if let Some(u) = same {
      e.url = u.into();
    }
    e.zero_width |= p == Provider::Bttv && BTTV_ZERO_WIDTH.contains(&&**name);
    (e.w, e.h) = (0, 0);
  }
  set
}

// heatsync's flags on a twitch channel's 7tv, bttv and ffz emotes, read off the same copy (its `nsfw` and
// `cw_cats`): what the scanner knows about each, by provider and emote id. the providers' own answers carry
// none of it (bttv and ffz have no flag at all, 7tv only its sexual bit), so this is what lets a twitch room
// hide them (the ext's stampThirdPartyFlags). by id, not name: a renamed or swapped emote is never taken for
// another. a clean row is not kept
pub type Flags = HashMap<Provider, HashMap<Box<str>, Cw>>;

pub fn flags(v: &Value) -> Flags {
  let mut out = Flags::new();
  for r in v.get("emotes").and_then(Value::as_array).into_iter().flatten().take(3 * MAX_SET) {
    let p = match r.get("provider").and_then(Value::as_str) {
      Some("7tv") => Provider::SevenTv,
      Some("bttv") => Provider::Bttv,
      Some("ffz") => Provider::Ffz,
      _ => continue,
    };
    let cw = cw_mask(r);
    let Some(id) = r.get("url").and_then(Value::as_str).and_then(emote_id) else { continue };
    if cw != 0 {
      *out.entry(p).or_default().entry(id.into()).or_default() |= cw;
    }
  }
  out
}

// the provider's emote id in one of its cdn urls (`…/emote/<id>/…`: 7tv, bttv and ffz all spell it so)
pub fn emote_id(url: &str) -> Option<&str> {
  let (_, rest) = url.split_once("/emote/")?;
  rest.split('/').next().filter(|i| super::live::valid_id(i))
}

// the providers whose answers say nothing of heatsync's scan: a twitch room's sets from them are held until heatsync's
// flags land (`Emotes::set`)
pub fn third_party(p: Provider) -> bool {
  matches!(p, Provider::SevenTv | Provider::Bttv | Provider::Ffz)
}

// one provider's set as heatsync flags it: each emote gains what heatsync knows about it (7tv's own bit stays)
pub fn stamp(p: Provider, set: &mut Set, flags: &Flags) {
  let Some(known) = flags.get(&p).filter(|k| !k.is_empty()) else { return };
  for e in set.values_mut() {
    if let Some(cw) = emote_id(&e.url).and_then(|id| known.get(id)) {
      e.cw |= cw;
    }
  }
}

pub fn parse_channel(p: Provider, v: &Value) -> Set {
  match p {
    Provider::SevenTv => seventv_user(v),
    Provider::Bttv => bttv_channel(v),
    Provider::Ffz => ffz(v, None),
    // twitch channel emotes come positioned in the irc tag, never as a set; kick's come by slug
    Provider::Twitch | Provider::Kick => Set::new(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  // the provider is down: heatsync's copy of what it last said stands in, one provider's rows at a time
  #[test]
  fn heatsyncs_copy_of_a_channel_gives_one_providers_emotes() {
    let v = json!({ "degraded": true, "lastFresh": { "7tv": "2026-11-22T10:00:00.000Z" }, "emotes": [
      { "name": "Seven", "url": "https://cdn.7tv.app/emote/01ABC/1x.webp", "provider": "7tv", "id": "01ABC", "zeroWidth": true, "width": 32, "height": 32 },
      { "name": "Better", "url": "https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x", "provider": "bttv", "id": "x" },
      { "name": BTTV_ZERO_WIDTH[0], "url": "https://cdn.betterttv.net/emote/5e76d338d6581c3724c0f0b2/1x", "provider": "bttv", "id": "y" },
      { "name": "Franker", "url": "https://cdn.frankerfacez.com/emote/128054/2", "provider": "ffz", "id": "128054", "width": 56, "height": 56 },
      { "name": "Moving", "url": "https://cdn.frankerfacez.com/emote/9/animated/2", "provider": "ffz", "id": "9" },
      { "name": "Evil", "url": "https://evil.example/x/1x.webp", "provider": "7tv", "id": "e" },
      { "name": "bad name", "url": "https://cdn.7tv.app/emote/01ABD/1x.webp", "provider": "7tv", "id": "f" },
      { "name": "Flagged", "url": "https://cdn.7tv.app/emote/01ABE/1x.webp", "provider": "7tv", "id": "g", "nsfw": true },
      { "name": "Seven", "url": "https://cdn.7tv.app/emote/SECOND/1x.webp", "provider": "7tv", "id": "h" },
      { "name": "NoProvider", "url": "https://cdn.7tv.app/emote/01ABF/1x.webp" },
      "junk", 7
    ]});
    crate::heatsync::content::set_shown([]);
    let stv = kept(Provider::SevenTv, &v, "https://h");
    assert_eq!(stv.len(), 2, "its own rows only, behind the usual gates: {:?}", stv.keys());
    assert!(stv["Flagged"].hidden() && !stv["Seven"].hidden(), "a flagged one is held with its flag, not drawn");
    let seven = &stv["Seven"];
    assert_eq!(
      (&*seven.url, seven.zero_width),
      ("https://cdn.7tv.app/emote/01ABC/1x.webp", true),
      "the first of a name"
    );
    assert_eq!((seven.w, seven.h), (0, 0), "the size is read off the picture, never taken from another file's");
    let bttv = kept(Provider::Bttv, &v, "https://h");
    assert_eq!(bttv.len(), 2, "{:?}", bttv.keys());
    assert_eq!(
      &*bttv["Better"].url, "https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x.webp",
      "the file bttv's own answer names"
    );
    assert!(bttv[BTTV_ZERO_WIDTH[0]].zero_width && !bttv["Better"].zero_width, "bttv's overlays are known by name");
    let big =
      json!({ "emotes": [{ "name": "Big", "url": "https://cdn.7tv.app/emote/01ABC/2x.webp", "provider": "7tv" }] });
    assert_eq!(
      &*kept(Provider::SevenTv, &big, "https://h")["Big"].url,
      "https://cdn.7tv.app/emote/01ABC/1x.webp",
      "never a 2x file at 1x"
    );
    let ffz = kept(Provider::Ffz, &v, "https://h");
    assert_eq!(
      &*ffz["Franker"].url, "https://cdn.frankerfacez.com/emote/128054/1",
      "the 1x file, as ffz's own answer gives"
    );
    assert_eq!(&*ffz["Moving"].url, "https://cdn.frankerfacez.com/emote/9/animated/1");
    assert_eq!((ffz["Franker"].w, ffz["Franker"].h), (0, 0));
    for p in [Provider::Twitch, Provider::Kick] {
      assert!(kept(p, &v, "https://h").is_empty(), "the copy holds 7tv, bttv and ffz only");
    }
    for junk in [json!(null), json!({}), json!({"emotes": "x"}), json!([1, 2])] {
      assert!(kept(Provider::SevenTv, &junk, "https://h").is_empty());
    }
  }

  #[test]
  fn the_copys_address_takes_a_twitch_login_and_nothing_else() {
    assert_eq!(kept_url("https://h", "forsen_1").unwrap(), "https://h/api/channel/forsen_1/emotes");
    for bad in ["", "..", "a/b", "a?b", "Forsen", "x-qc", "a b", "a%2f", "aaaaaaaaaaaaaaaaaaaaaaaaaa"] {
      assert!(kept_url("https://h", bad).is_none(), "{bad}");
    }
  }

  #[test]
  fn heatsync_catalog_twitch_rows_only() {
    let v = json!([
      {"name": "Kappa", "provider": "twitch", "url": "https://static-cdn.jtvnw.net/emoticons/v2/25/static/dark/3.0"},
      {"name": "OMEGALUL", "provider": "7tv", "url": "https://cdn.7tv.app/emote/x/1x.webp"},
      {"name": "evil", "provider": "twitch", "url": "https://evil.example/x"},
    ]);
    let s = twitch_global(&v);
    assert_eq!(s.len(), 1);
    assert!(s["Kappa"].url.ends_with("/dark/1.0"));
    // the live catalog wraps the rows: `{"emotes": [...]}`
    let wrapped = json!({"emotes": [{"name": "Kappa", "provider": "twitch", "url": "https://static-cdn.jtvnw.net/emoticons/v2/25/static/light/1.0"}]});
    assert!(twitch_global(&wrapped)["Kappa"].url.ends_with("/dark/1.0"));
  }
  #[test]
  fn twitch_globals_merge_first_wins() {
    let row = |n: &str, id: &str| serde_json::json!({ "name": n, "provider": "twitch", "url": format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/1.0") });
    let mut set = twitch_global(&serde_json::json!({ "emotes": [row("LUL", "425618"), row("Kappa", "25")] }));
    merge(&mut set, twitch_global(&serde_json::json!({ "emotes": [row("Kappa", "999"), row("PrideFloat", "1")] })));
    assert_eq!(set.len(), 3);
    assert!(set["Kappa"].url.contains("/25/"), "the ext's list wins a name both have");
    assert!(set.contains_key("LUL") && set.contains_key("PrideFloat"));
  }

  #[test]
  fn seventv_parses_and_flags_zero_width() {
    let v = json!({"emotes": [
      {"name": "catJAM", "flags": 0, "data": {"flags": 0, "host": {"url": "//cdn.7tv.app/emote/abc", "files": [{"name": "1x.webp", "width": 32, "height": 32}]}}},
      {"name": "RainTime", "flags": 1, "data": {"flags": 0, "host": {"url": "//cdn.7tv.app/emote/zw", "files": []}}},
      {"name": "evil", "data": {"host": {"url": "//evil.example/x", "files": []}}},
      {"name": "has space", "data": {"host": {"url": "//cdn.7tv.app/emote/y", "files": []}}},
    ]});
    let s = seventv(&v);
    assert_eq!(&*s["catJAM"].url, "https://cdn.7tv.app/emote/abc/1x.webp");
    assert_eq!((s["catJAM"].w, s["catJAM"].h), (32, 32));
    assert!(s["RainTime"].zero_width);
    assert!(!s.contains_key("evil"));
    assert!(!s.contains_key("has space"));
    assert!(s["catJAM"].season.is_none(), "an untagged emote has no season");
  }

  #[test]
  fn seventv_tags_set_a_season_only_when_a_tag_is_a_season_word() {
    use crate::law::Season;
    let row = |name: &str, tags: Value| json!({"name": name, "flags": 0, "data": {"flags": 0, "tags": tags, "host": {"url": "//cdn.7tv.app/emote/x", "files": []}}});
    let v = json!({"emotes": [
      row("a", json!(["higher", "XMAS"])),
      row("b", json!(["spooky"])),
      row("c", json!(["higher", "better", "xmasy"])),
      row("d", json!(null)),
      row("e", json!([7, null, "santa"])),
    ]});
    let s = seventv(&v);
    assert_eq!(s["a"].season, Some(Season::Christmas));
    assert_eq!(s["b"].season, Some(Season::Halloween));
    assert_eq!(s["c"].season, None);
    assert_eq!(s["d"].season, None, "null tags still load the emote");
    assert_eq!(s["e"].season, Some(Season::Christmas), "a non-string tag is skipped, not fatal");
  }

  #[test]
  fn bttv_channel_and_zero_width() {
    let v = json!({"channelEmotes": [{"id": "5f1b0186cf6d2144653d2970", "code": "catJAM"}], "sharedEmotes": [{"id": "567b5b520e984428652809b6", "code": "SoSnowy"}, {"id": "../x", "code": "bad"}]});
    let s = bttv_channel(&v);
    assert!(s.contains_key("catJAM"));
    assert!(s["SoSnowy"].zero_width);
    assert!(!s.contains_key("bad"));
  }

  #[test]
  fn ffz_skips_modifiers_and_filters_global_sets() {
    let v = json!({"default_sets": [3], "sets": {
      "3": {"emoticons": [{"name": "LilZ", "width": 28, "height": 28, "urls": {"1": "https://cdn.frankerfacez.com/emote/1/1"}}, {"name": "ffzX", "modifier": true, "urls": {"1": "https://cdn.frankerfacez.com/emote/2/1"}}]},
      "4": {"emoticons": [{"name": "Hidden", "urls": {"1": "https://cdn.frankerfacez.com/emote/3/1"}}]}
    }});
    let s = ffz_global(&v);
    assert!(s.contains_key("LilZ"));
    assert!(!s.contains_key("ffzX"));
    assert!(!s.contains_key("Hidden"));
  }

  #[test]
  fn kick_takes_the_channel_and_globals_but_not_emoji_or_sub_only() {
    let v = json!([
      {"slug": "xqc", "emotes": [{"id": 1153261, "name": "xqcLK", "subscribers_only": false}, {"id": 9, "name": "xqcSub", "subscribers_only": true}]},
      {"name": "Global", "emotes": [{"id": 37245, "name": "peepoDJ", "subscribers_only": false}, {"id": "7", "name": "strId"}, {"id": 8, "name": "has space"}]},
      {"name": "Emojis", "emotes": [{"id": 1730752, "name": "emojiAngel", "subscribers_only": false}]},
    ]);
    let s = kick(&v);
    assert_eq!(&*s["peepoDJ"].url, "https://files.kick.com/emotes/37245/fullsize");
    assert!(s.contains_key("xqcLK"));
    assert_eq!(s.len(), 2, "{:?}", s.keys());
  }

  #[test]
  fn junk_is_empty_not_panic() {
    for v in [json!(null), json!([]), json!({"emotes": 5}), json!({"sets": {"1": {"emoticons": [1, null]}}})] {
      assert!(seventv(&v).is_empty());
      assert!(bttv_channel(&v).is_empty());
      assert!(ffz(&v, None).is_empty());
      assert!(kick(&v).is_empty());
    }
    assert!(kick(&json!([null, {"emotes": 5}, {"emotes": [null, 3]}])).is_empty());
  }
}
