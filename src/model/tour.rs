// the first-run tour (the ext's cards, adapted): one idea a card, keyboard-driven, shown once per install,
// brought back by /tour. the first card is "your look" (stripes, text size), the last holds the switches that start
// off: both are rows over the real settings. no drawing here
use crate::model::schema::def;
use crate::model::settings::{Settings, ZOOM_MIN};
use crate::store;

// the marker file: its being there is the whole record. written when the tour first opens, so a crash or a quit
// halfway never has it greeting you twice
const SEEN: &str = "tour";

pub struct Card {
  // locale keys (`t` them where shown)
  pub title: &'static str,
  // short lines (the card is ~44 characters wide)
  pub lines: &'static [&'static str],
  // the switches on the card, each a real setting
  pub rows: &'static [Row],
  // the chat stays on screen behind the card: its rows change the chat's look, and the change is the point
  pub see_through: bool,
}

// a switch on a card. `Switch` is a settings row by id (the very row settings shows); `Small` is the text size read
// as a two-way switch: the smallest size the zoom allows, or the default
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
  Switch(&'static str),
  Small,
}

// the default zoom: `Small`'s off
const ZOOM_DEFAULT: u16 = 100;

impl Row {
  // any other zoom reads as off, so one tap on a custom size lands on small
  pub fn on(self, s: &Settings) -> bool {
    match self {
      Row::Switch(id) => def(id).and_then(|d| d.on(s)).unwrap_or(false),
      Row::Small => s.zoom == ZOOM_MIN,
    }
  }

  pub fn label(self) -> &'static str {
    match self {
      Row::Switch(id) => def(id).map_or("", |d| d.label_t()),
      Row::Small => crate::i18n::t("settings.tour.look.size"),
    }
  }

  pub fn tip(self) -> &'static str {
    match self {
      Row::Switch(id) => def(id).map_or("", |d| d.tip_t()),
      Row::Small => crate::i18n::t("settings.tour.look.size_tip"),
    }
  }

  // the zoom a tap on `Small` lands on: the default when it was on, the smallest otherwise
  pub fn small_next(s: &Settings) -> u16 {
    if Row::Small.on(s) { ZOOM_DEFAULT } else { ZOOM_MIN }
  }
}

const NO_ROWS: &[Row] = &[];

pub const CARDS: [Card; 7] = [
  Card {
    title: "settings.tour.look.title",
    lines: &["settings.tour.look.line1"],
    rows: &[Row::Switch("zebra"), Row::Small],
    see_through: true,
  },
  Card {
    title: "settings.tour.right_click.title",
    lines: &["settings.tour.right_click.line1", "settings.tour.right_click.line2"],
    rows: NO_ROWS,
    see_through: false,
  },
  Card {
    title: "settings.tour.slash.title",
    lines: &["settings.tour.slash.line1", "settings.tour.slash.line2", "settings.tour.slash.line3"],
    rows: NO_ROWS,
    see_through: false,
  },
  Card {
    title: "settings.tour.find.title",
    lines: &["settings.tour.find.line1", "settings.tour.find.line2"],
    rows: NO_ROWS,
    see_through: false,
  },
  Card {
    title: "settings.tour.channel.title",
    lines: &["settings.tour.channel.line1", "settings.tour.channel.line2", "settings.tour.channel.line3"],
    rows: NO_ROWS,
    see_through: false,
  },
  Card {
    title: "settings.tour.settings.title",
    lines: &["settings.tour.settings.line1", "settings.tour.settings.line2", "settings.tour.settings.line3"],
    rows: NO_ROWS,
    see_through: false,
  },
  Card {
    title: "settings.tour.off.title",
    lines: &["settings.tour.off.line1"],
    rows: &[Row::Switch("timestamps"), Row::Switch("vi")],
    see_through: false,
  },
];

pub const LAST: usize = CARDS.len() - 1;

// the most switches a card holds
pub const MAX_ROWS: usize = 2;

#[derive(Default)]
pub struct Tour {
  pub at: usize,
  // the focused switch on a card that has them
  pub row: usize,
}

// what a key asked of the tour
#[derive(PartialEq, Eq, Debug)]
pub enum Go {
  Stay,
  // the last card was finished, or the tour was skipped
  Done,
}

impl Tour {
  pub fn last(&self) -> bool {
    self.at == LAST
  }

