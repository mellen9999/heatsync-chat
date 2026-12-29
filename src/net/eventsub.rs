// twitch's own eventsub frames, for the whispers a login with no heatsync account hears straight from twitch
// (devwhispers.rs). every frame is hostile: size bound, anything odd is `Other`
use serde_json::{Value, json};

use crate::model::whisper::Whisper;
use crate::util::time::{now_ms, parse_iso};

// no frame longer than this is read (a whisper is 10,000 characters at most)
pub const FRAME_MAX: usize = 128 << 10;
// the keepalive wait when the welcome names none, and the most one is believed
const KEEPALIVE: u64 = 10;
const KEEPALIVE_MAX: u64 = 600;

#[derive(Debug)]
pub enum Frame {
  // the session to subscribe on, and how many silent seconds mean the line is dead
  Welcome { session: String, keepalive: u64 },
  Keepalive,
  // a whisper to you, its id twitch's own
  Whisper(Box<Whisper>),
  // move to this address; the subscription comes along
  Reconnect(String),
  // the subscription is gone (the login or the permission was taken back)
  Revoked,
  Other,
}

// a short opaque word off the wire (ids, session, address): printable, no spaces, bounded
fn word(s: &str) -> Option<String> {
  (!s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic())).then(|| s.to_owned())
}

// `me` is our twitch id
pub fn frame(text: &str, me: &str) -> Frame {
  if text.len() > FRAME_MAX {
    return Frame::Other;
  }
  let Ok(v) = serde_json::from_str::<Value>(text) else { return Frame::Other };
  let at = |p: &str| v.pointer(p).and_then(Value::as_str).unwrap_or("");
  match at("/metadata/message_type") {
    "session_welcome" => match word(at("/payload/session/id")) {
      Some(session) => Frame::Welcome {
        session,
        keepalive: v
          .pointer("/payload/session/keepalive_timeout_seconds")
          .and_then(Value::as_u64)
          .filter(|s| (1..=KEEPALIVE_MAX).contains(s))
          .unwrap_or(KEEPALIVE),
      },
      None => Frame::Other,
    },
    "session_keepalive" => Frame::Keepalive,
    "session_reconnect" => word(at("/payload/session/reconnect_url")).map_or(Frame::Other, Frame::Reconnect),
    "revocation" => Frame::Revoked,
    "notification" if at("/metadata/subscription_type") == "user.whisper.message" => {
      let ts = parse_iso(at("/metadata/message_timestamp")).unwrap_or_else(now_ms);
      v.pointer("/payload/event")
        .and_then(|e| crate::model::whisper_direct::from_eventsub(e, ts, me))
        .map_or(Frame::Other, |w| Frame::Whisper(Box::new(w)))
    }
    _ => Frame::Other,
  }
}

// the body of `POST helix/eventsub/subscriptions` for whispers to `user_id` on `session`
pub fn subscription(user_id: &str, session: &str) -> Value {
  json!({
    "type": "user.whisper.message",
    "version": "1",
    "condition": { "user_id": user_id },
    "transport": { "method": "websocket", "session_id": session },
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn note(to: &str) -> String {
    json!({
      "metadata": { "message_type": "notification", "subscription_type": "user.whisper.message",
        "message_timestamp": "2026-12-29T18:00:00.123456789Z" },
      "payload": { "event": { "from_user_id": "11", "from_user_login": "alice", "from_user_name": "Alice",
        "to_user_id": to, "whisper_id": "w-1", "whisper": { "text": "hi" } } }
    })
    .to_string()
  }

  #[test]
  fn each_kind_of_frame_reads_as_itself() {
    let welcome = json!({ "metadata": { "message_type": "session_welcome" },
      "payload": { "session": { "id": "sess1", "keepalive_timeout_seconds": 10 } } });
    assert!(
      matches!(frame(&welcome.to_string(), "7"), Frame::Welcome { session, keepalive: 10 } if session == "sess1")
    );
    let bare = json!({ "metadata": { "message_type": "session_welcome" }, "payload": { "session": { "id": "s" } } });
    assert!(matches!(frame(&bare.to_string(), "7"), Frame::Welcome { keepalive: KEEPALIVE, .. }));
    let silly = json!({ "metadata": { "message_type": "session_welcome" },
      "payload": { "session": { "id": "s", "keepalive_timeout_seconds": 99999 } } });
    assert!(matches!(frame(&silly.to_string(), "7"), Frame::Welcome { keepalive: KEEPALIVE, .. }));
    let ka = json!({ "metadata": { "message_type": "session_keepalive" } }).to_string();
    assert!(matches!(frame(&ka, "7"), Frame::Keepalive));
    let re = json!({ "metadata": { "message_type": "session_reconnect" },
      "payload": { "session": { "reconnect_url": "wss://x.wss.twitch.tv/ws?a=b" } } });
    assert!(matches!(frame(&re.to_string(), "7"), Frame::Reconnect(u) if u.starts_with("wss://")));
    let gone = json!({ "metadata": { "message_type": "revocation" } }).to_string();
    assert!(matches!(frame(&gone, "7"), Frame::Revoked));
    match frame(&note("7"), "7") {
      Frame::Whisper(w) => assert_eq!((&*w.ext, &*w.text, w.ts), ("w-1", "hi", 1_798_567_200_123)),
      f => panic!("{f:?}"),
    }
  }

  #[test]
  fn anything_odd_is_nothing() {
    assert!(matches!(frame(&note("8"), "7"), Frame::Other), "meant for someone else");
    let huge = "x".repeat(FRAME_MAX + 1);
    for bad in ["", "{", "[]", r#"{"metadata":{"message_type":"nope"}}"#, huge.as_str()] {
      assert!(matches!(frame(bad, "7"), Frame::Other), "{}", &bad[..bad.len().min(20)]);
    }
    // another subscription type is never a whisper
    let other = note("7").replace("user.whisper.message", "channel.follow");
    assert!(matches!(frame(&other, "7"), Frame::Other));
    let space = json!({ "metadata": { "message_type": "session_reconnect" },
      "payload": { "session": { "reconnect_url": "wss://a b" } } });
    assert!(matches!(frame(&space.to_string(), "7"), Frame::Other));
  }
}
