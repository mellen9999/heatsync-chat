// the emote picker's remote leg (ext emotes.js mcRerenderSearch / mcTriggerProviderSearches): the word typed
// is also searched in the 7tv, bttv, ffz and heatsync catalogs, a page at a time, and the hits are ranked below
// your local matches. a hit is a picker tile and nothing else: it reaches chat only by being picked
// (`Registry`, then auto-add on send puts it in YOUR inventory). nothing here is visible to the render path
use std::collections::HashSet;

use super::catalog::{Hit, PAGES, Page};
use crate::store;

// 7tv, bttv, ffz, hs: the chip order (the ext's), and the index everywhere below
pub const NAMES: [&str; 4] = ["7tv", "bttv", "ffz", "hs"];
// the providers' places in `NAMES`
const FFZ: usize = 2;
const HS: usize = 3;
const FILE: &str = "picker-search";
// stored hits per provider, tiles shown, and all-duplicate pages chased per trigger
const ROW_CAP: usize = 600;
const SHOWN_CAP: usize = 800;
pub const CHASE: u8 = 6;

// the chips: which providers are searched, exact-name-only (this machine only: the ext's localStorage) and `here`
// (only what works in this room, no catalog search at all). `here` is the synced setting pickerRoomOnly: the app
// copies it in, so it is never read from or written to the file below
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
  pub on: [bool; 4],
  pub exact: bool,
  pub here: bool,
}

impl Default for Prefs {
  fn default() -> Self {
    Prefs { on: [true; 4], exact: false, here: false }
  }
}

impl Prefs {
  pub fn load() -> Prefs {
    store::read(FILE).map_or_else(Prefs::default, |s| Prefs::parse(&s))
  }

  fn parse(s: &str) -> Prefs {
    let mut p = Prefs::default();
    for line in s.lines() {
      match line.split_once('=') {
        Some(("chips", v)) => p.on = NAMES.map(|n| v.split(',').any(|w| w.trim() == n)),
        // the file from before bttv had a chip (`sources`): it never hid a bttv tile, so bttv stays on
        Some(("sources", v)) => p.on = NAMES.map(|n| n == "bttv" || v.split(',').any(|w| w.trim() == n)),
        Some(("exact", v)) => p.exact = v.trim() == "on",
        _ => {}
      }
    }
    p
  }

  pub fn save(&self) {
    let on: Vec<&str> = NAMES.iter().zip(self.on).filter(|(_, on)| *on).map(|(n, _)| *n).collect();
    let text = format!("chips={}\nexact={}\n", on.join(","), if self.exact { "on" } else { "off" });
    if let Err(e) = store::write(FILE, &text) {
      eprintln!("save picker search: {e}");
    }
  }

  // a catalog is asked at all: some provider is on, and `here` is not
  pub fn any(&self) -> bool {
    !self.here && self.on.contains(&true)
  }

  // chip `i` (the providers, then exact) flipped. `here` (chip 5) is a setting: the app flips that
  pub fn flip(&mut self, i: usize) {
    match i {
      0..=3 => self.on[i] = !self.on[i],
      4 => self.exact = !self.exact,
      _ => {}
    }
  }

  pub fn is_on(&self, i: usize) -> bool {
    match i {
      0..=3 => self.on[i],
      4 => self.exact,
      _ => self.here,
    }
  }

  // whether a picture may show in a search: the chip of the provider whose files it is (7tv, bttv, ffz, heatsync's
  // own `hs`) is on, or it has none (twitch, kick: no chip here). the room's, yours and the catalogs' tiles alike
  pub fn shows(&self, url: &str) -> bool {
    // `here` takes the provider chips away: what they would hide has no switch left
    if self.here {
      return true;
    }
    let Some(host) = crate::images::url::host(url) else { return true };
    let of = |d: &str| host.strip_suffix(d).is_some_and(|r| r.is_empty() || r.ends_with('.'));
    let chip = if of("7tv.app") || of("7tv.io") {
      0
    } else if of("betterttv.net") {
      1
    } else if of("frankerfacez.com") {
      FFZ
    } else if of("heatsync.org") {
      HS
    } else {
      return true;
    };
    self.on[chip]
  }
}

