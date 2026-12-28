// mod actions with no heatsync account: ban, timeout, unban and delete a line, straight from this machine to
// twitch's helix and kick's public api with the sign-in made to send (device.rs). heatsync is not in the path: the
// platform decides who may moderate, and its own answer is what is said back.
//
// a sign-in made now holds the mod permissions from the start (the one login asks for everything); an older one does
// not, and asks once for the whole list (app/devtools.rs). an action on a sign-in without them touches nothing and says `Fail::DeviceMod`; a platform that says "not a
// mod" is told as it is
use serde_json::{Value, json};
use std::time::Duration;

use super::device::{self, Fresh, Keep};
use super::http;
use super::modact::{Fail, Req, SLOW};
use super::{NetEvent, ORIGIN, Out};
use crate::i18n::t;
use crate::model::message::Platform;
use crate::model::modcmd::Verb;

const MAX_REPLY: usize = 16 << 10;
const TIMEOUT: Duration = Duration::from_secs(12);

// where each platform's calls go: the real hosts, or a local one in the tests
#[derive(Clone, Copy)]
pub struct Hosts<'a> {
  pub helix: &'a str,
  pub kick: &'a str,
  // twitch's check of a token: who it is, the app it belongs to, the permissions it holds
  pub twitch_id: &'a str,
  // kick's look at a token: the permissions it holds
  pub kick_id: &'a str,
  // the renewal of a sign-in (device.rs)
  pub heat: &'a str,
}

pub const LIVE: Hosts<'static> = Hosts {
  helix: "https://api.twitch.tv/helix",
  kick: "https://api.kick.com/public/v1",
  twitch_id: "https://id.twitch.tv/oauth2",
  kick_id: "https://id.kick.com/oauth/token/introspect",
  heat: ORIGIN,
};

// the permission each action is refused without, in twitch's own names (kick's are checked by its own list)
fn twitch_needs(verb: Verb) -> &'static str {
  match verb {
    Verb::Delete => "moderator:manage:chat_messages",
    _ => "moderator:manage:banned_users",
  }
}

fn kick_needs(verb: Verb) -> &'static str {
  match verb {
    Verb::Delete => "moderation:chat_message:manage",
    _ => "moderation:ban",
  }
}

// one action, said back to the app the way a heatsync one is
pub async fn run(http: reqwest::Client, twitch: Keep, kick: Keep, r: Req, out: Out) {
  let res = act(&http, LIVE, if r.platform == Platform::Kick { &kick } else { &twitch }, &r).await;
  out.send(NetEvent::ModDone(Box::new(super::modact::Done {
    platform: r.platform,
    chan: r.chan,
    verb: r.verb,
    login: r.login,
    msg_id: r.msg_id,
    res,
  })));
}

// /nuke's deletes, paced as ever (modact.rs), each on the sign-in of its own platform
pub async fn nuke(http: reqwest::Client, twitch: Keep, kick: Keep, reqs: Vec<Req>, term: String, out: Out) {
  super::modact::nuke_with(reqs, term, out, &Both { http, twitch, kick }).await;
}

struct Both {
  http: reqwest::Client,
  twitch: Keep,
  kick: Keep,
}

impl super::modact::Doer for Both {
  fn go<'a>(&'a self, r: &'a Req) -> super::modact::Step<'a> {
    Box::pin(async move {
      act(&self.http, LIVE, if r.platform == Platform::Kick { &self.kick } else { &self.twitch }, r).await
    })
  }
}

pub async fn act(http: &reqwest::Client, h: Hosts<'_>, keep: &Keep, r: &Req) -> Result<(), Fail> {
  match r.platform {
    Platform::Twitch => twitch(http, h, keep, r).await,
    Platform::Kick => kick(http, h, keep, r).await,
    Platform::Youtube => Err(Fail::Other(t("net1.grant.youtube").into())),
  }
}

// a token good for a call now, or why not (said plainly)
pub(super) async fn token(keep: &Keep, h: &Hosts<'_>, p: Platform, refused: Option<&str>) -> Result<String, Fail> {
  match keep.fresh_at(h.heat, refused).await {
    Fresh::Token(g) => Ok(g.access),
    Fresh::None | Fresh::Gone => Err(Fail::Other(device::dropped(p))),
    Fresh::Offline(why) => Err(Fail::Other(why)),
  }
}

fn raw_message(v: &Value) -> &str {
  v.get("message").and_then(Value::as_str).unwrap_or("")
}

fn said(v: &Value) -> String {
  http::server_words(raw_message(v))
}

// what a platform's refusal reads as. 401/403 are told apart by the callers (a missing permission or "not a mod")
fn other(code: u16, v: &Value) -> Fail {
  Fail::Other(match code {
    429 => t(SLOW).into(),
    _ => match said(v) {
      w if w.is_empty() => http::plain_status(code),
      w => w,
    },
  })
}

