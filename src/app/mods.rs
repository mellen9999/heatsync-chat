// moderation (ext mod-toolbar.js): when our twitch badges say we moderate a room, a line's menu offers
// delete / timeout / purge / ban / unban, and /ban /timeout /unban /delete /purge work in the tab.
// heatsync's server does the twitch, kick and youtube calls (POST /api/mod/action)
use super::App;
use super::overlay::Overlay;
use super::pop::Act;
use super::pop::{Pop, Subject, Todo};
use crate::cosmetics::id::PaintId;
use crate::i18n::{f, t, tn};
use crate::model::message::{Message, Platform};
use crate::model::modcmd::{Cmd as Slash, NUKE_MAX, Verb};
use crate::model::modlog_file;
use crate::net::Cmd;
use crate::net::modact::{Done, Fail, NukeDone, Req};
use crate::store;
use crate::util::time::now_ms;

// how long an action of ours waits for twitch's echo of it to be named
const MOD_ECHO_MS: i64 = 30_000;
// how much of a long term the question shows
const NUKE_TERM_SHOWN: usize = 40;

// a youtube chatter's login and channel id (UC...) from their latest line among `msgs`. youtube logins are
// `@handle`: a typed name matches with or without its @, in any case
pub(super) fn yt_who<'a>(
  msgs: impl DoubleEndedIterator<Item = &'a Message>,
  name: &str,
) -> Option<(Box<str>, Box<str>)> {
  let bare = name.trim().trim_start_matches('@');
  let m = msgs.rev().find(|m| {
    m.platform == Platform::Youtube
      && !m.user_id.is_empty()
      && m.login.trim_start_matches('@').eq_ignore_ascii_case(bare)
  })?;
  Some((m.login.clone(), m.user_id.clone()))
}

impl App {
  pub(super) fn on_mod_state(&mut self, ch: &str, on: bool) {
    let had = self.mod_in.contains(ch);
    if on && !had {
      self.mod_in.insert(ch.into());
      self.mod_buttons_seed();
      self.held_sweep();
      self.modwatch_sweep();
    } else if !on && had {
      self.mod_in.remove(ch);
    }
  }

  // do we moderate this room? twitch: our badges say so. kick: our own lines there wear a moderator
  // or broadcaster badge, or it is our own channel. youtube: the same, by our own line's badge in that room
  pub(super) fn can_mod(&self, p: Platform, chan: &str) -> bool {
    // no heatsync login: a sign-in made to send, if there is one, with the room's own badges to say who moderates
    let Some(me) = &self.me else {
      return match p {
        Platform::Twitch => self.sendas.on(p).is_some() && self.mod_in.contains(chan),
        Platform::Kick => {
          self.kick_mod.contains(chan) || self.sendas.on(p).is_some_and(|k| crate::model::modrole::kick_slug(k) == chan)
        }
        Platform::Youtube => false,
      };
    };
    match p {
      Platform::Twitch => self.mod_in.contains(chan),
      Platform::Kick => {
        self.kick_mod.contains(chan) || me.kick.as_deref().is_some_and(|k| crate::model::modrole::kick_slug(k) == chan)
      }
      Platform::Youtube => {
        self.yt_mod.contains(&*chan.to_ascii_lowercase())
          || me
            .youtube
            .as_deref()
            .is_some_and(|y| y.trim_start_matches('@').eq_ignore_ascii_case(chan.trim_start_matches('@')))
      }
    }
  }

  // a live youtube line of ours tells whether we moderate that room (a moderator or owner badge on it); a line
  // without one takes it back. the room's key is lowercase
  pub(super) fn yt_role_seen(&mut self, key: &str, msgs: &[Message]) {
    let mine = self.me.as_ref().and_then(|m| m.youtube.as_deref()).map(|y| y.trim_start_matches('@'));
    let Some(own) = msgs.iter().rev().find(|m| {
      m.kind.said()
        && (m.has(crate::model::message::flag::OWN)
          || mine.is_some_and(|y| m.login.trim_start_matches('@').eq_ignore_ascii_case(y)))
    }) else {
      return;
    };
    let key: Box<str> = key.to_ascii_lowercase().into();
    if own.badges.iter().any(|(r, _)| matches!(&**r, "moderator" | "broadcaster")) {
      if self.yt_mod.insert(key) {
        self.mod_buttons_seed();
      }
    } else {
      self.yt_mod.remove(&key);
    }
  }

