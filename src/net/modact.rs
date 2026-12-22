// mod actions through heatsync (POST /api/mod/action). the server holds the twitch / kick mod
// tokens; we only name the room, the person and what to do. twitch wants numeric ids, kick takes
// the channel slug and the login. youtube takes the room (`@handle`), the person's UC channel id and, for a
// delete, the line's own time and words (it finds the message by author + time, and refuses two that fit)
use crate::i18n::t;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{NetEvent, ORIGIN, Out, http, social};
use crate::model::message::Platform;
use crate::model::modcmd::Verb;

// the reply to one mod action
const MAX_REPLY: usize = 64 << 10;

pub struct Req {
  pub platform: Platform,
  // twitch login / kick slug the action happens in
  pub chan: Box<str>,
  // twitch room id when known (ROOMSTATE); looked up from the login otherwise
  pub room: Option<Box<str>>,
  pub verb: Verb,
  // the person (login); for a delete only used in the "did it" line
  pub login: Box<str>,
  pub user_id: Option<Box<str>>,
  pub msg_id: Option<Box<str>>,
  pub reason: Option<String>,
  // youtube delete: the line's time (epoch ms, as the chat read gave it) and its words
  pub msg_ts: Option<i64>,
  pub msg_text: Option<Box<str>>,
}

// what the ui is told when it settles
pub struct Done {
  pub platform: Platform,
  pub chan: Box<str>,
  pub verb: Verb,
  pub login: Box<str>,
  pub msg_id: Option<Box<str>>,
  pub res: Result<(), Fail>,
}

// what a 429 reads as (the server's bucket: 30 actions, one more a second)
pub const SLOW: &str = "net2.modact.slow";

// what the ui is told when a /nuke settles: the deletes that landed (room, message id), out of `total`,
// and why the first failure failed (if any did)
pub struct NukeDone {
  pub term: String,
  pub total: usize,
  pub ok: Vec<(Platform, Box<str>, Box<str>)>,
  pub fail: Option<Fail>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out
  Auth,
  // the twitch login lacks the moderation permission pack: re-link twitch with `mod`
  Relink,
  // youtube moderation needs the opt-in youtube permission (the one chat sending uses)
  YtPermission,
  // a platform sign-in made only to chat (no heatsync login) has no mod permission yet: allow it once (devmod.rs)
  DeviceMod(Platform),
  Other(String),
}

fn body(r: &Req, room: &str, user: Option<&str>) -> Value {
  let mut b = json!({ "action": r.verb.action(), "platform": r.platform.name() });
  match r.platform {
    Platform::Youtube => {
      b["channel"] = json!(&*r.chan);
      if let Some(u) = r.user_id.as_deref() {
        b["target_user_id"] = json!(u);
      }
      if r.verb == Verb::Delete {
        if let Some(t) = r.msg_ts {
          b["message_ts"] = json!(t);
        }
        if let Some(t) = &r.msg_text {
          b["message_text"] = json!(t.chars().take(1000).collect::<String>());
        }
      }
    }
    Platform::Kick => {
      b["channel"] = json!(&*r.chan);
      if r.verb != Verb::Delete {
        b["target_login"] = json!(&*r.login);
      }
    }
    _ => {
      b["broadcaster_id"] = json!(room);
      if let Some(u) = user {
        b["target_user_id"] = json!(u);
      }
    }
  }
  if let Some(id) = &r.msg_id
    && r.verb == Verb::Delete
  {
    b["message_id"] = json!(&**id);
  }
  if let Some(s) = r.verb.seconds() {
    // kick's shortest timeout is a minute
    b["duration_seconds"] = json!(if r.platform == Platform::Kick { s.max(60) } else { s });
  }
  // youtube's api has no reason field
  if let Some(why) = r.reason.as_ref().filter(|_| r.platform != Platform::Youtube) {
    b["reason"] = json!(why);
  }
  b
}

pub async fn run(http: reqwest::Client, token: Option<String>, r: Req, out: Out) {
  let res = match token {
    None => Err(Fail::Auth),
    Some(t) => act(&http, &t, &r).await,
  };
  out.send(NetEvent::ModDone(Box::new(Done {
    platform: r.platform,
    chan: r.chan,
    verb: r.verb,
    login: r.login,
    msg_id: r.msg_id,
    res,
  })));
}

// the first deletes go out at once (the bucket holds 30), the rest one a second, so a hundred don't tail off
// into `rate limited`; a 429 anyway waits and tries that one again
const BURST: usize = 20;
const PACE: Duration = Duration::from_millis(1050);
const RETRIES: usize = 3;
const BUDGET: Duration = Duration::from_secs(150);

pub type Step<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), Fail>> + Send + 'a>>;

