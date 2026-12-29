// the add/edit channel form, drawn over the chat. square, 1px white borders on black; buttons
// reverse on hover. emphasis is bold/reverse only
use super::canvas::{Canvas, Rect};
use super::text::{Ink, Span, Text};
use super::theme;
use crate::i18n::t as t_;
use crate::model::chan::{Form, Stop};

const LABELS: [&str; 3] = ["twitch", "kick", "youtube"];
// the greyed hint in an empty row
fn hold(i: usize) -> &'static str {
  t_(if i == 2 { "ui.form.hold_youtube" } else { "ui.form.hold_name" })
}
const PAD: i32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
  // a platform's own field
  Field(usize),
  // an extra row's field
  Extra(usize),
  // the + at the end of a platform's field: one more channel of it
  Plus(usize),
  // the x at the end of an extra row
  Drop(usize),
  Act(usize),
  Ok,
  Cancel,
}

// lines the error (or the welcome hint) may take: a translation runs longer than the english one-liner
const ERR_LINES: i32 = 2;

// one row of fields: a platform's own (with its label and a +) or an extra under it (indented, with an x)
pub struct Row {
  pub plat: usize,
  pub extra: Option<usize>,
  pub label: Option<(i32, i32)>,
  pub field: Rect,
  pub knob: Rect,
}

pub struct Geo {
  pub panel: Rect,
  pub title: (i32, i32),
  pub rows: Vec<Row>,
  pub err: (i32, i32),
  pub acts: Vec<Rect>,
  pub ok: Rect,
  pub cancel: Rect,
}

// `extras`: the platform of each extra row, in the form's order (platform order)
pub fn geo(area: Rect, line: i32, em: i32, n_acts: usize, extras: &[usize]) -> Geo {
  let row = line + 2 * PAD;
  let w = (em * 46).min(area.w - 2 * PAD).max(em * 20);
  let (abw, per) = (em * 14, ((w - 2 * PAD) / (em * 14 + PAD)).max(1) as usize);
  let act_rows = n_acts.div_ceil(per) as i32;
  let n_rows = 3 + extras.len() as i32;
  // title, a row per field, error lines, action rows, buttons
  let h = PAD + line + 2 * PAD + n_rows * (row + PAD) + ERR_LINES * line + PAD + act_rows * (row + PAD) + row + PAD;
  let x = area.x + ((area.w - w) / 2).max(0);
  let y = area.y + ((area.h - h) / 3).max(0);
  let panel = Rect::new(x, y, w, h);
  let lw = em * 9;
  let mut cy = y + PAD;
  let title = (x + PAD, cy);
  cy += line + 2 * PAD;
  let mut rows = Vec::with_capacity(n_rows as usize);
  let mut at = |plat: usize, extra: Option<usize>, cy: &mut i32| {
    let field = Rect::new(x + PAD + lw, *cy, w - 2 * PAD - lw - row - PAD, row);
    let knob = Rect::new(field.right() + PAD, *cy, row, row);
    let label = extra.is_none().then_some((x + PAD, *cy + PAD));
    rows.push(Row { plat, extra, label, field, knob });
    *cy += row + PAD;
  };
  for p in 0..3 {
    at(p, None, &mut cy);
    for (k, _) in extras.iter().enumerate().filter(|(_, q)| **q == p) {
      at(p, Some(k), &mut cy);
    }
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
  Geo { panel, title, rows, err, acts, ok, cancel }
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
  g.rows.iter().find_map(|r| {
    if r.knob.contains(x, y) {
      Some(r.extra.map_or(Hit::Plus(r.plat), Hit::Drop))
    } else if r.field.contains(x, y) {
      Some(r.extra.map_or(Hit::Field(r.plat), Hit::Extra))
    } else {
      None
    }
  })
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

// the + / x at the end of a row: a button's look, dimmed while the + has nowhere to go (the tab is full)
fn knob(c: &mut Canvas, t: &mut Text, r: Rect, glyph: &str, on: bool, off: bool, line: i32) {
  if !off {
    return button(c, t, r, glyph, on, line);
  }
  let d = theme::dim();
  c.fill(r, d);
  c.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), theme::bg());
  let w = t.layout(glyph, &[], &[], f32::MAX).full_width() as i32;
  put(c, t, glyph, (r.x + (r.w - w) / 2, r.y + (r.h - line) / 2), d, true, r);
}

