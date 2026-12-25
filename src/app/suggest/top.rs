// the `:` list's catalog top-up (the site's emoji-dropdown `_topUpRemote`): heatsync's emote search is asked for the
// word under the caret, and what it finds joins the end of the list under the pick, so an emote nobody in the room
// has is found by typing part of its name. the rules are the site's: 3+ letters, only while the local rows leave
// room, never in the emoji-only list, 100ms after typing stops, one answer kept 60s per word, a late answer for a
// word that has moved on is dropped. a row is a candidate and nothing more: it reaches chat only by being picked
// (`Registry`), like tab's
use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::{App, Kind, trigger};
use crate::model::catalog::{Page, novel, pick_of, picker_query};
use crate::model::complete::Pick;
use crate::model::settings::ColonList;
use crate::model::suggest::Suggest;
use crate::model::vi::Mode;
use crate::net::Cmd;

// the site's REMOTE_MIN_CHARS: two letters stay off the network
const MIN_CHARS: usize = 3;
// the pause in typing before it asks (the site's DEBOUNCE_MS)
const REST: Duration = Duration::from_millis(100);
// how long an answer is kept, and how many words (the site's REMOTE_CACHE_TTL / _MAX)
const KEEP: Duration = Duration::from_secs(60);
const KEEP_MAX: usize = 20;
// the answer's providers, as `Cmd::PickerSearch` names them: 7tv, bttv, ffz, hs. the site asks all four here
const ASK: [bool; 4] = [true; 4];
// the order two of one name are offered in (the law's: ffz, 7tv, bttv; heatsync's own after them)
const ORDER: [usize; 4] = [2, 0, 1, 3];

type Pages = [Option<Page>; 4];

// what the top-up is doing: the word waiting out its rest, the ask that is out, and the answers kept
#[derive(Default)]
pub(in crate::app) struct TopUp {
  pub(super) due: Option<(Instant, Box<str>)>,
  out: Option<(u32, Box<str>)>,
  got: Vec<(Instant, Box<str>, Pages)>,
}

impl App {
  // the word the list was made for asks the catalog, unless the rules above say not. called with the local rows
  // already made: a kept answer joins them at once, else the ask waits out its rest
  pub(super) fn top_up_plan(&mut self, word: &str, items: &mut Vec<Pick>) {
    self.sug.top.due = None;
    let only = self.set.colon_list == ColonList::EmojiOnly;
    let Some(q) = word.strip_prefix(':').and_then(picker_query) else { return };
    if only || q.chars().count() < MIN_CHARS || items.len() >= Kind::Emote.max() {
      return;
    }
    if let Some(pages) = self.top_kept(&q) {
      let more = self.top_picks(&q, &pages, items);
      items.extend(more);
    } else {
      self.sug.top.due = Some((Instant::now() + REST, q.into()));
    }
  }

  // when the rest ends (the loop's deadline)
  pub(in crate::app) fn top_up_due(&self) -> Option<Instant> {
    self.sug.top.due.as_ref().map(|d| d.0)
  }

  // the rest is over: ask, if the caret is still in that word
  pub(in crate::app) fn top_up_tick(&mut self) {
    let Some((_, q)) = self.sug.top.due.take() else { return };
    if self.top_word().as_deref() != Some(&*q) {
      return;
    }
    self.catalog_epoch = self.catalog_epoch.wrapping_add(1);
    self.sug.top.out = Some((self.catalog_epoch, q.clone()));
    self.net.send(Cmd::PickerSearch { q, epoch: self.catalog_epoch, page: 1, ask: ASK });
  }

  // an answer to the top-up's ask (true = it was: the picker's search must not read it). a failed answer (no
  // provider answered) is kept for nothing, so the next typing asks again
  pub(in crate::app) fn top_up_answer(&mut self, epoch: u32, pages: &Pages) -> bool {
    let Some((_, q)) = self.sug.top.out.take_if(|o| o.0 == epoch) else { return false };
    if pages.iter().all(Option::is_none) {
      return true;
    }
    let top = &mut self.sug.top;
    top.got.retain(|g| g.1 != q && g.0.elapsed() < KEEP);
    top.got.push((Instant::now(), q.clone(), pages.clone()));
    if top.got.len() > KEEP_MAX {
      top.got.remove(0);
    }
    self.top_fold(&q);
    true
  }

