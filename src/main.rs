// the release exe on windows has no console window; stdio.rs gives its words somewhere to go
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod a11y;
mod app;
mod avatars;
mod badges;
mod bench;
mod chatlog;
mod cosmetics;
mod emotes;
mod fake;
mod heatsync;
mod i18n;
mod images;
#[cfg(test)]
mod jsonfuzz;
mod law;
mod model;
mod net;
mod store;
mod ui;
mod util;

use i18n::{f, t};
use winit::event_loop::EventLoop;

fn help() -> String {
  let [config, cache] = util::dirs::HELP_FOLDERS;
  f("misc.cli.help", &[("config", config), ("cache", cache)]) + "\n"
}

// the second launch's one plain sentence, for when the running window can't be reached (an older
// version, no socket): said to the terminal and as a desktop notification, since a launcher shows neither

// what a start that could not open a window says on stderr. the window library's own words name a file in
// the machine that built the app, so with no display to open on (a bare terminal, ssh, a container) the line says that, and what to do
fn no_window_line(why: &str, display: bool) -> String {
  if display {
    return format!("event loop: {why}");
  }
  "heatsync-chat: no display found (WAYLAND_DISPLAY and DISPLAY are both empty): run it from a desktop session, not a plain terminal or ssh"
    .into()
}

// a graphical session names itself in one of these; windows always has one
fn has_display() -> bool {
  if cfg!(windows) {
    return true;
  }
  ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

fn already_open(given: &[Box<str>]) {
  if store::wake_running(given) {
    return;
  }
  util::notify::send("heatsync-chat", t("misc.cli.open_title"), t("misc.cli.open_body"));
  println!("{}", t("misc.cli.open_said"));
  util::stdio::alert("heatsync-chat", t("misc.cli.open_said"));
  util::notify::shutdown();
}

// the saved tabs; lines that aren't channels are kept in tabs.bak and said so in chat
fn saved_tabs() -> Vec<Box<str>> {
  let mut good = Vec::new();
  let mut junk = 0;
  for l in store::load_tabs() {
    // extras that no longer read (a hand edit, a cap) lose only themselves, never the tab
    match [l.as_ref(), store::primary_of(&l)].into_iter().find(|c| model::chan::Spec::from_line(c).is_ok()) {
      Some(c) => good.push(c.into()),
      None => junk += 1,
    }
  }
  if junk > 0 {
    store::salvage_tabs(&good, junk);
  }
  good
}

// the text to `out`, and the exit status: a closed pipe (`| head`, a pager quit) is a normal quiet end, any other
// write error is one plain line and a failure
fn write_all_quietly(out: &mut impl std::io::Write, text: &str) -> i32 {
  match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
    Ok(()) => 0,
    Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => 0,
    Err(e) => {
      eprintln!("heatsync-chat: couldn't write the licenses: {e}");
      1
    }
  }
}

fn print_licenses() -> i32 {
  write_all_quietly(&mut std::io::stdout().lock(), include_str!("../THIRD-PARTY-NOTICES.txt"))
}

