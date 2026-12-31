// the message box under the chat: where it sends ([T]/[K]/[Y] on merged tabs), the text, a bar
// cursor while typing, a block cursor in vi normal mode. an empty box shows a dim hint. wraps up to MAX_LINES, growing upward.
// chip words (picked emotes) are drawn as the emote itself, overlays stacked on their base, like the ext's input preview
use std::ops::Range;

use parley::editing::{Cursor, Selection};
use parley::{Affinity, PositionedLayoutItem};

use super::canvas::{Canvas, Rect};
use super::chat_view::{blit_fx, blit_layer, emoji_glyph};
use super::logo::Logo;
use super::mode_label::{self, Seg};
use super::text::{Ink, Span, Text, TextLayout, strut, strut_px};
use super::theme;
use crate::emotes::mods::Fx;
use crate::i18n::t;
use crate::images::logo;
use crate::images::{Images, ImgId};
use crate::model::line::{Line, next_break};
use crate::model::mark::Mark;
use crate::model::message::Platform;
use crate::model::vi::Mode;

const MAX_LINES: usize = 4;
const CURSOR_W: i32 = 2;
// the id of the first line's invisible floor (a chip's id is its index in the line)
const FLOOR: u64 = u64::MAX;
// the id of a channel chip's logo box is this plus the chip's place (a draft emote's id is below it)
const LEG_BOX: u64 = 1 << 40;
// the ids of the two blank boxes that centre a chip's face in the row's one chip width (left, right)
const LEG_PAD: [u64; 2] = [1 << 41, 1 << 42];
// a chip's boxes in the line: its logo (when it wears one), then the blank box before its face and the one after
type LegBoxes = [Option<u64>; 3];

// a channel chip: its letters (`[T2]`), whether a send reaches it, whether it is struck, and its platform with the
// channel's number (0 = the only one of its platform). twitch and kick wear their logo in place of the letters;
// youtube keeps its letter here: its icon is drawn only where it can link to a video, and a chip is not a link
pub type LegChip = (String, bool, bool, (Platform, u8));

fn logo_of(p: Platform) -> Option<Mark> {
  Some(Mark::from(p)).filter(|m| matches!(m, Mark::Twitch | Mark::Kick))
}

// a chip's face as it lays out: the logo and the number after it, or its letters
fn leg_face(text: &mut Text, label: &str, p: Platform, n: u8) -> f32 {
  match logo_of(p) {
    Some(mk) => logo_px(text, mk).0 as f32 + if n > 0 { text.width(&n.to_string()) } else { 0.0 },
    None => text.width(label),
  }
}

// a chip logo's size: the badge height at this text size, and its own width at that height
fn logo_px(text: &Text, mk: Mark) -> (u32, u32) {
  logo::box_px(text.font_px / theme::FONT_PX, mk)
}

// one emote drawn in the box: the line bytes it stands for (a base and the overlays stacked on it), its layers, its size
pub struct Chip {
  pub range: Range<usize>,
  // an emoji the overlays sit on (drawn under them), when the stack's base is one
  pub glyph: Option<Box<str>>,
  pub layers: Vec<ImgId>,
  // emoji drawn on top (`🌐0`), each after that many of the layers
  pub over: Vec<(u8, Box<str>)>,
  pub w: u32,
  pub h: u32,
  // the modifier words folded into the stack, by layer: drawn as the change they make, moving on the clock
  pub fx: Vec<(u8, Fx)>,
}

pub struct Bar<'a> {
  pub line: &'a Line,
  pub mode: Mode,
  // e.g. ("[K] ", GREEN) when the tab merges platforms
  // the tag before the line, in pieces each with its own ink (a trailing space is not inked)
  pub target: &'a [(&'a str, u32)],
  pub hint: &'a str,
  // the hint is a few things to try (`a · b · c`): whole groups drop, the one before the last first, until it is two
  // lines. never cut; the first group stays, and so do the last `n` (the log in at the end). None: not that kind of hint
  pub groups: Option<usize>,
  // the hint is a key hint (`a · b · c`): whole groups drop to keep it on one line, the first and last stay
  pub keys: bool,
  // the hint's color: dim, or red/yellow when the room won't let you chat
  pub hint_ink: u32,
  // the first `link` bytes of the hint are a button (underlined; reversed while the pointer is on it)
  pub link: usize,
  pub link_on: bool,
  // replying to @nick: shown dim before the text
  pub reply: Option<&'a str>,
  // the hint already says whom the reply is to and where (a tab that reads several channels): an empty box shows
  // it in place of the `↪@nick` prefix, which comes back with the first letter
  pub reply_hint: bool,
  // a chip per channel when the tab reads several of a platform, after the tag: lit (reversed) when a send reaches
  // it, dim when not; the third is true when the account cannot send on its platform (struck through, same size)
  pub legs: &'a [LegChip],
  // the chip the pointer is on: reversed like a lit one
  pub hot_leg: Option<usize>,
  // editing your own post: shown dim before its words
  pub edit: bool,
  // the keys are elsewhere (the filter bar, a form, a screen, the tour card): no cursor here
  pub blur: bool,
  // uncommitted input-method text, drawn underlined at the cursor, and its caret (byte offset)
  pub preedit: &'a str,
  pub preedit_caret: usize,
  // the picker is open or the pointer is on the button: drawn reversed
  pub picker_on: bool,
  // the upload button: an upload is running, the path prompt is open or the pointer is on it
  pub upload_on: bool,
  pub logo: &'a Logo,
  // vi mode line (empty with vi keys off) and the half-typed command
  pub label: &'a [Seg],
  pub showcmd: &'a str,
  // the line's chip words, in order, not overlapping
  pub chips: &'a [Chip],
  // the bar is never shorter than a line holding a picture this tall (`EMOTE_PX` at this scale)
  pub emote: u32,
  // animated emotes play (the animate emotes setting, as the chat rows read it); off holds each on its first frame
  pub play: bool,
  // byte in the line where the text grows past what the platform takes: from there on it draws red (ext
  // .hl-over). the line's length when it fits
  pub over: usize,
  // the n/limit counter near the cap: its words and ink (yellow close to it, red past it)
  pub count: Option<(&'a str, u32)>,
  // the picked bytes of the line (model::linesel): drawn reversed
  pub sel: Option<Range<usize>>,
}

// the left gutter: wide enough for the widest short label, so the typed text never moves
fn gutter(text: &mut Text, b: &Bar) -> f32 {
  if b.label.is_empty() {
    return 0.0;
  }
  let w = mode_label::widest_px(text);
  // a long label (select hint) only shows over an empty box, so it may outgrow the gutter
  let w = if b.line.text.is_empty() {
    text.layout(&mode_label::text(b.label), &[], &[], f32::MAX).full_width().max(w)
  } else {
    w
  };
  w + text.line_px * 0.5
}

// the counter's width and the gap after it, 0 when there is none: the text keeps clear of it
fn count_w(text: &mut Text, b: &Bar) -> f32 {
  b.count.map_or(0.0, |(t, _)| text.layout(t, &[], &[], f32::MAX).full_width() + theme::PAD_X)
}

// the heatsync logo button at the right end of the first row (`row` = that row's height): a square as tall as the
// row, so it fills the box (ext #hs-mc-emote-btn)
pub fn button(area: Rect, row: i32) -> Rect {
  Rect::new(area.right() - row, area.y, row, row.min(area.h))
}

// the upload plus, just left of the logo
pub fn upload_button(area: Rect, row: i32) -> Rect {
  let b = button(area, row);
  Rect::new(b.x - b.w, b.y, b.w, b.h)
}

struct Laid {
  l: TextLayout,
  // byte index in the layout string where the typed text starts
  at: usize,
  // preedit range in the layout string
  pre: Range<usize>,
  // the typed text's plain runs: (line bytes, where they start in the layout string)
  runs: Vec<(Range<usize>, usize)>,
  // the channel chips: their bytes in the layout string, whether a send reaches each, and whether it is struck
  // (the chip's logo box, when it wears one)
  legs: Vec<(Range<usize>, bool, bool, LegBoxes)>,
}

