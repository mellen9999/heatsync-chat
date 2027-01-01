// the whispers tab (ext whispers.js): twitch whispers and heatsync dms to and from you in one timeline.
// reading: heatsync's server holds the twitch subscription and pushes `whisper:new` (and `dm:new`) to the
// signed-in socket; history comes from /api/whispers and /api/dm when the tab first opens. sending:
// /w user msg, /dm user msg, /r msg, or just type in the tab to answer the last person. a failed send stays in the list: Enter retries
// it (or re-links twitch with the whispers permission when that is what is missing)
use super::App;
use super::card::Load;
use crate::i18n::{f, t};
use crate::model::ident;
use crate::model::message::{Extra, Kind as MsgKind, Message, Platform, Seg};
use crate::model::tabs::Kind;
use crate::model::whisper::{self, Cmd as Slash, Status, Timeline, Via, Whisper, Who};
use crate::net::{Cmd, social};
use crate::ui::theme;
use crate::util::time::now_ms;

// the whispers timeline, whether this login's history was asked for, and a counter bumped on every login
// change so a history read from an earlier one is dropped
#[derive(Default)]
pub(super) struct Whispers {
  pub(super) timeline: Timeline,
  pub(super) loaded: bool,
  pub(super) epoch: u32,
  // twitch's own socket carries this device's whispers, or cannot yet (devwhispers.rs)
  pub(super) device: crate::net::devwhispers::Dev,
  // the picks of the line being sent, taken from the box before it is cleared; the send takes them
  pub(super) picks: crate::model::catalog::Registry,
  // the picks of each dm or whisper still waiting on its answer (by row key): they join your emotes when it went
  // through, as a chat send's do. a failed one keeps them for its retry; bounded
  pub(super) saves: std::collections::HashMap<u64, crate::model::catalog::Registry>,
  // the dm (by its row's key) waiting on "yes, delete for both"
  pub(super) pending_delete: Option<u64>,
  // where each conversation's older messages start, and whether an ask for them is out
  pub(super) pagers: Vec<whisper::Pager>,
  pub(super) older_asked: bool,
  // who is typing a dm to you now, for the rows at the foot of the tab
  pub(super) typing: Vec<super::dmtyping::Typing>,
  // which of your dm threads are one-to-one and which are groups, and the lines waiting to be told which
  pub(super) threads: super::dmthread::Threads,
  // the thread last told you are typing, and when (typingout.rs)
  pub(super) told: Option<(Box<str>, std::time::Instant)>,
  // a counter for the id of each line
  line_seq: u64,
  // every whisper line still in some tab's scrollback, so streamer mode can redo it in all of them
  lines: Vec<Line>,
}

// what a whisper or dm line says, kept apart from the line so a flip of streamer mode can rewrite it anywhere:
// a real chat row in the chat you are looking at, no popup: `name ► you: words` / `you ► name: words`
// (a whisper or a dm alike), the arrow and the words cyan (the arrow white on one you sent), the name as its person
// wears it (colour, paint), a link white and underlined. its row menu replies in private (`/w name ` or `/dm name `)
struct Line {
  id: Box<str>,
  ts: i64,
  name: Box<str>,
  // who it is with: their login, their twitch id (the paint rides on it) and their name's colour
  login: Box<str>,
  uid: Box<str>,
  color: u32,
  text: Box<str>,
  via: Via,
  // your own send, told back in the tab you sent it from
  out: bool,
}

impl Line {
  fn message(&self, hide: bool) -> Message {
    // the arrow carries the direction, a whisper or a dm alike: `name ► you` coming in, `you ► name` going out.
    // ► (U+25BA) is one solid cell in every monospace font, where → is too thin to read at a glance
    let arrow = theme::WHISPER_ARROW;
    let you = t("chat2.whisper.you");
    let seg = |text: String, ink: u32| Seg { text: text.into(), ink, bold: true };
    // the arrow on one you sent is white, as the whispers tab draws it; one you got keeps the row's cyan
    let (head, tail): (Box<[Seg]>, Box<[Seg]>) = if self.out {
      (Box::new([seg(format!("{you} "), theme::cyan()), seg(format!("{arrow} "), theme::fg())]), Box::default())
    } else {
      (Box::default(), Box::new([seg(format!(" {arrow} {you}"), theme::cyan())]))
    };
    let mut m = Message::system(self.ts, Platform::Twitch, "");
    m.kind = MsgKind::Chat;
    m.id = self.id.clone();
    m.flags = 0;
    m.login = self.login.clone();
    if !self.out {
      m.user_id = self.uid.clone();
    }
    m.nick = self.name.clone();
    m.color = self.color;
    // streamer mode: who, never what
    m.body = if hide { crate::model::streamer::hidden().into() } else { self.text.clone() };
    m.x = Some(Box::new(Extra {
      head,
      tail,
      words: theme::cyan(),
      branded: true,
      // a whisper has no room, whatever tab it lands in: its words read the whispers tab's emote room (no set, the
      // globals), never the channel tab it is told back in, where "hey" drew as that channel's emote. the emote room
      // only (`leg`): `chan` would tag the row `#whispers`
      leg: Kind::Whispers.name().into(),
      ..Extra::default()
    }));
    m
  }
}

// a whisper line is never remembered past this many
const LINES_MAX: usize = 64;

fn need_login() -> &'static str {
  t("app.whispers.need_login")
}
// heatsync caps a dm at 500 characters
const DM_MAX: usize = 500;
fn unknown() -> &'static str {
  t("app.whispers.unknown")
}

impl App {
  // what the empty tab says: it depends on who you are
  pub(super) fn whisper_empty(&mut self) {
    let text = match &self.me {
      None => self.device_empty(),
      Some(m) if m.twitch_id.is_none() => t("app.whispers.empty_no_twitch"),
      Some(_) => t("app.whispers.empty"),
    };
    if let Some(i) = self.tab_of(Kind::Whispers) {
      self.tabs[i].chat().set_empty(text);
    }
  }

