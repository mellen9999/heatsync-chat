// the catalog searches (tab-complete, the picker) ask heatsync's emote search (`GET /api/emote-search`, ext
// mcSearch*Api): public, anonymous, nothing of yours sent but the word typed. one request for every provider asked,
// one page each (the route ranks them and has no paging), and every result says what it is flagged as. answers
// are bounded and checked in `model::catalog`, which drops what the viewer's switches hide
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{NetEvent, ORIGIN, Out};
use crate::model::catalog::{PAGES, Page, eligible, parse_7tv, parse_bttv, parse_ffz, parse_hs, picker_query};

// three providers of a few hundred rows each, and the merged list beside them
const MAX_BODY: usize = 2 << 20;
const TIMEOUT: Duration = Duration::from_secs(8);

// the providers asked, as the route names them; `q` is `picker_query`-clean (the route's own rule)
fn url(q: &str, providers: &[&str]) -> String {
  format!("{ORIGIN}/api/emote-search?q={}&p={}", crate::util::path_seg(q), providers.join(","))
}

// tab-complete's answers, kept so a word asked while it was typed (`warm`) is in hand when tab lands, and a longer
// word is cut from a shorter whole answer instead of asked again. the same words the route already gets
const KEEP: usize = 16;
const FRESH: Duration = Duration::from_secs(60);
// fewer rows than this (the route's merged cap is 300, its catalog cap 400) is a word's whole answer
const WHOLE_BELOW: usize = 300;
// [7tv, bttv, ffz]: the providers tab asks, as the route names them
const TAB: [&str; 3] = ["7tv", "bttv", "ffz"];

struct Held {
  q: Box<str>,
  at: Instant,
  v: Value,
}

static HELD: Mutex<VecDeque<Held>> = Mutex::new(VecDeque::new());
// words out now: a tab on one joins the ask that is out instead of starting another
type Flight = Arc<tokio::sync::OnceCell<Option<Value>>>;
static OUT: Mutex<Option<HashMap<Box<str>, Flight>>> = Mutex::new(None);

fn lists(v: &Value) -> impl Iterator<Item = &Vec<Value>> {
  TAB.into_iter().filter_map(|p| v.get("results")?.get(p)?.as_array())
}

fn has(row: &Value, q: &str) -> bool {
  row.get("name").and_then(Value::as_str).is_some_and(|n| n.to_ascii_lowercase().contains(q))
}

// a whole answer: nothing cut off (not partial, under the cap) and every row holds the word. a tag hit in a
// shorter word's answer may be one the longer word keeps, so such an answer is never cut
fn whole(v: &Value, q: &str) -> bool {
  if v.get("partial").and_then(Value::as_bool).unwrap_or(false) || lists(v).count() != TAB.len() {
    return false;
  }
  let rows = lists(v).map(Vec::len).sum::<usize>();
  rows < WHOLE_BELOW && lists(v).flatten().all(|r| has(r, q))
}

// a whole answer for `q`, cut from the longest shorter word's whole answer, as the route would answer it
fn cut(v: &Value, q: &str) -> Value {
  let mut v = v.clone();
  if let Some(res) = v.get_mut("results").and_then(Value::as_object_mut) {
    for l in res.values_mut().filter_map(Value::as_array_mut) {
      l.retain(|r| has(r, q));
    }
  }
  if let Some(m) = v.get_mut("merged").and_then(Value::as_array_mut) {
    m.retain(|r| has(r, q));
  }
  v
}

// what is held for `q`: its own answer, or the cut of a shorter whole one
fn held(q: &str, now: Instant) -> Option<Value> {
  let mut h = HELD.lock().ok()?;
  h.retain(|e| now.duration_since(e.at) < FRESH);
  if let Some(e) = h.iter().find(|e| &*e.q == q) {
    return Some(e.v.clone());
  }
  let best = (2..q.len())
    .rev()
    .filter(|n| q.is_char_boundary(*n))
    .find_map(|n| h.iter().find(|e| *e.q == q[..n] && whole(&e.v, &e.q)))?;
  let v = cut(&best.v, q);
  h.push_back(Held { q: q.into(), at: now, v: v.clone() });
  Some(v)
}

