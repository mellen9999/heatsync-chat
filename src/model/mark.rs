// the one platform mark: [T] [K] [Y] [H], or [?] when a platform name is one we do not know. a row's mark is a
// pure function of its own data: [H] when the row stands for two or more legs of one send (or is a heatsync-only
// line, which names Mark::Heatsync itself), else the platform it was said on, signed in or not, sent through
// heatsync or not. every surface asks here; none spells a letter or a colour itself
use std::sync::atomic::{AtomicBool, Ordering};

use super::message::{Message, Platform, flag};
use crate::ui::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
  Twitch,
  Kick,
  Youtube,
  Heatsync,
  // an ingest bug: a platform name nothing here knows
  Unknown,
}

impl From<Platform> for Mark {
  fn from(p: Platform) -> Self {
    match p {
      Platform::Twitch => Mark::Twitch,
      Platform::Kick => Mark::Kick,
      Platform::Youtube => Mark::Youtube,
    }
  }
}

static WARNED: AtomicBool = AtomicBool::new(false);

impl Mark {
  // a row's mark: [H] once it stands for two or more legs of one send, else the one chat it was said in
  pub fn of(m: &Message) -> Mark {
    if m.x.as_ref().is_some_and(|x| x.multi) { Mark::Heatsync } else { m.platform.into() }
  }

  // the mark a row wears, if it wears one. a status line (`Message::status`, the app's own words about what you
  // just did) is no chat row: no platform said it and heatsync did not carry it, so it wears none (the site and the
  // extension show the same words as a toast, which has no mark). every surface that draws a row's mark asks here
  pub fn worn(m: &Message) -> Option<Mark> {
    Some(Mark::of(m)).filter(|_| !m.has(flag::STATUS))
  }

  // the marks a row draws, left to right: its own chat's, or one per chat a send is known to be in (twitch, kick,
  // youtube order): the platforms the server names (`chats`), the legs your own send went to or that folded into the
  // row, and the platform the line was seen on. the server's `legs` is only a COUNT (two twitch rooms are legs 2,
  // chats [twitch]), so a count with nothing named draws the one chat the row can see: never a guess, never [H]
  pub fn drawn(m: &Message) -> Vec<Mark> {
    let Some(mk) = Self::worn(m) else { return Vec::new() };
    if mk != Mark::Heatsync {
      return vec![mk];
    }
    let legs = m.x.as_ref().map_or(&[][..], |x| &x.legs[..]);
    [Platform::Twitch, Platform::Kick, Platform::Youtube]
      .into_iter()
      .filter(|p| *p == m.platform || legs.contains(p))
      .map(Mark::from)
      .collect()
  }

  // a platform name off the wire. canonical names only (ingress normalizes aliases); anything else is
  // `Unknown`, reported once
  pub fn named(s: &str) -> Mark {
    match s {
      "twitch" => Mark::Twitch,
      "kick" => Mark::Kick,
      "youtube" => Mark::Youtube,
      "heatsync" => Mark::Heatsync,
      other => {
        if !WARNED.swap(true, Ordering::Relaxed) {
          eprintln!("mark: unknown platform {:?}", other.chars().take(32).collect::<String>());
        }
        Mark::Unknown
      }
    }
  }

  pub const fn letter(self) -> char {
    match self {
      Mark::Twitch => 'T',
      Mark::Kick => 'K',
      Mark::Youtube => 'Y',
      Mark::Heatsync => 'H',
      Mark::Unknown => '?',
    }
  }

