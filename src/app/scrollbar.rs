// the scrollbar's pointer side: which surface under the pointer has one, a press on its thumb (a drag) or its
// track (a page), the hover that turns the thumb white, and the chat's own paint of it. every move goes through the
// surface's wheel path (the chat's `scroll`, the sheet's `screen_wheel`, the picker's `picker_wheel`, the menu's
// `pan`), so what a drag does is what the wheel does: a chat dragged up stops following its newest line and
// resumes once it is back at the bottom, the older-lines reads at the top edge still fire, nothing is copied
use super::App;
use super::overlay::Overlay;
use crate::ui::canvas::Rect;
use crate::ui::scrollbar::{self, Press, Slot};

// the surfaces that scroll, in the order the pointer reaches them (an open menu first, then a screen, the picker)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Surface {
  Chat,
  Screen,
  Picker,
  Menu,
}

// a thumb held by the pointer: which surface's, and how far below its top it was taken
#[derive(Clone, Copy)]
struct Grab {
  on: Surface,
  at: i32,
}

#[derive(Default)]
pub(super) struct State {
  grab: Option<Grab>,
  // the chat's bar: the thumb and its colour as the canvas shows them now
  chat: Slot,
  drawn: Option<(Rect, bool)>,
}

impl App {
  // the surface a press or the pointer is on, if it has a scrollbar to give. a form, the tour and a picture have none
  fn bar_surface(&self) -> Option<Surface> {
    if self.tour.is_some() || self.form.is_some() {
      None
    } else if self.overlay.is_some() {
      Some(Surface::Menu)
    } else if self.screen.is_some() {
      Some(Surface::Screen)
    } else if self.img_view.is_some() {
      None
    } else if self.picker.is_some() {
      Some(Surface::Picker)
    } else {
      Some(Surface::Chat)
    }
  }

  fn bar_slot(&mut self, on: Surface) -> Option<&mut Slot> {
    match on {
      Surface::Chat => Some(&mut self.hover.bar.chat),
      Surface::Screen => self.screen.as_mut().map(|s| &mut s.st.bar),
      Surface::Picker => self.picker.as_mut().map(|p| &mut p.view.bar),
      Surface::Menu => match &mut self.overlay {
        Some(Overlay::Pop(p)) => Some(&mut p.menu.bar),
        Some(Overlay::Card(c)) => Some(&mut c.menu.bar),
        Some(Overlay::Emote(o)) => Some(&mut o.menu.bar),
        Some(Overlay::Tab(m)) => Some(&mut m.menu.bar),
        None => None,
      },
    }
  }

  // px a unit of the surface's offset is (the sheet scrolls by rows)
  fn bar_unit(&self, on: Surface) -> i32 {
    if on == Surface::Screen { self.res.text.line_px as i32 } else { 1 }
  }

  // how far the surface is scrolled now, in its unit (live: a move can come before the next frame)
  fn bar_offset(&mut self, on: Surface) -> Option<i32> {
    match on {
      Surface::Chat => {
        let (h, line) = (self.chat_area().h, self.res.text.line_px as i32);
        self.tabs.get(self.active).and_then(|t| t.view.extent(h, line)).map(|(_, off)| off)
      }
      Surface::Screen => self.screen.as_ref().map(|s| s.st.scroll as i32),
      Surface::Picker => self.picker.as_ref().map(|p| p.scroll),
      Surface::Menu => match &self.overlay {
        Some(Overlay::Pop(p)) => Some(p.menu.offset()),
        Some(Overlay::Card(c)) => Some(c.menu.offset()),
        Some(Overlay::Emote(o)) => Some(o.menu.offset()),
        Some(Overlay::Tab(m)) => Some(m.menu.offset()),
        None => None,
      },
    }
  }

  // the wheel's move: `units` > 0 goes toward the top
  fn bar_by(&mut self, on: Surface, units: i32) {
    let px = units.saturating_mul(self.bar_unit(on));
    match on {
      Surface::Chat => self.scroll(px),
      Surface::Screen => self.screen_wheel(px),
      Surface::Picker => self.picker_wheel(px),
      Surface::Menu => {
        match &mut self.overlay {
          Some(Overlay::Pop(p)) => p.menu.pan(px),
          Some(Overlay::Card(c)) => c.menu.pan(px),
          Some(Overlay::Emote(o)) => o.menu.pan(px),
          Some(Overlay::Tab(m)) => m.menu.pan(px),
          None => {}
        }
        self.wake();
      }
    }
  }

