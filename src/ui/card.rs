// the user card (ext profile-card.js): a square box over the chat with the person's name, what heatsync
// knows about them, what they said here lately, and a menu of things to do. text is drawn as one block;
// the actions are a Menu inside the box so keys, mouse and hover work like every other menu
use super::canvas::{Canvas, Rect};
use super::menu::Menu;
use super::name_art::place::{self, Worn};
use super::res::Res;
use super::text::{Ink, Span, Text};
use super::theme;
use crate::cosmetics::id::PaintId;
use crate::cosmetics::paint::Paint;
use crate::i18n::t;
use std::sync::Arc;

const PAD: i32 = 8;
// the label column is at least this many cells wide, and as wide as its longest label (translations run long)
const LABEL_W: usize = 10;
const RECENT_MAX: usize = 140;
// a note is up to 2000 chars; the card shows the first of it (it wraps)
const NOTE_SHOWN: usize = 600;

pub struct View<'a> {
  pub nick: &'a str,
  pub color: u32,
  // the paint their name wears, as a chat row draws it (hidden paints and 7tv-off already left out); None = the
  // plain colour
  pub paint: Option<(&'a PaintId, &'a Arc<Paint>)>,
  // "he/they" beside the name (ext .hs-card-pronouns, white); None = unknown or switched off
  pub pronouns: Option<&'a str>,
  // an active plus member's sub words ("heatsync sub · 14 months") and their color; None = not one
  pub sub: Option<(&'a str, u32)>,
  // dim words after the name ("esc closes"); empty = none
  pub hint: &'a str,
  // "[T] " style platform tag and its color
  pub tag: (&'static str, u32),
  pub rows: &'a [(&'static str, String)],
  // loading / failed / not on heatsync
  pub note: Option<&'a str>,
  // the note is a failed lookup: red, where the others sit white
  pub bad: bool,
  // your private note on them (ext card notes section)
  pub mine: Option<&'a str>,
  // (time, text), oldest first
  pub recent: &'a [(String, &'a str)],
}

// a fact's value: the follow rows and a partner / staff type in their tone (you follow cyan, they follow magenta,
// mutual yellow, as the ext's sheet and the tui draw them), every other value white like the ext's card
fn value_ink(label: &str, value: &str) -> u32 {
  match label {
    "rel" => theme::yellow(),
    "you" => theme::cyan(),
    "they" => theme::magenta(),
    "type" if value == t("chat1.card.type.partner") || value == t("chat1.card.type.admin") => theme::magenta(),
    "type" => theme::yellow(),
    _ => theme::fg(),
  }
}

// a recent line as one line: control chars are spaces, a run of spaces shows as one and the ends are trimmed (the
// chat row's rule), then cut to RECENT_MAX chars
fn one_line(s: &str) -> String {
  let flat: String = crate::util::blank(s).collect();
  let mut out = String::new();
  for w in flat.split_whitespace() {
    if !out.is_empty() {
      out.push(' ');
    }
    out.push_str(w);
    if out.chars().count() >= RECENT_MAX {
      break;
    }
  }
  out.chars().take(RECENT_MAX).collect()
}

// `label` padded with spaces out to `col` px of real laid-out width (at least one space after it)
fn padded(text: &mut Text, label: &str, col: f32, cell: f32) -> String {
  let w = text.layout(label, &[], &[], f32::MAX).full_width();
  format!("{label}{}", " ".repeat((((col - w) / cell).round() as i64).max(1) as usize))
}

