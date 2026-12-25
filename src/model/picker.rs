// emote picker state + grid geometry, no drawing. sections in order: your favorites, recent, your heatsync
// emotes, this channel, globals, then the catalogs' hits for the word typed (`Sec::Remote`, fed by
// `picker_search`). the filter is a case-insensitive substring over names already loaded locally. remote
// tiles live and die with this struct: nothing here can reach the render path
// a second tab holds gifs (model::gifs): the same grid, one section, filled by heatsync's search
// instead of filtered, and picking inserts a link rather than an emote
use crate::i18n::t;
use std::cell::{Ref, RefCell};
use std::ops::Range;

use std::collections::HashSet;

use super::catalog::{Hit, picker_query};
use super::gifs::Gif;
mod memory;
mod verdict;
pub use memory::Kept;
pub use verdict::Verdict;

use super::picker_search::{Prefs, Search};
use crate::emotes::block::picture_of;
use crate::store;

pub const RECENT_CAP: usize = 40;
const RECENT_FILE: &str = "recent";
const MAX_QUERY: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sec {
  // the emotes you pinned, in the order you pinned them: the account's list (emotes/favorites.rs)
  Favorite,
  Recent,
  Mine,
  Channel,
  Global,
  // a gif search's results (a gif you sent lately sits under `Recent`)
  Gif,
  // the 7tv / ffz / heatsync catalogs' hits for the word typed: not yours, a thumbnail until picked
  Remote,
  // the emoji tab: one section, the ext's whole table
  Emoji,
  // a word typed in the emotes tab: your local emotes that match, as one list in the emote law's order
  Found,
}

impl Sec {
  // a second tile of a picture that has its own place further down: a favorite, a recent
  fn again(self) -> bool {
    matches!(self, Sec::Favorite | Sec::Recent)
  }

  pub fn label(self) -> &'static str {
    match self {
      Sec::Favorite => t("chat2.picker.sec_favorite"),
      Sec::Recent => t("chat2.picker.sec_recent"),
      Sec::Mine => t("chat2.picker.sec_mine"),
      Sec::Channel => t("chat2.picker.sec_channel"),
      Sec::Global => t("chat2.picker.sec_global"),
      Sec::Gif => t("chat2.picker.sec_gifs"),
      Sec::Remote => t("chat2.picker.sec_catalog"),
      Sec::Emoji => t("chat2.picker.sec_emoji"),
      Sec::Found => t("chat2.picker.tab_emotes"),
    }
  }
}

// the ext's picker tabs, in its order
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
  Emotes,
  Gifs,
  Emoji,
}

impl Tab {
  pub const ALL: [Tab; 3] = [Tab::Emotes, Tab::Gifs, Tab::Emoji];

  pub fn label(self) -> &'static str {
    match self {
      Tab::Emotes => t("chat2.picker.tab_emotes"),
      Tab::Gifs => t("chat2.picker.tab_gifs"),
      Tab::Emoji => t("chat2.picker.tab_emoji"),
    }
  }

  fn at(self) -> usize {
    Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
  }

  // the tab to the right, and to the left, wrapping
  pub fn next(self) -> Tab {
    Self::ALL[(self.at() + 1) % Self::ALL.len()]
  }

  pub fn prev(self) -> Tab {
    Self::ALL[(self.at() + Self::ALL.len() - 1) % Self::ALL.len()]
  }
}

// the picked tile (by section, name and address) and the scroll
type Place = (Option<(Sec, Box<str>, Box<str>)>, i32);

pub struct Item {
  pub sec: Sec,
  pub name: Box<str>,
  pub url: Box<str>,
  pub w: u16,
  pub h: u16,
  pub verdict: Verdict,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
  // typing filters; arrows still move
  Search,
  // hjkl move, `/` or `i` goes back to search
  Grid,
}

// the emotes you put in the box lately, newest first, persisted. each is the name and its picture
// (`name<tab>url` per line): a recent is the emote you used, not whichever emote has its name where you
// are (the emote law: recents remember the picture). a line with no picture is from before pictures were
// kept: it means the name, by the old order, until it is used again
#[derive(Default)]
pub struct Recents(Vec<(Box<str>, Box<str>)>);

impl Recents {
  pub fn load() -> Self {
    let text = store::read(RECENT_FILE).unwrap_or_default();
    let row = |l: &str| {
      let (name, url) = l.split_once('\t').unwrap_or((l, ""));
      let ok = crate::heatsync::valid_name(name) && (url.is_empty() || crate::images::url::allowed(url));
      ok.then(|| (name.into(), url.into()))
    };
    Self(text.lines().filter_map(row).take(RECENT_CAP).collect())
  }

  // is the stored recent `(n, u)` the emote `name` at `url`: the same picture at any size, and a line
  // that kept no picture is whatever has the name
  fn is(n: &str, u: &str, name: &str, url: &str) -> bool {
    n == name && (u.is_empty() || url.is_empty() || picture_of(u) == picture_of(url))
  }

  // move this emote to the front (deduped by picture, capped). false = not a legal emote name
  fn bump(&mut self, name: &str, url: &str) -> bool {
    if !crate::heatsync::valid_name(name) {
      return false;
    }
    self.0.retain(|(n, u)| !Self::is(n, u, name, url));
    self.0.insert(0, (name.into(), url.into()));
    self.0.truncate(RECENT_CAP);
    true
  }

  // `url` is the picture used ("" when nothing can say which: then it is the name's, as before)
  pub fn record(&mut self, name: &str, url: &str) {
    if !self.bump(name, url) {
      return;
    }
    let s: String =
      self.0.iter().map(|(n, u)| if u.is_empty() { format!("{n}\n") } else { format!("{n}\t{u}\n") }).collect();
    if let Err(e) = store::write(RECENT_FILE, &s) {
      eprintln!("save recent: {e}");
    }
  }

  pub fn names(&self) -> impl Iterator<Item = &str> {
    self.0.iter().map(|(n, _)| &**n)
  }
}

