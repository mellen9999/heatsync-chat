// the add/edit channel form, drawn over the chat. square, 1px white borders on black; buttons
// reverse on hover. emphasis is bold/reverse only
use super::canvas::{Canvas, Rect};
use super::text::{Ink, Span, Text};
use super::theme;
use crate::i18n::t as t_;
use crate::model::chan::{Ctl, Form, Stop};

const LABELS: [&str; 3] = ["twitch", "kick", "youtube"];
// the greyed hint in an empty row
fn hold(i: usize) -> &'static str {
  t_(if i == 2 { "ui.form.hold_youtube" } else { "ui.form.hold_name" })
}
const PAD: i32 = 6;
// the label column's width in ems: wide enough for `go-live toast`
const LABEL_EM: i32 = 14;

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
  // a row of the live-now list (first run)
  Live(usize),
  // a control under the fields, counted across the rows
  Ctl(usize),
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

// one row of controls as the layout needs it: whether it has a label, whether the label is longer than the label
// column (then the controls start on the line under it), and each control's width
pub struct CtlShape {
  pub label: bool,
  pub long: bool,
  pub widths: Vec<i32>,
}

pub struct Geo {
  pub panel: Rect,
  pub title: (i32, i32),
  pub rows: Vec<Row>,
  // where each control row's label goes (None: no label), then every control's box, across the rows
  pub ctl_labels: Vec<Option<(i32, i32)>>,
  pub ctls: Vec<Rect>,
  // the live-now list: its heading and a row each (empty when there is none)
  pub live_head: Option<(i32, i32)>,
  pub live: Vec<Rect>,
  pub err: (i32, i32),
  pub ok: Rect,
  pub cancel: Rect,
}

// a control's width: a toggle's letter is a square, a button is its words
pub fn ctl_shapes(t: &mut Text, f: &Form, line: i32) -> Vec<CtlShape> {
  let row = line + 2 * PAD;
  let room = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32 * LABEL_EM - PAD;
  f.ctls
    .iter()
    .map(|r| CtlShape {
      label: !r.label.is_empty(),
      long: t.layout(&r.label, &[], &[], f32::MAX).full_width().ceil() as i32 > room,
      widths: r
        .items
        .iter()
        .map(|i| match i.ctl {
          Ctl::Show(_) | Ctl::Send(_) => row,
          _ => (t.layout(&i.text, &[], &[], f32::MAX).full_width().ceil() as i32 + 4 * PAD).max(row),
        })
        .collect(),
    })
    .collect()
}

// `extras`: the platform of each extra row, in the form's order (platform order)
pub fn geo(area: Rect, line: i32, em: i32, extras: &[usize], ctl: &[CtlShape], live: usize) -> Geo {
  let row = line + 2 * PAD;
  let w = (em * 46).min(area.w - 2 * PAD).max(em * 20);
  let lw = em * LABEL_EM;
  // everything is placed from the panel's own corner (0, 0), then moved to where the panel sits
  let mut cy = PAD;
  let title = (PAD, cy);
  cy += line + 2 * PAD;
  let mut rows = Vec::with_capacity(3 + extras.len());
  let mut at = |plat: usize, extra: Option<usize>, cy: &mut i32| {
    let field = Rect::new(PAD + lw, *cy, w - 2 * PAD - lw - row - PAD, row);
    let knob = Rect::new(field.right() + PAD, *cy, row, row);
    let label = extra.is_none().then_some((PAD, *cy + PAD));
    rows.push(Row { plat, extra, label, field, knob });
    *cy += row + PAD;
  };
  for p in 0..3 {
    at(p, None, &mut cy);
    for (k, _) in extras.iter().enumerate().filter(|(_, q)| **q == p) {
      at(p, Some(k), &mut cy);
    }
  }
  // the live-now list: a dim heading, then a full-width row each, between the fields and the controls
  let live_head = (live > 0).then(|| {
    let at = (PAD, cy);
    cy += line + PAD;
    at
  });
  let mut live_rows = Vec::with_capacity(live);
  for _ in 0..live {
    live_rows.push(Rect::new(PAD, cy, w - 2 * PAD, row));
    cy += row + PAD;
  }
  // the control rows: label, then the controls in a line that wraps when the panel is narrow
  let (mut ctl_labels, mut ctls) = (Vec::with_capacity(ctl.len()), Vec::new());
  for r in ctl {
    let start = if r.label { PAD + lw } else { PAD };
    ctl_labels.push(r.label.then_some((PAD, cy + PAD)));
    let (mut cx, mut ly) = (start, if r.long { cy + row + PAD } else { cy });
    for &iw in &r.widths {
      if cx > start && cx + iw > w - PAD {
        cx = start;
        ly += row + PAD;
      }
      ctls.push(Rect::new(cx, ly, iw, row));
      cx += iw + PAD;
    }
    cy = ly + row + PAD;
  }
  let err = (PAD, cy);
  cy += ERR_LINES * line + PAD;
  let bw = em * 10;
  let (ok, cancel) = (Rect::new(PAD, cy, bw, row), Rect::new(PAD + bw + PAD, cy, bw, row));
  let h = cy + row + PAD;
  let x = area.x + ((area.w - w) / 2).max(0);
  let y = area.y + ((area.h - h) / 3).max(0);
  let mv = |r: Rect| Rect::new(r.x + x, r.y + y, r.w, r.h);
  let pt = |p: (i32, i32)| (p.0 + x, p.1 + y);
  for r in &mut rows {
    (r.field, r.knob, r.label) = (mv(r.field), mv(r.knob), r.label.map(pt));
  }
  Geo {
    panel: Rect::new(x, y, w, h),
    title: pt(title),
    rows,
    ctl_labels: ctl_labels.into_iter().map(|l| l.map(pt)).collect(),
    ctls: ctls.into_iter().map(mv).collect(),
    live_head: live_head.map(pt),
    live: live_rows.into_iter().map(mv).collect(),
    err: pt(err),
    ok: mv(ok),
    cancel: mv(cancel),
  }
}

