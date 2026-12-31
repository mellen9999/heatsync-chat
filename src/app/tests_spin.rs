// the event loop must not wake for a time that already passed (see wakes.rs). one test per way a deadline outlived
// its own tick
use std::time::{Duration, Instant};

use super::App;
use crate::model::message::Platform;
use crate::model::pending::{Leg, TIMEOUT_MS};
use crate::net::Net;
use crate::util::time::now_ms;

fn app() -> App {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app
}

fn ago(ms: u64) -> Instant {
  // a fresh windows box has been up for less than `ms`: an Instant before boot can't exist, so then it is just now
  Instant::now().checked_sub(Duration::from_millis(ms)).unwrap_or_else(Instant::now)
}

#[test]
fn a_send_past_its_timeout_reads_as_due_to_the_loop_that_asks() {
  let mut app = app();
  let leg = Leg::new(Platform::Kick, "x_q".into(), "hi".into(), None);
  app.pending.track(now_ms() - TIMEOUT_MS - 5_000, "s1", vec![leg]);
  // the loop takes its `now` first and reads the deadline after: it must not land past it
  let now = Instant::now();
  std::thread::sleep(Duration::from_millis(2));
  assert!(app.resend_due(now).is_some_and(|t| t <= now), "an overdue send is due, so its tick runs and tells it once");
  app.resend_tick(now_ms());
  assert!(app.resend_due(now).is_none(), "told once, nothing left to wake for");
}

#[test]
fn a_redraw_frees_the_animation_to_ask_again() {
  let mut app = app();
  app.anim_ask = Some(Instant::now());
  app.redraw();
  assert!(app.anim_ask.is_none());
}

#[test]
fn a_view_with_no_tab_keeps_no_frame_time() {
  let mut app = app();
  app.tabs.clear();
  app.next_anim = Some(ago(5_000));
  app.redraw();
  assert!(app.next_anim.is_none(), "no view, no animation to wait on");
}
