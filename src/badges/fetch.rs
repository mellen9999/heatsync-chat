// badge sources. twitch via the public web gql (no auth), ffz + chatterino via their id lists
use serde_json::{Value, json};

use super::{Badge, TwitchSet, UserBadges, key};
use crate::images::url::allowed;
use crate::model::color::parse_hex;
use crate::net::{Out, http};

// the twitch badge gql answer
const MAX_GQL: usize = 1 << 20;
const GQL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const MAX_USERS: usize = 100_000;
const MAX_BADGES: usize = 2000;
const MAX_KICK: usize = 1 << 20;
const MAX_KICK_TIERS: usize = 100;
const KICK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

fn twitch_set(list: Option<&Value>) -> TwitchSet {
  let mut out = TwitchSet::new();
  for b in list.and_then(Value::as_array).into_iter().flatten().take(MAX_BADGES) {
    let (Some(url), Some(set), Some(ver)) = (
      b.get("imageURL").and_then(Value::as_str),
      b.get("setID").and_then(Value::as_str),
      b.get("version").and_then(Value::as_str),
    ) else {
      continue;
    };
    if !allowed(url) {
      continue;
    }
    out.insert(key(set, ver), Badge { url: url.into(), bg: None });
  }
  out
}

// the `data` of an answer, or why twitch's gql is not giving one (badges/gql.rs)
async fn gql(http: &reqwest::Client, query: &str, out: &Out) -> Result<Value, String> {
  let body = json!({ "query": query }).to_string();
  let v = super::gql::ask(http, body, GQL_TIMEOUT, MAX_GQL, out).await.map_err(|e| e.to_string())?;
  Ok(v.get("data").cloned().unwrap_or(Value::Null))
}

// the global set. a missing `badges` list is twitch having changed the query, not "no badges": an error,
// so it is asked again later and not shown as an empty set
pub async fn twitch_global(http: &reqwest::Client, out: &Out) -> Result<TwitchSet, String> {
  global_set(&gql(http, "{ badges { imageURL(size: NORMAL) setID version } }", out).await?)
}

fn global_set(d: &Value) -> Result<TwitchSet, String> {
  match d.get("badges") {
    Some(l) if l.is_array() => Ok(twitch_set(Some(l))),
    _ => Err(super::gql::Fail::Shape.to_string()),
  }
}

// a channel's own set. when twitch's gql has stopped answering, heatsync's server has the same art (it asks
// helix): the channel's set is read from there, merged with the global one
pub async fn twitch_channel(http: &reqwest::Client, login: &str, out: &Out) -> Result<TwitchSet, String> {
  match from_gql(http, login, out).await {
    Ok(s) => Ok(s),
    Err(e) => from_server(http, login).await.map_err(|why| format!("{e}; heatsync: {why}")),
  }
}

async fn from_gql(http: &reqwest::Client, login: &str, out: &Out) -> Result<TwitchSet, String> {
  // login is validated by the caller ([a-z0-9_]); never interpolate anything else
  let q = format!("{{ user(login: \"{login}\") {{ broadcastBadges {{ imageURL(size: NORMAL) setID version }} }} }}");
  channel_set(&gql(http, &q, out).await?)
}

fn channel_set(d: &Value) -> Result<TwitchSet, String> {
  match d.get("user") {
    // no such channel: nothing to show, and nothing wrong
    Some(Value::Null) => Ok(TwitchSet::new()),
    Some(u) if u.get("broadcastBadges").is_some() => Ok(twitch_set(u.get("broadcastBadges"))),
    _ => Err(super::gql::Fail::Shape.to_string()),
  }
}

// heatsync's `/api/badges/twitch/{login}`: `{"badges": {"set/version": url}}`, the global and the channel's
async fn from_server(http: &reqwest::Client, login: &str) -> Result<TwitchSet, String> {
  let req = http.get(format!("{}/api/badges/twitch/{login}", crate::net::ORIGIN)).timeout(GQL_TIMEOUT);
  let v = http::capped_json(req.send().await, MAX_GQL).await?;
  server_set(&v).ok_or_else(|| "answer changed shape".to_owned())
}

fn server_set(v: &Value) -> Option<TwitchSet> {
  let map = v.get("badges")?.as_object()?;
  let mut out = TwitchSet::new();
  for (k, url) in map.iter().take(MAX_BADGES) {
    let (Some((set, ver)), Some(url)) = (k.split_once('/'), url.as_str()) else { continue };
    if allowed(url) {
      out.insert(key(set, ver), Badge { url: url.into(), bg: None });
    }
  }
  Some(out)
}

