// reads 7tv personal emote sets whole (`GET /v3/emote-sets/<id>`) when the app asks. the one thing sent is a
// set's id, never a person's, and never ours (docs/PRIVACY.md). every answer is hostile: capped, checked
// against the set asked for, emotes bounded and their urls built by us (`emotes::entitle`)
use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Semaphore;

use super::seventv::API;
use super::{NetEvent, ORIGIN, Out, http};
use crate::emotes::live::{id_of, valid_id};
use crate::emotes::personal::Ev;
use crate::emotes::{Set, entitle};
use crate::heatsync::content::{ALWAYS, Cw, cw_mask};

// a personal set is a handful of emotes at a few KB each; this is far past any real one
const MAX_BODY: usize = 1 << 20;
// heatsync's flags answer: at most MAX_SET_EMOTES short rows
const MAX_FLAGS_BODY: usize = 64 << 10;
// sets read per ask, and reads in flight at once across all asks
const MAX_ASK: usize = 32;
pub const IN_FLIGHT: usize = 2;

// heatsync's flags on a set's emotes, by emote id, in ONE ask (`GET /api/emote-flags`, the scanner and mod flags
// 7tv's own bit knows nothing of). only emote ids go, never a person's. a clean id is absent; an always-blocked one
// comes back as ALWAYS. None = unanswered or not that answer: the set is not kept, so it is read again and until
// then its words stay words
async fn flags_of(http: &reqwest::Client, origin: &str, ids: &[&str]) -> Option<HashMap<String, Cw>> {
  let url = format!("{origin}/api/emote-flags?p=7tv&ids={}", ids.join(","));
  let v = http::capped_json(http.get(url).send().await, MAX_FLAGS_BODY).await.ok()?;
  let rows = v.get("flags")?.as_object()?;
  let gone = v.get("gone")?.as_array()?;
  let mut out: HashMap<String, Cw> = rows.iter().map(|(id, r)| (id.clone(), cw_mask(r))).collect();
  for id in gone.iter().filter_map(|g| g.as_str()) {
    *out.entry(id.to_owned()).or_default() |= ALWAYS;
  }
  Some(out)
}

// one set: the emotes, or an empty set when 7tv has none by that id (a deleted or never-filled set).
// every emote also carries what heatsync flags it as, and an always-blocked one is dropped
// None = no answer worth keeping (network, a server error, a body that is not that set, flags unread)
async fn one(http: &reqwest::Client, base: &str, origin: &str, set: &str) -> Option<Set> {
  let r = http.get(format!("{base}/v3/emote-sets/{set}")).send().await;
  if r.as_ref().is_ok_and(|r| r.status() == reqwest::StatusCode::NOT_FOUND) {
    return Some(Set::new());
  }
  let v = http::capped_json(r, MAX_BODY).await.ok()?;
  let mut emotes = entitle::set_emotes(&v, set)?;
  let mut ids: Vec<&str> = emotes.values().filter_map(|e| id_of(&e.url)).collect();
  ids.sort_unstable();
  ids.dedup();
  if ids.is_empty() {
    return Some(emotes);
  }
  let flags = flags_of(http, origin, &ids).await?;
  emotes.retain(|_, e| match id_of(&e.url).and_then(|id| flags.get(id)) {
    Some(cw) if cw & ALWAYS != 0 => false,
    Some(cw) => {
      e.cw |= cw;
      true
    }
    None => true,
  });
  Some(emotes)
}

pub async fn read(http: reqwest::Client, gate: Arc<Semaphore>, sets: Vec<Box<str>>, out: Out) {
  read_from(&http, API, ORIGIN, &gate, sets, &out).await;
}

