// which lines went through heatsync, for anyone: the seed read when a room opens and the `chat:origin` push
// after it. both end as `NetEvent::HsOrigin` (ids with their send ids), keyed by message id
use std::time::Duration;

use serde_json::Value;

use super::{NetEvent, ORIGIN, Out};
use crate::model::hsorigin::room;
use crate::model::ident;
use crate::model::message::Platform;

const MAX_BODY: usize = 1 << 20;
const MAX_IDS: usize = 500;

pub(super) fn wire(p: &str) -> Option<Platform> {
  match p {
    "twitch" => Some(Platform::Twitch),
    "kick" => Some(Platform::Kick),
    "youtube" => Some(Platform::Youtube),
    _ => None,
  }
}

pub(super) fn id_ok(s: &str) -> bool {
  (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic())
}

pub(super) fn sid_of(s: Option<&Value>) -> Box<str> {
  s.and_then(Value::as_str).filter(|s| s.len() <= 128 && s.bytes().all(|b| b.is_ascii_graphic())).unwrap_or("").into()
}

// how many chats the line's send went to (`legs`): 0 when the field is missing or not a number (a server before it
// says nothing, and nothing is assumed), else as said, at most 255
pub(super) fn legs_of(s: Option<&Value>) -> u8 {
  s.and_then(Value::as_u64).map_or(0, |n| n.min(u64::from(u8::MAX)) as u8)
}

