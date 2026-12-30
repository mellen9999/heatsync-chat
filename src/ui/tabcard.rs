// the card a channel tab shows under the pointer (the site's tab live card): a square black box with a 1px white border,
// like the emote and name popups. each live channel is a block, its picture at the left and beside it the name, title,
// category and viewers with uptime; the channels that are not live are one dim line. drawn from the model's `Card`, so
// what it says is tested there
use super::canvas::{Canvas, Rect};
use super::chat_view::blit_layer;
use super::text::{Ink, Span, Text, strut};
use super::theme;
use super::tip::place;
use crate::images::{Images, ImgId, logo};
use crate::model::mark::Mark;
use crate::model::tabcard::{Card, State};

const PAD: i32 = 6;
// the text column's widest, in characters
const COLS: f32 = 38.0;

// the words the card says that are not the channel's
pub struct Words<'a> {
  pub offline: &'a str,
  // a lookup nobody answered
  pub none: &'a str,
}

struct Part {
  s: String,
  spans: Vec<Span>,
  // the platform logos standing in the text, by box number (youtube keeps its letter: a card is no link to a video)
  logos: Vec<(Mark, (u32, u32), usize)>,
}

impl Part {
  fn new() -> Part {
    Part { s: String::new(), spans: Vec::new(), logos: Vec::new() }
  }

  // a platform's mark: its logo, a picture at the badge height (twitch, kick), else its letters
  fn mark(&mut self, mk: Mark, k: f32) {
    if matches!(mk, Mark::Twitch | Mark::Kick) {
      self.logos.push((mk, logo::box_px(k, mk), self.s.len()));
    } else {
      self.put(mk.tag(), mk.ink(), true);
    }
  }

  // the logos as the layout's boxes: each sits where the text was when it was put
  fn boxes(&self) -> Vec<parley::InlineBox> {
    self.logos.iter().enumerate().map(|(i, (_, (w, h), at))| strut(i as u64, *at, *w, *h)).collect()
  }

  fn put(&mut self, t: &str, ink: u32, bold: bool) {
    let a = self.s.len();
    self.s.push_str(t);
    self.spans.push(Span { range: a..self.s.len(), ink: Ink(ink), bold });
  }

  fn line(&mut self) {
    if !self.s.is_empty() {
      self.s.push('\n');
    }
  }
}

// a title or category that runs on is cut where two lines of the column end
fn cut(s: &str, cols: usize) -> String {
  if s.chars().count() <= cols {
    return s.to_owned();
  }
  let mut o: String = s.chars().take(cols.saturating_sub(1)).collect();
  o.push('…');
  o
}

fn block(card: &Card, i: usize, cols: usize, k: f32) -> Part {
  let b = &card.live[i];
  let mut p = Part::new();
  p.mark(Mark::from(b.platform), k);
  p.put(" ", theme::fg(), false);
  p.put(&cut(&b.name, cols.saturating_sub(4)), theme::fg(), true);
  if !b.title.is_empty() {
    p.line();
    p.put(&cut(&b.title, cols * 2), theme::fg(), false);
  }
  if !b.game.is_empty() {
    p.line();
    p.put(&cut(&b.game, cols), theme::fg(), false);
  }
  p.line();
  p.put("●", theme::red(), false);
  if !b.meta.is_empty() {
    p.put(" ", theme::fg(), false);
    p.put(&b.meta, theme::dim(), false);
  }
  p
}

// what is left of the card when no channel is live: the tab's name when no block carries one, then the channels that are
// not live as one line, then what they last said
fn rest(card: &Card, w: &Words, k: f32) -> Option<Part> {
  let mut p = Part::new();
  if card.live.is_empty() {
    p.put(&card.name, theme::fg(), true);
  }
  match card.state {
    State::Loading => {
      p.line();
      p.put("…", theme::dim(), false);
    }
    State::Unknown => {
      p.line();
      p.put(w.none, theme::dim(), false);
    }
    State::Known if !card.off.is_empty() => {
      p.line();
      for o in &card.off {
        p.mark(Mark::from(*o), k);
        p.put(" ", theme::dim(), false);
      }
      p.put(w.offline, theme::dim(), false);
      if !card.last.is_empty() {
        p.line();
        p.put(&card.last, theme::dim(), false);
      }
    }
    State::Known => {}
  }
  (!p.s.is_empty()).then_some(p)
}

