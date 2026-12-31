// parley layout (bidi, fallback, inline boxes) + swash raster into a bounded glyph cache
use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;
use std::path::Path;

use parley::{
  Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontWeight, GenericFamily, InlineBox,
  InlineBoxKind, Language, Layout, LayoutContext, LineHeight, OverflowWrap, PositionedInlineBox, PositionedLayoutItem,
  StyleProperty, VerticalAlign,
};
use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Format, Vector};

use super::canvas::{Canvas, Rect};
use super::theme;

pub type TextLayout = Layout<Ink>;

// brush = plain rgb; parley keys runs on it
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ink(pub u32);

impl Ink {
  // set on a painted username's brush: its glyphs are skipped here, the row draws the shaded bitmap
  pub const PAINTED: u32 = 1 << 24;
  // set on a search hit: drawn in reverse video, white behind black glyphs
  pub const REVERSE: u32 = 1 << 25;
  // dim that lifts to the lighter gray when drawn on a zebra stripe (`Text::stripe`)
  pub const LIFT: u32 = 1 << 26;
  // a mark that reads too small at the text size (a whisper's ►): drawn BIG_K× bigger, the line keeps its height
  pub const BIG: u32 = 1 << 27;
  pub const BIG_K: f32 = 1.5;
}

impl Default for Ink {
  fn default() -> Self {
    Ink(theme::fg())
  }
}

#[derive(Clone, PartialEq)]
pub struct Span {
  pub range: Range<usize>,
  pub ink: Ink,
  pub bold: bool,
}

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct GlyphKey {
  font: u64,
  index: u32,
  id: u32,
  size: u32,
  subx: u8,
  bold: bool,
}

struct Glyph {
  left: i32,
  top: i32,
  w: i32,
  h: i32,
  color: bool,
  data: Box<[u8]>,
}

// caps the glyph cache; cleared wholesale on overflow (cheap to refill, no lru bookkeeping)
const GLYPH_CACHE_MAX: usize = 4096;
const SUBPIXEL_STEPS: f32 = 4.0;

// symbols the monospace may lack: the families tried behind it (none on unix)
#[cfg_attr(unix, path = "symbols_unix.rs")]
#[cfg_attr(windows, path = "symbols_windows.rs")]
mod symbols;