async fn call(
  http: &reqwest::Client,
  method: reqwest::Method,
  url: &str,
  token: &str,
  client_id: Option<&str>,
  body: Option<&Value>,
  what: &str,
) -> Result<(u16, Value), Fail> {
  let mut req = http.request(method, url).bearer_auth(token).timeout(TIMEOUT);
  if let Some(c) = client_id {
    req = req.header("client-id", c);
  }
  if let Some(b) = body {
    req = req.header("content-type", "application/json").body(b.to_string());
  }
  let r = req.send().await.map_err(|e| Fail::Other(http::offline(what, e)))?;
  let code = r.status().as_u16();
  let v = http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null);
  Ok((code, v))
}

// ---- twitch

pub(super) struct Facts {
  pub(super) client_id: String,
  pub(super) user_id: String,
  pub(super) scopes: Vec<String>,
}

// twitch's own look at the token. None = twitch turned it down; Err = could not ask
pub(super) async fn facts(http: &reqwest::Client, h: &Hosts<'_>, token: &str) -> Result<Option<Facts>, Fail> {
  let r = http
    .get(format!("{}/validate", h.twitch_id))
    .header("authorization", format!("OAuth {token}"))
    .timeout(TIMEOUT)
    .send()
    .await
    .map_err(|e| Fail::Other(http::offline("twitch", e)))?;
  match r.status().as_u16() {
    200 => {
      let v = http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null);
      let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
      Ok(Some(Facts {
        client_id: s("client_id"),
        user_id: s("user_id"),
        scopes: v
          .get("scopes")
          .and_then(Value::as_array)
          .into_iter()
          .flatten()
          .filter_map(Value::as_str)
          .take(64)
          .map(str::to_owned)
          .collect(),
      }))
    }
    401 => Ok(None),
    c => Err(Fail::Other(http::plain_status(c))),
  }
}

async fn helix_id(
  http: &reqwest::Client,
  h: &Hosts<'_>,
  f: &Facts,
  token: &str,
  login: &str,
) -> Result<Box<str>, Fail> {
  let url = format!("{}/users?login={}", h.helix, crate::util::path_seg(login));
  let (code, v) = call(http, reqwest::Method::GET, &url, token, Some(&f.client_id), None, "twitch").await?;
  if code != 200 {
    return Err(other(code, &v));
  }
  match v.pointer("/data/0/id").and_then(Value::as_str) {
    Some(id) => Ok(id.into()),
    None => Err(Fail::Other(t("net2.http.not_found").into())),
  }
}

async fn twitch(http: &reqwest::Client, h: Hosts<'_>, keep: &Keep, r: &Req) -> Result<(), Fail> {
  let (mut tok, mut facts_) = (token(keep, &h, Platform::Twitch, None).await?, None);
  // one renewal if twitch calls the token dead
  for _ in 0..2 {
    match facts(http, &h, &tok).await? {
      Some(f) => {
        facts_ = Some(f);
        break;
      }
      None => {
        let again = token(keep, &h, Platform::Twitch, Some(&tok)).await?;
        if again == tok {
          return Err(Fail::Other(device::turned_down(Platform::Twitch)));
        }
        tok = again;
      }
    }
  }
  let Some(f) = facts_ else { return Err(Fail::Other(device::turned_down(Platform::Twitch))) };
  // the first mod action on a chat-only sign-in: nothing is asked of twitch, the permission is asked of the person
  if !f.scopes.iter().any(|s| s == twitch_needs(r.verb)) {
    return Err(Fail::DeviceMod(Platform::Twitch));
  }
  let room = match &r.room {
    Some(id) => id.clone(),
    None => helix_id(http, &h, &f, &tok, &r.chan).await?,
  };
  let base =
    format!("broadcaster_id={}&moderator_id={}", crate::util::path_seg(&room), crate::util::path_seg(&f.user_id));
  let cid = Some(f.client_id.as_str());
  let (code, v) = if r.verb == Verb::Delete {
    let id = r.msg_id.as_deref().unwrap_or("");
    let url = format!("{}/moderation/chat?{base}&message_id={}", h.helix, crate::util::path_seg(id));
    call(http, reqwest::Method::DELETE, &url, &tok, cid, None, "twitch").await?
  } else {
    let uid = match &r.user_id {
      Some(id) => id.clone(),
      None => helix_id(http, &h, &f, &tok, &r.login).await?,
    };
    if r.verb == Verb::Unban {
      let url = format!("{}/moderation/bans?{base}&user_id={}", h.helix, crate::util::path_seg(&uid));
      call(http, reqwest::Method::DELETE, &url, &tok, cid, None, "twitch").await?
    } else {
      let mut data = json!({ "user_id": &*uid });
      if let Some(s) = r.verb.seconds() {
        data["duration"] = json!(s.clamp(1, crate::model::modcmd::MAX_TIMEOUT));
      }
      if let Some(why) = r.reason.as_ref().filter(|w| !w.is_empty()) {
        data["reason"] = json!(why.chars().take(500).collect::<String>());
      }
      let url = format!("{}/moderation/bans?{base}", h.helix);
      call(http, reqwest::Method::POST, &url, &tok, cid, Some(&json!({ "data": data })), "twitch").await?
    }
  };
  match code {
    200..=299 => Ok(()),
    // a 401 that names a missing permission is the ask, not a dead sign-in
    401 if raw_message(&v).to_lowercase().contains("missing scope") => Err(Fail::DeviceMod(Platform::Twitch)),
    401 => Err(Fail::Other(device::turned_down(Platform::Twitch))),
    403 => Err(Fail::Other(t("net2.http.not_mod").into())),
    _ => Err(other(code, &v)),
  }
}