#[derive(Debug, PartialEq)]
pub struct Ask {
  pub page: u32,
  pub which: [bool; 4],
}

#[derive(Debug, Default, PartialEq)]
pub struct Step {
  pub added: usize,
  pub chase: bool,
  // every provider asked gave nothing at all
  pub failed: bool,
}

pub struct Search {
  // the word the rows below answer (empty = none asked)
  pub q: Box<str>,
  // the ask whose answer is wanted
  epoch: u32,
  page: u32,
  // pages asked at most (`catalog::PAGES`; a test raises it to walk the paging)
  pub pages: u32,
  pending: bool,
  ex: [bool; 4],
  rows: [Vec<Hit>; 4],
  chased: u8,
}

impl Default for Search {
  fn default() -> Self {
    Search {
      q: Box::default(),
      epoch: 0,
      page: 0,
      pages: PAGES,
      pending: false,
      ex: [false; 4],
      rows: Default::default(),
      chased: 0,
    }
  }
}

impl Search {
  // a new word (or None): everything from the last one is gone
  pub fn reset(&mut self, q: Option<&str>) {
    *self = Search { q: q.unwrap_or("").into(), ..Default::default() };
  }

  pub fn pending(&self) -> bool {
    self.pending
  }

  pub fn asked(&self) -> bool {
    self.page > 0
  }

  // nothing left to page through for the providers that are on
  pub fn done(&self, prefs: &Prefs) -> bool {
    prefs.here || self.page >= self.pages || (0..4).all(|i| !prefs.on[i] || self.ex[i] || self.rows[i].len() >= ROW_CAP)
  }

  // the next page from each provider that is on and has one. None while one is out or nothing is left.
  // `fresh` = a trigger (resets the chase budget), not a chase. hs has one page only
  pub fn ask(&mut self, epoch: u32, prefs: &Prefs, fresh: bool) -> Option<Ask> {
    if self.q.is_empty() || self.pending || self.done(prefs) {
      return None;
    }
    if fresh {
      self.chased = 0;
    }
    let which = [0, 1, 2, 3].map(|i| prefs.on[i] && !self.ex[i] && (i < HS || self.page == 0));
    if !which.contains(&true) {
      return None;
    }
    self.epoch = epoch;
    self.pending = true;
    self.page += 1;
    Some(Ask { page: self.page, which })
  }

  // an answer (None = that provider failed or was not asked: it is finished for this word). a stale one
  // is dropped
  pub fn absorb(&mut self, epoch: u32, pages: [Option<Page>; 4]) -> Option<Step> {
    if !self.pending || epoch != self.epoch {
      return None;
    }
    self.pending = false;
    let failed = pages.iter().all(Option::is_none);
    let mut added = 0;
    for (i, page) in pages.into_iter().enumerate() {
      let Some(page) = page else {
        self.ex[i] = true;
        continue;
      };
      self.ex[i] = !page.more || self.page >= self.pages;
      let have: HashSet<Box<str>> = self.rows[i].iter().map(|h| h.url.clone()).collect();
      let fresh: Vec<Hit> = page.hits.into_iter().filter(|h| !have.contains(&h.url)).collect();
      let room = ROW_CAP.saturating_sub(self.rows[i].len());
      added += fresh.len().min(room);
      self.rows[i].extend(fresh.into_iter().take(room));
    }
    let chase = added == 0 && !failed && self.chased < CHASE;
    if chase {
      self.chased += 1;
    }
    Some(Step { added, chase, failed: failed && self.rows.iter().all(Vec::is_empty) })
  }

