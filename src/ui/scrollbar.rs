// the scrollbar every scrolling surface shares: a thin square lane on the right edge with a thumb in it. the
// track is never drawn (the lane stays the surface's own ground); the thumb is the dim grey, white on hover or
// while dragged. no motion. this file is the geometry (pure, in whatever unit the surface scrolls by: px, rows)
// and the one fill; the surfaces own what they scroll and the app glue (app/scrollbar.rs) owns the pointer
use super::canvas::{Canvas, Rect};
use super::theme;

// the lane's width at the default size (logical px); it scales with the text, like everything else
const LANE: i32 = 6;
// the thumb never gets shorter than this many lane widths: a huge list still leaves something to grab
const MIN_LANES: i32 = 4;

// the lane's width for text this tall (`line_px`, which carries the ui scale)
pub fn lane(line_px: i32) -> i32 {
  ((line_px * LANE + 10) / 20).max(2)
}

// what a press on the lane means
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
  // the thumb: a drag begins, holding it this far below its top
  Grab(i32),
  // the track beside it: one view toward the press. > 0 goes toward the top (the wheel's sign)
  Page(i32),
}

// a bar as drawn: where its lane and thumb are and what they stand for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
  pub track: Rect,
  pub thumb: Rect,
  // the most the content can sit above the view (content - view): the offset's far end
  pub range: i32,
  // one view, in the content's unit
  pub view: i32,
}

impl Bar {
  // `offset` = how far the view's top is below the content's top. None when everything fits (nothing to show)
  pub fn new(track: Rect, content: i32, view: i32, offset: i32) -> Option<Bar> {
    if track.is_empty() || view <= 0 || content <= view {
      return None;
    }
    let range = content - view;
    let min = (MIN_LANES * track.w).min(track.h);
    let len = (i64::from(track.h) * i64::from(view) / i64::from(content)).clamp(i64::from(min), i64::from(track.h));
    let travel = i64::from(track.h) - len;
    let top = (i64::from(offset.clamp(0, range)) * travel + i64::from(range) / 2) / i64::from(range);
    let thumb = Rect::new(track.x, track.y + top as i32, track.w, len as i32);
    Some(Bar { track, thumb, range, view })
  }

  fn travel(&self) -> i32 {
    self.track.h - self.thumb.h
  }

  pub fn press(&self, y: i32) -> Press {
    if y < self.thumb.y {
      Press::Page(self.view)
    } else if y >= self.thumb.bottom() {
      Press::Page(-self.view)
    } else {
      Press::Grab(y - self.thumb.y)
    }
  }

  // the offset the view has when the pointer, at `y`, holds the thumb `grab` px below its top. the ends land
  // exactly on 0 and `range`, so a drag to the bottom edge is the bottom
  pub fn offset_at(&self, grab: i32, y: i32) -> i32 {
    let travel = self.travel();
    if travel <= 0 {
      return 0;
    }
    let top = (y - grab - self.track.y).clamp(0, travel);
    ((i64::from(top) * i64::from(self.range) + i64::from(travel) / 2) / i64::from(travel)) as i32
  }
}

// what a surface keeps of its bar: the one it drew last and whether the pointer is on its thumb (or holds it)
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Slot {
  pub bar: Option<Bar>,
  pub hot: bool,
}

impl Slot {
  // the pointer is at (x, y); `held` = a drag has the thumb. true when the thumb's colour changes
  pub fn point(&mut self, x: i32, y: i32, held: bool) -> bool {
    let hot = held || self.bar.is_some_and(|b| b.thumb.contains(x, y));
    std::mem::replace(&mut self.hot, hot) != hot
  }
}

// the thumb: dim, white while the pointer is on it. a fill and nothing else: no allocation, no motion
pub fn draw(c: &mut Canvas, bar: &Bar, hot: bool) {
  c.fill(bar.thumb, if hot { theme::fg() } else { theme::dim() });
}

#[cfg(test)]
mod tests {
  use super::*;

  fn track(h: i32) -> Rect {
    Rect::new(94, 10, 6, h)
  }

  #[test]
  fn the_lane_scales_with_the_text() {
    assert_eq!(lane(20), 6);
    assert_eq!(lane(40), 12);
    assert_eq!(lane(30), 9);
    assert_eq!(lane(1), 2, "never thinner than a grabbable line");
  }

  #[test]
  fn nothing_to_scroll_shows_no_bar() {
    assert_eq!(Bar::new(track(200), 200, 200, 0), None, "content = view");
    assert_eq!(Bar::new(track(200), 150, 200, 0), None, "content < view");
    assert_eq!(Bar::new(track(0), 900, 200, 0), None, "no room");
    assert_eq!(Bar::new(track(200), 900, 0, 0), None, "no view");
  }

