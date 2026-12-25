// text picked with the pointer across lines: where it starts and ends (a line and a byte of its laid-out text),
// the boxes drawn reversed, and the plain words it copies. the ends are kept by line, not by row on screen, so
// the pick holds while its rows scroll out of view and back
use super::layout::layout_row;
use super::{ChatView, Laid, MARK_W};
use crate::model::message::Message;
use crate::model::textsel;
use crate::ui::canvas::Rect;
use crate::ui::res::Res;
use crate::ui::theme;
use parley::editing::{Cursor, Selection};
use parley::{Affinity, PositionedLayoutItem};
use std::ops::Range;

// a spot in a line's laid-out text
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pt {
  pub seq: i64,
  pub off: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pick {
  pub anchor: Pt,
  pub head: Pt,
}

// the pick as rows and offsets, first to last: (row, byte) twice
pub(super) type Span = ((usize, usize), (usize, usize));

impl ChatView {
  pub(super) fn laid(&mut self, i: usize, res: &mut Res) -> Laid {
    let r = &self.rows[i];
    let w = self.lay_w(res);
    layout_row(res, &self.channel, &r.msg, r.look, w, opts!(self))
  }

  // the first and last visible row's index
  fn visible(&self) -> Option<(usize, usize)> {
    let shown = |r: &&super::Row| !r.hidden();
    let a = self.rows.iter().position(|r| shown(&r))?;
    let z = self.rows.iter().rposition(|r| shown(&r))?;
    Some((a, z))
  }

  // the spot in the text under (x, y). a pointer off the top of `area` is the start of its top line, off the
  // bottom the end of its bottom line, so a drag past the edge reaches the whole of the line there
  pub fn pt_at(&mut self, area: Rect, x: i32, y: i32, res: &mut Res) -> Option<Pt> {
    let (above, below) = (y < area.y, y >= area.bottom());
    let y = y.clamp(area.y, (area.bottom() - 1).max(area.y));
    let Some((i, top)) = self.row_at(area, y, res) else {
      // above the first row: a list shorter than its room
      let (a, _) = self.visible()?;
      return Some(Pt { seq: self.rows[a].seq, off: 0 });
    };
    let seq = self.rows[i].seq;
    if above || below {
      let off = if above { 0 } else { self.laid(i, res).text.len() };
      return Some(Pt { seq, off });
    }
    let laid = self.laid(i, res);
    let (lx, ly) = ((x - area.x - MARK_W) as f32 - theme::PAD_X, (y - top) as f32);
    let off = Cursor::from_point(&laid.layout, lx, ly).index().min(laid.text.len());
    Some(Pt { seq, off })
  }

  // a press that turned into a drag: the pick starts here. the whole-line pick (click, `v`) lets go
  pub fn pick_begin(&mut self, area: Rect, x: i32, y: i32, res: &mut Res) -> bool {
    let Some(p) = self.pt_at(area, x, y, res) else { return false };
    self.selected = None;
    self.pick = Some(Pick { anchor: p, head: p });
    self.stale = true;
    true
  }

  // the dragged end follows the pointer
  pub fn pick_to(&mut self, area: Rect, x: i32, y: i32, res: &mut Res) {
    let Some(p) = self.pt_at(area, x, y, res) else { return };
    if let Some(k) = &mut self.pick
      && k.head != p
    {
      k.head = p;
      self.stale = true;
    }
  }

  // a double click: the word under it
  pub fn pick_word(&mut self, area: Rect, x: i32, y: i32, res: &mut Res) -> bool {
    let Some(p) = self.pt_at(area, x, y, res) else { return false };
    let Some(i) = self.index_of(p.seq) else { return false };
    let w = textsel::word_at(&self.laid(i, res).text, p.off);
    self.selected = None;
    self.pick = Some(Pick { anchor: Pt { seq: p.seq, off: w.start }, head: Pt { seq: p.seq, off: w.end } });
    self.stale = true;
    true
  }

  // a triple click: the whole line
  pub fn pick_row(&mut self, area: Rect, x: i32, y: i32, res: &mut Res) -> bool {
    let Some(p) = self.pt_at(area, x, y, res) else { return false };
    let Some(i) = self.index_of(p.seq) else { return false };
    let end = self.laid(i, res).text.len();
    self.selected = None;
    self.pick = Some(Pick { anchor: Pt { seq: p.seq, off: 0 }, head: Pt { seq: p.seq, off: end } });
    self.stale = true;
    true
  }

  // let the pick go; true when there was one
  pub fn pick_clear(&mut self) -> bool {
    let had = self.pick.take().is_some();
    self.stale |= had;
    had
  }

  // something is picked: its ends differ and both lines are still here
  pub fn picked(&self) -> bool {
    self.span().is_some()
  }

  // the pick, first to last, as rows. None when nothing is picked or a line it ran to is gone
  pub(super) fn span(&self) -> Option<Span> {
    let k = self.pick?;
    let (a, b) = (self.index_of(k.anchor.seq)?, self.index_of(k.head.seq)?);
    let (lo, hi) = if (a, k.anchor.off) <= (b, k.head.off) {
      ((a, k.anchor.off), (b, k.head.off))
    } else {
      ((b, k.head.off), (a, k.anchor.off))
    };
    (lo != hi).then_some((lo, hi))
  }

  // the line under y: Some(true) when the pick runs through it, Some(false) when it does not, None with no pick
  // or no line there
  pub fn picked_at(&mut self, area: Rect, y: i32, res: &mut Res) -> Option<bool> {
    let (lo, hi) = self.span()?;
    let (i, _) = self.row_at(area, y, res)?;
    Some((lo.0..=hi.0).contains(&i))
  }

  // the words the pick copies: each line's picked stretch, a line a line
  pub fn pick_text(&mut self, res: &mut Res) -> Option<String> {
    let (lo, hi) = self.span()?;
    let mut lines = Vec::new();
    for i in lo.0..=hi.0 {
      if self.rows[i].hidden() {
        continue;
      }
      let laid = self.laid(i, res);
      let (a, z) = (if i == lo.0 { lo.1 } else { 0 }, if i == hi.0 { hi.1 } else { laid.text.len() });
      let t = line_words(&self.rows[i].msg, &laid, a..z);
      if !t.is_empty() {
        lines.push(t);
      }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
  }
}

// what the stretch `r` of a laid-out line copies. the whole of a said line is what the hover copy button copies
// (its reply line first); less than that is the words as drawn, each emote as its name
pub(super) fn line_words(m: &Message, laid: &Laid, r: Range<usize>) -> String {
  let text = &*laid.text;
  let r = r.start.min(text.len())..r.end.min(text.len());
  if r.is_empty() {
    return String::new();
  }
  if r == (0..text.len()) && m.kind.said() {
    let reply = text.get(laid.hdr.clone()).filter(|h| !h.is_empty());
    let line = textsel::line_text(m);
    return textsel::clean(&match reply {
      Some(h) => format!("{h}\n{line}"),
      None => line,
    });
  }
  // the emotes standing in the stretch: where each sits, and the words it was written as
  let mut named: Vec<(usize, String)> = laid
    .at
    .iter()
    .filter(|&&(i, _)| r.start <= i && (i < r.end || (i == r.end && r.end == text.len())))
    .filter_map(|&(i, id)| {
      let b = laid.boxes.get(id as usize)?;
      let word = |(a, z): (u32, u32)| m.body.get(a as usize..z as usize).filter(|w| !w.is_empty());
      // the emoji under the stack, then its words in the order typed
      let mut names: Vec<&str> = b.glyph.as_deref().map(|g| word(b.glyph_word).unwrap_or(g)).into_iter().collect();
      let mut words = vec![b.word];
      words.extend(b.zw_words.iter().chain(&b.over_words));
      words.sort_unstable();
      words.dedup();
      names.extend(words.into_iter().filter_map(word));
      (!names.is_empty()).then(|| (i, names.join(" ")))
    })
    .collect();
  named.sort_by_key(|n| n.0);
  let (mut out, mut at) = (String::new(), r.start);
  for (i, name) in named {
    out.push_str(text.get(at..i).unwrap_or(""));
    out.push_str(&name);
    at = i;
  }
  out.push_str(text.get(at..r.end).unwrap_or(""));
  textsel::clean(&out)
}

// the boxes of the stretch `r` of a laid-out line: its text and each emote in it, in layout coordinates
pub(super) fn boxes(laid: &Laid, r: Range<usize>) -> Vec<[f32; 4]> {
  let sel = Selection::new(
    Cursor::from_byte_index(&laid.layout, r.start, Affinity::Downstream),
    Cursor::from_byte_index(&laid.layout, r.end, Affinity::Upstream),
  );
  let mut out: Vec<[f32; 4]> =
    sel.geometry(&laid.layout).iter().map(|(q, _)| [q.x0 as f32, q.y0 as f32, q.x1 as f32, q.y1 as f32]).collect();
  // a picture at the start or the end of a line has no letter beside it for the text's boxes to carry it
  let ids: Vec<u64> = laid
    .at
    .iter()
    .filter(|&&(i, _)| r.start <= i && (i < r.end || (i == r.end && r.end == laid.text.len())))
    .map(|&(_, id)| id)
    .collect();
  if !ids.is_empty() {
    for line in laid.layout.lines() {
      let m = line.metrics();
      for it in line.items() {
        if let PositionedLayoutItem::InlineBox(b) = it
          && ids.contains(&b.id)
        {
          out.push([b.x, m.block_min_coord, b.x + b.width, m.block_max_coord]);
        }
      }
    }
  }
  out
}
