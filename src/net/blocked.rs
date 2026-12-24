// a twitch room's blocked terms through heatsync (ext background.js blocked_terms): GET / POST / DELETE
// /api/mod/blocked-terms. needs the twitch `blockedterms` permission pack; the server's helix call is the
// moderator check
use reqwest::Method;
use serde_json::{Value, json};

use super::devtools::Via;
use super::{NetEvent, Out};
use crate::model::blocked::{self, Term};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the heatsync session lapsed
  Auth,
  // the twitch login lacks the blocked terms permission
  Relink,
  NotMod,
  // the term (or the room) is gone already
  Gone,
  Limited,
  Other,
}

pub enum Op {
  List,
  Add(String),
  Remove(Box<str>),
}

pub enum Got {
  List(Vec<Term>, bool),
  Added(Term),
  Removed(Box<str>),
}

pub async fn run(http: reqwest::Client, via: Option<Via>, room: Box<str>, op: Op, out: Out) {
  let res = match via {
    None => Err(Fail::Auth),
    // a twitch room id (ROOMSTATE): digits, nothing that could bend the url
    Some(_) if room.is_empty() || room.len() > 20 || !room.bytes().all(|b| b.is_ascii_digit()) => Err(Fail::Other),
    Some(t) => ask(&http, &t, &room, op).await,
  };
  out.send(NetEvent::Blocked { room, res });
}

async fn ask(http: &reqwest::Client, via: &Via, room: &str, op: Op) -> Result<Got, Fail> {
  let path = "/api/mod/blocked-terms";
  let (status, v) = match &op {
    Op::List => via.send(http, Method::GET, &format!("{path}?broadcaster_id={room}"), None).await,
    Op::Add(text) => via.send(http, Method::POST, path, Some(json!({ "broadcaster_id": room, "text": text }))).await,
    Op::Remove(id) => via.send(http, Method::DELETE, path, Some(json!({ "broadcaster_id": room, "id": &**id }))).await,
  };
  classify(status, &v)?;
  match op {
    Op::List => {
      let (terms, more) = blocked::list(&v);
      Ok(Got::List(terms, more))
    }
    Op::Add(_) => v.get("term").and_then(blocked::term).map(Got::Added).ok_or(Fail::Other),
    Op::Remove(id) => Ok(Got::Removed(id)),
  }
}

pub fn classify(status: u16, v: &Value) -> Result<(), Fail> {
  if (200..300).contains(&status) {
    return Ok(());
  }
  let relink = v.get("relink_required").and_then(Value::as_bool) == Some(true)
    || v.get("error").and_then(Value::as_str) == Some("relink_required");
  Err(match status {
    401 if relink => Fail::Relink,
    401 => Fail::Auth,
    403 => Fail::NotMod,
    404 => Fail::Gone,
    429 => Fail::Limited,
    _ => Fail::Other,
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn answers_like_the_server_gives_them() {
    assert_eq!(classify(200, &json!({"terms": []})), Ok(()));
    let pack = json!({"error": "twitch blocked-terms scopes not granted", "relink_required": true, "scope_pack": "blockedterms"});
    assert_eq!(classify(401, &pack), Err(Fail::Relink));
    // a bare 401 is our own session: relinking twitch can't fix it
    assert_eq!(classify(401, &json!({"error": "unauthorized"})), Err(Fail::Auth));
    assert_eq!(classify(403, &json!({"error": "not a moderator of this channel"})), Err(Fail::NotMod));
    assert_eq!(classify(404, &Value::Null), Err(Fail::Gone));
    assert_eq!(classify(429, &Value::Null), Err(Fail::Limited));
    assert_eq!(classify(502, &Value::Null), Err(Fail::Other));
  }
}
