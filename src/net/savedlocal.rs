// saved posts kept on this device while signed out (model/localsaved.rs): a page of them read back by id from the
// public message route (the ext's moreLocal), and the move to the account at login (its savedLocalMerge)
use std::time::Duration;

use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::saved::{self, Page, Row};

// the page the list asks for, and how many posts are read at once
pub const PAGE: usize = 20;
const PARALLEL: usize = 5;

enum Got {
  Row(Row),
  // 404: the post is gone, so it leaves the device list
  Gone,
  // no answer, or one we can't use
  Fail,
}

async fn one(http: reqwest::Client, id: Box<str>, at: i64) -> Got {
  let url = format!("{ORIGIN}/api/messages/{}", crate::util::path_seg(&id));
  let (status, v) = call(http.get(url).timeout(Duration::from_secs(10))).await;
  match status {
    200 => saved::parse_message(&v, &id, at).map_or(Got::Fail, Got::Row),
    404 => Got::Gone,
    _ => Got::Fail,
  }
}

// `ids` is one page, newest first. rows come back in that order; the ones that are gone are told first so the
// device list lets go of them. every read failing is "no answer", not an empty list
pub async fn read(http: reqwest::Client, ids: Vec<(Box<str>, i64)>, later: bool, out: Out) {
  let mut rows = Vec::new();
  let (mut gone, mut failed) = (Vec::new(), 0);
  for chunk in ids.chunks(PARALLEL) {
    let mut jobs = tokio::task::JoinSet::new();
    for (i, (id, at)) in chunk.iter().enumerate() {
      let (http, id, at) = (http.clone(), id.clone(), *at);
      jobs.spawn(async move { (i, one(http, id, at).await) });
    }
    let mut done: Vec<(usize, Got)> = Vec::new();
    while let Some(r) = jobs.join_next().await {
      match r {
        Ok(r) => done.push(r),
        // a read that panicked is no answer
        Err(_) => failed += 1,
      }
    }
    done.sort_by_key(|(i, _)| *i);
    for (i, g) in done {
      match g {
        Got::Row(r) => rows.push(r),
        Got::Gone => gone.push(chunk[i].0.clone()),
        Got::Fail => failed += 1,
      }
    }
  }
  if !gone.is_empty() {
    out.send(NetEvent::SavedGone(gone));
  }
  let res = if rows.is_empty() && failed > 0 { Err(0) } else { Ok(Page { rows, next: None }) };
  out.send(NetEvent::Saved(later, res));
}

// POST /api/bookmarks/:id for each, oldest first. taken already (409) or gone (404, or a bad id: 400) counts as
// moved; a lapsed login, a rate limit or no answer stops the run and leaves the rest for the next login. which
// ids are done goes back
pub async fn merge(http: reqwest::Client, token: String, ids: Vec<Box<str>>, out: Out) {
  let mut done: Vec<Box<str>> = Vec::new();
  for id in ids.into_iter().take(crate::model::localsaved::CAP) {
    let url = format!("{ORIGIN}/api/bookmarks/{}", crate::util::path_seg(&id));
    let (status, _) = call(http.post(url).bearer_auth(&token)).await;
    match status {
      0 | 401 | 429 => break,
      200..=299 | 400 | 404 | 409 => done.push(id),
      _ => {}
    }
  }
  out.send(NetEvent::SavedMerged(done));
}