  #[test]
  fn the_thumb_is_view_over_content_of_the_track() {
    // a quarter of the content in view: a quarter of the track
    let b = Bar::new(track(400), 800, 200, 0).unwrap();
    assert_eq!((b.thumb.h, b.thumb.w, b.thumb.x), (100, 6, 94));
    assert_eq!((b.range, b.view), (600, 200));
    // half in view: half the track
    assert_eq!(Bar::new(track(400), 400, 200, 0).unwrap().thumb.h, 200);
  }

  #[test]
  fn the_thumb_follows_the_scroll_and_touches_both_ends() {
    let at = |off| Bar::new(track(400), 800, 200, off).unwrap().thumb;
    assert_eq!(at(0).y, 10, "the top");
    assert_eq!(at(600).bottom(), 410, "the bottom");
    assert_eq!(at(300).y, 10 + 150, "the middle of the travel");
    // out-of-range offsets pin to the ends
    assert_eq!(at(-50).y, 10);
    assert_eq!(at(9_999).bottom(), 410);
    let mut last = 0;
    for off in (0..=600).step_by(7) {
      let y = at(off).y;
      assert!(y >= last, "the thumb never moves back while the offset grows");
      last = y;
    }
  }

  #[test]
  fn a_huge_list_keeps_a_grabbable_thumb() {
    let b = Bar::new(track(400), 10_000_000, 200, 0).unwrap();
    assert_eq!(b.thumb.h, 24, "4 lane widths");
    assert_eq!(Bar::new(track(400), 10_000_000, 200, 9_999_800).unwrap().thumb.bottom(), 410);
    // a track shorter than the floor: the thumb is the track
    let s = Bar::new(track(10), 900, 100, 0).unwrap();
    assert_eq!((s.thumb.h, s.thumb.y), (10, 10));
    assert_eq!(s.offset_at(0, 500), 0, "nowhere to move");
  }

  #[test]
  fn dragging_the_thumb_gives_the_offset_under_the_pointer() {
    let b = Bar::new(track(400), 800, 200, 0).unwrap();
    // grabbed 10px below its top; moved 150px down (half the 300px of travel)
    assert_eq!(b.offset_at(10, 10 + 10 + 150), 300);
    // past either end: the ends exactly
    assert_eq!(b.offset_at(10, -500), 0);
    assert_eq!(b.offset_at(10, 9_999), 600);
    // a grab then no move is where it was
    let mid = Bar::new(track(400), 800, 200, 300).unwrap();
    assert_eq!(mid.offset_at(40, mid.thumb.y + 40), 300);
    // the thumb and its offset agree both ways, to within a px of travel
    for off in (0..=600).step_by(13) {
      let t = Bar::new(track(400), 800, 200, off).unwrap();
      let back = t.offset_at(0, t.thumb.y);
      assert!((back - off).abs() <= 600 / 300 + 1, "{off} -> {back}");
    }
  }

  #[test]
  fn a_press_beside_the_thumb_pages_one_view_toward_it() {
    let b = Bar::new(track(400), 800, 200, 300).unwrap();
    assert_eq!(b.press(b.thumb.y - 1), Press::Page(200), "above: toward the top");
    assert_eq!(b.press(b.thumb.bottom()), Press::Page(-200), "below: toward the bottom");
    assert_eq!(b.press(b.thumb.y + 7), Press::Grab(7), "on it: a grab");
    assert_eq!(b.press(b.thumb.y), Press::Grab(0));
    assert_eq!(b.press(b.thumb.bottom() - 1), Press::Grab(b.thumb.h - 1));
  }

  #[test]
  fn the_slot_goes_hot_on_the_thumb_and_while_held() {
    let b = Bar::new(track(400), 800, 200, 0).unwrap();
    let mut s = Slot { bar: Some(b), hot: false };
    assert!(!s.point(50, 50, false), "off the lane: nothing changes");
    assert!(s.point(96, 20, false), "on the thumb: white");
    assert!(!s.point(97, 30, false), "still on it: no change, no redraw");
    assert!(s.point(96, 300, false), "on the track beside it: dim again");
    assert!(s.point(0, 0, true), "held: white wherever the pointer goes");
    assert!(s.hot);
    let mut none = Slot::default();
    assert!(!none.point(96, 20, false), "no bar, never hot");
  }

  #[test]
  fn the_thumb_is_dim_then_white_and_the_track_is_not_drawn() {
    let mut c = Canvas::new(120, 120);
    c.fill(c.bounds(), theme::bg());
    let b = Bar::new(Rect::new(100, 0, 6, 100), 400, 100, 0).unwrap();
    draw(&mut c, &b, false);
    let px = |c: &Canvas, x: i32, y: i32| c.px[(y * c.w + x) as usize];
    assert_eq!(px(&c, 102, 5), theme::dim());
    assert_eq!(px(&c, 102, 90), theme::bg(), "the track below the thumb is the ground");
    assert_eq!(px(&c, 99, 5), theme::bg(), "nothing left of the lane");
    draw(&mut c, &b, true);
    assert_eq!(px(&c, 102, 5), theme::fg());
  }
}
