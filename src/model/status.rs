// /status's stream half (ext buildChatStatusPanel): live or offline, uptime, viewers, title, game and
// language, from twitch's public web gql. every field is bounded; a junk answer reads as nothing
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
  pub name: Box<str>,
  // live: (viewers, started ms)
  pub live: Option<(u64, i64)>,
  pub title: Box<str>,
  pub game: Box<str>,
  pub lang: Box<str>,
}

pub fn query(login: &str) -> Value {
  serde_json::json!({
    "query": "query($login:String!){user(login:$login){displayName stream{type viewersCount createdAt game{name}} broadcastSettings{title language}}}",
    "variables": { "login": login },
  })
}

fn text(v: Option<&Value>, max: usize) -> Box<str> {
  let s = v.and_then(Value::as_str).unwrap_or("");
  crate::util::blank(s).take(max).collect::<String>().trim().into()
}

// None = twitch knows no such login
pub fn parse(v: &Value) -> Option<Info> {
  let u = v.pointer("/data/user").filter(|u| u.is_object())?;
  let s = u.get("stream").filter(|s| s.get("type").and_then(Value::as_str) == Some("live"));
  let live = s.map(|s| {
    let n = s.get("viewersCount").and_then(Value::as_u64).unwrap_or(0);
    let at = s.get("createdAt").and_then(Value::as_str).and_then(crate::util::time::parse_iso).unwrap_or(0);
    (n, at)
  });
  let bs = u.get("broadcastSettings");
  Some(Info {
    name: text(u.get("displayName"), 40),
    live,
    title: text(bs.and_then(|b| b.get("title")), 200),
    game: text(s.and_then(|s| s.pointer("/game/name")), 80),
    lang: text(bs.and_then(|b| b.get("language")), 8),
  })
}

// heatsync's `/api/live/info` for the same channel, for when twitch's gql is not answering: live or not, viewers,
// title, game. it has no start time (0 = unknown, shown as `?`) and no language. a channel it cannot find is None
pub fn parse_server(v: &Value) -> Option<Info> {
  if v.get("exists").and_then(Value::as_bool) == Some(false) {
    return None;
  }
  let live = (v.get("isLive").and_then(Value::as_bool) == Some(true))
    .then(|| (v.get("viewerCount").and_then(Value::as_u64).unwrap_or(0), 0));
  Some(Info {
    name: text(v.get("displayName"), 40),
    live,
    title: text(v.get("title"), 200),
    game: text(v.get("gameName"), 80),
    lang: "".into(),
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn reads_twitchs_answer() {
    let v = json!({"data": {"user": {"displayName": "forsen", "stream": {"type": "live", "viewersCount": 12345,
      "createdAt": "2026-11-03T10:00:00Z", "game": {"name": "Just\nChatting"}},
      "broadcastSettings": {"title": "hi", "language": "en"}}}});
    let i = parse(&v).unwrap();
    assert_eq!((&*i.name, &*i.title, &*i.game, &*i.lang), ("forsen", "hi", "Just Chatting", "en"));
    assert_eq!(i.live.map(|l| l.0), Some(12345));
    let off = json!({"data": {"user": {"displayName": "forsen", "stream": null, "broadcastSettings": {"title": "x"}}}});
    assert_eq!(parse(&off).unwrap().live, None);
    assert!(parse(&json!({"data": {"user": null}})).is_none());
    assert!(parse(&json!("junk")).is_none());
  }

  #[test]
  fn heatsyncs_live_lookup_stands_in_when_twitchs_gql_is_gone() {
    let live = parse_server(&json!({"isLive": true, "exists": true, "viewerCount": 1234, "title": "a title", "gameName": "chess", "displayName": "Forsen"})).unwrap();
    assert_eq!((live.live, &*live.name, &*live.game, &*live.lang), (Some((1234, 0)), "Forsen", "chess", ""));
    assert_eq!(parse_server(&json!({"isLive": false})).unwrap().live, None);
    // no such channel, and junk
    assert!(parse_server(&json!({"isLive": false, "exists": false})).is_none());
    assert_eq!(parse_server(&json!([1, 2])).unwrap().live, None);
  }
}
