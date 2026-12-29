// the card a channel tab shows when the pointer rests on it (the site's tab live card, 350ms dwell): each live channel
// the tab reads with its picture, title, category, viewers and uptime. nothing is asked until the card comes up, and
// then at most once a leg a minute (model/tabcard.rs); a click, a key or a scroll sends it away until the pointer
// has left the tab. the pictures are the registry's own (fetched and decoded off this thread, a few kept)
use std::time::Instant;

use super::App;
use crate::i18n::{f, t};
use crate::images::{ImgId, NO_IMG};
use crate::model::message::Platform;
use crate::model::tabcard::{self, Cache, Dwell, Info, LegIn, Lru, MAX_THUMBS};
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::ui::canvas::Rect;
use crate::ui::tabcard::{self as view, Words};
use crate::util::time::now_ms;

// the picture's box, in logical px: the 320x180 preview at half
const THUMB_W: u16 = 160;
const THUMB_H: u16 = 90;
// a tab reads a handful of channels; the card asks for no more than this
const MAX_LEGS: usize = 8;

pub(super) struct TabCard {
  dwell: Dwell,
  cache: Cache,
  // the pictures held decoded, newest last; one pushed out is let go
  thumbs: Lru<Box<str>, ImgId>,
  // the pointer when the card came up: it keeps still while the pointer stays on the tab
  at: (i32, i32),
}

impl Default for TabCard {
  fn default() -> Self {
    TabCard { dwell: Dwell::default(), cache: Cache::default(), thumbs: Lru::new(MAX_THUMBS), at: (0, 0) }
  }
}

impl App {
  // the tab at this place in the bar, if it gets a card: a chat tab that reads at least one channel
  fn card_tab(&self, at: Option<usize>) -> Option<usize> {
    let i = *self.bar_map.get(at?)?;
    let t = self.tabs.get(i)?;
    (t.kind == Kind::Chat && !t.sources.is_empty()).then_some(i)
  }

  // the pointer is over this place in the bar (or over none)
  pub(super) fn tabcard_over(&mut self) {
    let tab = if self.tip_free() { self.card_tab(self.hover.tab) } else { None };
    let was = self.tabcard.dwell.shown();
    self.tabcard.dwell.over(tab, Instant::now());
    if was.is_some() && self.tabcard.dwell.shown() != was {
      self.tip_repaint();
    }
    self.wake();
  }

  // the pointer left the window
  pub(super) fn tabcard_left(&mut self) {
    self.tabcard.dwell.over(None, Instant::now());
    self.tip_repaint();
  }

  // a click, a key, a scroll, a tab switch: the card goes and stays gone until the pointer has left the tab
  pub(super) fn tabcard_cancel(&mut self) {
    let was = self.tabcard.dwell.shown();
    self.tabcard.dwell.cancel(Instant::now());
    if was.is_some() {
      self.tip_repaint();
    }
  }

  pub(super) fn tabcard_due(&self) -> Option<Instant> {
    self.tabcard.dwell.due()
  }

  // the pointer rested long enough: the card comes up, and asks for what it holds too old
  pub(super) fn tabcard_tick(&mut self, now: Instant) {
    if !self.tabcard.dwell.tick(now) {
      return;
    }
    let Some(tab) = self.tabcard.dwell.shown().and_then(|i| self.tabs.get(i)) else { return };
    let legs: Vec<(Platform, Box<str>)> = tab.sources.iter().take(MAX_LEGS).cloned().collect();
    let ask: Vec<_> = legs.into_iter().filter(|(p, k)| self.tabcard.cache.want(*p, k, now)).collect();
    if !ask.is_empty() {
      self.net.send(Cmd::TabCard(ask));
    }
    self.tabcard.at = self.pointer;
    self.tip_repaint();
  }

  // one channel's answer
  pub(super) fn on_tab_card(&mut self, p: Platform, key: &str, info: Option<Info>) {
    self.tabcard.cache.put(p, key, info, Instant::now());
    if self.tabcard.dwell.shown().is_some() {
      self.tip_repaint();
    }
  }

  // a live block's picture: its registry id, the newest of a few
  fn thumb_id(&mut self, url: &str) -> ImgId {
    if let Some(id) = self.tabcard.thumbs.get(&url.into()) {
      return id;
    }
    let max_w = self.res.images.px(THUMB_W) + 1;
    let id = self.res.images.id_popup(url, THUMB_H, max_w);
    if id != NO_IMG {
      for gone in self.tabcard.thumbs.put(url.into(), id) {
        self.res.images.release(gone);
      }
    }
    id
  }

  // painted over the chat with the other popups
  pub(super) fn draw_tab_card(&mut self) -> Option<Rect> {
    let i = self.tabcard.dwell.shown().filter(|_| self.tip_free())?;
    let tab = self.tabs.get(i)?;
    let (name, sources) = (tab.bar_name().to_owned(), tab.sources.clone());
    let legs: Vec<LegIn> = sources.iter().take(MAX_LEGS).map(|(p, k)| LegIn { platform: *p, key: k }).collect();
    let following = &self.following;
    let since = |p: Platform, k: &str| following.since(p, k);
    let watching = |n: &str| f("app.omni.watching", &[("n", n)]);
    let card = tabcard::build(&name, &legs, &self.tabcard.cache, &since, now_ms(), &watching);
    // each live block's picture: asked for only now, when a card that shows it is up
    let ids: Vec<Option<ImgId>> = card.live.iter().map(|b| b.thumb.as_deref().map(|u| self.thumb_id(u))).collect();
    let side = (self.res.images.px(THUMB_W) as i32, self.res.images.px(THUMB_H) as i32);
    let words = Words { offline: t("app.status.offline"), none: t("app.peek.no_answer") };
    let bounds = self.chat_area();
    let crate::ui::res::Res { text, images, .. } = &mut self.res;
    Some(view::draw(&mut self.canvas, text, images, bounds, self.tabcard.at, &card, &ids, side, &words))
  }
}
