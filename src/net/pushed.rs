// the server's "this changed" pushes, read as hostile json: a profile colour, a feed post hidden / edited /
// updated / moderated, a bookmark, the unread count, plus. the server's emits are flat (`{type, ...fields}`);
// the typed protocol wraps some in `data`, so both are read. every id is checked, every list bounded
use serde_json::Value;

use crate::heatsync::content::{Cat, Half};

use crate::model::{color, ident, post};

// usernames a colour frame may name (the server sends the base name and each linked alias)
const MAX_NAMES: usize = 10;
const MAX_CATS: usize = 8;
// the longest reason a warning shows
const MAX_REASON: usize = 300;
// a post count or heat is a number of people: anything past this is a lie
const MAX_COUNT: f64 = 1e9;
// the biggest unread count shown: the server counts its 200 newest anyway
const MAX_UNREAD: u32 = 1_000_000;
// a time in ms since epoch: year 2286, far past any real one
const MAX_MS: u64 = 10_000_000_000_000;

#[derive(Debug, PartialEq)]
pub struct ProfileColor {
  // lowercase logins
  pub names: Vec<Box<str>>,
  pub color: u32,
}

pub struct Edit {
  pub id: Box<str>,
  pub text: Box<str>,
  pub refs: Option<Box<[crate::model::message::HsEmote]>>,
}

