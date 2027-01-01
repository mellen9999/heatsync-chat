// one stream start (or one switch into a game) is ONE row, whichever platforms tell it. the first platform to
// report draws its row at once; another platform telling the same person's same news inside JOIN_MS adds its mark
// to that row in place (no second row, no jump, the first title and game stay). past the window the other
// platform's news is a row of its own. pure, the clock passed in
use std::collections::VecDeque;

use super::message::Platform;
use super::stream_events::{Line, Tone};

// how long after a row was drawn another platform's telling of it still joins that row
pub const JOIN_MS: i64 = 10 * 60_000;
const CAP: usize = 64;

struct Open {
  at: i64,
  tone: Tone,
  game: Box<str>,
  // every platform the row stands for and the channel it heard it on, the first teller first
  on: Vec<(Platform, Box<str>)>,
  // the person's other channels where the followed list knows them (divergent handles)
  legs: Vec<(Platform, Box<str>)>,
  // the id the row was drawn under
  id: Box<str>,
}

#[derive(Default)]
pub struct Joins(VecDeque<Open>);

// a channel's name as the person: `@` of a youtube handle and the case dropped
fn name(c: &str) -> String {
  c.trim_start_matches('@').to_ascii_lowercase()
}

// the marks a row wears, in the one fixed order [T][K][Y]: the platforms it stands for
pub fn marks(first: Platform, also: &[Platform]) -> Vec<Platform> {
  [Platform::Twitch, Platform::Kick, Platform::Youtube]
    .into_iter()
    .filter(|p| *p == first || also.contains(p))
    .collect()
}

impl Joins {
  // a go-live or a switch is told: the id of the open row it joins and the platforms that row now also stands for,
  // this one added (the caller marks the row where it stands, in every view). None = no such row, the line draws a
  // row of its own
  pub fn join(&mut self, now: i64, l: &Line, legs: &[(Platform, Box<str>)]) -> Option<(Box<str>, Box<[Platform]>)> {
    if !matches!(l.tone, Tone::Online | Tone::Switch) {
      return None;
    }
    self.0.retain(|o| now - o.at < JOIN_MS);
    let who = name(&l.channel);
    let o = self.0.iter_mut().rev().find(|o| {
      o.tone == l.tone
        && (l.tone == Tone::Online || o.game == l.game)
        && !o.on.iter().any(|(p, _)| *p == l.platform)
        && (o.on.iter().any(|(_, c)| name(c) == who)
          || o.legs.iter().any(|(p, c)| *p == l.platform && name(c) == who)
          || legs.iter().any(|(p, c)| o.on.iter().any(|(q, d)| p == q && name(c) == name(d))))
    })?;
    o.on.push((l.platform, l.channel.clone()));
    Some((o.id.clone(), o.on.iter().skip(1).map(|(p, _)| *p).collect()))
  }

  // the youtube channel that told the row drawn under `id`, when youtube is one of its platforms: its mark links there
  pub fn youtube_of(&self, id: &str) -> Option<Box<str>> {
    let o = self.0.iter().rev().find(|o| &*o.id == id)?;
    o.on.iter().find(|(p, _)| *p == Platform::Youtube).map(|(_, c)| c.clone())
  }

  // a row was drawn (under `id`) for this go-live or switch: later tellings of it join it
  pub fn open(&mut self, now: i64, l: &Line, legs: &[(Platform, Box<str>)], id: &str) {
    if !matches!(l.tone, Tone::Online | Tone::Switch) {
      return;
    }
    if self.0.len() >= CAP {
      self.0.pop_front();
    }
    self.0.push_back(Open {
      at: now,
      tone: l.tone,
      game: l.game.clone(),
      on: vec![(l.platform, l.channel.clone())],
      legs: legs.to_vec(),
      id: id.into(),
    });
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn line(p: Platform, ch: &str, tone: Tone, game: &str) -> Line {
    let what = if tone == Tone::Online { format!("went live — {game}") } else { format!("switched — {game}") };
    Line::new(p, ch, "", None, tone, &what)
  }

  #[test]
  fn a_second_platform_inside_ten_minutes_joins_the_first_row_and_after_that_it_is_its_own() {
    let mut j = Joins::default();
    let k = line(Platform::Kick, "peanut", Tone::Online, "Just Chatting");
    j.open(0, &k, &[], "r1");
    let t = line(Platform::Twitch, "Peanut", Tone::Online, "Just Chatting");
    let (id, also) = j.join(9 * 60_000, &t, &[]).expect("joins");
    assert_eq!((&*id, also.to_vec()), ("r1", vec![Platform::Twitch]));
    assert!(j.join(9 * 60_000 + 1, &t, &[]).is_none(), "its platform is on the row already");
    let mut j = Joins::default();
    j.open(0, &k, &[], "r1");
    assert!(j.join(JOIN_MS, &t, &[]).is_none(), "ten minutes on, a row of its own");
  }

  #[test]
  fn another_person_or_another_kind_of_news_never_joins() {
    let mut j = Joins::default();
    let k = line(Platform::Kick, "peanut", Tone::Online, "Chat");
    j.open(0, &k, &[], "r1");
    assert!(j.join(1000, &line(Platform::Twitch, "walnut", Tone::Online, "Chat"), &[]).is_none());
    assert!(j.join(1000, &line(Platform::Twitch, "peanut", Tone::Switch, "Chat"), &[]).is_none());
  }

  #[test]
  fn a_switch_joins_only_when_the_game_matches() {
    let mut j = Joins::default();
    let k = line(Platform::Kick, "peanut", Tone::Switch, "Dune");
    j.open(0, &k, &[], "r1");
    assert!(j.join(1000, &line(Platform::Twitch, "peanut", Tone::Switch, "Stonewards"), &[]).is_none());
    assert!(j.join(1000, &line(Platform::Twitch, "peanut", Tone::Switch, "Dune"), &[]).is_some());
  }

  #[test]
  fn a_card_leg_with_another_handle_joins() {
    let mut j = Joins::default();
    let k = line(Platform::Kick, "as_exgold", Tone::Online, "Chat");
    let legs = [(Platform::Twitch, "asmongold".into())];
    j.open(0, &k, &legs, "r1");
    assert!(j.join(1000, &line(Platform::Twitch, "asmongold", Tone::Online, "Chat"), &[]).is_some());
  }

  #[test]
  fn marks_come_in_one_order_whoever_told_first() {
    assert_eq!(marks(Platform::Kick, &[Platform::Twitch]), vec![Platform::Twitch, Platform::Kick]);
    assert_eq!(marks(Platform::Twitch, &[]), vec![Platform::Twitch]);
  }
}