  // the history, once per login, the first time the tab is looked at
  pub(super) fn whispers_load(&mut self) {
    let Some(me) = &self.me else { return };
    let id = me.twitch_id;
    if !self.whisper.loaded {
      self.whisper.loaded = true;
      self.net.send(Cmd::Social(social::Cmd::WhisperHistory { me: id, epoch: self.whisper.epoch }));
    }
  }

  // the reader is at the top of the whispers tab: ask for the next older page of each conversation that has
  // one (called after anything that scrolls, and after a read lands). one ask at a time; a full list stops
  // it (the oldest rows would be the ones dropped)
  pub(super) fn whispers_edge(&mut self) {
    let w = &self.whisper;
    if w.older_asked || self.kind() != Kind::Whispers || w.timeline.is_full() {
      return;
    }
    if !w.pagers.iter().any(|p| p.cursor.is_some()) {
      return;
    }
    let (h, res) = (self.chat_area().h, &mut self.res);
    let Some(tab) = self.tabs.get_mut(self.active) else { return };
    if !tab.chat().at_oldest(res, h) {
      return;
    }
    self.whisper.older_asked = true;
    let me = self.me.as_ref().and_then(|m| m.twitch_id);
    let ask = social::Cmd::WhisperOlder { me, epoch: self.whisper.epoch, pagers: self.whisper.pagers.clone() };
    self.net.send(Cmd::Social(ask));
  }

  // a different login (or none): the old person's whispers must not stay on screen
  pub(super) fn whispers_reset(&mut self) {
    self.whisper.timeline = Default::default();
    self.whisper.pending_delete = None;
    self.whisper.typing.clear();
    self.whisper.threads = Default::default();
    (self.whisper.pagers, self.whisper.older_asked) = (Vec::new(), false);
    self.whisper.loaded = false;
    self.whisper.epoch = self.whisper.epoch.wrapping_add(1);
    if let Some(i) = self.tab_of(Kind::Whispers) {
      self.tabs[i].chat().clear();
      self.tabs[i].unread = false;
    }
    self.whisper_empty();
    self.bar_dirty = true;
    self.wake();
  }

  pub(super) fn put_row(&mut self, w: &Whisper) {
    let Some(i) = self.tab_of(Kind::Whispers) else { return };
    let m = whisper::message(w, self.hides_whispers(), self.own_id().unwrap_or(0));
    let v = self.tabs[i].chat();
    if !v.replace(&m.id.clone(), m.clone()) {
      v.push(m);
    }
  }

  pub(super) fn on_whispers(&mut self, items: Vec<Whisper>, live: bool) {
    let Some(i) = self.tab_of(Kind::Whispers) else { return };
    let mut fresh = false;
    let mut heard = Vec::new();
    for w in items {
      if let Some(added) = self.whisper.timeline.add(w) {
        fresh = true;
        if live && !added.out {
          heard.push(added.clone());
        }
      }
    }
    if !fresh {
      return;
    }
    // the words they were typing have come (or someone else's did): the rows end, ahead of the new line
    let typed = !self.whisper.typing.is_empty();
    self.whisper.typing.clear();
    if live && !typed {
      let hide = self.hides_whispers();
      let me = self.own_id().unwrap_or(0);
      let rows: Vec<_> = self.whisper.timeline.iter().rev().take(1).map(|w| whisper::message(w, hide, me)).collect();
      for m in rows {
        self.tabs[i].chat().push(m);
      }
    } else {
      // history lands in time order among whatever is already here
      let hide = self.hides_whispers();
      let me = self.own_id().unwrap_or(0);
      let rows: Vec<_> = self.whisper.timeline.iter().map(|w| whisper::message(w, hide, me)).collect();
      // the scroll stays: an older page lands above the line being read
      self.tabs[i].chat().reload(rows);
    }
    if i == self.active {
      self.input_dirty = true;
    }
    if live {
      self.unseen_note(crate::model::unseen::Surface::Whispers);
    }
    if !live {
      self.whispers_edge();
    }
    // a dm landed while you are looking at the tab: that conversation is read
    if live && self.kind() == Kind::Whispers && self.focused {
      for w in heard.iter().filter(|w| w.who.via == Via::Heatsync) {
        self.dm_looked_at(&w.who.id);
      }
    }
    // someone whispered while you are looking at something else (ext handleIncomingWhisper)
    if self.kind() != Kind::Whispers {
      for w in &heard {
        self.whisper_heard(w);
      }
    }
    self.wake();
  }

  // your own send, said on the site or another device: drawn once where that person's conversation is already
  // shown (the frame names them by id alone, and a made-up name is worse than none: a stranger is left to the
  // history read). no line and no badge: you said it
  pub(super) fn on_echo(&mut self, mut w: Whisper) {
    if self.me.is_none() {
      return;
    }
    let Some(who) = self.whisper.timeline.person(w.who.via, &w.who.id) else { return };
    w.who = who;
    self.on_whispers(vec![w], false);
  }

  // a whisper or dm that landed off the whispers tab is a line in the chat you are looking at. a blocked person, or
  // one on no pings, gets none
  fn whisper_heard(&mut self, w: &Whisper) {
    if !crate::model::filter::with(|f| f.may_ping(crate::model::message::Platform::Twitch, &w.who.login)) {
      return;
    }
    self.whisper_line(w, false);
  }

  // your own whisper or dm, told back in the tab you sent it from, the way a received one lands: `you ► name: text`.
  // the whispers tab shows the real row, so it gets no echo
  fn whisper_echo(&mut self, w: &Whisper) {
    self.whisper_line(w, true);
  }

  fn whisper_line(&mut self, w: &Whisper, out: bool) {
    let hide = self.streamer_hot();
    self.whisper.line_seq += 1;
    let id: Box<str> = format!("whisper-line-{}", self.whisper.line_seq).into();
    let line = Line {
      id,
      ts: now_ms(),
      name: w.who.name.clone(),
      login: w.who.login.clone(),
      uid: w.who.id.clone(),
      color: crate::model::color::whisper_name(w.who.color, &w.who.login, &w.who.name),
      text: w.text.as_ref().into(),
      via: w.who.via,
      out,
    };
    let Some(tab) = self.tabs.get_mut(self.active) else { return };
    tab.chat().push(line.message(hide));
    let ws = &mut self.whisper;
    if ws.lines.len() >= LINES_MAX {
      ws.lines.remove(0);
    }
    ws.lines.push(line);
    self.wake();
  }

