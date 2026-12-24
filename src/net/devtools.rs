// the mod tools with no heatsync account: chat modes, shield mode, announcements, polls, predictions, vips,
// mods, blocked terms and shoutouts, straight from this machine to twitch's helix with the sign-in made to send
// (device.rs). each tool's permission is asked for the first time it is used. answers are shaped like
// heatsync's own /api/mod routes, so the code that reads them does not care who did the work
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;

use super::device::Keep;
use super::devmod::{self, Hosts, LIVE};
use super::modact::Fail;
use super::{ORIGIN, http};
use crate::model::message::Platform;

const MAX_REPLY: usize = 4 << 20;
const MAX_TERMS: usize = 8 << 20;
const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
  ChatSettings,
  Shield,
  Announce,
  Polls,
  Predictions,
  Vips,
  Mods,
  BlockedTerms,
  Shoutouts,
  Raids,
}

impl Tool {
  // the name the sign-in asks by (server auth/twitch-scopes.ts DEVICE_TOOL_SCOPES)
  pub fn id(self) -> &'static str {
    match self {
      Tool::ChatSettings => "chat_settings",
      Tool::Shield => "shield",
      Tool::Announce => "announce",
      Tool::Polls => "polls",
      Tool::Predictions => "predictions",
      Tool::Vips => "vips",
      Tool::Mods => "mods",
      Tool::BlockedTerms => "blocked_terms",
      Tool::Shoutouts => "shoutouts",
      Tool::Raids => "raids",
    }
  }

  // the command words it is called by, the same in every language
  pub fn words(self) -> &'static str {
    match self {
      Tool::ChatSettings => "chat modes",
      Tool::Shield => "shield mode",
      Tool::Announce => "announce",
      Tool::Polls => "polls",
      Tool::Predictions => "predictions",
      Tool::Vips => "vip",
      Tool::Mods => "mod",
      Tool::BlockedTerms => "blocked terms",
      Tool::Shoutouts => "shoutout",
      Tool::Raids => "raid",
    }
  }

  pub const ALL: [Tool; 10] = [
    Tool::ChatSettings,
    Tool::Shield,
    Tool::Announce,
    Tool::Polls,
    Tool::Predictions,
    Tool::Vips,
    Tool::Mods,
    Tool::BlockedTerms,
    Tool::Shoutouts,
    Tool::Raids,
  ];

  pub fn scopes(self) -> &'static [&'static str] {
    match self {
      Tool::ChatSettings => &["moderator:manage:chat_settings"],
      Tool::Shield => &["moderator:read:shield_mode", "moderator:manage:shield_mode"],
      Tool::Announce => &["moderator:manage:announcements"],
      Tool::Polls => &["channel:manage:polls"],
      Tool::Predictions => &["channel:manage:predictions"],
      Tool::Vips => &["channel:manage:vips"],
      Tool::Mods => &["channel:manage:moderators"],
      Tool::BlockedTerms => &["moderator:read:blocked_terms", "moderator:manage:blocked_terms"],
      Tool::Shoutouts => &["moderator:manage:shoutouts"],
      Tool::Raids => &["channel:manage:raids"],
    }
  }

  // a read needs less: none of the chat modes, only the read half of shield and blocked terms
  fn needs(self, read: bool) -> &'static [&'static str] {
    match self {
      Tool::ChatSettings if read => &[],
      Tool::Shield | Tool::BlockedTerms if read => &self.scopes()[..1],
      _ => self.scopes(),
    }
  }

  fn of(path: &str) -> Option<Tool> {
    // a raid has no heatsync route: its name only picks this machine's own call
    if path == "/twitch/raid" {
      return Some(Tool::Raids);
    }
    let route = path.strip_prefix("/api/mod/")?.split('?').next()?;
    Some(match route {
      "chat-settings" => Tool::ChatSettings,
      "shield" => Tool::Shield,
      "announce" => Tool::Announce,
      "polls" => Tool::Polls,
      "predictions" => Tool::Predictions,
      "vip" => Tool::Vips,
      "moderator" => Tool::Mods,
      "blocked-terms" => Tool::BlockedTerms,
      "shoutout" => Tool::Shoutouts,
      _ => return None,
    })
  }
}

// who does a mod call: heatsync with the account's token, or this machine's own twitch sign-in
#[derive(Clone)]
pub enum Via {
  Account(String),
  Device(Keep),
}