fn main() {
  util::mem::limit_arenas();
  // the terminal text (--help, errors) speaks the machine's language when it is a reviewed one until a saved setting says otherwise
  i18n::apply(0);
  let args: Vec<String> = std::env::args().skip(1).collect();
  if args.iter().any(|a| a.starts_with('-')) {
    util::stdio::attach_terminal();
  }
  util::stdio::log_stderr();
  util::crash::install();
  if let Some(bad) = args.iter().find(|a| a.starts_with('-') && !matches!(a.as_str(), "--flood" | "--bench")) {
    match bad.as_str() {
      "-h" | "--help" => return print!("{}", help()),
      "-V" | "--version" => return println!("heatsync-chat {}", env!("CARGO_PKG_VERSION")),
      // the licenses of the open-source packages inside, as the file shipped beside the app carries them
      "--licenses" => match print_licenses() {
        0 => return,
        code => std::process::exit(code),
      },
      _ => {
        eprintln!("{}", f("misc.cli.bad_option", &[("option", bad)]));
        std::process::exit(2);
      }
    }
  }
  if args.first().map(String::as_str) == Some("--bench") {
    let n = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10_000);
    if !bench::run(n) {
      std::process::exit(1);
    }
    return;
  }
  let flood = args.iter().any(|a| a == "--flood");
  let given: Vec<Box<str>> = args
    .iter()
    .filter(|a| !a.starts_with('-'))
    .map(|a| a.trim_start_matches('#').to_ascii_lowercase().into())
    .collect();

  store::init();
  net::update::tidy();
  images::cache::init();
  // the test window (--flood) may sit beside a real one; a real one may not
  let _lock = if flood {
    None
  } else {
    match store::lock_instance() {
      Some(Err(())) => return already_open(&given),
      Some(Ok(held)) => Some(held),
      None => None,
    }
  };

  // channels on the command line are for this run: the saved tabs are neither read nor overwritten
  let channels = if given.is_empty() {
    saved_tabs()
  } else {
    store::pin_tabs();
    given
  };

  if rustls::crypto::ring::default_provider().install_default().is_err() {
    eprintln!("tls provider already installed");
  }
  let el = match EventLoop::<net::NetEvent>::with_user_event().build() {
    Ok(el) => el,
    Err(e) => {
      eprintln!("{}", no_window_line(&e.to_string(), has_display()));
      util::crash::note(&format!("event loop: {e}"));
      util::stdio::alert("heatsync-chat", t("misc.cli.no_window"));
      std::process::exit(1);
    }
  };
  // only the lock holder binds, so a second launch can reach this window
  if let (Some(_), Some(l)) = (&_lock, store::bind_wake()) {
    let proxy = el.create_proxy();
    store::serve_wake(l, move |open| proxy.send_event(net::NetEvent::Raise(open)).is_ok());
  }
  // a click on a desktop popup reaches the window as an event: raising it needs the loop
  let proxy = el.create_proxy();
  util::notify::on_click(move |c| proxy.send_event(net::NetEvent::Clicked(c)).is_ok());
  let net = net::Net::spawn(el.create_proxy());
  let mut app = app::App::new(net, channels, flood);
  app.set_proxy(el.create_proxy());
  let ran = el.run_app(&mut app);
  util::notify::shutdown();
  // the window system ended the loop (the compositor dropped us): what is waiting is saved, the why goes to
  // crash.log, and the app starts over in this one's place unless it keeps happening (util::crash::restart)
  if let Err(e) = ran {
    eprintln!("{e}");
    app.save_all();
    eprintln!("restart: {}", util::crash::restart(&format!("window ended: {e}")));
    std::process::exit(1);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // a run with no display exits 1 saying so in one plain line, not with the window library's error and the
  // path of its source file on the build machine
  #[test]
  fn no_display_is_said_in_one_plain_line() {
    let why = "os error at /home/b/.cargo/registry/src/winit-0.30.13/src/platform_impl/linux/mod.rs:765: neither WAYLAND_DISPLAY nor WAYLAND_SOCKET nor DISPLAY is set.";
    let said = no_window_line(why, false);
    assert!(said.contains("no display found") && !said.contains(".cargo") && !said.contains('\n'), "{said}");
    // with a display the window library's own reason is the useful part
    assert!(no_window_line("x", true).contains("event loop: x"));
  }

  // a writer that fails the way a closed pipe or a full disk does
  struct Fails(std::io::ErrorKind);
  impl std::io::Write for Fails {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
      Err(self.0.into())
    }
    fn flush(&mut self) -> std::io::Result<()> {
      Ok(())
    }
  }

  // what broke for a person: `heatsync-chat --licenses | head` panicked "failed printing to stdout"
  #[test]
  fn a_closed_pipe_ends_the_licenses_quietly_and_any_other_failure_does_not() {
    assert_eq!(write_all_quietly(&mut Fails(std::io::ErrorKind::BrokenPipe), "text"), 0);
    assert_eq!(write_all_quietly(&mut Fails(std::io::ErrorKind::StorageFull), "text"), 1);
    let mut got = Vec::new();
    assert_eq!(write_all_quietly(&mut got, "text"), 0);
    assert_eq!(got, b"text");
  }
}
