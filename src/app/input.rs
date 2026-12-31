// the message box: its hint, its mode, sending what is typed, and the slash commands that are ours

use super::{App, login_hint, screen};
use crate::i18n::{f, t};
use crate::model::message::Platform;
use crate::model::settings::{Local, local_cmd};
use crate::model::tabs::Kind;
use crate::model::vi::Mode;
use crate::model::{chan, slash, whisper};

impl App {
  pub(super) fn hint(&self) -> String {
    if !self.tabs.iter().any(|t| t.kind == Kind::Chat) {
      return t(if self.me.is_none() { "app.input.no_channels_login" } else { "app.input.no_channels" }).into();
    }
    if self.kind() == Kind::Mentions {
      return t("app.input.mentions").into();
    }
    if let Some(l) = self.logs_shown() {
      return l.hint();
    }
    if let Some(s) = self.replay_shown() {
      return self.replay_hint(s);
    }
    if self.chain_shown() {
      return t("app.input.thread").into();
    }
    if self.feedish() {
      return self.feed_hint();
    }
    if self.kind() == Kind::Whispers {
      // signed out with no twitch sign-in there is no one to whisper as: the box is the way in (a click on it asks
      // which platform)
      if self.me.is_none() && !self.can_whisper() {
        return login_hint().into();
      }
      return match self.whisper_label() {
        Some(to) => f("app.input.whisper_to", &[("to", &to)]),
        None => t("app.input.whisper").into(),
      };
    }
    let lead = if self.set.vi { t("app.input.lead_vi") } else { t("app.input.lead") };
    let Some((p, _)) = self.target() else {
      return if self.me.is_some() { lead.into() } else { format!("{} · {lead}", login_hint()) };
    };
    // no heatsync login: a sign-in made just to send is the voice of the platforms it covers
    let Some(me) = &self.me else {
      if let Some(name) = self.sendas.on(p) {
        return f("app.account.sending_as", &[("name", name), ("platform", p.name())]) + " · " + lead;
      }
      return format!("{} · {lead}", login_hint());
    };
    // locked out of this room: the box says why (and for how long) instead of inviting you to type
    if let Some(l) = self.lock_here() {
      return l.text(super::now_ms());
    }
    // every feed the send reaches needs your account on it
    if let Some((unlinked, _)) = self.legs().into_iter().find(|(l, _)| me.name_on(*l).is_none()) {
      return f("app.input.not_linked", &[("platform", unlinked.name())]);
    }
    // a tab that reads several channels says where the line goes, or whom it answers and where
    if let Some(t) = self.tabs.get(self.active).filter(|t| t.kind == Kind::Chat && t.multi()) {
      let names: Vec<String> = self
        .legs()
        .iter()
        .filter_map(|(p, k)| t.source_at(*p, k))
        .map(|i| t.sources[i].1.trim_start_matches('@').to_owned())
        .collect();
      return match (&self.reply, names.as_slice()) {
        (Some(r), [chan]) => f("app.input.reply_in", &[("user", &r.nick), ("chan", chan)]),
        (_, [one]) => f("app.input.send_to", &[("name", one)]),
        (_, many) => f("app.input.send_to_many", &[("n", &many.len().to_string()), ("list", &many.join(", "))]),
      };
    }
    match me.name_on(p) {
      Some(name) => f("app.input.lead_as", &[("lead", lead), ("name", name)]),
      None => f("app.input.not_linked", &[("platform", p.name())]),
    }
  }

  // auto-hide: an empty bar takes no room (mode and reply stay as they are)
  pub(super) fn hidden(&self) -> bool {
    self.set.auto_hide
      && self.line.text.is_empty()
      && !self.ime.composing()
      && (self.prompt.is_none() || self.bar_find())
  }

  // the feed the box speaks as (a send may reach more: `legs`)
  pub(super) fn target(&self) -> Option<(Platform, &str)> {
    let t = self.tabs.get(self.active)?;
    let (p, key) = t.sources.get(t.focus(&self.live))?;
    Some((*p, key))
  }

  pub(super) fn set_mode(&mut self, m: Mode) {
    self.mode = m;
    self.input_dirty = true;
    self.wake();
  }

  // vi: back to normal, the cursor stepping back onto a char
  pub(super) fn leave_insert(&mut self) {
    self.sync_overlays();
    self.vi.end_insert(&mut self.line);
    self.set_mode(Mode::Normal);
  }

  pub(super) fn enter_insert(&mut self) {
    if self.mode != Mode::Insert {
      self.vi.begin_insert(&self.line);
    }
    self.set_mode(Mode::Insert);
  }

