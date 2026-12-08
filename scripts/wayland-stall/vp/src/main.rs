// a virtual pointer for scripts/wayland-stall.sh: `vp <seconds> <hz>` moves it in a small square, `hz` motion
// events a second (each with its frame), the way a gaming mouse polling at 8000hz does
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

struct Idle;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Idle {
  fn event(
    _: &mut Self,
    _: &wl_registry::WlRegistry,
    _: wl_registry::Event,
    _: &GlobalListContents,
    _: &Connection,
    _: &QueueHandle<Self>,
  ) {
  }
}
impl Dispatch<wl_seat::WlSeat, ()> for Idle {
  fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for Idle {
  fn event(
    _: &mut Self,
    _: &ZwlrVirtualPointerManagerV1,
    _: <ZwlrVirtualPointerManagerV1 as Proxy>::Event,
    _: &(),
    _: &Connection,
    _: &QueueHandle<Self>,
  ) {
  }
}
impl Dispatch<ZwlrVirtualPointerV1, ()> for Idle {
  fn event(
    _: &mut Self,
    _: &ZwlrVirtualPointerV1,
    _: <ZwlrVirtualPointerV1 as Proxy>::Event,
    _: &(),
    _: &Connection,
    _: &QueueHandle<Self>,
  ) {
  }
}

fn main() {
  let a: Vec<String> = std::env::args().collect();
  let (secs, hz): (u64, u64) = match (a.get(1).and_then(|s| s.parse().ok()), a.get(2).and_then(|s| s.parse().ok())) {
    (Some(s), Some(h)) if h > 0 => (s, h),
    _ => {
      eprintln!("usage: vp <seconds> <hz>");
      std::process::exit(2);
    }
  };
  let conn = Connection::connect_to_env().expect("a wayland compositor to talk to");
  let (globals, mut queue) = registry_queue_init::<Idle>(&conn).expect("the registry");
  let qh = queue.handle();
  let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ()).expect("a seat");
  let manager: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=2, ()).expect("the virtual pointer protocol");
  let pointer = manager.create_virtual_pointer(Some(&seat), &qh, ());
  let start = Instant::now();
  let mut sent: u32 = 0;
  // a batch a millisecond at most: the sleep's own resolution is no finer
  let per = (hz / 1000).max(1);
  let tick = Duration::from_micros(1_000_000 * per / hz);
  let mut next = Instant::now();
  while start.elapsed() < Duration::from_secs(secs) {
    for _ in 0..per {
      let phase = sent % 200;
      let x = if phase < 100 { phase } else { 200 - phase };
      pointer.motion_absolute(start.elapsed().as_millis() as u32, 150 + x, 300 + x, 1280, 720);
      pointer.frame();
      sent += 1;
    }
    conn.flush().expect("the compositor to stay");
    queue.dispatch_pending(&mut Idle).expect("events");
    next += tick;
    if let Some(wait) = next.checked_duration_since(Instant::now()) {
      std::thread::sleep(wait);
    }
  }
  eprintln!("sent {sent}");
}
