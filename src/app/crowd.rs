// community mutes (model::crowd), behind a switch (off by default): each twitch and kick channel a tab holds is asked
// of heatsync for the names enough people muted there, again every ten minutes, and those names' lines stay out of
// that tab. only the channel's name leaves the machine. turning the switch off drops every list at once
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::App;
use crate::model::crowd::{EVERY, MAX_ROOMS, THRESHOLD, askable};
use crate::model::message::Platform;
use crate::net::Cmd;

// how often the tab list is looked over for a channel due to be asked, or for the switch turned off
const LOOK: Duration = Duration::from_secs(30);

type Room = (Platform, Box<str>);

pub struct State {
  due: Instant,
  lists: HashMap<Room, HashSet<Box<str>>>,
  asked: HashMap<Room, Instant>,
}

impl Default for State {
  fn default() -> Self {
    State { due: Instant::now() + LOOK, lists: HashMap::new(), asked: HashMap::new() }
  }
}

impl App {
  pub(super) fn crowd_due(&self) -> Option<Instant> {
    Some(self.crowd.due)
  }

  // the channels the open tabs hold, lowercase, at most MAX_ROOMS
  fn crowd_rooms(&self) -> Vec<Room> {
    let mut v: Vec<Room> = self
      .tabs
      .iter()
      .flat_map(|t| &t.sources)
      .filter(|s| askable(s.0, &s.1))
      .map(|s| (s.0, s.1.to_ascii_lowercase().into()))
      .collect();
    v.sort_by(|a, b| (a.0.name(), &a.1).cmp(&(b.0.name(), &b.1)));
    v.dedup();
    v.truncate(MAX_ROOMS);
    v
  }

  pub(super) fn crowd_tick(&mut self, now: Instant) {
    self.crowd.due = now + LOOK;
    if !self.set.community_mutes {
      if !self.crowd.lists.is_empty() || !self.crowd.asked.is_empty() {
        self.crowd.lists.clear();
        self.crowd.asked.clear();
        self.crowd_apply();
      }
      return;
    }
    let open = self.crowd_rooms();
    self.crowd.asked.retain(|r, _| open.contains(r));
    for r in &open {
      if self.crowd.asked.get(r).is_none_or(|t| now >= *t + EVERY) {
        self.crowd.asked.insert(r.clone(), now);
        self.net.send(Cmd::Crowd(r.0, r.1.clone(), THRESHOLD));
      }
    }
    let before = self.crowd.lists.len();
    self.crowd.lists.retain(|r, _| open.contains(r));
    if before != self.crowd.lists.len() {
      self.crowd_apply();
    }
  }

  // a channel's answer: a failed ask keeps the list it had, and one that came after the switch went off is dropped
  pub(super) fn on_crowd(&mut self, platform: Platform, room: Box<str>, names: Option<HashSet<Box<str>>>) {
    if !self.set.community_mutes {
      return;
    }
    if let Some(list) = names {
      self.crowd.lists.insert((platform, room), list);
      self.crowd_apply();
    }
  }

  // each tab's list is the union of its channels'
  fn crowd_apply(&mut self) {
    for i in 0..self.tabs.len() {
      let mut want: HashSet<Box<str>> = HashSet::new();
      for s in &self.tabs[i].sources {
        let key = (s.0, Box::<str>::from(s.1.to_ascii_lowercase()));
        if let Some(l) = self.crowd.lists.get(&key) {
          want.extend(l.iter().cloned());
        }
      }
      if self.tabs[i].chat().set_crowd(want) {
        self.touched(i);
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::{Kind, Message};
  use crate::net::Net;

  fn said(who: &str, text: &str) -> Message {
    let mut m = Message::system(1, Platform::Twitch, text);
    (m.kind, m.login, m.nick) = (Kind::Chat, who.into(), who.into());
    m
  }

  fn shown(app: &App, tab: &str) -> Vec<String> {
    let i = app.tabs.iter().position(|t| &*t.name == tab).unwrap();
    app.tabs[i].view.shown_msgs().filter(|m| m.kind.said()).map(|m| m.body.to_string()).collect()
  }

  // off by default: nothing is asked; on: each channel once, again after ten minutes, and the crowd's names go quiet
  // in that tab only; off: every list drops and the lines come back
  #[test]
  fn the_crowds_names_stay_out_of_their_channels_tab_and_the_switch_takes_it_back() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
    // the crowd asks sent so far, as (platform, room, threshold), by room
    let mut asks = || {
      let mut got: Vec<(Platform, String, u32)> = vec![];
      while let Ok(c) = rx.try_recv() {
        if let Cmd::Crowd(p, r, n) = c {
          got.push((p, r.to_string(), n));
        }
      }
      got.sort_by(|a, b| a.1.cmp(&b.1));
      got
    };
    let t0 = Instant::now();
    asks();
    assert!(!app.set.community_mutes, "off by default");
    app.crowd_tick(t0);
    assert!(asks().is_empty(), "off: nothing is asked");
    app.set.community_mutes = true;
    app.crowd_tick(t0);
    assert_eq!(asks(), [(Platform::Twitch, "fo_one".into(), 25), (Platform::Twitch, "x_q".into(), 25)]);
    app.crowd_tick(t0 + Duration::from_secs(60));
    assert!(asks().is_empty(), "once in ten minutes");
    app.crowd_tick(t0 + EVERY + Duration::from_secs(1));
    assert_eq!(asks().len(), 2, "then again");
    app.on_chat("fo_one", crate::net::irc::Chat::Msg(said("troll", "spam")));
    app.on_chat("fo_one", crate::net::irc::Chat::Msg(said("amy", "hi")));
    app.on_chat("x_q", crate::net::irc::Chat::Msg(said("troll", "spam too")));
    app.on_crowd(Platform::Twitch, "fo_one".into(), Some(["troll".into()].into()));
    assert_eq!(shown(&app, "fo_one"), ["hi"], "the crowd's name is quiet where the crowd muted it");
    assert_eq!(shown(&app, "x_q"), ["spam too"], "and nowhere else");
    // a failed ask keeps the list; a line of yours is never hidden
    app.on_crowd(Platform::Twitch, "fo_one".into(), None);
    assert_eq!(shown(&app, "fo_one"), ["hi"]);
    let mut own = said("troll", "mine");
    own.flags |= crate::model::message::flag::OWN;
    app.on_chat("fo_one", crate::net::irc::Chat::Msg(own));
    assert_eq!(shown(&app, "fo_one"), ["hi", "mine"]);
    // off: every list drops at the next look, and the lines are back
    app.set.community_mutes = false;
    app.crowd_tick(t0 + EVERY * 2);
    assert_eq!(shown(&app, "fo_one"), ["spam", "hi", "mine"]);
    // an answer that lands after the switch went off is nobody's
    app.on_crowd(Platform::Twitch, "fo_one".into(), Some(["amy".into()].into()));
    assert_eq!(shown(&app, "fo_one").len(), 3);
  }
}
