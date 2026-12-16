//! started with no display (a bare terminal, ssh, a container) the app ends at once with one plain line and a
//! non-zero exit: not the window library's error naming a source file on the machine that built it
#![cfg(unix)]
use std::process::Command;

#[test]
fn no_display_ends_with_one_plain_line() {
  let home = std::env::temp_dir().join(format!("hsc-nodisplay-{}", std::process::id()));
  std::fs::create_dir_all(&home).unwrap();
  let out = Command::new(env!("CARGO_BIN_EXE_heatsync-chat"))
    .env_clear()
    .env("HOME", &home)
    .env("XDG_CONFIG_HOME", home.join("c"))
    .env("XDG_CACHE_HOME", home.join("k"))
    .env("XDG_RUNTIME_DIR", &home)
    .output()
    .unwrap();
  let _ = std::fs::remove_dir_all(&home);
  let err = String::from_utf8_lossy(&out.stderr);
  assert_eq!(out.status.code(), Some(1), "{err}");
  assert!(err.contains("no display found"), "{err}");
  assert!(!err.contains(".cargo") && !err.contains("winit"), "{err}");
}
