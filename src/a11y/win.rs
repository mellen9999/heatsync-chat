// one window's adapter to the operating system's accessibility api (at-spi on linux, uia on windows; macos has none
// here: the dependency compiles it out). it sits idle: nothing is built until a screen reader connects and asks
use accesskit_winit::Adapter;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::Window;

use super::announce::Announcer;
use super::tree::{Snapshot, Target, build};
use crate::net::NetEvent;

pub struct Access {
  adapter: Adapter,
}

impl Access {
  // must be made before the window is first shown
  pub fn new(el: &ActiveEventLoop, window: &Window, proxy: EventLoopProxy<NetEvent>) -> Self {
    Access { adapter: Adapter::with_event_loop_proxy(el, window, proxy) }
  }

  // every window event passes through first (the adapter follows focus and place)
  pub fn event(&mut self, window: &Window, ev: &winit::event::WindowEvent) {
    self.adapter.process_event(window, ev);
  }

  pub fn push(&mut self, snap: &Snapshot) {
    self.adapter.update_if_active(|| build(snap));
  }
}

// what one window says to a reader, apart from the adapter that carries it (so the rules are testable with no window)
#[derive(Default)]
pub struct Voice {
  // a reader is connected: only then is the window's tree worth building
  pub on: bool,
  pub announcer: Announcer,
  // the announcement last handed over (the live node's name), and the tree's last shape: an unchanged one is not sent again
  pub said: String,
  pub sig: u64,
  // what the reader last moved to (a row, the box): the tree's focus until the window says otherwise
  pub focus: Option<Target>,
}

impl Voice {
  // a reader connected or left
  pub fn connected(&mut self, on: bool) {
    *self = Voice { on, ..Voice::default() };
  }
}
