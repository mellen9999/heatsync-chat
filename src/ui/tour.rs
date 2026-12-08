// the first-run tour card, drawn over the chat: a square white-bordered panel, the title bold, a few dim-free lines,
// on the last card the switches as `on`/`off` rows, then back / next / skip as buttons that reverse on hover
use super::canvas::{Canvas, Rect};
use super::form::{boxed, button, put};
use super::text::{Ink, Span, Text};
use super::theme;
use crate::i18n::{f, t as tr};
use crate::model::tour::{CARDS, MAX_ROWS, Tour};

const PAD: i32 = 6;
// lines under the switches for what the focused one does (a short tip, wrapped)
const TIP_LINES: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
  Back,
  Next,
  Skip,
  // a switch row
  Row(usize),
}

pub struct Geo {
  pub panel: Rect,
  pub title: (i32, i32),
  pub lines: (i32, i32),
  pub rows: [Rect; MAX_ROWS],
  pub tip: Rect,
  pub back: Rect,
  pub next: Rect,
  pub skip: Rect,
  pub hint: (i32, i32),
}

fn card_w(area: Rect, em: i32) -> i32 {
  (em * 48).min(area.w - 2 * PAD).max(em * 24)
}

// the card's words as lines that fit it: a translation runs longer than the english the card was drawn for, and
// the card cuts anything wider than itself at its edge, so a long line wraps onto the next instead
pub fn body(t: &mut Text, area: Rect, em: i32, tour: &Tour) -> Vec<String> {
  let width = (card_w(area, em) - 2 * PAD) as f32;
  wrap(t, CARDS[tour.at].lines.iter().map(|k| tr(k)), width)
}

fn wrap<'a>(t: &mut Text, lines: impl Iterator<Item = &'a str>, width: f32) -> Vec<String> {
  let mut out = Vec::new();
  for s in lines {
    let l = t.layout(s, &[], &[], width);
    let before = out.len();
    out.extend(l.lines().map(|x| s[x.text_range()].trim().to_owned()).filter(|x| !x.is_empty()));
    if out.len() == before {
      out.push(s.to_owned());
    }
  }
  out
}

// `lines`: how many text lines the card holds as wrapped (`body`)
pub fn geo(area: Rect, line: i32, em: i32, lines: usize, tour: &Tour) -> Geo {
  let row = line + 2 * PAD;
  let w = card_w(area, em);
  let n = lines as i32;
  let nrows = tour.rows().len();
  let sw = if nrows > 0 { nrows as i32 * (row + PAD) + TIP_LINES * line + PAD } else { 0 };
  // counter + title, the lines, switches and what the picked one does, buttons, hint
  let h = PAD + line + 2 * PAD + n * line + PAD + sw + row + PAD + line + PAD;
  let (x, y) = (area.x + ((area.w - w) / 2).max(0), area.y + ((area.h - h) / 3).max(0));
  let mut cy = y + PAD;
  let title = (x + PAD, cy);
  cy += line + 2 * PAD;
  let lines = (x + PAD, cy);
  cy += n * line + PAD;
  let mut rows = [Rect::new(0, 0, 0, 0); MAX_ROWS];
  let mut tip = Rect::new(0, 0, 0, 0);
  if nrows > 0 {
    for r in rows.iter_mut().take(nrows) {
      *r = Rect::new(x + PAD, cy, w - 2 * PAD, row);
      cy += row + PAD;
    }
    tip = Rect::new(x + PAD, cy, w - 2 * PAD, TIP_LINES * line);
    cy += TIP_LINES * line + PAD;
  }
  let bw = em * 9;
  let back = Rect::new(x + PAD, cy, bw, row);
  let next = Rect::new(x + PAD + bw + PAD, cy, bw, row);
  let skip = Rect::new(x + w - PAD - bw, cy, bw, row);
  cy += row + PAD;
  Geo { panel: Rect::new(x, y, w, h), title, lines, rows, tip, back, next, skip, hint: (x + PAD, cy) }
}

pub fn hit(g: &Geo, tour: &Tour, x: i32, y: i32) -> Option<Hit> {
  if g.next.contains(x, y) {
    return Some(Hit::Next);
  }
  if g.back.contains(x, y) && tour.at > 0 {
    return Some(Hit::Back);
  }
  if g.skip.contains(x, y) {
    return Some(Hit::Skip);
  }
  g.rows.iter().take(tour.rows().len()).position(|r| r.contains(x, y)).map(Hit::Row)
}