// a channel's own ffz mod and vip art (`/v1/room/id/{id}`), standing in for twitch's moderator/1 and
// vip/1 there like the ext: 2x first, then 1x (mod also `moderator_badge`). glyphs on transparency, so
// each sits on its tile: mod green, vip black
pub fn ffz_room(v: &Value) -> TwitchSet {
  let mut out = TwitchSet::new();
  let Some(room) = v.get("room") else { return out };
  let pick = |k: &str| room.get(k).and_then(|u| u.get("2").or_else(|| u.get("1"))).and_then(Value::as_str);
  let rows = [
    (
      "moderator",
      pick("mod_urls").or_else(|| room.get("moderator_badge").and_then(Value::as_str)),
      crate::ui::theme::MOD_BADGE,
    ),
    ("vip", pick("vip_badge"), crate::ui::theme::BLACK),
  ];
  for (set, url, bg) in rows {
    let Some(url) = url else { continue };
    let url = url.strip_prefix("//").map_or_else(|| url.to_owned(), |r| format!("https://{r}"));
    if url.len() <= 512 && allowed(&url) {
      out.insert(key(set, "1"), Badge { url: url.into(), bg: Some(bg) });
    }
  }
  out
}

pub fn ffz(v: &Value) -> UserBadges {
  let mut out = UserBadges::default();
  let mut index = std::collections::HashMap::new();
  for b in v.get("badges").and_then(Value::as_array).into_iter().flatten().take(MAX_BADGES) {
    let (Some(id), Some(url)) =
      (b.get("id").and_then(Value::as_u64), b.get("urls").and_then(|u| u.get("1")).and_then(Value::as_str))
    else {
      continue;
    };
    if !allowed(url) {
      continue;
    }
    let bg = b.get("color").and_then(Value::as_str).and_then(parse_hex);
    index.insert(id.to_string(), out.list.len() as u16);
    out.list.push(Badge { url: url.into(), bg });
  }
  let mut n = 0;
  for (id, users) in v.get("users").and_then(Value::as_object).into_iter().flatten() {
    let Some(&i) = index.get(id) else { continue };
    for u in users.as_array().into_iter().flatten().filter_map(Value::as_u64) {
      if n >= MAX_USERS {
        return out;
      }
      out.users.entry(u).or_default().push(i);
      n += 1;
    }
  }
  out
}

// bttv's badge list (`/3/cached/badges`): one flat picture per row, held by the twitch id in `providerId`.
// the art is svg (drawn by `images::svg`); a row with any other kind of url is skipped
pub fn bttv(v: &Value) -> UserBadges {
  let mut out = UserBadges::default();
  let mut index: std::collections::HashMap<Box<str>, u16> = std::collections::HashMap::new();
  for row in v.as_array().into_iter().flatten().take(MAX_USERS) {
    let (Some(id), Some(badge)) =
      (row.get("providerId").and_then(Value::as_str).and_then(|s| s.parse::<u64>().ok()), row.get("badge"))
    else {
      continue;
    };
    let url = badge.get("svg").and_then(Value::as_str).filter(|u| allowed(u) && u.ends_with(".svg"));
    let Some(url) = url else { continue };
    let i = match index.get(url) {
      Some(&i) => i,
      None if out.list.len() < MAX_BADGES => {
        let i = out.list.len() as u16;
        out.list.push(Badge { url: url.into(), bg: None });
        index.insert(url.into(), i);
        i
      }
      None => continue,
    };
    out.users.entry(id).or_default().push(i);
  }
  out
}

pub fn chatterino(v: &Value) -> UserBadges {
  let mut out = UserBadges::default();
  let mut n = 0;
  for b in v.get("badges").and_then(Value::as_array).into_iter().flatten().take(200) {
    let Some(url) = b.get("image1").and_then(Value::as_str).filter(|u| allowed(u)) else { continue };
    let i = out.list.len() as u16;
    out.list.push(Badge { url: url.into(), bg: None });
    for u in b.get("users").and_then(Value::as_array).into_iter().flatten() {
      let id = u.as_u64().or_else(|| u.as_str().and_then(|s| s.parse().ok()));
      if let Some(id) = id
        && n < MAX_USERS
      {
        out.users.entry(id).or_default().push(i);
        n += 1;
      }
    }
  }
  out
}

