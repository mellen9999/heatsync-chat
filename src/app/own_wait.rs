// a line of yours that no send of this app explains (typed on another device of yours: the extension, the site,
// your phone) is not drawn the moment its echo lands. its [H] and the other feed's copy of it are one round trip to
// heatsync behind, and drawing it first meant two rows (a [T] and a [K]) and one of them taken away a moment later.
// it waits up to WAIT_MS for that word (heatsync's `chat:origin_broadcast` for its words, or the `chat:origin` that
// names its id) and is drawn once, as what it is: one row wearing [H]. past the wait it draws as it always did
use super::App;
use crate::model::message::{Message, Platform};
use crate::util::time::now_ms;
use std::time::{Duration, Instant};

pub(super) const WAIT_MS: i64 = 450;

#[derive(Default)]
pub struct OwnWait {
  // (due, feed, room, the line), in the order the lines came
  held: Vec<(i64, Platform, Box<str>, Message)>,
  // the lines being let go now: they are not held again
  letting_go: bool,
}

impl OwnWait {
  // tests that are not about the wait draw an own line the moment it lands
  #[cfg(test)]
  pub fn off(&mut self) {
    self.letting_go = true;
  }

  // from the loop's own `now`: a time rebuilt from the clock at each ask is always a hair past it, so a wait that
  // is over never read as due and the tick never ran (the held lines waited for a word that may never come)
  pub fn due(&self, now: Instant) -> Option<Instant> {
    let at = self.held.iter().map(|h| h.0).min()?;
    Some(now + Duration::from_millis((at - now_ms()).max(0) as u64))
  }
}

impl App {
  // the loop's turn for every wait that holds a line back (this one, heatsync's copy, an emote ticket): each runs
  // when its time is up, judged against the loop's own `now`
  pub(super) fn waits_tick(&mut self, now: Instant) {
    if self.own_wait.due(now).is_some_and(|t| t <= now) {
      self.own_wait_tick();
    }
    if self.own_copy.due(now).is_some_and(|t| t <= now) {
      self.own_copy_tick();
    }
    if self.tickets.due(now).is_some_and(|t| t <= now) {
      self.ticket_tick();
    }
    if self.tabcard_due().is_some_and(|t| t <= now) {
      self.tabcard_tick(now);
    }
  }

  // true when this line should wait: yours, said live, nothing here explains it, on a room a merged tab draws two
  // feeds of (a tab with one feed has no twin to fold)
  pub(super) fn waits_for_origin(&self, p: Platform, key: &str, m: &Message) -> bool {
    if self.own_wait.letting_go || !m.kind.said() || m.id.is_empty() || !self.mentions.mine(m) {
      return false;
    }
    let reply = m.reply_to.is_some();
    !self.origins.sent(m.ts, &m.body, reply)
      && self.heat.get(p, key, &m.id).is_none()
      && self.tabs_with(p, key).into_iter().any(|i| self.tabs[i].sources.len() > 1)
  }

  pub(super) fn park_own(&mut self, p: Platform, key: &str, m: Message) {
    self.own_wait.held.push((now_ms() + WAIT_MS, p, key.into(), m));
  }

  // let go the held lines `go` names, in the order they came; each is drawn as any line is
  fn let_go(&mut self, go: impl Fn(i64, Platform, &str, &Message) -> bool) {
    let (out, keep): (Vec<_>, Vec<_>) =
      std::mem::take(&mut self.own_wait.held).into_iter().partition(|h| go(h.0, h.1, &h.2, &h.3));
    self.own_wait.held = keep;
    self.own_wait.letting_go = true;
    for (_, p, key, m) in out {
      match p {
        Platform::Twitch => self.on_chat(&key, super::Chat::Msg(m)),
        _ => self.on_relay(p, &key, vec![m], false),
      }
    }
    self.own_wait.letting_go = false;
  }

  // heatsync told us of a send by its words (`chat:origin_broadcast`): the held lines that are it go
  pub(super) fn own_wait_words(&mut self, text: &str) {
    let text = text.trim().to_owned();
    self.let_go(|_, _, _, m| {
      let body = m.body.trim();
      body == text || (m.reply_to.is_some() && crate::model::origin::unreply(body) == Some(text.as_str()))
    });
  }

  // heatsync named lines by their ids (`chat:origin`, the origins seed): the held ones among them go
  pub(super) fn own_wait_ids(&mut self, p: Platform, key: &str, ids: &[(Box<str>, Box<str>)]) {
    self.let_go(|_, hp, hk, m| hp == p && hk == key && ids.iter().any(|(id, _)| *id == m.id));
  }

  // the wait is over for the lines that waited out their time
  pub(super) fn own_wait_tick(&mut self) {
    let now = now_ms();
    self.let_go(|due, _, _, _| due <= now);
  }

  // the wait is over for every held line (the contract's rows are what is on screen once it is)
  #[cfg(test)]
  pub(super) fn own_wait_over(&mut self) {
    self.let_go(|_, _, _, _| true);
  }
}