// the families a line is set in, in order: the picked family, the system monospace, then `symbols::BEHIND`
// then the han fonts for the ui language (`han`, windows only)
fn chain(family: Option<&str>, han: &[&'static str]) -> Vec<FontFamilyName<'static>> {
  let first = family.map(|f| FontFamilyName::Named(Cow::Owned(f.to_owned())));
  let behind = symbols::BEHIND.iter().chain(han).map(|n| FontFamilyName::named(n));
  first.into_iter().chain([FontFamilyName::Generic(GenericFamily::Monospace)]).chain(behind).collect()
}

// the scripts the interface's languages are written in, plus common and inherited (digits, punctuation, marks)
const SCRIPTS: &[&[u8; 4]] = &[
  b"Zyyy", b"Zinh", b"Latn", b"Cyrl", b"Grek", b"Arab", b"Hebr", b"Deva", b"Thai", b"Hani", b"Hira", b"Kana", b"Hang",
];

pub struct Text {
  fonts: FontContext,
  layouts: LayoutContext<Ink>,
  scale: ScaleContext,
  glyphs: HashMap<GlyphKey, Option<Glyph>>,
  pub font_px: f32,
  pub line_px: f32,
  // the row being drawn sits on a zebra stripe
  pub stripe: bool,
  // the row being drawn is the picked one: every glyph black (the row is filled white), painted names too
  pub reverse: bool,
  // a span of the text being drawn that is reversed (an inline button under the pointer)
  pub lit: Option<Range<usize>>,
  // a picked stretch of the text being drawn, as boxes in layout coordinates (x0, y0, x1, y1): white behind,
  // the glyphs inside black. any glyph, not whole runs: a pick starts and ends between letters
  pub sel: Vec<[f32; 4]>,
  // the family all text is set in. None = the system monospace, today's font
  family: Option<Box<str>>,
  // the families to set text in (see `chain`), kept so a layout allocates nothing for it
  families: Vec<FontFamilyName<'static>>,
  // the ui language as a locale (cached per language): the system picks the regional font for shared han
  // characters by it (simplified vs traditional vs japanese), not by the characters alone
  locale: Option<Language>,
  han: &'static [&'static str],
  // the width of one "0" at the current size and font (see `em`); None = not measured since either changed
  em: Option<i32>,
  // the height of a line holding a picture this tall, same lifetime as `em` (see `row`)
  row: Option<(u32, i32)>,
  // a plain line's baseline and height, same lifetime (see `plain`): a caret is this tall on any line
  plain: Option<(f32, f32)>,
  // widths of fixed labels, same lifetime as `em` (see `label_width`)
  labels: std::collections::HashMap<&'static str, i32>,
  // the same with trailing space counted (`full_width`), for the input bar's gutter (see `full_label_width`)
  fulls: std::collections::HashMap<&'static str, f32>,
  // the last layout `layout_memo` made, and exactly what it was made from
  memo: Option<Memo>,
  // layouts `layout_memo` really shaped (not served from its memo), for the tests
  #[cfg(test)]
  pub shaped: usize,
}

// the picture `h` px tall and its air above and below (the ext box's 32px emote in a 36px line): a line holding one
// is this tall
pub fn strut_px(h: u32) -> u32 {
  h + h / 8
}

// an in-flow box centred on the text, `w` x `h` (a picture, or the first line's invisible floor)
pub fn strut(id: u64, index: usize, w: u32, h: u32) -> InlineBox {
  InlineBox {
    id,
    kind: InlineBoxKind::InFlow,
    index,
    width: w as f32,
    height: h as f32,
    baseline: None,
    vertical_align: VerticalAlign::MIDDLE,
  }
}

struct Memo {
  text: String,
  spans: Vec<Span>,
  boxes: Vec<InlineBox>,
  width: f32,
  font_px: f32,
  line_px: f32,
  layout: TextLayout,
}

impl Text {
  pub fn new(scale: f32) -> Self {
    let mut text = Self {
      fonts: FontContext::new(),
      layouts: LayoutContext::new(),
      scale: ScaleContext::new(),
      glyphs: HashMap::new(),
      font_px: (theme::FONT_PX * scale).round(),
      line_px: (theme::LINE_PX * scale).round(),
      stripe: false,
      reverse: false,
      lit: None,
      sel: Vec::new(),
      family: None,
      families: chain(None, symbols::han("en")),
      locale: None,
      han: symbols::han("en"),
      em: None,
      plain: None,
      row: None,
      labels: std::collections::HashMap::new(),
      fulls: std::collections::HashMap::new(),
      memo: None,
      #[cfg(test)]
      shaped: 0,
    };
    text.warm_fallbacks();
    text
  }

  // fontique asks fontconfig for a fallback font on every layout, and keeps the answer only for a script
  // asked about without a locale: with one set (every language the app speaks) a latin line costs ~175us a
  // layout instead of ~6us, and a frame lays out hundreds. asking once here, locale-free, fills the entry
  // the locale'd lookups find
  fn warm_fallbacks(&mut self) {
    use parley::fontique::{FallbackKey, Script};
    for &tag in SCRIPTS {
      self.fonts.collection.fallback_families(FallbackKey::new(Script::from_bytes(*tag), None)).for_each(drop);
    }
  }

  // the width of one cell, "0" laid out in the current font and size, in px: what every dialog sizes its
  // padding by. measured once per size and font (a layout costs a font lookup, and a hover asks every turn)
  pub fn em(&mut self) -> i32 {
    if let Some(em) = self.em {
      return em;
    }
    let em = self.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    self.em = Some(em);
    em
  }

  // the height of a text line with an emote `h` px tall in it: the message box is never shorter, so it shows the
  // emote whole and nothing moves when one lands. measured once per size and font like `em`
  pub fn row(&mut self, h: u32) -> i32 {
    if let Some((_, row)) = self.row.filter(|r| r.0 == h) {
      return row;
    }
    let row = self.layout("0", &[], &[strut(u64::MAX, 1, strut_px(h), strut_px(h))], f32::MAX).height().ceil() as i32;
    self.row = Some((h, row));
    row
  }

  // a line of plain text with nothing tall in it: where its baseline is and how tall it is. the caret is this tall
  // on every line, so it is the same size on the first line's floor, with an emote, or without
  pub fn plain(&mut self) -> (f32, f32) {
    if let Some(p) = self.plain {
      return p;
    }
    let l = self.layout("0", &[], &[], f32::MAX);
    let p = l.lines().next().map_or((0.0, self.line_px), |ln| (ln.metrics().baseline, l.height()));
    self.plain = Some(p);
    p
  }

  // `row` as last measured (the bar was drawn before anything can be pointed at), for a hit test
  pub fn last_row(&self) -> i32 {
    self.row.map_or(self.line_px as i32, |r| r.1)
  }

  // the width of a fixed label in px, measured once per size and font like `em`: a button strip is placed
  // every turn the pointer moves, and a layout costs a font lookup
  pub fn label_width(&mut self, label: &'static str) -> i32 {
    if let Some(&w) = self.labels.get(label) {
      return w;
    }
    let w = self.layout(label, &[], &[], f32::MAX).width().ceil() as i32;
    self.labels.insert(label, w);
    w
  }

  // `label_width` with trailing space counted, as `layout(..).full_width()` reports it
  pub fn full_label_width(&mut self, label: &'static str) -> f32 {
    if let Some(&w) = self.fulls.get(label) {
      return w;
    }
    let w = self.layout(label, &[], &[], f32::MAX).full_width();
    self.fulls.insert(label, w);
    w
  }

  // `layout`, shaped once per distinct input: the last layout is kept with everything it was made from (text,
  // spans, boxes, width, size), and asked again for the same input it is cloned, not shaped. one key on the
  // message box asks twice (its height, then its drawing); the input is compared whole, so a changed draft,
  // width, size or font can never be answered with a stale one
  pub fn layout_memo(&mut self, text: &str, spans: &[Span], boxes: &[InlineBox], width: f32) -> TextLayout {
    if let Some(m) = &self.memo
      && m.text == text
      && m.spans == spans
      && m.boxes == boxes
      && m.width == width
      && m.font_px == self.font_px
      && m.line_px == self.line_px
    {
      return m.layout.clone();
    }
    #[cfg(test)]
    {
      self.shaped += 1;
    }
    let layout = self.layout(text, spans, boxes, width);
    match &mut self.memo {
      // the old entry's buffers are reused
      Some(m) => {
        m.text.clear();
        m.text.push_str(text);
        m.spans.clear();
        m.spans.extend_from_slice(spans);
        m.boxes.clear();
        m.boxes.extend_from_slice(boxes);
        (m.width, m.font_px, m.line_px) = (width, self.font_px, self.line_px);
        m.layout = layout.clone();
      }
      None => {
        self.memo = Some(Memo {
          text: text.to_owned(),
          spans: spans.to_vec(),
          boxes: boxes.to_vec(),
          width,
          font_px: self.font_px,
          line_px: self.line_px,
          layout: layout.clone(),
        });
      }
    }
    layout
  }

  // size or font changed: what was measured is stale
  fn remeasure(&mut self) {
    self.row = None;
    self.plain = None;
    self.em = None;
    self.labels.clear();
    self.fulls.clear();
    self.memo = None;
  }

  // the family text is set in now; None = the system monospace
  pub fn family(&self) -> Option<&str> {
    self.family.as_deref()
  }

  // the ui language (an `i18n::lang` index) the text is set in
  pub fn language(&mut self, lang: usize) {
    let code = crate::i18n::lang::CODES[lang];
    self.locale = Language::parse(&code.replace('_', "-")).ok();
    self.han = symbols::han(code);
    self.families = chain(self.family.as_deref(), self.han);
    self.remeasure();
  }

  // back to the system monospace
  pub fn use_default(&mut self) {
    self.family = None;
    self.families = chain(None, self.han);
    self.remeasure();
    self.glyphs.clear();
  }

  // every font family the system has, for the font picker (sorted, each once; DirectWrite's list on windows,
  // fontconfig's elsewhere, read by fontique)
  // families that cannot draw plain latin text (emoji, music, symbol and dingbat fonts: no a-z in their character
  // map) are left out: picking one would turn the whole chat to boxes. if none could be read, the whole list stands
  pub fn family_list(&mut self) -> Vec<String> {
    let all = crate::util::font::tidy(self.fonts.collection.family_names());
    let drawn: Vec<String> = all.iter().filter(|n| self.draws_latin(n)).cloned().collect();
    if drawn.is_empty() { all } else { drawn }
  }

  // the family's regular face maps every letter a-z
  fn draws_latin(&mut self, name: &str) -> bool {
    let Some(family) = self.fonts.collection.family_by_name(name) else { return false };
    let Some(font) = family.default_font() else { return false };
    let Some(blob) = font.load(None) else { return false };
    FontRef::from_index(blob.as_ref(), font.index() as usize)
      .is_some_and(|f| ('a'..='z').all(|c| f.charmap().map(c) != 0))
  }

  // the system's own spelling of a family it has (DirectWrite's list on windows), or None
  pub fn installed_name(&mut self, name: &str) -> Option<String> {
    let fonts = &mut self.fonts.collection;
    let id = fonts.family_id(name)?;
    fonts.family_name(id).map(str::to_owned)
  }

  // set all text in `family`, a name the font lookup gave, with the file it lives in when it knows one. the family
  // is drawn from the system fonts when they hold it; if not, its file is added the way fontique adds any font
  // file (mapped, not read in). false = parley cannot draw it, and nothing changed
  pub fn use_family(&mut self, family: &str, file: Option<&Path>) -> bool {
    let fonts = &mut self.fonts.collection;
    if fonts.family_id(family).is_none()
      && let Some(file) = file
    {
      fonts.load_fonts_from_paths([file]);
    }
    if fonts.family_id(family).is_none() {
      return false;
    }
    self.family = Some(family.into());
    self.families = chain(Some(family), self.han);
    self.remeasure();
    self.glyphs.clear();
    true
  }

  pub fn set_scale(&mut self, scale: f32) {
    self.font_px = (theme::FONT_PX * scale).round();
    self.line_px = (theme::LINE_PX * scale).round();
    self.remeasure();
    self.glyphs.clear();
  }

  pub fn layout(&mut self, text: &str, spans: &[Span], boxes: &[InlineBox], width: f32) -> TextLayout {
    self.layout_at(text, spans, boxes, width, self.line_px, (0..0, 1.0))
  }

  // how wide `s` lays out on one line, in px. nothing is 0 wide: the layout of an empty string reports one cell,
  // which put a caret at the start of a box (and the start of a picked stretch) one letter in
  pub fn width(&mut self, s: &str) -> f32 {
    if s.is_empty() { 0.0 } else { self.layout(s, &[], &[], f32::MAX).full_width() }
  }

  // `s` cut to fit `max` px of real laid-out width, ending in `…` when it had to be (a translation can run twice as
  // long as english, and cjk glyphs are wider than latin: boxes with a fixed size elide instead of overflowing)
  pub fn elide(&mut self, s: &str, max: i32) -> String {
    let fits = |t: &mut Self, s: &str| t.layout(s, &[], &[], f32::MAX).full_width().ceil() as i32 <= max;
    if s.is_empty() || fits(self, s) {
      return s.to_owned();
    }
    let cuts: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
    // the most chars that fit with the mark after them (width grows with length, so binary search)
    // (the whole of `s` did not fit, so the cut is at most before its last char)
    let (mut lo, mut hi) = (0, cuts.len() - 1);
    while lo < hi {
      let mid = (lo + hi).div_ceil(2);
      if fits(self, &format!("{}…", s[..cuts[mid]].trim_end())) {
        lo = mid;
      } else {
        hi = mid - 1;
      }
    }
    format!("{}…", s[..cuts[lo]].trim_end())
  }

  // a key hint ("j k move · space change · esc closes") that has to fit `max` px: whole `·` groups go, the
  // one before the last first (the first group and the closing one stay), so it never ends in half a word
  pub fn elide_keys(&mut self, s: &str, max: i32) -> String {
    let mut parts: Vec<&str> = s.split(" · ").collect();
    let w = |t: &mut Self, p: &[&str]| t.layout(&p.join(" · "), &[], &[], f32::MAX).full_width().ceil() as i32;
    while parts.len() > 2 && w(self, &parts) > max {
      parts.remove(parts.len() - 2);
    }
    self.elide(&parts.join(" · "), max)
  }

  // a hint of things to try ("a · b · c") that has to fit `lines` lines of `max` px: whole `·` groups go, the one before
  // the last `tail` first (the first group and the last `tail` stay), and what is left is never cut mid-word
  pub fn drop_groups(&mut self, s: &str, max: i32, lines: usize, tail: usize) -> String {
    let mut parts: Vec<&str> = s.split(" · ").collect();
    let n = |t: &mut Self, p: &[&str]| t.layout(&p.join(" · "), &[], &[], max.max(1) as f32).lines().count();
    while parts.len() > 1 + tail && n(self, &parts) > lines {
      parts.remove(parts.len() - 1 - tail);
    }
    parts.join(" · ")
  }

  // the same with each line `line` px tall (chat rows: the line-height setting)
  // `emoji` = (range, k): emoji inside the range draw k× the font size (a whole number for a chat line, the box and
  // the picker; a list row's preview is its own fraction) and their line grows to fit
  pub fn layout_at(
    &mut self,
    text: &str,
    spans: &[Span],
    boxes: &[InlineBox],
    width: f32,
    line: f32,
    emoji: (Range<usize>, f32),
  ) -> TextLayout {
    let locale = self.locale;
    // the picked family first, the system monospace behind it for what it has no glyph for, then the symbol fonts
    let mut b = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, true);
    b.push_default(StyleProperty::FontFamily(match self.families.as_slice() {
      [only] => FontFamily::Single(only.clone()),
      l => FontFamily::List(Cow::Borrowed(l)),
    }));
    b.push_default(StyleProperty::Locale(locale));
    b.push_default(StyleProperty::FontSize(self.font_px));
    b.push_default(StyleProperty::LineHeight(LineHeight::Absolute(line)));
    b.push_default(StyleProperty::Brush(Ink::default()));
    // a word wider than the line breaks where it must instead of running off the edge (the ext's
    // overflow-wrap: anywhere on chat lines and the message box)
    b.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
    for s in spans {
      b.push(StyleProperty::Brush(s.ink), s.range.clone());
      if s.bold {
        b.push(StyleProperty::FontWeight(FontWeight::BOLD), s.range.clone());
      }
      if s.ink.0 & Ink::BIG != 0 {
        b.push(StyleProperty::FontSize(self.font_px * Ink::BIG_K), s.range.clone());
        // its box shrinks by the same factor, so the bigger glyph never pushes the line taller
        b.push(StyleProperty::LineHeight(LineHeight::Absolute(line / Ink::BIG_K)), s.range.clone());
      }
    }
    // every emoji cluster goes to the emoji font: left to fallback, the monospace's own text-style ❤ ☺ 1 won, and a
    // face the monospace lacks came from the first font holding its outline (DejaVu Sans, Segoe UI Symbol), white
    for r in emoji_runs(text) {
      b.push(StyleProperty::FontFamily(FontFamily::from(GenericFamily::Emoji)), r);
    }
    if emoji.1 > 1.0 {
      let big = self.font_px * emoji.1;
      let (lo, hi) = (emoji.0.start.min(text.len()), emoji.0.end.min(text.len()));
      for r in emoji_runs(&text[lo..hi]) {
        let r = lo + r.start..lo + r.end;
        b.push(StyleProperty::FontSize(big), r.clone());
        b.push(StyleProperty::LineHeight(LineHeight::Absolute(line.max((big * 1.2).ceil()))), r);
      }
    }
    for ib in boxes {
      b.push_inline_box(ib.clone());
    }
    let mut l = b.build(text);
    l.break_all_lines(Some(width.max(1.0)));
    l.align(Alignment::Start, AlignmentOptions::default());
    l
  }

  // inline boxes are handed to `on_box` with absolute coordinates
  pub fn draw(
    &mut self,
    l: &TextLayout,
    c: &mut Canvas,
    ox: f32,
    oy: f32,
    clip: Rect,
    mut on_box: impl FnMut(&mut Canvas, &PositionedInlineBox),
  ) {
    let Self { glyphs, scale, stripe: self_stripe, reverse: self_reverse, lit, sel, .. } = self;
    let (self_stripe, self_reverse) = (*self_stripe, *self_reverse);
    let lit = lit.clone();
    // a picked glyph: its middle inside a box of the pick, on the box's line
    let picked = |gx: f32, gy: f32| sel.iter().any(|r| gx >= r[0] && gx < r[2] && gy > r[1] && gy <= r[3] + 1.0);
    for r in sel.iter() {
      let (x, y) = ((ox + r[0]).floor() as i32, (oy + r[1]).floor() as i32);
      let (w, h) = ((ox + r[2]).ceil() as i32 - x, (oy + r[3]).ceil() as i32 - y);
      c.fill(Rect::new(x, y, w, h).intersect(clip), theme::fg());
    }
    if glyphs.len() > GLYPH_CACHE_MAX {
      glyphs.clear();
    }
    for line in l.lines() {
      let m = line.metrics();
      if oy + m.block_max_coord < clip.y as f32 || oy + m.block_min_coord > clip.bottom() as f32 {
        continue;
      }
      for item in line.items() {
        let gr = match item {
          PositionedLayoutItem::GlyphRun(gr) => gr,
          PositionedLayoutItem::InlineBox(mut b) => {
            b.x += ox;
            b.y += oy;
            on_box(c, &b);
            continue;
          }
        };
        let run = gr.run();
        let font = run.font();
        let Some(fref) = FontRef::from_index(font.data.data(), font.index as usize) else {
          continue;
        };
        let size = run.font_size();
        let bold = run.synthesis().embolden();
        let ink = gr.style().brush.0;
        // a painted name is the row's art, not this pass's: unless part of it is picked
        let painted = ink & Ink::PAINTED != 0 && !self_reverse;
        if painted && sel.is_empty() {
          continue;
        }
        if ink & Ink::REVERSE != 0 && !self_reverse {
          let (x, y0, y1) = (ox + gr.offset(), oy + m.block_min_coord, oy + m.block_max_coord);
          let bar = Rect::new(x.floor() as i32, y0.floor() as i32, gr.advance().ceil() as i32, (y1 - y0).ceil() as i32);
          c.fill(bar.intersect(clip), theme::fg());
        }
        let on = lit.as_ref().is_some_and(|r| {
          let at = run.text_range();
          r.start <= at.start && at.end <= r.end
        });
        let ink = if self_reverse || on {
          theme::bg()
        } else if ink & Ink::LIFT != 0 && self_stripe {
          theme::dim_stripe()
        } else {
          ink & 0xff_ffff
        };
        let coords = run.normalized_coords();
        let key = |g: &parley::Glyph| {
          let gx = ox + g.x;
          let subx = ((gx - gx.floor()) * SUBPIXEL_STEPS) as u8;
          GlyphKey { font: font.data.id(), index: font.index, id: g.id, size: size.to_bits(), subx, bold }
        };
        // rasterize misses first (one scaler per run), then blit from the cache
        if gr.positioned_glyphs().any(|g| !glyphs.contains_key(&key(&g))) {
          let mut s =
            scale.builder(fref).size(size).hint(true).normalized_coords(coords.iter().map(|c| c.to_bits())).build();
          for g in gr.positioned_glyphs() {
            let k = key(&g);
            if let Entry::Vacant(v) = glyphs.entry(k) {
              let mut r =
                Render::new(&[Source::ColorOutline(0), Source::ColorBitmap(StrikeWith::BestFit), Source::Outline]);
              r.format(Format::Alpha).offset(Vector::new(k.subx as f32 / SUBPIXEL_STEPS, 0.0));
              if bold {
                r.embolden(size / 24.0);
              }
              v.insert(r.render(&mut s, g.id as u16).map(|img| Glyph {
                left: img.placement.left,
                top: img.placement.top,
                w: img.placement.width as i32,
                h: img.placement.height as i32,
                color: img.content == Content::Color,
                data: img.data.into_boxed_slice(),
              }));
            }
          }
        }
        for g in gr.positioned_glyphs() {
          let hit = !sel.is_empty() && picked(g.x + g.advance / 2.0, g.y);
          if painted && !hit {
            continue;
          }
          let ink = if hit { theme::bg() } else { ink };
          let fx = (ox + g.x).floor();
          let glyph = glyphs.get(&key(&g)).and_then(Option::as_ref);
          let Some(gl) = glyph else { continue };
          if gl.w == 0 || gl.h == 0 {
            continue;
          }
          let x = fx as i32 + gl.left;
          let y = (oy + g.y).round() as i32 - gl.top;
          if gl.color {
            c.rgba(x, y, gl.w, gl.h, &gl.data, clip);
          } else {
            c.mask(x, y, gl.w, gl.h, &gl.data, ink, clip);
          }
        }
      }
    }
  }
}