  pub fn rows(&self) -> &'static [Row] {
    CARDS[self.at].rows
  }

  pub fn see_through(&self) -> bool {
    CARDS[self.at].see_through
  }

  // enter / right: the next card; after the last, done
  pub fn next(&mut self) -> Go {
    if self.last() {
      return Go::Done;
    }
    self.at += 1;
    self.row = 0;
    Go::Stay
  }

  pub fn back(&mut self) {
    self.at = self.at.saturating_sub(1);
    self.row = 0;
  }

  // j / k on a card's switches: stops at the ends
  pub fn step(&mut self, by: i32) {
    let n = self.rows().len();
    if n > 0 {
      self.row = self.row.saturating_add_signed(by as isize).min(n - 1);
    }
  }
}

pub fn seen() -> bool {
  store::read(SEEN).is_some()
}

pub fn mark_seen() {
  // a failed write is said once by the store; the tour just may come again
  let _ = store::write(SEEN, "1\n");
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::i18n::t;

  #[test]
  fn next_walks_every_card_then_is_done() {
    let mut t = Tour::default();
    for i in 1..CARDS.len() {
      assert_eq!(t.next(), Go::Stay);
      assert_eq!(t.at, i);
    }
    assert!(t.last());
    assert_eq!(t.next(), Go::Done);
    assert_eq!(t.at, LAST, "done stays on the last card");
  }

  #[test]
  fn back_stops_at_the_first_card() {
    let mut t = Tour { at: 2, row: 0 };
    t.back();
    t.back();
    t.back();
    assert_eq!(t.at, 0);
  }

  #[test]
  fn the_switch_cursor_lives_on_the_cards_that_have_switches_and_stops_at_the_ends() {
    let mut t = Tour { at: 2, row: 0 };
    t.step(1);
    assert_eq!(t.row, 0, "a card without switches has no cursor");
    for at in [0, LAST] {
      t = Tour { at, row: 0 };
      t.step(-1);
      assert_eq!(t.row, 0);
      for _ in 0..9 {
        t.step(1);
      }
      assert_eq!(t.row, CARDS[at].rows.len() - 1);
      t.next();
      t.back();
      assert_eq!(t.row, 0, "a new card starts on its first switch");
    }
  }

  #[test]
  fn the_look_card_is_first_and_the_only_one_that_shows_the_chat() {
    assert!(CARDS[0].see_through && CARDS[0].rows == [Row::Switch("zebra"), Row::Small]);
    assert!(CARDS[1..].iter().all(|c| !c.see_through));
    assert!(CARDS.iter().all(|c| c.rows.len() <= MAX_ROWS));
  }

  #[test]
  fn text_size_reads_as_a_switch_and_any_other_zoom_reads_as_off() {
    let at = |zoom| Settings { zoom, ..Settings::default() };
    assert!(Row::Small.on(&at(ZOOM_MIN)));
    for z in [100, 120, 300] {
      assert!(!Row::Small.on(&at(z)), "{z} is off");
      assert_eq!(Row::small_next(&at(z)), ZOOM_MIN, "one tap lands on small");
    }
    assert_eq!(Row::small_next(&at(ZOOM_MIN)), 100, "and back to the default");
    assert!(!Row::Small.on(&Settings::default()), "the default is off");
  }

  #[test]
  fn every_card_is_lowercase_short_and_every_switch_is_a_real_bool_row_that_starts_off() {
    for c in &CARDS {
      assert_eq!(t(c.title), t(c.title).to_lowercase());
      assert!(!c.lines.is_empty() && c.lines.len() <= 3);
      for l in c.lines {
        assert!(t(l).chars().count() <= 44, "{l}");
        assert_eq!(t(l), t(l).to_lowercase());
      }
      for r in c.rows {
        assert_eq!(r.label(), r.label().to_lowercase());
        assert!(!r.tip().is_empty());
        assert!(!r.on(&Settings::default()), "{r:?} starts off");
        if let Row::Switch(id) = r {
          let d = def(id).unwrap_or_else(|| panic!("{id}"));
          assert!(d.on(&Settings::default()).is_some(), "{id} is a switch");
        }
      }
    }
  }

  #[test]
  fn seen_is_remembered_across_runs() {
    store::remove(SEEN);
    assert!(!seen());
    mark_seen();
    assert!(seen());
    store::remove(SEEN);
  }
}
