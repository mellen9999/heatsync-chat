// tab-complete's work, started before the press:
//  - the catalogs are asked for the word under the caret once typing rests (the same word, to the same route, tab
//    would send; `net::catalog::warm` keeps the answer). a word is never sent while it is being typed letter by
//    letter: only the one the caret rests on. never more than one ask out; a rest that ends while one is out is
//    asked when it lands
//  - once a frame, the key that changed the word starts the pictures of the first candidates tab would offer from
//    what is here already (nothing leaves the machine)
// a landed answer starts the pictures of its first results the same way, when it is still the word under the caret,
// so the press finds each one decoded: the box draws a chip at `EMOTE_PX`, and these ask for the file at that size.
// the pictures of the next candidates start loading as the cycle steps too (`prefetch_ahead`)
use std::time::{Duration, Instant};

use super::{App, Mode};
use crate::model::catalog::{self, Cycle};
use crate::model::complete::MIN_WORD;
use crate::net::Cmd;
use crate::net::catalog::Warmed;
use crate::ui::res::EMOTE_PX;

// the pause in typing before the word is asked: every key that changes the word restarts it
const REST: Duration = Duration::from_millis(250);
// candidates whose pictures are loaded ahead of the press
const AHEAD: usize = 5;
// an ask out this long is given up on (the net times a request out at 8s): the next rest asks again
const LOST: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Warm {
  // when the rest ends and the word is asked
  pub(super) due: Option<Instant>,
  // when the ask out now left
  out: Option<Instant>,
  // a rest ended while an ask was out: the word is asked when that one lands
  owed: bool,
  // the word last asked (or found held): never asked again until the word changes, so an answer that
  // never comes (offline) is not asked for in a loop
  asked: Box<str>,
  // the word under the caret at the last key
  word: Box<str>,
  // a key changed the word since the last frame: its candidates' pictures start with the next one
  local: bool,
}

impl App {
  // after a key in the box: the rest starts over, and the frame's local work is due
  pub(super) fn warm_key(&mut self) {
    let r = self.line.word_around();
    if self.line.text[r.clone()] == *self.warm.word {
      return;
    }
    self.warm.word = self.line.text[r].into();
    self.warm.local = true;
    self.warm.due = Some(Instant::now() + REST);
  }

  // the rest is over: ask for the word under the caret, when tab would search it
  pub(super) fn warm_tick(&mut self) {
    self.warm.due = None;
    if self.warm.out.is_some_and(|at| at.elapsed() < LOST) {
      self.warm.owed = true;
      return;
    }
    self.warm_ask();
  }

  // the word under the caret as tab would search the catalogs for it, when it would. nothing while a cycle is
  // open (the word is the pick, not something typed) or in vi normal mode
  fn warm_word(&self) -> Option<Box<str>> {
    if self.complete.is_some() || self.mode == Mode::Normal {
      return None;
    }
    let r = self.line.word_around();
    let word = &self.line.text[r.clone()];
    let slash = r.start == 0 && word.starts_with('/');
    let q = word.strip_prefix(':').unwrap_or(word);
    (!slash && word.chars().count() >= MIN_WORD && catalog::eligible(q)).then(|| q.into())
  }

  // ask for the word, unless it was asked already or the net holds its answer: that one starts its pictures from
  // the held answer and sends nothing
  fn warm_ask(&mut self) {
    let Some(q) = self.warm_word().filter(|q| **q != *self.warm.asked) else { return };
    self.warm.asked = q.clone();
    if let Some(w) = crate::net::catalog::held_answer(&q) {
      return self.warm_pictures(w);
    }
    self.warm.out = Some(Instant::now());
    self.net.send(Cmd::CatalogWarm(q));
  }

  // the answer to the ask that was out: its first pictures start loading when it is the word under the caret still,
  // then the word a rest ended on meanwhile is asked
  pub(super) fn on_warmed(&mut self, w: Warmed) {
    self.warm.out = None;
    self.warm_pictures(w);
    if std::mem::take(&mut self.warm.owed) {
      self.warm_ask();
    }
  }

