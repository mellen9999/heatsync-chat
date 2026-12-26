// a joined kick channel's own art and emotes, fetched once it is joined
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::{NetEvent, Out, retry};
use crate::badges;
use crate::emotes::providers;
use crate::util::time::now_ms;

// a loaded channel's art and emotes are asked for again after this long (a streamer adds a few now and then),
// not at every tab that merges the channel
const FRESH_MS: i64 = 6 * 3_600_000;

// which kick channels this run has asked for emotes and badges, and how that went: the app joins a channel once
// per tab that has it (restored, synced, temp, a twitch tab's linked leg), and the second ask for a channel
// that is loaded or on its way is the same ask
#[derive(Clone, Default)]
pub struct Asked(Arc<Mutex<Book>>);

#[derive(Default)]
struct Book {
  next: u64,
  // (ask number, when it landed; None = still on its way)
  rooms: HashMap<Box<str>, (u64, Option<i64>)>,
}

impl Asked {
  fn book(&self) -> std::sync::MutexGuard<'_, Book> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }

  // the ask number when `slug` wants fetching now: never asked, asked and failed, or loaded long ago
  pub fn claim(&self, slug: &str, now: i64) -> Option<u64> {
    let mut b = self.book();
    if b.rooms.get(slug).is_some_and(|&(_, at)| at.is_none_or(|t| now - t < FRESH_MS)) {
      return None;
    }
    b.next += 1;
    let n = b.next;
    b.rooms.insert(slug.into(), (n, None));
    Some(n)
  }

  fn landed(&self, slug: &str, n: u64, now: i64) {
    if let Some(r) = self.book().rooms.get_mut(slug).filter(|r| r.0 == n) {
      r.1 = Some(now);
    }
  }

  // an ask that ended without an answer (the tab closed, it gave up) is nothing to wait for
  fn lapsed(&self, slug: &str, n: u64) {
    let mut b = self.book();
    if b.rooms.get(slug).is_some_and(|r| r.0 == n) {
      b.rooms.remove(slug);
    }
  }

  // the channel's art left with its last tab: a new tab asks again
  pub fn forget(&self, slug: &str) {
    self.book().rooms.remove(slug);
  }
}

// a kick channel's subscriber art, a few tries (a channel with no art of its own answers fine and
// sends nothing; lines then wear the "sub" word, like the ext)
pub async fn sub_art(http: reqwest::Client, slug: Box<str>, out: Out) {
  let what = format!("{slug}'s kick badges");
  if let Some(art) = retry::until_n(&out, &what, 3, || true, || badges::fetch::kick_channel(&http, &slug)).await
    && !art.is_empty()
  {
    out.send(NetEvent::KickBadges(slug, art));
  }
}

// a kick channel's emotes, until they arrive or no tab merges the channel any more. `n` is the ask `Asked::claim`
// numbered, so a lapsed ask never wipes a newer one
pub async fn emotes(http: reqwest::Client, slug: Box<str>, tab: retry::Watch, (asked, n): (Asked, u64), out: Out) {
  let (what, url) = (format!("{slug}'s kick emotes"), providers::kick_url(&slug));
  match retry::until(&out, &what, || tab.alive(), || providers::fetch(&http, &url)).await {
    Some(v) => {
      asked.landed(&slug, n, now_ms());
      out.send(NetEvent::KickEmotes(slug, providers::kick(&v)));
    }
    None => asked.lapsed(&slug, n),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const HOUR: i64 = 3_600_000;

  #[test]
  fn a_channel_loaded_or_on_its_way_is_not_asked_for_again() {
    let a = Asked::default();
    let n = a.claim("xqc", 0).expect("first tab asks");
    assert_eq!(a.claim("xqc", 1000), None, "a second tab while it loads is the same ask");
    a.landed("xqc", n, 2000);
    assert_eq!(a.claim("xqc", 3000), None, "and after it landed");
    assert_eq!(a.claim("xqc", 2000 + FRESH_MS - 1), None, "the set hardly changes within hours");
    assert!(a.claim("other", 3000).is_some(), "another channel is its own ask");
    assert!(a.claim("xqc", 2000 + FRESH_MS + HOUR).is_some(), "a long-open app does refresh it");
  }

  #[test]
  fn an_ask_that_lapsed_or_a_channel_left_is_asked_again() {
    let a = Asked::default();
    let n = a.claim("xqc", 0).unwrap();
    a.lapsed("xqc", n);
    let m = a.claim("xqc", 1).expect("the ask ended unanswered, the next tab asks");
    a.lapsed("xqc", n);
    assert_eq!(a.claim("xqc", 2), None, "the old ask ending never wipes the newer one");
    a.landed("xqc", m, 3);
    a.forget("xqc");
    assert!(a.claim("xqc", 4).is_some(), "its last tab left, its art went with it");
  }
}
