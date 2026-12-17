// the add/edit channel form, drawn over the chat. square, 1px white borders on black; buttons
// reverse on hover. emphasis is bold/reverse only
use super::canvas::{Canvas, Rect};
use super::text::{Ink, Span, Text};
use super::theme;
use crate::i18n::t as t_;
use crate::model::chan::Form;

const LABELS: [&str; 3] = ["twitch", "kick", "youtube"];
// the greyed hint in an empty row
fn hold(i: usize) -> &'static str {
  t_(if i == 2 { "ui.form.hold_youtube" } else { "ui.form.hold_name" })
}
const PAD: i32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
  Field(usize),
  Act(usize),
  Ok,
  Cancel,
}

// lines the error (or the welcome hint) may take: a translation runs longer than the english one-liner
const ERR_LINES: i32 = 2;

pub struct Geo {
  pub panel: Rect,
  pub title: (i32, i32),
  pub fields: [Rect; 3],
  pub labels: [(i32, i32); 3],
  pub err: (i32, i32),
  pub acts: Vec<Rect>,
  pub ok: Rect,
  pub cancel: Rect,
  pub hint: (i32, i32),
}

pub fn geo(area: Rect, line: i32, em: i32, n_acts: usize) -> Geo {
  let row = line + 2 * PAD;
  let w = (em * 46).min(area.w - 2 * PAD).max(em * 20);
  let (abw, per) = (em * 14, ((w - 2 * PAD) / (em * 14 + PAD)).max(1) as usize);
  let act_rows = n_acts.div_ceil(per) as i32;
  // title, 3 rows, error lines, action rows, buttons, hint
  let h =
    PAD + line + 2 * PAD + 3 * (row + PAD) + ERR_LINES * line + PAD + act_rows * (row + PAD) + row + PAD + line + PAD;
  let x = area.x + ((area.w - w) / 2).max(0);
  let y = area.y + ((area.h - h) / 3).max(0);
  let panel = Rect::new(x, y, w, h);
  let lw = em * 9;
  let mut cy = y + PAD;
  let title = (x + PAD, cy);
  cy += line + 2 * PAD;
  let mut fields = [Rect::new(0, 0, 0, 0); 3];
  let mut labels = [(0, 0); 3];
  for i in 0..3 {
    labels[i] = (x + PAD, cy + PAD);
    fields[i] = Rect::new(x + PAD + lw, cy, w - 2 * PAD - lw, row);
    cy += row + PAD;
  }
  let err = (x + PAD, cy);
  cy += ERR_LINES * line + PAD;
  let acts = (0..n_acts)
    .map(|i| Rect::new(x + PAD + (i % per) as i32 * (abw + PAD), cy + (i / per) as i32 * (row + PAD), abw, row))
    .collect();
  cy += act_rows * (row + PAD);
  let bw = em * 10;
  let ok = Rect::new(x + PAD, cy, bw, row);
  let cancel = Rect::new(x + PAD + bw + PAD, cy, bw, row);
  cy += row + PAD;
  Geo { panel, title, fields, labels, err, acts, ok, cancel, hint: (x + PAD, cy) }
}

pub fn hit(g: &Geo, x: i32, y: i32) -> Option<Hit> {
  if g.ok.contains(x, y) {
    return Some(Hit::Ok);
  }
  if g.cancel.contains(x, y) {
    return Some(Hit::Cancel);
  }
  if let Some(i) = g.acts.iter().position(|r| r.contains(x, y)) {
    return Some(Hit::Act(i));
  }
  g.fields.iter().position(|f| f.contains(x, y)).map(Hit::Field)
}

pub(super) fn put(c: &mut Canvas, t: &mut Text, s: &str, at: (i32, i32), ink: u32, bold: bool, clip: Rect) {
  if s.is_empty() {
    return;
  }
  let l = t.layout(s, &[Span { range: 0..s.len(), ink: Ink(ink), bold }], &[], f32::MAX);
  t.draw(&l, c, at.0 as f32, at.1 as f32, clip, |_, _| {});
}