// a kick channel's subscriber badge art (`subscriber_badges[{months, badge_image:{src}}]` of the public
// channel json, what the ext's kick_channel_badges reads): months → picture, only pictures on the host
// allowlist. a channel with none gives an empty list
pub fn kick_subs(v: &Value) -> Vec<(u32, Box<str>)> {
  let mut out: Vec<(u32, Box<str>)> = Vec::new();
  for b in v.get("subscriber_badges").and_then(Value::as_array).into_iter().flatten().take(MAX_KICK_TIERS) {
    let months = b.get("months").and_then(|m| m.as_u64().or_else(|| m.as_str()?.trim().parse().ok()));
    let src = b.pointer("/badge_image/src").and_then(Value::as_str);
    if let (Some(m), Some(src)) = (months.filter(|m| (1..=1200).contains(m)), src)
      && allowed(src)
      && !out.iter().any(|o| u64::from(o.0) == m)
    {
      out.push((m as u32, src.into()));
    }
  }
  out
}

pub async fn kick_channel(http: &reqwest::Client, slug: &str) -> Result<Vec<(u32, Box<str>)>, String> {
  // slug is checked by the caller (`ident::relay_key`); it goes in a path, so nothing else gets here
  let r = http.get(format!("https://kick.com/api/v2/channels/{slug}")).timeout(KICK_TIMEOUT).send().await;
  Ok(kick_subs(&http::capped_json(r, MAX_KICK).await?))
}

pub const BTTV: &str = "https://api.betterttv.net/3/cached/badges";
pub const FFZ_IDS: &str = "https://api.frankerfacez.com/v1/badges/ids";
pub const CHATTERINO: &str = "https://heatsync.org/api/chatterino-badges";

#[cfg(test)]
mod tests {
  use super::*;

  // heatsync's `/api/badges/twitch/{login}`, the stand-in for a channel's set when the gql is shut
  // twitch changed the query: a field gone is an error that is asked again later, never a quiet empty set
  #[test]
  fn a_changed_badge_answer_is_an_error_but_an_unknown_channel_is_just_empty() {
    let art = "https://static-cdn.jtvnw.net/badges/v1/a/1";
    let one = json!([{"imageURL": art, "setID": "moderator", "version": "1"}]);
    assert_eq!(global_set(&json!({"badges": one})).unwrap().len(), 1);
    assert_eq!(global_set(&json!({"badges": []})).unwrap().len(), 0);
    for moved in [json!({}), json!({"badges": null}), json!({"allBadges": one}), json!({"badges": {"a": 1}})] {
      assert!(global_set(&moved).is_err(), "{moved}");
    }
    assert_eq!(channel_set(&json!({"user": {"broadcastBadges": one}})).unwrap().len(), 1);
    assert_eq!(channel_set(&json!({"user": {"broadcastBadges": null}})).unwrap().len(), 0);
    assert_eq!(channel_set(&json!({"user": null})).unwrap().len(), 0, "no such channel is not a fault");
    for moved in [json!({}), json!({"user": {}}), json!({"user": {"badges": one}}), json!({"user": 4})] {
      assert!(channel_set(&moved).is_err(), "{moved}");
    }
  }

  #[test]
  fn the_server_fallback_reads_set_version_keys_and_only_allowlisted_art() {
    let v = json!({"badges": {
      "moderator/1": "https://static-cdn.jtvnw.net/badges/v1/a/2",
      "subscriber/12": "https://static-cdn.jtvnw.net/badges/v1/b/2",
      "evil/1": "https://evil.example/x", "nokey": "https://static-cdn.jtvnw.net/badges/v1/c/2", "n/1": 7}});
    let s = server_set(&v).unwrap();
    assert_eq!(s.len(), 2);
    assert!(s.contains_key(&key("moderator", "1")) && s.contains_key(&key("subscriber", "12")));
    for bad in [json!({}), json!({"badges": []}), json!({"badges": null}), json!(3)] {
      assert!(server_set(&bad).is_none(), "{bad}");
    }
  }

  #[test]
  fn parses_ffz_and_chatterino() {
    let v = json!({"badges": [{"id": 3, "title": "FFZ Supporter", "color": "#755000", "urls": {"1": "https://cdn.frankerfacez.com/badge/3/1"}}, {"id": 9, "urls": {"1": "https://evil.example/x"}}],
      "users": {"3": [1, 2], "9": [3], "77": [4]}});
    let u = ffz(&v);
    assert_eq!(u.list.len(), 1);
    assert_eq!(u.list[0].bg, Some(0x755000));
    assert_eq!(u.users.get(&1), Some(&vec![0]));
    assert!(!u.users.contains_key(&3));
    let c = chatterino(
      &json!({"badges": [{"tooltip": "top", "image1": "https://fourtf.com/chatterino/badges/topd.png", "users": ["11", 12, "x"]}]}),
    );
    assert_eq!(c.users.len(), 2);
  }