  // the tiles, best first. match quality (exact, prefix, substring, the provider's fuzzy), then the
  // providers in priority order and each one's own popularity order. one tile per name, except the name
  // typed in full: every different picture of it shows. what you have under that name (`names`) or that
  // very picture (`urls`) is not offered again. `exact` keeps only the exact-name tiles
  pub fn ranked(&self, prefs: &Prefs, names: &HashSet<&str>, urls: &HashSet<&str>) -> Vec<Hit> {
    let q = &*self.q;
    if prefs.here {
      return Vec::new();
    }
    let quality = |n: &str| {
      let n = n.to_ascii_lowercase();
      if n == q {
        0
      } else if n.starts_with(q) {
        1
      } else if n.contains(q) {
        2
      } else {
        3
      }
    };
    // ffz, 7tv, bttv, then hs: the emote law's order for two of one name (the ext's emoteProviderPriority default)
    let order = [FFZ, 0, 1, HS];
    let mut seen: HashSet<&str> = names.iter().copied().collect();
    let mut seen_pics: HashSet<&str> = HashSet::new();
    let mut out: Vec<(u8, usize, &Hit)> = Vec::new();
    for i in order {
      if !prefs.on[i] {
        continue;
      }
      for h in &self.rows[i] {
        if urls.contains(&*h.url) {
          continue;
        }
        let mq = quality(&h.name);
        let exact_name = mq == 0;
        let variant = seen.contains(&*h.name) && exact_name && !seen_pics.contains(&*h.url);
        if (seen.contains(&*h.name) && !variant) || (prefs.exact && !exact_name) {
          continue;
        }
        seen.insert(&h.name);
        if exact_name {
          seen_pics.insert(&h.url);
        }
        out.push((mq, out.len(), h));
      }
    }
    out.sort_by_key(|(mq, n, _)| (*mq, *n));
    out.into_iter().take(SHOWN_CAP).map(|(_, _, h)| h.clone()).collect()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::catalog::Source;

  fn hit(name: &str, id: &str, source: Source) -> Hit {
    Hit { name: name.into(), url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(), source, zero_width: false }
  }

  fn page(hits: Vec<Hit>, more: bool) -> Page {
    Page { hits, more }
  }

  fn search(q: &str) -> Search {
    let mut s = Search::default();
    s.reset(Some(q));
    s
  }

  fn names(h: &[Hit]) -> Vec<&str> {
    h.iter().map(|h| &*h.name).collect()
  }

  fn none() -> HashSet<&'static str> {
    HashSet::new()
  }

  #[test]
  fn prefs_round_trip_and_survive_junk() {
    assert_eq!(Prefs::default(), Prefs { on: [true; 4], exact: false, here: false });
    let p = Prefs { on: [true, false, false, true], exact: true, here: false };
    assert_eq!(Prefs::parse("chips=7tv,hs\nexact=on\n"), p);
    assert_eq!(Prefs::parse("chips=\nexact=off").on, [false; 4]);
    assert_eq!(
      Prefs::parse("junk\n\u{0}\nchips=bttv,7tv"),
      Prefs { on: [true, true, false, false], exact: false, here: false }
    );
    assert_eq!(Prefs::parse(""), Prefs::default());
    // a file from before bttv had a chip never hid a bttv tile: it stays on, whatever else the file turned off
    assert_eq!(Prefs::parse("sources=7tv,ffz,hs").on, [true; 4]);
    assert_eq!(Prefs::parse("sources=7tv,hs\nexact=on").on, [true, true, false, true]);
    let mut saved = Prefs::default();
    saved.flip(1);
    assert!(saved.is_on(0) && !saved.is_on(1), "a bttv chip turned off is kept as off");
    let mut f = Prefs::default();
    f.flip(2);
    f.flip(4);
    assert_eq!((f.on, f.exact, f.is_on(2), f.is_on(4)), ([true, true, false, true], true, false, true));
  }