  // after a send or local command: fresh undo history
  pub(super) fn after_send(&mut self) {
    self.sent_save();
    self.favorites_used();
    self.vi.reset();
    if self.set.vi && self.mode == Mode::Insert {
      self.vi.begin_insert(&self.line);
    }
    self.input_dirty = true;
    self.wake();
  }

  // slash commands that are ours: switches from the schema table, zoom, tabs, the two screens. never sent anywhere
  pub(super) fn local(&mut self, cmd: Local) {
    match cmd {
      Local::Toggle(id) => {
        if let Some(d) = crate::model::schema::def(id) {
          self.flip(d);
        }
      }
      Local::Buttons(id, arg) => {
        if let Some(d) = crate::model::schema::def(id) {
          self.buttons_to(d, &arg);
        }
      }
      Local::Text(id, arg) => {
        if let Some(d) = crate::model::schema::def(id) {
          self.text_to(d, &arg);
        }
      }
      Local::Tab(Some(k), shown) => self.set_shown(k, shown),
      Local::Tab(None, shown) => self.say(f("app.input.usage_show", &[("cmd", if shown { "show" } else { "hide" })])),
      Local::Zoom(Some(pct)) => self.zoom_to(pct),
      Local::Zoom(None) => self.say(t("app.input.usage_zoom")),
      Local::Side(Some(side)) => self.side_to(side),
      Local::Side(None) => self.say(t("app.input.usage_tabs")),
      Local::Pick(id, Some(i)) => {
        if let Some(d) = crate::model::schema::def(id) {
          self.pick_to(d, i);
        }
      }
      Local::Pick(id, None) => {
        if let Some(d) = crate::model::schema::def(id)
          && let (Some(cmd), crate::model::schema::Ctl::Pick(c, ..)) = (d.cmd, d.ctl)
        {
          self.say(f("app.input.usage", &[("cmd", cmd), ("args", c.usage)]));
        }
      }
      Local::Counter(Some(c)) => self.counter_to(c),
      Local::Counter(None) => self.say(t("app.input.usage_tabcounter")),
      Local::Settings => self.open_screen(screen::Page::Settings),
      Local::Reset => self.ask_reset(),
      Local::SettingsOut => self.export_settings(),
      Local::SettingsIn => self.ask_import(),
      Local::Keys => self.open_screen(screen::Page::Keys),
      Local::Tour => self.tour_open(),
      Local::Login(arg) => self.login_cmd(&arg),
      Local::Logout => self.logout_cmd(),
      Local::Account => self.account_open(),
      Local::Following => self.toggle_following(),
      Local::Import => self.toggle_import(),
      Local::AllowFollows => self.allow_follows(),
      Local::Emotes => self.emotes_open(),
      Local::EmotesDo(sub) => self.emotes_do(sub),
      Local::Blocked => self.blocked_here(),
      Local::Summary => self.summary_here(),
      Local::Status(None) => self.status_here(),
      Local::Status(Some(chan)) => self.status_open(chan.into()),
      Local::Switch(id, on) => {
        if let Some(d) = crate::model::schema::def(id) {
          self.set_switch(d, on);
          // an adult switch that is waiting on its question is not on yet: the question says so
          if d.on(&self.set) == Some(on) {
            self.say(f(if on { "app.quick.is_on" } else { "app.quick.is_off" }, &[("label", d.label_t())]));
          }
        }
      }
      Local::Help(of) => self.help_of(&of),
      Local::Pred => self.pred_here(),
      Local::ModTools => self.tools_here(),
      Local::Lclear => self.lclear(),
      Local::Saved => self.toggle_saved(),
      Local::ClearSent => self.sent_clear(),
      Local::User(name) => self.user_cmd(&name),
      Local::Goto(q) => self.goto_tab(&q),
      Local::Set(k, v) => self.set_cmd(&k, &v),
      Local::Follow(name, want) => self.follow_slash(&name, want),
      Local::KickFollows(names) => self.kick_follows(&names),
    }
  }