pub(crate) fn keep(q: &str, v: &Value, now: Instant) {
  let Ok(mut h) = HELD.lock() else { return };
  h.retain(|e| &*e.q != q);
  h.push_back(Held { q: q.into(), at: now, v: v.clone() });
  while h.len() > KEEP {
    h.pop_front();
  }
}

// the word as the route takes it, or None: what tab-complete asks and what is warmed
fn word(q: &str) -> Option<String> {
  picker_query(q).filter(|_| eligible(q))
}

// tab-complete's answer for a word: held, else asked for all three providers (and kept)
async fn tab_answer(http: &reqwest::Client, q: &str) -> Option<Value> {
  if let Some(v) = held(q, Instant::now()) {
    return Some(v);
  }
  let cell: Flight = OUT.lock().ok()?.get_or_insert_with(HashMap::new).entry(q.into()).or_default().clone();
  let v = cell
    .get_or_init(|| async {
      let v = ask(http, q, 1, [true, true, true, false]).await;
      if let Some(v) = &v {
        keep(q, v, Instant::now());
      }
      v
    })
    .await
    .clone();
  if let Ok(mut o) = OUT.lock() {
    o.get_or_insert_with(HashMap::new).remove(q);
  }
  v
}

// a warm ask's answer: the word as it was asked and the first page from each provider (None = no answer, or that
// provider failed)
#[derive(Debug)]
pub struct Warmed {
  pub q: Box<str>,
  pub stv: Option<Page>,
  pub ffz: Option<Page>,
  pub bttv: Option<Page>,
}

fn warmed(q: &str, v: &Option<Value>) -> Warmed {
  Warmed { q: q.into(), stv: page(v, true, parse_7tv), ffz: page(v, true, parse_ffz), bttv: page(v, true, parse_bttv) }
}

// the word under the caret, asked once typing rests on it: the answer is kept for the tab that wants it, and handed back so
// its first pictures can start. an answer always comes, so the app knows the ask is over
pub async fn warm(http: reqwest::Client, q: Box<str>, out: Out) {
  let v = match word(&q) {
    Some(w) => tab_answer(&http, &w).await,
    None => None,
  };
  out.send(NetEvent::Warmed(warmed(&q, &v)));
}

// the answer already in hand for a word (its own, or cut from a shorter whole one): no ask is needed
pub fn held_answer(q: &str) -> Option<Warmed> {
  let v = held(&word(q)?, Instant::now())?;
  Some(warmed(q, &Some(v)))
}

// the route's providers, in the order every list of them in the app keeps (the chips': the ext's)
const PROVIDERS: [&str; 4] = ["7tv", "bttv", "ffz", "hs"];

// the one answer for the providers marked in `ask` ([7tv, bttv, ffz, hs]): None = no answer (failed, or nothing to
// ask)
async fn ask(http: &reqwest::Client, q: &str, page: u32, ask: [bool; 4]) -> Option<Value> {
  let names: Vec<&str> = PROVIDERS.into_iter().zip(ask).filter(|x| x.1).map(|x| x.0).collect();
  if names.is_empty() || page == 0 || page > PAGES {
    return None;
  }
  let r = http.get(url(q, &names)).timeout(TIMEOUT).send().await;
  serde_json::from_slice(&super::http::capped(r, MAX_BODY).await.ok()?).ok()
}

// a provider's page out of the answer, for a provider that was asked
fn page(v: &Option<Value>, asked: bool, parse: fn(&Value) -> Page) -> Option<Page> {
  v.as_ref().filter(|_| asked).map(parse)
}

// tab-complete's leg: a word the cycle may search (`eligible`) that the route can take (`picker_query`)
pub async fn run(http: reqwest::Client, q: Box<str>, epoch: u32, page_no: u32, want: (bool, bool, bool), out: Out) {
  let q = word(&q);
  let v = match &q {
    // the first page of all three is the one tab warms
    Some(q) if page_no == 1 && want == (true, true, true) => tab_answer(&http, q).await,
    Some(q) => ask(&http, q, page_no, [want.0, want.2, want.1, false]).await,
    None => None,
  };
  out.send(NetEvent::Catalog {
    epoch,
    stv: page(&v, want.0, parse_7tv),
    ffz: page(&v, want.1, parse_ffz),
    bttv: page(&v, want.2, parse_bttv),
  });
}

