// the account's privacy switches through heatsync (the website's settings › safety › privacy): read with GET
// /api/settings, written one switch at a time with PUT /api/settings `{patches: {key: bool}}` and read back, so
// what is shown is what the server kept. the heatsync session's token is the only credential. every answer is
// hostile json (model::privacy::read)
use serde_json::json;

use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::privacy::{self, Pref, Prefs};

pub enum Op {
  Load,
  Set(Pref, bool),
}

pub enum Got {
  // the account's switches, as far as the answer said them
  Loaded(Prefs),
  // a write the server took: the switches as it now holds them (the one written alone when they could not be read)
  Saved(Pref, Prefs),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the session lapsed
  Auth,
  Limited,
  Other,
}

fn fail(status: u16) -> Fail {
  match status {
    401 => Fail::Auth,
    429 => Fail::Limited,
    _ => Fail::Other,
  }
}

pub async fn run(http: reqwest::Client, token: Option<String>, op: Op, out: Out) {
  let res = match token {
    None => Err(Fail::Auth),
    Some(t) => ask(&http, &t, op).await,
  };
  out.send(NetEvent::Privacy(res));
}

fn get(http: &reqwest::Client, token: &str) -> reqwest::RequestBuilder {
  http.get(format!("{ORIGIN}/api/settings")).bearer_auth(token).timeout(std::time::Duration::from_secs(15))
}

async fn ask(http: &reqwest::Client, token: &str, op: Op) -> Result<Got, Fail> {
  match op {
    Op::Load => match call(get(http, token)).await {
      (200, v) => Ok(Got::Loaded(privacy::read(&v))),
      (s, _) => Err(fail(s)),
    },
    Op::Set(p, on) => {
      let body = json!({ "patches": { p.key(): on } }).to_string();
      let req = http
        .put(format!("{ORIGIN}/api/settings"))
        .bearer_auth(token)
        .header("content-type", "application/json")
        .timeout(std::time::Duration::from_secs(15))
        .body(body);
      match call(req).await.0 {
        200..=299 => {
          let now = match call(get(http, token)).await {
            (200, v) => privacy::read(&v),
            _ => Prefs::default(),
          };
          // not read back: the write was taken, so the switch is what was written
          Ok(Got::Saved(p, if now.0[p.at()].is_some() { now } else { Prefs::only(p, on) }))
        }
        s => Err(fail(s)),
      }
    }
  }
}