// the card's words: name line, then the label: value rows, then a note when there is one
pub fn head(text: &mut Text, v: &View) -> (String, Vec<Span>) {
  let cell = text.layout(" ", &[], &[], f32::MAX).full_width().max(1.0);
  let mut col = cell * LABEL_W as f32;
  let mine = t("ui.card.note");
  for l in v.rows.iter().map(|r| r.0).chain(v.mine.map(|_| mine)) {
    col = col.max(text.layout(l, &[], &[], f32::MAX).full_width() + cell);
  }
  let mut s = String::new();
  let mut spans: Vec<Span> = Vec::new();
  let mut put = |s: &mut String, t: &str, ink: u32, bold: bool| {
    let a = s.len();
    s.push_str(t);
    spans.push(Span { range: a..s.len(), ink: Ink(ink), bold });
  };
  // a painted name's glyphs are left to its bitmap (`draw`), as in a chat row
  let tag = if v.paint.is_some() { Ink::PAINTED } else { 0 };
  put(&mut s, v.nick, v.color | tag, true);
  if let Some(p) = v.pronouns {
    put(&mut s, " ", theme::fg(), false);
    put(&mut s, p, theme::fg(), false);
  }
  if let Some((words, ink)) = v.sub {
    put(&mut s, " ", theme::fg(), false);
    put(&mut s, words, ink, false);
  }
  put(&mut s, "  ", theme::fg(), false);
  put(&mut s, v.tag.0.trim_end(), v.tag.1, true);
  if !v.hint.is_empty() {
    put(&mut s, "   ", theme::fg(), false);
    put(&mut s, v.hint, theme::dim(), false);
  }
  s.push('\n');
  for (label, value) in v.rows {
    put(&mut s, &padded(text, label, col, cell), theme::fg(), false);
    put(&mut s, value, value_ink(label, value), false);
    s.push('\n');
  }
  if let Some(n) = v.note {
    put(&mut s, n, if v.bad { theme::red() } else { theme::fg() }, false);
    s.push('\n');
  }
  if let Some(n) = v.mine {
    put(&mut s, &padded(text, mine, col, cell), theme::fg(), false);
    let shown: String = n.chars().take(NOTE_SHOWN).collect();
    put(&mut s, &shown, theme::fg(), false);
    if shown.len() < n.len() {
      put(&mut s, "…", theme::fg(), false);
    }
    s.push('\n');
  }
  (s, spans)
}