// the platforms the server names for the line's send (`chats`, each once), as a `hsorigin::chat_bit` mask: 0 when the
// field is missing (a server before it), anything that is not a platform ignored
pub(super) fn chats_of(s: Option<&Value>) -> u8 {
  s.and_then(Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .filter_map(wire)
    .fold(0, |m, p| m | crate::model::hsorigin::chat_bit(p))
}

// `{type:'chat:origin', platform, channel, messageId, sendId?, legs?, chats?, origin:'heatsync'}`
pub fn frame(v: &Value) -> Option<NetEvent> {
  if v.get("origin").and_then(Value::as_str) != Some("heatsync") {
    return None;
  }
  let platform = wire(v.get("platform").and_then(Value::as_str)?)?;
  let key = room(v.get("channel").and_then(Value::as_str).filter(|c| ident::relay_key(c))?);
  let id = v.get("messageId").and_then(Value::as_str).filter(|i| id_ok(i))?;
  Some(NetEvent::HsOrigin {
    platform,
    key,
    ids: vec![(id.into(), sid_of(v.get("sendId")), legs_of(v.get("legs")), chats_of(v.get("chats")))],
  })
}

// `{origins: [{message_id, origin, ts, send_id, legs?, chats?}]}`
fn parse(v: &Value) -> Vec<crate::model::hsorigin::Named> {
  let list = v.get("origins").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  list
    .iter()
    .filter(|o| o.get("origin").and_then(Value::as_str) == Some("heatsync"))
    .filter_map(|o| {
      Some((
        o.get("message_id").and_then(Value::as_str).filter(|i| id_ok(i))?.into(),
        sid_of(o.get("send_id")),
        legs_of(o.get("legs")),
        chats_of(o.get("chats")),
      ))
    })
    .take(MAX_IDS)
    .collect()
}

// the room a kick or youtube join opens (twitch's is seeded where its tab joins)
pub fn room_of(c: &super::hs_ws::Cmd) -> Option<(Platform, Box<str>)> {
  use super::hs_ws::Cmd;
  match c {
    Cmd::Join(Platform::Kick, k) => Some((Platform::Kick, k.clone())),
    Cmd::YtSub(h) => Some((Platform::Youtube, h.clone())),
    _ => None,
  }
}

// a room's seed, once. a miss costs only the marks that came before the app looked: pushes still land
pub async fn seed(http: reqwest::Client, platform: Platform, chan: Box<str>, out: Out) {
  if !ident::relay_key(&chan) {
    return;
  }
  let key = room(&chan);
  let url = format!("{ORIGIN}/api/chat/origins?platform={}&channel={key}&limit={MAX_IDS}", platform.name());
  let got = async {
    let r = http.get(url).timeout(Duration::from_secs(10)).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
      return Err(format!("http {}", r.status().as_u16()));
    }
    let body = super::http::read(r, MAX_BODY).await?;
    serde_json::from_slice::<Value>(&body).map_err(|e| e.to_string())
  };
  match got.await {
    Ok(v) => {
      let ids = parse(&v);
      if !ids.is_empty() {
        out.send(NetEvent::HsOrigin { platform, key: chan, ids });
      }
    }
    Err(e) => eprintln!("origins for {platform:?}: {e}"),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn ids(e: Option<NetEvent>) -> Vec<(String, String)> {
    match e {
      Some(NetEvent::HsOrigin { ids, .. }) => ids.iter().map(|(a, b, ..)| (a.to_string(), b.to_string())).collect(),
      _ => Vec::new(),
    }
  }

  #[test]
  fn a_push_names_one_line_and_junk_names_none() {
    let ok = json!({"type": "chat:origin", "platform": "kick", "channel": "X_q", "messageId": "m1", "sendId": "s9", "origin": "heatsync"});
    assert_eq!(ids(frame(&ok)), [("m1".into(), "s9".into())]);
    let mut bad = ok.clone();
    bad["platform"] = "yt".into();
    assert!(frame(&bad).is_none(), "an alias is not a platform");
    bad = ok.clone();
    bad["origin"] = "twitch".into();
    assert!(frame(&bad).is_none());
    bad = ok.clone();
    bad["messageId"] = "a b\n".into();
    assert!(frame(&bad).is_none());
    let mut bare = ok.clone();
    bare.as_object_mut().unwrap().remove("sendId");
    assert_eq!(ids(frame(&bare)), [("m1".into(), "".into())]);
  }

  #[test]
  fn the_seed_keeps_heatsync_rows() {
    let v = json!({"origins": [
      {"message_id": "a", "origin": "heatsync", "ts": 1, "send_id": "s"},
      {"message_id": "b", "origin": "other", "ts": 1, "send_id": null},
      {"message_id": "c", "origin": "heatsync", "ts": 1},
      {"origin": "heatsync"},
    ]});
    assert_eq!(
      parse(&v),
      [("a".into(), "s".into(), 0, 0), ("c".into(), "".into(), 0, 0)],
      "no legs or chats field: 0, never assumed"
    );
    assert!(parse(&json!({})).is_empty());
  }

  // the server's `legs` (one message sent to several chats), on a push and on the seed. missing or not a number reads
  // as 0 (unknown), never a guess
  #[test]
  fn legs_are_read_as_said_and_never_guessed() {
    let legs = |l: Option<Value>| {
      let mut f = json!({"type": "chat:origin", "platform": "kick", "channel": "x_q", "messageId": "m1", "sendId": "s", "origin": "heatsync"});
      if let Some(l) = l {
        f["legs"] = l;
      }
      match frame(&f) {
        Some(NetEvent::HsOrigin { ids, .. }) => ids[0].2,
        _ => 99,
      }
    };
    assert_eq!(legs(Some(json!(2))), 2);
    assert_eq!(legs(Some(json!(3))), 3);
    assert_eq!(legs(Some(json!(1))), 1);
    assert_eq!(legs(None), 0, "a server before the field");
    for junk in [json!("2"), json!(-1), json!(null), json!(2.5), json!([2]), json!(true)] {
      assert_eq!(legs(Some(junk.clone())), 0, "{junk}");
    }
    assert_eq!(legs(Some(json!(1_000_000))), 255, "bounded");
    let seed = json!({"origins": [{"message_id": "a", "origin": "heatsync", "send_id": "s", "legs": 2}]});
    assert_eq!(parse(&seed), [("a".into(), "s".into(), 2, 0)]);
  }

  // the server's `chats`: the platforms a send reached, each once. a name that is no platform, or a field that is not
  // a list, names none; a server before it sends none
  #[test]
  fn chats_are_the_platforms_named_and_nothing_else() {
    use crate::model::hsorigin::{chat_bit, chats_in};
    let of = |c: Value| chats_of(Some(&c));
    assert_eq!(chats_in(of(json!(["twitch", "kick"]))), [Platform::Twitch, Platform::Kick]);
    assert_eq!(chats_in(of(json!(["youtube", "twitch"]))), [Platform::Twitch, Platform::Youtube], "fixed order");
    assert_eq!(of(json!(["twitch", "twitch"])), chat_bit(Platform::Twitch), "once");
    for junk in [json!(["mixer", 7, null]), json!("twitch"), json!(null), json!({}), json!([])] {
      assert_eq!(of(junk.clone()), 0, "{junk}");
    }
    assert_eq!(chats_of(None), 0, "a server before the field");
    let f = json!({"type": "chat:origin", "platform": "twitch", "channel": "x_q", "messageId": "m1", "origin": "heatsync",
      "legs": 2, "chats": ["twitch"]});
    match frame(&f) {
      Some(NetEvent::HsOrigin { ids, .. }) => assert_eq!((ids[0].2, ids[0].3), (2, chat_bit(Platform::Twitch))),
      _ => panic!("a push"),
    }
    let seed = json!({"origins": [{"message_id": "a", "origin": "heatsync", "send_id": "s", "legs": 2, "chats": ["twitch", "kick"]}]});
    assert_eq!(parse(&seed)[0].3, 3);
  }
}