async fn read_from(http: &reqwest::Client, base: &str, origin: &str, gate: &Semaphore, sets: Vec<Box<str>>, out: &Out) {
  for set in sets.into_iter().take(MAX_ASK).filter(|s| valid_id(s)) {
    let Ok(_slot) = gate.acquire().await else { return };
    if let Some(emotes) = one(http, base, origin, &set).await
      && !out.send(NetEvent::Personal(Ev::Set(set, emotes)))
    {
      return;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};

  // a local server: each request gets the next canned reply; the paths asked are kept
  async fn serve(replies: Vec<String>) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let asked: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    tokio::spawn(async move {
      for r in replies {
        let Ok((mut s, _)) = l.accept().await else { return };
        let mut buf = [0u8; 2048];
        let n = s.read(&mut buf).await.unwrap_or(0);
        let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_owned();
        seen.lock().unwrap().push(line);
        let _ = s.write_all(r.as_bytes()).await;
      }
    });
    (base, asked)
  }

  fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}", body.len())
  }

  fn code(c: &str) -> String {
    format!("HTTP/1.1 {c}\r\nconnection: close\r\ncontent-length: 0\r\n\r\n")
  }

  fn row(id: &str, name: &str) -> String {
    format!(r#"{{"id":"{id}","name":"{name}","flags":0,"data":{{"flags":0,"host":{{"url":"//x/e","files":[]}}}}}}"#)
  }

  fn client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::new()
  }

  const CLEAN: &str = r#"{"flags":{},"gone":[]}"#;

  // a set read with heatsync answering `flags` (one canned reply per ask); what landed, the paths 7tv was asked,
  // and the paths heatsync was asked
  async fn run_with(
    replies: Vec<String>,
    flags: Vec<String>,
    sets: &[&str],
  ) -> (Vec<(String, Vec<String>)>, Vec<String>, Vec<String>) {
    let (base, asked) = serve(replies).await;
    let (origin, flag_asked) = serve(flags).await;
    let (tx, rx) = std::sync::mpsc::channel();
    let sets = sets.iter().map(|s| Box::<str>::from(*s)).collect();
    read_from(&client(), &base, &origin, &Semaphore::new(IN_FLIGHT), sets, &Out::Pipe(tx)).await;
    let got = rx
      .try_iter()
      .filter_map(|e| match e {
        NetEvent::Personal(Ev::Set(id, set)) => {
          let mut names: Vec<String> = set.keys().map(|k| k.to_string()).collect();
          names.sort_unstable();
          Some((id.to_string(), names))
        }
        _ => None,
      })
      .collect();
    let paths = |a: &Arc<std::sync::Mutex<Vec<String>>>| -> Vec<String> {
      a.lock().unwrap().iter().map(|l| l.split(' ').nth(1).unwrap_or("").to_owned()).collect()
    };
    (got, paths(&asked), paths(&flag_asked))
  }

  async fn run(replies: Vec<String>, sets: &[&str]) -> (Vec<(String, Vec<String>)>, Vec<String>) {
    let clean = (0..MAX_ASK + 10).map(|_| ok(CLEAN)).collect();
    let (got, paths, _) = run_with(replies, clean, sets).await;
    (got, paths)
  }

  #[tokio::test]
  async fn a_set_is_read_by_its_id_and_nothing_else_is_asked() {
    let body = format!(
      r#"{{"id":"S1","name":"Personal Emotes","flags":4,"emotes":[{},{}]}}"#,
      row("A1", "Kek"),
      row("B2", "Pog")
    );
    let (got, paths) = run(vec![ok(&body)], &["S1"]).await;
    assert_eq!(got, [("S1".to_owned(), vec!["Kek".to_owned(), "Pog".to_owned()])]);
    assert_eq!(paths, ["/v3/emote-sets/S1"]);
  }

  #[tokio::test]
  async fn hostile_answers_leave_nothing_behind() {
    let wrong = format!(r#"{{"id":"OTHER","emotes":[{}]}}"#, row("A1", "Kek"));
    let replies = vec![ok(&wrong), ok("not json"), code("503 Service Unavailable"), ok("[1,2]"), code("404 Not Found")];
    let (got, paths) = run(replies, &["S1", "S2", "S3", "S4", "S5"]).await;
    // only the 404 is an answer (an empty set); a body for another set, junk and a server error are not
    assert_eq!(got, [("S5".to_owned(), Vec::<String>::new())]);
    assert_eq!(paths.len(), 5);
  }

  #[tokio::test]
  async fn a_huge_answer_is_abandoned_and_a_bad_id_is_never_asked() {
    let huge = ok(&"x".repeat(MAX_BODY + 10));
    let (got, paths) = run(vec![huge], &["../etc", "has space", "", "S1"]).await;
    assert!(got.is_empty());
    assert_eq!(paths, ["/v3/emote-sets/S1"], "ids that are not ids are dropped before any request");
  }

  #[tokio::test]
  async fn one_ask_reads_a_bounded_number_of_sets() {
    let replies: Vec<String> = (0..MAX_ASK + 10).map(|_| code("404 Not Found")).collect();
    let ids: Vec<String> = (0..MAX_ASK + 10).map(|i| format!("S{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let (got, paths) = run(replies, &refs).await;
    assert_eq!((got.len(), paths.len()), (MAX_ASK, MAX_ASK));
  }

  // heatsync's flags ride on the set: one ask for every emote id, a flagged emote carries its categories (and so
  // stays a word until the viewer shows them), an always-blocked one is not kept at all
  #[tokio::test]
  async fn heatsyncs_flags_label_the_set_in_one_ask_and_always_blocked_is_dropped() {
    let body =
      format!(r#"{{"id":"S1","flags":4,"emotes":[{},{},{}]}}"#, row("A1", "Kek"), row("B2", "Gory"), row("C3", "Bad"));
    let flags = ok(r#"{"flags":{"B2":{"cw_cats":["gore"],"nsfw":false}},"gone":["C3"]}"#);
    let (got, _, asked) = run_with(vec![ok(&body)], vec![flags], &["S1"]).await;
    assert_eq!(got, [("S1".to_owned(), vec!["Gory".to_owned(), "Kek".to_owned()])], "the blocked one is gone");
    assert_eq!(asked, ["/api/emote-flags?p=7tv&ids=A1,B2,C3"], "one ask, ids only, sorted");
  }

  #[tokio::test]
  async fn a_flagged_emote_is_held_until_its_category_is_shown() {
    use crate::heatsync::content::{Cat, set_shown};
    let body = format!(r#"{{"id":"S1","flags":4,"emotes":[{}]}}"#, row("B2", "Gory"));
    let flags = ok(r#"{"flags":{"B2":{"cw_cats":["gore"],"nsfw":false}},"gone":[]}"#);
    let (base, _) = serve(vec![ok(&body)]).await;
    let (origin, _) = serve(vec![flags]).await;
    let set = one(&client(), &base, &origin, "S1").await.expect("read");
    set_shown([(Cat::Violence, false)]);
    assert!(set["Gory"].hidden());
    set_shown([(Cat::Violence, true)]);
    assert!(!set["Gory"].hidden(), "opted in: it draws");
    set_shown([(Cat::Violence, false)]);
  }

  // heatsync cannot say: nothing lands (the app reads the set again later), never the set unlabelled
  #[tokio::test]
  async fn flags_unreadable_keeps_nothing() {
    let body = format!(r#"{{"id":"S1","flags":4,"emotes":[{}]}}"#, row("A1", "Kek"));
    for bad in [code("503 Service Unavailable"), ok("not json"), ok(r#"{"flags":{}}"#), ok(r#"{"gone":[]}"#), ok("[1]")]
    {
      let (got, _, asked) = run_with(vec![ok(&body)], vec![bad], &["S1"]).await;
      assert!(got.is_empty());
      assert_eq!(asked.len(), 1);
    }
  }

  #[tokio::test]
  async fn an_empty_set_asks_heatsync_nothing() {
    let (got, _, asked) = run_with(vec![code("404 Not Found")], vec![], &["S1"]).await;
    assert_eq!(got.len(), 1);
    assert!(asked.is_empty());
  }
}