  // the query of the `:` word under the caret, while the box is a plain box (the list's own gate)
  fn top_word(&self) -> Option<Box<str>> {
    self.top_range().map(|(_, q)| q)
  }

  fn top_range(&self) -> Option<(std::ops::Range<usize>, Box<str>)> {
    if self.prompt.is_some() || self.mode != Mode::Insert || self.complete.is_some() {
      return None;
    }
    let (text, cur) = (&self.line.text, self.line.cursor);
    let (_, range) = trigger(text, cur).filter(|(k, _)| *k == Kind::Emote)?;
    let q = text[range.clone()].strip_prefix(':').and_then(picker_query)?;
    Some((range, q.into()))
  }

  fn top_kept(&self, q: &str) -> Option<Pages> {
    self.sug.top.got.iter().find(|g| &*g.1 == q && g.0.elapsed() < KEEP).map(|g| g.2.clone())
  }

  // what an answer adds to the rows a list already has: names that hold the word, one per name, none you block or
  // already have under that name, the exact name first, up to the list's cap
  fn top_picks(&self, q: &str, pages: &Pages, have: &[Pick]) -> Vec<Pick> {
    let (d, blocked) = (self.draft(), &self.res.blocked);
    let skip = |n: &str, u: &str| blocked.contains(n, u) || d.word(None, n).is_some();
    let mut names: HashSet<Box<str>> = have.iter().map(|p| p.name.clone()).collect();
    let hits = ORDER.iter().filter_map(|&i| pages[i].as_ref()).flat_map(|p| p.hits.iter().cloned());
    let room = Kind::Emote.max().saturating_sub(have.len());
    novel(q, hits, &mut names, skip).iter().take(room).map(pick_of).collect()
  }

  // an answer landed: it joins the list under the caret, after the pick, if that is still this word
  fn top_fold(&mut self, q: &str) {
    let Some((range, now)) = self.top_range() else { return };
    let Some(pages) = self.top_kept(q).filter(|_| *now == *q) else { return };
    let have: &[Pick] =
      self.sug.list.as_ref().filter(|s| s.kind == Kind::Emote && s.range == range).map_or(&[], |s| &s.items);
    let more = self.top_picks(q, &pages, have);
    if more.is_empty() {
      return;
    }
    match self.sug.list.as_mut().filter(|s| s.kind == Kind::Emote && s.range == range) {
      Some(s) => s.items.extend(more),
      None => {
        self.sug.hot = None;
        self.sug.list = Some(Suggest { kind: Kind::Emote, range, items: more, sel: 0 });
      }
    }
    self.input_dirty = true;
    self.wake();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::emotes::{Emote, Provider};
  use crate::model::catalog::{Hit, Source};
  use crate::net::{Net, NetEvent};

  fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(520, 300);
    (app, rx)
  }

  fn type_text(app: &mut App, text: &str) {
    app.line.set_text(text.into());
    app.line.cursor = text.len();
    app.sync_suggest();
  }

  fn hit(name: &str, id: &str, source: Source) -> Hit {
    let url = match source {
      Source::Bttv => format!("https://cdn.betterttv.net/emote/{id}/1x.webp"),
      Source::Ffz => format!("https://cdn.frankerfacez.com/emote/{id}/1"),
      Source::Heatsync => format!("https://cdn.heatsync.org/e/{id}.webp"),
      Source::SevenTv => format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
    };
    Hit { name: name.into(), url: url.into(), source, zero_width: false }
  }

  fn page(hits: Vec<Hit>) -> Option<Page> {
    Some(Page { hits, more: false })
  }

