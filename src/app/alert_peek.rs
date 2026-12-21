// the mention rules list's add box tries the rule on the archive's last day while you type (the site's settings ›
// alerts › preview, the same ask: POST /api/mention-rules/preview). a rest after the last key, then one ask off the
// ui thread; the server meters it (20 asks, one more every 3 s) so asks keep that pace and a refusal backs off.
// the answer is one line under the list (the count, in the site's words) and up to three dim lines under the add
// row. it never stands in the way of saving the rule: a failure is a plain line, and enter adds whatever the preview
// did. signed out it says what the site says and asks nothing
use std::time::{Duration, Instant};

use super::App;
use super::lists::Kind;
use crate::i18n::{f, t};
use crate::model::mrules::{self, Body, Peek};
use crate::net::mrules::{Fail, Op};
use crate::net::{Cmd, social};

// the pause in typing before it asks
const REST: Duration = Duration::from_millis(700);
// the server refills one ask every 3 s: no sooner than that between two
const GAP: Duration = Duration::from_secs(3);
// told to slow down: the bucket is full again well inside this
const BACKOFF: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct State {
  // the add box as last looked at (trimmed)
  typed: String,
  // when the rest is over and it asks
  due: Option<Instant>,
  // the rule asked about (or being); an answer for any other is dropped
  asked: Option<Body>,
  // what the preview put under the list, to take back only while it is still what is there
  line: String,
  // dim lines under the add row: (what was said, where)
  pub(super) rows: Vec<(String, String)>,
}

// the count in the site's words: none, N hits, or "at least" when the server only knows a floor
pub(super) fn head(p: &Peek) -> String {
  let hours = p.hours.to_string();
  if p.hits == 0 {
    return f("mod.mrules.peek_none", &[("hours", &hours)]);
  }
  let key = match (p.exact, p.hits == 1) {
    (true, true) => "mod.mrules.peek_hits_one",
    (true, false) => "mod.mrules.peek_hits_many",
    (false, true) => "mod.mrules.peek_atleast_one",
    (false, false) => "mod.mrules.peek_atleast_many",
  };
  f(key, &[("hits", &p.hits.to_string()), ("hours", &hours)])
}

impl App {
  // when the rest is over (None: nothing is waiting, or the list is closed)
  pub(super) fn peek_due(&self) -> Option<Instant> {
    self.screen.as_ref()?.ls.as_deref()?.peek.due
  }

  // after a key (or an ime commit) in a list's add box: new words take the old answer away and start a rest.
  // an empty box, or one the add would refuse, asks nothing
  pub(super) fn peek_sync(&mut self) {
    let (me, gap) = (self.me.is_some(), self.peek_at);
    let Some(l) = self.ls().filter(|l| l.kind == Kind::Alerts) else { return };
    let typed = if l.adding && l.trying.is_none() { l.add.text.trim().to_owned() } else { String::new() };
    if typed == l.peek.typed {
      return;
    }
    l.peek.typed = typed;
    (l.peek.due, l.peek.asked) = (None, None);
    l.peek.rows.clear();
    let line = std::mem::take(&mut l.peek.line);
    if !line.is_empty() && l.msg == line {
      l.msg.clear();
    }
    if !l.peek.typed.is_empty() {
      if !me {
        l.msg = t("mod.mrules.peek_login").into();
        l.peek.line = l.msg.clone();
      } else if mrules::parse_add(&l.peek.typed).is_ok() {
        let now = Instant::now();
        l.peek.due = Some((now + REST).max(gap.unwrap_or(now)));
      }
    }
    self.wake();
  }

  // the rest is over: ask once, off the ui thread, and say so
  pub(super) fn peek_tick(&mut self) {
    let now = Instant::now();
    let me = self.me.is_some();
    let Some(l) = self.ls() else { return };
    // the wait is over whatever comes of it, so the loop that wakes for it can never spin
    l.peek.due = None;
    if l.kind != Kind::Alerts || !l.adding {
      return;
    }
    let Ok(body) = mrules::parse_add(&l.peek.typed) else { return };
    if !me {
      return;
    }
    l.peek.asked = Some(body.clone());
    l.peek.line = t("mod.mrules.peek_searching").into();
    l.msg = l.peek.line.clone();
    self.peek_at = Some(now + GAP);
    self.net.send(Cmd::Social(social::Cmd::MentionRules(Op::Peek(body))));
    self.wake();
  }

  // the answer for `body`. one for words that are no longer in the box is dropped
  pub(super) fn on_peek(&mut self, body: Body, res: Result<Peek, Fail>) {
    let now = Instant::now();
    let Some(l) = self.ls().filter(|l| l.kind == Kind::Alerts && l.peek.asked.as_ref() == Some(&body)) else { return };
    l.peek.rows = match &res {
      Ok(p) => {
        p.samples.iter().map(|s| (format!("{}  {}", s.who, s.said), format!("{}/{}", s.platform, s.channel))).collect()
      }
      Err(_) => Vec::new(),
    };
    l.peek.line = match &res {
      Ok(p) => head(p),
      Err(Fail::Said(why)) => why.clone(),
      Err(Fail::Auth) => t("mod.mrules.peek_login").into(),
      Err(_) => t("mod.mrules.peek_failed").into(),
    };
    l.msg = l.peek.line.clone();
    // told to slow down: wait it out, then ask the same words once more
    let limited = matches!(res, Err(Fail::Limited));
    if limited {
      l.peek.asked = None;
      l.peek.due = Some(now + BACKOFF);
      self.peek_at = Some(now + BACKOFF);
    }
    // the login lapsed: the session is told, as every other call does
    if matches!(res, Err(Fail::Auth)) {
      self.lapsed();
    }
    self.wake();
  }
}