// where a chip sits in layout coordinates: its text, and its boxes (logo and the blanks that centre it) stretched to
// the line it is on, so the white of a lit chip runs the whole row
fn leg_boxes(l: &TextLayout, r: &Range<usize>, ids: LegBoxes) -> Vec<[f32; 4]> {
  let mut out = Vec::with_capacity(2);
  if !r.is_empty() {
    let sel = Selection::new(
      Cursor::from_byte_index(l, r.start, Affinity::Downstream),
      Cursor::from_byte_index(l, r.end, Affinity::Upstream),
    );
    out.extend(sel.geometry(l).iter().map(|(q, _)| [q.x0 as f32, q.y0 as f32, q.x1 as f32, q.y1 as f32]));
  }
  for (x, y, w, h) in ids.into_iter().flatten().filter_map(|id| box_of(l, id)) {
    let (top, bot) = line_span(l, y + h / 2.0);
    out.push([x, top, x + w, bot]);
  }
  out
}

// a chip's rect in window pixels: all of it, text and logo (empty when it is not laid out)
fn leg_rect(l: &TextLayout, r: &Range<usize>, ids: LegBoxes, ox: f32, oy: f32) -> Rect {
  let boxes = leg_boxes(l, r, ids);
  let at = |f: fn(&[f32; 4]) -> f32, pick: fn(f32, f32) -> f32| boxes.iter().map(f).reduce(pick);
  let (Some(x0), Some(y0), Some(x1), Some(y1)) =
    (at(|q| q[0], f32::min), at(|q| q[1], f32::min), at(|q| q[2], f32::max), at(|q| q[3], f32::max))
  else {
    return Rect::new(0, 0, 0, 0);
  };
  Rect::new((ox + x0) as i32, (oy + y0) as i32, (x1 - x0).ceil() as i32, (y1 - y0).ceil() as i32)
}

// where a line's text sits on its first line (its baseline): what stands beside the typed text lines up on it
fn base(l: &TextLayout) -> f32 {
  l.lines().next().map_or(0.0, |ln| ln.metrics().baseline)
}

// an empty box shows the dim hint in place of text
fn hinting(b: &Bar) -> bool {
  b.line.text.is_empty() && b.preedit.is_empty() && !b.hint.is_empty() && (b.reply.is_none() || b.reply_hint) && !b.edit
}

// the hint's button, in bytes: only a whole piece of the hint counts
fn link_len(b: &Bar) -> usize {
  if b.hint.is_char_boundary(b.link) { b.link.min(b.hint.len()) } else { 0 }
}

// where a byte range of the laid-out text landed, in window pixels (the lines it covers, as one box)
fn span_rect(l: &TextLayout, range: Range<usize>, ox: f32, oy: f32) -> Option<Rect> {
  let sel = Selection::new(
    Cursor::from_byte_index(l, range.start, Affinity::Downstream),
    Cursor::from_byte_index(l, range.end, Affinity::Upstream),
  );
  let boxes = sel.geometry(l);
  let x0 = boxes.iter().map(|(r, _)| r.x0).reduce(f64::min)?;
  let y0 = boxes.iter().map(|(r, _)| r.y0).reduce(f64::min)?;
  let x1 = boxes.iter().map(|(r, _)| r.x1).reduce(f64::max)?;
  let y1 = boxes.iter().map(|(r, _)| r.y1).reduce(f64::max)?;
  Some(Rect::new((ox as f64 + x0) as i32, (oy as f64 + y0) as i32, (x1 - x0).ceil() as i32, (y1 - y0).ceil() as i32))
}

fn layout(text: &mut Text, b: &Bar, width: i32) -> Laid {
  let cmd = if b.label.is_empty() { 0.0 } else { text.full_label_width("00000") };
  let room =
    width as f32 - 2.0 * theme::PAD_X - 2.0 * text.row(b.emote) as f32 - gutter(text, b) - cmd - count_w(text, b);
  let mut s = String::new();
  let mut spans = Vec::with_capacity(2);
  for (tag, ink) in b.target {
    let a = s.len();
    s.push_str(tag);
    spans.push(Span { range: a..a + tag.trim_end().len(), ink: Ink(*ink), bold: true });
  }
  // the first line is never shorter than a line holding an emote, whatever is in it: the channel chips' white sits
  // on that line, so they are one size with a bare draft, an emote, a wrapped line or a hint
  let mut boxes = vec![strut(FLOOR, 0, 0, strut_px(b.emote))];
  let mut legs = Vec::with_capacity(b.legs.len());
  // every chip is as wide as the widest face (a twitch glitch is thinner than [Y]): the whole pixel the widest takes
  // plus half, so each rect rounds up to the same width whatever the float dust, and a face sits in the middle
  let faces: Vec<f32> = b.legs.iter().map(|(label, _, _, (p, n))| leg_face(text, label, *p, *n)).collect();
  let wide = faces.iter().copied().fold(0.0f32, f32::max);
  let wide = if wide > 0.0 { wide.ceil() + 0.5 } else { 0.0 };
  for (k, (label, on, struck, (p, n))) in b.legs.iter().enumerate() {
    let lit = *on || b.hot_leg == Some(k);
    let a = s.len();
    let ink = Ink(if lit { theme::fg() } else { theme::dim() });
    let gap = (wide - faces[k]).max(0.0);
    let blank = |id: u64, w: f32| {
      let mut bx = strut(id, a, 0, 1);
      bx.width = w;
      bx
    };
    let mut ids: LegBoxes = [None; 3];
    ids[1] = Some(LEG_PAD[0] + k as u64);
    boxes.push(blank(LEG_PAD[0] + k as u64, gap / 2.0));
    // the logo is a box in the line, its number (if the tab reads several channels of the platform) text after it
    if let Some(mk) = logo_of(*p) {
      let (w, h) = logo_px(text, mk);
      let id = LEG_BOX + k as u64;
      boxes.push(strut(id, a, w, h));
      ids[0] = Some(id);
      if *n > 0 {
        s.push_str(&n.to_string());
      }
    } else {
      s.push_str(label);
    }
    // lit is reverse video (below); the weight never changes, so the text does not move when a chip flips
    if s.len() > a {
      spans.push(Span { range: a..s.len(), ink, bold: false });
    }
    ids[2] = Some(LEG_PAD[1] + k as u64);
    boxes.push(blank(LEG_PAD[1] + k as u64, gap - gap / 2.0));
    boxes.last_mut().unwrap().index = s.len();
    legs.push((a..s.len(), lit, *struck, ids));
    s.push(' ');
  }
  if b.edit {
    let a = s.len();
    s.push_str(t("ui.input.editing"));
    spans.push(Span { range: a..s.len(), ink: Ink(theme::dim()), bold: false });
  }
  if let Some(nick) = b.reply.filter(|_| !hinting(b)) {
    let a = s.len();
    s.push_str(theme::REPLY_MARK);
    s.push('@');
    s.push_str(nick);
    s.push(' ');
    spans.push(Span { range: a..s.len(), ink: Ink(theme::dim()), bold: false });
  }
  let at = s.len();
  let mut pre = 0..0;
  let mut runs = Vec::new();
  if hinting(b) {
    if b.keys {
      s.push_str(&text.elide_keys(b.hint, room as i32));
    } else if let Some(tail) = b.groups {
      s.push_str(&text.drop_groups(b.hint, room as i32, 2, tail));
    } else {
      s.push_str(b.hint);
    }
    let lead = at + link_len(b);
    if lead > at {
      spans.push(Span { range: at..lead, ink: Ink(theme::fg()), bold: false });
    }
    spans.push(Span { range: lead..s.len(), ink: Ink(b.hint_ink), bold: false });
  } else {
    let (t, cur) = (&b.line.text, b.line.cursor);
    // the composition goes in at the cursor: before a chip it starts, after one it ends or sits in
    let mut pending = !b.preedit.is_empty();
    let put_pre = |s: &mut String, pre: &mut Range<usize>| {
      *pre = s.len()..s.len() + b.preedit.len();
      s.push_str(b.preedit);
    };
    let mut plain = |s: &mut String, pre: &mut Range<usize>, r: Range<usize>, pending: &mut bool| {
      let split = *pending && r.start <= cur && cur <= r.end;
      let cut = if split { cur } else { r.end };
      runs.push((r.start..cut, s.len()));
      s.push_str(&t[r.start..cut]);
      if split {
        put_pre(s, pre);
        *pending = false;
        runs.push((cut..r.end, s.len()));
        s.push_str(&t[cut..r.end]);
      }
    };
    let mut i = 0;
    for (k, c) in b.chips.iter().enumerate() {
      plain(&mut s, &mut pre, i..c.range.start, &mut pending);
      // a stretched stack never outgrows the box: it is drawn shrunk to the room (the caret stays in view)
      let fit = room.max(1.0) as u32;
      boxes.push(strut(k as u64, s.len(), c.w.min(fit), c.h.min(fit)));
      if pending && c.range.start < cur && cur <= c.range.end {
        put_pre(&mut s, &mut pre);
        pending = false;
      }
      i = c.range.end;
    }
    plain(&mut s, &mut pre, i..t.len(), &mut pending);
    for (r, at) in runs.iter().filter(|(r, _)| r.end > b.over) {
      let from = at + r.start.max(b.over) - r.start;
      spans.push(Span { range: from..at + r.len(), ink: Ink(theme::red()), bold: false });
    }
  }
  Laid { l: text.layout_memo(&s, &spans, &boxes, room), at, pre, runs, legs }
}