// how one delete of a /nuke is made: a heatsync login here, a platform sign-in in devmod.rs
pub trait Doer: Send + Sync {
  fn go<'a>(&'a self, r: &'a Req) -> Step<'a>;
}

struct Heat {
  http: reqwest::Client,
  token: Option<String>,
}

impl Doer for Heat {
  fn go<'a>(&'a self, r: &'a Req) -> Step<'a> {
    Box::pin(async move {
      match &self.token {
        None => Err(Fail::Auth),
        Some(t) => act(&self.http, t, r).await,
      }
    })
  }
}

// /nuke's deletes, one after another. a login that is out (Auth, Relink) ends it: the rest would only fail alike
pub async fn nuke(http: reqwest::Client, token: Option<String>, reqs: Vec<Req>, term: String, out: Out) {
  nuke_with(reqs, term, out, &Heat { http, token }).await;
}

// the same run with the way one delete is made left to the caller
pub async fn nuke_with(reqs: Vec<Req>, term: String, out: Out, doer: &impl Doer) {
  let total = reqs.len();
  let (mut ok, mut fail) = (Vec::new(), None);
  let end = Instant::now() + BUDGET;
  'all: for (i, r) in reqs.into_iter().enumerate() {
    if i >= BURST {
      tokio::time::sleep(PACE).await;
    }
    let mut tries = 0;
    let res = loop {
      let res = doer.go(&r).await;
      match res {
        Err(Fail::Other(e)) if e == t(SLOW) && tries < RETRIES && Instant::now() < end => {
          tries += 1;
          tokio::time::sleep(PACE + PACE / 2).await;
        }
        res => break res,
      }
    };
    match res {
      Ok(()) => ok.push((r.platform, r.chan, r.msg_id.unwrap_or_default())),
      Err(f @ (Fail::Auth | Fail::Relink | Fail::DeviceMod(_))) => {
        fail = Some(f);
        break 'all;
      }
      Err(f) => {
        fail.get_or_insert(f);
        if Instant::now() >= end {
          break 'all;
        }
      }
    }
  }
  out.send(NetEvent::NukeDone(Box::new(NukeDone { term, total, ok, fail })));
}

async fn id_of(http: &reqwest::Client, login: &str) -> Result<Box<str>, Fail> {
  social::resolve(http, login).await.map(|w| w.id).map_err(|_| Fail::Other(format!("couldn't find {login} on twitch")))
}

async fn act(http: &reqwest::Client, token: &str, r: &Req) -> Result<(), Fail> {
  let (mut room, mut user) = (String::new(), None::<Box<str>>);
  if r.platform == Platform::Twitch {
    room = match &r.room {
      Some(id) => id.to_string(),
      None => id_of(http, &r.chan).await?.to_string(),
    };
    if r.verb != Verb::Delete {
      user = Some(match &r.user_id {
        Some(id) => id.clone(),
        None => id_of(http, &r.login).await?,
      });
    }
  }
  let resp = http
    .post(format!("{ORIGIN}/api/mod/action"))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .body(body(r, &room, user.as_deref()).to_string())
    .send()
    .await
    .map_err(|e| Fail::Other(http::offline("heatsync", e)))?;
  let status = resp.status().as_u16();
  let v: Value = http::read_json(resp, MAX_REPLY).await.unwrap_or(Value::Null);
  classify(status, &v)
}