// the picker's search: the same answer, heatsync's own uploads (`hs`) beside 7tv's, bttv's and ffz's. `q` is already
// `picker_query`-clean; checked again here because this is what leaves the machine
pub async fn search(http: reqwest::Client, q: Box<str>, epoch: u32, page_no: u32, want: [bool; 4], out: Out) {
  let valid = picker_query(&q).is_some_and(|c| *c == *q);
  let v = if valid { ask(&http, &q, page_no, want).await } else { None };
  let pages = [
    page(&v, want[0], parse_7tv),
    page(&v, want[1], parse_bttv),
    page(&v, want[2], parse_ffz),
    page(&v, want[3], parse_hs),
  ];
  out.send(NetEvent::PickerSearch { epoch, pages });
}

#[cfg(test)]
mod tests {
  use super::*;

  fn row(name: &str) -> Value {
    serde_json::json!({"name": name})
  }

  fn answer(names: &[&str], partial: bool) -> Value {
    let rows: Vec<Value> = names.iter().map(|n| row(n)).collect();
    serde_json::json!({"results": {"7tv": rows, "bttv": [], "ffz": []}, "merged": rows, "partial": partial})
  }

  #[test]
  fn only_a_whole_answer_can_stand_in_for_a_longer_word() {
    assert!(whole(&answer(&["bbqSauce", "xbbq"], false), "bbq"));
    assert!(!whole(&answer(&["bbqSauce", "ComfyBedge"], false), "bbq"), "a tag hit: the longer word may keep one");
    assert!(!whole(&answer(&["bbqSauce"], true), "bbq"), "partial: a leg was cut off");
    let many: Vec<String> = (0..WHOLE_BELOW).map(|i| format!("bbq{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(!whole(&answer(&many, false), "bbq"), "at the cap: more may exist");
    assert!(!whole(&serde_json::json!({"results": {"7tv": [row("bbq")]}}), "bbq"), "a provider missing");
  }

  #[test]
  fn a_longer_word_is_cut_from_the_shorter_whole_answer_with_no_ask() {
    let t = Instant::now();
    HELD.lock().unwrap().clear();
    assert!(held("zzb", t).is_none());
    keep("zzb", &answer(&["zzbSauce", "zzbbPls", "zzbGuy"], false), t);
    let v = held("zzbb", t).expect("cut from zzb");
    let names: Vec<&str> = lists(&v).flatten().filter_map(|r| r["name"].as_str()).collect();
    assert_eq!(names, ["zzbbPls"]);
    assert_eq!(v["merged"].as_array().map(Vec::len), Some(1));
    assert!(held("zzc", t).is_none(), "another word is never cut from it");
    // an answer that is not whole is never cut
    keep("zzp", &answer(&["zzpA", "Tagged"], false), t);
    assert!(held("zzpa", t).is_none());
    // and nothing outlives its minute
    assert!(held("zzb", t + FRESH).is_none());
  }

  #[test]
  fn one_request_names_the_word_and_the_providers_asked() {
    assert_eq!(url("a:b.c", &["7tv", "ffz"]), "https://heatsync.org/api/emote-search?q=a%3Ab.c&p=7tv,ffz");
    assert_eq!(url("kek", &["hs"]), "https://heatsync.org/api/emote-search?q=kek&p=hs");
  }

  // the answer is cut per provider, and only for one that was asked
  #[test]
  fn only_the_providers_asked_get_a_page() {
    crate::heatsync::content::set_shown([]);
    let v = Some(serde_json::json!({"results": {
      "7tv": [{"id": "01A", "name": "Seven", "cw_cats": []}],
      "ffz": [{"name": "Franker", "url": "https://cdn.frankerfacez.com/emote/1/1", "cw_cats": []}],
    }}));
    assert_eq!(page(&v, true, parse_7tv).map(|p| p.hits.len()), Some(1));
    assert!(page(&v, false, parse_ffz).is_none());
    assert!(page(&None, true, parse_ffz).is_none(), "no answer is no page, never an empty one");
  }
}