// a card's switches: each one's label and whether it is on, and what the picked one does
pub struct Switches<'a> {
  pub rows: &'a [(&'a str, bool)],
  pub tip: &'a str,
}

// `sw`: the switches. `pointer` reverses the button under it. `target`: what the card
// is about, the yellow arrow points at it
pub fn draw(
  c: &mut Canvas,
  t: &mut Text,
  area: Rect,
  tour: &Tour,
  sw: &Switches,
  pointer: (i32, i32),
  target: Option<Rect>,
) {
  let line = t.line_px as i32;
  let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
  let words = body(t, area, em, tour);
  let g = geo(area, line, em, words.len(), tour);
  let under = hit(&g, tour, pointer.0, pointer.1);
  let card = &CARDS[tour.at];
  // a card that changes the look leaves the chat showing around it
  if !tour.see_through() {
    c.fill(area, theme::BLACK);
  }
  boxed(c, g.panel, theme::BLACK);
  let head = f(
    "settings.tour.counter",
    &[("n", &(tour.at + 1).to_string()), ("total", &CARDS.len().to_string()), ("title", tr(card.title))],
  );
  put(c, t, &head, g.title, theme::WHITE, true, g.panel);
  for (i, l) in words.iter().enumerate() {
    put(c, t, l, (g.lines.0, g.lines.1 + i as i32 * line), theme::WHITE, false, g.panel);
  }
  if !tour.rows().is_empty() {
    for (i, (label, on)) in sw.rows.iter().enumerate() {
      let hot = tour.row == i || under == Some(Hit::Row(i));
      let (bg, fg) = if hot { (theme::WHITE, theme::BLACK) } else { (theme::BLACK, theme::WHITE) };
      let r = g.rows[i];
      boxed(c, r, bg);
      let at_y = r.y + (r.h - line) / 2;
      put(c, t, label, (r.x + PAD, at_y), fg, false, r);
      let state = tr(if *on { "settings.tour.on" } else { "settings.tour.off" });
      let sw = t.layout(state, &[], &[], f32::MAX).full_width().ceil() as i32;
      put(c, t, state, (r.right() - PAD - sw, at_y), fg, true, r);
    }
    // what the picked switch does, in plain words: "vi mode" alone tells a newcomer nothing
    let l =
      t.layout(sw.tip, &[Span { range: 0..sw.tip.len(), ink: Ink(theme::DIM), bold: false }], &[], g.tip.w as f32);
    t.draw(&l, c, g.tip.x as f32, g.tip.y as f32, g.tip, |_, _| {});
  }
  let word = tr(if tour.last() { "settings.tour.done" } else { "settings.tour.next" });
  if tour.at > 0 {
    button(c, t, g.back, tr("settings.tour.back"), under == Some(Hit::Back), line);
  }
  button(c, t, g.next, word, under == Some(Hit::Next), line);
  button(c, t, g.skip, tr("settings.tour.skip"), under == Some(Hit::Skip), line);
  let hint = tr(match () {
    _ if tour.last() => "settings.tour.hint_last",
    _ if tour.see_through() => "settings.tour.hint_look",
    _ => "settings.tour.hint",
  });
  // whole `·` groups give way before the card's edge cuts a word
  let hint = t.elide_keys(hint, g.panel.w - 2 * PAD);
  put(c, t, &hint, g.hint, theme::DIM, false, g.panel);
  super::tour_arrow::draw(c, t, area, g.panel, target);
}

#[cfg(test)]
mod tests {
  use super::*;

