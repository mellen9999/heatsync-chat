// the window's first size: 420×800 logical, but never taller than the screen it opens on. a 1080p laptop at 150%
// scale is 720 logical px tall, and an 800px window put its bottom, and the box you type in, under the taskbar
use winit::dpi::LogicalSize;
use winit::event_loop::ActiveEventLoop;

const WIDE: f64 = 420.0;
const TALL: f64 = 800.0;
// the share of the screen's height the window takes: the rest is the title bar, the taskbar and a gap
const SHARE: f64 = 0.8;
// never shorter than this unless the screen itself is
const LEAST: f64 = 360.0;

// the screen the window opens on (the primary one, else any), in logical px; None when the system names none
pub(super) fn screen(el: &ActiveEventLoop) -> Option<(f64, f64)> {
  let m = el.primary_monitor().or_else(|| el.available_monitors().next())?;
  let s = m.size().to_logical::<f64>(m.scale_factor());
  Some((s.width, s.height))
}

// the size for a screen of `screen` logical px: the usual one, or what fits when the screen is small
pub(super) fn fit(screen: Option<(f64, f64)>) -> LogicalSize<f64> {
  let Some((w, h)) = screen.filter(|&(w, h)| w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0) else {
    return LogicalSize::new(WIDE, TALL);
  };
  LogicalSize::new(WIDE.min(w * 0.9), (h * SHARE).min(TALL).max(LEAST.min(h * 0.9)))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn of(w: f64, h: f64) -> (f64, f64) {
    let s = fit(Some((w, h)));
    (s.width, s.height)
  }

  #[test]
  fn a_roomy_screen_gets_the_usual_window() {
    assert_eq!(of(3840.0, 2160.0), (420.0, 800.0));
    assert_eq!(of(2560.0, 1440.0), (420.0, 800.0));
    assert_eq!(fit(None).height, 800.0, "no screen named: the usual one");
  }

  // the laptop case that hid the box you type in: 1080p at 150% is 1280×720, 768p at 100% is 1366×768
  #[test]
  fn a_short_screen_gets_a_window_that_fits_under_its_taskbar() {
    assert_eq!(of(1280.0, 720.0), (420.0, 576.0));
    assert!((of(1366.0, 768.0).1 - 614.4).abs() < 1e-9);
    for h in [600.0, 720.0, 768.0, 900.0, 1000.0, 1080.0] {
      assert!(of(1280.0, h).1 <= h * SHARE + 1e-9, "{h}");
    }
  }

  #[test]
  fn a_tiny_or_nonsense_screen_never_makes_a_nonsense_window() {
    assert_eq!(of(300.0, 400.0), (270.0, 360.0));
    let (w, h) = of(300.0, 200.0);
    assert!((1.0..=300.0).contains(&w) && (1.0..=200.0).contains(&h), "{w}×{h}");
    for bad in [(0.0, 0.0), (f64::NAN, 900.0), (900.0, f64::INFINITY), (-5.0, 700.0)] {
      assert_eq!(fit(Some(bad)), LogicalSize::new(420.0, 800.0), "{bad:?}");
    }
  }

  // at every scale a laptop runs at, the window the first launch gets holds the box you type in whole, under the chat
  #[test]
  fn the_box_you_type_in_sits_inside_the_first_window_at_every_scale() {
    for (dpi, screen) in [
      (1.0, (1366.0, 768.0)),
      (1.25, (1536.0, 864.0)),
      (1.5, (1280.0, 720.0)),
      (2.0, (1920.0, 1080.0)),
      (1.0, (3840.0, 2160.0)),
    ] {
      let (net, _rx) = super::super::Net::tap();
      let mut app = super::super::App::new(net, vec!["forsen".into()], false);
      app.dpi = dpi;
      app.res.set_scale(app.scale());
      let size = fit(Some(screen));
      app.resized((size.width * dpi as f64).round() as i32, (size.height * dpi as f64).round() as i32);
      app.redraw();
      let (bar, chat, input) = (app.bar(), app.chat_area(), app.input_area());
      let at =
        format!("{dpi}x on {screen:?}: bar {bar:?} chat {chat:?} box {input:?} in {}x{}", app.canvas.w, app.canvas.h);
      assert!(input.h > 0 && chat.h > 0, "{at}");
      assert!(input.y >= bar.bottom() && input.bottom() <= app.canvas.h, "{at}");
      assert_eq!(chat.bottom(), input.y, "{at}");
      // and the window itself is inside the screen: its height in logical px, plus a title bar
      assert!(size.height + 40.0 <= screen.1 * 0.9 || size.height == 800.0, "{at}");
    }
  }
}