// the boxes of a picked stretch of the line, in layout coordinates: the text between, and each emote inside it
fn sel_boxes(b: &Bar, g: &Laid) -> Vec<[f32; 4]> {
  // a channel chip a send reaches is drawn reversed: the same white-behind-black as a picked stretch
  let mut lit: Vec<[f32; 4]> = Vec::new();
  for (r, _, _, ids) in g.legs.iter().filter(|(_, on, ..)| *on) {
    lit.extend(leg_boxes(&g.l, r, *ids));
  }
  let Some(r) = b.sel.as_ref().filter(|r| !r.is_empty() && !hinting(b)) else { return lit };
  let at =
    |byte: usize| g.runs.iter().find(|(r, _)| (r.start..=r.end).contains(&byte)).map(|(r, o)| o + byte - r.start);
  let (Some(a), Some(z)) = (at(r.start), at(r.end)) else { return lit };
  let sel = Selection::new(
    Cursor::from_byte_index(&g.l, a, Affinity::Downstream),
    Cursor::from_byte_index(&g.l, z, Affinity::Upstream),
  );
  let mut out = lit;
  out.extend(sel.geometry(&g.l).iter().map(|(q, _)| [q.x0 as f32, q.y0 as f32, q.x1 as f32, q.y1 as f32]));
  // an emote at the very end has no letter after it for the text's boxes to carry it
  for (k, _) in b.chips.iter().enumerate().filter(|(_, c)| r.start <= c.range.start && c.range.end <= r.end) {
    if let Some((x, y, w, h)) = chip_box(&g.l, k) {
      let (top, bot) = line_span(&g.l, y + h / 2.0);
      out.push([x, top, x + w, bot]);
    }
  }
  out
}

// where the text was drawn, to turn a click into a cursor
pub struct Hit {
  // the hint's button, when it is showing
  pub link: Option<Rect>,
  // each channel chip, in order
  pub legs: Vec<Rect>,
  l: TextLayout,
  ox: f32,
  oy: f32,
  at: usize,
  runs: Vec<(Range<usize>, usize)>,
  chips: Vec<Range<usize>>,
  len: usize,
}

impl Hit {
  // the picture at a layout point: which chip, its left edge and its width
  fn over_chip(&self, lx: f32, ly: f32) -> Option<(usize, f32, f32)> {
    (0..self.chips.len()).find_map(|k| {
      let (bx, by, bw, bh) = chip_box(&self.l, k)?;
      ((bx..bx + bw).contains(&lx) && (by..by + bh).contains(&ly)).then_some((k, bx, bw))
    })
  }

  // the emote stack under the pointer: its bytes in the line
  pub fn chip_at(&self, x: i32, y: i32) -> Option<Range<usize>> {
    self.over_chip(x as f32 - self.ox, y as f32 - self.oy).map(|(k, ..)| self.chips[k].clone())
  }

  // the line byte nearest a click: a picture's nearer side, else between the letters
  pub fn byte_at(&self, x: i32, y: i32) -> usize {
    let (lx, ly) = (x as f32 - self.ox, y as f32 - self.oy);
    if let Some((k, bx, bw)) = self.over_chip(lx, ly) {
      let r = &self.chips[k];
      return if lx < bx + bw / 2.0 { r.start } else { r.end };
    }
    let i = Cursor::from_point(&self.l, lx, ly).index();
    if i < self.at {
      return 0;
    }
    self.runs.iter().find(|(r, o)| (*o..=o + r.len()).contains(&i)).map_or(self.len, |(r, o)| r.start + i - o)
  }
}

// a chip's spot in the layout: x, y, w, h
fn chip_box(l: &TextLayout, k: usize) -> Option<(f32, f32, f32, f32)> {
  box_of(l, k as u64)
}

// the inline box numbered `id`: where it sits and how big
fn box_of(l: &TextLayout, id: u64) -> Option<(f32, f32, f32, f32)> {
  l.lines().flat_map(|ln| ln.items().collect::<Vec<_>>()).find_map(|it| match it {
    PositionedLayoutItem::InlineBox(b) if b.id == id => Some((b.x, b.y, b.width, b.height)),
    _ => None,
  })
}

// the line around layout height `y`: its top and bottom
fn line_span(l: &TextLayout, y: f32) -> (f32, f32) {
  let mut last = (0.0, 0.0);
  for ln in l.lines() {
    let m = ln.metrics();
    last = (m.block_min_coord, m.block_max_coord);
    if y < m.block_max_coord {
      break;
    }
  }
  last
}

// the baseline of the line around layout height `y`
fn line_base(l: &TextLayout, y: f32) -> f32 {
  let mut last = 0.0;
  for ln in l.lines() {
    let m = ln.metrics();
    last = m.baseline;
    if y < m.block_max_coord {
      break;
    }
  }
  last
}

// where the caret sits (layout coordinates: x, top, bottom), and the chip it rests on in normal mode
fn caret(b: &Bar, g: &Laid, plain: (f32, f32)) -> (f32, f32, f32, Option<usize>) {
  // on text the caret is a plain line tall, standing on the line's baseline, whatever the line holds (the first line
  // is a whole row, and an emote makes a line taller): it never changes size when one lands
  let at_byte = |i: usize| {
    let c = Cursor::from_byte_index(&g.l, i, Affinity::Downstream).geometry(&g.l, CURSOR_W as f32);
    let top = line_base(&g.l, ((c.y0 + c.y1) / 2.0) as f32) - plain.0;
    (c.x0 as f32, top, top + plain.1, None)
  };
  if !g.pre.is_empty() {
    return at_byte(g.pre.start + b.preedit_caret.min(b.preedit.len()));
  }
  let cur = b.line.cursor;
  for (k, c) in b.chips.iter().enumerate() {
    let side = if c.range.start == cur {
      Some(false)
    } else if c.range.start < cur && cur <= c.range.end {
      Some(true)
    } else {
      None
    };
    if let Some(after) = side
      && let Some((x, y, w, h)) = chip_box(&g.l, k)
    {
      let (top, bot) = line_span(&g.l, y + h / 2.0);
      return (if after { x + w } else { x }, top, bot, (!after).then_some(k));
    }
  }
  let i = g.runs.iter().find(|(r, _)| r.contains(&cur) || r.end == cur).map_or(g.at, |(r, o)| o + cur - r.start);
  at_byte(i)
}