  // the ask the rest let go, if any: its epoch and word
  fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(u32, String, [bool; 4])> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::PickerSearch { q, epoch, page: 1, ask } => Some((epoch, q.to_string(), ask)),
        _ => None,
      })
      .collect()
  }

  fn rest_over(app: &mut App) {
    app.sug.top.due.as_mut().expect("a rest is running").0 = Instant::now();
    app.top_up_tick();
  }

  fn names(app: &App) -> Vec<String> {
    app.sug.list.as_ref().map_or_else(Vec::new, |s| s.items.iter().map(|p| p.name.to_string()).collect())
  }

  fn local(app: &mut App, name: &str, id: &str) {
    let e = Emote {
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    };
    app.res.emotes.set(None, Provider::SevenTv, [(name.into(), e)].into());
  }

  // typing `:zzcat` asks heatsync's search after a short rest, and what it finds joins the list: the exact name
  // first, ffz before 7tv before bttv, each with its own picture, a name once, a name you already have never again
  #[test]
  fn a_colon_word_asks_the_catalog_after_a_rest_and_the_answer_joins_the_list() {
    let (mut app, mut rx) = app();
    local(&mut app, "zzcatLocal", "LOC");
    type_text(&mut app, "say :zzcat");
    assert_eq!(names(&app), ["zzcatLocal"], "the local rows are at once");
    assert!(asked(&mut rx).is_empty(), "nothing is asked until the rest is over");
    assert!(app.top_up_due().is_some());
    rest_over(&mut app);
    let ask = asked(&mut rx);
    assert!(matches!(ask.as_slice(), [(_, q, [true, true, true, true])] if q == "zzcat"), "{ask:?}");
    let epoch = ask[0].0;
    // an answer for some other ask is not this one's, and changes nothing
    assert!(!app.top_up_answer(epoch.wrapping_add(7), &[None, None, None, None]));
    let pages = [
      page(vec![hit("zzcatSeven", "S1", Source::SevenTv), hit("zzcatLocal", "S2", Source::SevenTv)]),
      page(vec![
        hit("zzcatBttv", "5f1b0186cf6d2144653d2970", Source::Bttv),
        hit("zzcat", "5f1b0186cf6d2144653d2971", Source::Bttv),
      ]),
      page(vec![hit("zzcatFfz", "9", Source::Ffz), hit("zzcatSeven", "S3", Source::Ffz)]),
      page(vec![hit("zzcatHs", "h", Source::Heatsync), hit("nothing", "n", Source::Heatsync)]),
    ];
    app.on_net(NetEvent::PickerSearch { epoch, pages: pages.clone() });
    assert_eq!(
      names(&app),
      ["zzcatLocal", "zzcat", "zzcatFfz", "zzcatSeven", "zzcatBttv", "zzcatHs"],
      "after the pick: the exact name, then ffz, 7tv, bttv, heatsync's; zzcatSeven once, zzcatLocal not again, `nothing` does not hold the word"
    );
    let list = app.sug.list.as_ref().unwrap();
    assert_eq!(list.sel, 0, "the pick did not move");
    let seven = list.items.iter().find(|p| &*p.name == "zzcatSeven").and_then(|p| p.pic.as_ref()).unwrap();
    assert_eq!((&*seven.url, seven.provider), ("https://cdn.frankerfacez.com/emote/S3/1", "ffz"), "ffz's came first");
    // the answer is kept: the same word typed again is made with it, and asks nothing
    type_text(&mut app, "x :zzcat");
    assert_eq!(names(&app).len(), 6);
    assert!(app.top_up_due().is_none() && asked(&mut rx).is_empty(), "kept for the minute");
  }

  #[test]
  fn two_letters_the_emoji_only_list_and_a_word_that_cannot_be_searched_ask_nobody() {
    let (mut app, mut rx) = app();
    type_text(&mut app, "say :zz");
    assert!(app.top_up_due().is_none(), "two letters stay off the network");
    type_text(&mut app, "say :zzc");
    assert!(app.top_up_due().is_some());
    type_text(&mut app, "say :zz");
    assert!(app.top_up_due().is_none(), "a word that moved on takes its rest with it");
    app.set.colon_list = ColonList::EmojiOnly;
    type_text(&mut app, "say :zzcat");
    assert!(app.top_up_due().is_none(), "the emoji-only list has no emotes to find");
    app.set.colon_list = ColonList::Emotes;
    // an `@` or `/` list is not an emote list
    type_text(&mut app, "hey @zzcat");
    assert!(app.top_up_due().is_none());
    type_text(&mut app, "/zzcat");
    assert!(app.top_up_due().is_none());
    assert!(asked(&mut rx).is_empty());
  }

  // the word moved on while the ask was out: its answer is kept for its own word and never lands in this list; a
  // rest that ends with the caret in another word asks nothing
  #[test]
  fn an_answer_for_a_word_that_has_moved_on_never_joins_another_list() {
    let (mut app, mut rx) = app();
    type_text(&mut app, "say :zzcat");
    rest_over(&mut app);
    let epoch = asked(&mut rx)[0].0;
    type_text(&mut app, "say :zzdog");
    assert!(app.sug.list.is_none());
    let pages = [page(vec![hit("zzcatSeven", "S1", Source::SevenTv)]), None, None, None];
    app.on_net(NetEvent::PickerSearch { epoch, pages });
    assert!(app.sug.list.is_none(), "zzcat's answer is not zzdog's list: {:?}", names(&app));
    // the caret left the word before its rest was over
    app.sug.top.due = Some((Instant::now(), "zzdog".into()));
    type_text(&mut app, "say hello");
    app.sug.top.due = Some((Instant::now(), "zzdog".into()));
    app.top_up_tick();
    assert!(asked(&mut rx).is_empty());
  }

  // a hostile answer: more rows than the list holds, rows that do not hold the word, junk pages
  #[test]
  fn a_flood_of_rows_is_cut_at_the_lists_cap() {
    let (mut app, mut rx) = app();
    type_text(&mut app, "say :zzcat");
    rest_over(&mut app);
    let epoch = asked(&mut rx)[0].0;
    let many: Vec<Hit> = (0..300).map(|i| hit(&format!("zzcat{i}"), &format!("ID{i}"), Source::SevenTv)).collect();
    app.on_net(NetEvent::PickerSearch { epoch, pages: [page(many), None, None, None] });
    assert_eq!(names(&app).len(), Kind::Emote.max());
    // every provider failing is nothing: not kept, and typing again asks again
    type_text(&mut app, "say :zzbird");
    rest_over(&mut app);
    let epoch = asked(&mut rx)[0].0;
    app.on_net(NetEvent::PickerSearch { epoch, pages: [None, None, None, None] });
    assert!(app.sug.list.is_none());
    type_text(&mut app, "x :zzbird");
    assert!(app.top_up_due().is_some(), "a failed answer is not kept");
  }

  // an emote that is already someone's word here is never offered again (the list's one-meaning rule, as tab's)
  #[test]
  fn a_name_that_already_means_an_emote_here_is_not_offered_from_the_catalog() {
    let (mut app, mut rx) = app();
    local(&mut app, "zzcatKeep", "KEEP");
    type_text(&mut app, "say :zzcat");
    rest_over(&mut app);
    let epoch = asked(&mut rx)[0].0;
    let pages =
      [page(vec![hit("zzcatKEEP", "X", Source::SevenTv), hit("zzcatKeep", "Y", Source::SevenTv)]), None, None, None];
    app.on_net(NetEvent::PickerSearch { epoch, pages });
    assert_eq!(
      names(&app),
      ["zzcatKeep", "zzcatKEEP"],
      "another spelling is another name; the same name is not offered twice"
    );
  }

  // a row from the catalog is picked like any: it fills the word, and is THE draft's pick of that name (its own
  // picture, vouched when the line is sent) — never anything the render path reads before that
  #[test]
  fn a_catalog_row_picked_from_the_list_is_the_drafts_pick() {
    let (mut app, mut rx) = app();
    type_text(&mut app, "say :zzcat");
    rest_over(&mut app);
    let epoch = asked(&mut rx)[0].0;
    let bttv = hit("zzcatBttv", "5f1b0186cf6d2144653d2970", Source::Bttv);
    app.on_net(NetEvent::PickerSearch { epoch, pages: [None, page(vec![bttv]), None, None] });
    assert!(app.line.picks.get("zzcatBttv").is_none(), "arriving picks nothing");
    app.suggest_pick(0);
    assert_eq!(app.line.text, "say zzcatBttv ");
    let rec = app.line.picks.get("zzcatBttv").expect("picked");
    assert_eq!((&*rec.url, rec.provider), ("https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x.webp", "bttv"));
  }
}