  // the platform's name, what a hover on its logo says
  pub const fn name(self) -> &'static str {
    match self {
      Mark::Twitch => "twitch",
      Mark::Kick => "kick",
      Mark::Youtube => "youtube",
      Mark::Heatsync => "heatsync",
      Mark::Unknown => "?",
    }
  }

  // `[T]`
  pub const fn tag(self) -> &'static str {
    match self {
      Mark::Twitch => "[T]",
      Mark::Kick => "[K]",
      Mark::Youtube => "[Y]",
      // no tag: a line on heatsync alone names no platform
      Mark::Heatsync => "",
      Mark::Unknown => "[?]",
    }
  }

  // `[T2]`: the mark of a line from the second twitch channel of a tab that reads several. only a platform's own
  // mark is numbered: [H] and [?] say nothing about which channel
  pub fn tile(self, n: u8) -> String {
    match self {
      Mark::Twitch | Mark::Kick | Mark::Youtube if n > 0 => format!("[{}{n}]", self.letter()),
      _ => self.tag().to_owned(),
    }
  }

  // `[T] `, for a segment that sits before words
  pub const fn tag_sp(self) -> &'static str {
    match self {
      Mark::Twitch => "[T] ",
      Mark::Kick => "[K] ",
      Mark::Youtube => "[Y] ",
      Mark::Heatsync => "",
      Mark::Unknown => "[?] ",
    }
  }

  pub fn ink(self) -> u32 {
    match self {
      Mark::Twitch => theme::TWITCH,
      Mark::Kick => theme::green(),
      // youtube's red is trade dress we may not borrow: its letter is plain white like any neutral label (the site's PLATFORM_MARK_COLORS)
      Mark::Youtube => theme::fg(),
      Mark::Heatsync => theme::HEATSYNC,
      Mark::Unknown => theme::yellow(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_mark_is_its_rows_own_data() {
    let mut m = Message::system(1, Platform::Kick, "");
    assert_eq!(Mark::of(&m), Mark::Kick);
    m.extra().send = "S".into();
    assert_eq!(Mark::of(&m), Mark::Kick, "a send id alone says nothing of how many chats it went to");
    m.extra().multi = true;
    assert_eq!(Mark::of(&m), Mark::Heatsync, "two legs of one send upgrade it");
    assert_eq!(Mark::named("heatsync"), Mark::Heatsync);
    assert_eq!(Mark::named("yt"), Mark::Unknown, "an alias is not a platform here");
    assert_eq!(Mark::Unknown.tag(), "[?]");
    assert_eq!(Mark::Youtube.tag_sp(), "[Y] ");
  }

  // youtube's red is trade dress we may not borrow: the site draws its mark white, so does the box's tag
  #[test]
  fn youtubes_mark_is_drawn_white_never_its_red() {
    assert_eq!(Mark::Youtube.ink(), theme::fg());
  }

  // a status line is the app's own voice: no platform said it, heatsync did not carry it, so no mark
  #[test]
  fn a_status_line_is_no_platforms_row() {
    let m = Message::status(1, "added MeN to slot 12");
    assert_eq!(Mark::worn(&m), None);
    let mut said = Message::system(1, Platform::Twitch, "added MeN to slot 12");
    assert_eq!(Mark::worn(&said), Some(Mark::Twitch), "the same words from a platform keep its mark");
    said.extra().multi = true;
    assert_eq!(Mark::worn(&said), Some(Mark::Heatsync));
  }

  // [H] is gone from every list: a heatsync-only line (a whisper, a dm, a notification, a post) names no platform, so the
  // one mark type has no text for it. a surface that asked here and drew what came back draws nothing for it
  #[test]
  fn heatsync_has_no_text_to_draw() {
    assert_eq!(Mark::Heatsync.tag(), "");
    assert_eq!(Mark::Heatsync.tag_sp(), "");
    for n in 0..=9 {
      assert_eq!(Mark::Heatsync.tile(n), "", "a leg number never brings it back: {n}");
    }
    // a send to several chats draws each chat's own mark and never the heatsync one, whatever its legs say
    for legs in [vec![], vec![Platform::Twitch], vec![Platform::Kick, Platform::Youtube]] {
      let mut m = Message::system(1, Platform::Kick, "");
      m.extra().multi = true;
      m.extra().legs = legs.into();
      let drawn = Mark::drawn(&m);
      assert!(!drawn.is_empty() && !drawn.contains(&Mark::Heatsync), "{drawn:?}");
    }
  }
}
