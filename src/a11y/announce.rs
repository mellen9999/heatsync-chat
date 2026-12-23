// what a screen reader is told as chat comes in, and how often. the site's rule (client/components/chat-tile/
// sr-announce.js): `all` says everything, `mentions` only lines that @ you (and whispers), `off` nothing; a mention
// keeps its last few lines and each is clipped; a backfill of history is not "just now". this adds the one thing a
// native window needs that a page gets from its reader: a busy chat must not be a firehose, so lines gather and go
// out together, at most one announcement per gap, the newest few, and a mention is never the one that is dropped
use crate::i18n::f;
use crate::model::settings::SrAnnounce;

// lines one announcement may hold: older ones carry no information, only weight
pub const KEEP: usize = 4;
// the quiet between two announcements, ms
pub const GAP_MS: i64 = 2000;
// a line's words, clipped to this many characters
pub const MAX_CHARS: usize = 200;
// a line older than this is history, not news, ms
const STALE_MS: i64 = 2 * 60 * 1000;
// how an announcement that repeats the last one's words still changes the name the reader watches
const NUDGE: char = '\u{200b}';

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
  Line,
  Mention,
  Whisper,
}

#[derive(Default, Debug)]
pub struct Announcer {
  // oldest first: (this line must not be the one dropped, its words)
  pending: Vec<(bool, String)>,
  last: Option<i64>,
  nudge: bool,
}

fn clip(s: &str) -> String {
  match s.char_indices().nth(MAX_CHARS) {
    Some((at, _)) => format!("{}…", s[..at].trim_end()),
    None => s.to_owned(),
  }
}

impl Announcer {
  // a new line, said at `ts` (ms; 0 = unknown), heard at `now`. true = it will be said
  pub fn offer(&mut self, mode: SrAnnounce, now: i64, ts: i64, kind: Kind, who: &str, text: &str) -> bool {
    let loud = kind != Kind::Line;
    if mode == SrAnnounce::Off || (mode == SrAnnounce::Mentions && !loud) {
      return false;
    }
    if ts > 100_000_000_000 && now - ts > STALE_MS {
      return false;
    }
    let text = clip(text.trim());
    if text.is_empty() {
      return false;
    }
    let line = match kind {
      Kind::Mention => f("app.sr.mention", &[("name", who), ("text", &text)]),
      _ if who.is_empty() => text,
      _ => format!("{who}: {text}"),
    };
    self.pending.push((loud, line));
    while self.pending.len() > KEEP {
      let drop = self.pending.iter().position(|p| !p.0).unwrap_or(0);
      self.pending.remove(drop);
    }
    true
  }

  // the words to announce now, if any are waiting and the gap since the last one has passed
  pub fn take(&mut self, now: i64) -> Option<String> {
    if self.pending.is_empty() || self.last.is_some_and(|l| now - l < GAP_MS) {
      return None;
    }
    self.last = Some(now);
    let mut said = self.pending.drain(..).map(|p| p.1).collect::<Vec<_>>().join("\n");
    self.nudge = !self.nudge;
    if self.nudge {
      said.push(NUDGE);
    }
    Some(said)
  }

  // ms until something waiting may be said (0 = now), none when nothing waits
  pub fn due(&self, now: i64) -> Option<i64> {
    if self.pending.is_empty() {
      return None;
    }
    Some(self.last.map_or(0, |l| (l + GAP_MS - now).max(0)))
  }

  // the reader went away or the setting went quiet: nothing waiting is said late
  pub fn clear(&mut self) {
    self.pending.clear();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use SrAnnounce::{All, Mentions, Off};

  const NOW: i64 = 1_800_000_000_000;

  fn line(a: &mut Announcer, mode: SrAnnounce, who: &str, text: &str) -> bool {
    a.offer(mode, NOW, NOW, Kind::Line, who, text)
  }

  #[test]
  fn off_says_nothing_and_mentions_says_only_the_loud() {
    let mut a = Announcer::default();
    assert!(!line(&mut a, Off, "x", "hi"));
    assert!(!a.offer(Off, NOW, NOW, Kind::Mention, "x", "hi"), "off is off, even for a mention");
    assert!(!line(&mut a, Mentions, "x", "hi"));
    assert!(a.offer(Mentions, NOW, NOW, Kind::Mention, "x", "hi"));
    assert!(a.offer(Mentions, NOW, NOW, Kind::Whisper, "y", "psst"));
    assert!(line(&mut a, All, "z", "hello"));
    assert_eq!(
      a.take(NOW).as_deref().map(|s| s.trim_end_matches(NUDGE)),
      Some("x mentioned you: hi\ny: psst\nz: hello")
    );
  }

  #[test]
  fn history_and_empty_lines_are_not_news() {
    let mut a = Announcer::default();
    assert!(!a.offer(All, NOW, NOW - 3 * 60 * 1000, Kind::Line, "x", "old"));
    assert!(a.offer(All, NOW, NOW - 60 * 1000, Kind::Line, "x", "a minute ago"));
    assert!(a.offer(All, NOW, 0, Kind::Line, "x", "no clock"), "an unknown time is not stale");
    assert!(!line(&mut a, All, "x", "   "));
  }

  #[test]
  fn a_busy_chat_goes_out_as_one_announcement_at_a_time_the_newest_few() {
    let mut a = Announcer::default();
    for n in 0..20 {
      line(&mut a, All, "u", &format!("line {n}"));
    }
    let first = a.take(NOW).unwrap();
    assert_eq!(first.trim_end_matches(NUDGE).lines().count(), KEEP);
    assert!(first.contains("line 19") && !first.contains("line 15"), "{first}");
    // more arrive inside the gap: nothing is said yet, and what waits is due when the gap ends
    line(&mut a, All, "u", "next");
    assert_eq!(a.take(NOW + GAP_MS - 1), None);
    assert_eq!(a.due(NOW + 500), Some(GAP_MS - 500));
    assert!(a.take(NOW + GAP_MS).is_some());
    assert_eq!(a.due(NOW + 10 * GAP_MS), None);
  }

  #[test]
  fn a_mention_survives_a_flood_of_plain_lines() {
    let mut a = Announcer::default();
    a.offer(All, NOW, NOW, Kind::Mention, "boss", "look");
    for n in 0..10 {
      line(&mut a, All, "u", &format!("spam {n}"));
    }
    let said = a.take(NOW).unwrap();
    assert!(said.contains("boss mentioned you: look"), "{said}");
    assert_eq!(said.trim_end_matches(NUDGE).lines().count(), KEEP);
  }

  #[test]
  fn long_lines_are_clipped_and_the_same_words_twice_still_change() {
    let mut a = Announcer::default();
    line(&mut a, All, "u", &"w".repeat(500));
    let said = a.take(NOW).unwrap();
    assert!(said.chars().count() <= "u: ".len() + MAX_CHARS + 2, "{}", said.chars().count());
    assert!(said.contains('…'));
    line(&mut a, All, "u", "same");
    let one = a.take(NOW + GAP_MS).unwrap();
    line(&mut a, All, "u", "same");
    let two = a.take(NOW + 2 * GAP_MS).unwrap();
    assert_ne!(one, two, "a reader only speaks a name that changed");
  }

  #[test]
  fn the_first_line_after_quiet_is_immediate_and_a_cleared_one_is_never_said() {
    let mut a = Announcer::default();
    assert_eq!(a.due(NOW), None);
    line(&mut a, All, "u", "hi");
    assert_eq!(a.due(NOW), Some(0));
    a.clear();
    assert_eq!(a.take(NOW), None);
  }
}