fn ci_cmp(a: &str, b: &str) -> std::cmp::Ordering {
  a.bytes().map(|c| c.to_ascii_lowercase()).cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

pub fn contains_ci(hay: &str, needle: &str) -> bool {
  let (h, n) = (hay.as_bytes(), needle.as_bytes());
  n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

// pixel sizes the grid lays out with. a cell is as wide as its emote at row height (aspect-true),
// clamped to [min_w, max_w] like the ext's `.hs-mc-picker-emote`, plus `gap`. all px, already scaled
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Metrics {
  // grid width available to rows
  pub w: i32,
  // section header height
  pub head: i32,
  // emote image height (the row's content height)
  pub ih: i32,
  pub min_w: i32,
  pub max_w: i32,
  pub gap: i32,
}

impl Metrics {
  pub fn row_h(&self) -> i32 {
    self.ih + self.gap
  }

  // cell width for an emote of stored size w x h. unknown dims = square. never wider than a row
  pub fn cell_w(&self, w: u16, h: u16) -> i32 {
    let img = if w == 0 || h == 0 { self.ih } else { (w as i32 * self.ih + h as i32 / 2) / h as i32 };
    (img.clamp(self.min_w, self.max_w.max(self.min_w)) + self.gap).min(self.w.max(1))
  }
}

// one section's place in the scrolled column: a header line, then wrapped rows of cells
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
  pub sec: Sec,
  pub range: Range<usize>,
  pub top: i32,
  pub rows: usize,
  // shown index where each row begins
  pub starts: Vec<usize>,
}

impl Band {
  pub fn cells_top(&self, head: i32) -> i32 {
    self.top + head
  }

  pub fn bottom(&self, m: &Metrics) -> i32 {
    self.cells_top(m.head) + self.rows as i32 * m.row_h()
  }

  pub fn row_of(&self, i: usize) -> usize {
    self.starts.partition_point(|&s| s <= i).saturating_sub(1)
  }

  // shown indices of row `r`
  pub fn row(&self, r: usize) -> Range<usize> {
    let end = self.starts.get(r + 1).copied().unwrap_or(self.range.end);
    self.starts[r]..end
  }
}

// every shown cell's x and width, plus the bands, for one set of metrics
pub struct Layout {
  key: (u64, Metrics),
  pub bands: Vec<Band>,
  // (x, w) per shown index
  pub cells: Vec<(i32, i32)>,
  pub height: i32,
}

impl Layout {
  // x center of cell `i`
  fn mid(&self, i: usize) -> i32 {
    let (x, w) = self.cells[i];
    x + w / 2
  }

  // the cell in `row` whose span holds x, else the nearest by center
  fn nearest(&self, row: Range<usize>, x: i32) -> usize {
    row
      .clone()
      .find(|&i| x >= self.cells[i].0 && x < self.cells[i].0 + self.cells[i].1)
      .unwrap_or_else(|| row.min_by_key(|&i| (self.mid(i) - x).abs()).unwrap_or(0))
  }
}

pub struct Picker {
  items: Vec<Item>,
  // the first `n_local` items are local; the rest are `remote` tiles, one each, in the same order
  n_local: usize,
  remote: Vec<Hit>,
  // the emote law's list for the word typed: (index into `items`, where it sits and who sees it), best
  // first. empty with no word, and then the sections show
  rank: Vec<(u32, &'static str)>,
  // the word `rank` answers: the list is asked for once per word, not once per key
  ranked_for: Option<Box<str>>,
  // the catalog leg: the word asked, the pages so far, and the chips
  pub search: Search,
  pub prefs: Prefs,
  // the gifs tab: the records, and a cell for each (same index) the grid lays out
  gifs: Vec<Gif>,
  gif_items: Vec<Item>,
  pub tab: Tab,
  // each tab's filter text, selection and scroll while it is not the one showing (the showing tab's slot is empty)
  away: [(String, usize, i32); 3],
  // the emoji tab's cells: name = shortcode, url = the glyph. built the first time the tab opens
  emoji_items: Vec<Item>,
  // a line for the footer or the empty grid ("searching…", why it failed)
  pub note: String,
  // the picked gif has rested long enough to play
  pub hot: bool,
  // the chip the pointer rests on: the footer says what it does
  pub over_chip: Option<usize>,
  // bumps on changes that repaint without moving `shown`
  rev: u32,
  // indices into `items` that pass the filter, still in section order
  shown: Vec<u32>,
  // bumps whenever `shown` changes, to invalidate the cached layout
  epoch: u64,
  layout: RefCell<Option<Layout>>,
  // what the ui last painted, so animation can repaint cells alone
  pub view: crate::ui::picker::View,
  pub query: String,
  pub focus: Focus,
  // the upload-your-own-emote form, while it is open: it has the top row
  pub up: Option<super::emote_up::EmoteUp>,
  // position within `shown`
  pub sel: usize,
  pub scroll: i32,
  // the box's text is picked (a reopened picker): the next thing typed replaces it
  pub sel_all: bool,
  // the place to go back to once the list it was in is here (a reopened picker)
  resume: Option<Place>,
}

impl Picker {
  // `groups` are (section, items) already gathered from local sets. recents resolve against them
  pub fn new(mut mine: Vec<Item>, mut channel: Vec<Item>, mut global: Vec<Item>, recents: &Recents) -> Self {
    for v in [&mut mine, &mut channel, &mut global] {
      v.sort_by(|a, b| ci_cmp(&a.name, &b.name));
    }
    let mut items = Vec::with_capacity(RECENT_CAP + mine.len() + channel.len() + global.len());
    for (name, url) in &recents.0 {
      // the picture used, wherever it is held here; one this room cannot reach is absent, never another
      // emote of its name. a recent that kept no picture: your inventory's, then the channel's, then a global
      let src =
        [&mine, &channel, &global].into_iter().find_map(|v| v.iter().find(|i| Recents::is(name, url, &i.name, &i.url)));
      if let Some(i) = src.filter(|i| !items.iter().any(|x: &Item| x.name == i.name && x.url == i.url)) {
        items.push(Item {
          sec: Sec::Recent,
          name: i.name.clone(),
          url: i.url.clone(),
          w: i.w,
          h: i.h,
          verdict: Verdict::Unjudged,
        });
      }
    }
    items.extend(mine);
    items.extend(channel);
    items.extend(global);
    let n_local = items.len();
    let mut p = Self {
      items,
      n_local,
      remote: Vec::new(),
      rank: Vec::new(),
      ranked_for: None,
      search: Search::default(),
      prefs: Prefs::default(),
      gifs: Vec::new(),
      gif_items: Vec::new(),
      tab: Tab::Emotes,
      away: Default::default(),
      emoji_items: Vec::new(),
      note: String::new(),
      hot: false,
      over_chip: None,
      rev: 0,
      shown: Vec::new(),
      epoch: 0,
      layout: RefCell::new(None),
      view: Default::default(),
      query: String::new(),
      focus: Focus::Search,
      up: None,
      sel: 0,
      scroll: 0,
      sel_all: false,
      resume: None,
    };
    p.refilter();
    p
  }

  // the emote law's list for the word in the box, as (name, picture, where it sits and who sees it); empty
  // when there is no word. the grid is refiltered only when the list changed, so a step keeps its place
  pub fn set_rank(&mut self, word: &str, order: &[(Box<str>, Box<str>, &'static str)]) {
    self.ranked_for = Some(word.into());
    let local = &self.items[..self.n_local];
    let mut rank: Vec<(u32, &'static str)> = Vec::with_capacity(order.len());
    for (name, url, what) in order {
      // the tile in its own section; a favorite nothing here holds has only its favorites tile
      let is = |i: &Item| i.name == *name && i.url == *url;
      let at = local.iter().position(|i| !i.sec.again() && is(i));
      let at = at.or_else(|| local.iter().position(|i| i.sec == Sec::Favorite && is(i)));
      if let Some(at) = at.map(|n| n as u32).filter(|n| !rank.iter().any(|r| r.0 == *n)) {
        rank.push((at, *what));
      }
    }
    if rank != self.rank {
      self.rank = rank;
      self.refilter();
    }
  }

  // the word in the emotes tab's box when the law has not been asked about it yet
  pub fn unranked_word(&self) -> Option<&str> {
    let q = self.query.trim();
    (self.tab == Tab::Emotes && self.ranked_for.as_deref() != Some(q)).then_some(q)
  }

  // where the picked tile sits and who sees it, when the list is the law's
  pub fn selected_what(&self) -> Option<&'static str> {
    let at = *self.shown.get(self.sel)?;
    (self.tab == Tab::Emotes).then(|| self.rank.iter().find(|r| r.0 == at).map(|r| r.1)).flatten()
  }

  // your favorites lead the grid, in pin order (the list as it is now: at open, and again when a pin lands
  // from here or from another of your clients). one this tab holds is that tile; one it does not is drawn
  // from its record and picked like a search answer. a platform's own emote is shown only where it is
  // held: anywhere else it could only go out as text. the pick stays on the tile it was on
  pub fn set_favs(&mut self, favs: &[crate::emotes::favorites::Fav]) {
    let old = self.items[..self.n_local].iter().take_while(|i| i.sec == Sec::Favorite).count();
    let local = &self.items[old..self.n_local];
    let tile = |f: &crate::emotes::favorites::Fav| {
      let held = local.iter().find(|i| i.sec != Sec::Recent && i.name == f.name && f.same(&i.url));
      let (url, w, h) = match held {
        Some(i) => (i.url.clone(), i.w, i.h),
        None if !f.native => (f.url.clone(), 0, 0),
        None => return None,
      };
      Some(Item { sec: Sec::Favorite, name: f.name.clone(), url, w, h, verdict: Verdict::Unjudged })
    };
    let tiles: Vec<Item> = favs.iter().filter(|f| f.shown).filter_map(tile).collect();
    let same =
      |a: &[Item], b: &[Item]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.name == b.name && a.url == b.url);
    if same(&tiles, &self.items[..old]) {
      return;
    }
    // an open grid keeps its place; one that is only now opening starts at its first tile, a favorite
    let open = self.sel > 0 || self.scroll > 0 || old > 0;
    let pick = self.selected().filter(|_| open && self.tab == Tab::Emotes);
    let pick = pick.map(|i| (i.sec, i.name.clone(), i.url.clone()));
    let scroll = self.scroll;
    self.n_local = self.n_local - old + tiles.len();
    self.items.splice(..old, tiles);
    // the tiles moved: the old list no longer points at them. the app asks again for the word
    self.rank.clear();
    self.ranked_for = None;
    if self.tab != Tab::Emotes {
      self.rev += 1;
      return;
    }
    self.refilter();
    let at = |p: &(Sec, Box<str>, Box<str>)| {
      (0..self.shown.len()).find(|&n| self.item(n).is_some_and(|i| i.sec == p.0 && i.name == p.1 && i.url == p.2))
    };
    if let Some(at) = pick.as_ref().and_then(at) {
      self.sel = at;
      self.scroll = scroll;
    }
  }

  // an emote you just uploaded: in your section, in name order (a name already there is replaced), picked
  pub fn add_mine(&mut self, it: Item) {
    let local = &self.items[..self.n_local];
    let start = local.iter().position(|x| !x.sec.again()).unwrap_or(local.len());
    let end = start + local[start..].iter().take_while(|x| x.sec == Sec::Mine).count();
    // the tiles move: the old list no longer points at them. the app asks again for the new word
    self.rank.clear();
    self.ranked_for = None;
    if let Some(i) = (start..end).find(|&i| self.items[i].name == it.name) {
      self.query = it.name.to_string();
      self.items[i] = it;
    } else {
      let at = (start..end).find(|&i| ci_cmp(&self.items[i].name, &it.name).is_gt()).unwrap_or(end);
      self.query = it.name.to_string();
      self.items.insert(at, it);
      self.n_local += 1;
    }
    self.refilter();
  }

  fn list(&self) -> &[Item] {
    match self.tab {
      Tab::Emotes => &self.items,
      Tab::Gifs => &self.gif_items,
      Tab::Emoji => &self.emoji_items,
    }
  }

  fn refilter(&mut self) {
    self.epoch += 1;
    self.shown.clear();
    match self.tab {
      Tab::Emotes => {
        let (q, exact) = (&self.query, self.prefs.exact && !self.query.is_empty());
        let hit = |n: &str| if exact { n.eq_ignore_ascii_case(q) } else { contains_ci(n, q) };
        // remote tiles answer one word: typing on hides them at once, until the next answer
        let remote = picker_query(q).is_some_and(|w| *w == *self.search.q);
        // a word typed: the law's list leads, so the first tile is the emote typing the word sends. a
        // favorite or a recent is one of those tiles already; a local match the law left out keeps its
        // place after them
        // a chip that is off hides its provider's tiles, local or remote (nothing typed is browse: no chips)
        let chips = !q.is_empty();
        let seen = |i: &Item| i.verdict != Verdict::Hidden && (!chips || self.prefs.shows(&i.url));
        let ranked: Vec<u32> = self
          .rank
          .iter()
          .map(|r| r.0)
          .filter(|&n| hit(&self.items[n as usize].name) && seen(&self.items[n as usize]))
          .collect();
        let keep = |(n, i): &(usize, &Item)| {
          if !seen(i) {
            false
          } else if n >= &self.n_local {
            remote
          } else {
            hit(&i.name) && (ranked.is_empty() || (!i.sec.again() && !ranked.contains(&(*n as u32))))
          }
        };
        let rest: Vec<u32> = self.items.iter().enumerate().filter(keep).map(|(n, _)| n as u32).collect();
        self.shown.extend(ranked);
        self.shown.extend(rest);
      }
      // gifs are not filtered here: the text is the search, and what comes back replaces the list
      Tab::Gifs => self.shown.extend(0..self.gif_items.len() as u32),
      // the ext's picker: every emoji, alphabetical; a word ranks them by fuzzy score, best first
      Tab::Emoji => {
        let q = self.query.trim().to_ascii_lowercase();
        if q.is_empty() {
          self.shown.extend(0..self.emoji_items.len() as u32);
        } else {
          let mut hits: Vec<(u32, f32)> = (0..self.emoji_items.len() as u32)
            .map(|n| (n, crate::model::emoji::fuzzy(&q, &self.emoji_items[n as usize].name)))
            .filter(|h| h.1 > 0.0)
            .collect();
          hits.sort_by(|a, b| b.1.total_cmp(&a.1));
          self.shown.extend(hits.into_iter().map(|h| h.0));
        }
      }
    }
    self.sel = 0;
    self.scroll = 0;
    self.hot = false;
  }

  // the filter text changed: emotes narrow now, gifs wait for the search to answer
  fn edited(&mut self) {
    self.resume = None;
    match self.tab {
      Tab::Emotes | Tab::Emoji => self.refilter(),
      Tab::Gifs => self.rev += 1,
    }
  }

  // the chips: flip one (the providers, then exact), keep it on this machine, and show the grid for it
  pub fn flip(&mut self, chip: usize) {
    self.prefs.flip(chip);
    self.prefs.save();
    if chip == 4 {
      self.refilter();
      self.rerank();
    } else {
      // the rows are for the providers that were on: ask afresh for the ones that are
      self.search.reset(None);
      self.install(Vec::new());
    }
    self.rev += 1;
  }

  // `here` flipped (prefs.here is already the new value): what the catalogs answered goes, and the grid is drawn
  // again for the chips that now apply; going off, the next sync asks the providers again
  pub fn here_changed(&mut self) {
    self.search.reset(None);
    self.install(Vec::new());
    self.refilter();
    self.rerank();
    self.rev += 1;
  }

  // the word the catalogs are asked: a new one clears the old answers at once
  pub fn want(&mut self, word: Option<&str>) {
    self.search.reset(word);
    self.install(Vec::new());
  }

  // rank what the catalogs gave against what is already local, and show it. false = nothing changed on screen
  pub fn rerank(&mut self) {
    let hits = {
      let local = &self.items[..self.n_local];
      let names: HashSet<&str> = local.iter().map(|i| &*i.name).collect();
      let urls: HashSet<&str> = local.iter().map(|i| &*i.url).collect();
      self.search.ranked(&self.prefs, &names, &urls)
    };
    self.install(hits);
  }

  // swap the remote tiles; the pick and scroll stay on what they were on (a page loading must not jump)
  fn install(&mut self, hits: Vec<Hit>) {
    let place = self.place();
    self.items.truncate(self.n_local);
    self.items.extend(hits.iter().map(|h| Item {
      sec: Sec::Remote,
      name: h.name.clone(),
      url: h.url.clone(),
      w: 0,
      h: 0,
      verdict: Verdict::Unjudged,
    }));
    self.remote = hits;
    if self.tab != Tab::Emotes {
      self.rev += 1;
      return;
    }
    self.refilter_to(place);
  }

  // what the pick and the scroll are on, taken before the tiles change
  fn place(&self) -> Place {
    (self.selected().map(|i| (i.sec, i.name.clone(), i.url.clone())), self.scroll)
  }

  // refilter, and keep the pick and the scroll on what they were on (a page loading must not jump)
  fn refilter_to(&mut self, (pick, scroll): Place) {
    self.refilter();
    if let Some((sec, name, url)) = pick
      && let Some(at) =
        (0..self.shown.len()).find(|&n| self.item(n).is_some_and(|i| i.sec == sec && i.name == name && i.url == url))
    {
      self.sel = at;
    }
    self.scroll = scroll;
  }

  // the catalog hit behind a shown tile (None for anything local)
  pub fn hit(&self, shown_idx: usize) -> Option<&Hit> {
    let at = *self.shown.get(shown_idx)? as usize;
    at.checked_sub(self.n_local).and_then(|n| self.remote.get(n)).filter(|_| self.tab == Tab::Emotes)
  }

  pub fn selected_hit(&self) -> Option<&Hit> {
    self.hit(self.sel)
  }

  pub fn epoch(&self) -> u64 {
    self.epoch
  }

  // changes that repaint without moving what's shown (the note, a gif starting to play, the text)
  // the pointer moved over (or off) a chip: true when the footer changes
  pub fn chip_over(&mut self, at: Option<usize>) -> bool {
    let moved = self.over_chip != at;
    if moved {
      self.over_chip = at;
      self.rev += 1;
    }
    moved
  }

  pub fn rev(&self) -> u32 {
    self.rev
  }

  pub fn set_note(&mut self, note: String) {
    if self.note != note {
      self.note = note;
      self.rev += 1;
    }
  }

  pub fn set_hot(&mut self, on: bool) {
    if self.hot != on {
      self.hot = on;
      self.rev += 1;
    }
  }

  // go to a tab; each keeps its own text, selection and scroll
  pub fn switch(&mut self, to: Tab) {
    if to == self.tab {
      return;
    }
    self.resume = None;
    self.sel_all = false;
    self.away[self.tab.at()] = (std::mem::take(&mut self.query), self.sel, self.scroll);
    let (query, sel, scroll) = std::mem::take(&mut self.away[to.at()]);
    self.query = query;
    self.tab = to;
    if to == Tab::Emoji && self.emoji_items.is_empty() {
      self.emoji_items = crate::model::emoji::rows()
        .map(|(n, g)| Item { sec: Sec::Emoji, name: n.into(), url: g.into(), w: 0, h: 0, verdict: Verdict::Unjudged })
        .collect();
    }
    self.note.clear();
    self.refilter();
    self.sel = sel.min(self.shown.len().saturating_sub(1));
    self.scroll = scroll;
  }

  // a search answered: its gifs become the grid. `recent` = they are the ones you sent lately
  pub fn set_gifs(&mut self, gifs: Vec<Gif>, recent: bool) {
    let sec = if recent { Sec::Recent } else { Sec::Gif };
    self.gif_items = gifs
      .iter()
      .map(|g| Item {
        sec,
        name: g.label.clone(),
        url: crate::ui::embed::proxied(&g.preview),
        w: 0,
        h: 0,
        verdict: Verdict::Unjudged,
      })
      .collect();
    self.gifs = gifs;
    if self.tab == Tab::Gifs {
      self.refilter();
    }
  }

  // the gif under the selection (gifs tab only)
  pub fn selected_gif(&self) -> Option<&Gif> {
    (self.tab == Tab::Gifs).then(|| self.gifs.get(*self.shown.get(self.sel)? as usize)).flatten()
  }

  // the gif behind a shown cell
  pub fn gif(&self, shown_idx: usize) -> Option<&Gif> {
    self.gifs.get(*self.shown.get(shown_idx)? as usize)
  }

  pub fn len(&self) -> usize {
    self.shown.len()
  }

  pub fn item(&self, shown_idx: usize) -> Option<&Item> {
    self.list().get(*self.shown.get(shown_idx)? as usize)
  }

  pub fn selected(&self) -> Option<&Item> {
    self.item(self.sel)
  }

  // typed or committed text goes to the filter (control bytes dropped, bounded)
  pub fn type_str(&mut self, s: &str) {
    if std::mem::take(&mut self.sel_all) {
      self.query.clear();
      self.rev += 1;
    }
    let room = MAX_QUERY.saturating_sub(self.query.chars().count());
    self.query.extend(crate::util::strip(s).take(room));
    self.edited();
  }

  pub fn backspace(&mut self) {
    if std::mem::take(&mut self.sel_all) {
      self.query.clear();
      return self.edited();
    }
    if self.query.pop().is_some() {
      self.edited();
    }
  }

  pub fn clear_query(&mut self) {
    self.sel_all = false;
    if !self.query.is_empty() {
      self.query.clear();
      self.edited();
    }
  }

  // sections with something to show, in order. a ranked list is one section: its order is the law's, not
  // the sections'
  fn ranges(&self) -> Vec<(Sec, Range<usize>)> {
    let mut v: Vec<(Sec, Range<usize>)> = Vec::with_capacity(4);
    let flat = self.tab == Tab::Emotes && !self.rank.is_empty();
    for (n, &i) in self.shown.iter().enumerate() {
      let sec = if flat && (i as usize) < self.n_local { Sec::Found } else { self.list()[i as usize].sec };
      match v.last_mut() {
        Some((s, r)) if *s == sec => r.end = n + 1,
        _ => v.push((sec, n..n + 1)),
      }
    }
    v
  }

  fn build(&self, m: Metrics) -> Layout {
    let mut cells = Vec::with_capacity(self.shown.len());
    let mut bands = Vec::with_capacity(4);
    let mut y = 0;
    for (sec, range) in self.ranges() {
      let (mut x, mut starts) = (0, Vec::new());
      for n in range.clone() {
        let it = &self.list()[self.shown[n] as usize];
        let cw = m.cell_w(it.w, it.h);
        if starts.is_empty() || x + cw > m.w {
          starts.push(n);
          x = 0;
        }
        cells.push((x, cw));
        x += cw;
      }
      let b = Band { sec, range, top: y, rows: starts.len(), starts };
      y = b.bottom(&m);
      bands.push(b);
    }
    Layout { key: (self.epoch, m), bands, cells, height: y }
  }

  // cached per (filter, metrics): rebuilt only when the filter or the window/scale changes
  pub fn layout(&self, m: Metrics) -> Ref<'_, Layout> {
    if self.layout.borrow().as_ref().is_none_or(|l| l.key != (self.epoch, m)) {
      *self.layout.borrow_mut() = Some(self.build(m));
    }
    Ref::map(self.layout.borrow(), |l| l.as_ref().expect("built above"))
  }

  pub fn content_h(&self, m: Metrics) -> i32 {
    self.layout(m).height
  }

  // move the selection: left/right walk the cells in order (wrapping rows); up/down go to the
  // nearest-by-center cell in the adjacent row, hopping between sections
  pub fn step(&mut self, dx: i32, dy: i32, m: Metrics) {
    if self.shown.is_empty() {
      return;
    }
    if dx != 0 {
      self.sel = (self.sel as i64 + dx as i64).clamp(0, self.shown.len() as i64 - 1) as usize;
      return;
    }
    let l = self.layout(m);
    let Some(bi) = l.bands.iter().position(|b| b.range.contains(&self.sel)) else { return };
    let (b, r) = (&l.bands[bi], l.bands[bi].row_of(self.sel));
    let x = l.mid(self.sel);
    let row = if dy > 0 {
      if r + 1 < b.rows { Some(b.row(r + 1)) } else { l.bands.get(bi + 1).map(|n| n.row(0)) }
    } else if dy < 0 {
      if r > 0 {
        Some(b.row(r - 1))
      } else if bi > 0 {
        let p = &l.bands[bi - 1];
        Some(p.row(p.rows - 1))
      } else {
        None
      }
    } else {
      None
    };
    if let Some(row) = row {
      let to = l.nearest(row, x);
      drop(l);
      self.sel = to;
    }
  }

  pub fn home(&mut self) {
    self.sel = 0;
  }

  pub fn end(&mut self) {
    self.sel = self.shown.len().saturating_sub(1);
  }

  // scroll just enough that the selected cell (and its header, on a section's first row) shows
  pub fn reveal(&mut self, m: Metrics, view_h: i32) {
    let l = self.layout(m);
    let Some(b) = l.bands.iter().find(|b| b.range.contains(&self.sel)) else { return };
    let row = b.row_of(self.sel);
    let top = if row == 0 { b.top } else { b.cells_top(m.head) + row as i32 * m.row_h() };
    let bottom = b.cells_top(m.head) + (row as i32 + 1) * m.row_h();
    drop(l);
    if top < self.scroll {
      self.scroll = top;
    } else if bottom > self.scroll + view_h {
      self.scroll = bottom - view_h;
    }
  }

  pub fn scroll_by(&mut self, px: i32, m: Metrics, view_h: i32) {
    let max = (self.content_h(m) - view_h).max(0);
    self.scroll = (self.scroll + px).clamp(0, max);
  }

  // the shown index of the cell at (x, y) in grid coordinates (origin = grid top-left, unscrolled
  // by `scroll`), if there is one
  pub fn cell_at(&self, x: i32, y: i32, m: Metrics) -> Option<usize> {
    if x < 0 || m.row_h() <= 0 {
      return None;
    }
    let (l, y) = (self.layout(m), y + self.scroll);
    let b = l.bands.iter().find(|b| y >= b.cells_top(m.head) && y < b.bottom(&m))?;
    let r = ((y - b.cells_top(m.head)) / m.row_h()) as usize;
    b.row(r).find(|&i| x >= l.cells[i].0 && x < l.cells[i].0 + l.cells[i].1)
  }
}

#[cfg(test)]
mod chips;

#[cfg(test)]
mod tests {
  use super::*;

  const M: Metrics = Metrics { w: 128, head: 20, ih: 28, min_w: 28, max_w: 96, gap: 4 };

  fn dim(sec: Sec, name: &str, w: u16, h: u16) -> Item {
    Item {
      sec,
      name: name.into(),
      url: format!("https://cdn.7tv.app/emote/{name}/1x.webp").into(),
      w,
      h,
      verdict: Verdict::Unjudged,
    }
  }

  fn it(sec: Sec, name: &str) -> Item {
    dim(sec, name, 28, 28)
  }

  fn sample() -> Picker {
    let mine = vec![it(Sec::Mine, "zed"), it(Sec::Mine, "Alpha")];
    let chan = (0..7).map(|n| it(Sec::Channel, &format!("c{n}"))).collect();
    let glob = vec![it(Sec::Global, "Kappa"), it(Sec::Global, "kappaPride")];
    let r = Recents(vec![("Kappa".into(), "".into()), ("gone".into(), "".into())]);
    Picker::new(mine, chan, glob, &r)
  }

  fn names(p: &Picker) -> Vec<&str> {
    (0..p.len()).map(|i| &*p.item(i).unwrap().name).collect()
  }

  // the law's answers for a room: a tile it answers with another picture is gone from the grid, the rest wear
  // their letter, the pick stays on its tile, and every tile is asked about where the law finds it
  #[test]
  fn the_laws_answers_hide_a_tile_and_mark_the_rest() {
    let mut p = sample();
    let asked: Vec<(&str, &str)> = p.unjudged().iter().map(|t| (t.1, t.3)).collect();
    let mut want = vec![("Kappa", "global"), ("Alpha", "own"), ("zed", "own")];
    want.extend((0..7).map(|n| (["c0", "c1", "c2", "c3", "c4", "c5", "c6"][n], "room")));
    want.extend([("Kappa", "global"), ("kappaPride", "global")]);
    assert_eq!(asked, want, "a recent sits where the tile it repeats does");
    let at =
      |p: &Picker, sec: Sec, name: &str| p.items.iter().position(|i| i.sec == sec && &*i.name == name).unwrap() as u32;
    let pick = (0..p.len()).find(|&i| p.item(i).is_some_and(|i| &*i.name == "zed")).unwrap();
    p.sel = pick;
    let says = [
      (at(&p, Sec::Mine, "Alpha"), Verdict::Hidden),
      (at(&p, Sec::Channel, "c3"), Verdict::Hidden),
      (at(&p, Sec::Global, "Kappa"), Verdict::Shown(Some('T'))),
    ];
    p.judged(&says);
    let now = names(&p);
    assert!(!now.contains(&"Alpha") && !now.contains(&"c3") && now.contains(&"zed") && now.contains(&"c2"), "{now:?}");
    assert_eq!(p.selected().map(|i| &*i.name), Some("zed"), "the pick stays on its tile");
    assert_eq!(p.items[says[2].0 as usize].verdict.mark(), Some('T'));
    assert_eq!(p.unjudged().len(), want.len() - 3, "what was answered is not asked again");
  }

  // a word typed: the list the app hands over (the emote law's) is the order, as one section; a recent is
  // not a second tile of an emote already listed; a match the list left out follows it; the same list
  // again keeps the selection; no word, and the sections are back
  #[test]
  fn a_ranked_word_is_one_list_in_the_order_given() {
    let mut p = sample();
    let browse: Vec<String> = names(&p).into_iter().map(str::to_owned).collect();
    let u = |n: &str| -> Box<str> { format!("https://cdn.7tv.app/emote/{n}/1x.webp").into() };
    p.type_str("kappa");
    assert_eq!(names(&p), ["Kappa", "Kappa", "kappaPride"], "unranked: the recent copy, then the section");
    let both: [(Box<str>, Box<str>, &'static str); 2] = [
      ("kappaPride".into(), u("kappaPride"), "global · 7tv users"),
      ("Kappa".into(), u("Kappa"), "global · all twitch"),
    ];
    p.set_rank("kappa", &both);
    assert_eq!(names(&p), ["kappaPride", "Kappa"]);
    let secs: Vec<_> = p.layout(M).bands.iter().map(|b| (b.sec, b.range.len())).collect();
    assert_eq!(secs, vec![(Sec::Found, 2)]);
    assert_eq!(p.selected_what(), Some("global · 7tv users"));
    assert_eq!(p.unranked_word(), None, "asked once per word");
    p.step(1, 0, M);
    p.set_rank("kappa", &both);
    assert_eq!((p.sel, p.selected_what()), (1, Some("global · all twitch")), "the same list moves nothing");
    p.set_rank("kappa", &both[1..]);
    assert_eq!(names(&p), ["Kappa", "kappaPride"], "a match the list left out follows it");
    p.step(1, 0, M);
    assert_eq!(p.selected_what(), None);
    p.clear_query();
    assert_eq!(p.unranked_word(), Some(""));
    p.set_rank("", &[]);
    assert_eq!(names(&p), browse);
    assert_eq!(p.layout(M).bands[0].sec, Sec::Recent);
  }

  #[test]
  fn cell_width_follows_aspect_and_clamps() {
    assert_eq!(M.cell_w(28, 28), 32);
    // 2:1 -> twice the row height
    assert_eq!(M.cell_w(56, 28), 56 + 4);
    // narrow floors at 28, very wide caps at 96
    assert_eq!(M.cell_w(10, 28), 28 + 4);
    assert_eq!(M.cell_w(1000, 28), 96 + 4);
    // unknown dims are square; never wider than the row itself
    assert_eq!(M.cell_w(0, 0), 32);
    assert_eq!(Metrics { w: 50, ..M }.cell_w(1000, 28), 50);
    // dims scale with the row height (hidpi)
    let big = Metrics { ih: 56, min_w: 56, max_w: 192, w: 1000, ..M };
    assert_eq!(big.cell_w(56, 28), 112 + 4);
  }

  #[test]
  fn rows_wrap_by_width_not_count() {
    // widths: 32, 60, 100(wide), 32, 32 in a 128px row
    let g = vec![
      dim(Sec::Global, "a", 28, 28),
      dim(Sec::Global, "b", 56, 28),
      dim(Sec::Global, "c", 400, 28),
      dim(Sec::Global, "d", 28, 28),
      dim(Sec::Global, "e", 0, 0),
    ];
    let p = Picker::new(Vec::new(), Vec::new(), g, &Recents::default());
    let l = p.layout(M);
    let b = &l.bands[0];
    // a+b = 92; c (100) can't join; d (32) can't join c (132 > 128); e joins d
    assert_eq!(b.starts, vec![0, 2, 3]);
    assert_eq!(b.rows, 3);
    assert_eq!(l.cells, vec![(0, 32), (32, 60), (0, 100), (0, 32), (32, 32)]);
    assert_eq!(l.height, 3 * M.row_h() + M.head);
  }

  #[test]
  fn sections_in_order_and_recents_resolve() {
    let p = sample();
    let secs: Vec<_> = p.layout(M).bands.iter().map(|b| (b.sec, b.range.len())).collect();
    // "gone" resolves nowhere and is dropped; mine sorts case-insensitively
    assert_eq!(secs, vec![(Sec::Recent, 1), (Sec::Mine, 2), (Sec::Channel, 7), (Sec::Global, 2)]);
    assert_eq!(&*p.item(1).unwrap().name, "Alpha");
  }

  #[test]
  fn filter_is_case_insensitive_substring_and_bounded() {
    let mut p = sample();
    p.type_str("KAPPA");
    assert_eq!(names(&p), vec!["Kappa", "Kappa", "kappaPride"]);
    p.type_str(&"x".repeat(500));
    assert!(p.query.chars().count() <= MAX_QUERY);
    p.clear_query();
    assert_eq!(p.len(), 12);
    p.type_str("a\u{7}\n");
    assert_eq!(p.query, "a");
  }

  #[test]
  fn filter_invalidates_the_cached_layout() {
    let mut p = sample();
    assert_eq!(p.layout(M).cells.len(), 12);
    p.type_str("c1");
    assert_eq!(p.layout(M).cells.len(), 1);
  }

  #[test]
  fn vertical_moves_pick_the_nearest_cell_by_center() {
    // row 0: a1(60) a2(32) b1(32) = 124; row 1: b2 b3 b4 (32 each)
    let g = vec![
      dim(Sec::Global, "a1", 56, 28),
      dim(Sec::Global, "a2", 28, 28),
      dim(Sec::Global, "b1", 28, 28),
      dim(Sec::Global, "b2", 28, 28),
      dim(Sec::Global, "b3", 28, 28),
      dim(Sec::Global, "b4", 28, 28),
    ];
    let mut p = Picker::new(Vec::new(), Vec::new(), g, &Recents::default());
    let sel_name = |p: &Picker| p.selected().unwrap().name.to_string();
    assert_eq!(p.layout(M).bands[0].starts, vec![0, 3]);
    // a1 center 30 sits over b2 (0..32)
    p.step(0, 1, M);
    assert_eq!(sel_name(&p), "b2");
    p.step(0, -1, M);
    assert_eq!(sel_name(&p), "a1");
    // a2 center 76 sits over b4 (64..96)
    p.step(1, 0, M);
    p.step(0, 1, M);
    assert_eq!(sel_name(&p), "b4");
    // b4 center 80 is inside a2 (60..92); b3 center 48 is inside a1 (0..60)
    p.step(0, -1, M);
    assert_eq!(sel_name(&p), "a2");
    p.sel = 4;
    p.step(0, -1, M);
    assert_eq!(sel_name(&p), "a1");
    // b1 (center 108) has no cell under it below: nothing below at all, stays put
    p.sel = 2;
    p.step(0, 1, M);
    assert_eq!(sel_name(&p), "b4");
    // no row above the first / below the last: stays put
    p.end();
    p.step(0, 1, M);
    assert_eq!(sel_name(&p), "b4");
    p.home();
    p.step(0, -1, M);
    assert_eq!(p.sel, 0);
  }

  #[test]
  fn arrows_hop_between_sections() {
    let mut p = sample();
    // 128px rows hold 4 square cells. recent has 1; down lands in mine
    p.step(0, 1, M);
    assert_eq!(p.selected().unwrap().sec, Sec::Mine);
    p.step(0, 1, M);
    assert_eq!(p.selected().unwrap().sec, Sec::Channel);
    p.step(1, 0, M);
    p.step(1, 0, M);
    p.step(0, 1, M);
    // c2 -> second channel row, same x
    assert_eq!(&*p.selected().unwrap().name, "c6");
    p.step(0, -1, M);
    p.step(0, -1, M);
    assert_eq!(p.selected().unwrap().sec, Sec::Mine);
    p.step(-1, 0, M);
    p.step(-1, 0, M);
    p.step(-1, 0, M);
    assert_eq!(p.sel, 0);
  }

  #[test]
  fn scrolling_reveals_and_clamps() {
    let mut p = sample();
    let view = 100;
    p.end();
    p.reveal(M, view);
    let total = p.content_h(M);
    assert!(p.scroll > 0 && p.scroll + view >= total - M.row_h());
    p.scroll_by(100_000, M, view);
    assert_eq!(p.scroll, total - view);
    p.scroll_by(-100_000, M, view);
    assert_eq!(p.scroll, 0);
    p.home();
    p.reveal(M, view);
    assert_eq!(p.scroll, 0);
  }

  #[test]
  fn hit_testing_cells() {
    let p = sample();
    // recent band: header 0..20, cells 20..52. second band (mine) header 52..72
    assert_eq!(p.cell_at(5, 25, M), Some(0));
    assert_eq!(p.cell_at(40, 25, M), None);
    assert_eq!(p.cell_at(5, 60, M), None);
    assert_eq!(p.cell_at(5, 75, M), Some(1));
    assert_eq!(p.cell_at(40, 75, M), Some(2));
    assert_eq!(p.cell_at(70, 75, M), None);
    // variable widths: x decides the cell
    let g = vec![dim(Sec::Global, "a", 28, 28), dim(Sec::Global, "b", 56, 28)];
    let p = Picker::new(Vec::new(), Vec::new(), g, &Recents::default());
    assert_eq!(p.cell_at(31, 25, M), Some(0));
    assert_eq!(p.cell_at(32, 25, M), Some(1));
    assert_eq!(p.cell_at(91, 25, M), Some(1));
    assert_eq!(p.cell_at(92, 25, M), None);
  }

  fn gif(n: u32) -> Gif {
    let u = |k: &str| format!("https://media.giphy.com/media/g{n}/{k}.gif").into();
    Gif {
      id: n.to_string().into(),
      url: u("giphy"),
      preview: u("200_s"),
      animated: u("200"),
      label: format!("gif {n}").into(),
    }
  }

  #[test]
  fn tabs_keep_their_own_text_and_place() {
    let mut p = sample();
    p.type_str("c");
    p.step(1, 0, M);
    assert_eq!((p.tab, p.query.as_str(), p.sel), (Tab::Emotes, "c", 1));
    p.switch(Tab::Gifs);
    // the gifs tab starts empty and clean; its text is a search, not a filter
    assert_eq!((p.tab, p.query.as_str(), p.len()), (Tab::Gifs, "", 0));
    p.set_gifs((0..30).map(gif).collect(), false);
    assert_eq!(p.len(), 30);
    p.type_str("zzz");
    assert_eq!(p.len(), 30, "typing doesn't narrow gifs; the answer replaces them");
    p.sel = 5;
    assert_eq!(p.selected_gif().map(|g| &*g.label), Some("gif 5"));
    assert_eq!(p.item(5).map(|i| i.sec), Some(Sec::Gif));
    assert!(p.item(0).unwrap().url.starts_with("https://heatsync.org/api/img?url="), "stills come through the proxy");
    // back: the emote filter and pick are where they were left, and no gif is "selected"
    p.switch(Tab::Emotes);
    assert_eq!((p.query.as_str(), p.sel), ("c", 1));
    assert!(p.selected_gif().is_none());
    // an answer landing while on emotes waits for the tab
    p.set_gifs(vec![gif(1)], true);
    assert_eq!(p.len(), 7);
    p.switch(Tab::Gifs);
    assert_eq!((p.query.as_str(), p.len(), p.item(0).map(|i| i.sec)), ("zzz", 1, Some(Sec::Recent)));
    assert_eq!((Tab::Gifs.next(), Tab::Emoji.next(), Tab::Emotes.prev()), (Tab::Emoji, Tab::Emotes, Tab::Emoji));
  }

  #[test]
  fn gif_cells_are_uniform_and_wrap() {
    let mut p = sample();
    p.switch(Tab::Gifs);
    p.set_gifs((0..7).map(gif).collect(), false);
    let m = Metrics { w: 400, head: 20, ih: 64, min_w: 112, max_w: 112, gap: 4 };
    let l = p.layout(m);
    // 116px cells: three to a 400px row
    assert_eq!(l.bands[0].starts, vec![0, 3, 6]);
    assert!(l.cells.iter().all(|c| c.1 == 116));
  }

  #[test]
  fn recents_are_mru_deduped_and_capped() {
    let mut r = Recents::default();
    for n in 0..(RECENT_CAP + 10) {
      assert!(r.bump(&format!("e{n}"), ""));
    }
    assert!(!r.bump("two words", "") && !r.bump("/me", ""));
    assert!(r.bump("e5", ""));
    assert_eq!(r.names().next(), Some("e5"));
    assert_eq!(r.names().count(), RECENT_CAP);
    assert_eq!(r.names().filter(|n| *n == "e5").count(), 1);
  }

  // one emote at two sizes is one recent; two emotes of one name are two; a line from before pictures were
  // kept is replaced by the first pictured use of its name
  #[test]
  fn recents_are_pictures() {
    let u = |id: &str, size: &str| format!("https://cdn.7tv.app/emote/{id}/{size}.webp");
    let mut r = Recents(vec![("W".into(), "".into())]);
    assert!(r.bump("W", &u("A", "1x")));
    assert_eq!(r.0.len(), 1, "the old name-only line is this use now");
    assert!(r.bump("W", &u("B", "1x")) && r.bump("W", &u("A", "4x")));
    let got: Vec<&str> = r.0.iter().map(|(_, u)| &**u).collect();
    assert_eq!(got, [u("A", "4x"), u("B", "1x")]);
    // resolved against what is held: the picture, at the held size; the other W is not reachable here
    let item =
      |sec, url: String| Item { sec, name: "W".into(), url: url.into(), w: 28, h: 28, verdict: Verdict::Unjudged };
    let p = Picker::new(vec![item(Sec::Mine, u("C", "1x"))], vec![item(Sec::Channel, u("A", "2x"))], Vec::new(), &r);
    let recent: Vec<&str> =
      (0..p.len()).filter_map(|i| p.item(i)).filter(|i| i.sec == Sec::Recent).map(|i| &*i.url).collect();
    assert_eq!(recent, [u("A", "2x")]);
  }

  // holiday emotes first: a season copy sent in december is a recent picture. the picker lists no season pictures
  // (they are in no held set), so on nov 1 and jan 1 the recent is absent with the season: nothing seasonal is
  // offered again, whatever the setting says. a pin (a favorite) is the person's own and is a different list
  #[test]
  fn a_december_season_copy_is_no_recent_in_january() {
    let u = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
    let mut r = Recents::default();
    assert!(r.bump("oh", &u("XMAS")));
    let item =
      |sec, id: &str| Item { sec, name: "oh".into(), url: u(id).into(), w: 28, h: 28, verdict: Verdict::Unjudged };
    let p = Picker::new(vec![item(Sec::Mine, "PLAIN")], Vec::new(), Vec::new(), &r);
    let recent = (0..p.len()).filter_map(|i| p.item(i)).filter(|i| i.sec == Sec::Recent).count();
    assert_eq!(recent, 0, "the season's picture is not held here: nothing seasonal comes back as a recent");
  }
}
