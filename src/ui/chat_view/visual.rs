// visual mode (the ext's row-vim `v`): the line the stretch began on, the picked line as its other end, and the
// lines between painted as a text pick so the same copy path reads them. kept by seq, like the pick itself
use super::select::{Pick, Pt};
use super::{ChatView, Row};
use crate::model::message::Message;
use crate::ui::res::Res;

// the anchor line and the count typed so far (`5j`)
#[derive(Clone, Copy, Debug)]
pub(super) struct Visual {
  anchor: i64,
  count: u32,
}

impl ChatView {
  pub fn visual_on(&self) -> bool {
    self.visual.is_some()
  }

  // the picked line becomes the anchor; false with nothing picked
  pub fn visual_start(&mut self) -> bool {
    let Some(s) = self.selected else { return false };
    self.visual = Some(Visual { anchor: s, count: 0 });
    self.stale = true;
    true
  }

  // leave visual mode: the lines stay picked as one, the stretch goes
  pub fn visual_end(&mut self) {
    if self.visual.take().is_some() {
      self.pick = None;
      self.stale = true;
    }
  }

  // a digit of a count; 0 only after another digit
  pub fn visual_digit(&mut self, d: u32) -> bool {
    let Some(v) = &mut self.visual else { return false };
    if d == 0 && v.count == 0 {
      return false;
    }
    v.count = (v.count * 10 + d).min(9999);
    true
  }

  // the count typed (at least 1), spent
  pub fn visual_take(&mut self) -> i32 {
    self.visual.as_mut().map_or(1, |v| std::mem::take(&mut v.count).clamp(1, 9999) as i32)
  }

  // o: the cursor and the anchor trade places
  pub fn visual_swap(&mut self, res: &mut Res, view_h: i32) {
    let (Some(v), Some(s)) = (self.visual, self.selected) else { return };
    let Some(i) = self.index_of(v.anchor) else { return };
    self.visual = Some(Visual { anchor: s, count: 0 });
    self.selected = Some(v.anchor);
    self.reveal(i, res, view_h);
    self.visual_sync(res);
  }

  // repaint the stretch after the cursor moved: from the anchor to the picked line, whole lines
  pub fn visual_sync(&mut self, res: &mut Res) {
    let Some(v) = self.visual else { return };
    let Some(c) = self.selected.and_then(|s| self.index_of(s)) else { return };
    // the anchor line scrolled out of the ring: the cursor line is the anchor now
    let a = self.index_of(v.anchor).unwrap_or_else(|| {
      self.visual = Some(Visual { anchor: self.rows[c].seq, count: v.count });
      c
    });
    let (lo, hi) = (a.min(c), a.max(c));
    let end = self.laid(hi, res).text.len();
    let (first, last) = (self.rows[lo].seq, self.rows[hi].seq);
    let (from, to) = (Pt { seq: first, off: 0 }, Pt { seq: last, off: end });
    // the head is the cursor's end, so the stretch reads the same whichever way it was made
    self.pick = Some(if c >= a { Pick { anchor: from, head: to } } else { Pick { anchor: to, head: from } });
    self.stale = true;
  }

  // the lines of the stretch (a single line when no more was picked), oldest first. system lines are not lines
  pub fn visual_lines(&self) -> Vec<&Message> {
    let Some(c) = self.selected.and_then(|s| self.index_of(s)) else { return Vec::new() };
    let a = self.visual.and_then(|v| self.index_of(v.anchor)).unwrap_or(c);
    let shown = |r: &&Row| r.msg.kind.said() && !r.hidden();
    self.rows.iter().skip(a.min(c)).take(a.max(c) - a.min(c) + 1).filter(shown).map(|r| &r.msg).collect()
  }
}