// paints the card beside `at` inside `bounds`; returns its rect. `thumb` = the picture's box in px; `pics` has one entry
// per live block, the picture's registry id (None: no picture for it). a picture on its way keeps its box, so nothing
// moves when it lands; one that failed gives it up
#[allow(clippy::too_many_arguments)]
pub fn draw(
  c: &mut Canvas,
  text: &mut Text,
  images: &mut Images,
  bounds: Rect,
  at: (i32, i32),
  card: &Card,
  pics: &[Option<ImgId>],
  thumb: (i32, i32),
  words: &Words,
) -> Rect {
  let em = text.em();
  let pics: Vec<Option<ImgId>> = pics.iter().map(|p| p.filter(|id| !images.failed(*id))).collect();
  let any_pic = pics.iter().any(Option::is_some);
  let left = if any_pic { thumb.0 + PAD } else { 0 };
  let tw = ((em as f32 * COLS) as i32).min(bounds.w - 2 * PAD - 2 - left - 16).max(em * 8);
  let cols = (tw / em.max(1)) as usize;
  let k = text.font_px / theme::FONT_PX;
  let mut parts: Vec<(Part, Option<ImgId>)> =
    (0..card.live.len()).map(|i| (block(card, i, cols, k), pics[i])).collect();
  if let Some(r) = rest(card, words, k) {
    parts.push((r, None));
  }
  let laid: Vec<_> = parts.iter().map(|(p, _)| text.layout(&p.s, &p.spans, &p.boxes(), tw as f32)).collect();
  let text_w = laid.iter().map(|l| l.full_width().ceil() as i32).max().unwrap_or(0);
  let heights: Vec<i32> = laid
    .iter()
    .zip(&parts)
    .map(|(l, (_, pic))| (l.height().ceil() as i32).max(if pic.is_none() { 0 } else { thumb.1 }))
    .collect();
  let rule = if parts.len() > 1 { 1 } else { 0 };
  let inner_h = heights.iter().sum::<i32>() + (parts.len() as i32 - 1).max(0) * (2 * PAD + rule) + 2 * PAD;
  let (w, h) = (text_w + left + 2 * PAD + 2, inner_h + 2);
  let (x, y) = place(at, w, h, bounds);
  let r = Rect::new(x, y, w, h);
  c.fill(r, theme::fg());
  let inner = Rect::new(x + 1, y + 1, w - 2, h - 2);
  c.fill(inner, theme::bg());
  let mut top = inner.y + PAD;
  for (i, ((part, pic), l)) in parts.iter().zip(&laid).enumerate() {
    if i > 0 {
      top += PAD;
      if rule > 0 {
        c.fill(Rect::new(inner.x + PAD, top, inner.w - 2 * PAD, 1), theme::dim());
      }
      top += rule + PAD;
    }
    if let Some(id) = pic {
      let sq = Rect::new(inner.x + PAD, top, thumb.0, thumb.1);
      // asking for the frame is what starts its load
      if let Some((f, pw, ph, _)) = images.frame(*id) {
        let k = (thumb.0 as f32 / pw as f32).min(thumb.1 as f32 / ph as f32);
        let dst = (((pw as f32 * k) as i32).max(1), ((ph as f32 * k) as i32).max(1));
        blit_layer(c, &f.rgba, (pw, ph), dst, sq, inner);
      }
      c.outline(sq, inner, theme::dim());
    }
    let off = if pic.is_none() { 0 } else { left };
    // the logos are inside the exe, asked for here
    let logos: Vec<Option<ImgId>> =
      part.logos.iter().map(|(mk, ..)| logo::url(*mk).map(|u| images.id(u, logo::LOGO_PX))).collect();
    text.draw(l, c, (inner.x + PAD + off) as f32, top as f32, inner, |c, pb| {
      let Some((f, pw, ph, _)) = logos.get(pb.id as usize).copied().flatten().and_then(|id| images.frame(id)) else {
        return;
      };
      let rect = Rect::new(pb.x.round() as i32, pb.y.round() as i32, pb.width.round() as i32, pb.height.round() as i32);
      blit_layer(c, &f.rgba, (pw, ph), (rect.w, rect.h), rect, inner);
    });
    top += heights[i];
  }
  r
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::images::decode::{Decoded, Frame};
  use crate::model::message::Platform;
  use crate::model::tabcard::Block;

  fn live(p: Platform, name: &str) -> Block {
    Block {
      platform: p,
      name: name.into(),
      title: "a stream title".into(),
      game: "Chess".into(),
      meta: "1.2k watching · 3h12m".into(),
      thumb: None,
    }
  }

  fn card(live: Vec<Block>, off: Vec<Platform>, state: State) -> Card {
    Card { name: "kripp".into(), live, off, last: "\"was\" · Chess".into(), state }
  }

  const WORDS: Words = Words { offline: "offline", none: "no answer" };

  // what the registry asks the decoder for a 160x90 popup picture (its height, width and popup flag)
  const ASKED: u32 = 90 | (161 << 16) | crate::images::decode::POPUP;

  // a picture that has arrived (green) and one still on its way
  fn pictures() -> (Images, ImgId, ImgId) {
    let mut images = Images::new(1.0);
    let (a, b) = (
      images.id_popup("https://static-cdn.jtvnw.net/a.jpg", 90, 161),
      images.id_popup("https://static-cdn.jtvnw.net/b.jpg", 90, 161),
    );
    images.want(a);
    let rgba: Box<[u8]> = [0u8, 255, 0, 255].repeat(16 * 9).into();
    images.loaded(a, ASKED, Ok(Decoded { w: 16, h: 9, frames: vec![Frame { rgba, delay_ms: 0 }] }));
    (images, a, b)
  }

  fn drawn(c: &Card, pics: &[Option<ImgId>], images: &mut Images) -> (Canvas, Rect) {
    let mut text = Text::new(1.0);
    let mut canvas = Canvas::new(700, 500);
    let bounds = Rect::new(0, 20, 700, 480);
    let r = draw(&mut canvas, &mut text, images, bounds, (400, 30), c, pics, (160, 90), &WORDS);
    assert!(r.x >= 0 && r.right() <= 700 && r.y >= bounds.y && r.bottom() <= bounds.bottom(), "inside the window");
    (canvas, r)
  }

  fn count(c: &Canvas, r: Rect, ink: u32) -> usize {
    (r.y..r.bottom())
      .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
      .filter(|&(x, y)| c.px[(y * 700 + x) as usize] == ink)
      .count()
  }

  #[test]
  fn a_live_card_is_a_square_box_with_its_picture_and_a_live_dot() {
    let (mut images, ready, waiting) = pictures();
    let c = card(vec![live(Platform::Twitch, "Kripp")], Vec::new(), State::Known);
    let (canvas, r) = drawn(&c, &[Some(ready)], &mut images);
    assert_eq!(canvas.px[(r.y * 700 + r.x) as usize], theme::fg(), "white border");
    assert_eq!(canvas.px[((r.y + 1) * 700 + r.x + 1) as usize], theme::bg(), "black inside");
    assert!(count(&canvas, r, theme::red()) > 0, "the live dot");
    assert!(count(&canvas, r, theme::green()) > 0, "the picture");
    // a picture still coming holds its place: the card is as big as with it
    let (_, wait) = drawn(&c, &[Some(waiting)], &mut images);
    assert_eq!((wait.w, wait.h), (r.w, r.h));
    // no picture asked for: a narrower card
    let (_, none) = drawn(&c, &[None], &mut images);
    assert!(none.w < r.w);
  }

  #[test]
  fn a_picture_that_failed_gives_up_its_box() {
    let mut images = Images::new(1.0);
    let id = images.id_popup("https://static-cdn.jtvnw.net/c.jpg", 90, 161);
    images.want(id);
    images.loaded(id, ASKED, Err("http 404".into()));
    let c = card(vec![live(Platform::Twitch, "Kripp")], Vec::new(), State::Known);
    let (_, failed) = drawn(&c, &[Some(id)], &mut images);
    let (_, none) = drawn(&c, &[None], &mut images);
    assert_eq!((failed.w, failed.h), (none.w, none.h));
  }

  // a live block heads with its platform's logo in place of [T] / [K]; the offline line too; youtube keeps its letter
  // (the card is no link to a video, and its icon is drawn only where it can be one)
  #[test]
  fn a_block_and_the_offline_line_wear_the_platforms_logo() {
    let mut images = Images::new(1.0);
    let hued = |c: &Canvas, r: Rect| {
      (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .filter(|&(x, y)| {
          let p = c.px[(y * 700 + x) as usize];
          let ch = [(p >> 16) & 255, (p >> 8) & 255, p & 255];
          ch.iter().max().unwrap() - ch.iter().min().unwrap() > 60 && p != theme::red()
        })
        .count()
    };
    let live_tw = card(vec![live(Platform::Twitch, "Kripp")], Vec::new(), State::Known);
    let _ = drawn(&live_tw, &[None], &mut images);
    for (id, url, h) in images.take_wanted() {
      assert!(logo::is_logo(&url));
      images.loaded(id, h, logo::picture(&url, h));
    }
    let (c, r) = drawn(&live_tw, &[None], &mut images);
    let glitch = hued(&c, r);
    assert!(glitch > 40, "twitch's glitch in the head of its block");
    let off = card(Vec::new(), vec![Platform::Kick], State::Known);
    let _ = drawn(&off, &[], &mut images);
    for (id, url, h) in images.take_wanted() {
      images.loaded(id, h, logo::picture(&url, h));
    }
    let (c, r) = drawn(&off, &[], &mut images);
    assert!(hued(&c, r) > 40, "kick's K beside offline");
    let yt = card(vec![live(Platform::Youtube, "kripp")], Vec::new(), State::Known);
    let (c, r) = drawn(&yt, &[None], &mut images);
    assert!(images.take_wanted().is_empty(), "no youtube picture is asked for");
    // letters leave only the live dot's soft edge and the letters' own fringes, and how many of those there are
    // depends on the font the machine drew with (8 here with the system's fonts, 30 with DejaVu alone, as on the
    // ci runner): a picture would be as hued as twitch's glitch, so the bar is a third of that, not a count
    let letter = hued(&c, r);
    assert!(letter * 3 < glitch, "[Y] stays a letter: {letter} hued pixels against twitch's {glitch}");
  }

  #[test]
  fn each_live_leg_adds_a_block_and_the_rest_is_one_dim_line() {
    let mut images = Images::new(1.0);
    let one = card(vec![live(Platform::Twitch, "Kripp")], Vec::new(), State::Known);
    let three =
      card(vec![live(Platform::Twitch, "Kripp"), live(Platform::Kick, "kripp")], vec![Platform::Youtube], State::Known);
    let (_, a) = drawn(&one, &[None], &mut images);
    let (_, b) = drawn(&three, &[None, None], &mut images);
    assert!(b.h > 2 * a.h - 10, "two blocks and the offline line are taller than one block");
  }

  #[test]
  fn nothing_live_is_the_name_then_offline_and_loading_and_unknown_say_so() {
    let mut images = Images::new(1.0);
    let off = card(Vec::new(), vec![Platform::Twitch], State::Known);
    let (c1, r1) = drawn(&off, &[], &mut images);
    assert_eq!(count(&c1, r1, theme::red()), 0, "no live dot");
    let (_, r2) = drawn(&card(Vec::new(), Vec::new(), State::Loading), &[], &mut images);
    assert!(r1.h > r2.h, "the name, offline and what it last said are three lines, loading is two");
    let (_, r3) = drawn(&card(Vec::new(), Vec::new(), State::Unknown), &[], &mut images);
    assert!(r2.h > 0 && r3.w > r2.w, "the unknown card carries its words");
  }

  #[test]
  fn a_long_title_is_cut_with_an_ellipsis_and_a_short_one_is_left() {
    assert_eq!(cut("short", 10), "short");
    assert_eq!(cut("abcdefghij", 10), "abcdefghij");
    assert_eq!(cut("abcdefghijk", 10), "abcdefghi…");
  }

  #[test]
  fn the_card_stays_inside_a_narrow_window() {
    let (mut images, _, waiting) = pictures();
    let c = card(vec![live(Platform::Twitch, "A".repeat(80).as_str())], vec![Platform::Kick], State::Known);
    let mut text = Text::new(1.0);
    let mut canvas = Canvas::new(300, 300);
    let bounds = Rect::new(0, 20, 300, 280);
    let r = draw(&mut canvas, &mut text, &mut images, bounds, (290, 30), &c, &[Some(waiting)], (160, 90), &WORDS);
    assert!(r.x >= 0 && r.right() <= 300 && r.bottom() <= 300);
  }
}
