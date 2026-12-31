// painting rows onto the canvas, and the repaint of what animates alone

use super::fill;
use super::layout::layout_row;
use super::{Anim, ChatView, Frame, MARK_W, NameAnim, TICK_SCENE_MS, TICK_SMOOTH_MS};

use crate::emotes::mods::Fx;
use crate::emotes::motion::{Affine, Pose};
use crate::images::{Images, ImgId};
use crate::model::message::flag;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::input_bar::underline_in;
use crate::ui::name_art::place::Worn;
use crate::ui::res::Res;
use crate::ui::text::{Ink, Span, Text, TextLayout};
use crate::ui::{name_art, theme, union};
use parley::PositionedLayoutItem;

impl NameAnim {
  // ms until this name wants its next frame: a picture paint when its picture turns (never faster than the display
  // cap), motion effects at the cap, a scene alone at its own step
  fn tick_ms(&self) -> u32 {
    match self.pic {
      Some((_, flip)) => flip.max(TICK_SMOOTH_MS),
      None if self.smooth => TICK_SMOOTH_MS,
      None => TICK_SCENE_MS,
    }
  }
}

// the letter of a name's picture that is not here: colored text in a 1px box of that color, on black
pub(super) fn stand_in(c: &mut Canvas, text: &mut Text, r: Rect, ch: char, ink: u32, clip: Rect) {
  c.fill(r.intersect(clip), theme::bg());
  c.outline(r, clip, ink);
  let mut buf = [0u8; 4];
  let t: &str = ch.encode_utf8(&mut buf);
  let l = text.layout(t, &[Span { range: 0..t.len(), ink: Ink(ink), bold: true }], &[], r.w as f32);
  let (x, y) = (r.x as f32 + (r.w as f32 - l.full_width()) / 2.0, r.y as f32 + (r.h as f32 - l.height()) / 2.0);
  text.draw(&l, c, x, y, r.intersect(clip), |_, _| {});
}

// a hidden emote: a 2px dashed square in its category's colour holding the category word, centred. on a picked row
// (white ground) it is black, as the text there is
pub(super) fn stub_box(c: &mut Canvas, text: &mut Text, r: Rect, word: &str, ink: u32, clip: Rect) {
  c.dashed(r, clip, ink);
  let l = text.layout(word, &[Span { range: 0..word.len(), ink: Ink(ink), bold: false }], &[], f32::MAX);
  let (x, y) = (r.x as f32 + (r.w as f32 - l.full_width()) / 2.0, r.y as f32 + (r.h as f32 - l.height()) / 2.0);
  text.draw(&l, c, x, y, r.intersect(clip), |_, _| {});
}

// an emoji as big as the emote slot it sits in, centered (an overlay emote goes on top)
pub fn emoji_glyph(c: &mut Canvas, text: &mut Text, r: Rect, g: &str, clip: Rect) {
  let k = ((r.h as f32 / text.font_px).round() as u16).max(1);
  let spans = [Span { range: 0..g.len(), ink: Ink(theme::fg()), bold: false }];
  let l = text.layout_at(g, &spans, &[], f32::MAX, text.line_px, (0..g.len(), k));
  let (x, y) = (r.x as f32 + (r.w as f32 - l.full_width()) / 2.0, r.y as f32 + (r.h as f32 - l.height()) / 2.0);
  text.draw(&l, c, x, y, r.intersect(clip), |_, _| {});
}

// a ▶ in the middle of a video's still: white on a black square with a white edge
pub(super) fn play_mark(c: &mut Canvas, r: Rect, clip: Rect) {
  let side = (r.w.min(r.h) / 3).clamp(12, 48);
  let sq = Rect::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side);
  c.fill(sq.intersect(clip), theme::bg());
  c.outline(sq, clip, theme::fg());
  // a right-pointing triangle, half the square tall, drawn one row at a time
  let th = side / 2;
  let tw = th * 7 / 8;
  let (x0, y0) = (sq.x + (side - tw) / 2 + 1, sq.y + (side - th) / 2);
  for i in 0..th {
    let len = tw * (th - (2 * i - th + 1).abs()) / th;
    c.fill(Rect::new(x0, y0 + i, len.max(1), 1).intersect(clip), theme::fg());
  }
}

