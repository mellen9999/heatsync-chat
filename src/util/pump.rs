// a wayland compositor drops a client that stops reading its socket: dwl did it after ~1s of a 1000hz
// mouse moving over the window (a send buffer that fills is a dead client). the ui thread is the only
// reader, so any stall on it (a disk sync, swapped-out pages, a long layout) used to end the window.
// this thread watches the socket: data that has sat unread while the ui thread made no progress is read
// here, into libwayland's own queues, and the ui thread dispatches it the moment it is back. it never
// dispatches anything itself, and it sleeps (no wakeups at all) while the socket is quiet
// the only unsafe here is the foreign display and the poll; each site says why it holds
#![allow(unsafe_code)]
use std::sync::atomic::{AtomicU64, Ordering};

// the ui thread's turns so far: a number that stands still is a thread that is stuck (or idle, and then
// the socket is quiet)
static TURNS: AtomicU64 = AtomicU64::new(0);

// the ui thread began a turn (an event is being handled)
pub fn turn() {
  TURNS.fetch_add(1, Ordering::Relaxed);
}

#[cfg(all(unix, not(target_os = "macos")))]
pub use wl::{start, stop};

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub fn start(_: &winit::event_loop::ActiveEventLoop) {}
#[cfg(not(all(unix, not(target_os = "macos"))))]
pub fn stop() {}

#[cfg(all(unix, not(target_os = "macos")))]
mod wl {
  use super::TURNS;
  use std::os::fd::{AsRawFd, OwnedFd};
  use std::sync::atomic::Ordering;
  use std::sync::{Mutex, PoisonError};
  use std::time::{Duration, Instant};
  use wayland_backend::client::{Backend, WaylandError};

  // a socket that sat unread this long with the ui thread standing still is read for it. a healthy
  // thread reads within microseconds. the compositor flushes per event, so the socket holds a count of
  // messages, not bytes: a kill took ~1s at a 1kHz mouse and ~0.2s at 8kHz (measured), so this stays far under
  const LATE: Duration = Duration::from_millis(10);
  // a stall at least this long is told (stderr), with what the ui thread was blocked in
  const TELL: Duration = Duration::from_millis(400);

  // true once the display may be gone: the thread must not touch it again
  static STOPPED: Mutex<bool> = Mutex::new(false);

  struct Display(*mut std::ffi::c_void);
  // SAFETY: a wl_display is thread-safe by libwayland's contract (prepare_read / read_events are its
  // multi-thread reading protocol); it is only used while STOPPED is false
  unsafe impl Send for Display {}

  // the window is ending: the display goes away next, so the reader lets go of it first (waits for a read in flight)
  pub fn stop() {
    *STOPPED.lock().unwrap_or_else(PoisonError::into_inner) = true;
  }

  // start reading for the window `el` belongs to (wayland only)
  pub fn start(el: &winit::event_loop::ActiveEventLoop) {
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    let Some(RawDisplayHandle::Wayland(h)) = el.display_handle().ok().map(|d| d.as_raw()) else { return };
    let d = Display(h.display.as_ptr());
    // SAFETY: gettid has no preconditions
    let tid = unsafe { libc::gettid() };
    *STOPPED.lock().unwrap_or_else(PoisonError::into_inner) = false;
    if let Err(e) = std::thread::Builder::new().name("wl-read".into()).spawn(move || run(d, tid)) {
      eprintln!("wl-read thread: {e}");
    }
  }

  fn run(d: Display, ui_tid: i32) {
    // SAFETY: the display is alive until `stop` has the switch; this backend neither owns nor disconnects it
    // (and is never dropped: its queue would be freed on a display that may be gone by then)
    let backend = std::mem::ManuallyDrop::new(unsafe { Backend::from_foreign_display(d.0.cast()) });
    // a copy of the descriptor: waiting on it stays safe whatever becomes of the display
    let Ok(fd) = backend.poll_fd().try_clone_to_owned() else { return };
    loop {
      match wait(&fd, -1) {
        Some(true) => {}
        Some(false) => continue,
        None => return,
      }
      let seen = TURNS.load(Ordering::Relaxed);
      std::thread::sleep(LATE);
      if TURNS.load(Ordering::Relaxed) != seen {
        continue;
      }
      // stuck: read for it until the thread moves again (or the socket goes quiet)
      let (began, what) = (Instant::now(), blocked_in(ui_tid));
      let mut read = false;
      while TURNS.load(Ordering::Relaxed) == seen {
        match wait(&fd, 50) {
          Some(true) if pull(&backend).is_some() => read = true,
          Some(false) => break,
          _ => return,
        }
      }
      if read && began.elapsed() + LATE >= TELL {
        let ms = (began.elapsed() + LATE).as_millis();
        eprintln!("ui thread stalled {ms}ms{what}: the compositor's socket was read meanwhile");
      }
    }
  }

  // wait for data on the socket: Some(true) = there is some, Some(false) = nothing yet, None = hung up or broken
  fn wait(fd: &OwnedFd, ms: i32) -> Option<bool> {
    let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd, count 1
    let n = unsafe { libc::poll(&mut p, 1, ms) };
    if n < 0 {
      return (std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted).then_some(false);
    }
    if p.revents & (libc::POLLERR | libc::POLLNVAL) != 0
      || (p.revents & libc::POLLIN == 0 && p.revents & libc::POLLHUP != 0)
    {
      return None;
    }
    Some(n > 0)
  }

  // one read of what is waiting. None = stop for good (told to, or the connection is gone: the ui thread finds
  // that out and ends the window its own way)
  fn pull(backend: &Backend) -> Option<()> {
    let stopped = STOPPED.lock().unwrap_or_else(PoisonError::into_inner);
    if *stopped {
      return None;
    }
    // None: another thread's read left events on the backend's inner queue, which must be emptied before
    // the next read may start (the ui thread does the same when it finds them; both are safe together)
    let Some(guard) = backend.prepare_read() else {
      return backend.dispatch_inner_queue().ok().map(drop);
    };
    match guard.read() {
      Ok(_) => Some(()),
      Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Some(()),
      Err(_) => None,
    }
  }

  // what the ui thread is blocked in, read from /proc (the kernel function it sleeps in)
  fn blocked_in(tid: i32) -> String {
    let stat = std::fs::read_to_string(format!("/proc/self/task/{tid}/stat")).unwrap_or_default();
    let state = stat.rsplit(')').next().and_then(|s| s.trim().chars().next()).unwrap_or('?');
    let wchan = std::fs::read_to_string(format!("/proc/self/task/{tid}/wchan")).unwrap_or_default();
    match (state, wchan.trim()) {
      ('R', _) => " (running)".to_owned(),
      (s, "" | "0") => format!(" (state {s})"),
      (s, w) => format!(" (state {s} in {w})"),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_turn_moves_the_count() {
    let a = TURNS.load(Ordering::Relaxed);
    turn();
    turn();
    assert!(TURNS.load(Ordering::Relaxed) >= a + 2);
  }
}
