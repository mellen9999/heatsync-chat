// more than one os window over one app. the app holds ONE copy of every connection, tab, setting and picture; what
// belongs to a single window (its canvas, box, scroll-by-pointer state, open menu, caret, size) is the `Win` set
// below. a popped-out tab keeps its window's set in its `Pop`; an event for that window swaps the sets, runs the
// ordinary one-window code on it, and swaps them back, so the popped window has the same box, menus, picker and
// completions as the main one and nothing in them knows a second window exists. `cur` says a swap is in force
use std::rc::Rc;

use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowId};

use super::{App, Gfx};
use crate::model::popwin::Geo;
use crate::model::tabs::Kind;
use crate::model::vi::{Mode, Vi};
use crate::ui::canvas::{Canvas, Rect};

macro_rules! window_state {
  ($($f:ident : $t:ty = $d:expr,)*) => {
    pub(super) struct Win { $(pub(super) $f: $t,)* }
    impl Win {
      // a window with nothing open, nothing typed and nothing under the pointer
      pub(super) fn blank() -> Win {
        Win { $($f: $d,)* }
      }
      // exchange this set with the app's own
      pub(super) fn swap(&mut self, app: &mut App) {
        $(std::mem::swap(&mut app.$f, &mut self.$f);)*
      }
    }
  };
}

window_state! {
  gfx: Option<Gfx> = None,
  canvas: Canvas = Canvas::new(1, 1),
  damage: super::render::Damage = Default::default(),
  occluded: bool = false,
  mods: ModifiersState = ModifiersState::default(),
  pointer: (i32, i32) = (0, 0),
  picking: super::select::Picking = Default::default(),
  hover: super::pointer::Hover = Default::default(),
  hover_dirty: bool = false,
  cursor: winit::window::CursorIcon = winit::window::CursorIcon::Default,
  line: crate::model::line::Line = Default::default(),
  mode: Mode = Mode::Insert,
  vi: Vi = Default::default(),
  chord: Option<char> = None,
  shown_mode: (Vec<crate::ui::mode_label::Seg>, String, bool, bool) = Default::default(),
  complete: Option<crate::model::complete::Complete> = None,
  reply: Option<crate::net::Reply> = None,
  sug: super::suggest::SuggestUi = Default::default(),
  prompt: Option<crate::model::line::Line> = None,
  picker: Option<crate::model::picker::Picker> = None,
  pick_due: Option<std::time::Instant> = None,
  edit: Option<super::engage::Edit> = None,
  ime: crate::model::ime::Ime = Default::default(),
  ime_win: super::ime::ImeWin = Default::default(),
  input_h: i32 = 0,
  input_dirty: bool = true,
  input_hit: Option<crate::ui::input_bar::Hit> = None,
  login_link: Option<Rect> = None,
  input_next: Option<std::time::Instant> = None,
  over_input: bool = false,
  over_last: Option<Rect> = None,
  find: super::find::FindUi = Default::default(),
  overlay: Option<super::overlay::Overlay> = None,
  form: Option<crate::model::chan::Form> = None,
  form_hover: Option<crate::ui::form::Hit> = None,
  tour: Option<crate::model::tour::Tour> = None,
  screen: Option<super::screen::Screen> = None,
  img_view: Option<super::img_view::ImgView> = None,
  logs: Option<crate::model::logs::Logs> = None,
  chain: Option<super::chain::Open> = None,
  rover: Option<super::rover::Rover> = None,
  rows: bool = false,
  hints: Option<super::hints::Hints> = None,
  tip: Option<crate::ui::tip::Tip> = None,
  tip_next: Option<std::time::Instant> = None,
  tabcard: super::tabcard::TabCard = Default::default(),
  peek: Option<super::peek::Peek> = None,
  media_peek: Option<super::media_peek::MediaPeek> = None,
  peek_due: Option<std::time::Instant> = None,
  tag: super::tagcard::TagUi = Default::default(),
  bar_hits: Vec<Rect> = Vec::new(),
  bar_rows: i32 = 1,
  bar_map: Vec<usize> = Vec::new(),
  bar_dirty: bool = true,
  pin_bar: super::pin::PinBar = Default::default(),
  jump: super::jump::Jump = Default::default(),
  modbar: super::modbar::ModBar = Default::default(),
  pred_bar: super::pred::PredBar = Default::default(),
  lock_sec: Option<std::time::Instant> = None,
  seen_look: u32 = 0,
  voice: crate::a11y::win::Voice = Default::default(),
}

// one popped-out tab's window
pub(super) struct Pop {
  // None only in a test, which has no window system
  pub(super) id: Option<WindowId>,
  // the tab it shows: by uid, since places in the list move
  pub(super) uid: u64,
  // the tab's feeds line, which its remembered size and place are filed under
  pub(super) key: String,
  // while the pop's own set is in force this holds the main window's, and the other way round
  pub(super) other: Option<Win>,
  pub(super) geo: Geo,
  // the window asked to close: the tab goes back to the main window after the event
  pub(super) closing: bool,
}

