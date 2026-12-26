// heatsync plus tenure: how long an active plus member has been subbed, and the sub badge for it.
// `/api/paints` answers `plus_since` only while they are entitled, so a date here means an active sub
use crate::i18n::{t, tn};

// the average month, 365.2425 / 12 days in ms
const MONTH_MS: i64 = 2_629_746_000;

// the badge's steps in whole months, 10 years of them; 120 is the last, the ultimate. a sub wears the highest step at or under their months.
// the site's SUB_BADGE_TIERS (client/utils/plus-tenure.js): the same numbers, pinned by a test
pub const TIERS: [u32; 17] = [0, 1, 2, 3, 6, 9, 12, 18, 24, 36, 48, 60, 72, 84, 96, 108, 120];
// 5 years and up have an animated picture as well
pub const ANIMATED_FROM: u32 = 60;

// whole months on plus since `since` (unix ms)
pub fn months(since: i64, now: i64) -> i64 {
  ((now - since) / MONTH_MS).max(0)
}

// the step `months` stands on: the highest of TIERS at or under it
pub fn tier(months: i64) -> u32 {
  TIERS.iter().rev().find(|&&t| months >= i64::from(t)).copied().unwrap_or(0)
}

// the badge's picture on the site: `sub-MMM-<18|36>.<png|webp>`, MMM the step padded to 3 digits. every step
// has the png; steps from 5 years also an animated webp. the file is the size made for the device px the badge is
// drawn at (18, 36 or 72: `badge_size`)
pub fn url(tier: u32, px: u32, animated: bool) -> String {
  let size = [18, 36, 72][crate::images::url::badge_size(&[18, 36, 72], px)];
  let ext = if animated && tier >= ANIMATED_FROM { "webp" } else { "png" };
  format!("https://heatsync.org/assets/badges/sub/sub-{tier:03}-{size}.{ext}")
}

// the badge's hover words: "heatsync sub · new" under a month, else the whole months
pub fn words(months: i64) -> String {
  if months < 1 { t("ui.card.sub_new").to_owned() } else { tn("ui.card.sub_months", months as u64, &[]) }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_steps_are_the_sites_seventeen() {
    assert_eq!(TIERS, [0, 1, 2, 3, 6, 9, 12, 18, 24, 36, 48, 60, 72, 84, 96, 108, 120]);
    assert_eq!(TIERS.len(), 17);
    assert_eq!(ANIMATED_FROM, 60);
  }

  #[test]
  fn a_sub_stands_on_the_highest_step_at_or_under_their_months() {
    for (m, want) in [
      (0, 0),
      (1, 1),
      (2, 2),
      (3, 3),
      (4, 3),
      (5, 3),
      (6, 6),
      (8, 6),
      (9, 9),
      (11, 9),
      (12, 12),
      (17, 12),
      (18, 18),
      (23, 18),
      (24, 24),
      (35, 24),
      (36, 36),
      (47, 36),
      (48, 48),
      (59, 48),
      (60, 60),
      (71, 60),
      (72, 72),
      (107, 96),
      (108, 108),
      (119, 108),
      (120, 120),
      (121, 120),
      (999, 120),
    ] {
      assert_eq!(tier(m), want, "{m} months");
    }
    // a clock behind the server's: no negative tenure, the first step
    assert_eq!(tier(-5), 0);
  }

  #[test]
  fn months_are_whole_months_of_the_average_month() {
    let now = 100 * MONTH_MS;
    assert_eq!(MONTH_MS as f64, 365.2425 * 86_400_000.0 / 12.0);
    // one ms short of a month is not a month
    assert_eq!(months(now - MONTH_MS + 1, now), 0);
    assert_eq!(months(now - MONTH_MS, now), 1);
    assert_eq!(months(now - 14 * MONTH_MS - 1, now), 14);
    assert_eq!(months(now + MONTH_MS, now), 0);
  }

  #[test]
  fn the_picture_is_named_by_step_size_and_motion() {
    let base = "https://heatsync.org/assets/badges/sub/";
    assert_eq!(url(0, 18, false), format!("{base}sub-000-18.png"));
    assert_eq!(url(0, 36, true), format!("{base}sub-000-36.png"), "the first steps have no animation");
    assert_eq!(url(59, 18, true), format!("{base}sub-059-18.png"));
    assert_eq!(url(60, 18, false), format!("{base}sub-060-18.png"), "motion off: the still");
    assert_eq!(url(60, 18, true), format!("{base}sub-060-18.webp"));
    assert_eq!(url(60, 36, true), format!("{base}sub-060-36.webp"));
    assert_eq!(url(120, 36, false), format!("{base}sub-120-36.png"));
    assert_eq!(url(120, 36, true), format!("{base}sub-120-36.webp"));
    // off the made sizes: the one at least twice as tall (a zoomed 23, 27, 30), else the biggest
    for px in [19, 23, 27, 30, 40, 54, 200] {
      assert_eq!(url(12, px, false), format!("{base}sub-012-72.png"), "{px}");
    }
    assert_eq!(url(12, 36, false), format!("{base}sub-012-36.png"));
    assert_eq!(url(12, 18, false), format!("{base}sub-012-18.png"));
    // every step's address is one the image loader accepts
    for t in TIERS {
      for (px, an) in [(18, false), (23, true), (36, false), (72, true)] {
        assert!(crate::images::url::allowed(&url(t, px, an)), "{t}");
      }
    }
  }

  #[test]
  fn the_words_say_new_one_month_and_many() {
    assert_eq!(words(0), "heatsync sub · new");
    assert_eq!(words(1), "heatsync sub · 1 month");
    assert_eq!(words(14), "heatsync sub · 14 months");
  }
}
