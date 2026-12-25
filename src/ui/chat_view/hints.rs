// hint mode (the ext's row-vim `f`): the places on the shown lines a press does something, as points in the
// window: a name, a person named in the words, a link, an emote. the app labels them and presses the one typed
use super::layout::layout_row;
use super::select::boxes;
use super::{ChatView, MARK_W};
use crate::model::filter;
use crate::ui::canvas::Rect;
use crate::ui::res::Res;
use crate::ui::theme;
use parley::PositionedLayoutItem;
use std::ops::Range;

// the most places one screen labels: two letters from the alphabet
pub const MAX: usize = 26 * 26;

impl ChatView {
  // the shown lines' pressable places, newest first, top to bottom on a line: (line seq, place in the line, x, y).
  // a place keeps its (seq, place) while the lines move, so the letters can follow it
  pub fn hint_spots(&mut self, area: Rect, res: &mut Res) -> Vec<(i64, usize, i32, i32)> {
    let mut out = Vec::new();
    let mut bottom = self.edge(area, res);
    for i in (0..self.rows.len()).rev() {
      if bottom <= area.y || out.len() >= MAX {
        break;
      }
      let top = bottom - self.height_at(i, res);
      let at = bottom;
      bottom = top;
      if top >= area.bottom() || at <= area.y {
        continue;
      }
      let (m, look) = (&self.rows[i].msg, self.rows[i].look);
      if !m.kind.said() || look & filter::MUTED != 0 {
        continue;
      }
      let w = self.lay_w(res);
      let laid = layout_row(res, &self.channel, m, look, w, opts!(self));
      let (ox, oy) = ((area.x + MARK_W) as f32 + theme::PAD_X, top as f32);
      let mut ranges: Vec<Range<usize>> = Vec::new();
      if !laid.nick.is_empty() {
        ranges.push(laid.nick.clone());
      }
      ranges.extend(laid.mentions.iter().map(|n| n.range.clone()));
      let mut seen = Vec::new();
      for (r, k) in &laid.link_runs {
        if !seen.contains(k) {
          seen.push(*k);
          ranges.push(r.clone());
        }
      }
      let mut here: Vec<(f32, f32)> = Vec::new();
      for r in ranges {
        if let Some(b) = boxes(&laid, r).first() {
          here.push((ox + b[0] + 1.0, oy + (b[1] + b[3]) / 2.0));
        }
      }
      for line in laid.layout.lines() {
        for it in line.items() {
          if let PositionedLayoutItem::InlineBox(b) = it
            && laid.boxes.get(b.id as usize).is_some()
          {
            here.push((ox + b.x + b.width / 2.0, oy + b.y + b.height / 2.0));
          }
        }
      }
      here.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
      here.dedup_by(|a, b| (a.0 - b.0).abs() < 2.0 && (a.1 - b.1).abs() < 2.0);
      let seq = self.rows[i].seq;
      out.extend(
        here
          .into_iter()
          .enumerate()
          .map(|(k, (x, y))| (seq, k, x as i32, y as i32))
          .filter(|&(.., x, y)| x >= area.x && x < area.right() && y >= area.y && y < area.bottom()),
      );
    }
    out.truncate(MAX);
    out
  }
}