  // the first results of an answer, in the order the cycle would list them and the ones it would keep. an answer
  // for a word that is no longer the one under the caret loads nothing
  fn warm_pictures(&mut self, w: Warmed) {
    if self.warm_word().is_none_or(|q| *q != *w.q) {
      return;
    }
    let skip = self.catalog_held(&w.stv, &w.ffz, &w.bttv);
    let mut picks = Vec::new();
    Cycle::new(&w.q).absorb(w.stv, w.ffz, w.bttv, &mut picks, |_, u| skip.contains(u));
    let first = picks.into_iter().take(AHEAD).map(|p| (p.name, p.pic.map(|r| r.url))).collect();
    self.warm_load(first);
  }

  // once a frame: what a key changed the word to, its first candidates' pictures from what is already here
  pub(super) fn warm_frame(&mut self) {
    if !std::mem::take(&mut self.warm.local) || self.complete.is_some() || self.mode == Mode::Normal {
      return;
    }
    let r = self.line.word_around();
    let word = &self.line.text[r.clone()];
    if (r.start == 0 && word.starts_with('/')) || word.chars().count() < MIN_WORD {
      return;
    }
    let first = self.candidates(word, false).into_iter().take(AHEAD).map(|p| (p.name, p.pic.map(|r| r.url))).collect();
    self.warm_load(first);
  }

  // load the pictures of the next candidates now: the box draws a stepped-onto candidate at the size it asks
  // for here, so the press finds it decoded
  pub(super) fn prefetch_ahead(&mut self) {
    let Some(c) = &self.complete else { return };
    let n = c.matches.len();
    let from = if c.at == usize::MAX { 0 } else { c.at + 1 };
    let names: Vec<_> = (from..n.min(from + AHEAD))
      .map(|i| (c.matches[i].name.clone(), c.matches[i].pic.as_ref().map(|r| r.url.clone())))
      .collect();
    self.warm_load(names);
  }