// `s` as `put` draws it, with the picked stretch (ctrl-a) reversed: white behind it, black letters on it. the one way
// every small text field (this form, the filter bar, the screens' search and add boxes) shows what is picked
pub(super) fn put_picked(
  c: &mut Canvas,
  t: &mut Text,
  s: &str,
  pick: Option<std::ops::Range<usize>>,
  at: (i32, i32),
  ink: u32,
  clip: Rect,
) {
  let line = t.line_px as i32;
  let pick =
    pick.filter(|r| r.start < r.end && r.end <= s.len() && s.is_char_boundary(r.start) && s.is_char_boundary(r.end));
  let Some(r) = pick else { return put(c, t, s, at, ink, false, clip) };
  let (x0, x1) = (t.width(&s[..r.start]), t.width(&s[..r.end]));
  c.fill(Rect::new(at.0 + x0 as i32, at.1, (x1 - x0).ceil() as i32, line).intersect(clip), theme::fg());
  let span = |range: std::ops::Range<usize>, ink: u32| Span { range, ink: Ink(ink), bold: false };
  let mut spans = Vec::new();
  if r.start > 0 {
    spans.push(span(0..r.start, ink));
  }
  spans.push(span(r.clone(), theme::bg()));
  if r.end < s.len() {
    spans.push(span(r.end..s.len(), ink));
  }
  let l = t.layout(s, &spans, &[], f32::MAX);
  t.draw(&l, c, at.0 as f32, at.1 as f32, clip, |_, _| {});
}

pub(super) fn boxed(c: &mut Canvas, r: Rect, bg: u32) {
  c.fill(r, theme::fg());
  c.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), bg);
}

pub(super) fn button(c: &mut Canvas, t: &mut Text, r: Rect, label: &str, on: bool, line: i32) {
  let (bg, fg) = if on { (theme::fg(), theme::bg()) } else { (theme::bg(), theme::fg()) };
  boxed(c, r, bg);
  // a translation can outgrow the box: elide it rather than spill over the edge
  let label = &t.elide(label, r.w - 4);
  let w = t.layout(label, &[], &[], f32::MAX).full_width() as i32;
  put(c, t, label, (r.x + (r.w - w) / 2, r.y + (r.h - line) / 2), fg, true, r);
}

