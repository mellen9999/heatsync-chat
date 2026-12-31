// went-live / switched-to / went-offline rows of the channels open as tabs, signed in or not: heatsync's public
// live-status (the red dot's poll) names who is live and, on a newer server, the game each is playing, and what
// changed between two answers is told as the same lines the socket's frames make. a room's own frames come only
// when the server can ask about that channel (and a device with no login is sent none), so a tab on a channel
// nobody else is watching would sit silent through its go-live and its switches; a frame and an answer never say
// one event twice (`tell`). pure: no net
use std::collections::{HashMap, HashSet};

use super::message::Platform;
use super::stream_events::{Line, Tone};

type Key = (Platform, Box<str>);

// answers in a row a live channel may be left out of before it is called signed off: one short answer (a busy
// twitch, a dropped call) is not a stream ending, and a false sign-off would tell the go-live again
const GONE_AFTER: u8 = 2;
// the channels any one map holds (open tabs are few; a hostile answer cannot grow it)
const MAX_KEYS: usize = 512;

#[derive(Default)]
pub struct Rows {
  // channels a good answer has been read for: the first one only starts the book (who is live already is no news)
  seen: HashSet<Key>,
  // who was live at the last answer, with the game they were on (empty: not known yet)
  live: HashMap<Key, Box<str>>,
  // answers in a row each live channel was left out of
  missed: HashMap<Key, u8>,
  // the game each channel was last told to be on, whichever source said it: the room's frame, the followed poll or
  // this one. the same switch told twice, a minute or more apart, is one row
  said: HashMap<Key, Box<str>>,
}

impl Rows {
  // one live-status answer for `p`: `asked` names, the `live` ones among them, the `games` it named, and the names it
  // could not check (`unknown`, left as they were). the lines it makes, in the order asked
  pub fn answer(
    &mut self,
    p: Platform,
    asked: &[Box<str>],
    live: &[Box<str>],
    games: &HashMap<Key, Box<str>>,
    unknown: &HashSet<Key>,
  ) -> Vec<Line> {
    let mut out = Vec::new();
    for name in asked {
      let k: Key = (p, name.to_ascii_lowercase().into());
      if unknown.contains(&k) {
        continue;
      }
      let on = live.iter().any(|l| l.eq_ignore_ascii_case(name));
      let game = games.get(&k).cloned().unwrap_or_default();
      if !self.seen.contains(&k) {
        if self.seen.len() >= MAX_KEYS {
          continue;
        }
        self.seen.insert(k.clone());
        if on {
          self.live.insert(k, game);
        }
        continue;
      }
      match (self.live.get_mut(&k), on) {
        (None, true) => {
          self.missed.remove(&k);
          out.push(Line::went_live(p, &k.1, &game));
          self.live.insert(k, game);
        }
        (Some(old), true) => {
          self.missed.remove(&k);
          if game.is_empty() {
            // no game named this time: the one held stays, so it cannot flip back and forth
          } else if old.is_empty() {
            // a cold lookup names the game a read later: learned, never a switch
            *old = game;
          } else if *old != game {
            out.push(Line::switched(p, &k.1, &game, old));
            *old = game;
          }
        }
        (Some(_), false) => {
          let n = self.missed.entry(k.clone()).or_insert(0);
          *n += 1;
          if *n >= GONE_AFTER {
            self.missed.remove(&k);
            self.live.remove(&k);
            out.push(Line::went_offline(p, &k.1));
          }
        }
        (None, false) => {}
      }
    }
    out
  }

  // only channels still open keep a place in the book
  pub fn keep(&mut self, open: impl Fn(Platform, &str) -> bool) {
    let open = |k: &Key| open(k.0, &k.1);
    self.seen.retain(open);
    self.live.retain(|k, _| open(k));
    self.missed.retain(|k, _| open(k));
    self.said.retain(|k, _| open(k));
  }

