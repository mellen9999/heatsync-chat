// the signed-out feed's one way to fill itself: bring the twitch follows onto this device's follow list.
// pure: where it stands (`State`) and the line the empty following list says for it. the asking and the adding are
// in app/feedimport.rs
use crate::i18n::{f, t};

// the id of the line that starts it (a click or enter on it)
pub const IMPORT_ID: &str = "import";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
  #[default]
  Idle,
  // asked twitch for the follows (or waiting on its own screen)
  Reading,
  // twitch's list is in; heatsync is being asked which of them have an account
  Looking,
  // no twitch sign-in on this device
  Login,
  // the sign-in cannot read follows yet: twitch asks the person once more
  Scope,
  // twitch was asked and the person said no
  Refused,
  // twitch did not answer
  Down,
  // heatsync did not answer
  Heatsync,
  Done,
}

#[derive(Debug, Default)]
pub struct State {
  pub phase: Phase,
  // how many follows twitch listed, for the last read
  pub read: usize,
  // the person was sent to twitch's permission screen and has not come back
  pub asked_perm: bool,
  // set before each draw: signed out with nothing on this device's follow list. only then is the import offered
  pub device_empty: bool,
}

// what pressing the line does
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
  // nothing: the line only says where it stands
  None,
  Hot,
  Import,
}

impl State {
  // waiting on twitch for the follows
  pub fn reading(&self) -> bool {
    self.phase == Phase::Reading
  }

  // the empty following list's line and what pressing it does. a list that holds people (or a login) keeps the
  // usual line, which offers hot
  pub fn line(&self) -> (String, Press) {
    if !self.device_empty {
      return (t("chat1.feed.follows_empty").into(), Press::Hot);
    }
    let said = |key| (t(key).to_owned(), Press::Import);
    match self.phase {
      Phase::Idle => said("chat1.feed.import_ask"),
      Phase::Reading => (t("settings.import.reading").into(), Press::None),
      Phase::Looking => (t("chat1.feed.import_looking").into(), Press::None),
      Phase::Login => said("chat1.feed.import_login"),
      Phase::Scope => {
        (format!("{} · {} ›", t("settings.import.device_ask"), t("settings.import.device_go")), Press::Import)
      }
      Phase::Refused => said("chat1.feed.import_refused"),
      Phase::Down => said("chat1.feed.import_down"),
      Phase::Heatsync => said("chat1.feed.import_hs_down"),
      // it ran and nobody came of it: no more offers, hot is the way on
      Phase::Done if self.read == 0 => (t("chat1.feed.import_nobody").into(), Press::Hot),
      Phase::Done => (f("chat1.feed.import_none", &[("n", &self.read.to_string())]), Press::Hot),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn st(phase: Phase, read: usize, device_empty: bool) -> State {
    State { phase, read, asked_perm: false, device_empty }
  }

  // signed out with an empty device list the line offers the import; once it ran and added nobody it says so and
  // points at hot; a list with people (or a login) keeps the usual line
  #[test]
  fn the_empty_line_follows_where_the_import_stands() {
    let (text, press) = st(Phase::Idle, 0, true).line();
    assert_eq!(text, "you follow nobody here yet · add your twitch follows ›");
    assert_eq!(press, Press::Import);
    assert_eq!(st(Phase::Reading, 0, true).line(), ("reading your twitch follows…".into(), Press::None));
    let (text, press) = st(Phase::Done, 87, true).line();
    assert_eq!(text, "none of your 87 twitch follows post on heatsync yet · see hot ›");
    assert_eq!(press, Press::Hot, "never offered again as if it would help");
    assert_eq!(st(Phase::Done, 0, true).line().1, Press::Hot);
    for phase in [Phase::Idle, Phase::Done, Phase::Down, Phase::Login] {
      assert_eq!(
        st(phase, 5, false).line(),
        ("nobody you follow has posted yet · see hot ›".into(), Press::Hot),
        "{phase:?}: signed in, or a list with people, is unchanged"
      );
    }
  }

  #[test]
  fn each_stop_says_its_own_reason_and_offers_the_way_on() {
    for (phase, words) in [
      (Phase::Login, "log in with twitch to read who you follow ›"),
      (Phase::Scope, "twitch will ask to let heatsync read who you follow · continue to twitch ›"),
      (Phase::Refused, "twitch didn't allow it · try again ›"),
      (Phase::Down, "couldn't reach twitch · try again ›"),
      (Phase::Heatsync, "couldn't reach heatsync · try again ›"),
    ] {
      assert_eq!(st(phase, 0, true).line(), (words.into(), Press::Import), "{phase:?}");
    }
    assert_eq!(st(Phase::Looking, 0, true).line().1, Press::None);
    assert_eq!(st(Phase::Done, 0, true).line().0, "you don't follow anyone on twitch yet · see hot ›");
  }
}