  // a live kick line of ours tells whether we moderate that room; a line without the badge takes it
  // back (we were unmodded), like twitch's USERSTATE does
  pub(super) fn kick_role_seen(&mut self, slug: &str, msgs: &[Message]) {
    let mine = self.me.as_ref().and_then(|m| m.kick.as_deref()).or_else(|| self.sendas.on(Platform::Kick));
    let Some(own) = msgs.iter().rev().find(|m| m.kind.said() && crate::model::modrole::kick_is_me(&m.login, mine))
    else {
      return;
    };
    if crate::model::modrole::kick_badges_mod(&own.badges) {
      if self.kick_mod.insert(slug.into()) {
        self.mod_buttons_seed();
      }
    } else {
      self.kick_mod.remove(slug);
    }
  }

  // one line in the mod log tab: the room, then what happened. an action you took through heatsync names you
  // (twitch's echo of it does not say who did it, so a recent one of ours that matches is the one). kept in the
  // `modlog` file, so a restart brings it back
  pub(super) fn mod_log(&mut self, p: Platform, chan: &str, what: String) {
    let Some(i) = self.tab_of(crate::model::tabs::Kind::ModLog) else { return };
    let mut id: Box<str> = "".into();
    let what = match self.mod_actor(chan, &what) {
      Some(by) => f("mod.log.by", &[("what", &what), ("by", &by)]),
      // twitch's own echo names no one: heatsync's mod log watch (a frame, `modlog:action`) does, before or after it
      None if p == Platform::Twitch => {
        match self.mod_names.echo(chan, &what, t("app.net.deleted_a_message"), now_ms()) {
          Ok(by) => f("mod.log.by", &[("what", &what), ("by", &by)]),
          Err(open) => {
            id = open;
            what
          }
        }
      }
      None => what,
    };
    self.mod_log_row(i, p, chan, what, id, now_ms());
  }

  // the row itself, in the tab and the file
  fn mod_log_row(&mut self, i: usize, p: Platform, chan: &str, what: String, id: Box<str>, at: i64) {
    let mut row = Message::system(at, p, format!("{chan} \u{b7} {what}"));
    row.id = id;
    // which channel it is of: what keeps a made-up row out of the file (a system row shows no tag for it)
    row.extra().chan = chan.into();
    self.tabs[i].chat().push(row);
    self.modlog_save(i);
    if i != self.active {
      self.tabs[i].unread = true;
      self.bar_dirty = true;
    }
  }

  // `modlog:action`: a twitch moderator's action, named. an unban or a lifted timeout leaves no echo to name: it is a
  // row of its own; the rest name the row their echo wrote (or wait for the echo that has not come yet)
  pub(super) fn on_mod_actor(&mut self, n: crate::model::modactor::Named) {
    use crate::model::modactor::Do;
    let Some(i) = self.tab_of(crate::model::tabs::Kind::ModLog) else { return };
    let (by, chan) = (n.by.clone(), n.chan.clone());
    let now = now_ms();
    match n.what {
      Do::Unban | Do::Untimeout => {
        let key = if n.what == Do::Unban { "mod.log.unbanned" } else { "mod.log.untimeout" };
        let said = f(key, &[("target", &n.target)]);
        let what = f("mod.log.by", &[("what", &said), ("by", &by)]);
        self.mod_log_row(i, Platform::Twitch, &chan, what, "".into(), n.at);
      }
      _ => {
        let Some((id, what, at)) = self.mod_names.frame(n, t("app.net.deleted_a_message"), now) else { return };
        let what = f("mod.log.by", &[("what", &what), ("by", &by)]);
        let mut row = Message::system(at, Platform::Twitch, format!("{chan} \u{b7} {what}"));
        row.id = id.clone();
        row.extra().chan = chan;
        if self.tabs[i].chat().replace(&id, row) {
          self.modlog_save(i);
        }
      }
    }
  }

