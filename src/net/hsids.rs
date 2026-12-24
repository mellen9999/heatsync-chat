// which of these twitch people have a heatsync account (the ext's keepOnDevice, the terminal app's `among`): the
// public GET /api/users/ids?names=a,b,c, 50 names a call, no login sent: heatsync is only asked who has one and
// keeps nothing. a call that fails stops the walk and what was found is kept
use std::time::Duration;

use super::{NetEvent, ORIGIN, Out, social};
use crate::model::import;
use crate::model::localfollow;

// names the lookup takes in one call
const BATCH: usize = 50;

// `people`: (twitch id, login), the logins already checked ([a-z0-9_]) so they need no escaping
pub async fn run(http: reqwest::Client, people: Vec<(Box<str>, Box<str>)>, out: Out) {
  let (mut found, mut whole) = (Vec::new(), true);
  for chunk in people.chunks(BATCH) {
    // a list holds this many people: the rest of the walk could not be kept
    if found.len() >= localfollow::CAP {
      break;
    }
    let names = chunk.iter().map(|p| &*p.1).collect::<Vec<_>>().join(",");
    let req = http.get(format!("{ORIGIN}/api/users/ids?names={names}")).timeout(Duration::from_secs(8));
    let (status, v) = social::call(req).await;
    if status != 200 {
      whole = false;
      break;
    }
    found.extend(import::on_heatsync(chunk, v.get("ids").unwrap_or(&serde_json::Value::Null)));
  }
  out.send(NetEvent::HsPeople { found, whole });
}
