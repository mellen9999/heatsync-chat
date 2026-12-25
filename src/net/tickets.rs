// an emote ticket's pictures (net::dupe::ticket): GET /api/emote-tickets/<id>, public, no login. one request per
// ticket, a few at a time; what comes back is the sender's picks for that line, in the shape a history ref has
use std::time::Duration;

use serde_json::Value;
use tokio::sync::Semaphore;

use super::{NetEvent, ORIGIN, Out, dupe::ticket, http, recent};
use crate::model::message::HsEmote;

// requests at once: a busy room is a burst of tickets, never a burst of connections
static SLOTS: Semaphore = Semaphore::const_new(6);
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BODY: usize = 64 << 10;

#[derive(Debug)]
pub enum Answer {
  // the pictures the sender picked, as this app draws a pick
  Found(Box<[HsEmote]>),
  // heatsync answered 200 with nothing to draw (a hello ticket): the sender uses heatsync, the line stays plain
  Empty,
  // heatsync has no such ticket (never filed, or it expired): the line is plain, and will stay so
  Missing,
  // no answer (offline, a server error): the line is plain for now, and a later one asks again
  Failed,
}

pub async fn fetch(http: reqwest::Client, n: u32, out: Out) {
  let Ok(_slot) = SLOTS.acquire().await else { return };
  out.send(NetEvent::Ticket(n, ask(&http, n).await));
}

async fn ask(client: &reqwest::Client, n: u32) -> Answer {
  let url = format!("{ORIGIN}/api/emote-tickets/{}", ticket::id(n));
  let Ok(r) = client.get(url).timeout(TIMEOUT).send().await else { return Answer::Failed };
  match r.status().as_u16() {
    404 => Answer::Missing,
    200 => match http::read_json(r, MAX_BODY).await {
      Ok(v) => read(&v),
      Err(_) => Answer::Failed,
    },
    _ => Answer::Failed,
  }
}

// `{ refs: { word: { p, id, url?, z?, a? } } }`
pub(crate) fn read(v: &Value) -> Answer {
  let refs = v.get("refs");
  let picks = recent::picks(refs.unwrap_or(&Value::Null));
  match (picks.is_empty(), refs.is_some_and(Value::is_object)) {
    (false, _) => Answer::Found(picks),
    (true, true) => Answer::Empty,
    (true, false) => Answer::Missing,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn an_answer_reads_as_picks_and_nothing_else_draws() {
    let v = json!({"refs": {
      "KEKW": {"p": "7tv", "id": "01ABC"},
      "santa": {"p": "hs", "id": "9", "url": "/emote/9.webp", "z": true},
      "bad name": {"p": "7tv", "id": "1"},
      "evil": {"p": "hs", "id": "2", "url": "http://tracker.example/x.png"}
    }});
    let Answer::Found(p) = read(&v) else { panic!("found") };
    let names: Vec<&str> = p.iter().map(|x| &*x.0).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&"KEKW") && names.contains(&"santa"));
    assert!(p.iter().find(|x| &*x.0 == "santa").unwrap().2, "zero width carried");
    assert!(matches!(read(&json!({"refs": {}})), Answer::Empty), "a hello ticket: 200, no refs");
    assert!(matches!(read(&json!({"refs": {"bad name": {"p": "7tv", "id": "1"}}})), Answer::Empty));
    assert!(matches!(read(&json!({"error": "not_found"})), Answer::Missing));
    assert!(matches!(read(&json!("junk")), Answer::Missing));
  }
}