// the whole card; returns its rect so the caller can tell a click outside it
pub fn draw<T: Copy>(c: &mut Canvas, res: &mut Res, area: Rect, v: &View, menu: &mut Menu<T>) -> Rect {
  let Res { text, images, arts, .. } = res;
  let (mut s, mut spans) = head(text, v);
  let mut put = |s: &mut String, t: &str, ink: u32, bold: bool| {
    let a = s.len();
    s.push_str(t);
    spans.push(Span { range: a..s.len(), ink: Ink(ink), bold });
  };
  s.push('\n');
  put(&mut s, if v.recent.is_empty() { t("ui.card.none_seen") } else { t("ui.card.this_session") }, theme::fg(), false);
  s.push('\n');
  for (when, body) in v.recent {
    put(&mut s, &format!("{when} "), theme::fg(), false);
    put(&mut s, &one_line(body), theme::fg(), false);
    s.push('\n');
  }
  let line = text.line_px as i32;
  let w = ((text.font_px * 0.62) as i32 * 72).min(area.w - 16).max(120);
  let layout = text.layout(&s, &spans, &[], (w - 2 * PAD) as f32);
  let menu_h = line * menu.items.len() as i32 + 2;
  let h = (layout.height().ceil() as i32 + 2 * PAD + 2 + menu_h).min(area.h - 8);
  let r = Rect::new(area.x + (area.w - w) / 2, area.y + 8, w, h);
  c.fill(r, theme::fg());
  let inner = Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
  c.fill(inner, theme::bg());
  let (ox, oy) = ((inner.x + PAD) as f32, (inner.y + PAD) as f32);
  text.draw(&layout, c, ox, oy, inner, |_, _| {});
  // the painted name, over the spot its plain glyphs were left from: the one drawing a chat row uses. a name that
  // moves holds the frame of this draw (the card redraws with every wake, it keeps no tick of its own)
  if let Some((uid, paint)) = &v.paint
    && let Some((x, w, base)) = place::painted_run(&layout, &(0..v.nick.len()))
  {
    let worn = Worn { uid, nick: v.nick, color: v.color, paint, w, hang: false };
    place::draw(c, text, images, arts, &worn, (ox + x, oy + base), inner);
  }
  // the actions sit under the text, inside the box
  let top = inner.y + PAD + layout.height().ceil() as i32;
  menu.anchor_to((inner.x + PAD, top));
  menu.draw(c, text, inner);
  r
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn your_note_is_a_line_of_the_card() {
    let v = View {
      hint: "",
      nick: "bob",
      color: 0,
      paint: None,
      pronouns: None,
      sub: None,
      tag: ("[T] ", theme::TWITCH),
      rows: &[],
      note: None,
      bad: false,
      mine: Some("likes cats"),
      recent: &[],
    };
    let mut text = Text::new(1.0);
    let got = head(&mut text, &v).0;
    assert!(got.contains("note      likes cats\n"), "{got:?}");
    let none = View { mine: None, ..v };
    assert!(!head(&mut text, &none).0.contains("note"));
  }

  #[test]
  fn pronouns_sit_white_right_after_the_name() {
    let v = View {
      hint: "",
      nick: "bob",
      color: theme::green(),
      paint: None,
      pronouns: Some("she/they"),
      sub: None,
      tag: ("[T] ", theme::TWITCH),
      rows: &[],
      note: None,
      bad: false,
      mine: None,
      recent: &[],
    };
    let mut text = Text::new(1.0);
    let (s, spans) = head(&mut text, &v);
    assert!(s.starts_with("bob she/they  [T]\n"), "{s:?}");
    let p = spans.iter().find(|sp| &s[sp.range.clone()] == "she/they").expect("a span of its own");
    assert_eq!((p.ink.0, p.bold), (theme::fg(), false));
    assert!(head(&mut text, &View { pronouns: None, ..v }).0.starts_with("bob  [T]\n"));
    // a plus member: the sub words after the pronouns, no `+`
    let (s, spans) = head(&mut text, &View { sub: Some(("heatsync sub · 14 months", theme::dim())), ..v });
    assert!(s.starts_with("bob she/they heatsync sub · 14 months  [T]\n"), "{s:?}");
    assert!(!s.contains('+'));
    let p = spans.iter().find(|sp| &s[sp.range.clone()] == "heatsync sub · 14 months").expect("a span of its own");
    assert_eq!((p.ink.0, p.bold), (theme::dim(), false));
  }

  #[test]
  fn a_recent_line_shows_one_space_between_words_and_trims_the_ends() {
    assert_eq!(super::one_line("  another   day \t  now  "), "another day now");
    assert_eq!(super::one_line("a\nb"), "a b");
    let long = "word ".repeat(100);
    assert_eq!(super::one_line(&long).chars().count(), super::RECENT_MAX);
  }

  #[test]
  fn the_card_draws_a_square_box_with_clickable_rows() {
    let mut res = Res::new(1.0);
    let mut c = Canvas::new(800, 600);
    let area = Rect::new(0, 24, 800, 500);
    let rows = [("age", "4y".to_owned()), ("heat", "1.2k".to_owned())];
    let recent = [("12:00".to_owned(), "hello there")];
    let v = View {
      hint: "esc closes",
      nick: "Bob",
      color: theme::green(),
      paint: None,
      pronouns: Some("he/they"),
      sub: None,
      tag: ("[T] ", theme::TWITCH),
      rows: &rows,
      note: None,
      bad: false,
      mine: Some("likes cats"),
      recent: &recent,
    };
    let mut menu = Menu::new(vec![(1, "mention"), (2, "mute")], (0, 0));
    let r = draw(&mut c, &mut res, area, &v, &mut menu);
    assert!(r.x >= 0 && r.right() <= 800 && r.y >= area.y && r.bottom() <= area.bottom());
    // 1px white border, black inside, nothing outside
    assert_eq!(c.px[(r.y * 800 + r.x) as usize], theme::fg());
    assert_eq!(c.px[((r.y + 1) * 800 + r.x + 1) as usize], theme::bg());
    assert_eq!(c.px[(area.y * 800 + 2) as usize], theme::bg());
    // the action rows sit inside the box, last row near its bottom
    let line = res.text.line_px as i32;
    let last = r.bottom() - 2 - line / 2;
    assert_eq!(menu.row_at(r.x + 20, last, line), Some(1));
    assert_eq!(menu.row_at(r.x + 20, r.y + 2, line), None);
  }

  fn view<'a>() -> View<'a> {
    View {
      hint: "",
      nick: "wwwwwwwwwwww",
      color: theme::green(),
      paint: None,
      pronouns: None,
      sub: None,
      tag: ("[T] ", theme::TWITCH),
      rows: &[],
      note: None,
      bad: false,
      mine: None,
      recent: &[],
    }
  }

  // the follow rows wear the ext sheet's tones, every other value is white
  #[test]
  fn the_facts_wear_their_tones() {
    let rows = [
      ("you", "following 2y".to_owned()),
      ("they", "follows you 1y".to_owned()),
      ("rel", "mutual 3y".to_owned()),
      ("type", t("chat1.card.type.partner").to_owned()),
      ("type", t("chat1.card.type.affiliate").to_owned()),
      ("age", "4y".to_owned()),
      ("ch follow", "9mo".to_owned()),
      ("heat", "1.2k".to_owned()),
    ];
    let mut text = Text::new(1.0);
    let (s, spans) = head(&mut text, &View { rows: &rows, ..view() });
    let ink = |word: &str| {
      let sp = spans.iter().find(|sp| &s[sp.range.clone()] == word).unwrap_or_else(|| panic!("{word}: {s:?}"));
      sp.ink.0
    };
    assert_eq!(ink("following 2y"), theme::cyan());
    assert_eq!(ink("follows you 1y"), theme::magenta());
    assert_eq!(ink("mutual 3y"), theme::yellow());
    assert_eq!(ink("partner"), theme::magenta());
    assert_eq!(ink("affiliate"), theme::yellow());
    assert_eq!(ink("4y"), theme::fg());
    assert_eq!(ink("9mo"), theme::fg());
    assert_eq!(ink("1.2k"), theme::fg());
    for l in ["seen", "posts", "followers", "following"] {
      assert_eq!(value_ink(l, "19"), theme::fg(), "{l}");
    }
    // every label is white like the ext's card
    for l in ["you", "they", "age", "heat"] {
      let at = spans.iter().find(|sp| s[sp.range.clone()].starts_with(l) && sp.ink.0 == theme::fg());
      assert!(at.is_some(), "{l}");
    }
  }

  #[test]
  fn a_failed_lookup_is_red_and_the_other_notes_white() {
    let mut text = Text::new(1.0);
    let ink_of = |v: &View, text: &mut Text| {
      let (s, spans) = head(text, v);
      spans.iter().find(|sp| &s[sp.range.clone()] == "no answer").map(|sp| sp.ink.0)
    };
    let failed = View { note: Some("no answer"), bad: true, ..view() };
    assert_eq!(ink_of(&failed, &mut text), Some(theme::red()));
    assert_eq!(ink_of(&View { bad: false, ..failed }, &mut text), Some(theme::fg()));
  }

  // a painted name is drawn from its bitmap, as a chat row draws it: the gradient is on the card, the plain
  // colour is not
  #[test]
  fn the_name_wears_its_paint() {
    use crate::cosmetics::paint::Paint;
    let paint = Paint::parse(&serde_json::json!({"id": "G", "function": "linear-gradient", "angle": 90,
      "stops": [{"at": 0, "color": 0xff0000ffu32 as i32}, {"at": 1, "color": 0x0000ffffu32 as i32}]}))
    .unwrap();
    let id = PaintId::Twitch(42);
    let mut res = Res::new(1.0);
    let area = Rect::new(0, 24, 800, 500);
    let tint = |c: &Canvas| {
      let (mut red, mut blue, mut green) = (0, 0, 0);
      for p in &c.px {
        let (r, g, b) = (p >> 16 & 255, p >> 8 & 255, p & 255);
        red += (r > 200 && g < 60 && b < 100) as u32;
        blue += (b > 200 && r < 100 && g < 60) as u32;
        green += (g > 200 && r < 60 && b < 60) as u32;
      }
      (red, blue, green)
    };
    let mut menu: Menu<u8> = Menu::new(Vec::<(u8, &str)>::new(), (0, 0));
    let mut plain = Canvas::new(800, 600);
    draw(&mut plain, &mut res, area, &view(), &mut menu);
    let (r0, b0, g0) = tint(&plain);
    assert!(g0 > 20 && r0 == 0 && b0 == 0, "{r0} {b0} {g0}");
    let mut c = Canvas::new(800, 600);
    let paint = Arc::new(paint);
    let worn = View { paint: Some((&id, &paint)), ..view() };
    draw(&mut c, &mut res, area, &worn, &mut menu);
    let (r1, b1, g1) = tint(&c);
    assert!(r1 > 10 && b1 > 10 && g1 == 0, "{r1} {b1} {g1}");
  }
}
