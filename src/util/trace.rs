// `HSC_TRACE_OWN=1 heatsync-chat`: one line per decision about a line of yours, in `own-trace.log` beside the settings
// (private, over 256 KiB it starts over). what a line did on its way in: the id twitch gave it, the room, the road it
// came by and what became of it. never a word anyone said, never a token. off unless the variable is exactly 1
use std::sync::OnceLock;

pub const LOG: &str = "own-trace.log";
const MAX: u64 = 256 * 1024;

pub fn on() -> bool {
  static ON: OnceLock<bool> = OnceLock::new();
  *ON.get_or_init(|| std::env::var_os("HSC_TRACE_OWN").is_some_and(|v| v == "1"))
}

pub fn own(what: std::fmt::Arguments) {
  if on() {
    let _ = crate::store::append(LOG, &format!("{} {what}\n", crate::util::time::now_ms()), MAX);
  }
}

#[cfg(test)]
mod tests {
  // off unless the variable says 1: a run without it writes nothing, so nothing here can leak by default
  #[test]
  fn off_by_default() {
    assert!(!super::on());
  }
}
