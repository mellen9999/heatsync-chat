// a painted name put on the canvas, wherever it sits: a chat row's sender or mention, the user card's head. one
// place makes its bitmap (cached), lines it up with the baseline and draws it; the caller decides what a name
// that moves does (a row keeps it ticking, the card holds the frame it was drawn at)
use super::anim::AnimArt;
use super::{ArtKey, PAINT_IMG_PX, pic, text_key};
use crate::cosmetics::id::PaintId;
use crate::cosmetics::paint::{Fill, Paint};
use crate::images::{Images, ImgId};
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::text::{Ink, Text, TextLayout};
use crate::ui::{name_art, theme};
use parley::PositionedLayoutItem;
use std::sync::Arc;

// a name wearing a paint: who, how it reads, how wide it is laid out
pub struct Worn<'a> {
  pub uid: &'a PaintId,
  pub nick: &'a str,
  pub color: u32,
  pub paint: &'a Arc<Paint>,
  pub w: f32,
  // the row kept room for the plate's overhang (a scene's plate reaches past the name): drawn whole
  pub hang: bool,
}

// a name that keeps moving: where it was drawn and what ticks it
pub struct Moving {
  pub rect: Rect,
  pub key: ArtKey,
  // motion effects tick at the display cap, a scene alone at the ext's 24 steps a second
  pub smooth: bool,
  // a picture paint that moves: its picture, and ms until its frame changes. what it needs the picture for is the
  // next frame, read when its tick comes
  pub pic: Option<(ImgId, u32)>,
}

// draws `n` with its left edge at `at.0` and its baseline at `at.1`; Some = it animates
pub fn draw(
  c: &mut Canvas,
  text: &mut Text,
  images: &mut Images,
  arts: &mut name_art::NameArts,
  n: &Worn,
  at: (f32, f32),
  clip: Rect,
) -> Option<Moving> {
  let key = ArtKey {
    uid: n.uid.clone(),
    text: text_key(n.nick),
    color: n.color,
    font_px: text.font_px.to_bits(),
    paint: Arc::as_ptr(n.paint) as usize,
    hang: n.hang,
  };
  let w = n.w.ceil() as i32;
  if let Some(fx) = &n.paint.fx {
    // scene + effects: built once, then a premultiplied frame per tick
    let pad = if n.hang { (images.px(theme::CUT_PAD_X) as i32, images.px(1) as i32) } else { (0, 0) };
    let (aw, ah, base, padx, animated, smooth) = {
      let a = arts.anim(&key, n.nick, |motion| AnimArt::build(text, n.nick, w, fx, motion, n.color, pad));
      (a.w, a.h, a.base, a.pad.0, a.animated(), a.smooth())
    };
    // the plate reaches past the name: its bitmap starts that much before it
    let (ax, ay) = (at.0.round() as i32 - padx, (at.1 - base).round() as i32);
    if animated {
      if let Some((_, px)) = arts.frame(&key, name_art::clock()) {
        c.rgba_pm(ax, ay, aw, ah, px, clip);
      }
      return Some(Moving { rect: Rect::new(ax, ay, aw, ah), key, smooth, pic: None });
    }
    if let Some(art) = arts.still(&key) {
      c.rgba(ax, ay, art.w, art.h, &art.rgba, clip);
    }
    return None;
  }
  // a picture that moves plays its own frames while paint motion is on; until it has landed (or if it fails) the
  // still below stands in
  if let Fill::Image { full, .. } = &n.paint.fill
    && arts.motion()
  {
    let id = images.id(full, PAINT_IMG_PX);
    if !images.failed(id) {
      let now = images.clock_ms();
      if let Some((f, iw, ih, Some(flip))) = images.frame_at(id, true, now) {
        let shown = pic::stamp(&f.rgba);
        let art = arts.pic(&key, n.nick, n.paint, || name_art::coverage(text, n.nick, w), (&f.rgba, iw, ih), shown);
        let rect = Rect::new(at.0.round() as i32, (at.1 - art.base).round() as i32, art.w, art.h);
        c.rgba(rect.x, rect.y, art.w, art.h, &art.rgba, clip);
        return Some(Moving { rect, key, smooth: true, pic: Some((id, flip)) });
      }
    }
  }
  // image paints wait for their (still) picture; the first bitmap is redone when it lands
  let pic_id = match &n.paint.fill {
    Fill::Image { still, full } => {
      // a plain (not animated) paint has no still: the picture itself, held on its first frame
      let id = images.id(still, PAINT_IMG_PX);
      Some(if images.failed(id) { images.id(full, PAINT_IMG_PX) } else { id })
    }
    _ => None,
  };
  let pic = pic_id.and_then(|id| images.frame_with(id, false)).map(|(f, w, h, _)| (&f.rgba[..], w, h));
  let art = arts
    .get(&key, n.nick, pic.is_some() || pic_id.is_none(), || name_art::build(text, n.nick, w, n.color, n.paint, pic));
  c.rgba(at.0.round() as i32, (at.1 - art.base).round() as i32, art.w, art.h, &art.rgba, clip);
  None
}

// (x, width, baseline) of the painted name at `range`: its glyph runs, which share a line
pub fn painted_run(layout: &TextLayout, range: &std::ops::Range<usize>) -> Option<(f32, f32, f32)> {
  let mut found: Option<(f32, f32, f32)> = None;
  for line in layout.lines() {
    for item in line.items() {
      let PositionedLayoutItem::GlyphRun(gr) = item else { continue };
      let at = gr.run().text_range();
      if gr.style().brush.0 & Ink::PAINTED == 0 || at.start >= range.end || range.start >= at.end {
        continue;
      }
      let (a, b) = (gr.offset(), gr.offset() + gr.advance());
      found = Some(match found {
        None => (a, b, gr.baseline()),
        Some((x0, x1, base)) => (x0.min(a), x1.max(b), base),
      });
    }
    if found.is_some() {
      break;
    }
  }
  found.map(|(x0, x1, base)| (x0, x1 - x0, base))
}