  #[test]
  fn parses_bttv() {
    let dev =
      json!({"type": 1, "description": "NightDev Developer", "svg": "https://cdn.betterttv.net/badges/developer.svg"});
    let v = json!([
      {"providerId": "11785491", "badge": dev},
      {"providerId": "20846357", "badge": dev},
      {"providerId": "5", "badge": {"description": "x", "svg": "https://evil.example/a.svg"}},
      {"providerId": "6", "badge": {"description": "x", "svg": "https://cdn.betterttv.net/badges/a.png"}},
      {"providerId": "nope", "badge": dev},
      {"providerId": "7"}, {"badge": dev}, 4, null
    ]);
    let u = bttv(&v);
    assert_eq!(u.list.len(), 1, "one picture shared by its holders");
    assert_eq!(u.users.len(), 2);
    assert_eq!(u.users.get(&11785491), Some(&vec![0]));
    assert!(bttv(&json!({"badges": 1})).users.is_empty() && bttv(&json!(null)).list.is_empty());
    let many: Vec<Value> = (0..MAX_BADGES as u64 + 50)
      .map(
        |i| json!({"providerId": i.to_string(), "badge": {"svg": format!("https://cdn.betterttv.net/badges/{i}.svg")}}),
      )
      .collect();
    assert_eq!(bttv(&json!(many)).list.len(), MAX_BADGES, "pictures are capped");
  }

  #[test]
  fn twitch_set_filters() {
    let s = twitch_set(Some(
      &json!([{"imageURL": "https://static-cdn.jtvnw.net/badges/v1/a/1", "setID": "moderator", "version": "1", "title": "Moderator"}, {"imageURL": "https://x.example/b", "setID": "s", "version": "1"}]),
    ));
    assert_eq!(s.len(), 1);
    assert!(s.contains_key(&key("moderator", "1")));
  }

  #[test]
  fn kick_tiers_are_months_to_allowlisted_art() {
    let v = json!({"subscriber_badges": [
      {"months": 1, "badge_image": {"src": "https://files.kick.com/channel_subscriber_badges/1/original"}},
      {"months": "3", "badge_image": {"src": "https://files.kick.com/channel_subscriber_badges/3/original"}},
      {"months": 1, "badge_image": {"src": "https://files.kick.com/dupe"}},
      {"months": 6, "badge_image": {"src": "https://evil.example/x"}},
      {"months": 0, "badge_image": {"src": "https://files.kick.com/zero"}},
      {"months": 9, "badge_image": null}, {"months": 12}, 7, null]});
    let t = kick_subs(&v);
    assert_eq!(t.iter().map(|a| a.0).collect::<Vec<_>>(), [1, 3]);
    assert!(t[0].1.ends_with("/1/original"), "first wins");
    for bad in [json!(null), json!({"subscriber_badges": 4}), json!({"subscriber_badges": {}})] {
      assert!(kick_subs(&bad).is_empty());
    }
    let many: Vec<Value> =
      (1..=500).map(|i| json!({"months": i, "badge_image": {"src": "https://files.kick.com/a"}})).collect();
    assert_eq!(kick_subs(&json!({"subscriber_badges": many})).len(), MAX_KICK_TIERS);
  }

  #[test]
  fn ffz_room_mod_and_vip() {
    let v = json!({"room": {
      "mod_urls": {"1": "https://cdn.frankerfacez.com/room-badge/mod/id/1/v/a/1", "2": "https://cdn.frankerfacez.com/room-badge/mod/id/1/v/a/2"},
      "vip_badge": {"1": "//cdn.frankerfacez.com/room-badge/vip/id/1/v/b/1"}
    }});
    let s = ffz_room(&v);
    assert!(s[&key("moderator", "1")].url.ends_with("/2"), "2x first");
    assert_eq!(s[&key("moderator", "1")].bg, Some(crate::ui::theme::MOD_BADGE));
    assert_eq!(&*s[&key("vip", "1")].url, "https://cdn.frankerfacez.com/room-badge/vip/id/1/v/b/1");
    let only_old =
      json!({"room": {"mod_urls": null, "moderator_badge": "https://cdn.frankerfacez.com/room-badge/mod/id/1/v/a/1"}});
    assert_eq!(ffz_room(&only_old).len(), 1);
    let hostile = json!({"room": {"mod_urls": {"2": "https://evil.example/x"}, "vip_badge": {"1": 7}}});
    assert!(ffz_room(&hostile).is_empty());
    assert!(ffz_room(&json!({"room": null})).is_empty() && ffz_room(&json!(3)).is_empty());
  }
}
