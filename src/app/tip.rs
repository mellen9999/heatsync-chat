// the emote hover popup: the pointer resting on an emote (in chat or the picker) opens it, and it
// closes when the pointer leaves, the chat scrolls or a key goes down. hover is only looked at when
// the pointer moves, so a still pointer costs nothing; only an animated emote ticks its frames
use std::time::{Duration, Instant};

use super::App;
use crate::emotes::block::Scope;
use crate::emotes::mods::Fx;
use crate::emotes::source::Hint;
use crate::model::picker::{Sec, Tab};
use crate::ui::canvas::Rect;
use crate::ui::chat_view::Layer;
use crate::ui::tip::{Chip, Tip};

// repaint ceiling for an animated emote, same as chat
const ANIM_MIN_MS: u32 = 33;

// an emote under the pointer: name, url, in your own set, where it was found (the source chip reads the pools
// from it), and the zero-width overlays stacked on it,
// and the modifier words on it, with what they do to each layer
type Cand = (Box<str>, Box<str>, bool, Hint, Vec<Layer>, Vec<Box<str>>, Vec<(u8, Fx)>, Option<&'static str>);

impl App {
  pub(super) fn tip_free(&self) -> bool {
    self.form.is_none() && self.screen.is_none() && self.overlay.is_none()
  }

  fn tip_target(&mut self) -> Option<Cand> {
    if !self.tip_free() {
      return None;
    }
    let (x, y) = self.pointer;
    if self.picker.is_some() {
      let g = self.picker_geo();
      let p = self.picker.as_ref().filter(|p| p.tab == Tab::Emotes)?;
      let it =
        g.grid.contains(x, y).then(|| p.cell_at(x - g.grid.x, y - g.grid.y, g.m)).flatten().and_then(|i| p.item(i))?;
      let hint = match it.sec {
        Sec::Mine => Hint::Found(Scope::Hs),
        Sec::Channel => Hint::Found(Scope::Channel),
        Sec::Global => Hint::Found(Scope::Global),
        Sec::Emoji => Hint::Emoji,
        _ => Hint::Unsaid,
      };
      let mine = it.sec == Sec::Mine;
      return Some((it.name.clone(), it.url.clone(), mine, hint, Vec::new(), Vec::new(), Vec::new(), None));
    }
    let hit = self.emote_under_pointer()?;
    let owned = self.owned(&hit);
    Some((hit.name, hit.url, owned, Hint::Found(hit.scope), hit.over, hit.mods, hit.fx, hit.hidden))
  }

  // the pointer moved: open, keep or close the popup
  pub(super) fn tip_hover(&mut self) {
    // a name outranks an emote beside it; a media tag sits apart from both
    if self.media_hover() || self.tag_hover() || self.peek_hover() || self.leg_hover() || self.mark_hover() {
      return;
    }
    let want = self.tip_target();
    match (want, &self.tip) {
      (None, None) => {}
      (None, Some(_)) => self.hide_tip(),
      (Some((n, u, _, _, over, mods, ..)), Some(t)) if t.is(&n, &u, &over, &mods) => {}
      (Some((n, _, _, _, _, _, _, Some(word))), _) => {
        self.hide_tip();
        self.tip = Some(Tip::hidden(&n, word, self.pointer));
        self.tip_repaint();
      }
      (Some((n, u, owned, hint, over, mods, fx, None)), _) => {
        self.hide_tip();
        let blocked = self.res.blocked.contains(&n, &u);
        // the pools say where it sits; read once per popup, never per pointer move
        let room = self.tabs.get(self.active).map_or("", |t| &t.view.channel);
        let src = self.res.emotes.source(room, &u, hint);
        self.tip = Some(Tip::new(&n, &u, owned, src, blocked, self.pointer, &over).with_mods(mods).with_fx(fx));
        self.tip_repaint();
      }
    }
  }

  // the pointer on a platform logo in a line: its name, in the card the chips use. true = it is on one
  fn mark_hover(&mut self) -> bool {
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    let name = (self.tip_free() && self.picker.is_none() && chat.contains(x, y))
      .then(|| self.tabs.get_mut(self.active).and_then(|t| t.view.mark_at(chat, x, y, &mut self.res)))
      .flatten();
    let Some(name) = name else { return false };
    if self.tip.as_ref().is_some_and(|t| t.is(name, "", &[], &[]) && t.says("")) {
      return true;
    }
    self.hide_tip();
    let mut t = Tip::hidden(name, "", self.pointer);
    t.chip = Chip::Bare;
    self.tip = Some(t);
    self.tip_repaint();
    true
  }

  // whatever sat under the popup repaints (the chat redraws whole while it is up; the picker once)
  pub(super) fn tip_repaint(&mut self) {
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    if let Some(p) = &mut self.picker {
      p.view.forget();
    }
    self.wake();
  }

  pub(super) fn hide_tip(&mut self) {
    self.tabcard_cancel();
    self.hide_peek();
    self.hide_tag_peek();
    self.hide_media_peek();
    if let Some(mut t) = self.tip.take() {
      t.release(&mut self.res);
      self.tip_next = None;
      self.tip_repaint();
    }
  }

  // painted last, over everything. also asks for the big picture the first time
  pub(super) fn draw_tip(&mut self) -> Option<Rect> {
    let bounds = self.chat_area();
    let t = self.tip.as_mut()?;
    // a card still waiting on its pictures draws nothing and wants no frame: the time it left from last frame goes
    let Some((r, ms)) = t.draw(&mut self.canvas, &mut self.res, bounds) else {
      self.tip_next = None;
      return None;
    };
    self.tip_next = ms.map(|ms| Instant::now() + Duration::from_millis(ms.max(ANIM_MIN_MS) as u64));
    Some(r)
  }
}