  // the person a whisper line is with (the row's id is the line's), None for any other row
  pub(super) fn whisper_line_of(&self, id: &str) -> Option<(Via, Box<str>)> {
    self.whisper.lines.iter().find(|l| &*l.id == id).map(|l| (l.via, l.login.clone()))
  }

  // reply on a whisper or dm line (the picked one, or the line `seq`): the box opens on `/w name ` or `/dm name `
  pub(super) fn whisper_line_reply(&mut self, seq: Option<i64>) -> bool {
    let Some(t) = self.tabs.get(self.active) else { return false };
    let Some(m) = (match seq {
      Some(s) => t.view.message(s),
      None => t.view.selected(),
    }) else {
      return false;
    };
    let Some((via, login)) = self.whisper_line_of(&m.id) else { return false };
    self.type_into_line(&format!("{} {login} ", if via == Via::Heatsync { "/dm" } else { "/w" }));
    true
  }

  // streamer mode flipped: every whisper line in every tab says (or stops hiding) its words
  pub(super) fn lines_rebuild(&mut self) {
    let hide = self.streamer_hot();
    let lines = std::mem::take(&mut self.whisper.lines);
    for tab in &mut self.tabs {
      for v in tab.views() {
        for l in &lines {
          v.replace(&l.id, l.message(hide));
        }
      }
    }
    self.whisper.lines = lines;
    self.wake();
  }

  // a dm or whisper went through: the picks in it join your emotes by the same step a chat send uses, read with no room.
  // never a platform's picture you cannot use, never what you block, never a word you only typed; the add is sent and
  // not waited on, so a refusal never touches the line
  fn save_whisper_picks(&mut self, text: &str, picks: &crate::model::catalog::Registry) {
    if self.me.is_none() {
      return;
    }
    let d = crate::emotes::draft::Draft { leg: None, legs: Vec::new(), chan: "", variants: None, ..self.draft() };
    let saves = self.to_save(picks, d.told(&self.res.blocked, text, picks));
    let adds = self.pick_adds(&d, "", saves);
    for cmd in adds {
      self.net.send(Cmd::Emote(cmd));
    }
  }

  pub(super) fn on_whisper_sent(&mut self, key: u64, res: Result<Who, whisper::Fail>) {
    let (status, who) = match res {
      Ok(w) => (Status::Sent, Some(w)),
      Err(f) => (Status::Failed(f), None),
    };
    let failed = match &status {
      Status::Failed(f) => Some(whisper::fail_text(f)),
      _ => None,
    };
    let Some(w) = self.whisper.timeline.settle(key, status, who).cloned() else { return };
    // the sign-in held was made before whispers were asked for: ctrl-l carries the one ask, once
    if self.me.is_none() && w.status == Status::Failed(whisper::Fail::Scope) {
      self.older(Platform::Twitch);
    }
    self.put_row(&w);
    // you wrote to them from their conversation: you have read what is there
    if w.status == Status::Sent && w.who.via == Via::Heatsync && self.kind() == Kind::Whispers {
      self.dm_looked_at(&w.who.id);
    }
    if w.status == Status::Sent
      && let Some(picks) = self.whisper.saves.remove(&key)
    {
      self.save_whisper_picks(&w.text, &picks);
    }
    match failed {
      // the ext surfaces the tab on a failure, where the row carries the retry
      Some(why) => {
        if let Some(i) = self.tab_of(Kind::Whispers) {
          self.select(i);
        }
        let key = if w.who.via == Via::Heatsync { "app.whispers.dm_failed" } else { "app.whispers.whisper_failed" };
        self.say(f(key, &[("why", &why.to_string())]));
      }
      None if self.kind() != Kind::Whispers => self.whisper_echo(&w),
      None => self.wake(),
    }
    self.input_dirty = true;
  }

  // /w and /r from any tab
  pub(super) fn whisper_slash(&mut self, c: Slash) {
    match c {
      Slash::Usage => self.say(t("app.whispers.usage")),
      // a dm's name follows its tab's platform, as /follow's does
      Slash::To(Via::Heatsync, login, _) if !ident::person(self.dm_platform(), &login) => {
        self.say(t("app.whispers.usage"))
      }
      Slash::To(via, login, text) => {
        let who = self.whisper.timeline.known(via, &login).unwrap_or(Who {
          via,
          id: "".into(),
          name: login.clone(),
          login,
          color: crate::ui::theme::fg(),
        });
        match text {
          // ext: opens the conversation and points /r at it
          None => {
            let name = who.name.clone();
            self.whisper.timeline.last = Some(who);
            if let Some(i) = self.tab_of(Kind::Whispers) {
              self.select(i);
            }
            self.say(f(
              if via == Via::Heatsync { "app.whispers.type_dm" } else { "app.whispers.type_whisper" },
              &[("name", &name)],
            ));
          }
          Some(text) => self.start_whisper(who, text),
        }
      }
      Slash::Reply(text) => self.reply_whisper(text),
    }
  }

  // answer the last person (typed in the tab, or /r)
  pub(super) fn reply_whisper(&mut self, text: String) {
    match self.whisper.timeline.last.clone() {
      Some(who) => self.start_whisper(who, text),
      None => self.say(unknown()),
    }
  }