  // an action of ours is waiting for its echo in `chan`: the person it was for
  pub(super) fn mod_expect(&mut self, chan: &str, login: &str) {
    let now = now_ms();
    self.mod_by.retain(|e| now - e.2 < MOD_ECHO_MS);
    if self.mod_by.len() >= 16 {
      self.mod_by.remove(0);
    }
    self.mod_by.push((chan.into(), login.to_lowercase().into(), now));
  }

  // the echo `what` in `chan` is one of ours: its actor (our username), the wait ended
  fn mod_actor(&mut self, chan: &str, what: &str) -> Option<String> {
    let now = now_ms();
    self.mod_by.retain(|e| now - e.2 < MOD_ECHO_MS);
    let low = what.to_lowercase();
    let at = self.mod_by.iter().position(|e| &*e.0 == chan && !e.1.is_empty() && low.contains(&*e.1))?;
    self.mod_by.remove(at);
    self.me.as_ref().map(|m| m.username.to_string()).filter(|u| !u.is_empty())
  }

  // the tab's rows, written soon (the store batches a burst into one write)
  fn modlog_save(&self, i: usize) {
    let v = &self.tabs[i].view;
    let text = modlog_file::encode(
      v.msgs().filter(|m| !m.body.is_empty() && !self.made_up_row(m)).map(|m| (m.ts, m.platform, &*m.body)),
    );
    if text.is_empty() {
      return;
    }
    store::write_later(modlog_file::FILE, &text);
  }

  // at boot: the last run's mod log comes back as history. a file with unusable lines is written again without
  // them; one that is not ours is set aside, not read
  pub(super) fn modlog_restore(&mut self) {
    let Some(i) = self.tab_of(crate::model::tabs::Kind::ModLog) else { return };
    let Some(text) = store::read_capped(modlog_file::FILE, modlog_file::MAX_BYTES) else { return };
    let (rows, junk) = modlog_file::decode(&text);
    if rows.is_empty() && junk > 0 {
      return store::set_aside(modlog_file::FILE, None);
    }
    if junk > 0 {
      store::set_aside(modlog_file::FILE, Some(junk));
    }
    self.tabs[i].chat().prepend(rows.into_iter().map(|(ts, p, x)| Message::system(ts, p, x)).collect());
    if junk > 0 {
      self.modlog_save(i);
    }
  }

  fn room_id(&self, chan: &str) -> Option<Box<str>> {
    self.rooms.iter().find(|r| &*r.0 == chan).map(|r| r.1.clone())
  }

  // the person behind a line, in the tab it was shown in
  pub(super) fn subject_of(&self, m: &Message) -> Option<Subject> {
    self.subject_for(m, &m.login, &m.nick, &m.user_id, m.color, &m.id)
  }

  // a person on a line: its sender, or (no line id, so no message actions) someone named in its words
  pub(super) fn subject_for(
    &self,
    m: &Message,
    login: &str,
    nick: &str,
    user_id: &str,
    color: u32,
    msg_id: &str,
  ) -> Option<Subject> {
    if !m.kind.said() || login.is_empty() {
      return None;
    }
    let chan = self.room_of(m)?;
    let own = m.has(crate::model::message::flag::OWN)
      || self.me.as_ref().is_some_and(|me| me.names.iter().any(|n| n.eq_ignore_ascii_case(login)));
    Some(Subject {
      platform: m.platform,
      chan,
      login: login.into(),
      nick: nick.into(),
      user_id: user_id.into(),
      msg_id: msg_id.into(),
      color: crate::model::color::readable(color),
      own,
      paint: (login == &*m.login).then(|| PaintId::of_message(m)).flatten(),
    })
  }