  // a typed line that is one of our commands: every parser asked in turn, the one that takes it runs it. true =
  // taken (the line is out of the box). a built-in always wins a name, then your own commands
  fn ours(&mut self) -> bool {
    if let Some(cmd) = local_cmd(&self.line.text) {
      let text = self.line.take();
      // the names of a pasted /kickfollows line are never written to the sent file
      if let (Some(text), Local::KickFollows(_)) = (text, &cmd) {
        self.line.keep_off_disk(&text);
      }
      self.local(cmd);
    } else if let Some(cmd) = chan::command(&self.line.text) {
      self.line.take();
      self.chan_cmd(cmd);
    } else if let Some(cmd) = crate::model::filtercmd::command(&self.line.text) {
      self.line.take();
      self.filter_cmd(cmd);
    } else if let Some(cmd) = crate::model::notes::command(&self.line.text) {
      self.line.take();
      self.note_cmd(cmd);
    } else if let Some(cmd) = crate::model::modes::command(&self.line.text) {
      self.line.take();
      self.modes_slash(cmd);
    } else if let Some(cmd) = crate::model::modsuite::command(&self.line.text) {
      self.line.take();
      self.suite_slash(cmd);
    } else if let Some(cmd) = crate::model::chantools::command(&self.line.text) {
      self.line.take();
      self.chan_tools_slash(cmd);
    } else if let Some(cmd) = crate::model::modcmd::command(&self.line.text) {
      self.line.take();
      self.mod_slash(cmd);
    } else if let Some(cmd) = crate::model::postcmd::command(&self.line.text) {
      self.line.take();
      self.post_slash(cmd);
    } else if let Some(cmd) = crate::model::sitecmd::command(&self.line.text) {
      self.line.take();
      self.site_slash(cmd);
    } else {
      // whisper's come after (they are not asked here), so a name of yours never shadows /w
      return whisper::command(&self.line.text).is_none() && self.ucmd_send();
    }
    true
  }

  // a command's line, as the / list shows it: `/ban <user> [reason] — what it does`
  fn help_of(&mut self, of: &str) {
    if let Some(c) = slash::all().into_iter().find(|c| c.name == of) {
      self.say(format!("{} {} — {}", c.name, c.args, t(c.desc)).replace("  ", " "));
    }
  }

  // how a command is used, said when it was typed wrong
  pub(super) fn usage_of(&mut self, name: &str) {
    let args = slash::all().into_iter().find(|c| c.name == name).map_or("", |c| c.args);
    self.say(f("app.input.usage", &[("cmd", name), ("args", args)]).trim_end().to_owned());
  }

  // `//x` says `/x`: the one way to start a line with a slash, never a command
  fn escaped(&self) -> bool {
    slash::escaped(&self.line.text)
  }