  fn start_whisper(&mut self, who: Who, text: String) {
    if who.via == Via::Heatsync {
      if self.me.is_none() {
        return self.say(need_login());
      }
      if text.chars().count() > DM_MAX {
        return self.say(f("app.whispers.dm_too_long", &[("max", &DM_MAX.to_string())]));
      }
    } else {
      match &self.me {
        // no heatsync login: this machine's twitch sign-in carries the whisper (net/whispersend.rs)
        None if self.can_whisper() => {}
        None => return self.say(need_login()),
        // a kick-only or youtube-only login: the twitch sign-in (with the whispers permission) is one step away
        Some(m) if m.twitch_id.is_none() => {
          self.net.send(Cmd::Relink("whispers"));
          return self.say(t("app.whispers.need_twitch"));
        }
        // twitch told us which permission packs this login holds, and whispers is not one: ask now
        // instead of failing the send first
        Some(m) if !m.packs.is_empty() && !m.has_pack("whispers") => {
          self.net.send(Cmd::Relink("whispers"));
          return self.say(super::feed::needs_twitch("whispers"));
        }
        Some(_) => {}
      }
    }
    // a heatsync dm carries the emotes its words are (the box's picks, what is yours, the globals); a twitch whisper
    // carries none: twitch sends it as text, and the picks of the box go with it
    let picks = std::mem::take(&mut self.whisper.picks);
    let refs: Box<[_]> = if who.via == Via::Heatsync {
      self.draft().refs(&self.res.blocked, &text, &picks).into()
    } else {
      Box::default()
    };
    // a word of yours goes as its picture's own name: the refs above are filed under it
    let text = if who.via == Via::Heatsync { self.ship_text(text, &picks).0 } else { text };
    let w = self.whisper.timeline.push_out(who, &text, refs).clone();
    self.favorites_used();
    if !picks.is_empty() {
      if self.whisper.saves.len() >= 64 {
        self.whisper.saves.clear();
      }
      self.whisper.saves.insert(w.key, picks);
    }
    self.put_row(&w);
    self.send_whisper(&w);
    if let Some(i) = self.tab_of(Kind::Whispers)
      && i == self.active
    {
      self.tabs[i].chat().scroll_to_bottom();
    }
    self.input_dirty = true;
    self.wake();
  }

  // may a twitch whisper be sent from here: a heatsync login that carries twitch, or (none held) this machine's own
  // twitch sign-in. a dm is the account's alone
  pub(super) fn can_whisper(&self) -> bool {
    match &self.me {
      Some(m) => m.twitch_id.is_some(),
      None => self.sendas.on(Platform::Twitch).is_some(),
    }
  }

  // the platform a dm's name is looked up on: this tab's, twitch when it has none (as /follow does)
  fn dm_platform(&self) -> Platform {
    self.tabs.get(self.active).and_then(|t| t.sources.first()).map_or(Platform::Twitch, |s| s.0)
  }

  fn send_whisper(&mut self, w: &Whisper) {
    let mut id = (!w.who.id.is_empty()).then(|| w.who.id.clone());
    if w.who.via == Via::Heatsync {
      let platform = self.dm_platform();
      if id.is_none()
        && let Some(Load::Done(i)) = self.cards.get(platform, &w.who.login)
      {
        id = i.profile_id.clone();
      }
      return self.net.send(Cmd::Social(social::Cmd::DmSend {
        key: w.key,
        platform,
        login: w.who.login.clone(),
        id,
        text: w.text.to_string(),
        send: w.send_id(),
        refs: w.refs.clone(),
      }));
    }
    self.net.send(Cmd::Social(social::Cmd::WhisperSend {
      key: w.key,
      login: w.who.login.clone(),
      id,
      text: w.text.to_string(),
    }));
  }

  pub(super) fn selected_whisper(&self) -> Option<Whisper> {
    let t = self.tabs.get(self.active).filter(|t| t.kind == Kind::Whispers)?;
    self.whisper.timeline.get(whisper::key_of(&t.view.selected()?.id)?).cloned()
  }

  // Enter / click on a row: a failed send is retried (or re-linked); anything else answers that person
  pub(super) fn whisper_activate(&mut self) {
    let Some(w) = self.selected_whisper() else { return };
    match &w.status {
      Status::Failed(whisper::Fail::Relink) => {
        self.say(t("app.whispers.relink"));
        self.net.send(Cmd::Relink("whispers"));
      }
      Status::Failed(_) => {
        if let Some(w) = self.whisper.timeline.retry(w.key).cloned() {
          self.put_row(&w);
          self.send_whisper(&w);
        }
      }
      _ => self.whisper_reply_selected(),
    }
    self.wake();
  }

  // `r`: point replies at the person on the selected row and start typing
  pub(super) fn whisper_reply_selected(&mut self) {
    let Some(w) = self.selected_whisper() else { return };
    self.whisper.timeline.last = Some(w.who);
    self.enter_insert();
    self.input_dirty = true;
    self.wake();
  }

  // the input bar's label while the whispers tab is up: who a plain line goes to
  pub(super) fn whisper_label(&self) -> Option<String> {
    self.whisper.timeline.last.as_ref().map(|w| {
      f(
        if w.via == Via::Heatsync { "app.whispers.label_dm" } else { "app.whispers.label_whisper" },
        &[("name", &w.name)],
      )
    })
  }
}