// pixel height the bar wants at this width (one line minimum)
pub fn height(text: &mut Text, b: &Bar, width: i32) -> i32 {
  let l = layout(text, b, width).l;
  let cap = l.lines().nth(MAX_LINES - 1).map_or(l.height(), |ln| ln.metrics().block_max_coord);
  (l.height().min(cap).ceil() as i32).max(text.row(b.emote))
}

// composition underline (vt320 underline attr): one row under every line the range spans
pub fn underline(c: &mut Canvas, l: &TextLayout, range: std::ops::Range<usize>, ox: f32, oy: f32, clip: Rect) {
  underline_in(c, l, range, ox, oy, clip, theme::fg())
}

// the same in `ink` (a reversed row draws black on its white)
pub fn underline_in(
  c: &mut Canvas,
  l: &TextLayout,
  range: std::ops::Range<usize>,
  ox: f32,
  oy: f32,
  clip: Rect,
  ink: u32,
) {
  if range.is_empty() {
    return;
  }
  let sel = Selection::new(
    Cursor::from_byte_index(l, range.start, Affinity::Downstream),
    Cursor::from_byte_index(l, range.end, Affinity::Upstream),
  );
  for (r, _) in sel.geometry(l) {
    let u = Rect::new((ox as f64 + r.x0) as i32, (oy as f64 + r.y1) as i32 - 1, (r.x1 - r.x0).ceil() as i32, 1);
    c.fill(u.intersect(clip), ink);
  }
}