// the box around `range` on its first line: (x, top, width, bottom) in layout coordinates
pub(super) fn range_rect(layout: &TextLayout, range: &std::ops::Range<usize>) -> Option<(f32, f32, f32, f32)> {
  for line in layout.lines() {
    let m = line.metrics();
    let mut found: Option<(f32, f32)> = None;
    for item in line.items() {
      let PositionedLayoutItem::GlyphRun(gr) = item else { continue };
      let at = gr.run().text_range();
      if at.start >= range.end || range.start >= at.end {
        continue;
      }
      // only the clusters inside the range: a run can carry more than it
      let mut x = gr.offset();
      for c in gr.run().visual_clusters() {
        let w = c.advance();
        if range.contains(&c.text_range().start) {
          found = Some(found.map_or((x, x + w), |(a, b)| (a.min(x), b.max(x + w))));
        }
        x += w;
      }
    }
    if let Some((a, b)) = found {
      return Some((a, m.block_min_coord, b - a, m.block_max_coord));
    }
  }
  None
}

// one layer of an emote, drawn `dst` big (its decoded size in chat), centered in `rect`: zero-width
// overlays center on the base. the hover popup draws its enlarged stack through this same placement
pub fn blit_layer(c: &mut Canvas, rgba: &[u8], src: (u32, u32), dst: (i32, i32), rect: Rect, clip: Rect) {
  let x = rect.x + (rect.w - dst.0) / 2;
  let y = rect.y + (rect.h - dst.1) / 2;
  if dst == (src.0 as i32, src.1 as i32) {
    c.rgba(x, y, dst.0, dst.1, rgba, clip);
  } else {
    c.rgba_to(x, y, (src.0 as i32, src.1 as i32), dst, rgba, clip);
  }
}

// `fx`: the layers a modifier changed (`Kappa w!`), each turned, stretched and tinted as it is drawn, and
// moved by a moving effect on the pictures' own clock (emotes/motion.rs) while `play`. a picture under
// modifiers never draws past its slot. `next`: when the soonest picture changes (a frame, or a move)
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_emote(
  c: &mut Canvas,
  images: &mut Images,
  play: bool,
  imgs: &[ImgId],
  fx: &[(u8, Fx)],
  rect: Rect,
  clip: Rect,
  next: &mut Option<u32>,
) {
  blit_layers(c, images, play, (imgs, fx, 0..imgs.len()), rect, clip, next);
}

// the same for the layers `which` of the stack only (the emoji on top of it are drawn between the runs)
#[allow(clippy::too_many_arguments)]
fn blit_layers(
  c: &mut Canvas,
  images: &mut Images,
  play: bool,
  (imgs, fx, which): (&[ImgId], &[(u8, Fx)], std::ops::Range<usize>),
  rect: Rect,
  clip: Rect,
  next: &mut Option<u32>,
) {
  let (now, k) = (images.clock_ms(), images.scale());
  for (n, &id) in imgs.iter().enumerate().filter(|(n, _)| which.contains(n)) {
    let Some((f, w, h, flip)) = images.frame_with(id, play) else {
      continue;
    };
    match fx.iter().find(|x| x.0 as usize == n) {
      Some((_, fx)) => blit_fx(c, &f.rgba, (w, h), fx, rect, clip, (now, play, k), next),
      None => blit_layer(c, &f.rgba, (w, h), (w as i32, h as i32), rect, clip),
    }
    if let Some(ms) = flip {
      *next = Some(next.map_or(ms, |n| n.min(ms)));
    }
  }
}

// which frames of these pictures are up now, as one number (never 0), and when the soonest of them changes. a frame is
// told by where its pixels live: the picture holds the same ones until its clock moves to the next
fn frames_on(images: &mut Images, play: bool, imgs: &[ImgId]) -> (u64, Option<u32>) {
  let (mut sig, mut next) = (0xcbf2_9ce4_8422_2325u64, None::<u32>);
  for &id in imgs {
    let at = images.frame_with(id, play).map_or(0, |(f, _, _, flip)| {
      next = flip.map_or(next, |ms| Some(next.map_or(ms, |n| n.min(ms))));
      f.rgba.as_ptr() as u64
    });
    sig = (sig ^ at).wrapping_mul(0x0100_0000_01b3);
  }
  (sig | 1, next)
}