  // every card line in every language, at the default window: none runs past the card's edge, none loses a word
  #[test]
  fn no_card_line_in_any_language_is_wider_than_the_card() {
    let mut t = Text::new(1.0);
    let em = t.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let width = (card_w(Rect::new(0, 0, 420, 700), em) - 2 * PAD) as f32;
    let mut wrapped = 0;
    for i in 0..crate::i18n::lang::CODES.len() {
      for card in CARDS.iter() {
        let texts: Vec<&str> = card.lines.iter().map(|k| crate::i18n::raw(i, k).unwrap()).collect();
        let out = wrap(&mut t, texts.iter().copied(), width);
        let words = |v: &[&str]| v.iter().flat_map(|s| s.split_whitespace()).map(str::to_owned).collect::<Vec<_>>();
        let got: Vec<&str> = out.iter().map(String::as_str).collect();
        assert_eq!(words(&got), words(&texts), "{} loses words", crate::i18n::lang::CODES[i]);
        wrapped += out.len() - texts.len();
        for l in &out {
          let w = t.layout(l, &[], &[], f32::MAX).full_width();
          // (one long word can't wrap; none of ours is that long)
          assert!(w <= width + 1.0, "{} {l:?} is {w}px of {width}", crate::i18n::lang::CODES[i]);
        }
      }
    }
    assert!(wrapped > 20, "longer translations did wrap ({wrapped} extra lines)");
  }

  #[test]
  fn the_card_fits_a_phone_wide_window_and_its_buttons_are_reachable() {
    let area = Rect::new(0, 0, 420, 700);
    let mut tour = Tour::default();
    for at in 0..CARDS.len() {
      tour.at = at;
      let g = geo(area, 16, 8, CARDS[tour.at].lines.len(), &tour);
      assert!(g.panel.x >= 0 && g.panel.right() <= area.w && g.panel.bottom() <= area.h, "card {at}");
      for r in [g.back, g.next, g.skip] {
        assert!(r.x >= g.panel.x && r.right() <= g.panel.right() && r.bottom() <= g.panel.bottom());
      }
      assert_eq!(hit(&g, &tour, g.next.x + 1, g.next.y + 1), Some(Hit::Next));
      assert_eq!(hit(&g, &tour, g.skip.x + 1, g.skip.y + 1), Some(Hit::Skip));
      let back = hit(&g, &tour, g.back.x + 1, g.back.y + 1);
      assert_eq!(back, if at == 0 { None } else { Some(Hit::Back) }, "no back on the first card");
    }
  }

  // card 6 says what the picked switch does under it, and its key hint is cut by whole groups, never mid-word
  #[test]
  fn the_last_card_explains_the_picked_switch() {
    let area = Rect::new(0, 0, 420, 700);
    let mut text = Text::new(1.0);
    let tour = Tour { at: CARDS.len() - 1, row: 1 };
    let line = text.line_px as i32;
    let em = text.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
    let g = geo(area, line, em, CARDS[tour.at].lines.len(), &tour);
    assert!(g.tip.y >= g.rows[1].bottom() && g.tip.bottom() <= g.hint.1 && g.tip.right() <= g.panel.right());
    let mut ink_in_tip = |tip: &str| {
      let mut c = Canvas::new(420, 700);
      let rows = [("timestamps", false), ("vi mode", false)];
      draw(&mut c, &mut text, area, &tour, &Switches { rows: &rows, tip }, (0, 0), None);
      (g.tip.y..g.tip.bottom())
        .flat_map(|y| (g.tip.x..g.tip.right()).map(move |x| (x, y)))
        .any(|(x, y)| c.px[(y * 420 + x) as usize] == theme::DIM)
    };
    assert!(ink_in_tip("vim keys on the message box, space then a key for the chat"));
    assert!(!ink_in_tip(""));
  }

  #[test]
  fn switch_rows_exist_only_on_the_cards_that_have_them() {
    let area = Rect::new(0, 0, 420, 700);
    let mut tour = Tour { at: CARDS.len() - 1, row: 0 };
    let g = geo(area, 16, 8, CARDS[tour.at].lines.len(), &tour);
    assert_eq!(hit(&g, &tour, g.rows[1].x + 2, g.rows[1].y + 2), Some(Hit::Row(1)));
    tour.at = 0;
    let g = geo(area, 16, 8, CARDS[tour.at].lines.len(), &tour);
    assert_eq!(hit(&g, &tour, g.rows[1].x + 2, g.rows[1].y + 2), Some(Hit::Row(1)), "the look card has two");
    tour.at = 2;
    let g = geo(area, 16, 8, CARDS[tour.at].lines.len(), &tour);
    assert_eq!(hit(&g, &tour, g.rows[1].x + 2, g.rows[1].y + 2), None);
  }
}