// returns the caret rect (window px) so the input method can park its candidate window there, when an
// animated chip next changes frame (ms), and where the typed text landed (for clicks)
pub fn draw(c: &mut Canvas, text: &mut Text, images: &mut Images, area: Rect, b: &Bar) -> (Rect, Option<u32>, Hit) {
  c.fill(area, theme::bg());
  let g = layout(text, b, area.w);
  let l = &g.l;
  let (cx, cy0, cy1, on_chip) = caret(b, &g, text.plain());
  // keep the cursor's line visible when the text is taller than the bar
  let overflow = (l.height() - area.h as f32).max(0.0);
  let shift = (cy1 - area.h as f32).clamp(0.0, overflow);
  let gut = gutter(text, b);
  let row = text.row(b.emote);
  // the first line is a whole row (the floor), so this is 0 unless the area is taller than its text
  let pad = ((area.h as f32 - l.height()) / 2.0).max(0.0).floor();
  let (ox, oy) = (area.x as f32 + theme::PAD_X + gut, area.y as f32 + pad - shift);
  let (x, y, h) = ((ox + cx) as i32, (oy + cy0) as i32, (cy1 - cy0) as i32);
  let x = if hinting(b) { x - theme::HINT_CARET_BACK } else { x };
  // normal mode on a chip: the emote sits on the reversed block
  if b.mode == Mode::Normal
    && let Some((_, _, bw, _)) = on_chip.and_then(|k| chip_box(l, k))
  {
    c.fill(Rect::new(x, y, bw.ceil() as i32, h).intersect(area), theme::fg());
  }
  let mut next: Option<u32> = None;
  // the channel chips' logos: inside the exe, asked for here, drawn over their boxes below
  let logos: Vec<(u64, ImgId)> = b
    .legs
    .iter()
    .enumerate()
    .filter_map(|(k, leg)| {
      let url = logo_of(leg.3.0).and_then(logo::url)?;
      Some((LEG_BOX + k as u64, images.id(url, logo::LOGO_PX)))
    })
    .collect();
  let (now, k) = (images.clock_ms(), images.scale());
  let mut layers = |c: &mut Canvas, chip: &Chip, rect: Rect, which: std::ops::Range<usize>| {
    for (n, &id) in chip.layers.iter().enumerate().filter(|(n, _)| which.contains(n)) {
      let Some((f, w, h, flip)) = images.frame_with(id, b.play) else { continue };
      match chip.fx.iter().find(|x| x.0 as usize == n) {
        Some((_, fx)) => blit_fx(c, &f.rgba, (w, h), fx, rect, area, (now, b.play, k), &mut next),
        None => blit_layer(c, &f.rgba, (w, h), (w as i32, h as i32), rect, area),
      }
      if let Some(ms) = flip {
        next = Some(next.map_or(ms, |n| n.min(ms)));
      }
    }
  };
  // a stack on an emoji needs the text drawer, busy inside its own walk: drawn right after
  let mut on_emoji = Vec::new();
  text.sel = sel_boxes(b, &g);
  text.draw(l, c, ox, oy, area, |c, pb| {
    let Some(chip) = b.chips.get(pb.id as usize) else { return };
    let rect = Rect::new(pb.x.round() as i32, pb.y.round() as i32, pb.width.round() as i32, pb.height.round() as i32);
    if chip.glyph.is_some() || !chip.over.is_empty() {
      on_emoji.push((chip, rect));
      return;
    }
    layers(c, chip, rect, 0..chip.layers.len());
  });
  text.sel.clear();
  for (chip, rect) in on_emoji {
    if let Some(g) = &chip.glyph {
      emoji_glyph(c, text, rect, g, area);
    }
    let mut done = 0;
    for (at, g) in &chip.over {
      let at = usize::from(*at).min(chip.layers.len());
      layers(c, chip, rect, done..at);
      emoji_glyph(c, text, rect, g, area);
      done = at;
    }
    layers(c, chip, rect, done..chip.layers.len());
  }
  for (id, img) in logos {
    let (Some((x, y, w, h)), Some((f, pw, ph, _))) = (box_of(l, id), images.frame(img)) else { continue };
    let rect = Rect::new((ox + x).round() as i32, (oy + y).round() as i32, w.round() as i32, h.round() as i32);
    blit_layer(c, &f.rgba, (pw, ph), (rect.w, rect.h), rect, area);
  }
  // the hint's button: underlined, reversed while the pointer is on it
  let link = (hinting(b) && link_len(b) > 0).then(|| span_rect(l, g.at..g.at + link_len(b), ox, oy)).flatten();
  if let Some(r) = link.filter(|r| !r.intersect(area).is_empty()) {
    let clip = r.intersect(area);
    if b.link_on {
      let s = &b.hint[..link_len(b)];
      let black = text.layout(s, &[Span { range: 0..s.len(), ink: Ink(theme::bg()), bold: false }], &[], f32::MAX);
      c.fill(clip, theme::fg());
      text.draw(&black, c, r.x as f32, r.y as f32, clip, |_, _| {});
    } else {
      c.fill(Rect::new(r.x, r.bottom() - 1, r.w, 1).intersect(area), theme::fg());
    }
  }
  if !b.label.is_empty() {
    let s = mode_label::text(b.label);
    let ll = text.layout(&s, &mode_label::spans(b.label), &[], f32::MAX);
    text.draw(&ll, c, area.x as f32 + theme::PAD_X, area.y as f32 + pad + base(l) - base(&ll), area, |_, _| {});
  }
  // the counter sits just left of the buttons (ext #hs-mc-charcount), the half-typed command left of it
  let cw = count_w(text, b);
  if let Some((t, ink)) = b.count {
    let cl = text.layout(t, &[Span { range: 0..t.len(), ink: Ink(ink), bold: false }], &[], f32::MAX);
    let x = upload_button(area, row).x as f32 - cw;
    text.draw(&cl, c, x, area.y as f32 + pad + base(l) - base(&cl), area, |_, _| {});
  }
  if !b.showcmd.is_empty() {
    let sl =
      text.layout(b.showcmd, &[Span { range: 0..b.showcmd.len(), ink: Ink(theme::dim()), bold: false }], &[], f32::MAX);
    let x = upload_button(area, row).x as f32 - sl.full_width() - theme::PAD_X - cw;
    text.draw(&sl, c, x, area.y as f32 + pad + base(l) - base(&sl), area, |_, _| {});
  }
  underline(c, l, g.pre.clone(), ox, oy, area);
  // a chip of a platform this account cannot send on: struck through (black on a lit chip's white, dim on the rest)
  for (r, lit, _, ids) in g.legs.iter().filter(|(_, _, struck, _)| *struck) {
    let q = leg_rect(l, r, *ids, ox, oy);
    let ink = if *lit { theme::bg() } else { theme::dim() };
    c.fill(Rect::new(q.x, q.y + q.h / 2, q.w, 1).intersect(area), ink);
  }
  // an empty box draws no caret (nothing typed, nothing composing): it comes back on the first character, a paste or a
  // restored draft. its place is still returned above, for the input method and for where the first letter lands
  let empty = b.line.text.is_empty() && b.preedit.is_empty();
  match b.mode {
    _ if b.blur || empty => {}
    Mode::Insert => {
      let r = Rect::new(x, y, CURSOR_W, h).intersect(area);
      if !r.is_empty() {
        c.fill(r, theme::fg());
      }
    }
    // on a chip the block is drawn under it; over the hint, the mode line says normal
    Mode::Normal if on_chip.is_some() || hinting(b) => {}
    Mode::Normal => {
      // reversed block on the char (or whole emoji) under the cursor; a one-char-wide box at the end
      let cur = b.line.cursor;
      let ch = Some(&b.line.text[cur..next_break(&b.line.text, cur)]).filter(|g| !g.is_empty());
      let em = text.layout("0", &[], &[], 1000.0).full_width();
      let here = g.runs.iter().find(|(r, _)| r.contains(&cur)).map(|(r, o)| o + cur - r.start);
      let w = match (ch, here) {
        (Some(ch), Some(i)) => {
          let nx = Cursor::from_byte_index(l, i + ch.len(), Affinity::Downstream).geometry(l, CURSOR_W as f32);
          if nx.y0 as f32 == cy0 && nx.x0 as f32 > cx { nx.x0 as f32 - cx } else { em }
        }
        _ => em,
      };
      let r = Rect::new(x, y, w.ceil() as i32, h).intersect(area);
      if !r.is_empty() {
        c.fill(r, theme::fg());
        if let Some(s) = ch.filter(|g| !g.trim().is_empty()) {
          let span = Span { range: 0..s.len(), ink: Ink(theme::bg()), bold: false };
          let gl = text.layout(s, &[span], &[], 1000.0);
          text.draw(&gl, c, x as f32, y as f32, r, |_, _| {});
        }
      }
    }
  }
  let btn = button(area, row);
  let (bg, art) = if b.picker_on { (theme::fg(), &b.logo.black) } else { (theme::bg(), &b.logo.color) };
  c.fill(btn, bg);
  if let Some((d, f)) = art.as_ref().and_then(|d| Some((d, d.frames.first()?))) {
    let (w, h) = (d.w as i32, d.h as i32);
    c.rgba(btn.x + (btn.w - w) / 2, btn.y + (btn.h - h) / 2, w, h, &f.rgba, btn);
  }
  let up = upload_button(area, row);
  let (bg, fg) = if b.upload_on { (theme::fg(), theme::bg()) } else { (theme::bg(), theme::fg()) };
  c.fill(up, bg);
  // a big bold plus (the ext's image icon is an svg; glyphs only here), drawn square from two bars
  // 64% of the button (23px of 36): the middle of the old desktop (27) and ext (19-20) plus, one size in every app
  let arm = (row * 16 / 25).max(5) | 1;
  let bar = (arm / 5).max(2) | 1;
  let (cx, cy) = (up.x + up.w / 2, up.y + up.h / 2);
  c.fill(Rect::new(cx - arm / 2, cy - bar / 2, arm, bar), fg);
  c.fill(Rect::new(cx - bar / 2, cy - arm / 2, bar, arm), fg);
  let chips = b.chips.iter().map(|c| c.range.clone()).collect();
  let legs = g.legs.iter().map(|(r, _, _, ids)| leg_rect(&g.l, r, *ids, ox, oy)).collect();
  let hit = Hit { link, legs, l: g.l, ox, oy, at: g.at, runs: g.runs, chips, len: b.line.text.len() };
  (Rect::new(x, y, CURSOR_W, h), next, hit)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn bar<'a>(line: &'a Line, logo: &'a Logo, count: Option<(&'a str, u32)>) -> Bar<'a> {
    Bar {
      line,
      mode: Mode::Insert,
      target: &[],
      hint: "",
      groups: None,
      keys: false,
      hint_ink: theme::dim(),
      link: 0,
      link_on: false,
      reply: None,
      reply_hint: false,
      legs: &[],
      hot_leg: None,
      edit: false,
      blur: false,
      preedit: "",
      preedit_caret: 0,
      picker_on: false,
      upload_on: false,
      logo,
      label: &[],
      showcmd: "",
      chips: &[],
      emote: 32,
      play: true,
      sel: None,
      over: usize::MAX,
      count,
    }
  }

  fn typed(n: usize) -> Line {
    let mut l = Line::default();
    l.set_text("w".repeat(n));
    l.cursor = l.text.len();
    l
  }

  fn inked(c: &Canvas, r: Rect, ink: u32) -> usize {
    (r.y..r.bottom())
      .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
      .filter(|&(x, y)| Canvas::shade(c.px[(y * c.w + x) as usize], ink))
      .count()
  }

  // "no channels" read "ho channels": at the text's origin the caret filled the n's left edge
  #[test]
  fn over_a_hint_the_caret_stands_clear_of_the_first_letter() {
    let mut t = Text::new(1.0);
    let logo = Logo::new(0);
    let area = Rect::new(0, 0, 400, 40);
    let mut imgs = Images::new(1.0);
    let drawn = |c: &Canvas, r: Rect, blank: u32| {
      (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .filter(|&(x, y)| c.px[(y * c.w + x) as usize] != blank)
        .count()
    };
    for hint in ["no channels", "channel name", "log in", "mmm"] {
      let line = Line::default();
      let mut b = bar(&line, &logo, None);
      b.hint = hint;
      let mut c = Canvas::new(400, 40);
      let (caret, _, _) = draw(&mut c, &mut t, &mut imgs, area, &b);
      assert!(caret.x >= 1, "{hint}: the caret's place is still inside the box");
      let blank = c.px[(caret.y * c.w + caret.x - 1) as usize];
      assert_eq!(drawn(&c, caret, blank), 0, "{hint}: an empty box draws no caret");
      let after = Rect::new(caret.right(), caret.y, 1, caret.h);
      assert_eq!(drawn(&c, after, blank), 0, "{hint}: an empty column between the caret and the first letter");
      let ink = Rect::new(caret.right() + 1, caret.y, 12, caret.h);
      assert!(drawn(&c, ink, blank) > 0, "{hint}: and the hint starts right after it");
    }
    // typed text keeps the caret on the letter's own edge: nothing moves when the first key lands
    let mut line = typed(1);
    line.cursor = 0;
    let mut c = Canvas::new(400, 40);
    let (at_start, _, _) = draw(&mut c, &mut t, &mut imgs, area, &bar(&line, &logo, None));
    assert_eq!(at_start.x, theme::PAD_X as i32, "typed text: the caret is at the text's origin");
  }

  // nothing typed, no caret: an empty box shows none in either mode, with or without a hint; the first character, a
  // paste or a restored draft brings it back, on the letter's own edge, and the caret's place never moves
  #[test]
  fn an_empty_box_draws_no_caret_and_the_first_character_brings_it_back() {
    let mut t = Text::new(1.0);
    let logo = Logo::new(0);
    let mut imgs = Images::new(1.0);
    let area = Rect::new(0, 0, 400, 40);
    for mode in [Mode::Insert, Mode::Normal] {
      for hint in ["", "message"] {
        let empty = Line::default();
        let mut b = bar(&empty, &logo, None);
        (b.mode, b.hint) = (mode, hint);
        let mut c = Canvas::new(400, 40);
        let (place, _, _) = draw(&mut c, &mut t, &mut imgs, area, &b);
        assert_eq!(inked(&c, place, theme::fg()), 0, "{mode:?} {hint:?}: no caret in an empty box");
        assert!(!place.is_empty(), "{mode:?} {hint:?}: its place is still given");
        // typed (a key, a paste or a restored draft all arrive as text in the line): the caret is drawn
        let mut line = typed(3);
        line.cursor = line.text.len();
        let mut b = bar(&line, &logo, None);
        b.mode = mode;
        let mut c = Canvas::new(400, 40);
        let (place, _, _) = draw(&mut c, &mut t, &mut imgs, area, &b);
        assert!(inked(&c, place, theme::fg()) > 0, "{mode:?}: a caret once there is text");
      }
    }
    // the caret's place does not jump when the first character lands
    let mut c = Canvas::new(400, 40);
    let empty = Line::default();
    let (before, _, _) = draw(&mut c, &mut t, &mut imgs, area, &bar(&empty, &logo, None));
    let mut one = typed(1);
    one.cursor = 0;
    let (start, _, _) = draw(&mut c, &mut t, &mut imgs, area, &bar(&one, &logo, None));
    assert_eq!((before.x, before.y), (start.x, start.y), "the caret stands where the first letter starts");
  }

  // what you type is what is sent: a chip is chat's picture at chat's height, and the bar holds it whole
  #[test]
  fn a_chip_is_as_tall_as_a_chat_emote_and_the_bar_never_cuts_it() {
    for scale in [1.0f32, 1.5, 2.0] {
      let mut t = Text::new(scale);
      let logo = Logo::new(0);
      let mut imgs = Images::new(scale);
      let h = imgs.px(crate::ui::res::EMOTE_PX);
      let line = typed(5);
      let chips = [Chip { range: 0..5, glyph: None, layers: Vec::new(), over: Vec::new(), w: h, h, fx: Vec::new() }];
      let empty = Line::default();
      let mut e = bar(&empty, &logo, None);
      e.emote = h;
      let mut b = bar(&line, &logo, None);
      (b.chips, b.emote) = (&chips, h);
      let (rest, held) = (height(&mut t, &e, 400), height(&mut t, &b, 400));
      assert_eq!(rest, held, "x{scale}: nothing moves when the emote lands");
      assert!(rest as u32 >= h, "x{scale}: a whole emote fits");
      let area = Rect::new(0, 200 - held, 400, held);
      let mut c = Canvas::new(400, 200);
      let (_, _, hit) = draw(&mut c, &mut t, &mut imgs, area, &b);
      let (_, y, _, drawn) = chip_box(&hit.l, 0).expect("the chip is laid out");
      assert_eq!(drawn as u32, h, "x{scale}: the chat's emote height");
      let top = hit.oy + y;
      assert!(top >= area.y as f32 && top + drawn <= area.bottom() as f32, "x{scale}: whole inside the bar");
    }
  }

  // the white behind [T]/[K]/[Y] and the two buttons are one fixed size: the row of a line holding a 32px emote
  // (+ its air), whatever the draft holds, whichever leg is picked, at any zoom. it used to be the line's own height:
  // 20px on a bare draft, the emote's on a line with one
  #[test]
  fn the_channel_chips_and_buttons_are_one_size_whatever_is_typed() {
    // words until the draft first wraps: two lines
    let two_lines = |t: &mut Text, h: u32, w: i32| {
      let logo = Logo::new(0);
      let row = t.row(h);
      let mut s = String::new();
      while {
        s.push_str("word ");
        let mut line = Line::default();
        line.set_text(s.clone());
        line.cursor = line.text.len();
        let mut b = bar(&line, &logo, None);
        b.emote = h;
        height(t, &b, w) <= row
      } {}
      s
    };
    for scale in [1.0f32, 1.5, 2.0] {
      let mut t = Text::new(scale);
      let mut imgs = Images::new(scale);
      let logo = Logo::new(0);
      let h = imgs.px(crate::ui::res::EMOTE_PX);
      let row = t.row(h);
      assert!(row as u32 >= strut_px(h), "x{scale}: the row holds the emote and its air ({row}px)");
      let chip = [Chip { range: 0..5, glyph: None, layers: Vec::new(), over: Vec::new(), w: h, h, fx: Vec::new() }];
      let draft = [
        ("empty", String::new(), false),
        ("text", "hello".to_string(), false),
        ("emote", "w".repeat(5), true),
        ("two lines", two_lines(&mut t, h, (360.0 * scale) as i32), false),
      ];
      // (width of the white, its height, its top) of each chip, per case
      let mut first: Option<Vec<(i32, i32, i32)>> = None;
      for pick in
        [(true, false, false), (false, true, false), (false, false, true), (true, true, true), (false, false, false)]
      {
        let legs = [
          ("[T]".to_string(), pick.0, false, (Platform::Twitch, 0)),
          ("[K]".to_string(), pick.1, false, (Platform::Kick, 0)),
          ("[Y]".to_string(), pick.2, false, (Platform::Youtube, 0)),
        ];
        for (name, text, emote) in &draft {
          let mut line = Line::default();
          line.set_text(text.clone());
          line.cursor = line.text.len();
          let mut b = bar(&line, &logo, None);
          b.legs = &legs;
          b.emote = h;
          if *emote {
            b.chips = &chip;
          }
          let w = (360.0 * scale) as i32;
          let ht = height(&mut t, &b, w);
          if *name != "two lines" {
            assert_eq!(ht, row, "x{scale} {name}: one line is exactly one row");
          } else {
            assert!(
              ht > row && ht <= row + 3 * t.line_px.ceil() as i32 + 3,
              "x{scale} {name}: a wrapped draft grows by lines"
            );
          }
          let area = Rect::new(0, 300 - ht, w, ht);
          let mut c = Canvas::new(w, 300);
          let (_, _, hit) = draw(&mut c, &mut t, &mut imgs, area, &b);
          let rects: Vec<_> = hit.legs.iter().map(|r| (r.w, r.h, r.y - area.y)).collect();
          println!(
            "x{scale} {name} {pick:?}: box {ht}px, chips (w,h,top) {rects:?}, buttons {}x{}",
            button(area, row).w,
            button(area, row).h
          );
          assert_eq!(rects.len(), 3, "x{scale} {name}: a chip per leg");
          for (i, (_, hh, y)) in rects.iter().enumerate() {
            assert_eq!((*hh, *y), (row, 0), "x{scale} {name} leg {i} {pick:?}: the chip is the whole first row");
          }
          // the lit chips are really white there, top to bottom
          for (i, r) in hit.legs.iter().enumerate().filter(|(i, _)| [pick.0, pick.1, pick.2][*i]) {
            let (px, py) = (r.x + 1, r.y + 1);
            let (px2, py2) = (r.x + 1, r.bottom() - 2);
            let white = |x: i32, y: i32| c.px[(y * c.w + x) as usize] == theme::fg();
            assert!(
              white(px, py) && white(px2, py2),
              "x{scale} {name} leg {i}: white from the top to the bottom of the row"
            );
          }
          // the buttons fill the same row, square
          for r in [button(area, row), upload_button(area, row)] {
            assert_eq!((r.w, r.h, r.y), (row, row, area.y), "x{scale} {name}: a button is the row, square");
          }
          // widths and heights never depend on the draft or which leg is picked
          match &first {
            None => first = Some(rects),
            Some(f) => {
              assert_eq!(&rects, f, "x{scale} {name} {pick:?}: the chips are the size they are with an empty draft")
            }
          }
        }
      }
    }
  }

  // what the plus and the mark fill of their button, read off the drawn pixels: most of it, the same either way
  #[test]
  fn the_plus_is_the_middle_size_and_the_mark_fills_most_of_its_button() {
    for scale in [1.0f32, 1.5, 2.0] {
      let mut t = Text::new(scale);
      let mut imgs = Images::new(scale);
      let h = imgs.px(crate::ui::res::EMOTE_PX);
      let row = t.row(h);
      let logo = Logo::new(crate::ui::logo::px(row));
      let line = Line::default();
      let mut b = bar(&line, &logo, None);
      b.emote = h;
      let area = Rect::new(0, 100, 400, height(&mut t, &b, 400));
      let mut c = Canvas::new(400, 300);
      draw(&mut c, &mut t, &mut imgs, area, &b);
      // the box of what is not the button's own black, inside the button
      let ink = |r: Rect| {
        let drawn = |x: i32, y: i32| c.px[(y * c.w + x) as usize] != theme::bg();
        let ys: Vec<i32> = (r.y..r.bottom()).filter(|&y| (r.x..r.right()).any(|x| drawn(x, y))).collect();
        let xs: Vec<i32> = (r.x..r.right()).filter(|&x| (r.y..r.bottom()).any(|y| drawn(x, y))).collect();
        (ys.last().unwrap() - ys[0] + 1, xs.last().unwrap() - xs[0] + 1)
      };
      for (name, r, band) in [("plus", upload_button(area, row), 0.6..=0.68), ("mark", button(area, row), 0.7..=0.82)] {
        let (ih, iw) = ink(r);
        let (fh, fw) = (ih as f32 / r.h as f32, iw as f32 / r.w as f32);
        println!("x{scale} {name}: ink {iw}x{ih} in {}x{} = {:.0}% x {:.0}%", r.w, r.h, fw * 100.0, fh * 100.0);
        assert!(band.contains(&fh) && band.contains(&fw), "x{scale} {name}: fills {fw:.2} x {fh:.2} of its button");
      }
    }
  }

  // the three chips are one width: twitch's glitch is thinner than kick's K and [Y]'s letters, and each face sits in
  // the middle of the one width at its own shape and height. a numbered chip and a struck one keep their look
  #[test]
  fn the_channel_chips_are_one_width_and_each_logo_keeps_its_shape() {
    for scale in [1.0f32, 1.5, 2.0] {
      let mut t = Text::new(scale);
      let mut imgs = Images::new(scale);
      let logo_set = Logo::new(0);
      let line = Line::default();
      let w = (400.0 * scale) as i32;
      let area = Rect::new(0, 0, w, (60.0 * scale) as i32);
      for (name, legs) in [
        (
          "plain",
          [
            ("[T]".to_string(), true, false, (Platform::Twitch, 0)),
            ("[K]".to_string(), false, false, (Platform::Kick, 0)),
            ("[Y]".to_string(), false, false, (Platform::Youtube, 0)),
          ],
        ),
        (
          "struck",
          [
            ("[T]".to_string(), false, true, (Platform::Twitch, 0)),
            ("[K]".to_string(), true, true, (Platform::Kick, 0)),
            ("[Y]".to_string(), false, true, (Platform::Youtube, 0)),
          ],
        ),
        (
          "numbered",
          [
            ("[T2]".to_string(), false, false, (Platform::Twitch, 2)),
            ("[K]".to_string(), true, false, (Platform::Kick, 0)),
            ("[Y]".to_string(), false, false, (Platform::Youtube, 0)),
          ],
        ),
      ] {
        let mut b = bar(&line, &logo_set, None);
        b.legs = &legs;
        let shot = |t: &mut Text, imgs: &mut Images| {
          let mut c = Canvas::new(w, area.h);
          let (_, _, hit) = draw(&mut c, t, imgs, area, &b);
          hit
        };
        shot(&mut t, &mut imgs);
        for (id, url, h) in imgs.take_wanted() {
          imgs.loaded(id, h, logo::picture(&url, h));
        }
        let hit = shot(&mut t, &mut imgs);
        let widths: Vec<i32> = hit.legs.iter().map(|r| r.w).collect();
        assert!(widths.iter().all(|&x| x == widths[0] && x > 0), "x{scale} {name}: chip widths {widths:?}");
        let (chip_h, chip_y) = (hit.legs[0].h, hit.legs[0].y);
        assert!(hit.legs.iter().all(|r| (r.h, r.y) == (chip_h, chip_y)), "x{scale} {name}: one height");
        for (k, mk) in [(0usize, Mark::Twitch), (1, Mark::Kick)] {
          let (x, _, bw, bh) = box_of(&hit.l, LEG_BOX + k as u64).expect("the logo is laid out");
          let (nw, nh) = logo::native(mk);
          let (bx, r) = (hit.ox + x, hit.legs[k]);
          assert!(
            (bw / bh - nw as f32 / nh as f32).abs() < 0.04,
            "x{scale} {name} {mk:?}: the logo keeps its shape ({bw} x {bh})"
          );
          assert!(bh < r.h as f32, "x{scale} {name} {mk:?}: the logo is its own height, not the chip's");
          if name != "numbered" || k == 1 {
            let (left, right) = (bx - r.x as f32, (r.x + r.w) as f32 - (bx + bw));
            assert!((left - right).abs() <= 1.5, "x{scale} {name} {mk:?}: centred, {left} left and {right} right");
          }
        }
      }
    }
  }

  // a chip of a platform this account cannot send on is struck through; a linked one is not, and the strike
  // never changes the chip's box (the tags keep their size)
  // twitch and kick chips wear their logo in place of the letters; youtube's letter stays (its icon is drawn only
  // where it links to a video, and a chip is no link). the chip is still the whole first row, and the logo shows
  // in colour on the white of a lit chip and on the black of a dim one
  #[test]
  fn a_channel_chip_wears_the_platforms_logo_and_youtube_keeps_its_letter() {
    let mut t = Text::new(1.0);
    let mut imgs = Images::new(1.0);
    let logo_set = Logo::new(0);
    let line = Line::default();
    let area = Rect::new(0, 0, 400, 40);
    let legs = [
      ("[T]".to_string(), true, false, (Platform::Twitch, 0)),
      ("[K2]".to_string(), false, true, (Platform::Kick, 2)),
      ("[Y]".to_string(), false, false, (Platform::Youtube, 0)),
    ];
    let mut b = bar(&line, &logo_set, None);
    b.legs = &legs;
    let shot = |t: &mut Text, imgs: &mut Images| {
      let mut c = Canvas::new(400, 40);
      let (_, _, hit) = draw(&mut c, t, imgs, area, &b);
      (c, hit.legs)
    };
    let (_, first) = shot(&mut t, &mut imgs);
    for (id, url, h) in imgs.take_wanted() {
      assert!(logo::is_logo(&url), "only the platform logos are asked for, and only twitch's and kick's");
      imgs.loaded(id, h, logo::picture(&url, h));
    }
    let (c, chips) = shot(&mut t, &mut imgs);
    assert_eq!(first, chips, "the logos landing moves nothing");
    let coloured = |r: Rect| {
      (r.y..r.bottom()).flat_map(|y| (r.x..r.right()).map(move |x| (x, y))).any(|(x, y)| {
        // a colour: its channels far apart (white, black and the dim grey have none)
        let p = c.px[(y * c.w + x) as usize];
        let ch = [(p >> 16) & 255, (p >> 8) & 255, p & 255];
        ch.iter().max().unwrap() - ch.iter().min().unwrap() > 60
      })
    };
    assert!(coloured(chips[0]), "[T]: the glitch, in its colour, on the lit chip's white");
    assert!(coloured(chips[1]), "[K2]: the K, struck or not");
    assert!(!coloured(chips[2]), "[Y]: letters only");
    assert_eq!(chips[0].w, chips[1].w, "the numbered chip sets the width, the plain one is as wide");
    assert!(chips[1].w as u32 > logo_px(&t, Mark::Kick).0, "the kick chip carries its number after the logo");
  }

  #[test]
  fn an_unlinked_chip_is_struck_through_and_its_box_does_not_change() {
    let mut t = Text::new(1.0);
    let logo = Logo::new(0);
    let area = Rect::new(0, 0, 400, 40);
    let mut imgs = Images::new(1.0);
    let line = Line::default();
    let boxed = |t: &mut Text, imgs: &mut Images, struck: bool| {
      let legs = [
        ("[T]".to_string(), false, false, (Platform::Twitch, 0)),
        ("[Y]".to_string(), false, struck, (Platform::Youtube, 0)),
      ];
      let mut b = bar(&line, &logo, None);
      b.legs = &legs;
      let h = height(t, &b, 400);
      let mut c = Canvas::new(400, 40);
      let (_, _, hit) = draw(&mut c, t, imgs, area, &b);
      (c, hit.legs, h)
    };
    // a full row of the dim ink across the whole chip: the line, not a glyph's pixels
    let crossed = |c: &Canvas, r: Rect| {
      (r.y..r.bottom()).any(|y| (r.x..r.right()).all(|x| c.px[(y * c.w + x) as usize] == theme::dim()))
    };
    let (linked, lbox, lh) = boxed(&mut t, &mut imgs, false);
    let (struck, sbox, sh) = boxed(&mut t, &mut imgs, true);
    assert_eq!(lbox, sbox, "the chips sit where they sat, at the same size");
    assert_eq!(lh, sh, "and the bar is as tall");
    assert!(crossed(&struck, sbox[1]), "[Y] has the line through it");
    assert!(!crossed(&linked, lbox[1]), "linked: no line");
    assert!(!crossed(&struck, sbox[0]), "[T], linked, has none");
  }

  #[test]
  fn the_counter_is_drawn_left_of_the_buttons_in_its_ink() {
    let mut t = Text::new(1.0);
    let logo = Logo::new(0);
    let area = Rect::new(0, 0, 400, 40);
    let line = typed(3);
    let mut imgs = Images::new(1.0);
    for ink in [theme::yellow(), theme::red()] {
      let mut c = Canvas::new(400, 40);
      draw(&mut c, &mut t, &mut imgs, area, &bar(&line, &logo, Some(("460/500", ink))));
      let lp = t.line_px as i32;
      let strip = Rect::new(upload_button(area, t.row(32)).x - 80, 0, 80, area.h);
      assert!(inked(&c, strip, ink) > 20, "{ink:06x} sits just left of the upload button");
      assert_eq!(inked(&c, Rect::new(0, 0, 40, lp), ink), 0, "and nowhere near the typed text");
    }
    let mut c = Canvas::new(400, 40);
    draw(&mut c, &mut t, &mut imgs, area, &bar(&line, &logo, None));
    assert_eq!(c.inked(theme::yellow()) + c.inked(theme::red()), 0, "no counter, none drawn");
  }

  #[test]
  fn the_typed_line_wraps_before_it_reaches_the_counter() {
    let mut t = Text::new(1.0);
    let logo = Logo::new(0);
    let one_row = t.row(32);
    // the longest line that still fits one row with no counter
    let mut fits = |count: Option<(&str, u32)>, n: usize| {
      let line = typed(n);
      height(&mut t, &bar(&line, &logo, count), 300) <= one_row
    };
    let n = (1..200).take_while(|&n| fits(None, n)).last().expect("some fit");
    assert!(fits(None, n) && !fits(Some(("460/500", theme::yellow())), n), "the counter's room is kept clear");
  }

  // height + draw of the bar as the render path does it, on a cold Text (nothing remembered) for the truth
  fn drawn(t: &mut Text, scale: f32, b: &Bar, w: i32) -> (i32, Canvas, Rect) {
    let h = height(t, b, w);
    let mut c = Canvas::new(w, 200);
    let mut imgs = Images::new(scale);
    let (caret, _, hit) = draw(&mut c, t, &mut imgs, Rect::new(0, 200 - h, w, h), b);
    assert!((hit.l.height().ceil() as i32).max(t.row(b.emote)) >= h, "the drawn layout fills the measured bar");
    (h, c, caret)
  }

  #[test]
  fn height_and_draw_share_one_layout_per_edit() {
    let logo = Logo::new(0);
    for label in [&[][..], &[("insert", false)][..]] {
      let mut t = Text::new(1.0);
      let mut line = typed(40);
      for n in [41, 42, 41, 90, 3] {
        line.set_text("w".repeat(n));
        line.cursor = line.text.len();
        let mut b = bar(&line, &logo, None);
        b.label = label;
        let before = t.shaped;
        drawn(&mut t, 1.0, &b, 300);
        assert_eq!(t.shaped - before, 1, "{n} letters: one layout for the height and the drawing");
        // a redraw of the same draft (a blink, a hover) shapes nothing
        let before = t.shaped;
        drawn(&mut t, 1.0, &b, 300);
        assert_eq!(t.shaped, before, "{n} letters: an unchanged draft is not laid out again");
      }
    }
  }

  #[test]
  fn what_is_remembered_never_answers_a_changed_draft_width_or_scale() {
    let logo = Logo::new(0);
    let words = "the quick brown fox jumps over the lazy dog ";
    let mut t = Text::new(1.0);
    let mut scale = 1.0;
    let mut line = Line::default();
    // (draft, width, scale): edits, a narrow window, a wide one, a zoom in and back out
    let steps: [(&str, i32, f32); 9] = [
      ("hi", 400, 1.0),
      ("hi there", 400, 1.0),
      ("hi there!", 400, 1.0),
      ("hi there!", 120, 1.0),
      ("hi there!", 400, 1.0),
      ("hi there!", 400, 2.0),
      ("hi there! hi there! hi there! hi there!", 400, 2.0),
      ("hi there! hi there! hi there! hi there!", 400, 1.0),
      ("", 400, 1.0),
    ];
    for (draft, w, sc) in steps.into_iter().chain([(words, 200, 1.0), (words, 200, 2.0), (words, 700, 2.0)]) {
      if sc != scale {
        t.set_scale(sc);
        scale = sc;
      }
      line.set_text(draft.to_string());
      line.cursor = line.text.len();
      let b = bar(&line, &logo, None);
      let (h, c, caret) = drawn(&mut t, scale, &b, w);
      let (h0, c0, caret0) = drawn(&mut Text::new(scale), scale, &b, w);
      assert_eq!((h, caret), (h0, caret0), "{draft:?} at {w}px x{scale}: same height and caret as a cold layout");
      assert!(c.px == c0.px, "{draft:?} at {w}px x{scale}: same pixels as a cold layout");
    }
  }

  // timing only (`cargo test --release -- --ignored --nocapture per_key`): the cost of one key on the
  // input bar, as the render path pays it: edit the draft, then `height` and `draw`
  #[test]
  #[ignore]
  fn per_key_cost() {
    let logo = Logo::new(0);
    let draft = "lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua ut enim ad minim veniam";
    for (scale, vi) in [(1.0f32, false), (2.0, false), (1.0, true), (2.0, true)] {
      let mut t = Text::new(scale);
      let mut imgs = Images::new(scale);
      let (w, h) = (800, 200);
      let area = Rect::new(0, h - 120, w, 120);
      let mut c = Canvas::new(w, h);
      let label: &[Seg] = if vi { &[("insert", false)] } else { &[] };
      let mut line = Line::default();
      line.set_text(draft.to_string());
      line.cursor = line.text.len();
      let n = 400;
      let (mut sum, mut hs, mut ds) = (0.0f64, 0.0f64, 0.0f64);
      for i in 0..n + 20 {
        // one key: type a letter or delete it, so the text differs every turn
        let mut s = line.text.clone();
        if i % 2 == 0 {
          s.push('x')
        } else {
          s.pop();
        }
        line.set_text(s);
        line.cursor = line.text.len();
        let mut b = bar(&line, &logo, None);
        b.label = label;
        let t0 = std::time::Instant::now();
        let hh = height(&mut t, &b, w);
        let t1 = std::time::Instant::now();
        draw(&mut c, &mut t, &mut imgs, Rect::new(0, h - hh, w, hh), &b);
        let t2 = std::time::Instant::now();
        if i >= 20 {
          hs += (t1 - t0).as_secs_f64();
          ds += (t2 - t1).as_secs_f64();
          sum += (t2 - t0).as_secs_f64();
        }
      }
      let us = |x: f64| x / n as f64 * 1e6;
      let _ = area;
      println!("per key {scale}x vi={vi}: {:.0}us total (height {:.0}us, draw {:.0}us)", us(sum), us(hs), us(ds));
    }
  }
}