pub struct Meta {
  pub id: Box<str>,
  pub replies: Option<u32>,
  pub heat: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub enum Mod {
  Approved,
  // what moderation flagged the post's media for
  Flagged(Vec<Box<str>>),
}

// the fields of a frame: the frame itself, or its `data` object
fn body(v: &Value) -> &Value {
  v.get("data").filter(|d| d.is_object()).unwrap_or(v)
}

// a post id as the server writes it: base36, lowercased for lookups
fn post_id(v: Option<&Value>) -> Option<Box<str>> {
  v.and_then(Value::as_str).filter(|i| post::id_ok(i)).map(|i| i.to_ascii_lowercase().into())
}

fn count(v: Option<&Value>) -> Option<u32> {
  // a count is a whole number: a number or a numeric string (postgres counts arrive both ways)
  let n = match v? {
    Value::Number(n) => n.as_f64()?,
    Value::String(s) => s.parse::<f64>().ok()?,
    _ => return None,
  };
  (n.is_finite() && n >= 0.0).then_some(n.min(MAX_COUNT) as u32)
}

// `profile:color {userId, usernames[], color}`: a `#rrggbb` colour (readable on black) for up to ten names
pub fn profile_color(v: &Value) -> Option<ProfileColor> {
  let hex = v.get("color").and_then(Value::as_str).filter(|c| c.len() == 7)?;
  let rgb = color::parse_hex(hex)?;
  // the id says whose; it is only checked, never kept
  v.get("userId").and_then(|u| match u {
    Value::String(s) => Some(s.len()).filter(|n| (1..=64).contains(n)),
    Value::Number(_) => Some(1),
    _ => None,
  })?;
  let mut names: Vec<Box<str>> = Vec::new();
  for n in v.get("usernames").and_then(Value::as_array)?.iter().take(MAX_NAMES).filter_map(Value::as_str) {
    let low: Box<str> = n.to_ascii_lowercase().into();
    if ident::relay_key(&low) && !names.contains(&low) {
      names.push(low);
    }
  }
  (!names.is_empty()).then_some(ProfileColor { names, color: color::readable(rgb) })
}

// `message:hidden {id, reason}`: the post is gone for everyone (the reason is never shown)
pub fn hidden(v: &Value) -> Option<Box<str>> {
  post_id(body(v).get("id"))
}

// `message-deleted {message_id}`: the author (or a moderator, or an admin) took the post down for good. it leaves
// every list like a hidden one, and its chat copy empties instead of greying
pub fn deleted(v: &Value) -> Option<Box<str>> {
  post_id(body(v).get("message_id"))
}

// `message-edited {message_id, content, emote_refs, …}`: the post's new words and refs
pub fn edited(v: &Value) -> Option<Edit> {
  let b = body(v);
  let id = post_id(b.get("message_id").or_else(|| b.get("base36_id")))?;
  let text = post::words(b.get("content").and_then(Value::as_str)?);
  if text.is_empty() {
    return None;
  }
  // refs only when the frame carries an object: null means the edit has none
  let refs = b.get("emote_refs").filter(|r| r.is_object() || r.is_null()).map(|r| post::refs_of(Some(r)));
  Some(Edit { id, text, refs })
}

// `message-updated {base36_id, reply_count, heat, …}`: the thread root's numbers moved (the raw row rides
// along, so only the two numbers are read)
pub fn updated(v: &Value) -> Option<Meta> {
  let b = body(v);
  let id = post_id(b.get("base36_id"))?;
  let (replies, heat) = (count(b.get("reply_count")), count(b.get("heat")));
  (replies.is_some() || heat.is_some()).then_some(Meta { id, replies, heat })
}

// `message:approved {id}` / `message:flagged {id, categories[]}`
pub fn moderated(v: &Value, flagged: bool) -> Option<(Box<str>, Mod)> {
  let b = body(v);
  let id = post_id(b.get("id"))?;
  if !flagged {
    return Some((id, Mod::Approved));
  }
  let cats: Vec<Box<str>> = b
    .get("categories")
    .and_then(Value::as_array)?
    .iter()
    .filter_map(Value::as_str)
    .filter(|c| (1..=32).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-'))
    .take(MAX_CATS)
    .map(Into::into)
    .collect();
  (!cats.is_empty()).then_some((id, Mod::Flagged(cats)))
}

// `bookmarks:changed {id, on}`
pub fn bookmark(v: &Value) -> Option<(Box<str>, bool)> {
  Some((post_id(v.get("id"))?, v.get("on").and_then(Value::as_bool)?))
}

// a tab's read time as the account keeps it, `tabseen:update {tab, at}` or one entry of the seen-state `tabs` map: the
// tab is an entry id (a channel name or `yt-<ms>`), the time ms since epoch. anything else is nothing
pub fn tab_seen(tab: &str, at: &Value) -> Option<(Box<str>, i64)> {
  let ok = (1..=64).contains(&tab.len()) && !tab.contains(char::is_control);
  let at = at.as_u64().filter(|a| *a > 0)?.min(MAX_MS) as i64;
  ok.then(|| (tab.into(), at))
}

// `message:unhidden {id}`: an admin restored a hidden post
pub fn unhidden(v: &Value) -> Option<Box<str>> {
  post_id(body(v).get("id"))
}

// `message-pinned {message_id, pinned_at, pinned_by}` / `message-unpinned {message_id}`: an admin pinned or unpinned a
// feed post. only which post is read: a pin frame carries nothing to draw, the pinned list is read again for that
pub fn pin_moved(v: &Value) -> Option<Box<str>> {
  post_id(body(v).get("message_id"))
}

// `vote:mine {message_id, voted, score}`: your vote on a post moved on another device. only whether you vote is
// read; the number the list shows is the post's heat, which comes in its own frames
pub fn vote_mine(v: &Value) -> Option<(Box<str>, bool)> {
  Some((post_id(v.get("message_id"))?, v.get("voted").and_then(Value::as_bool)?))
}

// `notifications:read {unread}`: your unread count after a look elsewhere (never below 0)
pub fn unread(v: &Value) -> Option<u32> {
  let n = v.get("unread").and_then(Value::as_f64).filter(|n| n.is_finite())?;
  Some(n.clamp(0.0, MAX_UNREAD as f64) as u32)
}

// the account's per-category switches for flagged emotes and pictures, from `user_settings:update` (what changed, flat)
// and `GET /api/user/settings` (the picture half under `settings`): a real bool counts, anything else is nothing. each
// category is two keys, its emote half (sexual, gore, weapon, drug, hate) and its picture half (`allow_*`), folded in
// `content::Halves`; this window's switches are nsfw, violence, weapons, drugs and hate. `show_nsfw_emotes` is the
// site's older single switch: not read
pub fn content_prefs(v: &Value) -> Vec<(Cat, Half, bool)> {
  [
    ("show_sexual_emotes", Cat::Sexual, Half::Emotes),
    ("show_gore_emotes", Cat::Violence, Half::Emotes),
    ("show_weapon_emotes", Cat::Weapons, Half::Emotes),
    ("show_drug_emotes", Cat::Drugs, Half::Emotes),
    ("show_hate_emotes", Cat::Hate, Half::Emotes),
    ("allow_nsfw_images", Cat::Sexual, Half::Media),
    ("allow_violent_content", Cat::Violence, Half::Media),
    ("allow_weapons", Cat::Weapons, Half::Media),
    ("allow_drugs", Cat::Drugs, Half::Media),
    ("allow_hate_speech", Cat::Hate, Half::Media),
  ]
  .into_iter()
  .filter_map(|(k, c, h)| {
    let at = v.get(k).or_else(|| v.get("settings").and_then(|s| s.get(k)));
    at.and_then(Value::as_bool).map(|on| (c, h, on))
  })
  .collect()
}

// `user_settings:update` also says if plus moved: true when the frame says plus moved
pub fn plus_moved(v: &Value) -> bool {
  v.get("plus").is_some_and(Value::is_boolean) || v.get("plus_expires_at").is_some_and(|p| p.is_null() || p.is_string())
}

// `user-warned`: the reason a moderator gave (the frame never says who): one line, bounded, never empty
pub fn warned(v: &Value) -> Option<String> {
  let r = crate::util::blank(v.get("reason")?.as_str()?).take(MAX_REASON).collect::<String>();
  let r = r.trim();
  (!r.is_empty()).then(|| r.to_string())
}

// a mod panel that was saved on another copy of this account's (`mod:panel-changed {panel}`): which one. the frame
// names no channel: a screen that is open knows its own
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
  ChatSettings,
  BlockedTerms,
  Automod,
  Unban,
}

pub fn panel(v: &Value) -> Option<Panel> {
  Some(match v.get("panel")?.as_str()? {
    "chat-settings" => Panel::ChatSettings,
    "blocked-terms" => Panel::BlockedTerms,
    "automod" => Panel::Automod,
    "unban" => Panel::Unban,
    _ => return None,
  })
}

// `you:changed {what, id?}` for `notes`: whose note of yours changed (their heatsync user id, digits). the frame
// never carries the note; every other `what` (tags, the feed link, claims, push, display) is a list this app has
// no screen for
pub fn note_changed(v: &Value) -> Option<Box<str>> {
  if v.get("what")?.as_str()? != "notes" {
    return None;
  }
  let id = match v.get("id")? {
    Value::String(s) => s.clone(),
    Value::Number(n) => n.to_string(),
    _ => return None,
  };
  ((1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.into())
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_tabs_read_time_is_an_entry_id_and_a_real_time() {
    assert_eq!(tab_seen("forsen", &json!(1_760_000_000_000u64)), Some(("forsen".into(), 1_760_000_000_000)));
    assert_eq!(tab_seen("yt-1760", &json!(5)), Some(("yt-1760".into(), 5)));
    assert_eq!(tab_seen("a", &json!(u64::MAX)).map(|t| t.1), Some(MAX_MS as i64));
    for (tab, at) in [
      ("", json!(5)),
      ("x\ny", json!(5)),
      (&"a".repeat(65), json!(5)),
      ("forsen", json!(0)),
      ("forsen", json!(-4)),
      ("forsen", json!("5")),
      ("forsen", json!(1.5)),
      ("forsen", json!(null)),
    ] {
      assert_eq!(tab_seen(tab, &at), None, "{tab:?} {at}");
    }
  }

  #[test]
  fn a_restored_post_is_named_by_its_id() {
    assert_eq!(unhidden(&json!({"id": "4A"})).as_deref(), Some("4a"));
    assert_eq!(unhidden(&json!({"data": {"id": "4a"}})).as_deref(), Some("4a"));
    for bad in [json!({}), json!({"id": 4}), json!({"id": "../4a"}), json!({"message_id": "4a"})] {
      assert_eq!(unhidden(&bad), None, "{bad}");
    }
  }

  #[test]
  fn a_pin_frame_names_the_post_and_nothing_else() {
    assert_eq!(
      pin_moved(&json!({"message_id": "4A", "pinned_at": "2026-12-18T00:00:00Z", "pinned_by": "3"})).as_deref(),
      Some("4a")
    );
    assert_eq!(pin_moved(&json!({"data": {"message_id": "4a"}})).as_deref(), Some("4a"));
    for bad in [json!({}), json!({"message_id": 4}), json!({"message_id": "x y"}), json!({"message_id": ""})] {
      assert_eq!(pin_moved(&bad), None, "{bad}");
    }
  }

  #[test]
  fn a_vote_moved_elsewhere_names_a_post_and_a_real_bool() {
    assert_eq!(vote_mine(&json!({"message_id": "4A", "voted": true, "score": 3})), Some(("4a".into(), true)));
    assert_eq!(vote_mine(&json!({"message_id": "4a", "voted": false})), Some(("4a".into(), false)));
    for bad in [
      json!({"message_id": "4a"}),
      json!({"message_id": "4a", "voted": 1}),
      json!({"message_id": "4a", "voted": "true"}),
      json!({"message_id": "../x", "voted": true}),
      json!({"message_id": 4, "voted": true}),
      json!({"voted": true}),
    ] {
      assert_eq!(vote_mine(&bad), None, "{bad}");
    }
  }

  #[test]
  fn a_panel_and_a_note_are_read_only_when_they_name_one_thing_this_app_has() {
    assert_eq!(panel(&json!({"panel": "unban"})), Some(Panel::Unban));
    assert_eq!(panel(&json!({"panel": "blocked-terms"})), Some(Panel::BlockedTerms));
    for bad in [json!({}), json!({"panel": "shield"}), json!({"panel": 3}), json!({"panel": ["unban"]})] {
      assert_eq!(panel(&bad), None, "{bad}");
    }
    assert_eq!(note_changed(&json!({"what": "notes", "id": "42"})).as_deref(), Some("42"));
    assert_eq!(note_changed(&json!({"what": "notes", "id": 42})).as_deref(), Some("42"));
    for bad in [
      json!({"what": "tags", "id": "42"}),
      json!({"what": "notes"}),
      json!({"what": "notes", "id": "4x"}),
      json!({"what": "notes", "id": ""}),
      json!({"what": "notes", "id": "123456789012345678901"}),
      json!({"id": "42"}),
    ] {
      assert_eq!(note_changed(&bad), None, "{bad}");
    }
  }

  #[test]
  fn content_switches_read_real_bools_for_both_halves_of_the_five_categories_only() {
    use Half::{Emotes, Media};
    let all = json!({"show_sexual_emotes": true, "show_gore_emotes": false, "show_weapon_emotes": true,
      "show_drug_emotes": false, "show_hate_emotes": true, "ts": 1});
    assert_eq!(
      content_prefs(&all),
      vec![
        (Cat::Sexual, Emotes, true),
        (Cat::Violence, Emotes, false),
        (Cat::Weapons, Emotes, true),
        (Cat::Drugs, Emotes, false),
        (Cat::Hate, Emotes, true)
      ]
    );
    // the picture half: flat in a push, under `settings` in the read
    let push = json!({"allow_nsfw_images": true, "allow_weapons": false, "ts": 1});
    assert_eq!(content_prefs(&push), vec![(Cat::Sexual, Media, true), (Cat::Weapons, Media, false)]);
    let read = json!({"show_drug_emotes": true, "settings": {"allow_drugs": true, "allow_hate_speech": false}});
    assert_eq!(
      content_prefs(&read),
      vec![(Cat::Drugs, Emotes, true), (Cat::Drugs, Media, true), (Cat::Hate, Media, false)]
    );
    assert_eq!(content_prefs(&json!({"show_gore_emotes": true})), vec![(Cat::Violence, Emotes, true)]);
    // the older switch, wrong types and junk are nothing
    for bad in [
      json!({"show_nsfw_emotes": true}),
      json!({"show_sexual_emotes": "true", "show_gore_emotes": 1, "show_hate_emotes": null}),
      json!({"show_drug_emotes": [true], "show_weapon_emotes": {"a": true}, "allow_drugs": "yes"}),
      json!({"settings": "allow_drugs"}),
      json!("show_sexual_emotes"),
      json!(null),
    ] {
      assert!(content_prefs(&bad).is_empty(), "{bad}");
    }
  }

  #[test]
  fn a_colour_frame_is_checked_and_bounded() {
    let ok = json!({"type":"profile:color","userId":"42","usernames":["Knut","knut","kick_knut"],"color":"#ff8800"});
    let got = profile_color(&ok).unwrap();
    assert_eq!(got.names, vec!["knut".into(), "kick_knut".into()], "lowercased, once each");
    assert_eq!(got.color, color::readable(0xff8800));
    // not #rrggbb, no id, no names, or no list at all: nothing
    for bad in [
      json!({"userId":"1","usernames":["a"],"color":"red"}),
      json!({"userId":"1","usernames":["a"],"color":"#f80"}),
      json!({"userId":"1","usernames":["a"],"color":"#ff88zz"}),
      json!({"usernames":["a"],"color":"#ff8800"}),
      json!({"userId":"1","usernames":[],"color":"#ff8800"}),
      json!({"userId":"1","usernames":["a b","<x>",7],"color":"#ff8800"}),
      json!({"userId":"1","usernames":"a","color":"#ff8800"}),
    ] {
      assert!(profile_color(&bad).is_none(), "{bad}");
    }
    let many: Vec<_> = (0..50).map(|i| format!("u{i}")).collect();
    let big = json!({"userId":"1","usernames":many,"color":"#ff8800"});
    assert_eq!(profile_color(&big).unwrap().names.len(), MAX_NAMES);
  }

  #[test]
  fn post_frames_need_a_real_id() {
    assert_eq!(hidden(&json!({"id":"4A","reason":"x"})).as_deref(), Some("4a"));
    assert_eq!(hidden(&json!({"data":{"id":"4a"}})).as_deref(), Some("4a"));
    for bad in [json!({"id":"../x"}), json!({"id":"123456789"}), json!({"id":""}), json!({"id":7}), json!({})] {
      assert!(hidden(&bad).is_none() && moderated(&bad, false).is_none() && bookmark(&bad).is_none(), "{bad}");
    }
    let e = edited(&json!({"message_id":"4a","content":"a &lt;b&gt;\u{7}","emote_refs":{"KEKW":"https://cdn.7tv.app/emote/1/1x.webp"}}))
      .unwrap();
    assert_eq!((&*e.id, &*e.text), ("4a", "a <b>"));
    assert_eq!(e.refs.unwrap().len(), 1);
    // refs absent = untouched, null = none
    assert!(edited(&json!({"message_id":"4a","content":"x"})).unwrap().refs.is_none());
    assert_eq!(edited(&json!({"message_id":"4a","content":"x","emote_refs":null})).unwrap().refs.unwrap().len(), 0);
    assert!(edited(&json!({"message_id":"4a","content":"   "})).is_none());
    assert!(edited(&json!({"message_id":"4a","content":7})).is_none());
    // an oversized edit is cut, not refused
    let long = "x".repeat(50_000);
    assert!(edited(&json!({"message_id":"4a","content":long})).unwrap().text.len() <= 4000);
  }

  #[test]
  fn numbers_are_clamped_and_moderation_names_are_known_ones() {
    let m = updated(&json!({"base36_id":"4a","reply_count":"7","heat":-3,"user_id":"x"})).unwrap();
    assert_eq!((m.replies, m.heat), (Some(7), None));
    let m = updated(&json!({"base36_id":"4a","reply_count":1e30})).unwrap();
    assert_eq!(m.replies, Some(1_000_000_000));
    assert!(updated(&json!({"base36_id":"4a","reply_count":"many"})).is_none());
    assert_eq!(moderated(&json!({"id":"4a"}), false), Some(("4a".into(), Mod::Approved)));
    let f = moderated(&json!({"id":"4a","categories":["nsfw","ev il","hate",9,"X"]}), true).unwrap();
    assert_eq!(f.1, Mod::Flagged(vec!["nsfw".into(), "hate".into()]));
    assert!(moderated(&json!({"id":"4a","categories":["Evil!"]}), true).is_none());
    assert_eq!(unread(&json!({"unread":-5})), Some(0));
    assert_eq!(unread(&json!({"unread":3})), Some(3));
    assert_eq!(unread(&json!({"unread":1e30})), Some(MAX_UNREAD));
    assert_eq!(unread(&json!({"unread":"3"})), None);
    assert_eq!(bookmark(&json!({"id":"4a","on":true})), Some(("4a".into(), true)));
    assert!(bookmark(&json!({"id":"4a","on":"yes"})).is_none());
    assert!(plus_moved(&json!({"plus":true})) && plus_moved(&json!({"plus_expires_at":null})));
    assert!(!plus_moved(&json!({"show_nsfw_emotes":true,"plus":"yes"})));
  }

  #[test]
  fn a_warning_is_one_bounded_line_of_the_reason_or_nothing() {
    assert_eq!(warned(&json!({"reason": "  be\nnice\u{7}  ", "ts": 1})).as_deref(), Some("be nice"));
    assert_eq!(warned(&json!({"reason": "x".repeat(900)})).map(|r| r.chars().count()), Some(300));
    for bad in
      [json!({}), json!({"reason": ""}), json!({"reason": " \n "}), json!({"reason": 5}), json!({"reason": ["a"]})]
    {
      assert_eq!(warned(&bad), None, "{bad}");
    }
  }
}