  pub(super) fn send(&mut self) {
    if self.logs_shown().is_some() {
      return self.say(t("app.input.reading_logs"));
    }
    if self.replay_shown().is_some() && slash::word(&self.line.text).is_none() {
      return self.say(t("app.vod.reading"));
    }
    if self.edit.is_some() {
      return self.edit_send();
    }
    // however the box got here, a whisper reply is never a line in another tab
    if self.kind() != Kind::Whispers {
      self.line.leave_whispers();
    }
    self.faces();
    if !self.escaped() {
      if self.ours() {
        return self.after_send();
      }
      if let Some(cmd) = whisper::command(&self.line.text) {
        self.whisper.picks = std::mem::take(&mut self.line.picks);
        if let Some(text) = self.line.take() {
          self.line.keep_off_disk(&text);
        }
        self.whisper_slash(cmd);
        self.whisper.picks = Default::default();
        return self.after_send();
      }
      // a `/word` no parser took is never a line anywhere: the box keeps it and one line says so. `/me` is a
      // line's own form, and only a room has one
      if let Some(word) = slash::word(&self.line.text) {
        // a listed command that took no parser was typed with words it does not know: its usage line, and it stays
        let listed = format!("/{}", word.to_ascii_lowercase());
        if !slash::is_me(word) {
          if slash::all().iter().any(|c| c.name == listed) {
            return self.usage_of(&listed);
          }
          return self.say(t("app.input.unknown_command"));
        }
        if self.kind() != Kind::Chat || self.feedish() {
          return self.say(t("app.input.me_in_room"));
        }
        // a bare /me is no action: it would reach the room as the text "/me"
        if self.line.text.trim().len() == word.len() + 1 {
          return self.usage_of("/me");
        }
      }
    }
    if self.feedish() && !self.line.text.trim().is_empty() {
      self.feed_post();
      return self.after_send();
    }
    if self.kind() == Kind::Whispers {
      self.whisper.picks = std::mem::take(&mut self.line.picks);
      if let Some(text) = self.line.take() {
        self.line.keep_to_whispers(&text);
        self.reply_whisper(slash::said(&text).into_owned());
      }
      self.whisper.picks = Default::default();
      return self.after_send();
    }
    if self.kind() == Kind::Mentions {
      return self.say(t("app.input.mentions_readonly"));
    }
    let legs: Vec<(Platform, Box<str>)> = self.legs().into_iter().map(|(p, k)| (p, k.into())).collect();
    if legs.is_empty() {
      return;
    }
    // the feed of a reply this send doesn't reach: your account isn't on it, so the line goes to the feeds it can as
    // a plain line with the author's @name, and a line says where it went
    let aside = self.reply.as_ref().map(|r| r.platform).filter(|p| {
      self.tabs.get(self.active).is_some_and(|t| t.sources.iter().any(|s| s.0 == *p))
        && !legs.iter().any(|(l, _)| l == p)
    });
    // a timeout has an end we know: say how long instead of sending a line that is sure to bounce. the feeds
    // that aren't timed out still get it, and the ones skipped are named (all of them: the words stay)
    let now = super::now_ms();
    let (open, shut): (Vec<_>, Vec<_>) =
      legs.into_iter().partition(|(p, k)| !self.can_send() || !self.locks.get(*p, k, now).is_some_and(|l| l.blocks()));
    // a youtube feed that isn't live has no chat to take the line (the ext sends there only while live): in a
    // merged send it is left out quietly instead of a "not live" line under every message. sent to alone, it
    // still goes, so the reason shows
    let mut open = open;
    if open.len() > 1 && open.iter().any(|(p, k)| *p != Platform::Youtube || self.live.has(*p, k)) {
      open.retain(|(p, k)| *p != Platform::Youtube || self.live.has(*p, k));
    }
    // a feed your account isn't on can't take the line: in a merged send it is left out, as the site's composer
    // does, instead of a "not sent to kick" line under every message (the box already names the feed to link).
    // sent to alone, it still goes, so the reason shows
    if let Some(me) = &self.me
      && open.len() > 1
      && open.iter().any(|(p, _)| me.name_on(*p).is_some())
    {
      open.retain(|(p, _)| me.name_on(*p).is_some());
    }
    if open.is_empty() {
      let (p, k) = &shut[0];
      if let Some(l) = self.locks.get(*p, k, now) {
        self.say(l.text(now));
      }
      return;
    }
    // the network part crashed: a line sent now goes nowhere, so it stays in the box
    if !self.net.alive() {
      return self.say(t("app.input.net_down"));
    }
    // the picks belong to this message: they leave the box with it
    let picked = std::mem::take(&mut self.line.picks);
    if let Some(text) = self.line.take() {
      // a copy picked on purpose comes back with the line when it is recalled
      let chosen = self.chosen(&text, &picked);
      self.line.keep(&text, chosen);
      // `typed` is what comes back to the box if the line fails; the line itself is what it says
      let typed = text.clone();
      let text = slash::said(&text).into_owned();
      for (p, k) in &shut {
        if let Some(l) = self.locks.get(*p, k, now) {
          let why = l.text(now);
          self.say(f("app.input.skipped", &[("platform", p.name()), ("why", &why)]));
        }
      }
      let reply = self.reply.take();
      if let Some(v) = self.view() {
        v.deselect();
      }
      let text = crate::model::emoji::convert(&text).into_owned();
      let (text, reply) = match (aside, reply) {
        (Some(p), Some(r)) => {
          let went: Vec<Platform> = open.iter().map(|(l, _)| *l).collect();
          let to = went.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ");
          self.say(f("app.sendto.skipped", &[("to", &to), ("platform", p.name())]));
          (crate::model::sendto::mention_text(&text, &r.nick, &went), None)
        }
        (_, r) => (text, r),
      };
      // a word of yours goes as its picture's own name; the line's other pictures ride its ticket
      let (text, yours) = self.ship_text(text, &picked);
      let picks = self.ship_picks(&text, &picked);
      // one id for the line's every leg and its origin tag
      let send = format!("hsc-{}", super::now_ms());
      self.solo = match open.as_slice() {
        [(p, c)] => {
          let picks = picked.clone();
          Some(super::sendto::Solo { send: send.as_str().into(), platform: *p, chan: c.clone(), typed, picks })
        }
        _ => None,
      };
      // the tag first: heatsync tells your other devices the line is yours, and registers it for its own witness,
      // before either platform's echo can come back
      self.mint_ticket(&open, &text, &picked, &yours, &send);
      self.tell_origin(&open, &text, &send, &picks);
      // the room is told the picks before either leg goes, and the echo of this line wears them: your own row
      // draws what you picked from the send itself, not from a round trip through the room
      let own = self.own_picks(&text, &picked, &picks);
      let ahead = picks.clone();
      self.vouch(&open, picks);
      self.fan_out(&open, &text, reply, &send, &picked, &ahead);
      self.origins.picks_for(&send, own);
      if let Some(v) = self.view() {
        v.scroll_to_bottom();
      }
      self.after_send();
    }
  }
}