  // `here`: nothing is asked, nothing is ranked, no provider chip hides anything, and the file never holds it
  #[test]
  fn here_asks_nobody_and_shows_no_catalog_tile() {
    let here = Prefs { here: true, ..Prefs::default() };
    assert!(Prefs::default().any() && !here.any());
    let mut s = search("sad");
    assert!(s.ask(1, &here, true).is_none(), "no ask under here");
    s.ask(1, &Prefs::default(), true).unwrap();
    s.absorb(1, [Some(page(vec![hit("Sad", "a", Source::SevenTv)], true)), None, None, None]).unwrap();
    assert_eq!(names(&s.ranked(&Prefs::default(), &none(), &none())), ["Sad"]);
    assert!(s.ranked(&here, &none(), &none()).is_empty(), "an answer already in is not drawn");
    let off = Prefs { on: [false; 4], here: true, ..Prefs::default() };
    assert!(off.shows("https://cdn.7tv.app/emote/a/1x.webp"), "the provider chips filter nothing under here");
    assert!(!Prefs { on: [false; 4], ..Prefs::default() }.shows("https://cdn.7tv.app/emote/a/1x.webp"));
    assert!(here.is_on(5) && !Prefs::default().is_on(5));
    let mut f = Prefs::default();
    f.flip(5);
    assert_eq!(f, Prefs::default(), "the chip is the app's: the setting");
    assert!(!format!("{:?}", Prefs::parse("here=on\nchips=7tv")).contains("here: true"));
  }

  #[test]
  fn ranking_is_quality_then_provider_order_and_one_tile_per_name() {
    let mut s = search("sad");
    s.ask(1, &Prefs::default(), true).unwrap();
    let stv = page(
      vec![hit("NotSad", "a", Source::SevenTv), hit("SadA", "b", Source::SevenTv), hit("sad", "c", Source::SevenTv)],
      true,
    );
    let ffz =
      page(vec![hit("SadB", "d", Source::Ffz), hit("SadA", "e", Source::Ffz), hit("Sad", "f", Source::Ffz)], true);
    let hs = page(vec![hit("hsSad", "g", Source::Heatsync), hit("zzz", "h", Source::Heatsync)], false);
    s.absorb(1, [Some(stv), None, Some(ffz), Some(hs)]).unwrap();
    let r = s.ranked(&Prefs::default(), &none(), &none());
    // exact first (every different upload of it), then prefix, then substring, then fuzzy; ffz ahead of 7tv
    assert_eq!(names(&r), ["Sad", "sad", "SadB", "SadA", "NotSad", "hsSad", "zzz"]);
    assert_eq!(&*r[2].url, "https://cdn.7tv.app/emote/d/1x.webp");
    // exact: only the name typed in full
    let ex = Prefs { exact: true, ..Prefs::default() };
    assert_eq!(names(&s.ranked(&ex, &none(), &none())), ["Sad", "sad"]);
    // a provider off takes its rows away without a new search
    let no_stv = Prefs { on: [false, true, true, true], exact: false, here: false };
    assert!(!s.ranked(&no_stv, &none(), &none()).iter().any(|h| h.source == Source::SevenTv));
  }

  #[test]
  fn what_you_have_is_not_offered_again_but_another_picture_of_it_is() {
    let mut s = search("idk");
    s.ask(1, &Prefs::default(), true).unwrap();
    let stv = page(
      vec![
        hit("IDK", "mine", Source::SevenTv),
        hit("IDK", "other", Source::SevenTv),
        hit("IDKfa", "x", Source::SevenTv),
      ],
      false,
    );
    s.absorb(1, [Some(stv), None, None, None]).unwrap();
    let names_have: HashSet<&str> = ["IDK"].into();
    let urls_have: HashSet<&str> = ["https://cdn.7tv.app/emote/mine/1x.webp"].into();
    let r = s.ranked(&Prefs::default(), &names_have, &urls_have);
    assert_eq!(names(&r), ["IDK", "IDKfa"]);
    assert!(r[0].url.contains("/other/"), "the same name, a different picture");
    // not typed in full: one tile per name, and a local name hides the remote one
    let mut s = search("id");
    s.ask(1, &Prefs::default(), true).unwrap();
    let both = page(vec![hit("IDK", "o", Source::SevenTv), hit("IDK", "p", Source::SevenTv)], false);
    s.absorb(1, [Some(both), None, None, None]);
    assert!(s.ranked(&Prefs::default(), &names_have, &none()).is_empty());
    assert_eq!(s.ranked(&Prefs::default(), &none(), &none()).len(), 1);
  }