  // a switch the server replays from history (`follow:history`): false when the channel was already told to be on that
  // game, whatever the clock between the two says (the live line is on screen, a minute or an hour old). a game
  // the book knows nothing of is learned, so the live frame for it that follows is the same news; one it already knows
  // is never moved back to an older game
  pub fn replayed(&mut self, l: &Line) -> bool {
    let k: Key = (l.platform, l.channel.to_ascii_lowercase().into());
    if l.tone != Tone::Switch || l.game.is_empty() {
      return true;
    }
    match self.said.get(&k) {
      Some(g) => !g.eq_ignore_ascii_case(&l.game),
      None => {
        if self.said.len() >= MAX_KEYS {
          self.said.clear();
        }
        self.said.insert(k, l.game.clone());
        true
      }
    }
  }

  // a line about to be drawn, from any source: false when it is a switch to the game the channel is already told
  // to be on. a go-live names its game, a sign-off forgets it
  pub fn tell(&mut self, l: &Line) -> bool {
    let k: Key = (l.platform, l.channel.to_ascii_lowercase().into());
    // a go-live or sign-off said by a frame moves the book of a channel it reads, so the next answer does not say it
    // again (a signed-in account is sent frames and reads the answers too)
    if self.seen.contains(&k) {
      match l.tone {
        Tone::Online => {
          self.missed.remove(&k);
          self.live.insert(k.clone(), l.game.clone());
        }
        Tone::Offline => {
          self.missed.remove(&k);
          self.live.remove(&k);
        }
        _ => {}
      }
    }
    match l.tone {
      Tone::Switch | Tone::Online if !l.game.is_empty() => {
        if l.tone == Tone::Switch && self.said.get(&k).is_some_and(|g| g.eq_ignore_ascii_case(&l.game)) {
          return false;
        }
        if self.said.len() >= MAX_KEYS && !self.said.contains_key(&k) {
          self.said.clear();
        }
        self.said.insert(k, l.game.clone());
        true
      }
      Tone::Offline => {
        self.said.remove(&k);
        true
      }
      _ => true,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn names(v: &[&str]) -> Vec<Box<str>> {
    v.iter().map(|s| (*s).into()).collect()
  }

  fn games(v: &[(&str, &str)]) -> HashMap<Key, Box<str>> {
    v.iter().map(|(c, g)| ((Platform::Twitch, (*c).into()), (*g).into())).collect()
  }

  fn said(r: &mut Rows, asked: &[&str], live: &[&str], g: &[(&str, &str)]) -> Vec<String> {
    r.answer(Platform::Twitch, &names(asked), &names(live), &games(g), &HashSet::new())
      .iter()
      .map(|l| l.text.to_string())
      .collect()
  }

  #[test]
  fn the_first_answer_is_the_book_then_a_go_live_a_switch_and_a_sign_off_are_rows() {
    let mut r = Rows::default();
    let ask = ["x_q", "fo_one"];
    assert!(said(&mut r, &ask, &["x_q"], &[("x_q", "Doom")]).is_empty(), "already live: no news");
    assert!(said(&mut r, &ask, &["x_q"], &[("x_q", "Doom")]).is_empty(), "nothing changed");
    assert_eq!(
      said(&mut r, &ask, &["x_q", "fo_one"], &[("x_q", "Heretic"), ("fo_one", "Chess")]),
      ["[x_q] ◆ switched — Heretic", "[fo_one] ◆ went live — Chess"]
    );
    // one short answer is not a sign-off; two are, and a later return is a new go-live
    assert!(said(&mut r, &ask, &["x_q"], &[("x_q", "Heretic")]).is_empty());
    assert_eq!(said(&mut r, &ask, &["x_q"], &[("x_q", "Heretic")]), ["[fo_one] ◆ went offline"]);
    assert_eq!(
      said(&mut r, &ask, &["x_q", "fo_one"], &[("x_q", "Heretic"), ("fo_one", "Go")]),
      ["[fo_one] ◆ went live — Go"]
    );
  }

  #[test]
  fn an_unknown_game_is_learned_never_a_switch_and_an_unchecked_name_is_left_alone() {
    let mut r = Rows::default();
    said(&mut r, &["a_1"], &["a_1"], &[]);
    assert!(said(&mut r, &["a_1"], &["a_1"], &[("a_1", "Doom")]).is_empty(), "the game came a read late");
    assert!(said(&mut r, &["a_1"], &["a_1"], &[]).is_empty(), "no game named keeps the one held");
    assert_eq!(said(&mut r, &["a_1"], &["a_1"], &[("a_1", "Quake")]), ["[a_1] ◆ switched — Quake"]);
    // the server could not ask about it: not live is not what it said, so nothing counts as a miss
    let unknown: HashSet<Key> = [(Platform::Twitch, "a_1".into())].into();
    for _ in 0..5 {
      assert!(r.answer(Platform::Twitch, &names(&["a_1"]), &[], &HashMap::new(), &unknown).is_empty());
    }
    assert!(said(&mut r, &["a_1"], &["a_1"], &[("a_1", "Quake")]).is_empty());
  }

  #[test]
  fn a_switch_another_source_already_told_is_not_told_again() {
    let mut r = Rows::default();
    let line = |g: &str| Line::switched(Platform::Twitch, "x_q", g, "Doom");
    assert!(r.tell(&line("Heretic")), "the room's frame");
    assert!(!r.tell(&line("Heretic")), "the poll, minutes later");
    assert!(r.tell(&line("Quake")) && r.tell(&line("Heretic")), "a real change, and a change back");
    assert!(r.tell(&Line::went_offline(Platform::Twitch, "x_q")));
    assert!(r.tell(&line("Heretic")), "a sign-off forgets it");
    assert!(r.tell(&Line::went_live(Platform::Twitch, "x_q", "Chess")));
    assert!(!r.tell(&line("Chess")), "a go-live names its game too");
  }

  #[test]
  fn a_go_live_or_sign_off_a_frame_said_is_not_said_again_by_the_next_answer() {
    let mut r = Rows::default();
    said(&mut r, &["x_q"], &[], &[]);
    r.tell(&Line::went_live(Platform::Twitch, "x_q", "Chess"));
    assert!(said(&mut r, &["x_q"], &["x_q"], &[("x_q", "Chess")]).is_empty(), "the frame went first");
    r.tell(&Line::went_offline(Platform::Twitch, "x_q"));
    assert!(said(&mut r, &["x_q"], &[], &[]).is_empty());
    assert!(said(&mut r, &["x_q"], &[], &[]).is_empty(), "two answers, and still nothing: the frame said it");
  }

  #[test]
  fn a_closed_tab_leaves_the_book() {
    let mut r = Rows::default();
    said(&mut r, &["a_1"], &["a_1"], &[("a_1", "Doom")]);
    r.keep(|_, _| false);
    // back open: a new baseline, so being live already is no news
    assert!(said(&mut r, &["a_1"], &["a_1"], &[("a_1", "Doom")]).is_empty());
  }

  #[test]
  fn a_kick_tab_gets_its_go_live_and_switch_from_the_kick_answer_apart_from_a_twitch_tab_of_the_same_name() {
    let mut r = Rows::default();
    let kg = |g: &str| HashMap::from([((Platform::Kick, "asmon".into()), Box::<str>::from(g))]);
    let ask = |r: &mut Rows, p, live: &[&str], g: &HashMap<Key, Box<str>>| -> Vec<String> {
      r.answer(p, &names(&["asmon"]), &names(live), g, &HashSet::new()).iter().map(|l| l.text.to_string()).collect()
    };
    assert!(ask(&mut r, Platform::Kick, &[], &kg("")).is_empty(), "the first answer is the book");
    assert!(ask(&mut r, Platform::Twitch, &["asmon"], &HashMap::new()).is_empty(), "twitch's own book starts apart");
    assert_eq!(ask(&mut r, Platform::Kick, &["asmon"], &kg("Chess")), ["[asmon] ◆ went live — Chess"]);
    assert_eq!(ask(&mut r, Platform::Kick, &["asmon"], &kg("Go")), ["[asmon] ◆ switched — Go"]);
  }
}