// the swap in force: (the popped tab's uid, the uid of the tab the main window had open)
pub(super) type Cur = (u64, u64);

impl App {
  // every line looks different now (size, font, theme): the other windows paint whole again. nothing to do with one window
  pub(super) fn look_changed(&mut self) {
    if !self.pops.is_empty() {
      self.look_gen = self.look_gen.wrapping_add(1);
    }
  }

  // true while a popped-out window's set is in force: that window has no tab bar and one tab, and cannot leave it
  pub(super) fn in_pop(&self) -> bool {
    self.cur.is_some()
  }

  // the tab at `i` lives in a window of its own
  pub(super) fn is_popped(&self, i: usize) -> bool {
    self.tabs.get(i).is_some_and(|t| self.pops.iter().any(|p| p.uid == t.uid))
  }

  // the views this window lays out at its own width: all but the popped ones in the main window, the one tab in a popped one
  pub(super) fn views_here(&mut self) -> impl Iterator<Item = &mut crate::ui::chat_view::ChatView> + '_ {
    let cur = self.cur.map(|c| c.0);
    let popped: Vec<u64> = self.pops.iter().map(|p| p.uid).collect();
    self
      .tabs
      .iter_mut()
      .filter(move |t| match cur {
        Some(u) => t.uid == u,
        None => !popped.contains(&t.uid),
      })
      .flat_map(super::Tab::views)
  }

  // the window system's handle for `id`'s window, whichever set holds it
  pub(super) fn gfx_of(&mut self, id: WindowId) -> Option<&mut Gfx> {
    if self.gfx.as_ref().is_some_and(|g| g.window.id() == id) {
      return self.gfx.as_mut();
    }
    self.pops.iter_mut().filter_map(|p| p.other.as_mut()?.gfx.as_mut()).find(|g| g.window.id() == id)
  }

  // every window, to draw again
  pub(super) fn wake_all(&self) {
    for g in self.gfx.iter().chain(self.pops.iter().filter_map(|p| p.other.as_ref()?.gfx.as_ref())) {
      g.window.request_redraw();
    }
  }

  // put pop `i`'s window set in force. false = its tab is gone (the pop goes with the next reap)
  pub(super) fn enter_pop(&mut self, i: usize) -> bool {
    let Some(uid) = self.pops.get(i).map(|p| p.uid) else { return false };
    let Some(at) = self.tabs.iter().position(|t| t.uid == uid) else {
      self.pops[i].closing = true;
      return false;
    };
    let Some(mut w) = self.pops[i].other.take() else { return false };
    w.swap(self);
    self.pops[i].other = Some(w);
    let main_uid = self.tabs.get(self.active).map_or(0, |t| t.uid);
    self.active = at;
    self.cur = Some((uid, main_uid));
    true
  }

  // the main window's set back in force, with the tab it had open
  pub(super) fn leave_pop(&mut self) {
    let Some((uid, main_uid)) = self.cur.take() else { return };
    let Some(i) = self.pops.iter().position(|p| p.uid == uid) else { return };
    if let Some(mut w) = self.pops[i].other.take() {
      w.swap(self);
      self.pops[i].other = Some(w);
    }
    self.active = self.tabs.iter().position(|t| t.uid == main_uid).unwrap_or(0);
    // a tab opened from the popped window, or a change that re-laid every view at its width, left the main
    // window's views at the wrong one
    let w = self.body().w;
    self.views_here().for_each(|v| v.resize(w));
    self.fix_active();
  }

  // what a window does with an event: the main window's own code, or a popped one's under its set
  pub(super) fn route_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
    if let Some(g) = self.gfx_of(id) {
      g.ax.event(&g.window, &ev);
    }
    let Some(i) = self.pops.iter().position(|p| p.id == Some(id)) else {
      return self.main_event(el, ev);
    };
    match &ev {
      WindowEvent::CloseRequested => self.pops[i].closing = true,
      // the screen's scale is the main window's: a popped one draws at it
      WindowEvent::ScaleFactorChanged { .. } => {}
      other => {
        self.note_geo(i, other);
        if self.enter_pop(i) {
          let before = self.set.render();
          self.main_event(el, ev);
          // what the loop's idle turn does for the main window, done under this one's set
          self.hover_flush();
          self.sync_ime();
          let changed = before != self.set.render();
          self.leave_pop();
          if changed {
            self.relayout_all();
          }
        }
      }
    }
    self.reap_pops();
  }

  // a popped window moved or was resized: remember where, for the next time and for the file
  fn note_geo(&mut self, i: usize, ev: &WindowEvent) {
    let p = &mut self.pops[i];
    match ev {
      WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => (p.geo.w, p.geo.h) = (s.width, s.height),
      WindowEvent::Moved(pos) => (p.geo.x, p.geo.y) = (Some(pos.x), Some(pos.y)),
      _ => {}
    }
  }

  // a pop whose tab is gone or whose window was closed goes: its window closes, its size is kept, the tab shows
  // in the main window again (the one it was closed from)
  pub(super) fn reap_pops(&mut self) {
    if self.cur.is_some() {
      return;
    }
    let gone: Vec<usize> = (0..self.pops.len())
      .filter(|&i| self.pops[i].closing || !self.tabs.iter().any(|t| t.uid == self.pops[i].uid))
      .collect();
    if gone.is_empty() {
      return;
    }
    for i in gone.into_iter().rev() {
      let p = self.pops.remove(i);
      if self.book.put(&p.key, p.geo) {
        self.book.save();
      }
      let back = self.tabs.iter().position(|t| t.uid == p.uid);
      drop(p);
      if let Some(b) = back {
        self.select(b);
      }
    }
    self.fix_active();
    self.bar_dirty = true;
    self.damage.expose = true;
    self.wake_all();
  }

  // the sizes and places of every open popped window go to the file (quitting)
  pub(super) fn pops_save(&mut self) {
    let mut changed = false;
    for p in &self.pops {
      changed |= self.book.put(&p.key, p.geo);
    }
    if changed {
      self.book.save();
    }
  }

  // open `tab` in a window of its own. false = it can't be (not a channel tab, already out, no window system)
  pub(super) fn pop_out(&mut self, el: &ActiveEventLoop, tab: usize) -> bool {
    let Some(t) = self.tabs.get(tab).filter(|t| t.kind == Kind::Chat && !t.sources.is_empty()) else { return false };
    if self.in_pop() || self.is_popped(tab) {
      return false;
    }
    let (uid, name) = (t.uid, t.name.to_string());
    let key = super::tabs::spec_of(t).line();
    let geo = self.book.get(&key).unwrap_or_else(Geo::first);
    let Some(gfx) = self.new_gfx(el, PhysicalSize::new(geo.w, geo.h).into(), geo.x.zip(geo.y), &name) else {
      return false;
    };
    let size = gfx.window.inner_size();
    let id = gfx.window.id();
    let mut w = Win::blank();
    w.gfx = Some(gfx);
    w.mode = if self.set.vi { Mode::Normal } else { Mode::Insert };
    w.seen_look = self.look_gen;
    self.pops.push(Pop { id: Some(id), uid, key, other: Some(w), geo, closing: false });
    // the window's own canvas takes its size, and the tab its width
    let i = self.pops.len() - 1;
    if self.enter_pop(i) {
      self.resize(size.width, size.height);
      self.leave_pop();
    }
    self.fix_active();
    self.bar_dirty = true;
    self.wake_all();
    true
  }

  // a window and its pixel surface, hidden until the screen reader's adapter has seen it
  pub(super) fn new_gfx(
    &mut self,
    el: &ActiveEventLoop,
    size: winit::dpi::Size,
    at: Option<(i32, i32)>,
    title: &str,
  ) -> Option<Gfx> {
    use super::{APP_ID, winsys};
    let icon = crate::ui::logo::window_rgba().and_then(|(px, w)| winit::window::Icon::from_rgba(px, w, w).ok());
    let mut attrs =
      Window::default_attributes().with_title(title).with_window_icon(icon).with_inner_size(size).with_visible(false);
    if let Some((x, y)) = at {
      attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(x, y));
    }
    let attrs = winsys::named(attrs, APP_ID);
    let window = match el.create_window(attrs) {
      Ok(w) => Rc::new(w),
      Err(e) => {
        eprintln!("window: {e}");
        return None;
      }
    };
    let proxy = self.proxy.clone()?;
    let ax = crate::a11y::win::Access::new(el, &window, proxy);
    window.set_visible(true);
    let surface =
      softbuffer::Context::new(window.clone()).and_then(|ctx| softbuffer::Surface::new(&ctx, window.clone()));
    match surface {
      Ok(surface) => Some(Gfx { window, surface, ax }),
      Err(e) => {
        eprintln!("surface: {e}");
        None
      }
    }
  }
}

impl App {
  // the loop's turn: a pop-out asked for is made, a pop whose tab left or window closed is cleared, and the main window
  // never rests on a tab that lives in a window of its own
  pub(super) fn pop_idle(&mut self, el: &ActiveEventLoop) {
    if let Some(uid) = self.pop_ask.take()
      && let Some(i) = self.tabs.iter().position(|t| t.uid == uid)
    {
      self.pop_out(el, i);
    }
    self.reap_pops();
    if !self.pops.is_empty() && !self.in_pop() && self.is_popped(self.active) {
      self.fix_active();
    }
  }

  // alt-o: pop the open tab out into a window of its own; in a popped window, put it back
  pub(super) fn pop_toggle(&mut self) {
    if let Some((uid, _)) = self.cur {
      if let Some(p) = self.pops.iter_mut().find(|p| p.uid == uid) {
        p.closing = true;
      }
    } else if let Some(t) = self.tabs.get(self.active).filter(|t| t.kind == Kind::Chat && !t.sources.is_empty()) {
      self.pop_ask = Some(t.uid);
    }
    self.wake();
  }
}