  fn req(&self, who: &Subject, verb: Verb, reason: Option<String>) -> Req {
    // youtube finds a message to delete by its author and time: the line's own, as a chat tab holds it
    let yt_line = (who.platform == Platform::Youtube && verb == Verb::Delete && !who.msg_id.is_empty())
      .then(|| {
        let chat = self.tabs.iter().filter(|t| t.kind == crate::model::tabs::Kind::Chat);
        chat.flat_map(|t| t.view.msgs()).find(|m| m.id == who.msg_id && m.platform == Platform::Youtube)
      })
      .flatten()
      .map(|m| (m.ts, m.body.clone()));
    Req {
      platform: who.platform,
      chan: who.chan.clone(),
      room: (who.platform == Platform::Twitch).then(|| self.room_id(&who.chan)).flatten(),
      verb,
      login: who.login.clone(),
      user_id: matches!(who.platform, Platform::Twitch | Platform::Youtube)
        .then(|| who.user_id.clone())
        .filter(|u| !u.is_empty()),
      msg_id: (!who.msg_id.is_empty()).then(|| who.msg_id.clone()),
      reason,
      msg_ts: yt_line.as_ref().map(|l| l.0),
      msg_text: yt_line.map(|l| l.1),
    }
  }

  // go: a ban asks first (setting), the rest just happen
  pub(super) fn mod_run(&mut self, verb: Verb, who: Vec<Subject>, reason: Option<String>) {
    if who.is_empty() {
      return;
    }
    // the ext asks before a ban when confirming is on or it has reasons to offer
    let reasons: Vec<String> = crate::model::filter::with(|f| f.reasons().iter().map(|r| r.to_string()).collect());
    if verb == Verb::Ban && (self.set.confirm_ban || !reasons.is_empty()) {
      let head = f("mod.ban.ask", &[("nick", &who[0].nick), ("chan", &who[0].chan)]);
      let at = (self.pointer.0.min(self.canvas.w - 160), self.pointer.1.min(self.canvas.h - 80));
      let todo = Todo { verb, who, reason, reasons };
      self.overlay = Some(Overlay::Pop(Pop::confirm(head, at, todo)));
      return self.pop_changed();
    }
    self.mod_send(verb, who, reason);
  }

  pub(super) fn mod_send(&mut self, verb: Verb, who: Vec<Subject>, reason: Option<String>) {
    for w in &who {
      let req = self.req(w, verb, reason.clone());
      self.net.send(Cmd::Mod(req));
    }
    self.say(f("mod.send", &[("verb", verb.word()), ("who", &who[0].nick)]));
  }

  // the feeds of the channel tab on screen that a mod command acts on: twitch and kick, and a youtube feed only
  // while it is live and we moderate it (the way a send leaves a youtube feed that isn't live out). a youtube feed
  // left out is said; says why when there are no feeds at all. `yt` false (nuke) leaves youtube out unsaid
  fn mod_srcs(&mut self, what: &str, yt: bool) -> Option<Vec<(Platform, Box<str>)>> {
    let Some(tab) = self.tabs.get(self.active).filter(|t| t.kind == crate::model::tabs::Kind::Chat) else {
      self.say(f("mod.needs_tab", &[("cmd", what)]));
      return None;
    };
    // no heatsync login: the sign-ins made to send do it, twitch and kick only (youtube moderation is heatsync's)
    let device = self.me.is_none();
    if device && self.sendas.on(Platform::Twitch).is_none() && self.sendas.on(Platform::Kick).is_none() {
      self.say(t("mod.common.login_first"));
      return None;
    }
    let ready = |s: &(Platform, Box<str>)| {
      if device && self.sendas.on(s.0).is_none() {
        return false;
      }
      s.0 != Platform::Youtube || (yt && self.live.has(s.0, &s.1) && self.can_mod(s.0, &s.1))
    };
    // a platform the tab reads several channels of is acted on where a send would go (its first channel when none
    // is chosen): a ban meant for one channel never lands in the others. a platform with one channel acts as ever
    let on = tab.legs(&self.unable(), &self.live, None);
    let here = |i: usize| {
      let p = tab.sources[i].0;
      let of_p = || (0..tab.sources.len()).filter(move |&j| tab.sources[j].0 == p);
      of_p().count() < 2 || on.contains(&i) || (!of_p().any(|j| on.contains(&j)) && of_p().next() == Some(i))
    };
    let srcs: Vec<(Platform, Box<str>)> =
      (0..tab.sources.len()).filter(|&i| here(i) && ready(&tab.sources[i])).map(|i| tab.sources[i].clone()).collect();
    let left_out = yt && (0..tab.sources.len()).filter(|&i| here(i)).count() > srcs.len();
    if left_out {
      self.say(t("mod.yt.not_ready"));
    }
    if srcs.is_empty() {
      if !left_out {
        self.say(f("mod.needs_channel", &[("cmd", what)]));
      }
      return None;
    }
    Some(srcs)
  }