// how often a moving modifier is redrawn (the moving pictures' 30fps cap)
pub(super) const MOVE_MS: u32 = 33;

// one w×h picture under its modifiers, centred in `rect` and shrunk to fit it when it would not (a box
// narrower than a stretch). `at`: the clock (ms), whether things move, screen px to a css px
#[allow(clippy::too_many_arguments)]
pub fn blit_fx(
  c: &mut Canvas,
  rgba: &[u8],
  (w, h): (u32, u32),
  fx: &Fx,
  rect: Rect,
  clip: Rect,
  at: (u64, bool, f32),
  next: &mut Option<u32>,
) {
  blit_fx_at(c, rgba, (w, h), (w, h), fx, rect, clip, at, next);
}

// the same, for a picture drawn `base` big before its modifiers act (the hover popup blows the chat's size
// up, so its sharper picture is w×h but its room is the chat's times the zoom). the turn, stretch and tint
// are the line's own: the popup previews what the line draws. `k` then counts the zoom too
#[allow(clippy::too_many_arguments)]
pub fn blit_fx_at(
  c: &mut Canvas,
  rgba: &[u8],
  (w, h): (u32, u32),
  base: (u32, u32),
  fx: &Fx,
  rect: Rect,
  clip: Rect,
  (now, play, k): (u64, bool, f32),
  next: &mut Option<u32>,
) {
  let pose = fx.pose(now, play);
  if fx.motion().is_some() && play {
    *next = Some(next.map_or(MOVE_MS, |n| n.min(MOVE_MS)));
  }
  let (dw, dh) = fx.size(base);
  let fit = (rect.w as f32 / dw.max(1) as f32).min(rect.h as f32 / dh.max(1) as f32).min(1.0);
  let (dw, dh) = ((dw as f32 * fit).round() as i32, (dh as f32 * fit).round() as i32);
  let at = (rect.x + (rect.w - dw) / 2, rect.y + (rect.h - dh) / 2);
  let ink = fx.ink(pose.hue);
  let ink = ink.as_ref().map(|k| |p| k.of(p));
  let still = Pose { hue: 0.0, ..pose } == Pose::REST;
  if still {
    c.rgba_turned(at, (w as i32, h as i32), (dw, dh), rgba, clip, fx.turn(), fx.mirror(), ink);
    return;
  }
  // the canvas from the picture: its size to the base, the move in the base's frame, then its turn and
  // stretch, then the slot
  let mid = (at.0 as f32 + dw as f32 / 2.0, at.1 as f32 + dh as f32 / 2.0);
  let map = Affine::shift(mid.0, mid.1)
    .then_from(Affine::scale(fit, fit))
    .then_from(fx.map())
    .then_from(pose.map((base.0 as f32, base.1 as f32), k, fx.grows_up()))
    .then_from(Affine::scale(base.0 as f32 / w.max(1) as f32, base.1 as f32 / h.max(1) as f32));
  if let Some(inv) = map.inverse() {
    c.rgba_mapped(&inv, (w as i32, h as i32), rgba, rect.intersect(clip), ink);
  }
}

// an emoji base, the pictures on it with their modifiers, and the emoji on top (each after that many pictures)
type Stack<'a> = (Option<&'a str>, &'a [ImgId], &'a [(u8, Fx)], &'a [(u8, Box<str>)]);