// the word is one emoji and nothing else (what an overlay emote can sit on)
pub fn lone_emoji(word: &str) -> bool {
  emoji_only(word) == 1
}

// `🌐0`: one emoji and a single 0, which sits on the emote or emoji before it (the web's `:code:0`). the emoji
// is what shows; a keycap (0️⃣), `🔥00` and `🔥10` are not one
pub fn emoji_overlay(word: &str) -> Option<&str> {
  word.strip_suffix('0').filter(|g| lone_emoji(g))
}

// the emoji a word is as the base of a stack: a lone emoji, or `🌐0` (drawn as the emoji, so an overlay after it
// sits on it)
pub fn emoji_base(word: &str) -> Option<&str> {
  Some(word).filter(|w| lone_emoji(w)).or_else(|| emoji_overlay(word))
}

// how many emoji the word is when it is nothing else (a word of three glued together is three); 0 for any
// other word
pub fn emoji_only(word: &str) -> usize {
  let runs = emoji_runs(word);
  let whole = runs.first().is_some_and(|r| r.start == 0)
    && runs.last().is_some_and(|r| r.end == word.len())
    && runs.windows(2).all(|w| w[0].end == w[1].start);
  if whole { runs.len() } else { 0 }
}

// every emoji cluster in `text`, for the emoji font and for scaling: pictographs, flags (a
// regional indicator pair), keycaps, and what joins on (selectors, skin tones, zwj + next, tags). a
// bmp symbol (❤ ✔ ☺) counts only with U+FE0F or when it is emoji by default; digits # * only as keycaps
pub(crate) fn emoji_runs(text: &str) -> Vec<Range<usize>> {
  let ri = |c: char| matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
  let pict = |c: char| matches!(c, '\u{1f300}'..='\u{1faff}' | '\u{1f004}' | '\u{1f0cf}' | '\u{1f18e}' | '\u{1f191}'..='\u{1f19a}' | '\u{1f201}' | '\u{1f21a}' | '\u{1f22f}' | '\u{1f232}'..='\u{1f23a}' | '\u{1f250}' | '\u{1f251}');
  let by_default = |c: char| {
    matches!(c, '\u{231a}' | '\u{231b}' | '\u{23e9}'..='\u{23ec}' | '\u{23f0}' | '\u{23f3}' | '\u{25fd}' | '\u{25fe}'
      | '\u{2614}' | '\u{2615}' | '\u{2648}'..='\u{2653}' | '\u{267f}' | '\u{2693}' | '\u{26a1}' | '\u{26aa}' | '\u{26ab}'
      | '\u{26bd}' | '\u{26be}' | '\u{26c4}' | '\u{26c5}' | '\u{26ce}' | '\u{26d4}' | '\u{26ea}' | '\u{26f2}' | '\u{26f3}'
      | '\u{26f5}' | '\u{26fa}' | '\u{26fd}' | '\u{2705}' | '\u{270a}' | '\u{270b}' | '\u{2728}' | '\u{274c}' | '\u{274e}'
      | '\u{2753}'..='\u{2755}' | '\u{2757}' | '\u{2795}'..='\u{2797}' | '\u{27b0}' | '\u{27bf}' | '\u{2b1b}' | '\u{2b1c}'
      | '\u{2b50}' | '\u{2b55}')
  };
  // a symbol that wants U+FE0F to be emoji: the bmp misc/dingbat/arrow blocks and © ® ™ ‼ ⁉ ℹ Ⓜ ▪ ▫ ▶ ◀ ◻-◾ ⤴ ⤵ ⬅-⬇ 〰 〽 ㊗ ㊙
  let symbol = |c: char| {
    matches!(c, '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2194}'..='\u{21aa}' | '\u{231a}'..='\u{23ff}'
      | '\u{24c2}' | '\u{25aa}'..='\u{25fe}' | '\u{2600}'..='\u{27bf}' | '\u{2934}' | '\u{2935}' | '\u{2b05}'..='\u{2b55}'
      | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}')
  };
  let joins = |c: char| matches!(c, '\u{fe0f}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}');
  let mut out = Vec::new();
  if text.is_ascii() {
    return out;
  }
  let mut it = text.char_indices().peekable();
  while let Some((start, c)) = it.next() {
    let mut end = start + c.len_utf8();
    let vs = |it: &mut std::iter::Peekable<std::str::CharIndices>| it.peek().is_some_and(|&(_, n)| n == '\u{fe0f}');
    let ok = if ri(c) {
      if let Some(&(i, n)) = it.peek().filter(|&&(_, n)| ri(n)) {
        end = i + n.len_utf8();
        it.next();
      }
      true
    } else if matches!(c, '0'..='9' | '#' | '*') {
      // keycap: base, optional U+FE0F, U+20E3
      let mut cl = it.clone();
      let mut e = start + 1;
      let mut cap = false;
      for (i, n) in cl.by_ref() {
        if n == '\u{fe0f}' && !cap {
          e = i + 3;
        } else {
          cap = n == '\u{20e3}';
          if cap {
            e = i + 3;
          }
          break;
        }
      }
      if cap {
        end = e;
        while it.peek().is_some_and(|&(i, _)| i < e) {
          it.next();
        }
      }
      cap
    } else {
      pict(c) || by_default(c) || (symbol(c) && vs(&mut it))
    };
    if !ok {
      continue;
    }
    loop {
      match it.peek() {
        Some(&(i, n)) if joins(n) => {
          end = i + n.len_utf8();
          it.next();
        }
        Some(&(i, '\u{200d}')) => {
          // zwj takes the next char too
          let mut cl = it.clone();
          cl.next();
          match cl.next() {
            Some((j, n)) if pict(n) || symbol(n) || by_default(n) || ri(n) => {
              end = j + n.len_utf8();
              it = cl;
            }
            _ => {
              end = i + 3;
              it.next();
              break;
            }
          }
        }
        _ => break,
      }
    }
    out.push(start..end);
  }
  out
}