  // /ban and friends act on the platforms the active tab merges (twitch, kick, a live youtube we moderate), as
  // the ext fans out. youtube has no id lookup of its own: the person's channel id comes off their lines in this tab
  pub(super) fn mod_slash(&mut self, cmd: Slash) {
    let (verb, name, reason) = match cmd {
      Slash::Usage(u) => return self.say(u),
      Slash::Nuke(n) => return self.nuke_slash(n),
      Slash::Do(v, n, r) => (v, n, r),
    };
    let Some(mut srcs) = self.mod_srcs(verb.name(), true) else { return };
    let Some(tab) = self.tabs.get(self.active) else { return };
    let delete = verb == Verb::Delete;
    // a message id lives on one platform: a youtube line of this tab with it goes to youtube, anything else to
    // twitch first, as the ext does
    let yt_line =
      delete.then(|| tab.view.msgs().rev().find(|m| m.platform == Platform::Youtube && *m.id == *name)).flatten();
    if delete {
      let on_yt = yt_line.is_some() || srcs.iter().all(|s| s.0 == Platform::Youtube);
      srcs.retain(|s| (s.0 == Platform::Youtube) == on_yt);
      srcs.truncate(1);
    }
    let (mut who, mut unseen): (Vec<Subject>, bool) = (Vec::new(), false);
    for (platform, chan) in srcs {
      let (login, user_id, msg_id): (Box<str>, Box<str>, Box<str>) = if platform == Platform::Youtube {
        let hit = match yt_line {
          Some(m) => Some((m.login.clone(), m.user_id.clone(), m.id.clone())),
          None if delete => None,
          None => yt_who(tab.view.msgs(), &name).map(|(login, id)| (login, id, "".into())),
        };
        let Some(hit) = hit else {
          unseen = true;
          continue;
        };
        hit
      } else {
        let id = (platform == Platform::Twitch).then(|| tab.view.user_id_of(&name)).flatten().unwrap_or_default();
        if delete { ("".into(), id, name.as_str().into()) } else { (name.as_str().into(), id, "".into()) }
      };
      who.push(Subject {
        platform,
        chan,
        login,
        nick: name.as_str().into(),
        user_id,
        msg_id,
        color: 0,
        own: false,
        paint: None,
      });
    }
    if unseen {
      self.say(f("mod.yt.unseen", &[("who", &name)]));
    }
    let Some(first) = who.first_mut() else { return };
    if delete {
      // no name to show: the id stands in for it
      first.nick = t("mod.word.message").into();
    }
    self.mod_run(verb, who, reason);
  }

