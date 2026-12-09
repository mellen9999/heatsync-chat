// the emote ticket a line carries (net::dupe::ticket): a sender signed out of heatsync filed their picks and the line
// came back with the number. the number is asked of heatsync once (net::tickets), and the answer's pictures join the
// line's picks, the emote law's pick tier: they beat a room's emote of the same name, for the words the line holds.
// the row is drawn once: a live line waits up to WAIT_MS for the answer (as own_wait.rs does for heatsync's word on
// your own lines), and an answer that comes later puts the pictures on the row already drawn. no answer (offline, no
// such ticket) is a plain line, as it was before tickets
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::{App, Tab};
use crate::cosmetics::id::PaintId;
use crate::heatsync::vouches;
use crate::model::message::{HsEmote, Message, Platform};
use crate::net::Cmd;
use crate::net::tickets::Answer;
use crate::util::time::now_ms;

pub(super) const WAIT_MS: i64 = 400;
// tickets remembered, and lines waiting on an answer at once (past it a line draws plain at once)
const CACHE: usize = 512;
const HELD: usize = 64;
// after a failed ask nothing waits or asks for a while: an offline app draws every line at once
const DOWN: Duration = Duration::from_secs(30);

enum State {
  Asked,
  Got(Box<[HsEmote]>),
  // a 200 with no pictures (a hello ticket): nothing to draw, but the sender uses heatsync
  Hello,
  Missing,
}

#[derive(Default)]
pub struct Tickets {
  state: HashMap<u32, State>,
  // the order they were first seen, oldest first, for the bound
  order: VecDeque<u32>,
  // (due, feed, room, the line), in the order they came
  held: Vec<(i64, Platform, Box<str>, Message)>,
  // the lines being let go now: they are not held again
  letting_go: bool,
  down: Option<Instant>,
}

impl Tickets {
  pub fn due(&self) -> Option<Instant> {
    let at = self.held.iter().map(|h| h.0).min()?;
    Some(Instant::now() + Duration::from_millis((at - now_ms()).max(0) as u64))
  }

  fn remember(&mut self, n: u32, s: State) {
    if self.state.insert(n, s).is_none() {
      self.order.push_back(n);
      while self.order.len() > CACHE {
        if let Some(old) = self.order.pop_front() {
          self.state.remove(&old);
        }
      }
    }
  }

  // the pictures of ticket `n` for the words `body` holds
  fn picks_for(&self, n: u32, body: &str) -> Vec<HsEmote> {
    match self.state.get(&n) {
      Some(State::Got(p)) => p.iter().filter(|p| vouches::names(body, &p.0)).cloned().collect(),
      _ => Vec::new(),
    }
  }
}

fn ticket_of(m: &Message) -> Option<u32> {
  m.x.as_ref().and_then(|x| x.ticket)
}

impl App {
  // true when this line should wait for its ticket's answer (and the ask is on its way): a live line of someone's,
  // with a ticket nobody has answered yet and no pick of its own
  pub(super) fn ticket_wait(&mut self, m: &Message) -> bool {
    let Some(n) = ticket_of(m) else { return false };
    let t = &mut self.tickets;
    if t.letting_go || !m.kind.said() || t.held.len() >= HELD || t.down.is_some_and(|d| d.elapsed() < DOWN) {
      return false;
    }
    match t.state.get(&n) {
      Some(State::Got(_) | State::Hello | State::Missing) => false,
      Some(State::Asked) => true,
      None => {
        t.remember(n, State::Asked);
        self.net.send(Cmd::Ticket(n));
        true
      }
    }
  }

  pub(super) fn park_ticket(&mut self, p: Platform, key: &str, m: Message) {
    self.tickets.held.push((now_ms() + WAIT_MS, p, key.into(), m));
  }