// what a chat line and the message box must both draw for the same words (the `0` overlay rule): the stacks, each
// as (the lone emoji it starts on, how many emote pictures it holds, the emoji laid on it). the row's test and the
// box's test both run this one table, over a room with `pic`, `pic2` and a zero-width `lift0`
#[cfg(test)]
pub(crate) mod overlay_cases {
  pub type Shape = (Option<&'static str>, usize, &'static [&'static str]);

  pub const CASES: &[(&str, &[Shape])] = &[
    ("🔥 🌐0", &[(Some("🔥"), 0, &["🌐"])]),
    ("🔥 🌐0 🌍0", &[(Some("🔥"), 0, &["🌐", "🌍"])]),
    ("hi 🔥 🌐0", &[(Some("🔥"), 0, &["🌐"])]),
    ("🔥🌐0", &[]),
    ("pic lift0", &[(None, 2, &[])]),
    ("pic pic20", &[(None, 2, &[])]),
    ("pic 🌐0", &[(None, 1, &["🌐"])]),
    ("pic lift0 🌐0", &[(None, 2, &["🌐"])]),
    ("pic w! 🌐0", &[(None, 1, &["🌐"])]),
    ("🔥 lift0", &[(Some("🔥"), 1, &[])]),
    ("🌐0 🔥0", &[(Some("🌐"), 0, &["🔥"])]),
    ("🌐 0", &[]),
    ("🔥 🌐00", &[]),
    ("🔥 🌐0x", &[]),
    ("🔥 0️⃣", &[]),
    ("🔥 🇯🇵0", &[(Some("🔥"), 0, &["🇯🇵"])]),
    ("🔥 👍🏽0", &[(Some("🔥"), 0, &["👍🏽"])]),
    ("🔥 👨\u{200d}👩\u{200d}👧0", &[(Some("🔥"), 0, &["👨\u{200d}👩\u{200d}👧"])]),
  ];

  // an emoji with a 0 that sits on nothing is the emoji alone, never the 0: the words typed, and the words a line
  // shows for them (the row sets it as text; the box as a box with only the emoji in it)
  pub const ALONE: &[(&str, &str)] =
    &[("🌐0", "🌐"), ("hi 🌐0", "hi 🌐"), ("🌐0 hi", "🌐 hi"), ("🔥🔥 🌐0", "🔥🔥 🌐")];
}

#[cfg(test)]
mod tests {
  // a machine with no han font sets the letter as a narrow box, so there is nothing to prove. ci installs one
  // and sets HSC_NEED_HAN=1, so there a missing font fails loud instead of skipping these quietly
  fn no_han_font(han: &i32, ellipsis: &i32) -> bool {
    let none = han <= ellipsis;
    assert!(!(none && std::env::var("HSC_NEED_HAN").as_deref() == Ok("1")), "ci has no han font");
    none
  }

  // a string whose last letter is wider than the mark: it does not fit whole but fits with the last letter swapped
  // for the mark, so the search reaches its far end (it indexed one past the last letter and panicked)
  #[test]
  fn eliding_a_line_that_fits_but_for_its_wide_last_letter_does_not_overrun() {
    let mut t = super::Text::new(1.0);
    let w = |t: &mut super::Text, s: &str| t.layout(s, &[], &[], f32::MAX).full_width().ceil() as i32;
    if no_han_font(&w(&mut t, "\u{6f22}"), &w(&mut t, "\u{2026}")) {
      return;
    }
    let s = "aaaa\u{6f22}";
    let max = w(&mut t, "aaaa\u{2026}");
    assert!(w(&mut t, s) > max, "the wide letter makes it too long");
    assert_eq!(t.elide(s, max), "aaaa\u{2026}");
  }

  #[test]
  fn text_is_set_in_the_family_then_the_monospace_then_the_symbol_fonts() {
    use super::{Cow, FontFamilyName, GenericFamily, chain, symbols};
    let mono = FontFamilyName::Generic(GenericFamily::Monospace);
    let c = chain(None, &[]);
    assert_eq!(c.len(), 1 + symbols::BEHIND.len());
    assert_eq!(c[0], mono);
    let c = chain(Some("Fira Code"), &[]);
    assert_eq!((&c[0], &c[1]), (&FontFamilyName::Named(Cow::Borrowed("Fira Code")), &mono));
    let behind: Vec<_> = c[2..].iter().map(|f| format!("{f:?}")).collect();
    assert_eq!(behind.len(), symbols::BEHIND.len());
    for (got, want) in behind.iter().zip(symbols::BEHIND) {
      assert!(got.contains(want), "{got} {want}");
    }
    // windows: the gear and friends have somewhere to land that ships with windows
    if cfg!(windows) {
      assert_eq!(symbols::BEHIND[0], "Segoe UI Symbol");
    }
  }

  use super::{Text, emoji_only, emoji_runs, lone_emoji};

  #[test]
  fn a_word_wider_than_the_line_breaks_inside_it() {
    let mut t = Text::new(1.0);
    let word = "a".repeat(600);
    let l = t.layout(&word, &[], &[], 200.0);
    assert!(l.lines().count() > 5, "{} lines", l.lines().count());
    assert!(l.full_width() <= 200.0, "nothing past the edge ({})", l.full_width());
    // words that fit still break between words, never inside one
    let w = t.layout("hello ther", &[], &[], f32::MAX).full_width();
    let l = t.layout("hello there", &[], &[], w);
    assert_eq!(l.lines().count(), 2);
    assert_eq!(l.lines().next().map(|x| x.text_range()), Some(0..6));
  }

  #[test]
  fn a_key_hint_drops_whole_groups_and_keeps_the_first_and_last() {
    let mut t = Text::new(1.0);
    let hint = "j k move · space change · / search · ? keys · esc";
    let w = |t: &mut Text, s: &str| t.layout(s, &[], &[], f32::MAX).full_width().ceil() as i32;
    assert_eq!(t.elide_keys(hint, 10_000), hint);
    let max = w(&mut t, "j k move · space change · esc");
    assert_eq!(t.elide_keys(hint, max), "j k move · space change · esc");
    let tiny = w(&mut t, "j k move · esc");
    assert_eq!(t.elide_keys(hint, tiny), "j k move · esc");
  }

  #[test]
  fn elide_cuts_by_laid_out_width_and_only_when_needed() {
    let mut t = Text::new(1.0);
    let w = |t: &mut Text, s: &str| t.layout(s, &[], &[], f32::MAX).full_width().ceil() as i32;
    assert_eq!(t.elide("short", 1000), "short");
    assert_eq!(t.elide("", 5), "");
    for s in ["a long label that will not fit", "日本語のとても長いラベルです", "ممممممممممممممممممم"]
    {
      let max = w(&mut t, s) / 2;
      let e = t.elide(s, max);
      assert!(e.ends_with('…') && w(&mut t, &e) <= max, "{e:?} is {} of {max}", w(&mut t, &e));
    }
  }

  // everything but the last char fits with the mark (that char is wider than the mark): the search ends one
  // short of the whole string, it never reaches past it (a window resized to this very width crashed it)
  #[test]
  fn elide_where_only_the_last_char_does_not_fit() {
    let mut t = Text::new(1.0);
    let w = |t: &mut Text, s: &str| t.layout(s, &[], &[], f32::MAX).full_width().ceil() as i32;
    if no_han_font(&w(&mut t, "日"), &w(&mut t, "…")) {
      return;
    }
    for (s, want) in [("abcdef日", "abcdef…"), ("日本語日本語日", "日本語日本語…"), ("a日", "a…")]
    {
      let max = w(&mut t, want);
      assert!(w(&mut t, s) > max, "{s:?} must not fit for the case to hold");
      assert_eq!(t.elide(s, max), want);
    }
  }

  // every width from nothing to the whole, over latin, wide, right-to-left and mixed labels: never a panic, and
  // what comes back fits (or is the bare mark when not even that does)
  #[test]
  fn elide_at_every_width_never_panics_and_always_fits() {
    let mut t = Text::new(1.0);
    let w = |t: &mut Text, s: &str| t.layout(s, &[], &[], f32::MAX).full_width().ceil() as i32;
    for s in [
      "x",
      "ab",
      "a long label",
      "日本語のラベル",
      "שלום עולם",
      "a日b本c語",
      "emoji 😀 mix 👍🏽 end",
      "e\u{301}e\u{301}e\u{301}",
    ] {
      for max in 0..=w(&mut t, s) + 2 {
        let e = t.elide(s, max);
        assert!(w(&mut t, &e) <= max || e == "…", "{s:?} at {max}: {e:?} is {}", w(&mut t, &e));
      }
    }
  }

  // the font picker offers what can draw text: no emoji, music or symbol families (skipped where the system has
  // none of the named ones, as with the emoji test)
  #[test]
  fn the_family_list_leaves_out_what_cannot_draw_letters() {
    let mut t = Text::new(1.0);
    let all = crate::util::font::tidy(t.fonts.collection.family_names());
    let list = t.family_list();
    assert!(!list.is_empty() && list.len() <= all.len());
    for bad in ["Noto Color Emoji", "Noto Music", "Symbols Nerd Font", "Noto Emoji"] {
      if all.iter().any(|n| n == bad) {
        assert!(!list.iter().any(|n| n == bad), "{bad} cannot draw letters");
      }
    }
    for good in ["DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono"] {
      if all.iter().any(|n| n == good) {
        assert!(list.iter().any(|n| n == good), "{good} draws letters");
      }
    }
    eprintln!("font list {} of {}", list.len(), all.len());
  }

  fn scaled(s: &str) -> Vec<&str> {
    emoji_runs(s).into_iter().map(|r| &s[r]).collect()
  }

  #[test]
  fn emoji_clusters_scale_and_text_does_not() {
    for e in [
      "🌇",
      "👍🏽",
      "🇯🇵",
      "👨\u{200d}👩\u{200d}👧",
      "❤\u{fe0f}",
      "1\u{fe0f}\u{20e3}",
      "#\u{20e3}",
      "✅",
      "🏳\u{fe0f}\u{200d}🌈",
    ] {
      assert_eq!(scaled(&format!("a {e} b")), [e], "{e}");
    }
    assert_eq!(scaled("😂😂"), ["😂", "😂"]);
    assert_eq!(scaled("🇯🇵🇺🇸"), ["🇯🇵", "🇺🇸"]);
    for t in ["1", "#", "*", "12 #1", "❤", "✔ ☺", "漢字かな", "مرحبا", "plain text"] {
      assert!(scaled(t).is_empty(), "{t}");
    }
  }

  // a word that is nothing but emoji says how many pictures it is (the line's big-or-not reads it)
  #[test]
  fn a_word_of_only_emoji_counts_them() {
    assert_eq!(emoji_only("😂"), 1);
    assert_eq!(emoji_only("😂😂😂"), 3);
    assert_eq!(emoji_only("👍🏽🇯🇵👨\u{200d}👩\u{200d}👧"), 3);
    for w in ["", "hi", "hi😂", "😂!", "!😂😂", "❤", "1", "漢"] {
      assert_eq!(emoji_only(w), 0, "{w:?}");
    }
    assert!(lone_emoji("😂") && lone_emoji("❤\u{fe0f}") && !lone_emoji("😂😂") && !lone_emoji(""));
  }

  // the cell width is measured once, and again when the size changes
  #[test]
  fn the_cell_width_follows_the_size_and_is_kept_between() {
    let mut t = Text::new(1.0);
    let one = t.em();
    assert!(one > 0 && t.em() == one && t.em == Some(one), "kept");
    assert_eq!(one, t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32);
    t.set_scale(2.0);
    assert!(t.em.is_none(), "a new size is measured again");
    assert!(t.em() > one);
  }

  // every script the 34 languages use draws real glyphs (not the missing-glyph box) with the font setup the app has:
  // the system monospace, then fontconfig / directwrite fallback per script. a script the machine has no font for
  // (asked of fontconfig) is skipped, not failed
  #[test]
  fn every_script_draws_real_glyphs() {
    use parley::PositionedLayoutItem;
    let samples = [
      ("ar", "مرحبا بالعالم 123 heatsync"),
      ("he", "שלום עולם 123 heatsync"),
      ("th", "สวัสดีชาวโลก ตั้งค่า"),
      ("hi", "नमस्ते दुनिया सेटिंग"),
      ("el", "γειά σου κόσμε ρυθμίσεις"),
      ("ru", "привет мир настройки"),
      ("uk", "привіт світе налаштування ґєї"),
      ("bg", "здравей свят настройки"),
      ("ja", "こんにちは世界 設定"),
      ("ko", "안녕하세요 설정"),
      ("zh-cn", "你好世界 设置"),
      ("zh-tw", "你好世界 設定"),
      ("vi", "xin chào thế giới ặ ữ ỳ"),
      ("tr", "merhaba dünya ığş"),
      ("pl", "zażółć gęślą jaźń"),
    ];
    let mut t = Text::new(1.0);
    let mut checked = 0;
    for (lang, sample) in samples {
      if cfg!(unix) {
        let out = std::process::Command::new("fc-list").arg(format!(":lang={lang}")).arg("family").output();
        if !out.is_ok_and(|o| o.status.success() && !o.stdout.is_empty()) {
          eprintln!("skipped {lang}: no font for it here");
          continue;
        }
      }
      t.language(crate::i18n::lang::map_tag(lang).unwrap());
      let l = t.layout(sample, &[], &[], 600.0);
      let mut glyphs = 0;
      let mut rtl = false;
      for line in l.lines() {
        for item in line.items() {
          if let PositionedLayoutItem::GlyphRun(gr) = item {
            rtl |= gr.run().is_rtl();
            for g in gr.glyphs() {
              glyphs += 1;
              assert_ne!(g.id, 0, "{lang}: a missing-glyph box in {sample:?}");
            }
          }
        }
      }
      assert!(glyphs > 0, "{lang}: nothing drawn");
      // arabic and hebrew are laid out as right-to-left runs (shaped and ordered by the engine)
      assert_eq!(rtl, matches!(lang, "ar" | "he"), "{lang}: run direction");
      checked += 1;
    }
    assert!(checked > 0 || !cfg!(unix), "no script could be checked");
  }

  // an emoji by default (😂 🔥 👍🏽 🇯🇵) and one asked for with U+FE0F (❤️) draw from the colour emoji font. left
  // to fallback, a face came from the first font that held its outline (DejaVu Sans on linux, Segoe UI Symbol on
  // windows) and drew as a white line drawing. a machine with no colour emoji font is skipped, not failed
  #[test]
  fn emoji_draw_from_the_colour_font() {
    use parley::PositionedLayoutItem;
    use swash::{FontRef, tag_from_bytes};
    let colour = |f: &FontRef| [b"CBDT", b"COLR", b"sbix"].iter().any(|t| f.table(tag_from_bytes(t)).is_some());
    if cfg!(unix) {
      let out = std::process::Command::new("fc-list").args([":charset=1f602:color=true", "family"]).output();
      if !out.is_ok_and(|o| o.status.success() && !o.stdout.is_empty()) {
        eprintln!("skipped: no colour emoji font here");
        return;
      }
    }
    let mut t = Text::new(1.0);
    for e in ["😂", "🔥", "👍🏽", "🇯🇵", "❤\u{fe0f}", "1\u{fe0f}\u{20e3}", "🏳\u{fe0f}\u{200d}🌈"] {
      let s = format!("ab {e} cd");
      let l = t.layout(&s, &[], &[], 600.0);
      let at = s.find(e).unwrap();
      let mut seen = false;
      for line in l.lines() {
        for item in line.items() {
          let PositionedLayoutItem::GlyphRun(gr) = item else { continue };
          let run = gr.run();
          if !run.text_range().contains(&at) {
            continue;
          }
          let font = run.font();
          let f = FontRef::from_index(font.data.data(), font.index as usize).unwrap();
          assert!(colour(&f), "{e:?} drew from a font with no colour glyphs");
          seen = true;
        }
      }
      assert!(seen, "{e:?} not laid out");
    }
    // a plain-text symbol keeps the text font: ❤ with no selector is a text heart
    let l = t.layout("ab ❤ cd", &[], &[], 600.0);
    for line in l.lines() {
      for item in line.items() {
        let PositionedLayoutItem::GlyphRun(gr) = item else { continue };
        let font = gr.run().font();
        let f = FontRef::from_index(font.data.data(), font.index as usize).unwrap();
        assert!(!colour(&f), "a text heart drew in colour");
      }
    }
  }

  // a layout in a set language costs about what one without a locale does: the fallback font is looked up once
  // (it was ~30x, a fontconfig match on every layout, so a hover that laid out a few labels a frame took the ui
  // thread to 60%)
  #[test]
  fn a_locale_does_not_make_every_layout_ask_fontconfig() {
    let per = |t: &mut Text| {
      t.layout("hello world", &[], &[], f32::MAX);
      let a = std::time::Instant::now();
      for _ in 0..100 {
        t.layout("hello world", &[], &[], f32::MAX);
      }
      a.elapsed()
    };
    // the fastest of several runs: another test hogging the core slows one run, never all of them,
    // and the regression this guards was ~30x, far past the 4x allowed
    let per = |t: &mut Text| (0..5).map(|_| per(t)).min().expect("runs");
    let plain = per(&mut Text::new(1.0));
    for lang in [crate::i18n::lang::index("en"), crate::i18n::lang::index("de"), crate::i18n::lang::index("tr")] {
      let mut t = Text::new(1.0);
      t.language(lang.expect("a language"));
      let set = per(&mut t);
      assert!(set < plain * 4 + std::time::Duration::from_millis(2), "{lang:?}: {set:?} vs {plain:?}");
    }
  }
}