  #[test]
  fn paging_asks_each_provider_once_hs_only_the_first_page() {
    let mut s = search("kek");
    s.pages = 99;
    let p = Prefs::default();
    assert_eq!(s.ask(1, &p, true), Some(Ask { page: 1, which: [true; 4] }));
    assert!(s.ask(2, &p, true).is_none(), "one in flight");
    assert!(s.absorb(9, [None, None, None, None]).is_none(), "an answer to some other ask is dropped");
    let first = [
      Some(page(vec![hit("kek1", "1", Source::SevenTv)], true)),
      Some(page(vec![], false)),
      Some(page(vec![], false)),
      Some(page(vec![], false)),
    ];
    s.absorb(1, first).unwrap();
    assert_eq!(s.ask(2, &p, true), Some(Ask { page: 2, which: [true, false, false, false] }));
    // a failed provider is finished for this word; a short page ends the last one
    s.absorb(2, [Some(page(vec![hit("kek2", "2", Source::SevenTv)], false)), None, None, None]).unwrap();
    assert!(s.done(&p) && s.ask(3, &p, true).is_none());
    // providers that are off are never asked
    let mut s = search("kek");
    let only_ffz = Prefs { on: [false, false, true, false], exact: false, here: false };
    assert_eq!(s.ask(1, &only_ffz, true), Some(Ask { page: 1, which: [false, false, true, false] }));
    assert!(search("kek").ask(1, &Prefs { on: [false; 4], exact: false, here: false }, true).is_none());
    assert!(Search::default().ask(1, &p, true).is_none(), "no word, no ask");
  }

  #[test]
  fn duplicate_pages_chase_to_a_budget_and_rows_are_bounded() {
    let mut s = search("kek");
    s.pages = 99;
    let p = Prefs { on: [true, false, false, false], exact: false, here: false };
    let one = || page(vec![hit("kek", "1", Source::SevenTv)], true);
    s.ask(1, &p, true).unwrap();
    let st = s.absorb(1, [Some(one()), None, None, None]).unwrap();
    assert_eq!(st, Step { added: 1, chase: false, failed: false });
    let mut chased = 0;
    for e in 2..30 {
      if s.ask(e, &p, chased == 0).is_none() {
        break;
      }
      let st = s.absorb(e, [Some(one()), None, None, None]).unwrap();
      if !st.chase {
        break;
      }
      chased += 1;
    }
    assert_eq!(chased, CHASE);
    // a flood is cut at the row cap
    let mut s = search("a1");
    s.pages = 99;
    s.ask(1, &p, true).unwrap();
    let many: Vec<Hit> =
      (0..ROW_CAP + 50).map(|i| hit(&format!("a1x{i}"), &format!("i{i}"), Source::SevenTv)).collect();
    s.absorb(1, [Some(page(many, true)), None, None, None]).unwrap();
    assert_eq!(s.rows[0].len(), ROW_CAP);
    assert!(s.done(&p));
  }

  // the route answers one page and the net leg answers nothing for another: a provider that says `more` is still
  // never asked for page 2 (it used to be, and the answer was "failed", which ended the provider with no message)
  #[test]
  fn the_route_has_one_page_so_no_second_is_asked() {
    let mut s = search("kek");
    let p = Prefs::default();
    assert_eq!(s.ask(1, &p, true), Some(Ask { page: 1, which: [true; 4] }));
    let more = |n: &str| Some(page(vec![hit(n, n, Source::SevenTv)], true));
    let st = s.absorb(1, [more("kek1"), more("kek2"), more("kek3"), None]).unwrap();
    assert_eq!(st, Step { added: 3, chase: false, failed: false });
    assert!(s.done(&p) && s.ask(2, &p, true).is_none(), "done after the one page");
    assert!(!s.pending());
  }

  #[test]
  fn all_providers_failing_is_said() {
    let mut s = search("kek");
    s.ask(1, &Prefs::default(), true).unwrap();
    assert!(s.absorb(1, [None, None, None, None]).unwrap().failed);
  }
}
