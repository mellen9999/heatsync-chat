// tab-complete's catalog search, started while the word is typed instead of when tab lands: after a rest in
// typing, the word under the caret is asked of the catalogs (the same word, to the same route, tab would send;
// `net::catalog::warm` keeps the answer), so the first tab finds it in hand. and the pictures of the next few
// candidates start loading as the cycle steps, so each tab after the first draws at once
use std::time::{Duration, Instant};

use super::{App, Mode};
use crate::model::catalog;
use crate::model::complete::MIN_WORD;
use crate::net::Cmd;
use crate::ui::res::EMOTE_PX;

// the pause in typing before the word is asked: every key restarts it, so a burst sends nothing
const REST: Duration = Duration::from_millis(250);
// candidates ahead of the one shown whose pictures are loaded before the press that shows them
const AHEAD: usize = 5;

impl App {
  // after a key in the box: the rest starts over (a cycle open, or the box not being typed in, is checked when it ends)
  pub(super) fn warm_arm(&mut self) {
    self.warm_due = Some(Instant::now() + REST);
  }

  // the rest is over: ask for the word under the caret, when tab would search it
  pub(super) fn warm_tick(&mut self) {
    self.warm_due = None;
    if self.complete.is_some() || self.mode == Mode::Normal {
      return;
    }
    let r = self.line.word_around();
    let word = &self.line.text[r.clone()];
    let slash = r.start == 0 && word.starts_with('/');
    let q = word.strip_prefix(':').unwrap_or(word);
    if slash || word.chars().count() < MIN_WORD || !catalog::eligible(q) {
      return;
    }
    self.net.send(Cmd::CatalogWarm(q.into()));
  }

  // load the pictures of the next candidates now: the box draws a stepped-onto candidate at the size it asks
  // for here, so the press finds it decoded
  pub(super) fn prefetch_ahead(&mut self) {
    let Some(c) = &self.complete else { return };
    let n = c.matches.len();
    let from = if c.at == usize::MAX { 0 } else { c.at + 1 };
    let names: Vec<(Box<str>, Option<Box<str>>)> = (from..n.min(from + AHEAD))
      .map(|i| (c.matches[i].name.clone(), c.matches[i].pic.as_ref().map(|r| r.url.clone())))
      .collect();
    for (name, url) in names {
      let Some(url) = url.or_else(|| self.box_url(&name)) else { continue };
      let id = self.res.images.id(&url, EMOTE_PX);
      self.res.images.want(id);
    }
  }
}

#[cfg(test)]
mod tests {
  use crate::app::App;
  use crate::model::catalog::Page;
  use crate::net::{Cmd, Net};

  fn warms(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::CatalogWarm(q) = c { Some(q.to_string()) } else { None })
      .collect()
  }

  fn hit(name: &str, id: &str) -> crate::model::catalog::Hit {
    crate::model::catalog::Hit {
      name: name.into(),
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      source: crate::model::catalog::Source::SevenTv,
      zero_width: false,
    }
  }

  // a key starts the rest and sends nothing; when it is over the word under the caret is asked, once
  #[test]
  fn typing_asks_the_word_after_a_rest_and_not_on_the_key() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.line.insert("say zzbbq");
    app.warm_arm();
    assert!(warms(&mut rx).is_empty(), "nothing is asked on the key");
    assert!(app.warm_due.is_some(), "a rest is running");
    app.warm_tick();
    assert_eq!(warms(&mut rx), ["zzbbq"]);
    assert!(app.warm_due.is_none());
  }

  #[test]
  fn a_word_tab_would_not_search_is_not_asked() {
    for typed in ["z", "/zzbbq", "@zzbbq", "say w!"] {
      let (net, mut rx) = Net::tap();
      let mut app = App::new(net, vec!["forsen".into()], false);
      app.line.insert(typed);
      app.warm_arm();
      app.warm_tick();
      assert!(warms(&mut rx).is_empty(), "{typed}");
    }
  }

  // an open cycle is tab's: the word under the caret is the pick, not something typed
  #[test]
  fn an_open_cycle_asks_nothing() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.line.insert("say zzbbq");
    app.tab_complete(false);
    let _ = warms(&mut rx);
    app.warm_arm();
    app.warm_tick();
    assert!(warms(&mut rx).is_empty());
  }

  // the first five candidates after the one shown are asked of the loader once the catalog lands, so
  // each tab draws a picture that is already there
  #[test]
  fn the_next_five_pictures_load_before_the_press_that_shows_them() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.line.insert("say zzcat");
    app.tab_complete(false);
    let epoch = app.complete.as_ref().unwrap().remote.as_ref().unwrap().epoch;
    let hits: Vec<_> = (0..9).map(|i| hit(&format!("zzcat{i}"), &format!("id{i}"))).collect();
    let _ = app.res.images.take_wanted();
    app.on_catalog(epoch, Some(Page { hits, more: false }), None, None);
    let want: Vec<String> = app.res.images.take_wanted().into_iter().map(|w| w.1.to_string()).collect();
    assert_eq!(want.len(), 5, "{want:?}");
    assert!(want[0].contains("id1"), "the one after the shown first: {want:?}");
    app.tab_complete(false);
    let again: Vec<String> = app.res.images.take_wanted().into_iter().map(|w| w.1.to_string()).collect();
    assert_eq!(again.len(), 1, "one more comes into the window, the rest are already asked: {again:?}");
  }
}
