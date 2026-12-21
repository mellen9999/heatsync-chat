// you are typing a dm: the other side sees "name …" (the site's own route, POST /api/dm/threads/:id/typing, once
// per 3s like the ext's). the draft decides who: a line of plain words (or `/r words`) goes to the last person you
// were in a dm with, `/dm name words` to that person when you know them. a twitch whisper has no such signal, a
// slash command or an empty box is not a dm, and a thread not listed yet asks for the list and tells nothing (the
// next key does). account-only: signed out there is no thread
use std::time::{Duration, Instant};

use super::App;
use crate::model::slash;
use crate::model::tabs::Kind;
use crate::model::whisper::{self, Cmd as Whisper, Via};
use crate::net::{Cmd, social};

// the least time between two tellings of one thread
const GAP: Duration = Duration::from_secs(3);

impl App {
  // who the draft in the box is a dm to: their heatsync id
  fn dm_draft_peer(&self) -> Option<Box<str>> {
    let text = self.line.text.trim();
    let tl = &self.whisper.timeline;
    let who = match whisper::command(text) {
      Some(Whisper::To(Via::Heatsync, login, Some(_))) => tl.known(Via::Heatsync, &login),
      Some(Whisper::Reply(_)) => tl.last.clone(),
      Some(_) => None,
      None if text.is_empty() || slash::word(text).is_some() || slash::escaped(text) => None,
      None => tl.last.clone(),
    }?;
    (who.via == Via::Heatsync && !who.id.is_empty()).then_some(who.id)
  }

  // after a key: tell the thread you are typing, if the draft is a dm and it was not said just now
  pub(super) fn dm_typing_out(&mut self, now: Instant) {
    if self.kind() != Kind::Whispers || self.me.is_none() {
      return;
    }
    let (Some(me), Some(peer)) = (self.hs_uid.clone(), self.dm_draft_peer()) else { return };
    let Some(thread) = self.whisper.threads.thread_with(&peer, &me) else {
      return self.dm_threads_ask(now);
    };
    if self.whisper.told.as_ref().is_some_and(|(t, at)| *t == thread && now.duration_since(*at) < GAP) {
      return;
    }
    self.whisper.told = Some((thread.clone(), now));
    self.net.send(Cmd::Social(social::Cmd::DmTyping { thread }));
  }
}