// ---- kick

async fn kick_id(http: &reqwest::Client, h: &Hosts<'_>, token: &str, slug: &str) -> Result<u64, Fail> {
  let url = format!("{}/channels?slug={}", h.kick, crate::util::path_seg(slug));
  let (code, v) = call(http, reqwest::Method::GET, &url, token, None, None, "kick").await?;
  if !(200..300).contains(&code) {
    return Err(match code {
      401 => Fail::Other(device::turned_down(Platform::Kick)),
      404 => Fail::Other(t("net2.http.not_found").into()),
      c => other(c, &v),
    });
  }
  super::kickdirect::broadcaster(&v).ok_or_else(|| Fail::Other(t("net2.http.not_found").into()))
}

// kick's 403 is "you may not": the mod permissions were never allowed (the first mod action), or kick says this
// person does not moderate there. kick's own list of what the token holds tells which; when it will not say, the
// safe reading is the first (asking again costs one sign-in, never a wrong "you are not a mod")
async fn kick_refusal(http: &reqwest::Client, h: &Hosts<'_>, token: &str, verb: Verb) -> Fail {
  let held = async {
    let r = http.post(h.kick_id).bearer_auth(token).timeout(TIMEOUT).send().await.ok()?;
    let v = http::read_json(r, MAX_REPLY).await.ok()?;
    let d = v.get("data")?;
    (d.get("active").and_then(Value::as_bool) == Some(true))
      .then(|| d.get("scope").and_then(Value::as_str).map(|s| s.split_whitespace().any(|x| x == kick_needs(verb))))?
  }
  .await;
  match held {
    Some(true) => Fail::Other(t("net2.http.not_mod").into()),
    _ => Fail::DeviceMod(Platform::Kick),
  }
}

async fn kick(http: &reqwest::Client, h: Hosts<'_>, keep: &Keep, r: &Req) -> Result<(), Fail> {
  let mut bad: Option<String> = None;
  // a 401 is renewed once and tried again
  for _ in 0..2 {
    let tok = token(keep, &h, Platform::Kick, bad.as_deref()).await?;
    if bad.as_deref() == Some(tok.as_str()) {
      break;
    }
    let slug = r.chan.to_lowercase();
    let bid = kick_id(http, &h, &tok, &slug).await?;
    let (code, v) = if r.verb == Verb::Delete {
      let id = r.msg_id.as_deref().unwrap_or("");
      let url = format!("{}/chat/{}", h.kick, crate::util::path_seg(id));
      call(http, reqwest::Method::DELETE, &url, &tok, None, None, "kick").await?
    } else {
      // a kick person's id is their channel's; their slug swaps _ for -
      let who = r.login.to_lowercase().replace('_', "-");
      let uid = kick_id(http, &h, &tok, &who).await?;
      let mut body = json!({ "broadcaster_user_id": bid, "user_id": uid });
      let url = format!("{}/moderation/bans", h.kick);
      if r.verb == Verb::Unban {
        call(http, reqwest::Method::DELETE, &url, &tok, None, Some(&body), "kick").await?
      } else {
        if let Some(s) = r.verb.seconds() {
          // kick counts a timeout in whole minutes (its own words say if it is too long)
          body["duration"] = json!(s.div_ceil(60).max(1));
        }
        if let Some(why) = r.reason.as_ref().filter(|w| !w.is_empty()) {
          body["reason"] = json!(why.chars().take(100).collect::<String>());
        }
        call(http, reqwest::Method::POST, &url, &tok, None, Some(&body), "kick").await?
      }
    };
    match code {
      200..=299 => return Ok(()),
      401 => bad = Some(tok),
      403 => return Err(kick_refusal(http, &h, &tok, r.verb).await),
      _ => return Err(other(code, &v)),
    }
  }
  Err(Fail::Other(device::turned_down(Platform::Kick)))
}

#[cfg(test)]
mod tests;