  // start the pictures of these candidates (a name and the picture it stands for; none: the one the box draws for
  // the name). the file asked for is the file the chip draws: same lookup, same size, and never one you blocked
  fn warm_load(&mut self, names: Vec<(Box<str>, Option<Box<str>>)>) {
    for (name, url) in names {
      let url = match url {
        Some(u) => (!self.res.blocked.contains(&name, &u)).then_some(u),
        None => self.box_url(&name),
      };
      let Some(url) = url else { continue };
      let id = self.res.images.id(&url, EMOTE_PX);
      self.res.images.want(id);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::emotes::block::Scope;
  use crate::emotes::{Emote, Provider};
  use crate::model::catalog::{Hit, Page, Source};
  use crate::net::Net;
  use winit::keyboard::Key;

  type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

  fn app() -> (App, Rx) {
    let (net, rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.set.vi = false;
    (app, rx)
  }

  fn warms(rx: &mut Rx) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::CatalogWarm(q) = c { Some(q.to_string()) } else { None })
      .collect()
  }

  // text arriving a piece at a time, each piece a key
  fn type_in(app: &mut App, s: &str) {
    app.line.insert(s);
    app.warm_key();
  }

  // the typing rest ends: the word under the caret is asked
  fn rest(app: &mut App) {
    assert!(app.warm.due.is_some(), "a key started the rest");
    app.warm_tick();
  }

  fn hit(name: &str, id: &str) -> Hit {
    Hit {
      name: name.into(),
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      source: Source::SevenTv,
      zero_width: false,
    }
  }

  fn answer(q: &str, hits: Vec<Hit>) -> Warmed {
    Warmed { q: q.into(), stv: Some(Page { hits, more: false }), ffz: None, bttv: None }
  }

  fn room_emote(i: usize) -> Emote {
    Emote {
      url: format!("https://cdn.7tv.app/emote/zzroom{i:04}/1x.webp").into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    }
  }

  fn wanted(app: &mut App) -> Vec<(u32, String, u32)> {
    app.res.images.take_wanted().into_iter().map(|w| (w.0, w.1.to_string(), w.2)).collect()
  }

  // a word is asked when typing rests on it, never letter by letter: the keys send nothing, the rest sends once
  #[test]
  fn keys_send_nothing_and_the_rest_asks_the_word_once() {
    let (mut app, mut rx) = app();
    for k in ["z", "z", "b", "b"] {
      app.on_key(Key::Character(k), Some(k));
      assert!(warms(&mut rx).is_empty(), "nothing leaves on a key");
    }
    let due = app.warm.due.expect("a rest is running");
    assert!(due > Instant::now() + REST / 2, "the rest starts over on every key");
    rest(&mut app);
    assert_eq!(warms(&mut rx), ["zzbb"]);
    assert!(app.warm.due.is_none());
  }

  #[test]
  fn a_word_tab_would_not_search_is_not_asked() {
    for typed in ["z", "/zzbbq", "@zzbbq", "say w!"] {
      let (mut app, mut rx) = app();
      type_in(&mut app, typed);
      rest(&mut app);
      assert!(warms(&mut rx).is_empty(), "{typed}");
    }
  }

  // an open cycle is tab's: the word under the caret is the pick, not something typed
  #[test]
  fn an_open_cycle_asks_nothing() {
    let (mut app, mut rx) = app();
    app.line.insert("say zzbbq");
    app.tab_complete(false);
    let _ = warms(&mut rx);
    app.warm.word = "".into();
    type_in(&mut app, "x");
    rest(&mut app);
    assert!(warms(&mut rx).is_empty());
  }

  // one ask out at a time: a rest that ends while one is out sends nothing, and the landing asks for the word the
  // rest ended on, once
  #[test]
  fn one_is_out_then_the_latest_word() {
    let (mut app, mut rx) = app();
    type_in(&mut app, "say zzbbq");
    rest(&mut app);
    assert_eq!(warms(&mut rx), ["zzbbq"]);
    type_in(&mut app, "x");
    type_in(&mut app, "y");
    rest(&mut app);
    assert!(warms(&mut rx).is_empty(), "one is out: nothing queues behind it");
    app.on_warmed(answer("zzbbq", Vec::new()));
    assert_eq!(warms(&mut rx), ["zzbbqxy"], "the word as it stands, not the one in between");
    // that landing: nothing is owed now
    app.on_warmed(answer("zzbbqxy", Vec::new()));
    assert!(warms(&mut rx).is_empty());
  }

  // a landing with no rest owed asks nothing (the next rest does), a rest on no word asks nothing, and an ask that
  // never lands does not hold the next rest forever
  #[test]
  fn a_dead_end_and_a_lost_ask() {
    let (mut app, mut rx) = app();
    type_in(&mut app, "say zzbbq");
    rest(&mut app);
    assert_eq!(warms(&mut rx), ["zzbbq"]);
    type_in(&mut app, " ");
    app.on_warmed(answer("zzbbq", Vec::new()));
    assert!(warms(&mut rx).is_empty(), "no rest was owed");
    rest(&mut app);
    assert!(warms(&mut rx).is_empty(), "no word under the caret");
    type_in(&mut app, "zzkek");
    rest(&mut app);
    assert_eq!(warms(&mut rx), ["zzkek"]);
    type_in(&mut app, "s");
    rest(&mut app);
    assert!(warms(&mut rx).is_empty());
    app.warm.out = Instant::now().checked_sub(LOST * 2);
    type_in(&mut app, "y");
    rest(&mut app);
    assert_eq!(warms(&mut rx), ["zzkeksy"], "an ask that never came back is given up on");
  }

  // an answer for a word typed past loads nothing
  #[test]
  fn an_answer_for_a_word_that_moved_on_loads_nothing() {
    let (mut app, mut rx) = app();
    type_in(&mut app, "say zzcat");
    rest(&mut app);
    let _ = warms(&mut rx);
    type_in(&mut app, "x");
    let _ = wanted(&mut app);
    let hits: Vec<_> = (0..9).map(|i| hit(&format!("zzcat{i}"), &format!("id{i}"))).collect();
    app.on_warmed(answer("zzcat", hits));
    assert!(wanted(&mut app).is_empty());
  }

  // the first five results start loading when the answer lands, at the url and size the chip will draw
  #[test]
  fn a_landed_answer_starts_its_first_five_pictures() {
    let (mut app, mut rx) = app();
    type_in(&mut app, "say zzcat");
    rest(&mut app);
    let _ = warms(&mut rx);
    let _ = wanted(&mut app);
    let hits: Vec<_> = (0..9).map(|i| hit(&format!("zzcat{i}"), &format!("id{i}"))).collect();
    app.on_warmed(answer("zzcat", hits));
    let w = wanted(&mut app);
    assert_eq!(w.len(), 5, "{w:?}");
    for (i, (id, url, h)) in w.iter().enumerate() {
      assert!(url.contains(&format!("/id{i}/")), "in the cycle's order: {w:?}");
      assert_eq!(*id, app.res.images.id(url, EMOTE_PX), "the chip's own picture");
      assert_eq!(*h, app.res.images.px(EMOTE_PX), "at the chip's size");
    }
  }

  // what you blocked is never fetched
  #[test]
  fn a_blocked_result_is_not_loaded() {
    let (mut app, mut rx) = app();
    type_in(&mut app, "say zzcat");
    rest(&mut app);
    let _ = warms(&mut rx);
    let hits: Vec<_> = (0..3).map(|i| hit(&format!("zzcat{i}"), &format!("id{i}"))).collect();
    app.res.blocked.block("zzcat1", &hits[1].url, Scope::Global);
    let _ = wanted(&mut app);
    app.on_warmed(answer("zzcat", hits));
    let w = wanted(&mut app);
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w.iter().all(|x| !x.1.contains("/id1/")));
  }