  // /nuke <term> [seconds]: the lines of this tab that say the term lately, asked about before they go
  fn nuke_slash(&mut self, parsed: Option<(String, u32)>) {
    let Some(srcs) = self.mod_srcs("nuke", false) else { return };
    let Some((term, secs)) = parsed else { return self.say(t("mod.cmd.nuke_usage")) };
    let (needle, since) = (term.to_lowercase(), now_ms() - i64::from(secs) * 1000);
    let Some(tab) = self.tabs.get(self.active) else { return };
    let mut seen = std::collections::HashSet::new();
    let mut who: Vec<Subject> = Vec::new();
    // youtube moderation spends one shared daily google quota: a nuke would burn it, so its lines stay out
    let mut yt_hit = false;
    for m in tab.view.msgs() {
      // a line of someone's, still standing, in the window, that says the term (a substring, not a pattern)
      if !m.kind.said()
        || m.id.is_empty()
        || m.flags & crate::model::message::flag::CLEARED != 0
        || m.ts < since
        || !m.body.to_lowercase().contains(&needle)
        || !seen.insert(m.id.clone())
      {
        continue;
      }
      if m.platform == Platform::Youtube {
        yt_hit = true;
        continue;
      }
      let Some(chan) = self.room_of(m) else { continue };
      who.push(Subject {
        platform: m.platform,
        chan,
        login: m.login.clone(),
        nick: t("mod.word.message").into(),
        user_id: "".into(),
        msg_id: m.id.clone(),
        color: 0,
        own: false,
        paint: None,
      });
    }
    if yt_hit {
      self.say(t("mod.yt.nuke_skipped"));
    }
    let total = who.len();
    if total == 0 {
      return self.say(f("mod.nuke.none", &[("term", &term), ("secs", &secs.to_string())]));
    }
    // the oldest are kept if there are more than the cap: a raid's first lines go first
    who.truncate(NUKE_MAX);
    let n = who.len();
    let capped = if total > n { f("mod.nuke.capped", &[("total", &total.to_string())]) } else { String::new() };
    let shown: String = term.chars().take(NUKE_TERM_SHOWN).collect();
    let shown = if shown.len() < term.len() { format!("{shown}\u{2026}") } else { shown };
    let head = tn("mod.nuke.ask", n as u64, &[("capped", &capped), ("shown", &shown), ("chan", &srcs[0].1)]);
    let at = (self.pointer.0.min(self.canvas.w - 160), self.pointer.1.min(self.canvas.h - 80));
    let todo = Todo { verb: Verb::Delete, who, reason: Some(term), reasons: Vec::new() };
    self.overlay = Some(Overlay::Pop(Pop::confirm_as(head, at, (Act::NukeYes, t("mod.verb.delete").to_owned()), todo)));
    self.pop_changed();
  }

  // "nuke": every delete goes to the net, which paces them; the summary comes back as `NukeDone`
  pub(super) fn nuke_go(&mut self, who: Vec<Subject>, term: String) {
    if who.is_empty() {
      return;
    }
    let reqs: Vec<Req> = who.iter().map(|w| self.req(w, Verb::Delete, None)).collect();
    self.say(tn("mod.nuke.deleting", reqs.len() as u64, &[]));
    self.net.send(Cmd::Nuke(reqs, term));
  }

  pub(super) fn on_nuke_done(&mut self, d: NukeDone) {
    let NukeDone { term, total, ok, fail } = d;
    // twitch echoes each delete back through chat; kick echoes nothing, so its lines go grey here
    for (platform, chan, id) in ok.iter().filter(|o| o.0 == Platform::Kick) {
      for i in self.tabs_with(*platform, chan) {
        self.tabs[i].chat().clear_msg(id);
        self.touched(i);
      }
    }
    match fail {
      Some(Fail::Auth) => {
        self.lapsed();
        self.say(t("mod.common.login_first"))
      }
      Some(Fail::Relink) => {
        self.say(super::feed::needs_twitch(t("mod.noun")));
        self.net.send(Cmd::Relink("mod"));
      }
      Some(Fail::DeviceMod(p)) => self.ask_device_mod(p),
      _ => {
        let n = ok.len();
        self.say(f("mod.nuke.done", &[("n", &n.to_string()), ("total", &total.to_string()), ("term", &term)]));
        if let Some(Fail::Other(e)) = fail
          && n < total
        {
          self.say(f("mod.nuke.failed", &[("err", &e)]));
        }
      }
    }
    self.bar_dirty = true;
    self.wake();
  }