// returns the caret rect (for the input method) and the panel
pub fn draw(c: &mut Canvas, t: &mut Text, area: Rect, f: &Form, title: &str, hover: Option<Hit>) -> (Rect, Rect) {
  let line = t.line_px as i32;
  let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
  let g = geo(area, line, em, f.acts.len());
  c.fill(area, theme::bg());
  boxed(c, g.panel, theme::bg());
  let title = t.elide(title, g.panel.w - 2 * PAD);
  put(c, t, &title, g.title, theme::fg(), true, g.panel);
  let mut caret = Rect::new(g.fields[0].x, g.fields[0].y, 1, line);
  #[allow(clippy::needless_range_loop)] // i walks four parallel tables
  for i in 0..3 {
    let on = f.focus == i;
    put(c, t, LABELS[i], g.labels[i], theme::fg(), on, g.panel);
    let r = g.fields[i];
    boxed(c, r, theme::bg());
    let inner = Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
    let ln = &f.fields[i];
    let at_y = r.y + (r.h - line) / 2;
    if ln.text.is_empty() {
      let h = t.elide(hold(i), inner.w - 2 * PAD);
      put(c, t, &h, (r.x + PAD, at_y), theme::dim(), false, inner);
    }
    // scroll the text so the caret stays inside the box
    let cx = t.width(&ln.text[..ln.cursor]).ceil() as i32;
    let shift = (cx - (inner.w - 2 * PAD)).max(0);
    put_picked(c, t, &ln.text, ln.selection(), (r.x + PAD - shift, at_y), theme::fg(), inner);
    if on {
      let back = if ln.text.is_empty() { theme::HINT_CARET_BACK } else { 0 };
      caret = Rect::new(r.x + PAD - shift + cx - back, at_y, 2, line);
      c.fill(caret.intersect(inner), theme::fg());
    }
  }
  // the error or the welcome hint wraps onto its second line; past that it is elided
  let room = g.panel.w - 2 * PAD;
  let (words, ink) = match (f.err, f.welcome) {
    (Some(e), _) => (e, theme::red()),
    (None, true) => (t_("ui.form.welcome"), theme::dim()),
    // nothing wrong: the way to add a second channel of a platform, where a person looks when typing
    _ => (t_("ui.form.hint_more"), theme::dim()),
  };
  if !words.is_empty() {
    let l = t.layout(words, &[], &[], room as f32);
    let rows: Vec<&str> = l.lines().map(|x| words[x.text_range()].trim()).collect();
    for (i, w) in rows.iter().take(ERR_LINES as usize).enumerate() {
      let last = i + 1 == ERR_LINES as usize && rows.len() > ERR_LINES as usize;
      let shown = if last { t.elide(&rows[i..].join(" "), room) } else { (*w).to_owned() };
      put(c, t, &shown, (g.err.0, g.err.1 + i as i32 * line), ink, false, g.panel);
    }
  }
  for (i, (_, label)) in f.acts.iter().enumerate() {
    button(c, t, g.acts[i], label, f.focus == 3 + i || hover == Some(Hit::Act(i)), line);
  }
  let go = t_(if f.edit.is_some() { "ui.form.save" } else { "ui.form.add" });
  button(c, t, g.ok, go, hover == Some(Hit::Ok), line);
  button(c, t, g.cancel, t_("ui.form.cancel"), hover == Some(Hit::Cancel), line);
  let hint = t.elide_keys(t_(if f.acts.is_empty() { "ui.form.hint_fields" } else { "ui.form.hint_buttons" }), room);
  put(c, t, &hint, g.hint, theme::dim(), false, g.panel);
  (caret, g.panel)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::chan::Spec;

  // every error and the welcome line, in every language, is read whole in the default window: two lines hold it
  #[test]
  fn no_form_message_in_any_language_is_cut() {
    let mut t = Text::new(1.0);
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let g = geo(Rect::new(0, 20, 420, 760), t.line_px as i32, em, 0);
    let room = (g.panel.w - 2 * PAD) as f32;
    for i in 0..crate::i18n::lang::CODES.len() {
      for k in [
        "chat1.chan.err.empty",
        "chat1.chan.err.invalid",
        "chat1.chan.err.yt_handle",
        "chat1.chan.err.yt_video",
        "chat1.chan.err.reserved",
        "chat1.chan.err.twitch_exists",
        "chat1.chan.err.kick_exists",
        "chat1.chan.err.youtube_exists",
        "chat1.chan.err.too_many",
        "chat1.chan.err.too_many_youtube",
        "ui.form.welcome",
        "ui.form.hint_more",
      ] {
        let v = crate::i18n::raw(i, k).unwrap();
        let n = t.layout(v, &[], &[], room).lines().count();
        assert!(n <= ERR_LINES as usize, "{} {k} takes {n} lines: {v}", crate::i18n::lang::CODES[i]);
      }
    }
  }

  #[test]
  fn draws_inside_the_area_and_hits_map() {
    let mut c = Canvas::new(900, 600);
    let mut t = Text::new(1.0);
    let area = Rect::new(0, 20, 900, 500);
    let f = Form::new(None, &Spec::default());
    let (_, panel) = draw(&mut c, &mut t, area, &f, "add channel", Some(Hit::Ok));
    assert!(panel.x >= 0 && panel.right() <= 900 && panel.y >= area.y && panel.bottom() <= area.bottom());
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let g = geo(area, t.line_px as i32, em, 0);
    assert_eq!(hit(&g, g.ok.x + 2, g.ok.y + 2), Some(Hit::Ok));
    assert_eq!(hit(&g, g.cancel.x + 2, g.cancel.y + 2), Some(Hit::Cancel));
    assert_eq!(hit(&g, g.fields[1].x + 2, g.fields[1].y + 2), Some(Hit::Field(1)));
    assert_eq!(hit(&g, 0, 0), None);
  }

  // "channel name" read "dhannel name" on the first screen of a new install: the caret stood on the c
  #[test]
  fn over_a_hint_the_caret_stands_clear_of_the_first_letter() {
    let mut c = Canvas::new(900, 600);
    let mut t = Text::new(1.0);
    let area = Rect::new(0, 20, 900, 500);
    let f = Form::new(None, &Spec::default());
    let (caret, _) = draw(&mut c, &mut t, area, &f, "add channel", None);
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let g = geo(area, t.line_px as i32, em, 0);
    let field = g.fields[0];
    let bg = theme::bg();
    let drawn = |r: Rect| {
      (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .filter(|&(x, y)| c.px[(y * c.w + x) as usize] != bg)
        .count()
    };
    assert!(
      caret.x > field.x && caret.right() < field.x + PAD,
      "the caret is inside the box, before the text: {caret:?} in {field:?}"
    );
    assert_eq!(drawn(caret), (caret.w * caret.h) as usize, "the caret is whole");
    assert_eq!(
      drawn(Rect::new(caret.right(), caret.y, 1, caret.h)),
      0,
      "an empty column between the caret and the first letter"
    );
    assert!(drawn(Rect::new(caret.right() + 1, caret.y, 12, caret.h)) > 0, "and the hint starts right after it");
  }

  // ctrl-a in any small text field: the reversed block starts under the first letter, not one letter in (where
  // it left the first letter black on black)
  #[test]
  fn a_stretch_picked_from_the_start_is_reversed_from_the_first_letter() {
    let mut t = Text::new(1.0);
    let line = t.line_px as i32;
    let cell = t.width("a").ceil() as i32;
    assert_eq!(t.width(""), 0.0, "nothing is 0 wide");
    let clip = Rect::new(0, 0, 200, line);
    let mut c = Canvas::new(200, line);
    put_picked(&mut c, &mut t, "abc", Some(0..3), (10, 0), theme::fg(), clip);
    let lit = |x: i32| (0..line).filter(|&y| c.px[(y * c.w + x) as usize] != theme::bg()).count() as i32;
    assert_eq!(lit(9), 0, "nothing before the text");
    assert!(lit(10) >= line - 2, "the block starts at the text's origin");
    // measured, not 3 cells: a letter is not a whole number of pixels wide in every font
    let end = 10 + t.width("abc").ceil() as i32;
    assert!(lit(end - 1) >= line - 6, "and runs to the end of the third letter");
    assert_eq!(lit(end + 1), 0, "no further");
    // picked from the middle: the first letter keeps its own ink on the plain ground
    let mut c = Canvas::new(200, line);
    put_picked(&mut c, &mut t, "abc", Some(1..3), (10, 0), theme::fg(), clip);
    let lit = |x: i32| (0..line).filter(|&y| c.px[(y * c.w + x) as usize] != theme::bg()).count() as i32;
    assert!(lit(10 + cell / 2) < line - 6, "the a is not in the block");
    assert!(lit(10 + cell + 1) >= line - 6, "the block starts at the b");
  }

  #[test]
  fn the_english_hints_fit_the_panel_whole() {
    let mut t = Text::new(1.0);
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let g = geo(Rect::new(0, 20, 420, 700), t.line_px as i32, em, 0);
    for k in ["ui.form.hint_fields", "ui.form.hint_buttons"] {
      let s = t_(k);
      // 40 letters is what a 420 wide window's panel holds at the default size
      assert!(s.chars().count() <= 40, "{k} is {} letters, too long for a narrow panel", s.chars().count());
      assert_eq!(&*t.elide(s, g.panel.w - 2 * PAD), s, "{k} is cut short");
    }
  }

  // an error line is one line in the panel: at 420 wide it holds about 40 letters, and a cut error loses its advice
  #[test]
  fn the_english_errors_fit_a_narrow_panel() {
    for k in [
      "empty",
      "invalid",
      "kick_exists",
      "reserved",
      "too_many",
      "too_many_youtube",
      "twitch_exists",
      "youtube_exists",
      "yt_handle",
    ] {
      let s = t_(&format!("chat1.chan.err.{k}"));
      assert!(s.chars().count() <= 40, "{k} is {} letters, cut at 420 wide: {s}", s.chars().count());
    }
  }
}