// failed rows wear the red fill; kept here so the test sees the same thing the tab draws
#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::flag;
  use crate::model::whisper::Fail;

  // a whisper in a channel tab must not draw a plain "hey" as that channel's emote
  #[test]
  fn a_whisper_line_reads_no_channel_room_heard_or_sent() {
    for out in [false, true] {
      let line = Line {
        id: "w".into(),
        ts: 0,
        name: "Bob".into(),
        login: "bob".into(),
        uid: "1".into(),
        color: 0,
        text: "hey".into(),
        via: Via::Twitch,
        out,
      };
      let m = line.message(false);
      let x = m.x.as_deref().unwrap();
      assert_eq!((&*x.leg, &*x.chan), (Kind::Whispers.name(), ""), "the whispers room, and no #tag");
    }
  }

  #[test]
  fn a_failed_row_is_red() {
    let who = Who { via: Via::Twitch, id: "1".into(), login: "bob".into(), name: "Bob".into(), color: 0 };
    let mut t = crate::model::whisper::Timeline::default();
    let k = t.push_out(who, "hi", Box::default()).key;
    let w = t.settle(k, Status::Failed(Fail::Server), None).unwrap().clone();
    assert!(whisper::message(&w, false, 0).has(flag::ALERT));
  }

  fn signed_in(app: &mut App, twitch: bool) {
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: twitch.then_some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
  }

  fn dms(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::DmSend { login, id, text, .. }) => Some(format!("dm {login} {id:?} {text}")),
        Cmd::Social(social::Cmd::WhisperSend { login, text, .. }) => Some(format!("whisper {login} {text}")),
        Cmd::Social(social::Cmd::WhisperHistory { me, .. }) => Some(format!("history {me:?}")),
        _ => None,
      })
      .collect()
  }

  fn said(app: &App) -> String {
    app.tabs[app.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
  }

  fn asks(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Vec<Option<String>>> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::WhisperOlder { pagers, .. }) => {
          Some(pagers.iter().map(|p| p.cursor.as_ref().map(|c| c.to_string())).collect())
        }
        _ => None,
      })
      .collect()
  }

  // the reader reaching the top of the whispers tab asks for the older page of each conversation that has
  // one, once; the page lands above and the line being read stays; a conversation at its first message is
  // not asked again; the last page ends the asking
  #[test]
  fn reaching_the_top_reads_older_messages_until_the_first() {
    use crate::net::NetEvent;
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.canvas.resize(720, 360);
    for t in &mut app.tabs {
      t.view.resize(720);
    }
    signed_in(&mut app, false);
    app.whispers_load();
    let (epoch, tab) = (app.whisper.epoch, app.tab_of(Kind::Whispers).unwrap());
    app.select(tab);
    app.redraw();
    let who = |id: &str| Who { via: Via::Heatsync, id: id.into(), login: id.into(), name: id.into(), color: 0 };
    let pager = |id: &str, c: Option<&str>| whisper::Pager { who: who(id), cursor: c.map(Into::into) };
    let dm = |n: i64, id: &str| {
      let v = serde_json::json!({"id": n, "content": format!("m{n}"), "created_at": format!("2026-11-0{n}T10:00:00Z"),
        "from_user_id": id, "to_user_id": "1", "from_username": id});
      whisper::parse_dm(&v, Some(&who(id))).unwrap()
    };
    // the first read: two conversations, one has older messages
    app.on_net(NetEvent::WhisperPagers { epoch, pagers: vec![pager("7", Some("c1")), pager("8", None)] });
    app.on_net(NetEvent::Whispers { items: vec![dm(5, "7"), dm(6, "8")], live: false, epoch: Some(epoch) });
    app.whispers_edge();
    let first = asks(&mut rx);
    assert_eq!(first, [vec![Some("c1".to_string()), None]], "the short list is all on screen: older is asked");
    // nothing more while that ask is out
    app.whispers_edge();
    assert!(asks(&mut rx).is_empty());
    // the older page lands: more rows, the cursor is spent
    app.on_net(NetEvent::WhisperPagers { epoch, pagers: vec![pager("7", None), pager("8", None)] });
    app.on_net(NetEvent::Whispers { items: vec![dm(3, "7"), dm(4, "7")], live: false, epoch: Some(epoch) });
    assert_eq!(app.tabs[tab].view.len(), 4);
    app.whispers_edge();
    assert!(asks(&mut rx).is_empty(), "every conversation reads to its first message");
    // a read from an earlier login is dropped
    app.on_net(NetEvent::WhisperPagers { epoch: epoch.wrapping_add(1), pagers: vec![pager("9", Some("x"))] });
    app.whispers_edge();
    assert!(asks(&mut rx).is_empty());
  }

  #[test]
  fn dm_sends_open_reply_and_say_why_they_fail() {
    use crate::net::NetEvent;
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let typed = |app: &mut App, s: &str| {
      app.line.set_text(s.into());
      app.send();
    };
    typed(&mut app, "/dm amy hello");
    assert!(dms(&mut rx).is_empty(), "logged out");
    assert!(said(&app).contains("log in"));
    // a heatsync login without twitch can still dm, and loads dm-only history
    signed_in(&mut app, false);
    app.whispers_load();
    assert_eq!(dms(&mut rx), ["history None"]);
    typed(&mut app, "/dm @Amy hello there");
    assert_eq!(dms(&mut rx), ["dm amy None hello there"]);
    typed(&mut app, "/w amy nope");
    assert!(dms(&mut rx).is_empty(), "whispers still need twitch");
    typed(&mut app, &format!("/dm amy {}", "x".repeat(501)));
    assert!(dms(&mut rx).is_empty());
    assert!(said(&app).contains("too long"));
    // the net says it went through: the person is now known by id
    let key = app.whisper.timeline.iter().next().unwrap().key;
    let amy = Who { via: Via::Heatsync, id: "77".into(), login: "amy".into(), name: "amy".into(), color: 0xffffff };
    app.on_net(NetEvent::WhisperSent { key, res: Ok(amy) });
    assert_eq!(app.whisper.timeline.iter().next().unwrap().status, Status::Sent);
    // bare /dm opens the tab and points /r at that person; /r then goes by id
    typed(&mut app, "/dm bob");
    assert_eq!(app.kind(), Kind::Whispers);
    assert!(said(&app).contains("type to dm bob"));
    typed(&mut app, "/r hi bob");
    assert_eq!(dms(&mut rx), ["dm bob None hi bob"]);
    typed(&mut app, "/dm amy");
    typed(&mut app, "/r again");
    assert_eq!(dms(&mut rx), ["dm amy Some(\"77\") again"], "a known person is not looked up twice");
    // mutual follow: said plainly, the row keeps the retry
    let key = app.whisper.timeline.iter().last().unwrap().key;
    app.on_net(NetEvent::WhisperSent { key, res: Err(whisper::Fail::Follow("amy".into())) });
    assert!(said(&app).contains("dm failed: dms need a follow both ways. /follow amy first"));
    app.whispers_reset();
    // a name with no heatsync account
    typed(&mut app, "/dm ghost hi");
    let key = app.whisper.timeline.iter().last().unwrap().key;
    app.on_net(NetEvent::WhisperSent { key, res: Err(whisper::Fail::Other("ghost isn't on heatsync".into())) });
    assert!(said(&app).contains("ghost isn't on heatsync"));
    // a twitch whisper still goes to twitch, and its reply stays a whisper
    signed_in(&mut app, true);
    dms(&mut rx);
    typed(&mut app, "/w bob yo");
    typed(&mut app, "/r again");
    assert_eq!(dms(&mut rx), ["whisper bob yo", "whisper bob again"]);
  }

  fn last_line(app: &App) -> (String, u32) {
    let m = app.tabs[app.active].view.last_msg().expect("a line");
    (m.line_text(), m.x.as_deref().map_or(0, |x| x.words))
  }

  // a whisper sent from a chat tab is told back there as a cyan row (`you ► name: text`), the way a received one
  // lands: not just "sent to name". the whispers tab shows its own row, so it gets no echo
  #[test]
  fn a_whisper_sent_from_another_tab_comes_back_as_a_cyan_row_with_its_words() {
    use crate::net::NetEvent;
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let typed = |app: &mut App, s: &str| {
      app.line.set_text(s.into());
      app.send();
    };
    signed_in(&mut app, true);
    dms(&mut rx);
    let (chat, tab) = (app.active, app.tab_of(Kind::Whispers).unwrap());
    let before = app.tabs[chat].view.len();
    typed(&mut app, "/w wo_one hey there");
    let key = app.whisper.timeline.iter().last().unwrap().key;
    assert_eq!(app.tabs[chat].view.len(), before, "nothing claims a send before the answer");
    let wo_one =
      Who { via: Via::Twitch, id: "9".into(), login: "wo_one".into(), name: "Wo_one".into(), color: 0xffffff };
    app.on_net(NetEvent::WhisperSent { key, res: Ok(wo_one.clone()) });
    assert_eq!(last_line(&app), ("you ► Wo_one: hey there".into(), theme::cyan()));
    // the arrow on one you sent is white, as in the whispers tab; "you" keeps the cyan
    let head = &app.tabs[chat].view.last_msg().unwrap().x.as_deref().unwrap().head;
    let inks: Vec<(&str, u32)> = head.iter().map(|s| (&*s.text, s.ink)).collect();
    assert_eq!(inks, [("you ", theme::cyan()), ("► ", theme::fg())]);
    assert_eq!(app.tabs[chat].view.len(), before + 1, "the bare notice is gone: one row");
    // /r goes the same way
    typed(&mut app, "/r and again");
    let key = app.whisper.timeline.iter().last().unwrap().key;
    app.on_net(NetEvent::WhisperSent { key, res: Ok(wo_one.clone()) });
    assert_eq!(last_line(&app), ("you ► Wo_one: and again".into(), theme::cyan()));
    // streamer mode: who, never what, and the line is redone when it flips
    app.streamer.on = true;
    app.lines_rebuild();
    assert!(last_line(&app).0.starts_with("you ► Wo_one: "), "{}", last_line(&app).0);
    assert!(!last_line(&app).0.contains("and again"));
    app.streamer.on = false;
    app.lines_rebuild();
    assert_eq!(last_line(&app).0, "you ► Wo_one: and again");
    // the whispers tab has the real row: no echo there
    app.select(tab);
    typed(&mut app, "/r from the tab");
    let key = app.whisper.timeline.iter().last().unwrap().key;
    let rows = app.tabs[tab].view.len();
    app.on_net(NetEvent::WhisperSent { key, res: Ok(wo_one) });
    assert_eq!(app.tabs[tab].view.len(), rows);
    // the tab's own row (its [T] mark first, cyan words like every whisper), not an echo
    let (text, words) = last_line(&app);
    assert!(text.starts_with("[T] you ► Wo_one: from the tab"), "{text}");
    assert_eq!(words, theme::cyan());
  }

  // a whisper from someone twitch gives no colour (it reaches here as white) is that name's palette colour, the
  // one every other chat draws; a colour they picked stays
  #[test]
  fn a_whisper_name_with_no_colour_wears_the_shared_palette_colour_in_the_chat_row() {
    let (net, _rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let who = |login: &str, color: u32| Who {
      via: Via::Twitch,
      id: "9".into(),
      login: login.into(),
      name: login.into(),
      color,
    };
    let said = |app: &mut App, w: &Who| {
      let w = Whisper {
        key: 1,
        ext: "e1".into(),
        ts: 1,
        out: false,
        who: w.clone(),
        text: "hi".into(),
        status: Status::Sent,
        refs: Box::default(),
      };
      app.whisper_heard(&w);
      app.tabs[app.active].view.last_msg().expect("a line").color
    };
    let palette = crate::model::color::readable(0xa675ff);
    assert_eq!(said(&mut app, &who("mellen9", theme::fg())), palette, "white is no colour");
    assert_eq!(said(&mut app, &who("mellen9", 0xff0000)), 0xff0000, "a picked colour stays");
  }

  const OWN_URL: &str = "https://cdn.heatsync.org/e/zqown.webp";
  const PICK_URL: &str = "https://cdn.7tv.app/emote/PICK1/1x.webp";
  const TWITCH_URL: &str = "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0";

  // a signed-in app (twitch id 1) that owns zqOwn, with a few lines of its own to dm about
  fn dmer() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app, true);
    let row = serde_json::json!({"custom_name": "zqOwn", "url": OWN_URL, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(1, "zqOwn", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    (app, rx)
  }

  fn type_with_picks(app: &mut App, text: &str, picks: &[(&str, &str)]) {
    app.line.set_text(text.into());
    for (name, url) in picks {
      let rec = app.pick_of(name, url);
      app.line.picks.put(name, Some(rec));
    }
    app.send();
  }

  // a heatsync dm ships the emotes its words are (what you own, what you picked), the way the site's dm does: a
  // twitch emote you cannot use is text, a word typed and never picked stays text. nothing is vouched, and nothing
  // is added while the line is on its way; a twitch whisper carries no refs
  #[test]
  fn a_dm_ships_the_emotes_its_words_are_and_a_twitch_whisper_none() {
    let (mut app, mut rx) = dmer();
    type_with_picks(
      &mut app,
      "/dm amy zqOwn zqPick KappaRare zqTyped zqPick0",
      &[("zqPick", PICK_URL), ("KappaRare", TWITCH_URL)],
    );
    let out: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let refs = out
      .iter()
      .find_map(|c| if let Cmd::Social(social::Cmd::DmSend { refs, .. }) = c { Some(refs.clone()) } else { None })
      .expect("a dm went");
    let refs: Vec<(&str, &str, bool)> = refs.iter().map(|(n, u, z)| (&**n, &**u, *z)).collect();
    assert_eq!(refs, [("zqOwn", OWN_URL, false), ("zqPick", PICK_URL, false)], "once each, no twitch, no typed word");
    assert!(
      out.iter().all(|c| !matches!(c, Cmd::Emote(_) | Cmd::Hs(crate::net::hs_ws::Cmd::Used(..)))),
      "a dm vouches nothing and adds nothing before it went through"
    );
    let row = app.whisper.timeline.iter().last().unwrap().clone();
    assert_eq!(row.refs.len(), 2);
    // a twitch whisper: plain text on the wire, no refs
    type_with_picks(&mut app, "/w amy zqOwn zqPick", &[("zqPick", PICK_URL)]);
    let out: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(
      out.iter().any(|c| matches!(c, Cmd::Social(social::Cmd::WhisperSend { text, .. }) if text == "zqOwn zqPick"))
    );
    assert!(out.iter().all(|c| !matches!(c, Cmd::Emote(_))), "nothing added before it went through");
    assert!(app.whisper.timeline.iter().last().unwrap().refs.is_empty());
    assert!(app.line.picks.is_empty() && app.whisper.picks.is_empty(), "no pick outlives its message");
  }

  fn adds(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<String> {
    use crate::net::emote_ops::EmoteCmd;
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Emote(EmoteCmd::Add { name, url, hash: None, .. }) => Some(format!("add {name} {url}")),
        Cmd::Emote(EmoteCmd::Swap { name, url, .. }) => Some(format!("swap {name} {url}")),
        Cmd::Emote(_) => Some("other".into()),
        _ => None,
      })
      .collect()
  }

  // a pick you send joins your emotes on a dm or a whisper as on a chat send, once the line went through: the one
  // that is not yours yet, never what you own, a platform's picture you cannot use, what you block, or a word you
  // only typed. a send that fails adds nothing, its retry does, and the add is never waited on
  // the dm view's own words (the input bar's label, the prompt) name the person, never a platform mark: no [H] there
  #[test]
  fn the_dm_label_and_prompt_wear_no_platform_mark() {
    let (mut app, _rx) = dmer();
    let who = |via| Who { via, id: "77".into(), login: "amy".into(), name: "amy".into(), color: 0xffffff };
    app.whisper.timeline.last = Some(who(Via::Heatsync));
    assert_eq!(app.whisper_label().as_deref(), Some("dm amy "));
    for k in ["app.whispers.label_dm", "app.whispers.type_dm"] {
      let text = f(k, &[("name", "amy")]);
      assert!(!text.contains('[') && !text.contains("[H"), "{k}: {text}");
    }
  }

  #[test]
  fn a_pick_joins_your_emotes_once_a_dm_or_whisper_went_through() {
    use crate::net::NetEvent;
    let (mut app, mut rx) = dmer();
    let amy = |via| Who { via, id: "77".into(), login: "amy".into(), name: "amy".into(), color: 0xffffff };
    let key = |app: &App| app.whisper.timeline.iter().last().unwrap().key;
    let words = "zqOwn zqPick KappaRare zqTyped zqBlocked";
    let picks =
      [("zqPick", PICK_URL), ("KappaRare", TWITCH_URL), ("zqBlocked", "https://cdn.7tv.app/emote/BLK/1x.webp")];
    app.res.blocked.block("zqBlocked", picks[2].1, crate::emotes::block::Scope::Channel);
    for (cmd, via) in [("/dm amy", Via::Heatsync), ("/w amy", Via::Twitch)] {
      type_with_picks(&mut app, &format!("{cmd} {words}"), &picks);
      let k = key(&app);
      assert!(adds(&mut rx).is_empty(), "{cmd}: nothing while it is on its way");
      // it did not go through: nothing joins
      app.on_net(NetEvent::WhisperSent { key: k, res: Err(whisper::Fail::Server) });
      assert!(adds(&mut rx).is_empty(), "{cmd}: a failed send adds nothing");
      // the retry went through
      app.whisper.timeline.retry(k);
      app.on_net(NetEvent::WhisperSent { key: k, res: Ok(amy(via)) });
      assert_eq!(adds(&mut rx), [format!("add zqPick {PICK_URL}")], "{cmd}: only the pick that was not yours");
      // spent: a second answer adds nothing again
      app.on_net(NetEvent::WhisperSent { key: k, res: Ok(amy(via)) });
      assert!(adds(&mut rx).is_empty(), "{cmd}: once");
    }
    // the pick of another emote you own under that name replaces it on purpose, as in chat
    let mine = "https://cdn.heatsync.org/e/zqpick-mine.webp";
    let row = serde_json::json!([{"custom_name": "zqOwn", "url": OWN_URL, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"}, {"custom_name": "zqPick", "url": mine, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"}]);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&row));
    type_with_picks(&mut app, "/dm amy zqPick", &[("zqPick", PICK_URL)]);
    app.on_net(NetEvent::WhisperSent { key: key(&app), res: Ok(amy(Via::Heatsync)) });
    assert_eq!(adds(&mut rx), [format!("swap zqPick {PICK_URL}")]);
    // signed out of heatsync nothing joins (and nothing could have been sent)
    app.me = None;
    app.whisper.saves.insert(key(&app), {
      let mut r = crate::model::catalog::Registry::default();
      r.put("zqPick", Some(app.pick_of("zqPick", PICK_URL)));
      r
    });
    app.on_net(NetEvent::WhisperSent { key: key(&app), res: Ok(amy(Via::Heatsync)) });
    assert!(adds(&mut rx).is_empty());
  }

  // the whispers tab's own box: a click or tab pick made there is what the reply ships
  #[test]
  fn a_pick_made_in_the_whispers_box_ships_with_its_reply() {
    let (mut app, mut rx) = dmer();
    app.whisper.timeline.last =
      Some(Who { via: Via::Heatsync, id: "77".into(), login: "amy".into(), name: "amy".into(), color: 0xffffff });
    app.whispers_load();
    let tab = app.tab_of(Kind::Whispers).unwrap();
    app.select(tab);
    let rec = app.pick_of("zqPick", PICK_URL);
    app.insert_pick("zqPick", rec);
    app.send();
    let refs = std::iter::from_fn(|| rx.try_recv().ok())
      .find_map(|c| if let Cmd::Social(social::Cmd::DmSend { refs, .. }) = c { Some(refs) } else { None })
      .expect("a dm went");
    assert_eq!(refs.iter().map(|r| &*r.0).collect::<Vec<_>>(), ["zqPick"]);
  }

  // a dm that arrives with refs draws them, on both sides: the sender's refs are the line's own, a url off the
  // image allowlist is text, and nothing that arrives saves or vouches an emote
  #[test]
  fn a_dm_that_arrives_draws_its_refs_and_saves_nothing() {
    use crate::net::NetEvent;
    let (mut app, mut rx) = dmer();
    app.whispers_load();
    let amy = Who { via: Via::Heatsync, id: "77".into(), login: "amy".into(), name: "amy".into(), color: 0xffffff };
    let v = serde_json::json!({"id": 5, "content": "zqTheirs zqEvil", "created_at": "2026-11-05T10:00:00Z",
      "from_user_id": "77", "to_user_id": "1", "from_username": "amy",
      "emote_refs": {"zqTheirs": {"url": PICK_URL, "provider": "7tv"}, "zqEvil": {"url": "https://evil.example/a.png"}}});
    let w = whisper::parse_dm(&v, Some(&amy)).unwrap();
    assert_eq!(w.refs.iter().map(|r| &*r.0).collect::<Vec<_>>(), ["zqTheirs"]);
    app.on_net(NetEvent::Whispers { items: vec![w.clone()], live: true, epoch: None });
    let row = whisper::message(&w, false, 1);
    let draws = |app: &mut App, row: &Message, word: &str| {
      crate::emotes::resolve::find_word(&mut app.res.sources(), "", row, 0, word.len(), word).map(|f| f.0.to_string())
    };
    assert_eq!(draws(&mut app, &row, "zqTheirs").as_deref(), Some(PICK_URL), "their own refs draw");
    assert_eq!(draws(&mut app, &row, "zqEvil"), None);
    assert_eq!(draws(&mut app, &row, "zqOwn"), None, "your emote is not theirs: nothing of yours reaches their line");
    let out: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(
      out.iter().all(|c| !matches!(c, Cmd::Emote(_) | Cmd::Hs(crate::net::hs_ws::Cmd::Used(..)))),
      "an arrival is only drawn"
    );
  }

  // your own lines read your emotes as you: an inventory emote typed in a twitch whisper draws on your own row
  // (the wire stays text), and someone else's row with the same word draws only through the sender lookup by its
  // twitch id
  #[test]
  fn your_own_whisper_row_reads_your_emotes_and_theirs_only_by_their_id() {
    let (mut app, _rx) = dmer();
    let bob = Who { via: Via::Twitch, id: "2".into(), login: "bob".into(), name: "bob".into(), color: 0xffffff };
    let mut t = crate::model::whisper::Timeline::default();
    let mine = t.push_out(bob.clone(), "zqOwn", Box::default()).clone();
    let theirs = Whisper { out: false, ..mine.clone() };
    let draws = |app: &mut App, w: &Whisper, me: u64| {
      let row = whisper::message(w, false, me);
      crate::emotes::resolve::find_word(&mut app.res.sources(), "", &row, 0, 5, "zqOwn").map(|f| f.0.to_string())
    };
    assert_eq!(draws(&mut app, &mine, 1).as_deref(), Some(OWN_URL), "your own row: you are the sender");
    assert_eq!(draws(&mut app, &mine, 0), None, "no sign-in, no sender");
    assert_eq!(draws(&mut app, &theirs, 1), None, "bob has no such emote, and yours is not his");
    let row = serde_json::json!({"custom_name": "zqOwn", "url": PICK_URL, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(2, "zqOwn", 0);
    app.res.senders.put(2, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    assert_eq!(draws(&mut app, &theirs, 1).as_deref(), Some(PICK_URL), "bob's own, found by his twitch id");
  }

  // a whisper or dm you sent from the site or another device draws here, once, with no toast and no badge, in the
  // conversation the tab already shows; the frame names the person by id alone, so a stranger is left to history
  #[test]
  fn a_send_from_another_device_draws_once_where_its_conversation_is_shown() {
    use crate::net::NetEvent;
    let (mut app, _rx) = dmer();
    app.whispers_load();
    let tab = app.tab_of(Kind::Whispers).unwrap();
    let earlier = serde_json::json!({"external_message_id": "a1", "from_twitch_id": "42", "from_twitch_login": "bob",
      "from_twitch_display": "Bob", "to_twitch_id": "1", "content": "hello", "created_at": "2026-12-13T09:00:00Z"});
    let w = whisper::parse(&earlier, 1, None).unwrap();
    app.on_net(NetEvent::Whispers { items: vec![w], live: false, epoch: Some(app.whisper.epoch) });
    let said = |app: &App, body: &str| app.tabs[tab].view.msgs().filter(|m| &*m.body == body).count();
    let sent = |id: i64, to: &str, text: &str| {
      let v = serde_json::json!({"id": id, "from_twitch_id": "1", "to_twitch_id": to, "content": text,
        "created_at": "2026-12-13T10:00:00Z"});
      whisper::sent(&v).expect("an echo")
    };
    app.on_net(NetEvent::Echo(sent(91, "42", "from my phone")));
    assert_eq!(said(&app, "from my phone"), 1);
    let row = app.tabs[tab].view.msgs().find(|m| &*m.body == "from my phone").unwrap();
    assert_eq!(&*row.nick, t("chat2.whisper.you"), "it reads as yours");
    assert!(!app.tabs[tab].unread, "no badge for what you said");
    app.on_net(NetEvent::Echo(sent(91, "42", "from my phone")));
    assert_eq!(said(&app, "from my phone"), 1, "the same frame again is the same row");
    app.on_net(NetEvent::Echo(sent(92, "99", "to a stranger")));
    assert_eq!(said(&app, "to a stranger"), 0, "no conversation here: left to history, under no made-up name");
    app.me = None;
    app.on_net(NetEvent::Echo(sent(93, "42", "signed out")));
    assert_eq!(said(&app, "signed out"), 0);
  }
}