  // the left button went down: true when it landed on a scrollbar (the press is the bar's, nothing else's)
  pub(super) fn bar_press(&mut self) -> bool {
    let (x, y) = self.pointer;
    let Some(on) = self.bar_surface() else { return false };
    let Some(bar) = self.bar_slot(on).and_then(|s| s.bar).filter(|b| b.track.contains(x, y)) else { return false };
    match bar.press(y) {
      Press::Grab(at) => {
        self.hover.bar.grab = Some(Grab { on, at });
        if let Some(s) = self.bar_slot(on) {
          s.hot = true;
        }
      }
      Press::Page(units) => self.bar_by(on, units),
    }
    self.picking.drag = None;
    self.picking.due = None;
    self.picking.clicks.reset();
    self.wake();
    true
  }

  // the pointer moved: a held thumb takes the view to where the pointer holds it, else the thumb under the
  // pointer lights. a thumb's colour changing asks for a frame; a move that changes nothing does not
  pub(super) fn bar_move(&mut self) {
    let (x, y) = self.pointer;
    if let Some(g) = self.hover.bar.grab {
      let Some(bar) = self.bar_slot(g.on).and_then(|s| s.bar) else {
        self.hover.bar.grab = None;
        return;
      };
      if let Some(now) = self.bar_offset(g.on) {
        let to = bar.offset_at(g.at, y);
        if now != to {
          self.bar_by(g.on, now - to);
        }
      }
      return;
    }
    if let Some(on) = self.bar_surface()
      && self.bar_slot(on).is_some_and(|s| s.point(x, y, false))
    {
      self.wake();
    }
  }

  // the pointer left the window: no thumb is under it
  pub(super) fn bar_leave(&mut self) {
    if self.hover.bar.grab.is_none()
      && let Some(on) = self.bar_surface()
      && self.bar_slot(on).is_some_and(|s| s.point(i32::MIN, i32::MIN, false))
    {
      self.wake();
    }
  }

  // the left button came up: true when it was holding a thumb
  pub(super) fn bar_release(&mut self) -> bool {
    let Some(g) = self.hover.bar.grab.take() else { return false };
    let (x, y) = self.pointer;
    if let Some(s) = self.bar_slot(g.on) {
      s.point(x, y, false);
    }
    self.wake();
    true
  }

  // the window lost focus with a thumb maybe held: the release may never come
  pub(super) fn bar_cancel(&mut self) {
    self.hover.bar.grab = None;
  }

  // the chat area less the scrollbar's lane: where rows, and what sits on a row, go
  pub(super) fn rows_area(&self) -> Rect {
    let chat = self.chat_area();
    let lane = scrollbar::lane(self.res.text.line_px as i32).min(chat.w);
    Rect::new(chat.x, chat.y, chat.w - lane, chat.h)
  }

