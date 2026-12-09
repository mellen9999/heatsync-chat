// sender inventories from `/api/users/emotes/batch`: ≤15 ids per request, one request in flight,
// a short gather window so a burst of new chatters costs one round trip
use std::collections::VecDeque;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;

use super::{NetEvent, ORIGIN, Out};
use crate::cosmetics::id::PaintId;
use crate::emotes::providers::fetch;
use crate::heatsync::content::{Cat, Cw, shown_mask};
use crate::heatsync::presence::token;
use crate::heatsync::senders::{Set, parse_set};

const BATCH: usize = 15;
const GATHER: Duration = Duration::from_secs(2);
// bounded backlog: a flood of first-sight chatters drops the oldest asks (they re-ask on next sight)
const MAX_QUEUE: usize = 600;

// (twitch user id, opaque cache-bust version from a ws invalidation)
pub type Ask = (u64, Option<Box<str>>);

pub async fn run(http: reqwest::Client, mut rx: UnboundedReceiver<Ask>, out: Out) {
  let mut queue: VecDeque<Ask> = VecDeque::new();
  let add = |q: &mut VecDeque<Ask>, a: Ask| {
    if let Some(x) = q.iter_mut().find(|x| x.0 == a.0) {
      if a.1.is_some() {
        x.1 = a.1;
      }
    } else {
      if q.len() >= MAX_QUEUE {
        q.pop_front();
      }
      q.push_back(a);
    }
  };
  loop {
    if queue.is_empty() {
      let Some(a) = rx.recv().await else { return };
      add(&mut queue, a);
    }
    let gather = tokio::time::sleep(GATHER);
    tokio::pin!(gather);
    while queue.len() < BATCH {
      tokio::select! {
        a = rx.recv() => match a {
          Some(a) => add(&mut queue, a),
          None => return,
        },
        _ = &mut gather => break,
      }
    }
    let n = queue.len().min(BATCH);
    let asks: Vec<Ask> = queue.drain(..n).collect();
    let cut = shown_mask();
    if let Some(sets) = batch(&http, &asks, cut).await
      && !out.send(NetEvent::Senders(sets, cut))
    {
      return;
    }
  }
}

// kick and youtube accounts asked about, a batch at a time: who is a heatsync user there, by their own account id
// (`kick:<id>`, `ytc:<UC id>`). same gather window and bounds as the twitch inventories, no sets are kept
pub async fn run_present(http: reqwest::Client, mut rx: UnboundedReceiver<PaintId>, out: Out) {
  let mut queue: VecDeque<PaintId> = VecDeque::new();
  let add = |q: &mut VecDeque<PaintId>, id: PaintId| {
    if !q.contains(&id) {
      if q.len() >= MAX_QUEUE {
        q.pop_front();
      }
      q.push_back(id);
    }
  };
  loop {
    if queue.is_empty() {
      let Some(id) = rx.recv().await else { return };
      add(&mut queue, id);
    }
    let gather = tokio::time::sleep(GATHER);
    tokio::pin!(gather);
    while queue.len() < BATCH {
      tokio::select! {
        id = rx.recv() => match id {
          Some(id) => add(&mut queue, id),
          None => return,
        },
        _ = &mut gather => break,
      }
    }
    let n = queue.len().min(BATCH);
    let asks: Vec<PaintId> = queue.drain(..n).collect();
    if let Some(answers) = batch_present(&http, &asks).await
      && !out.send(NetEvent::Present(answers))
    {
      return;
    }
  }
}

// None on failure: the ui's in-flight timer retries later; an error is not "not a user"
async fn batch_present(http: &reqwest::Client, asks: &[PaintId]) -> Option<Vec<(PaintId, bool)>> {
  let keys: Vec<(PaintId, String)> = asks.iter().filter_map(|id| Some((id.clone(), token(id)?))).collect();
  if keys.is_empty() {
    return Some(Vec::new());
  }
  let ids: Vec<&str> = keys.iter().map(|(_, k)| k.as_str()).collect();
  let v = fetch(http, &format!("{ORIGIN}/api/users/emotes/batch?ids={}", ids.join(","))).await.ok()?;
  let sets = v.get("sets")?;
  let present = v.get("present");
  Some(
    keys
      .into_iter()
      .map(|(id, key)| {
        // a heatsync user either way: a set with a row in it, or the batch's `present`
        let owns = sets.get(&key).is_some_and(|s| !parse_set(s).is_empty());
        let known = owns || is_present(present, &key);
        (id, known)
      })
      .collect(),
  )
}

