// the age step before adult categories (nsfw, violence, weapons, drugs, hate). the site and the extension refuse
// to turn one on until the account is 18 or older, and the terminal asks "are you 18 or older?" first; this is the
// same step. a yes is kept in its own file on this device (the terminal's `age`, the word `18+`), never in the
// settings file, so a hand-edited `show_nsfw=true`, a settings backup and a copied settings file cannot grant it.
// turning a category off never asks. a signed-in account the site calls under 18 (or cannot verify) wins over the
// device's yes (`blocked`), held in memory only: the file is never rewritten, and signing out is the device's answer
use crate::heatsync::content::Cat;
use crate::model::settings::Settings;
use crate::store;

const FILE: &str = "age";
const YES: &str = "18+";

// the signed-in account is under 18, or cannot be verified (the site's `age_blocked`): the account wins over the
// device's file, the safer mistake. never written to disk, so signing out is the device's own answer again
#[cfg(not(test))]
static BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// each test runs on its own thread: its own account, so parallel tests never see each other's
#[cfg(test)]
thread_local!(static BLOCKED: std::sync::atomic::AtomicBool = const { std::sync::atomic::AtomicBool::new(false) });

// the account's word: true = under 18 or unverifiable, false = nothing against it (or signed out)
pub fn account_blocks(on: bool) {
  use std::sync::atomic::Ordering::Relaxed;
  #[cfg(not(test))]
  BLOCKED.store(on, Relaxed);
  #[cfg(test)]
  BLOCKED.with(|b| b.store(on, Relaxed));
}

// the signed-in account says no, whatever this device was told
pub fn blocked() -> bool {
  use std::sync::atomic::Ordering::Relaxed;
  #[cfg(not(test))]
  return BLOCKED.load(Relaxed);
  #[cfg(test)]
  BLOCKED.with(|b| b.load(Relaxed))
}

// this device's own file says 18+ (the account's word is not asked)
pub fn device() -> bool {
  store::read(FILE).is_some_and(|t| t.trim() == YES)
}

// adult switches may show: this device has been told the person is 18 or older and no signed-in account says
// otherwise
pub fn confirmed() -> bool {
  device() && !blocked()
}

// remember the yes. a failed save is said by the store, and the categories stay off
pub fn confirm() -> std::io::Result<()> {
  store::write(FILE, &format!("{YES}\n"))
}

// the switches that may show anything: with no yes on this device, none. the one place the shown set is built
pub fn content(set: &Settings) -> [(Cat, bool); 5] {
  let on = confirmed();
  set.content().map(|(c, v)| (c, v && on))
}

// no yes on this device: every adult switch the settings hold is put off, so a switch never reads on while
// nothing shows. true = something was on
pub fn hold(set: &mut Settings) -> bool {
  if confirmed() {
    return false;
  }
  set.content().into_iter().filter(|x| x.1).fold(false, |m, (c, _)| set.set_content(c, false) | m)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn nothing_shows_until_this_device_has_a_yes() {
    let mut s = Settings { show_nsfw: true, show_hate: true, ..Settings::default() };
    assert!(!confirmed());
    assert!(content(&s).iter().all(|x| !x.1));
    assert!(hold(&mut s));
    assert!(!s.show_nsfw && !s.show_hate);
    assert!(!hold(&mut s), "nothing left to hold");
  }

  #[test]
  fn a_yes_lets_the_switches_through_and_is_kept_in_its_own_file() {
    confirm().unwrap();
    assert!(confirmed());
    assert_eq!(store::read("age").as_deref(), Some("18+\n"));
    let mut s = Settings { show_nsfw: true, show_drugs: true, ..Settings::default() };
    assert_eq!(content(&s).iter().filter(|x| x.1).count(), 2);
    assert!(!hold(&mut s));
    assert!(s.show_nsfw && s.show_drugs);
  }

  #[test]
  fn only_the_gates_own_file_with_its_own_word_counts() {
    store::write("age", "yes\n").unwrap();
    assert!(!confirmed(), "any other word is no");
    store::write("age", "").unwrap();
    store::write("settings", "age=18+\nshow_nsfw=true\n").unwrap();
    assert!(!confirmed(), "the settings file cannot grant it");
  }
}