impl Via {
  // status + body, as heatsync's route answers. status 0 = nobody answered
  pub async fn send(&self, http: &reqwest::Client, m: Method, path: &str, body: Option<Value>) -> (u16, Value) {
    match self {
      Via::Account(token) => {
        let mut req = http.request(m, format!("{ORIGIN}{path}")).bearer_auth(token);
        if let Some(b) = body {
          req = req.header("content-type", "application/json").body(b.to_string());
        }
        let cap = if path.starts_with("/api/mod/blocked-terms") { MAX_TERMS } else { MAX_REPLY };
        super::social::call_capped(req, cap).await
      }
      Via::Device(keep) => route(http, LIVE, keep, m, path, body.unwrap_or(Value::Null)).await,
    }
  }
}

fn refused(code: u16, words: &str) -> (u16, Value) {
  (code, json!({ "error": words }))
}

// this tool's permission is missing: the app asks for it once (app/devtools.rs)
fn need() -> (u16, Value) {
  (401, json!({ "relink_required": true, "error": "relink_required" }))
}

fn param(path: &str, body: &Value, key: &str) -> String {
  if let Some(v) = body.get(key).and_then(Value::as_str) {
    return v.to_owned();
  }
  let query = path.split_once('?').map(|q| q.1).unwrap_or("");
  query.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('=')).unwrap_or("").to_owned()
}

struct Helix<'a> {
  http: &'a reqwest::Client,
  base: &'a str,
  token: String,
  client_id: String,
}

impl Helix<'_> {
  async fn call(&self, m: Method, path: &str, body: Option<Value>) -> (u16, Value) {
    let mut req = self
      .http
      .request(m, format!("{}{path}", self.base))
      .bearer_auth(&self.token)
      .header("client-id", &self.client_id)
      .timeout(TIMEOUT);
    if let Some(b) = body {
      req = req.header("content-type", "application/json").body(b.to_string());
    }
    let Ok(r) = req.send().await else { return (0, Value::Null) };
    let code = r.status().as_u16();
    let v = http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null);
    if (200..300).contains(&code) {
      return (code, v);
    }
    let words = v.get("message").and_then(Value::as_str).unwrap_or("");
    refused(code, &http::server_words(words))
  }

  async fn id(&self, login: &str) -> Result<String, (u16, Value)> {
    let login = login.to_ascii_lowercase();
    if !crate::model::ident::twitch_login(&login) {
      return Err(refused(400, "invalid name"));
    }
    let (code, v) = self.call(Method::GET, &format!("/users?login={login}"), None).await;
    if code != 200 {
      return Err((code, v));
    }
    let id = v.pointer("/data/0/id").and_then(Value::as_str);
    id.map(str::to_owned).ok_or_else(|| refused(404, "no twitch user by that name"))
  }
}

pub async fn route(
  http: &reqwest::Client,
  h: Hosts<'_>,
  keep: &Keep,
  m: Method,
  path: &str,
  body: Value,
) -> (u16, Value) {
  let Some(tool) = Tool::of(path) else { return refused(403, "this tool needs a heatsync account") };
  let (helix, user, scopes) = match sign_in(http, &h, keep).await {
    Ok(s) => s,
    Err(e) => return e,
  };
  if !tool.needs(m == Method::GET).iter().all(|n| scopes.iter().any(|s| s == n)) {
    return need();
  }
  match act(&helix, &user, tool, m, path, &body).await {
    Ok(r) | Err(r) => r,
  }
}

type SignIn<'a> = (Helix<'a>, String, Vec<String>);

async fn sign_in<'a>(http: &'a reqwest::Client, h: &Hosts<'a>, keep: &Keep) -> Result<SignIn<'a>, (u16, Value)> {
  let fail = |f: Fail| match f {
    Fail::Other(w) => refused(502, &w),
    _ => need(),
  };
  let mut token = devmod::token(keep, h, Platform::Twitch, None).await.map_err(fail)?;
  for _ in 0..2 {
    if let Some(f) = devmod::facts(http, h, &token).await.map_err(fail)? {
      let helix = Helix { http, base: h.helix, token, client_id: f.client_id };
      return Ok((helix, f.user_id, f.scopes));
    }
    token = devmod::token(keep, h, Platform::Twitch, Some(&token)).await.map_err(fail)?;
  }
  Err(need())
}

// the permissions this sign-in holds now: the next one asks for all of them again, plus the new one
pub async fn held(http: &reqwest::Client, keep: &Keep) -> Vec<String> {
  sign_in(http, &LIVE, keep).await.map(|s| s.2).unwrap_or_default()
}