pub fn classify(status: u16, v: &Value) -> Result<(), Fail> {
  if (200..300).contains(&status) && v.get("success").and_then(Value::as_bool) != Some(false) {
    return Ok(());
  }
  let err = v.get("error").and_then(Value::as_str).unwrap_or("");
  if v.get("relink_required").and_then(Value::as_bool) == Some(true) {
    // youtube's permission is the posting one, not twitch's `mod` pack
    return Err(if v.get("platform").and_then(Value::as_str) == Some("youtube") {
      Fail::YtPermission
    } else {
      Fail::Relink
    });
  }
  Err(match status {
    401 => Fail::Auth,
    429 => Fail::Other(t(SLOW).into()),
    0 => Fail::Other(t("net2.http.no_answer").into()),
    403 => Fail::Other(t("net2.http.not_mod").into()),
    _ if err.is_empty() => Fail::Other(http::plain_status(status)),
    _ => Fail::Other(http::server_words(err)),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn req(platform: Platform, verb: Verb) -> Req {
    Req {
      platform,
      chan: "forsen".into(),
      room: Some("22484632".into()),
      verb,
      login: "bob".into(),
      user_id: Some("77".into()),
      msg_id: Some("abc".into()),
      reason: Some("spam".into()),
      msg_ts: Some(1_700_000_000_123),
      msg_text: Some("hello".into()),
    }
  }

  #[test]
  fn twitch_body_names_ids() {
    let b = body(&req(Platform::Twitch, Verb::Timeout(600)), "22484632", Some("77"));
    assert_eq!(b["platform"], "twitch");
    assert_eq!(b["action"], "timeout");
    assert_eq!(b["broadcaster_id"], "22484632");
    assert_eq!(b["target_user_id"], "77");
    assert_eq!(b["duration_seconds"], 600);
    assert_eq!(b["reason"], "spam");
    assert!(b.get("message_id").is_none());
    let d = body(&req(Platform::Twitch, Verb::Delete), "22484632", None);
    assert_eq!(d["action"], "delete_message");
    assert_eq!(d["message_id"], "abc");
  }

  #[test]
  fn kick_body_names_the_slug_and_login() {
    let b = body(&req(Platform::Kick, Verb::Purge), "", None);
    assert_eq!(b["platform"], "kick");
    assert_eq!(b["channel"], "forsen");
    assert_eq!(b["target_login"], "bob");
    // kick's shortest timeout is a minute
    assert_eq!(b["duration_seconds"], 60);
    assert!(b.get("broadcaster_id").is_none());
  }

  #[test]
  fn kick_delete_and_ban_shapes() {
    // a delete names the channel and the message, never a person
    let d = body(&req(Platform::Kick, Verb::Delete), "", None);
    assert_eq!(
      (d["action"].as_str(), d["channel"].as_str(), d["message_id"].as_str()),
      (Some("delete_message"), Some("forsen"), Some("abc"))
    );
    assert!(d.get("target_login").is_none() && d.get("duration_seconds").is_none());
    // a ban names the person, no message and no duration
    let b = body(&req(Platform::Kick, Verb::Ban), "", None);
    assert_eq!(
      (b["action"].as_str(), b["target_login"].as_str(), b["reason"].as_str()),
      (Some("ban"), Some("bob"), Some("spam"))
    );
    assert!(b.get("message_id").is_none() && b.get("duration_seconds").is_none());
    // a long kick timeout keeps its length
    let t = body(&req(Platform::Kick, Verb::Timeout(3600)), "", None);
    assert_eq!(t["duration_seconds"], 3600);
  }

  #[test]
  fn youtube_body_names_the_room_the_channel_id_and_for_a_delete_the_line() {
    let mut r = req(Platform::Youtube, Verb::Delete);
    (r.chan, r.user_id) = ("@abc".into(), Some("UCabcdefghijklmnopqrstuv".into()));
    let d = body(&r, "", None);
    assert_eq!(
      (d["platform"].as_str(), d["action"].as_str(), d["channel"].as_str(), d["target_user_id"].as_str()),
      (Some("youtube"), Some("delete_message"), Some("@abc"), Some("UCabcdefghijklmnopqrstuv"))
    );
    assert_eq!((d["message_ts"].as_i64(), d["message_text"].as_str()), (Some(1_700_000_000_123), Some("hello")));
    assert!(d.get("reason").is_none() && d.get("broadcaster_id").is_none());
    assert_eq!(d["message_id"], "abc");
    let t = body(&req(Platform::Youtube, Verb::Timeout(600)), "", None);
    assert_eq!(t["duration_seconds"], 600);
    assert!(t.get("message_ts").is_none() && t.get("message_text").is_none());
    let long = Req { msg_text: Some("x".repeat(3000).into()), ..req(Platform::Youtube, Verb::Delete) };
    assert_eq!(body(&long, "", None)["message_text"].as_str().map(str::len), Some(1000));
  }

  #[test]
  fn youtube_answers() {
    let gone = json!({"error": "youtube's daily limit — try again tomorrow", "error_code": "quota_exhausted"});
    assert_eq!(classify(503, &gone), Err(Fail::Other("youtube's daily limit — try again tomorrow".into())));
    let unban = json!({"error": "heatsync didn't make that ban — unban it on youtube", "error_code": "unban_unknown"});
    assert!(matches!(classify(409, &unban), Err(Fail::Other(e)) if e.contains("unban it on youtube")));
    assert_eq!(
      classify(401, &json!({"relink_required": true, "platform": "youtube", "scope_pack": "post"})),
      Err(Fail::YtPermission)
    );
  }

  #[test]
  fn answers() {
    assert_eq!(classify(200, &json!({ "success": true })), Ok(()));
    assert_eq!(classify(401, &json!({ "relink_required": true, "scope_pack": "mod" })), Err(Fail::Relink));
    assert_eq!(classify(401, &json!({ "error": "x" })), Err(Fail::Auth));
    assert_eq!(classify(403, &json!({})), Err(Fail::Other("you're not a mod here".into())));
    assert_eq!(
      classify(400, &json!({ "error": "could not find kick user" })),
      Err(Fail::Other("could not find kick user".into()))
    );
  }
}