  pub(super) fn on_mod_done(&mut self, d: Done) {
    let Done { platform, chan, verb, login, msg_id, res } = d;
    let who = if verb == Verb::Delete { t("mod.word.message").into() } else { login.to_string() };
    match res {
      Ok(()) => {
        self.say(f("mod.done", &[("what", &verb.done()), ("who", &who)]));
        // twitch echoes bans, timeouts and deletes back through chat; unban never echoes, and kick echoes nothing
        let actor = self.me.as_ref().map_or_else(|| t("mod.word.you").to_owned(), |m| m.username.to_string());
        let note = match verb {
          Verb::Unban => Some(f("mod.note.unbanned", &[("actor", &actor), ("login", &login)])),
          _ if platform == Platform::Twitch => None,
          Verb::Ban => Some(f("mod.note.banned", &[("actor", &actor), ("login", &login)])),
          Verb::Timeout(s) => {
            Some(f("mod.note.timed_out", &[("actor", &actor), ("login", &login), ("n", &s.to_string())]))
          }
          Verb::Purge => None,
          Verb::Delete => Some(f("mod.note.deleted", &[("actor", &actor)])),
        };
        for i in self.tabs_with(platform, &chan) {
          let v = self.tabs[i].chat();
          if platform != Platform::Twitch {
            match (verb, &msg_id) {
              (Verb::Delete, Some(id)) => v.clear_msg(id),
              (Verb::Unban, _) => v.lift_ban(platform, &login),
              _ => v.clear_user(platform, &login),
            }
          }
          if let Some(n) = &note {
            v.push(Message::system(now_ms(), platform, n.as_str()));
          }
          self.touched(i);
        }
        // twitch's own echo logs a ban, timeout or delete; an unban and anything on kick only show here
        match note {
          Some(n) => self.mod_log(platform, &chan, n),
          None => self.mod_expect(&chan, &login),
        }
      }
      Err(Fail::Auth) => {
        self.lapsed();
        self.say(t("mod.common.login_first"))
      }
      Err(Fail::Relink) => {
        self.say(super::feed::needs_twitch(t("mod.noun")));
        self.net.send(Cmd::Relink("mod"));
      }
      Err(Fail::YtPermission) => {
        self.say(super::feed::youtube_menu());
      }
      Err(Fail::DeviceMod(p)) => self.ask_device_mod(p),
      Err(Fail::Other(e)) => self.say(f("mod.failed", &[("verb", verb.word()), ("err", &e)])),
    }
    self.bar_dirty = true;
    self.wake();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::filter;
  use crate::net::Net;
  use crate::net::irc::Chat;
  use winit::keyboard::Key;

  fn bans(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(String, Option<String>)> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Mod(r) if r.verb == Verb::Ban => Some((r.login.to_string(), r.reason)),
        _ => None,
      })
      .collect()
  }

  fn room() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let tab = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    app.select(tab);
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.on_chat("fo_one", Chat::Mod(true));
    (app, rx)
  }

  fn typed(app: &mut App, s: &str) {
    app.line.set_text(s.into());
    app.send();
  }

  // no heatsync login, only a sign-in made to send: the room's own badge says we moderate it, and the action goes out
  // as an ordinary mod request (the net sends it to the platform with that sign-in)
  fn device_room(signed_in: bool) -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let tab = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    app.select(tab);
    assert!(app.me.is_none());
    if signed_in {
      app.on_grant(Platform::Twitch, Some("me_dev".into()));
    }
    app.on_chat("fo_one", Chat::Mod(true));
    (app, rx)
  }

  #[test]
  fn a_send_only_sign_in_moderates_where_the_room_says_we_do_and_a_bare_app_does_not() {
    let (mut app, mut rx) = device_room(true);
    assert!(app.can_mod(Platform::Twitch, "fo_one"));
    assert!(!app.can_mod(Platform::Youtube, "@abc"), "youtube moderation is heatsync's");
    typed(&mut app, "/ban bob");
    assert_eq!(bans(&mut rx), [("bob".to_owned(), None)]);
    // nothing signed in at all: the same words as ever, and nothing goes
    let (mut app, mut rx) = device_room(false);
    assert!(!app.can_mod(Platform::Twitch, "fo_one"));
    typed(&mut app, "/ban bob");
    assert!(bans(&mut rx).is_empty());
    let said = app.tabs[app.active].view.msgs().next_back().map(|m| m.body.to_string()).unwrap_or_default();
    assert_eq!(said, t("mod.common.login_first"));
  }

  fn mod_missing(app: &mut App, p: Platform) {
    app.on_mod_done(Done {
      platform: p,
      chan: "fo_one".into(),
      verb: Verb::Ban,
      login: "bob".into(),
      msg_id: None,
      res: Err(Fail::DeviceMod(p)),
    });
  }

  fn drained(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
  }

  // an older sign-in (chat only) that meets a mod action asks once, for the whole login; a "no" (the same action
  // failing again) opens no second window this run, and each platform is asked on its own
  #[test]
  fn a_mod_action_on_an_older_sign_in_asks_for_the_whole_login_once_a_run() {
    let (mut app, mut rx) = device_room(true);
    drained(&mut rx);
    mod_missing(&mut app, Platform::Twitch);
    let sent = drained(&mut rx);
    assert!(matches!(sent.as_slice(), [Cmd::DeviceLogin(crate::net::auth::Provider::Twitch, false)]), "{}", sent.len());
    mod_missing(&mut app, Platform::Twitch);
    assert!(drained(&mut rx).is_empty(), "not asked again this run");
    let said = app.tabs[app.active].view.msgs().next_back().map(|m| m.body.to_string()).unwrap_or_default();
    assert_eq!(said, f("mod.tool.off", &[("what", t("app.feed.what.mod_tools"))]));
    mod_missing(&mut app, Platform::Kick);
    let sent = drained(&mut rx);
    assert!(matches!(sent.as_slice(), [Cmd::DeviceLogin(crate::net::auth::Provider::Kick, false)]), "{}", sent.len());
  }

  #[test]
  fn a_youtube_permission_failure_opens_nothing_by_itself() {
    let (mut app, mut rx) = room();
    while rx.try_recv().is_ok() {}
    app.on_mod_done(Done {
      platform: Platform::Youtube,
      chan: "fo_one".into(),
      verb: Verb::Ban,
      login: "bob".into(),
      msg_id: None,
      res: Err(Fail::YtPermission),
    });
    assert!(rx.try_recv().is_err(), "no command, so no consent page");
  }

  #[test]
  fn ban_reasons_make_a_ban_ask_and_a_pick_sends_it_with_the_reason() {
    filter::edit(|f| f.set_reasons_text(""));
    let (mut app, mut rx) = room();
    // no reasons and no confirm: straight through, as before
    typed(&mut app, "/ban bob");
    assert_eq!(bans(&mut rx), [("bob".to_owned(), None)]);
    typed(&mut app, "/banreason spam");
    typed(&mut app, "/banreason hate speech");
    assert_eq!(filter::with(|f| f.reasons_text()), "spam\nhate speech");
    // now it asks first; nothing goes until a pick
    typed(&mut app, "/ban bob");
    assert!(bans(&mut rx).is_empty());
    let rows: Vec<String> = app.pop().unwrap().menu.items.iter().map(|i| i.1.clone()).collect();
    assert_eq!(rows, ["yes, ban", "1 spam", "2 hate speech", "cancel"]);
    // j j enter: the second reason
    for k in ["j", "j"] {
      app.pop_key(Key::Character(k));
    }
    app.pop_key(Key::Named(winit::keyboard::NamedKey::Enter));
    assert_eq!(bans(&mut rx), [("bob".to_owned(), Some("hate speech".to_owned()))]);
    // a digit picks at once; one past the list does nothing
    typed(&mut app, "/ban amy");
    app.pop_key(Key::Character("5"));
    assert!(app.pop().is_some() && bans(&mut rx).is_empty());
    app.pop_key(Key::Character("1"));
    assert_eq!(bans(&mut rx), [("amy".to_owned(), Some("spam".to_owned()))]);
    // enter on the first row bans with the reason typed, if any
    typed(&mut app, "/ban cy rule 3");
    app.pop_key(Key::Named(winit::keyboard::NamedKey::Enter));
    assert_eq!(bans(&mut rx), [("cy".to_owned(), Some("rule 3".to_owned()))]);
    // timeouts never ask
    typed(&mut app, "/timeout bob 10m");
    assert!(app.pop().is_none());
    // emptied (say from the account), it goes straight through again
    filter::edit(|f| f.set_reasons_text(""));
    typed(&mut app, "/ban dee");
    assert_eq!(bans(&mut rx), [("dee".to_owned(), None)]);
  }
}