fn text(body: &Value, key: &str, max: usize) -> Result<String, (u16, Value)> {
  let s = body.get(key).and_then(Value::as_str).unwrap_or("").trim().to_owned();
  if s.is_empty() || s.chars().count() > max {
    return Err(refused(400, "invalid text"));
  }
  Ok(s)
}

fn id_of(body: &Value, path: &str, key: &str) -> Result<String, (u16, Value)> {
  let s = param(path, body, key);
  if s.is_empty() || s.len() > 64 || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
    return Err(refused(400, "invalid id"));
  }
  Ok(s)
}

fn pick(body: &Value, key: &str, of: &[&str]) -> Result<String, (u16, Value)> {
  let s = body.get(key).and_then(Value::as_str).unwrap_or("");
  if of.contains(&s) { Ok(s.to_owned()) } else { Err(refused(400, "invalid value")) }
}

fn ok(r: (u16, Value), answer: Value) -> (u16, Value) {
  if (200..300).contains(&r.0) { (200, answer) } else { r }
}

async fn act(
  x: &Helix<'_>,
  me: &str,
  tool: Tool,
  m: Method,
  path: &str,
  body: &Value,
) -> Result<(u16, Value), (u16, Value)> {
  let bid = match param(path, body, "broadcaster_id") {
    b if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) => b,
    _ => x.id(&param(path, body, "channel")).await?,
  };
  let who = format!("broadcaster_id={bid}&moderator_id={}", crate::util::path_seg(me));
  Ok(match tool {
    Tool::ChatSettings => {
      let url = format!("/chat/settings?{who}");
      if m == Method::GET {
        let r = x.call(m, &url, None).await;
        let row = r.1.pointer("/data/0").cloned().unwrap_or(Value::Null);
        ok(r, row)
      } else {
        let settings = body.get("settings").cloned().unwrap_or(Value::Null);
        ok(x.call(Method::PATCH, &url, Some(settings)).await, json!({ "success": true }))
      }
    }
    Tool::Shield => {
      let url = format!("/moderation/shield_mode?{who}");
      let r = if m == Method::GET {
        x.call(m, &url, None).await
      } else {
        let on = body.get("is_active").and_then(Value::as_bool).unwrap_or(false);
        x.call(Method::PUT, &url, Some(json!({ "is_active": on }))).await
      };
      let on = r.1.pointer("/data/0/is_active").and_then(Value::as_bool).unwrap_or(false);
      ok(r, json!({ "success": true, "is_active": on }))
    }
    Tool::Announce => {
      let color = pick(body, "color", &["primary", "blue", "green", "orange", "purple"]).unwrap_or("primary".into());
      let sent = json!({ "message": text(body, "message", 500)?, "color": color });
      ok(x.call(Method::POST, &format!("/chat/announcements?{who}"), Some(sent)).await, json!({ "success": true }))
    }
    Tool::Shoutouts => {
      let to = x.id(&param(path, body, "to_user")).await?;
      let url = format!(
        "/chat/shoutouts?from_broadcaster_id={bid}&to_broadcaster_id={to}&moderator_id={}",
        crate::util::path_seg(me)
      );
      ok(x.call(Method::POST, &url, None).await, json!({ "success": true }))
    }
    Tool::Raids => {
      let to = x.id(&param(path, body, "to_user")).await?;
      let url = format!("/raids?from_broadcaster_id={bid}&to_broadcaster_id={to}");
      ok(x.call(Method::POST, &url, None).await, json!({ "success": true }))
    }
    Tool::Vips | Tool::Mods => {
      let uid = x.id(&param(path, body, "user")).await?;
      let at = if tool == Tool::Vips { "/channels/vips" } else { "/moderation/moderators" };
      ok(x.call(m, &format!("{at}?broadcaster_id={bid}&user_id={uid}"), None).await, json!({ "success": true }))
    }
    Tool::Polls | Tool::Predictions => board(x, tool, m, &bid, body).await?,
    Tool::BlockedTerms => terms(x, m, path, &who, body).await?,
  })
}