// the categories the viewer shows, as the batch's opt-ins (heatsync's include_<category>): without one, a flagged row
// comes as a stub with no picture. the same five every client sends, so the edge's copy is shared
fn includes(cut: Cw) -> String {
  let params = [
    (Cat::Sexual, "sexual"),
    (Cat::Violence, "gore"),
    (Cat::Weapons, "weapons"),
    (Cat::Drugs, "drugs"),
    (Cat::Hate, "hate"),
  ];
  params.iter().filter(|(c, _)| cut & c.bit() != 0).map(|(_, p)| format!("&include_{p}=true")).collect()
}

// None on failure: the ui's in-flight timer retries later; an error is not "owns nothing"
async fn batch(http: &reqwest::Client, asks: &[Ask], cut: Cw) -> Option<Vec<(u64, Set, bool)>> {
  let ids: Vec<String> = asks.iter().map(|(id, _)| format!("twitch:{id}")).collect();
  let mut url = format!("{ORIGIN}/api/users/emotes/batch?ids={}{}", ids.join(","), includes(cut));
  if let Some(v) = asks.iter().rev().find_map(|a| a.1.as_deref()) {
    url.push_str("&v=");
    url.push_str(v);
  }
  let v = fetch(http, &url).await.ok()?;
  let sets = v.get("sets")?;
  let present = v.get("present");
  Some(
    asks
      .iter()
      .zip(&ids)
      .map(|((id, _), key)| (*id, sets.get(key).map_or_else(Set::new, parse_set), is_present(present, key)))
      .collect(),
  )
}

// `present: {"twitch:<id>": true}`: heatsync knows them though no set came (omitted when none)
fn is_present(present: Option<&Value>, key: &str) -> bool {
  present.and_then(|p| p.get(key)).and_then(Value::as_bool) == Some(true)
}

// another user's inventory changed (`emote:added|removed` with a `username`):
// their `senderKeys` → twitch ids, plus the server's cache-bust token
pub fn stale(v: &Value) -> (Vec<u64>, Option<Box<str>>) {
  let Some(keys) = v.get("senderKeys").and_then(Value::as_array) else { return (Vec::new(), None) };
  let ids = keys.iter().take(30).filter_map(|k| k.as_str()?.strip_prefix("twitch:")?.parse().ok()).collect();
  let ver = v
    .get("ver")
    .and_then(|x| match x {
      Value::String(s) => Some(s.clone()),
      Value::Number(n) => Some(n.to_string()),
      _ => None,
    })
    .map(|s| s.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).take(32).collect::<String>())
    .filter(|s| !s.is_empty())
    .map(Into::into);
  (ids, ver)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn presence_asks_name_each_platform_by_its_own_id() {
    let uc = format!("UC{}", "a".repeat(22));
    assert_eq!(token(&PaintId::Kick(7)).as_deref(), Some("kick:7"));
    assert_eq!(token(&PaintId::Youtube(uc.as_str().into())), Some(format!("ytc:{uc}")));
    assert!(token(&PaintId::Twitch(7)).is_none(), "twitch has its own path");
  }

  #[test]
  fn present_is_read_by_the_key_as_sent_and_only_when_true() {
    let v = json!({"twitch:5": true, "twitch:6": false, "twitch:7": "yes"});
    assert!(is_present(Some(&v), "twitch:5"));
    assert!(
      !is_present(Some(&v), "twitch:6") && !is_present(Some(&v), "twitch:7") && !is_present(Some(&v), "twitch:8")
    );
    assert!(!is_present(None, "twitch:5"), "omitted when none");
    assert!(!is_present(Some(&json!([true])), "twitch:5"));
  }

  // the viewer's switches go as the batch's opt-ins, every one off by default, in one order so the edge's copy is
  // shared
  #[test]
  fn the_opt_ins_ride_the_batch() {
    assert_eq!(includes(0), "");
    assert_eq!(includes(Cat::Sexual.bit()), "&include_sexual=true");
    let all = [Cat::Hate, Cat::Drugs, Cat::Weapons, Cat::Violence, Cat::Sexual].iter().fold(0, |m, c| m | c.bit());
    assert_eq!(
      includes(all),
      "&include_sexual=true&include_gore=true&include_weapons=true&include_drugs=true&include_hate=true"
    );
    assert_eq!(includes(crate::heatsync::content::ALWAYS), "", "what nobody opts in to is never asked for");
  }

  #[test]
  fn stale_keys() {
    let v = json!({"senderKeys": ["twitch:12", "kick:foo", "twitch:x", 5, "twitch:7"], "ver": "a&b=1"});
    assert_eq!(stale(&v), (vec![12, 7], Some("ab1".into())));
    assert!(stale(&json!({})).0.is_empty());
  }
}