  // a line about to be drawn: its ticket's pictures, when they are known
  pub(super) fn ticket_picks(&mut self, m: &mut Message) {
    let Some(n) = ticket_of(m) else { return };
    // a 200 answer, with pictures or without, means the sender uses heatsync: they wear the flame
    if matches!(self.tickets.state.get(&n), Some(State::Got(_) | State::Hello))
      && m.platform == Platform::Twitch
      && let Ok(id) = m.user_id.parse::<u64>()
      && self.res.senders.vouch(id)
    {
      self.touch_sender(id);
    }
    // the same for a kick or youtube line, by that platform's own account id
    if matches!(self.tickets.state.get(&n), Some(State::Got(_) | State::Hello))
      && m.platform != Platform::Twitch
      && let Some(id) = PaintId::of(m.platform.name(), &m.user_id)
      && self.res.presence.vouch(&id)
    {
      self.touch_present(&id);
    }
    let picks = self.tickets.picks_for(n, &m.body);
    if !picks.is_empty() {
      vouches::merge(&mut m.extra().picks, picks);
    }
  }

  // a line of history: drawn at once with what is known, and the ticket asked for if it is new (the answer repaints)
  pub(super) fn ticket_cold(&mut self, m: &mut Message) {
    let Some(n) = ticket_of(m) else { return };
    if !self.tickets.state.contains_key(&n) && self.tickets.down.is_none_or(|d| d.elapsed() >= DOWN) {
      self.tickets.remember(n, State::Asked);
      self.net.send(Cmd::Ticket(n));
    }
    self.ticket_picks(m);
  }

  // let go the held lines `go` names, in the order they came; each is drawn as any line is
  fn ticket_let_go(&mut self, go: impl Fn(i64, &Message) -> bool) {
    let (out, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.tickets.held).into_iter().partition(|h| go(h.0, &h.3));
    self.tickets.held = keep;
    self.tickets.letting_go = true;
    for (_, p, key, m) in out {
      match p {
        Platform::Twitch => self.on_chat(&key, super::Chat::Msg(m)),
        _ => self.on_relay(p, &key, vec![m], false),
      }
    }
    self.tickets.letting_go = false;
  }

  // the wait is over for the lines that waited out their time: they draw plain, and a late answer will repaint them
  pub(super) fn ticket_tick(&mut self) {
    let now = now_ms();
    self.ticket_let_go(|due, _| due <= now);
  }

  // heatsync answered for ticket `n`
  pub(super) fn on_ticket(&mut self, n: u32, answer: Answer) {
    let picks = match answer {
      Answer::Found(p) => {
        self.tickets.remember(n, State::Got(p.clone()));
        Some(p)
      }
      Answer::Empty => {
        self.tickets.remember(n, State::Hello);
        None
      }
      Answer::Missing => {
        self.tickets.remember(n, State::Missing);
        None
      }
      Answer::Failed => {
        // not remembered as missing: the next ticketed line asks again, once the quiet is over
        self.tickets.state.remove(&n);
        self.tickets.down = Some(Instant::now());
        None
      }
    };
    // the sender of a line already drawn is a heatsync user now: their flame is laid out
    if matches!(self.tickets.state.get(&n), Some(State::Got(_) | State::Hello)) {
      let ids: Vec<u64> = self.tabs.iter_mut().flat_map(Tab::views).flat_map(|v| v.ticket_senders(n)).collect();
      for id in ids {
        if self.res.senders.vouch(id) {
          self.touch_sender(id);
        }
      }
    }
    // the lines that waited draw now (with the pictures, or plain)
    self.ticket_let_go(|_, m| ticket_of(m) == Some(n));
    // the rows already drawn without them are laid out again
    if let Some(p) = picks {
      let mut any = false;
      for v in self.tabs.iter_mut().flat_map(Tab::views) {
        any |= v.late_ticket(n, &p);
      }
      if any {
        self.wake();
      }
    }
  }
}

#[cfg(test)]
#[path = "tests_ticket.rs"]
mod tests;
