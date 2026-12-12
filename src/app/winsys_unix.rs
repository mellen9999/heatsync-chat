// the window system's own corners on unix (wayland and x11); the other platforms have their own file
use winit::event_loop::ActiveEventLoop;
use winit::platform::wayland::{ActiveEventLoopExtWayland, WindowAttributesExtWayland};
use winit::platform::x11::WindowAttributesExtX11;
use winit::window::WindowAttributes;

// the app id (wayland) and WM_CLASS (x11): what the .desktop file's icon is matched on. inside a flatpak the
// desktop file is named for the app's flatpak id, so that id is the one to give
pub(super) fn named(attrs: WindowAttributes, id: &str) -> WindowAttributes {
  let flatpak = std::env::var("FLATPAK_ID").ok();
  let id = app_id(id, flatpak.as_deref());
  let attrs = WindowAttributesExtWayland::with_name(attrs, id, id);
  WindowAttributesExtX11::with_name(attrs, id, id)
}

// the flatpak's id when it has one that reads as a reverse-dns name (letters, digits, `_` `-`, dots between
// parts, at most 255), else ours
fn app_id<'a>(ours: &'a str, flatpak: Option<&'a str>) -> &'a str {
  let ok = |s: &str| {
    s.len() <= 255
      && s.contains('.')
      && s.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
  };
  flatpak.filter(|s| ok(s)).unwrap_or(ours)
}

// a focus request does nothing here, so a window nobody is looking at is made again where they are
pub(super) fn focus_by_reopening(el: &ActiveEventLoop) -> bool {
  el.is_wayland()
}

#[cfg(test)]
mod tests {
  use super::app_id;

  #[test]
  fn a_flatpak_id_is_the_app_id_and_anything_else_is_ours() {
    assert_eq!(app_id("heatsync-chat", Some("org.heatsync.Chat")), "org.heatsync.Chat");
    assert_eq!(app_id("heatsync-chat", None), "heatsync-chat");
    for bad in ["", "nodots", "a..b", ".a.b", "a.b.", "has space.x", "x.y/z", &"a.".repeat(200)] {
      assert_eq!(app_id("heatsync-chat", Some(bad)), "heatsync-chat", "{bad:?}");
    }
  }
}