  // paint the chat's bar in its lane (the rows stop short of it). `painted`: the chat was just drawn, which
  // leaves the lane as the draw or the blit left it; otherwise only a change of the thumb repaints. returns what
  // changed on the canvas
  pub(super) fn sync_bar(&mut self, painted: bool) -> Option<Rect> {
    let chat = self.chat_area();
    let lane = scrollbar::lane(self.res.text.line_px as i32).min(chat.w);
    let track = Rect::new(chat.right() - lane, chat.y, lane, chat.h);
    let (line, held) = (self.res.text.line_px as i32, self.hover.bar.grab.is_some_and(|g| g.on == Surface::Chat));
    let bar = self
      .tabs
      .get(self.active)
      .and_then(|t| t.view.extent(chat.h, line))
      .and_then(|(content, off)| scrollbar::Bar::new(track, content, chat.h, off));
    let (x, y) = self.pointer;
    let slot = &mut self.hover.bar.chat;
    slot.bar = bar;
    slot.point(x, y, held);
    let now = bar.map(|b| (b.thumb, slot.hot));
    if !painted && now == self.hover.bar.drawn {
      return None;
    }
    self.canvas.fill(track, crate::ui::theme::bg());
    if let Some(b) = &bar {
      scrollbar::draw(&mut self.canvas, b, slot.hot);
    }
    self.hover.bar.drawn = now;
    Some(track)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::{Message, Platform};
  use crate::net::Net;
  use crate::ui::theme;

  fn boot() -> App {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(420, 400);
    app.redraw();
    app
  }

  fn say(app: &mut App, n: usize) {
    for i in 0..n {
      let mut m = Message::system(i as i64, Platform::Twitch, format!("line {i}"));
      m.id = format!("id{i}-{}", app.tabs[app.active].view.len()).into();
      app.tabs[app.active].chat().push(m);
    }
  }

  fn view(app: &App) -> &crate::ui::chat_view::ChatView {
    &app.tabs[app.active].view
  }

  fn bar(app: &App) -> scrollbar::Bar {
    app.hover.bar.chat.bar.expect("the chat overflows: a bar")
  }

  fn px(app: &App, x: i32, y: i32) -> u32 {
    app.canvas.px[(y * app.canvas.w + x) as usize]
  }

  fn full() -> App {
    let mut app = boot();
    say(&mut app, 120);
    app.redraw();
    app
  }

  // press the thumb, move the pointer to `y`, redraw (the frame a real move is followed by)
  fn drag_to(app: &mut App, y: i32) {
    let x = bar(app).thumb.x + 2;
    app.pointer_to(x, y);
    app.redraw();
  }

  #[test]
  fn a_chat_that_fits_has_no_bar_and_an_overflowing_one_has_a_thin_square_thumb() {
    let mut app = boot();
    say(&mut app, 2);
    app.redraw();
    assert!(app.hover.bar.chat.bar.is_none());
    say(&mut app, 100);
    app.redraw();
    let b = bar(&app);
    let area = app.chat_area();
    assert_eq!((b.track.w, b.track.right(), b.track.y, b.track.h), (6, area.right(), area.y, area.h));
    // following the newest line: the thumb rests at the bottom, dim
    assert_eq!(b.thumb.bottom(), b.track.bottom());
    assert_eq!(px(&app, b.thumb.x + 1, b.thumb.y + 3), theme::dim());
    // no track is drawn and nothing in the lane but the thumb: the rows stop short of it
    assert_eq!(px(&app, b.thumb.x + 1, b.track.y + 1), theme::bg());
    assert_eq!(px(&app, b.thumb.x + 5, b.thumb.bottom() - 1), theme::dim(), "square, to the corner");
  }

  #[test]
  fn the_lane_is_kept_when_the_bar_is_not_shown_so_lines_never_rewrap() {
    let mut app = boot();
    say(&mut app, 2);
    app.redraw();
    let words = "word ".repeat(60);
    let mut m = Message::system(500, Platform::Twitch, words);
    m.id = "long".into();
    app.tabs[app.active].chat().push(m);
    app.redraw();
    let before = app.tabs[app.active].view.scroll_px();
    let rows_before = (0..app.canvas.h).filter(|&y| px(&app, 100, y) != theme::bg()).count();
    say(&mut app, 100);
    app.redraw();
    // the long line sits higher now; its own height is what it was: the lane never changed its wrap width
    assert_eq!(before, 0);
    assert!(bar(&app).track.w > 0 && rows_before > 0);
    let w = app.tabs[app.active].view.width;
    assert_eq!(w, app.body().w, "the view keeps the whole body; the lane comes off at layout, always");
  }

  #[test]
  fn dragging_the_thumb_up_stops_following_and_back_to_the_bottom_resumes_it() {
    let mut app = full();
    assert!(view(&app).pinned(), "following the newest line");
    let b = bar(&app);
    app.pointer = (b.thumb.x + 2, b.thumb.y + 4);
    app.press();
    assert!(app.hover.bar.grab.is_some(), "a press on the thumb holds it");
    drag_to(&mut app, b.track.y + 40);
    assert!(!view(&app).pinned(), "dragged up: not following");
    assert!(view(&app).jump().is_some(), "the jump bar says so, as it does after a wheel scroll");
    // new lines while you read do not move you, and they count
    let at = view(&app).scroll_px();
    say(&mut app, 3);
    app.redraw();
    assert!(view(&app).scroll_px() >= at && !view(&app).pinned());
    assert_eq!(view(&app).jump(), Some(3));
    // dragged all the way down: the bottom, following again, the count gone
    let low = app.chat_area().bottom() + 80;
    drag_to(&mut app, low);
    assert!(view(&app).pinned(), "back at the bottom: following resumes");
    assert_eq!(view(&app).jump(), None);
    app.release();
    assert!(app.hover.bar.grab.is_none());
    say(&mut app, 2);
    app.redraw();
    assert!(view(&app).pinned(), "and a new line keeps it there");
  }

  #[test]
  fn the_drag_matches_the_wheel() {
    // the wheel by N px and a drag that lands on the same offset leave the view in the same place
    let mut a = full();
    a.scroll(5000);
    a.redraw();
    let want = view(&a).scroll_px();
    let mut b = full();
    let t = bar(&b);
    b.pointer = (t.thumb.x + 2, t.thumb.y + 1);
    b.press();
    let target = bar(&a).thumb.y + 1;
    drag_to(&mut b, target);
    b.release();
    let got = view(&b).scroll_px();
    let per_px = t.range / (t.track.h - t.thumb.h) + 1;
    assert!((got - want).abs() <= 2 * per_px, "wheel {want} drag {got}");
  }

  #[test]
  fn a_click_on_the_track_pages_one_view_toward_it() {
    let mut app = full();
    let (b, h) = (bar(&app), app.chat_area().h);
    // below the thumb at the bottom is nothing to page to; above it goes up one view
    app.pointer = (b.thumb.x + 2, b.thumb.y - 5);
    app.press();
    app.redraw();
    assert_eq!(view(&app).scroll_px(), h, "one view up");
    assert!(app.hover.bar.grab.is_none(), "a page is not a hold");
    let b = bar(&app);
    app.pointer = (b.thumb.x + 2, b.thumb.bottom() + 5);
    app.press();
    app.redraw();
    assert_eq!(view(&app).scroll_px(), 0, "one view back down: following again");
    assert!(view(&app).pinned());
  }

  #[test]
  fn the_wheel_and_keys_are_as_they_were() {
    let mut app = full();
    app.scroll(300);
    app.redraw();
    assert_eq!(view(&app).scroll_px(), 300);
    let t = bar(&app);
    assert!(t.thumb.bottom() < t.track.bottom(), "the thumb follows a wheel scroll");
  }

  #[test]
  fn the_thumb_is_white_on_hover_and_while_dragged_and_idle_asks_for_nothing() {
    let mut app = full();
    let b = bar(&app);
    assert_eq!(app.sync_bar(false), None, "nothing changed: nothing to repaint");
    app.pointer_to(b.thumb.x + 2, b.thumb.y + 2);
    app.redraw();
    assert_eq!(px(&app, b.thumb.x + 2, b.thumb.y + 2), theme::fg(), "hover is white");
    assert_eq!(app.sync_bar(false), None, "and a second frame of it changes nothing");
    app.pointer_to(10, 10);
    app.redraw();
    assert_eq!(px(&app, b.thumb.x + 2, b.thumb.y + 2), theme::dim());
    app.pointer = (b.thumb.x + 2, b.thumb.y + 2);
    app.press();
    app.pointer_to(10, b.thumb.y - 30);
    app.redraw();
    let t = bar(&app);
    assert_eq!(px(&app, t.thumb.x + 2, t.thumb.y + 2), theme::fg(), "held: white wherever the pointer is");
    app.release();
    app.redraw();
    assert_eq!(px(&app, t.thumb.x + 2, t.thumb.y + 2), theme::dim(), "let go off the thumb: dim again");
  }

  #[test]
  fn a_press_in_the_lane_never_selects_a_line_or_starts_a_pick() {
    let mut app = full();
    let b = bar(&app);
    app.pointer = (b.thumb.x + 2, b.thumb.y - 3);
    app.press();
    assert!(app.picking.drag.is_none());
    assert!(view(&app).selected().is_none());
  }

  #[test]
  fn an_open_menu_over_the_lane_owns_the_press() {
    let mut app = full();
    assert_eq!(app.bar_surface(), Some(Surface::Chat));
    app.overlay = Some(Overlay::Pop(crate::app::pop::Pop::plain(vec![], (10, 10))));
    assert_eq!(app.bar_surface(), Some(Surface::Menu));
    let b = bar(&app);
    app.pointer = (b.thumb.x + 2, b.thumb.y - 3);
    assert!(!app.bar_press(), "the menu has no bar: the press is the menu's to close");
  }
}