// a slot with an emoji under its pictures (the glyph, then the pictures stacked on it) and emoji on top of
// them (`over`, each after that many pictures)
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_on_emoji(
  c: &mut Canvas,
  text: &mut Text,
  images: &mut Images,
  play: bool,
  (g, imgs, fx, over): Stack,
  rect: Rect,
  clip: Rect,
  next: &mut Option<u32>,
) {
  if let Some(g) = g {
    emoji_glyph(c, text, rect, g, clip);
  }
  let mut done = 0;
  for (at, g) in over {
    let at = usize::from(*at).min(imgs.len());
    blit_layers(c, images, play, (imgs, fx, done..at), rect, clip, next);
    emoji_glyph(c, text, rect, g, clip);
    done = at;
  }
  blit_layers(c, images, play, (imgs, fx, done..imgs.len()), rect, clip, next);
}

impl ChatView {
  // draw rows bottom-up into `area`, touching only pixels inside `clip`
  pub fn draw(&mut self, c: &mut Canvas, res: &mut Res, area: Rect, clip: Rect) {
    // the scrollbar's lane at the right edge is not the rows': they fill and wrap short of it
    let area = Rect::new(area.x, area.y, self.lay_w(res), area.h);
    let clip = clip.intersect(area);
    c.fill(clip, theme::bg());
    self.anims.retain(|a| a.rect.intersect(clip).is_empty());
    self.name_anims.retain(|a| a.rect.intersect(clip).is_empty());
    if self.rows.is_empty() && !self.empty.is_empty() {
      let spans = [Span { range: 0..self.empty.len(), ink: Ink(theme::dim()), bold: false }];
      let avail = (self.lay_w(res) - MARK_W) as f32 - 2.0 * theme::PAD_X;
      let l = res.text.layout(&self.empty, &spans, &[], avail);
      res.text.draw(&l, c, (area.x + MARK_W) as f32 + theme::PAD_X, area.y as f32, clip, |_, _| {});
      return;
    }
    let (w, zebra) = (self.lay_w(res), self.zebra && res.look.zebra);
    let mut bottom = self.edge(area, res);
    let o = opts!(self);
    let mut drawn_lo = self.rows.len();
    // the row just below is filled too: a 1px black gap splits the two (ext `.hs-filled + .hs-filled`)
    let mut below_filled = false;
    let hot = self.hot;
    // text picked by dragging: first and last line and the bytes in them
    let span = self.span();
    // the last-read line goes on the seam above the oldest line read; none set = this stays a no-op
    let mut seam = self.last_read;
    let mut newer = false;
    for (i, r) in self.rows.iter_mut().enumerate().rev() {
      if bottom <= area.y {
        break;
      }
      if r.hidden() {
        continue;
      }
      if newer && seam.is_some_and(|s| r.seq <= s) {
        seam = None;
        c.fill(Rect::new(area.x, bottom, area.w, 1).intersect(clip), theme::red());
      }
      if r.height == 0 || (r.laid.is_none() && bottom - r.height < clip.bottom()) {
        let laid = layout_row(res, &self.channel, &r.msg, r.look, w, o);
        r.height = laid.layout.height().ceil() as i32;
        r.laid = Some(Box::new(laid));
      }
      let top = bottom - r.height;
      let fill = fill::of(&r.msg, r.look, res.look.first_row);
      if top < clip.bottom() && bottom > clip.y {
        let row = Rect::new(area.x, top, area.w, r.height);
        // a filled row never takes part in striping
        let stripe = zebra && r.seq % 2 == 0 && fill.is_none();
        let (seq, picked) = (r.seq, self.selected == Some(r.seq));
        let bg = match (fill, stripe) {
          _ if picked => theme::fg(),
          (Some(f), _) => f.bg,
          (None, true) => theme::zebra(),
          (None, false) => theme::bg(),
        };
        if bg != theme::bg() {
          c.fill(row.intersect(clip), bg);
        }
        if fill.is_some() && below_filled && !picked {
          c.fill(Rect::new(area.x, bottom - 1, area.w, 1).intersect(clip), theme::bg());
        }
        // a fill is the row's signal (ext), so it takes no edge of its own; only your own whisper's white edge
        // rides on top of one
        let mark = if r.msg.has(flag::BRAND) {
          Some(theme::fg())
        } else if fill.is_some() {
          None
        } else if r.msg.x.as_ref().is_some_and(|x| x.returning) {
          // back after a long absence: the ext's low-key bar (.is-returning)
          Some(theme::fg())
        } else {
          r.msg.x.as_ref().map(|x| x.edge).filter(|&e| e != 0)
        };
        if let Some(m) = mark {
          c.fill(Rect::new(area.x, top, MARK_W, r.height).intersect(clip), m);
        }
        if let Some(laid) = &r.laid {
          let play = res.look.animate_emotes;
          let Res { text, images, arts, .. } = res;
          if let Some(id) = laid.embed {
            images.want(id);
          }
          for &id in &laid.pics {
            images.want(id);
          }
          let x0 = (area.x + MARK_W) as f32 + theme::PAD_X;
          let mut lit_range = None;
          for (range, f) in &laid.frames {
            let Some((fx, ft, fw, fb)) = range_rect(&laid.layout, range) else { continue };
            let rect =
              Rect::new((x0 + fx).round() as i32, top + ft.round() as i32, fw.round() as i32, (fb - ft).round() as i32);
            let lit = hot == Some((seq, range.start)) && !picked;
            let f = if picked { &Frame::Chip(theme::bg()) } else { f };
            // a chip or button on a fill sits on a black plate, so its colour reads
            if fill.is_some() && !picked && matches!(f, Frame::Hold | Frame::Bits | Frame::Chip(_)) {
              c.fill(rect.intersect(clip), theme::bg());
            }
            if lit && matches!(f, Frame::Button | Frame::Hold) {
              // an inline button under the pointer: reversed, white behind black words
              c.fill(rect.intersect(clip), theme::fg());
              lit_range = Some(range.clone());
            }
            match f {
              Frame::Held => c.dashed(rect, clip, theme::cyan()),
              // a plain underlined word: the ext's 1px box is gone, hover reverses it
              Frame::Button => {
                let ink = if lit || picked { theme::bg() } else { theme::fg() };
                c.fill(Rect::new(rect.x, rect.bottom() - 1, rect.w, 1).intersect(clip), ink);
              }
              Frame::Hold => c.outline(rect, clip, theme::yellow()),
              Frame::Bits => c.outline(rect, clip, theme::TWITCH),
              Frame::Chip(ink) => c.outline(rect, clip, *ink),
            }
          }
          // the name's black plate (ext .hs-name-cut): the line's height, the name's width plus its pad (2px before it, 4px after)
          if laid.cut > 0
            && !picked
            && let Some((fx, ft, fw, fb)) = range_rect(&laid.layout, &laid.nick)
          {
            let plate = Rect::new(
              (x0 + fx).round() as i32 - laid.lead,
              top + ft.round() as i32,
              fw.round() as i32 + laid.lead + laid.cut,
              (fb - ft).round() as i32,
            );
            c.fill(plate.intersect(clip), theme::bg());
          }
          // a name in the words of a filled row sits on a black plate too (ext: the cut around an @mention)
          if fill.is_some() && !picked {
            let pad = images.px(theme::CUT_PAD_X) as i32;
            let named = laid.mentions.iter().filter(|n| n.range.start >= laid.hdr.end).map(|n| &n.range);
            for range in named.chain(laid.plates.iter()) {
              if let Some((fx, ft, fw, fb)) = range_rect(&laid.layout, range) {
                let plate = Rect::new(
                  (x0 + fx).round() as i32 - pad,
                  top + ft.round() as i32,
                  fw.round() as i32 + 2 * pad,
                  (fb - ft).round() as i32,
                );
                c.fill(plate.intersect(clip), theme::bg());
              }
            }
          }
          let anims = &mut self.anims;
          let name_anims = &mut self.name_anims;
          let x = (area.x + MARK_W) as f32 + theme::PAD_X;
          text.stripe = stripe;
          text.reverse = picked;
          text.lit = lit_range;
          text.sel = match span {
            Some((lo, hi)) if !picked && (lo.0..=hi.0).contains(&i) => {
              let (a, z) = (if i == lo.0 { lo.1 } else { 0 }, if i == hi.0 { hi.1 } else { laid.text.len() });
              if a < z { super::select::boxes(laid, a..z) } else { Vec::new() }
            }
            _ => Vec::new(),
          };
          let mut stills = Vec::new();
          let mut stand_ins = Vec::new();
          let mut stubs = Vec::new();
          let mut on_emoji = Vec::new();
          text.draw(&laid.layout, c, x, top as f32, clip, |c, b| {
            let Some(eb) = laid.boxes.get(b.id as usize) else {
              return;
            };
            let rect =
              Rect::new(b.x.round() as i32, b.y.round() as i32, b.width.round() as i32, b.height.round() as i32);
            if laid.plays.iter().any(|p| p.0 == eb.img) {
              stills.push(rect);
            }
            if eb.blocked {
              c.dashed(rect, clip, theme::fg());
              return;
            }
            if let Some((word, ink)) = eb.stub {
              stubs.push((rect, word, if picked { theme::bg() } else { ink }));
              return;
            }
            // a name's picture not yet drawable (loading, failed, none): its stand-in
            if let Some((ch, ink)) = eb.stand_in
              && images.frame_with(eb.img, false).is_none()
            {
              stand_ins.push((rect, ch, ink));
              return;
            }
            let mut imgs = Vec::with_capacity(1 + eb.zw.len());
            imgs.push(eb.img);
            imgs.extend_from_slice(&eb.zw);
            // the emoji under it needs the text drawer, busy here: drawn right after
            if eb.glyph.is_some() || !eb.over.is_empty() {
              on_emoji.push((rect, eb.glyph.clone(), imgs, eb.fx.clone(), eb.over.clone()));
              return;
            }
            if let Some(bg) = eb.bg {
              c.fill(rect.intersect(clip), bg);
            }
            let mut flip = None;
            blit_emote(c, images, play, &imgs, &eb.fx, rect, clip, &mut flip);
            if flip.is_some() {
              anims.push(Anim {
                rect: rect.intersect(area),
                bg,
                imgs,
                glyph: None,
                over: Vec::new(),
                fx: eb.fx.clone(),
                shown: 0,
              });
            }
          });
          // the pick's boxes are this row's alone: the emoji and art passes below must not fill them again
          let picks = std::mem::take(&mut text.sel);
          // a feed post's underlined runs: the line under the words (black on a picked row's white)
          let rule = if picked { theme::bg() } else { theme::fg() };
          for u in &laid.unders {
            underline_in(c, &laid.layout, u.clone(), x, top as f32, clip, rule);
          }
          for (r, g, imgs, fx, over) in on_emoji {
            let mut flip = None;
            blit_on_emoji(c, text, images, play, (g.as_deref(), &imgs, &fx, &over), r, clip, &mut flip);
            if flip.is_some() {
              self.anims.push(Anim { rect: r.intersect(area), bg, imgs, glyph: g, over, fx, shown: 0 });
            }
          }
          text.reverse = false;
          text.lit = None;
          for r in stills {
            play_mark(c, r, clip);
          }
          for (r, word, ink) in stubs {
            stub_box(c, text, r, word, ink, clip);
          }
          for (r, ch, ink) in stand_ins {
            stand_in(c, text, r, ch, ink, clip);
          }
          // a picked row is reversed: its names are drawn black by the text pass, not as colored art
          // a name inside a pick is plain black on white: its art is not drawn over the pick
          let in_pick = |n: &super::PaintedName| {
            picks.iter().any(|q| n.x < q[2] && q[0] < n.x + n.w && q[1] < n.baseline && n.baseline <= q[3] + 1.0)
          };
          for n in laid.names.iter().filter(|n| !picked && !in_pick(n)) {
            let worn = Worn { uid: &n.uid, nick: &n.nick, color: n.color, paint: &n.paint, w: n.w, hang: n.hang };
            let at = (x + n.x, top as f32 + n.baseline);
            if let Some(m) = name_art::place::draw(c, text, images, arts, &worn, at, clip) {
              name_anims.push(NameAnim {
                rect: m.rect,
                bg: if (laid.cut > 0 || fill.is_some()) && !picked { theme::bg() } else { bg },
                key: m.key,
                smooth: m.smooth,
                pic: m.pic,
              });
            }
          }
        }
      }
      drawn_lo = i;
      below_filled = fill.is_some();
      newer |= seam.is_some_and(|s| r.seq > s);
      bottom = top;
    }
    // layouts that scrolled out of view are dropped; heights stay
    for r in self.rows.iter_mut().take(drawn_lo) {
      r.laid = None;
    }
    self.next_anim = self.soonest(res);
  }

