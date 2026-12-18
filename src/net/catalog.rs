// the catalog searches (tab-complete, the picker) ask heatsync's emote search (`GET /api/emote-search`, ext
// mcSearch*Api): public, anonymous, nothing of yours sent but the word typed. one request for every provider asked,
// one page each (the route ranks them and has no paging), and every result says what it is flagged as. answers
// are bounded and checked in `model::catalog`, which drops what the viewer's switches hide
use std::time::Duration;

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
  let q = picker_query(&q).filter(|_| eligible(&q));
  let v = match &q {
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