// returns the caret rect (for the input method) and the panel
pub fn draw(c: &mut Canvas, t: &mut Text, area: Rect, f: &Form, title: &str, hover: Option<Hit>) -> (Rect, Rect) {
  let line = t.line_px as i32;
  let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
  let plats: Vec<usize> = f.extras.iter().map(|e| e.0).collect();
  let g = geo(area, line, em, f.acts.len(), &plats);
  c.fill(area, theme::bg());
  boxed(c, g.panel, theme::bg());
  let title = t.elide(title, g.panel.w - 2 * PAD);
  put(c, t, &title, g.title, theme::fg(), true, g.panel);
  let mut caret = Rect::new(g.rows[0].field.x, g.rows[0].field.y, 1, line);
  let here = f.at();
  for r in &g.rows {
    let (stop, ln) = match r.extra {
      None => (Stop::Field(r.plat), &f.fields[r.plat]),
      Some(k) => (Stop::Extra(k), &f.extras[k].1),
    };
    let on = here == stop;
    if let Some(at) = r.label {
      put(c, t, LABELS[r.plat], at, theme::fg(), here == Stop::Field(r.plat), g.panel);
    }
    let fr = r.field;
    boxed(c, fr, theme::bg());
    let inner = Rect::new(fr.x + 1, fr.y + 1, fr.w - 2, fr.h - 2);
    let at_y = fr.y + (fr.h - line) / 2;
    if ln.text.is_empty() {
      let h = t.elide(hold(r.plat), inner.w - 2 * PAD);
      put(c, t, &h, (fr.x + PAD, at_y), theme::dim(), false, inner);
    }
    // scroll the text so the caret stays inside the box
    let cx = t.width(&ln.text[..ln.cursor]).ceil() as i32;
    let shift = (cx - (inner.w - 2 * PAD)).max(0);
    put_picked(c, t, &ln.text, ln.selection(), (fr.x + PAD - shift, at_y), theme::fg(), inner);
    if on {
      let back = if ln.text.is_empty() { theme::HINT_CARET_BACK } else { 0 };
      caret = Rect::new(fr.x + PAD - shift + cx - back, at_y, 2, line);
      c.fill(caret.intersect(inner), theme::fg());
    }
    match r.extra {
      None => {
        let hot = here == Stop::Plus(r.plat) || hover == Some(Hit::Plus(r.plat));
        knob(c, t, r.knob, "+", hot, f.full(r.plat).is_some(), line);
      }
      Some(k) => knob(c, t, r.knob, "×", hover == Some(Hit::Drop(k)), false, line),
    }
  }
  // the error or the welcome hint wraps onto its second line; past that it is elided
  let room = g.panel.w - 2 * PAD;
  let (words, ink) = match (f.err, f.welcome) {
    (Some(e), _) => (e, theme::red()),
    (None, true) => (t_("ui.form.welcome"), theme::dim()),
    // nothing wrong, but a + has nowhere to go: say why
    _ => match f.cap() {
      Some(e) => (e.msg(), theme::yellow()),
      None => ("", theme::dim()),
    },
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
    button(c, t, g.acts[i], label, here == Stop::Act(i) || hover == Some(Hit::Act(i)), line);
  }
  let go = t_(if f.edit.is_some() { "ui.form.save" } else { "ui.form.add" });
  button(c, t, g.ok, go, hover == Some(Hit::Ok), line);
  button(c, t, g.cancel, t_("ui.form.cancel"), hover == Some(Hit::Cancel), line);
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
    let g = geo(Rect::new(0, 20, 420, 760), t.line_px as i32, em, 0, &[]);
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
    let g = geo(area, t.line_px as i32, em, 0, &[]);
    assert_eq!(hit(&g, g.ok.x + 2, g.ok.y + 2), Some(Hit::Ok));
    assert_eq!(hit(&g, g.cancel.x + 2, g.cancel.y + 2), Some(Hit::Cancel));
    assert_eq!(hit(&g, g.rows[1].field.x + 2, g.rows[1].field.y + 2), Some(Hit::Field(1)));
    assert_eq!(hit(&g, 0, 0), None);
  }

  // extra rows sit under their platform, the + and x are hit, and below the buttons is the panel's edge: no hint line
  #[test]
  fn extra_rows_get_a_knob_and_the_panel_ends_under_the_buttons() {
    let mut c = Canvas::new(900, 600);
    let mut t = Text::new(1.0);
    let area = Rect::new(0, 20, 900, 560);
    let spec = Spec::from_line("a kick:k1 +b +kick:k2").unwrap();
    let mut f = Form::new(Some(1), &spec);
    f.acts.push((crate::model::chan::Act::Mute, "mute pings".into()));
    let (_, panel) = draw(&mut c, &mut t, area, &f, "edit a", None);
    crate::bench::dump(&c);
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let g = geo(area, t.line_px as i32, em, 1, &[0, 1]);
    let order: Vec<_> = g.rows.iter().map(|r| (r.plat, r.extra)).collect();
    assert_eq!(order, [(0, None), (0, Some(0)), (1, None), (1, Some(1)), (2, None)]);
    assert!(g.rows.iter().all(|r| panel.contains(r.knob.x, r.knob.y) && r.knob.right() <= panel.right()));
    assert_eq!(hit(&g, g.rows[0].knob.x + 2, g.rows[0].knob.y + 2), Some(Hit::Plus(0)));
    assert_eq!(hit(&g, g.rows[1].knob.x + 2, g.rows[1].knob.y + 2), Some(Hit::Drop(0)));
    assert_eq!(hit(&g, g.rows[3].field.x + 2, g.rows[3].field.y + 2), Some(Hit::Extra(1)));
    assert!(g.rows[1].label.is_none() && g.rows[0].label.is_some(), "only a platform's own row is labelled");
    assert_eq!(g.panel.bottom(), g.ok.bottom() + PAD, "nothing under the save and cancel buttons");
    let below = Rect::new(panel.x + 2, g.ok.bottom() + 1, panel.w - 4, PAD - 2);
    let bg = theme::bg();
    assert!(
      (below.y..below.bottom()).all(|y| (below.x..below.right()).all(|x| c.px[(y * c.w + x) as usize] == bg)),
      "no hint line"
    );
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
    let g = geo(area, t.line_px as i32, em, 0, &[]);
    let field = g.rows[0].field;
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