  pub(super) fn soonest(&self, res: &mut Res) -> Option<u32> {
    let mut next = self.name_tick();
    for a in &self.anims {
      if res.look.animate_emotes && a.fx.iter().any(|f| f.1.motion().is_some()) {
        next = Some(next.map_or(MOVE_MS, |n: u32| n.min(MOVE_MS)));
      }
      for &id in &a.imgs {
        if let Some((_, _, _, Some(ms))) = res.images.frame(id) {
          next = Some(next.map_or(ms, |n: u32| n.min(ms)));
        }
      }
    }
    next
  }

  // animated painted names currently on screen
  pub fn animated_names(&self) -> usize {
    self.name_anims.len()
  }

  // when the animated names on screen tick next (none on screen: nothing wakes)
  pub(super) fn name_tick(&self) -> Option<u32> {
    self.name_anims.iter().map(NameAnim::tick_ms).min()
  }

  // repaint only on-screen animated emotes and painted names; returns the damaged region
  pub fn animate(&mut self, c: &mut Canvas, res: &mut Res, area: Rect) -> Option<Rect> {
    let mut dirty: Option<Rect> = None;
    let mut next = None;
    let play = res.look.animate_emotes;
    for a in &mut self.anims {
      let r = a.rect.intersect(area);
      if r.is_empty() {
        continue;
      }
      // a plain picture whose frame is the one already drawn is left alone: a screen that ticks every 16ms for one
      // fast file repaints that file, not every other animated emote in view
      if a.glyph.is_none() && a.over.is_empty() && a.fx.is_empty() {
        let (shown, flip) = frames_on(&mut res.images, play, &a.imgs);
        if let Some(ms) = flip {
          next = Some(next.map_or(ms, |n: u32| n.min(ms)));
        }
        if shown == a.shown {
          continue;
        }
        a.shown = shown;
      }
      c.fill(r, a.bg);
      if a.glyph.is_some() || !a.over.is_empty() {
        let layers = (a.glyph.as_deref(), &a.imgs[..], &a.fx[..], &a.over[..]);
        blit_on_emoji(c, &mut res.text, &mut res.images, play, layers, a.rect, r, &mut next);
      } else {
        blit_emote(c, &mut res.images, play, &a.imgs, &a.fx, a.rect, r, &mut next);
      }
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    let t = name_art::clock();
    for a in &mut self.name_anims {
      let r = a.rect.intersect(area);
      if r.is_empty() {
        continue;
      }
      // a picture paint: its next frame, only when the frame is another one
      if let Some((id, _)) = a.pic {
        let now = res.images.clock_ms();
        let Some((f, iw, ih, flip)) = res.images.frame_at(id, true, now) else { continue };
        let flip = flip.unwrap_or(TICK_SMOOTH_MS);
        a.pic = Some((id, flip));
        next = Some(next.map_or(a.tick_ms(), |n: u32| n.min(a.tick_ms())));
        let Some(art) = res.arts.pic_next(&a.key, (&f.rgba, iw, ih), name_art::pic::stamp(&f.rgba)) else { continue };
        c.fill(r, a.bg);
        c.rgba(a.rect.x, a.rect.y, art.w, art.h, &art.rgba, r);
        dirty = Some(dirty.map_or(r, |d| union(d, r)));
        continue;
      }
      let Some((art, px)) = res.arts.frame(&a.key, t) else { continue };
      c.fill(r, a.bg);
      c.rgba_pm(a.rect.x, a.rect.y, art.w, art.h, px, r);
      let ms = if a.smooth { TICK_SMOOTH_MS } else { TICK_SCENE_MS };
      next = Some(next.map_or(ms, |n: u32| n.min(ms)));
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    self.next_anim = next;
    dirty
  }
}
