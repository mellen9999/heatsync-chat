// the one way to see an emote the viewer's switches hide: a read of the sets that skips nothing, and says which
// emote it landed on. only the drawing of a line asks (it makes a stub of the word, `resolve::hidden_word`); every
// other read of a set skips what is hidden as ever. per thread, so the net threads never see it
use std::cell::Cell;

use crate::heatsync::content::{Cw, cw_hidden};

// the flags and size of the emote a read answered with
pub type Seen = (Cw, (u16, u16));

thread_local! {
  static ON: Cell<bool> = const { Cell::new(false) };
  static SEEN: Cell<Option<Seen>> = const { Cell::new(None) };
}

fn on() -> bool {
  ON.with(Cell::get)
}

// flagged with something the viewer has not switched on, and not being looked at through `through`
pub fn hides(cw: Cw) -> bool {
  cw != 0 && !on() && cw_hidden(cw)
}

// the emote a read ended on, noted by the one place a read becomes an answer (`resolve::exact`)
pub fn note(cw: Cw, dims: (u16, u16)) {
  if on() {
    SEEN.with(|s| s.set(Some((cw, dims))));
  }
}

// `f` with nothing skipped, and the flags and size of the emote it answered with
pub fn through<T>(f: impl FnOnce() -> T) -> (T, Option<Seen>) {
  struct Off;
  impl Drop for Off {
    fn drop(&mut self) {
      ON.with(|o| o.set(false));
    }
  }
  SEEN.with(|s| s.set(None));
  ON.with(|o| o.set(true));
  let _off = Off;
  let out = f();
  (out, SEEN.with(Cell::take))
}