pub fn hit(g: &Geo, x: i32, y: i32) -> Option<Hit> {
  if g.ok.contains(x, y) {
    return Some(Hit::Ok);
  }
  if g.cancel.contains(x, y) {
    return Some(Hit::Cancel);
  }
  if let Some(i) = g.ctls.iter().position(|r| r.contains(x, y)) {
    return Some(Hit::Ctl(i));
  }
  if let Some(i) = g.live.iter().position(|r| r.contains(x, y)) {
    return Some(Hit::Live(i));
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

fn em_of(t: &mut Text) -> i32 {
  t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32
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
  if !off || on {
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
  let shapes = ctl_shapes(t, f, line);
  let g = geo(area, line, em, &plats, &shapes, f.live.len());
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
        let full = f.full(r.plat).is_some();
        let hot = !full && (here == Stop::Plus(r.plat) || hover == Some(Hit::Plus(r.plat)));
        knob(c, t, r.knob, "+", hot, full, line);
      }
      Some(k) => knob(c, t, r.knob, "×", hover == Some(Hit::Drop(k)), false, line),
    }
  }
  // who is live now: each row is a channel that opens with enter or a click, white on black when it is the one in front
  if let Some(at) = g.live_head {
    put(c, t, t_("app.browse.title.top"), at, theme::dim(), false, g.panel);
  }
  for (i, (r, row)) in g.live.iter().zip(&f.live).enumerate() {
    let hot = here == Stop::Live(i) || hover == Some(Hit::Live(i));
    let (bg, ink) = if hot { (theme::fg(), theme::bg()) } else { (theme::bg(), theme::fg()) };
    boxed(c, *r, bg);
    let inner = Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
    let at_y = r.y + (r.h - line) / 2;
    let a = t.elide(&row.a, inner.w - 2 * PAD);
    let used = t.width(&a).ceil() as i32;
    let gap = em_of(t);
    put(c, t, &a, (r.x + PAD, at_y), ink, false, inner);
    // what it is playing, dim until it is the one in front
    let rest = (inner.w - 2 * PAD - used - gap).max(0);
    if rest > 0 {
      let b = t.elide(&row.b, rest);
      put(c, t, &b, (r.x + PAD + used + gap, at_y), if hot { theme::bg() } else { theme::dim() }, false, inner);
    }
  }
  // the controls: a label, then each one. a toggle shows its platform's letter bright when on, dim and lower case when off
  let mut flat = 0;
  for (ri, r) in f.ctls.iter().enumerate() {
    if let (Some(at), false) = (g.ctl_labels[ri], r.label.is_empty()) {
      put(c, t, &r.label, at, theme::fg(), false, g.panel);
    }
    for it in &r.items {
      let hot = here == Stop::Ctl(flat) || hover == Some(Hit::Ctl(flat));
      let rect = g.ctls[flat];
      match it.ctl {
        Ctl::Show(_) | Ctl::Send(_) => knob(c, t, rect, &it.text, hot, !it.on, line),
        _ => button(c, t, rect, &it.text, hot, line),
      }
      flat += 1;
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
  let go = t_(if f.edit.is_some() { "ui.form.save" } else { "ui.form.add" });
  button(c, t, g.ok, go, hover == Some(Hit::Ok), line);
  button(c, t, g.cancel, t_("ui.form.cancel"), hover == Some(Hit::Cancel), line);
  (caret, g.panel)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::chan::{CtlItem, CtlRow, Spec};
  use crate::model::message::Platform;

  // every error and the welcome line, in every language, is read whole in the default window: two lines hold it
  #[test]
  fn no_form_message_in_any_language_is_cut() {
    let mut t = Text::new(1.0);
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let g = geo(Rect::new(0, 20, 420, 760), t.line_px as i32, em, &[], &[], 0);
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
    let g = geo(area, t.line_px as i32, em, &[], &[], 0);
    assert_eq!(hit(&g, g.ok.x + 2, g.ok.y + 2), Some(Hit::Ok));
    assert_eq!(hit(&g, g.cancel.x + 2, g.cancel.y + 2), Some(Hit::Cancel));
    assert_eq!(hit(&g, g.rows[1].field.x + 2, g.rows[1].field.y + 2), Some(Hit::Field(1)));
    assert_eq!(hit(&g, 0, 0), None);
  }

  // extra rows sit under their platform, the + and x are hit, and below the buttons is the panel's edge: no hint line
  #[test]
  fn extra_rows_get_a_knob_and_the_panel_ends_under_the_buttons() {
    let mut c = Canvas::new(900, 800);
    let mut t = Text::new(1.0);
    let area = Rect::new(0, 20, 900, 760);
    let spec = Spec::from_line("a kick:k1 +b +kick:k2").unwrap();
    let mut f = Form::new(Some(1), &spec);
    let item = |ctl, text: &str, on| CtlItem { ctl, text: text.into(), on };
    let (tw, ki) = (Platform::Twitch, Platform::Kick);
    f.ctls = vec![
      CtlRow { label: "show".into(), items: vec![item(Ctl::Show(tw), "T", true), item(Ctl::Show(ki), "k", false)] },
      CtlRow { label: "send to".into(), items: vec![item(Ctl::Send(tw), "T", true), item(Ctl::Send(ki), "k", false)] },
      CtlRow {
        label: "move".into(),
        items: vec![item(Ctl::Move(false), "move left", false), item(Ctl::Move(true), "move right", false)],
      },
      CtlRow { label: "go-live toast".into(), items: vec![item(Ctl::Bell, "default", false)] },
      CtlRow { label: "mute sound and alerts here".into(), items: vec![item(Ctl::Mute, "off", false)] },
      CtlRow {
        label: String::new(),
        items: vec![item(Ctl::Sub(tw), "sub — twitch", false), item(Ctl::Sub(ki), "sub — kick", false)],
      },
    ];
    f.go(Stop::Ctl(1));
    let (_, panel) = draw(&mut c, &mut t, area, &f, "edit a", Some(Hit::Ctl(3)));
    crate::bench::dump(&c);
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let line = t.line_px as i32;
    let shapes = ctl_shapes(&mut t, &f, line);
    let g = geo(area, line, em, &[0, 1], &shapes, 0);
    assert_eq!(g.ctls.len(), 10, "every control has a box");
    assert!(g.ctls.iter().all(|r| panel.contains(r.x, r.y) && r.right() <= panel.right()));
    assert_eq!(hit(&g, g.ctls[4].x + 2, g.ctls[4].y + 2), Some(Hit::Ctl(4)));
    assert!(g.err.1 >= g.ctls[9].bottom(), "the error line comes under the controls");
    let label = g.ctl_labels[4].expect("the mute row has a label");
    assert!(g.ctls[7].y >= label.1 + t.line_px as i32, "a long label sits over its control, not under it");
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
    let g = geo(area, t.line_px as i32, em, &[], &[], 0);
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
