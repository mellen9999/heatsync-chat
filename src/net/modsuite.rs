// twitch's mod suite through heatsync (ext background.js mod_suite): POST /api/mod/warn, /shoutout and
// /shield, GET /api/mod/shield. needs the twitch `modsuite` permission pack; the server's helix call is
// the moderator check. the room is named by login
use reqwest::Method;
use serde_json::{Value, json};

use super::blocked::{Fail, classify};
use super::devtools::Via;
use super::{NetEvent, Out};
use crate::model::modsuite::Cmd;

pub async fn run(http: reqwest::Client, via: Option<Via>, chan: Box<str>, cmd: Cmd, out: Out) {
  let res = match via {
    None => Err(Fail::Auth),
    Some(_) if crate::model::modsuite::login(&chan).as_deref() != Some(&*chan) => Err(Fail::Other),
    Some(t) => ask(&http, &t, &chan, &cmd).await,
  };
  out.send(NetEvent::Suite { chan, cmd, res });
}

// Ok(Some(on)) = shield mode is now `on`
async fn ask(http: &reqwest::Client, via: &Via, chan: &str, cmd: &Cmd) -> Result<Option<bool>, Fail> {
  let post = |path: &'static str, body: Value| via.send(http, Method::POST, path, Some(body));
  let (status, v) = match cmd {
    Cmd::Warn { user, reason } => {
      post("/api/mod/warn", json!({ "channel": chan, "user": &**user, "reason": reason })).await
    }
    Cmd::Shoutout(user) => post("/api/mod/shoutout", json!({ "channel": chan, "to_user": &**user })).await,
    Cmd::Shield(want) => {
      let on = match want {
        Some(on) => *on,
        None => {
          let path = format!("/api/mod/shield?channel={chan}");
          let (status, v) = via.send(http, Method::GET, &path, None).await;
          classify(status, &v)?;
          !v.get("is_active").and_then(Value::as_bool).ok_or(Fail::Other)?
        }
      };
      let (status, v) = post("/api/mod/shield", json!({ "channel": chan, "is_active": on })).await;
      classify(status, &v)?;
      return Ok(Some(v.get("is_active").and_then(Value::as_bool).unwrap_or(on)));
    }
  };
  classify(status, &v).map(|()| None)
}