  // a word the net already holds the answer for, or can cut from a shorter whole one, is not asked: its pictures
  // start from what is held
  #[test]
  fn a_held_answer_sends_nothing_and_still_starts_its_pictures() {
    let rows: Vec<_> = (0..8)
      .map(|i| serde_json::json!({"id": format!("zzheld{i}"), "name": format!("zzhe{i}"), "cw_cats": []}))
      .collect();
    let v = serde_json::json!({"results": {"7tv": rows, "bttv": [], "ffz": []}, "merged": rows});
    crate::net::catalog::keep("zzh", &v, Instant::now());
    let (mut app, mut rx) = app();
    type_in(&mut app, "say zzhe");
    rest(&mut app);
    assert!(warms(&mut rx).is_empty(), "cut from the whole answer of zzh: nothing goes out");
    assert!(app.warm.out.is_none());
    let w = wanted(&mut app);
    assert_eq!(w.len(), 5, "{w:?}");
    assert!(w[0].1.contains("zzheld0"), "{w:?}");
  }

  // a word the keys changed puts its first five local candidates' pictures on the loader at the next frame, once,
  // through the lookup the chip uses
  #[test]
  fn local_candidates_warm_once_a_frame_through_the_chips_lookup() {
    let (mut app, mut rx) = app();
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(720, 480);
    let mut set: crate::emotes::Set = (0..8).map(|i| (format!("Zzfoo{i}").into(), room_emote(i))).collect();
    set.insert("Zzqux0".into(), room_emote(20));
    app.res.emotes.set(Some("fo_one"), Provider::SevenTv, set);
    app.redraw();
    while rx.try_recv().is_ok() {}
    let _ = wanted(&mut app);
    // three keys inside one frame
    type_in(&mut app, "say Zz");
    type_in(&mut app, "f");
    type_in(&mut app, "oo");
    assert!(wanted(&mut app).is_empty(), "nothing before the frame");
    let names: Vec<_> = app.candidates("Zzfoo", false).into_iter().take(5).map(|p| p.name).collect();
    assert_eq!(names.len(), 5);
    let expect: Vec<_> = names.iter().map(|n| app.box_url(n).expect("the chip draws it").to_string()).collect();
    app.redraw();
    let asked: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::Image(id, url, h) = c { Some((id, url.to_string(), h)) } else { None })
      .collect();
    let urls: Vec<_> = asked.iter().map(|a| a.1.clone()).collect();
    assert_eq!(urls, expect, "the first five, in tab's order");
    for (id, url, h) in &asked {
      assert_eq!(*id, app.res.images.id(url, EMOTE_PX));
      assert_eq!(*h, app.res.images.px(EMOTE_PX));
    }
    app.redraw();
    assert!(rx.try_recv().is_err(), "the next frame asks for nothing: the key's work was done");
    // a word that moves again, a frame later: asked once more
    type_in(&mut app, " Zzqux");
    app.redraw();
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|c| matches!(c, Cmd::Image(..))));
  }

  // a candidate that is blocked, or no emote, loads nothing
  #[test]
  fn nothing_hidden_is_warmed_locally() {
    let (mut app, _rx) = app();
    let set = (0..3).map(|i| (format!("Zzbar{i}").into(), room_emote(10 + i))).collect();
    app.res.emotes.set(Some("fo_one"), Provider::SevenTv, set);
    let url = app.box_url("Zzbar1");
    app.res.blocked.block("Zzbar1", &url.expect("drawn"), Scope::Global);
    let _ = wanted(&mut app);
    type_in(&mut app, "say Zzbar");
    app.warm_frame();
    let w = wanted(&mut app);
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w.iter().all(|x| !x.1.contains("zzroom0011")));
  }
}