// polls and predictions: list, start, end
async fn board(x: &Helix<'_>, tool: Tool, m: Method, bid: &str, body: &Value) -> Result<(u16, Value), (u16, Value)> {
  let poll = tool == Tool::Polls;
  let (at, list, one) = if poll { ("/polls", "polls", "poll") } else { ("/predictions", "predictions", "prediction") };
  if m == Method::GET {
    let r = x.call(m, &format!("{at}?broadcaster_id={bid}&first=20"), None).await;
    let rows = r.1.get("data").cloned().unwrap_or(json!([]));
    return Ok(ok(r, json!({ list: rows })));
  }
  let sent = if m == Method::POST {
    let key = if poll { "choices" } else { "outcomes" };
    let max = if poll { 5 } else { 10 };
    let items: Vec<Value> = body
      .get(key)
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
      .filter_map(Value::as_str)
      .filter(|s| !s.is_empty() && s.chars().count() <= 25)
      .map(|s| json!({ "title": s }))
      .collect();
    if items.len() < 2 || items.len() > max {
      return Err(refused(400, "invalid choices"));
    }
    let title = text(body, "title", if poll { 60 } else { 45 })?;
    let secs = |k: &str, min: u64| body.get(k).and_then(Value::as_u64).unwrap_or(120).clamp(min, 1800);
    if poll {
      json!({ "broadcaster_id": bid, "title": title, "choices": items, "duration": secs("duration", 15) })
    } else {
      json!({ "broadcaster_id": bid, "title": title, "outcomes": items, "prediction_window": secs("window", 30) })
    }
  } else {
    let states: &[&str] = if poll { &["TERMINATED", "ARCHIVED"] } else { &["RESOLVED", "CANCELED", "LOCKED"] };
    let status = pick(body, "status", states)?;
    let mut sent = json!({ "broadcaster_id": bid, "id": id_of(body, "", "id")?, "status": status });
    if status == "RESOLVED" {
      sent["winning_outcome_id"] = json!(id_of(body, "", "winning_outcome_id")?);
    }
    sent
  };
  let r = x.call(m, at, Some(sent)).await;
  let row = r.1.pointer("/data/0").cloned().unwrap_or(Value::Null);
  Ok(ok(r, json!({ "success": true, one: row })))
}

async fn terms(x: &Helix<'_>, m: Method, path: &str, who: &str, body: &Value) -> Result<(u16, Value), (u16, Value)> {
  let base = format!("/moderation/blocked_terms?{who}");
  if m == Method::GET {
    let (mut all, mut after) = (Vec::new(), String::new());
    for _ in 0..100 {
      let page = if after.is_empty() { String::new() } else { format!("&after={}", crate::util::path_seg(&after)) };
      let r = x.call(Method::GET, &format!("{base}&first=100{page}"), None).await;
      if r.0 != 200 {
        return Ok(r);
      }
      all.extend(r.1.get("data").and_then(Value::as_array).cloned().unwrap_or_default());
      after = r.1.pointer("/pagination/cursor").and_then(Value::as_str).unwrap_or("").to_owned();
      if after.is_empty() {
        break;
      }
    }
    let at = |v: &Value| v.get("created_at").and_then(Value::as_str).unwrap_or("").to_owned();
    all.sort_by_key(|v| std::cmp::Reverse(at(v)));
    return Ok((200, json!({ "terms": all, "truncated": !after.is_empty() })));
  }
  if m == Method::POST {
    let r = x.call(m, &base, Some(json!({ "text": text(body, "text", 500)? }))).await;
    let row = r.1.pointer("/data/0").cloned().unwrap_or(Value::Null);
    return Ok(ok(r, json!({ "term": row })));
  }
  let url = format!("{base}&id={}", id_of(body, path, "id")?);
  Ok(ok(x.call(m, &url, None).await, json!({ "success": true })))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn each_route_has_its_tool_and_a_read_asks_for_less() {
    assert_eq!(Tool::of("/api/mod/chat-settings?channel=a"), Some(Tool::ChatSettings));
    assert_eq!(Tool::of("/api/mod/warn"), None);
    assert_eq!(Tool::of("/api/chat/color"), None);
    assert!(Tool::ChatSettings.needs(true).is_empty());
    assert_eq!(Tool::Shield.needs(true), ["moderator:read:shield_mode"]);
    assert_eq!(Tool::Shield.needs(false).len(), 2);
    for t in Tool::ALL {
      assert!(!t.scopes().is_empty() && !t.words().is_empty() && !t.id().is_empty());
    }
  }

  #[test]
  fn a_parameter_comes_from_the_body_or_the_query() {
    assert_eq!(param("/api/mod/shield?channel=abc", &Value::Null, "channel"), "abc");
    assert_eq!(param("/api/mod/shield", &json!({ "channel": "x" }), "channel"), "x");
    assert_eq!(param("/api/mod/shield", &Value::Null, "channel"), "");
  }
}
