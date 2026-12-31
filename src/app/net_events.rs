// what the net hands the app: chat lines and relay frames land in their tabs, and every NetEvent has its answer here

use super::tabs::spec_of;
use super::{App, FLOOD_TAB, Tab};
use crate::cosmetics::id::PaintId;
use crate::emotes::Leg;
use crate::i18n::{f, t};
use crate::model::message::{Message, Platform, flag};
use crate::model::origin::RACE_MS;
use crate::model::runs::Penalty;
use crate::model::settings::Counter;
use crate::model::whisper;
use crate::net::hs_ws::Cmd as HsCmd;
use crate::net::irc::Chat;
use crate::net::{Cmd, NetEvent};
use crate::ui::chat_view::ChatView;
use crate::ui::theme;
use crate::util::time::now_ms;
use std::time::{Duration, Instant};

// whether a copy of a send from `(fp, fr)` was drawn in a tab that also carries `(p, key)` and shows `fp`: only then
// is a line of yours from `(p, key)` a copy of it. a line another device sent to twitch and kick reaches a twitch tab
// and a kick tab apart, and a copy drawn in one is nothing the other has; a tab hiding youtube draws no youtube copy
pub(super) fn drawn_with<'a>(tabs: &'a [Tab], p: Platform, key: &'a str) -> impl Fn(Platform, &str) -> bool + 'a {
  move |fp, fr| {
    tabs.iter().any(|t| {
      t.sources.iter().any(|s| s.0 == p && *s.1 == *key)
        && t.sources.iter().any(|s| s.0 == fp && *s.1 == *fr)
        && !t.view.hides_platform(fp)
    })
  }
}

// your twitch id goes to 7tv (to find your 7tv user, for your own paint and badge) only while 7tv paints +
// badges are on: with them off there is nothing to look up, so nothing leaves (docs/PRIVACY.md)
pub(super) fn seventv_id(twitch_id: Option<u64>, paints: bool) -> Option<u64> {
  twitch_id.filter(|_| paints)
}

// a vouch that lands after its line reaches back this far for it: the line and the vouch leave the sender
// together, so one that old is some earlier line's word, typed by hand
const LATE_PICK_MS: i64 = 15_000;

impl App {
  // a line just arrived: the picks its sender's app vouched for it, when they got here first
  fn take_picks(&mut self, m: &mut Message) {
    if !m.kind.said() || m.login.is_empty() {
      return;
    }
    let picks = self.vouches.take(&m.login, &m.body);
    if !picks.is_empty() {
      crate::heatsync::vouches::merge(&mut m.extra().picks, picks);
    }
  }

  pub(super) fn pace_next(&mut self) {
    let now = now_ms();
    self.pace_due = self.pacer.next().map(|t| Instant::now() + Duration::from_millis((t - now).max(0) as u64));
  }

  pub(super) fn pace_tick(&mut self) {
    for (key, msgs) in self.pacer.due(now_ms()) {
      self.relay_show(Platform::Youtube, &key, msgs, false);
    }
    self.pace_next();
  }

  // a chat message landed in tab `i`: its counter moves (the bar repaints when the number shown does)
  pub(super) fn bump_count(&mut self, i: usize) {
    let active = i == self.active;
    self.tabs[i].count.bump(active, now_ms() / 1000);
    match self.set.tab_counter {
      Counter::Unread if !active => self.bar_dirty = true,
      Counter::Heat if self.heat_due.is_none() => self.bar_dirty = true,
      _ => {}
    }
  }

  pub(super) fn on_relay(&mut self, p: Platform, key: &str, mut msgs: Vec<Message>, history: bool) {
    if p == Platform::Kick && !history {
      self.kick_role_seen(key, &msgs);
    }
    if p == Platform::Youtube && !history {
      self.yt_role_seen(key, &msgs);
    }
    // a line of yours from another device waits a moment for heatsync's word on it (own_wait.rs). before anything
    // that counts a line (delivered, the fold) so it is counted once, when it is let go
    if !history {
      // a ticketed line waits a moment for its pictures (tickets.rs)
      let (wait, rest): (Vec<_>, Vec<_>) = msgs.into_iter().partition(|m| self.ticket_wait(m));
      for m in wait {
        self.park_ticket(p, key, m);
      }
      msgs = rest;
      let (wait, rest): (Vec<_>, Vec<_>) = msgs.into_iter().partition(|m| self.waits_for_origin(p, key, m));
      msgs = rest;
      for m in wait {
        self.park_own(p, key, m);
      }
      if msgs.is_empty() {
        return;
      }
    }
    // a line the feed hands over again is not a new row
    if !history {
      let mut late = Vec::new();
      msgs.retain(|m| {
        if !m.kind.said() || self.delivered.first(p, &m.id) {
          return true;
        }
        if self.delivered.late(p, &m.id) {
          late.push(m.clone());
        }
        false
      });
      for m in late {
        self.late_ping(p, key, m);
      }
    }
    // your own line sent to several feeds comes back from each: one shows, the other feeds' copies fold into it
    if !history {
      let (sent, mine, tabs) = (&mut self.sentfold, &self.mentions, &self.tabs);
      let now = now_ms();
      let mut gone = Vec::new();
      msgs.retain(|m| {
        let folds = m.kind.said() && mine.mine(m) && sent.folds(now, p, key, &m.body, drawn_with(tabs, p, key));
        if folds {
          gone.push(m.clone());
        }
        !folds
      });
      for m in &gone {
        self.legs_joined(p, key, m);
      }
    }
    for m in &mut msgs {
      if history {
        m.flags |= flag::HISTORY;
      }
      self.res.chatters.heard(m);
      if history {
        self.ticket_cold(m);
      } else {
        self.take_picks(m);
        self.ticket_picks(m);
      }
      self.scan_mention(p, key, m);
      m.stamp_feed(key);
      self.hs_origin(p, key, m);
      self.leg_echo(p, key, m);
    }
    // youtube's batches drip out at their real pace (model::pace); the rest waits for pace_due
    // a refusal of your own send is not chat: it shows at once, never queued behind the room's pace
    if p == Platform::Youtube && !history {
      let (now, chat): (Vec<_>, Vec<_>) = msgs.into_iter().partition(Message::is_refusal);
      msgs = now;
      msgs.extend(self.pacer.push(key, chat, now_ms()));
      self.pace_next();
    }
    // a send to twitch and another feed whose first echo is not twitch's: the row stands for the twitch leg already, so
    // it reads its words in the twitch room from its first frame (the fold would lend it later, and the word would be
    // plain text until then)
    let born: Vec<Message> = if history || p == Platform::Twitch {
      Vec::new()
    } else {
      let (me, o) = (&self.mentions, &self.origins);
      msgs
        .iter()
        .filter(|m| {
          m.kind.said() && me.mine(m) && o.fan_of(m.ts, &m.body, m.reply_to.is_some()).contains(&Platform::Twitch)
        })
        .cloned()
        .collect()
    };
    self.relay_show(p, key, msgs, history);
    self.lend_born(p, key, &born);
  }

  // `born`: lines of a send to twitch that another feed's echo is drawing first. only the tabs that have a twitch feed
  // (the others never get its copy, as `lend_twitch_room`)
  fn lend_born(&mut self, p: Platform, key: &str, born: &[Message]) {
    let mut any = false;
    for i in self.tabs_with(p, key) {
      if !self.tabs[i].sources.iter().any(|s| s.0 == Platform::Twitch) {
        continue;
      }
      for v in self.tabs[i].views() {
        for m in born {
          any |= v.lend_twitch(|r| r.platform == p && r.id == m.id);
        }
      }
    }
    if any {
      self.wake();
    }
  }

  // your own line, sent from here: the picks it carried, and [H] when it went to two or more chats. anyone's line
  // heatsync names by its id: the send it is a copy of (a second leg folding into it makes it [H]), or its picture
  pub(super) fn hs_origin(&self, p: Platform, key: &str, m: &mut Message) {
    if !m.kind.said() {
      return;
    }
    if self.mentions.mine(m) && self.origins.sent(m.ts, &m.body, m.reply_to.is_some()) {
      let fan = self.origins.fan_of(m.ts, &m.body, m.reply_to.is_some()).to_vec();
      if !fan.is_empty() {
        let x = m.extra();
        x.multi = true;
        x.legs = fan.into();
      }
      // what you picked in a line you sent from here is on its echo from the first frame
      let picks = self.origins.picks_of(m.ts, &m.body, m.reply_to.is_some());
      if !picks.is_empty() {
        crate::heatsync::vouches::merge(&mut m.extra().picks, picks.to_vec());
      }
    }
    if !m.id.is_empty()
      && let Some(sid) = self.heat.get(p, key, &m.id)
    {
      // the send it is a copy of; and [H] at once when the server said it went to two or more chats, even in a
      // tab that reads one of them
      if !sid.is_empty() {
        m.extra().send = sid.into();
      }
      self.heat.mark_line(p, key, m);
    }
    // a gif-keyboard line whose picture was named before the line came is born with it
    if p == Platform::Twitch
      && !m.id.is_empty()
      && let Some(pic) = self.gif_lines.get(&m.id)
    {
      m.extra().gif = Some(pic.clone().into());
    }
    self.born_with_picks(p, key, m);
  }

  // your own twitch line came back with its real id: heatsync is told which send it was (the server's witness of
  // our tag can miss, and every other device folds this line with its kick leg only by that id). before a fold can
  // drop it: the copy that folds is still the one whose id this is
  fn file_own_twitch(&mut self, ch: &str, m: &Message) {
    if !m.kind.said() || m.id.is_empty() || !self.mentions.mine(m) {
      return;
    }
    if let Some(send) = self.origins.send_of(m.ts, &m.body, m.reply_to.is_some()) {
      self.net.send(Cmd::Filed(ch.into(), m.id.clone(), send.into()));
    }
  }

  // one of your twitch lines in a room: the look (badges, colour) your kick and youtube lines there wear. lines
  // already drawn are laid out again when it changed
  pub(super) fn note_own(&mut self, room: &str, m: &Message) {
    if m.kind.said() && self.mentions.mine(m) && self.res.own.note(room, m) {
      self.tabs.iter_mut().flat_map(Tab::views).for_each(|v| v.touch_own());
      self.wake();
    }
  }

  // your twitch echo folded into the copy of the send another feed's echo already put on screen: that row stands
  // for both legs, so it reads its words in the twitch room (emotes::resolve room_platform). only the tabs that
  // have this twitch feed: a tab with no twitch leg never had the copy, and draws its row as its own platform's
  fn lend_twitch_room(&mut self, ch: &str, twitch: &Message) {
    use crate::model::origin::same_words;
    let me = &self.mentions;
    let mut any = false;
    for i in self.tabs_with(Platform::Twitch, ch) {
      for v in self.tabs[i].views() {
        any |= v.lend_twitch(|m| {
          m.kind.said() && me.mine(m) && (m.ts - twitch.ts).abs() < RACE_MS && same_words(&twitch.body, &m.body)
        });
      }
    }
    if any {
      self.wake();
    }
  }

  // a copy of your send from `p` folded away into the row another feed already drew: that row stands for two legs
  // of one send now, and wears [H]. only the tabs that carry this feed, as the fold itself (`drawn_with`)
  pub(super) fn legs_joined(&mut self, p: Platform, key: &str, copy: &Message) {
    use crate::model::origin::same_words;
    let me = &self.mentions;
    let mut any = false;
    for i in self.tabs_with(p, key) {
      for v in self.tabs[i].views() {
        any |= v.mark_legs(p, |m| {
          m.platform != p
            && m.kind.said()
            && me.mine(m)
            && (m.ts - copy.ts).abs() < crate::model::sentfold::WINDOW_MS
            && same_words(&copy.body, &m.body)
        });
      }
    }
    if any {
      self.wake();
    }
  }

  // heatsync names the picture of a gif-keyboard line: kept for the line that has not come, and put on the row
  // already here, which draws it where its caption was
  fn on_gif(&mut self, f: crate::model::chatgif::Frame) {
    self.gif_lines.note(&f.id, f.pic.clone());
    let mut any = false;
    for v in self.tabs.iter_mut().flat_map(Tab::views) {
      any |= v.set_gif(&f.id, &f.pic);
    }
    if any {
      self.wake();
    }
  }

  // the socket came back: every open room's origins are read again, each room once
  fn reseed_origins(&mut self) {
    let mut rooms: Vec<(Platform, Box<str>)> = Vec::new();
    for s in self.tabs.iter().flat_map(|t| t.sources.iter()) {
      if !rooms.contains(s) && rooms.len() < 50 {
        rooms.push(s.clone());
      }
    }
    for (p, k) in rooms {
      self.net.send(Cmd::Seed(p, k));
    }
  }

  // the room's seed or a push: the lines already on screen join their send (a second leg folding in makes the row
  // [H]), and one the server says went to two or more chats flips at once; later lines are born so
  pub(super) fn on_hs_origin(&mut self, p: Platform, key: &str, ids: Vec<crate::model::hsorigin::Named>) {
    let mut set = std::collections::HashMap::with_capacity(ids.len());
    for (id, sid, legs, chats) in ids {
      self.heat.note(p, key, &id, &sid, legs, chats);
      if !sid.is_empty() {
        self.pending.filed(p, key, &sid);
      }
      // what the map holds now: a re-announce with a lower number than an earlier one changes nothing
      set.insert(id.clone(), (sid, self.heat.legs(p, key, &id), self.heat.chats(p, key, &id)));
    }
    let named: Vec<(Box<str>, Box<str>)> = set.iter().map(|(i, (s, ..))| (i.clone(), s.clone())).collect();
    let mut any = false;
    for v in self.tabs.iter_mut().flat_map(Tab::views) {
      any |= v.flip_origin(p, &set);
    }
    self.own_wait_ids(p, key, &named);
    if any {
      self.wake();
    }
  }

  // heatsync.org says you sent this: remember it, and which feed's echo already landed. the line says nothing of how
  // many chats it went to, so no row wears [H] for it: a second feed's copy folding in does (`legs_joined`)
  fn on_origin(&mut self, text: Box<str>) {
    let now = now_ms();
    let me = &self.mentions;
    // the feed whose echo already landed (the site's send can go to several feeds, ext retroFoldOwnEchoes), and
    // the room it landed in
    let landed: std::cell::RefCell<Option<(Platform, Box<str>)>> = Default::default();
    for t in self.tabs.iter_mut() {
      let sources = t.sources.clone();
      for v in t.views() {
        v.recent_any(|m| {
          let hit = m.kind.said() && now - m.ts < RACE_MS && me.mine(m) && {
            let body = m.body.trim();
            body == text.trim() || (m.reply_to.is_some() && crate::model::origin::unreply(body) == Some(text.trim()))
          };
          if hit && let Some((_, room)) = sources.iter().find(|s| s.0 == m.platform) {
            *landed.borrow_mut() = Some((m.platform, room.clone()));
          }
          hit
        });
      }
    }
    // the other feeds' copies of this one send fold into the line already shown (model::sentfold)
    self.sentfold.track(now, &text, false);
    if let Some((p, room)) = landed.into_inner() {
      let tabs = &self.tabs;
      self.sentfold.folds(now, p, &room, &text, drawn_with(tabs, p, &room));
    }
    self.origins.note(now, text.clone());
    self.own_wait_words(&text);
  }

  // lines for every tab carrying that channel: history at the top, live at the bottom
  pub(super) fn relay_show(&mut self, p: Platform, key: &str, msgs: Vec<Message>, history: bool) {
    if msgs.is_empty() {
      return;
    }
    if !history {
      for m in &msgs {
        self.logs_live(p, key, m);
        self.chatlog.log(p, key, m);
      }
    }
    for i in self.tabs_with(p, key) {
      // a tab that reads several channels of this platform numbers each line with the one it came from
      let several = self.tabs[i].sources.iter().filter(|s| s.0 == p).count() > 1;
      let stamped: Vec<Message> = if several {
        let t = &self.tabs[i];
        msgs
          .iter()
          .cloned()
          .map(|mut m| {
            t.stamp(p, key, &mut m);
            m
          })
          .collect()
      } else {
        Vec::new()
      };
      let msgs = if several { &stamped } else { &msgs };
      let v = self.tabs[i].chat();
      if history {
        v.prepend(msgs.clone());
        if i == self.active {
          self.wake();
        }
      } else {
        for m in msgs {
          v.push(m.clone());
        }
        // lines of a platform this tab hides still count for the stream's stats, but move nothing else
        let mut loud = false;
        for m in msgs {
          self.tally(i, key, m);
          if !self.plat_quiet(i, m) {
            loud = true;
            self.bump_count(i);
          }
          self.chain_live(i, m);
        }
        if loud {
          self.touched(i);
        }
      }
    }
  }

  // each tab's chat key draws on its kick channel's emotes and sub art, rebuilt from the tabs whenever a
  // tab's kick leg or a kick channel's sets change
  pub(super) fn route_kick(&mut self) {
    // the tab's own kick channel draws in the tab's room, each extra kick channel in its own
    fn kick(t: &Tab) -> impl Iterator<Item = (&str, &str)> {
      (0..t.sources.len()).filter(|&i| t.sources[i].0 == Platform::Kick).map(|i| (t.room_of(i), &*t.sources[i].1))
    }
    self.res.emotes.route_kick(self.tabs.iter().flat_map(kick));
    self.res.badges.route_kick(self.tabs.iter().flat_map(kick));
  }

  // the tabs changed: each chat key draws on its tabs' channels again
  pub(super) fn route(&mut self) {
    self.route_kick();
    self.route_youtube();
    let (new, gone) = self.res.emotes.route_owner(self.tabs.iter().flat_map(super::tabs::rooms));
    for l in gone {
      self.net.send(Cmd::LegEmotes(l.clone(), false));
      self.net.send(Cmd::Owner(l, false));
    }
    for l in new {
      self.net.send(Cmd::LegEmotes(l.clone(), true));
      self.net.send(Cmd::Owner(l, true));
    }
  }

  // an account's emotes changed: a tab that is its channel reads the streamer's set again. a twitch
  // account is known by its id, which the room told us; kick and youtube by the names the server sent
  fn owner_stale(&mut self, ids: &[u64], chans: Vec<Leg>) {
    let twitch = self.rooms.iter().filter(|r| r.1.parse().is_ok_and(|id: u64| ids.contains(&id)));
    let mut legs: Vec<Leg> = twitch.map(|r| (Platform::Twitch, r.0.clone())).collect();
    for (p, name) in chans {
      legs.extend(self.res.emotes.legs_named(p, &name));
    }
    for l in legs {
      self.net.send(Cmd::Owner(l, true));
    }
  }

  pub(super) fn on_links(&mut self, tab: &str, kick: Option<Box<str>>, yt: Option<(Box<str>, Option<Box<str>>)>) {
    let Some(i) = self.tabs_with(Platform::Twitch, tab).first().copied() else { return };
    // a feed the tab already has is the tab's own: never a second kick leg, never one swapped under you
    let has = |p: Platform| self.tabs[i].sources.iter().any(|s| s.0 == p);
    let (kick, yt) = (kick.filter(|_| !has(Platform::Kick)), yt.filter(|_| !has(Platform::Youtube)));
    // a chat taken out of the tab on purpose (on any device) is never filled back in
    let off = self.tabsync.legs_off(&spec_of(&self.tabs[i]));
    let (kick, yt) =
      (kick.filter(|_| !off.iter().any(|l| l == "kick")), yt.filter(|_| !off.iter().any(|l| l == "youtube")));
    if kick.is_none() && yt.is_none() {
      return;
    }
    let mut add = Vec::new();
    if let Some(slug) = kick {
      self.net.send(Cmd::Hs(HsCmd::Join(Platform::Kick, slug.clone())));
      self.net.send(Cmd::Backfill(Platform::Kick, slug.clone(), slug.clone()));
      add.push((Platform::Kick, slug));
    }
    if let Some((handle, ucid)) = yt {
      self.net.send(Cmd::Hs(HsCmd::YtSub(handle.clone())));
      if let Some(uc) = ucid {
        self.net.send(Cmd::Backfill(Platform::Youtube, handle.clone(), uc));
      }
      add.push((Platform::Youtube, handle));
    }
    let t = &mut self.tabs[i];
    t.sources.extend(add);
    let (tags, saved) = (t.sources.len() > 1, !t.temp);
    // the legs are the tab's now: saved and synced, so the edit form shows them and taking one off sticks
    if saved {
      self.save_tabs();
    }
    self.route();
    self.live_soon();
    let t = &mut self.tabs[i];
    let v = t.chat();
    v.tags = tags;
    v.relayout();
    self.input_dirty = true;
    if i == self.active {
      self.wake();
    }
  }

  pub(super) fn on_chat(&mut self, ch: &str, ev: Chat) {
    let ev = match ev {
      // an unban: their ban grey lifts, the notice shows as any other
      Chat::Unban(login, m) => {
        for i in self.tabs_with(Platform::Twitch, ch) {
          self.tabs[i].chat().lift_ban(Platform::Twitch, &login);
        }
        Chat::Msg(m)
      }
      Chat::Msg(m) if ch != FLOOD_TAB && self.ticket_wait(&m) => {
        self.own_trace("socket", ch, &m, "held for its emote ticket");
        self.park_ticket(Platform::Twitch, ch, m);
        return;
      }
      Chat::Msg(m) if ch != FLOOD_TAB && self.waits_for_origin(Platform::Twitch, ch, &m) => {
        self.own_trace("socket", ch, &m, "held for heatsync's word");
        self.park_own(Platform::Twitch, ch, m);
        return;
      }
      Chat::Msg(mut m) if ch != FLOOD_TAB => {
        if m.kind.said() && !self.delivered.first(Platform::Twitch, &m.id) {
          self.own_trace("socket", ch, &m, "dropped: this id was delivered already");
          // the catch-up or the archive drew this line first: the row is there, the ping it earns is not
          if self.delivered.late(Platform::Twitch, &m.id) {
            self.late_ping(Platform::Twitch, ch, m);
          }
          return;
        }
        self.leg_echo(Platform::Twitch, ch, &m);
        // your own row has no emote positions: it takes the ones twitch will mark, now, so they outlast the sets
        crate::emotes::resolve::place_own(&self.res.emotes, ch, &mut m);
        // before a fold can drop it: the copy that folds is the one that knows your badges
        self.note_own(ch, &m);
        self.file_own_twitch(ch, &m);
        if self.echo_folded(Platform::Twitch, ch, &m) {
          self.own_trace("socket", ch, &m, "dropped: folded into another feed's copy of a send");
          self.legs_joined(Platform::Twitch, ch, &m);
          self.lend_twitch_room(ch, &m);
          return;
        }
        if self.res.chatters.heard(&m) {
          for v in self.tabs.iter_mut().flat_map(Tab::views) {
            v.adopt_id(&m.login, &m.user_id);
          }
        }
        if let Some(refs) = self.late_refs.take(ch, &m.id) {
          crate::net::relay::merge_hs(&mut m.hs, &refs);
        }
        self.take_picks(&mut m);
        self.ticket_picks(&mut m);
        self.ask_cheers(ch, &m);
        self.scan_mention(Platform::Twitch, ch, &mut m);
        self.hs_origin(Platform::Twitch, ch, &mut m);
        self.logs_live(Platform::Twitch, ch, &m);
        self.chatlog.log(Platform::Twitch, ch, &m);
        Chat::Msg(m)
      }
      ev => ev,
    };
    let i = if ch == FLOOD_TAB {
      self.tabs.iter().position(|t| &*t.name == FLOOD_TAB)
    } else {
      self.tabs_with(Platform::Twitch, ch).first().copied()
    };
    let Some(i) = i else {
      if let Chat::Msg(m) = &ev {
        self.own_trace("socket", ch, m, "dropped: no tab carries this room");
      }
      return;
    };
    if let Chat::Msg(m) = &ev {
      self.tally(i, ch, m);
    }
    let tab = self.tabs[i].chat();
    match ev {
      Chat::Msg(m) => {
        let live = self.chain.is_some().then(|| m.clone());
        let quiet = self.plat_quiet(i, &m);
        self.own_trace("socket", ch, &m, format_args!("drawn in tab {i}{}", if quiet { " (quiet)" } else { "" }));
        self.tabs[i].chat().push(m);
        if quiet {
          return;
        }
        self.bump_count(i);
        if let Some(m) = live {
          self.chain_live(i, &m);
        }
      }
      Chat::ClearMsg(id, login) => {
        let held = tab.sender_of(&id);
        tab.clear_msg(&id);
        if let Some(who) = held {
          let row = removed(Platform::Twitch, Removed::Line(&who));
          self.chatlog.log(Platform::Twitch, ch, &row);
          tab.push(row);
        }
        let said = if login.is_empty() {
          t("app.net.deleted_a_message").to_owned()
        } else {
          f("app.net.deleted_message_of", &[("login", &login)])
        };
        self.mod_log(Platform::Twitch, ch, said);
      }
      Chat::ClearUser { login, secs } => {
        tab.clear_user(Platform::Twitch, &login);
        let row = removed(Platform::Twitch, Removed::User(&login, Penalty::from_secs(secs), ""));
        self.mod_log(Platform::Twitch, ch, row.body.to_string());
        self.chatlog.log(Platform::Twitch, ch, &row);
        let fold = self.set.collapse_timeouts;
        self.tabs[i].chat().push_act(row, fold);
        self.lock_clearchat(ch, &login, secs);
      }
      Chat::ClearAll => {
        let row = removed(Platform::Twitch, Removed::All);
        self.chatlog.log(Platform::Twitch, ch, &row);
        tab.push(row);
      }
      Chat::Room { id, modes } => {
        self.modes_seen(ch, modes);
        if self.res.rooms.seat(&id, ch) {
          for v in self.tabs.iter_mut().flat_map(Tab::views) {
            v.touch_shared(&id);
          }
        }
        if !self.rooms.iter().any(|r| *r.0 == *ch) {
          self.rooms.push((ch.into(), id.clone()));
          self.net.send(Cmd::Room(ch.into(), id));
          self.sync_personal();
          self.held_sweep();
          self.modwatch_sweep();
        }
        return;
      }
      Chat::Mod(on) => return self.on_mod_state(ch, on),
      Chat::Lock(c) => return self.lock_told(Platform::Twitch, ch, Some(c)),
      Chat::Sent => return self.lock_told(Platform::Twitch, ch, None),
      Chat::Unban(..) => return,
    }
    self.touched(i);
  }

  // every net event lands here; the window handler and the headless live probe share it
  pub(super) fn on_net(&mut self, ev: NetEvent) {
    // what an emote set brings is what an open tab cycle could have offered
    let sets = matches!(
      ev,
      NetEvent::Emotes(..)
        | NetEvent::EmoteFlags(..)
        | NetEvent::GlobalEmoteFlags(..)
        | NetEvent::LegEmotes(..)
        | NetEvent::OwnerEmotes(..)
        | NetEvent::KickEmotes(..)
        | NetEvent::SubEmotes(..)
        | NetEvent::TwitchSubEmotes(..)
        | NetEvent::FollowerEmotes { .. }
        | NetEvent::Senders(..)
        | NetEvent::Personal(..)
        | NetEvent::Favorites(..)
        | NetEvent::Inventory { .. }
    );
    self.on_net_event(ev);
    if sets {
      self.sets_landed();
    }
  }

  fn on_net_event(&mut self, ev: NetEvent) {
    match ev {
      NetEvent::Chat(ch, c) => self.on_chat(&ch, c),
      NetEvent::Backfill(ch, events) => self.on_backfill(ch, events),
      NetEvent::ModDone(d) => self.on_mod_done(*d),
      NetEvent::Clip { login, res } => self.on_clip(&login, res),
      NetEvent::NukeDone(d) => self.on_nuke_done(*d),
      NetEvent::PinDone(d) => self.on_pin_done(*d),
      NetEvent::Card { platform, login, res } => self.on_card(platform, &login, res),
      NetEvent::Pronouns(uid, res) => self.on_pronouns(uid, res),
      NetEvent::Held(h) => self.on_held(*h),
      NetEvent::HeldEnd { chan, id, end } => self.on_held_end(chan, id, end),
      NetEvent::HeldWatched { chan, res } => self.on_held_watched(chan, res),
      NetEvent::HeldActed { chan, id, allow, res } => self.on_held_acted(chan, id, allow, res),
      NetEvent::Blocked { room, res } => self.on_blocked(room, res),
      // an answer that outlived its login must not show the next one
      // (signed out the list is read for the follows kept on this device, so its answer is kept while any are)
      NetEvent::Following(_) if self.me.is_none() && self.local_follows.is_empty() => {}
      NetEvent::FollowCount(_) | NetEvent::FollowSnapshot(_) | NetEvent::FollowChange(_) if self.me.is_none() => {}
      NetEvent::FollowCount(n) => self.following.count = n,
      NetEvent::Following(res) => self.on_following(res),
      // the feed's import is waiting on twitch: the answer is its own, not the /import screen's
      NetEvent::Import(res) if self.me.is_none() && self.feed.import.reading() => self.on_feed_import(res),
      NetEvent::HsPeople { found, whole } => self.on_hs_people(found, whole),
      NetEvent::Import(_) if self.me.is_none() && self.sendas.on(Platform::Twitch).is_none() => {}
      NetEvent::Import(res) => self.on_import(res),
      NetEvent::DeviceAsk { platform, ok } => self.on_device_ask(platform, ok),
      NetEvent::LiveDots { twitch, kick, youtube, facts } => self.on_live_dots(
        [
          (Platform::Twitch, twitch.0, twitch.1),
          (Platform::Kick, kick.0, kick.1),
          (Platform::Youtube, youtube.0, youtube.1),
        ],
        facts,
      ),
      NetEvent::FollowSnapshot(rows) => self.on_follow_snapshot(rows),
      NetEvent::FollowChange(c) => self.on_follow_change(c),
      NetEvent::FollowRows(on) => self.rows_twitch = on,
      NetEvent::NeedsMore => self.ask_older_login(),
      NetEvent::DeviceWhispers(d) => self.on_device_whispers(d),
      NetEvent::ModesDone { chan, set, res } => self.on_modes_done(chan, set, res),
      NetEvent::TabCard(p, key, info) => self.on_tab_card(p, &key, info),
      NetEvent::StreamInfo { chan, info } => self.on_stream_info(chan, info),
      NetEvent::KickLeg { slug, streamer } => self.on_kick_leg(&slug, streamer),
      NetEvent::Pred { chan, res } => self.on_pred(chan, res),
      NetEvent::Suite { chan, cmd, res } => self.on_suite(chan, cmd, res),
      NetEvent::Chan { chan, cmd, res } => self.on_chan_tools(chan, cmd, res),
      NetEvent::Tools { chan, res } => self.on_tools(chan, res),
      NetEvent::Followed { platform, login, want, res } => self.on_followed(platform, login, want, res),
      NetEvent::FollowId { platform, login, id } => self.on_follow_id(platform, login, id),
      NetEvent::FollowsMerged(done) => self.on_follows_merged(done),
      NetEvent::KickFollows { found, watch, followed, had, missed } => {
        self.on_kick_follows(found, watch, followed, had, missed)
      }
      NetEvent::TagCard(tag, res) => self.on_tag_card(tag, res),
      NetEvent::NoteSaved { platform, login, text, ok } => self.note_saved(platform, &login, &text, ok),
      // an answer that outlived its login (logout raced the fetch) must not seed the next state
      NetEvent::Lists(_) | NetEvent::BlockedHashes(_) if self.me.is_none() => {}
      NetEvent::Lists(l) => self.on_lists(l),
      NetEvent::MentionRules(res) => self.on_mrules(res),
      NetEvent::FollowEvents(res) => self.on_follow_events(res),
      NetEvent::Privacy(res) => self.on_privacy(res),
      NetEvent::OwnName(res) => self.on_ownname(res),
      NetEvent::ReadAll(res) => self.on_read_all(res),
      NetEvent::Tags { op, res } => self.on_tags(op, res),
      NetEvent::Browse { id, res } => self.on_browse(id, res),
      NetEvent::Omni { id, res } => self.on_omni(id, res),
      NetEvent::RuleHit(h) => self.on_rule_hit(h),
      NetEvent::MuteSync(s) => self.on_mute_sync(s),
      NetEvent::ProfileColor(_)
      | NetEvent::PostHidden(_)
      | NetEvent::PostUnhidden(_)
      | NetEvent::PostDeleted(_)
      | NetEvent::PostEdited(_)
      | NetEvent::PostMeta(_)
      | NetEvent::PostModerated(..)
      | NetEvent::Bookmark(..)
      | NetEvent::VoteMine(..)
      | NetEvent::TabSeen(..)
      | NetEvent::PinMoved(..)
      | NetEvent::Unread(_)
      | NetEvent::PlusMoved
      | NetEvent::ContentPrefs(_)
      | NetEvent::Refetch(_) => self.on_pushed(ev),
      NetEvent::Whispers { items, live, epoch } => {
        if whisper::current(epoch, self.whisper.epoch) {
          self.on_whispers(items, live)
        }
      }
      NetEvent::Echo(w) => self.on_echo(w),
      NetEvent::WhisperPagers { epoch, pagers } => {
        if whisper::current(Some(epoch), self.whisper.epoch) {
          (self.whisper.pagers, self.whisper.older_asked) = (pagers, false);
        }
      }
      NetEvent::WhisperSent { key, res } => self.on_whisper_sent(key, res),
      NetEvent::DmStored { key, id } => self.on_dm_stored(key, &id),
      NetEvent::DmDeleted { id, res } => self.on_dm_deleted(&id, res),
      NetEvent::DmGone(key) => self.on_dm_gone(&key),
      NetEvent::DmTyping { thread, user } => self.on_dm_typing(&thread, &user, std::time::Instant::now()),
      NetEvent::ThreadDm(d) => self.on_thread_dm(*d),
      NetEvent::DmThreads { list, unread } => self.on_dm_threads(list, unread),
      NetEvent::DmRead { all } => self.on_dm_read(all),
      NetEvent::Away { items, hits } => self.on_away(items, hits),
      NetEvent::Feed(p) => self.on_feed(p),
      NetEvent::FeedFailed { status, view } => self.on_feed_failed(status, view),
      NetEvent::Pinned(res) => self.on_pinned(res),
      NetEvent::Saved(later, res) => self.on_saved(later, res),
      NetEvent::SavedGone(ids) => self.on_saved_gone(&ids),
      NetEvent::SavedMerged(done) => self.on_saved_merged(&done),
      NetEvent::TagsMerged(done) => self.on_tags_merged(&done),
      NetEvent::Thread { id, res } => self.on_thread(id, res),
      NetEvent::Update(r) => self.on_update(r),
      NetEvent::Updated(res) => self.on_updated(res),
      NetEvent::Media { id, res } => {
        self.feed.media_loaded(&id, res);
        self.feed_show();
      }
      NetEvent::Seen { surface, at } => self.on_seen(surface, at),
      NetEvent::Notif(it) => self.on_notif(it),
      // an answer that outlived its login must not seed the next one
      NetEvent::UiState(_) if self.me.is_none() => {}
      NetEvent::UiState(st) => self.on_ui_state(st),
      NetEvent::TabSync(_) if self.me.is_none() => {}
      NetEvent::TabSync(f) => self.on_tab_sync(f),
      NetEvent::HsAuth(on) => {
        self.hs_authed = on;
        if !on {
          self.hs_uid = None;
        }
        if on {
          self.ui_state_fetch();
          self.held_reconnected();
          self.tab_sync_ready();
        }
      }
      NetEvent::Voted { id, res } => self.on_voted(id, res),
      NetEvent::AgeKnown => self.on_age_known(),
      NetEvent::AgeBlocked(b) => self.on_age_blocked(b),
      NetEvent::AgeUnknown => self.on_age_unknown(),
      NetEvent::AgeVerified(res) => self.on_age_verified(res),
      NetEvent::Reacted { id, emote, on, res } => self.on_reacted(id, emote, on, res),
      NetEvent::Reaction(f) => self.on_react_frame(f),
      NetEvent::PostHeat { id, heat } => self.on_post_heat(id, heat),
      NetEvent::HsUser(id) => self.hs_uid = Some(id),
      NetEvent::Posted { res, key } => self.on_posted(res, key),
      NetEvent::Bookmarked { id, on, res } => self.on_bookmarked(id, on, res),
      NetEvent::Marks { ids, res } => self.on_marks(ids, res),
      NetEvent::Edited { id, res } => self.on_edited(id, res),
      NetEvent::Deleted { id, res } => self.on_deleted(id, res),
      NetEvent::Reported { res } => self.on_reported(res),
      NetEvent::Logs { epoch, res } => self.on_logs(epoch, res),
      NetEvent::Vod { id, res } => self.on_vod(&id, res),
      NetEvent::VodChat { epoch, bucket, res } => self.on_vod_chat(epoch, bucket, res),
      NetEvent::Gifs { epoch, q, res } => self.on_gifs(epoch, q, res),
      NetEvent::Catalog { epoch, stv, ffz, bttv } => self.on_catalog(epoch, stv, ffz, bttv),
      NetEvent::Warmed(w) => self.on_warmed(w),
      NetEvent::Variants { season, found } => self.on_variants(season, found),
      NetEvent::Cheermotes { room, art } => self.on_cheermotes(&room, art),
      NetEvent::Crowd { platform, room, names } => self.on_crowd(platform, room, names),
      NetEvent::ModActor(n) => self.on_mod_actor(n),
      NetEvent::PickerSearch { epoch, pages } => self.on_picker_search(epoch, pages),
      NetEvent::FeedLive(p) => {
        let mine = self.my_name().is_some_and(|n| n.eq_ignore_ascii_case(&p.user));
        // the `new` room is every post on the site: the list takes the ones for its view (while its tab is
        // shown), the chat tabs the ones from people you follow and you (feed_inline)
        if self.set.shown(crate::model::tabs::Kind::Feed) && self.feed.wants_live(&p, mine) {
          self.on_feed_live(p)
        } else {
          self.feed_inline(&p);
        }
      }
      NetEvent::UserLog(v) => self.on_user_log(&v),
      NetEvent::UserLogGone(r) => self.on_user_log_gone(&r),
      NetEvent::ProfileUpdated(id) => self.card_profile_changed(&id),
      NetEvent::ModPanel(p) => self.mod_panel_changed(p),
      NetEvent::NoteChanged(id) => self.card_note_changed(&id),
      NetEvent::FollowedUsers(names) => self.feed.set_follows(names),
      NetEvent::Pin { platform, key, pin } => self.on_pin(platform, &key, pin),
      NetEvent::Stream(l) => self.on_stream(l),
      NetEvent::StreamHistory(rows) => self.on_stream_history(rows),
      NetEvent::Origin(text) => self.on_origin(text),
      NetEvent::HsUp => {
        self.account_catch_up();
        self.reseed_origins();
        // a streamer who changed their emotes while the socket was down told nobody here: read again
        for l in self.res.emotes.owners_read() {
          self.net.send(Cmd::Owner(l, true));
        }
        for l in self.res.emotes.legs_read() {
          self.net.send(Cmd::LegEmotes(l, true));
        }
      }
      NetEvent::HsOrigin { platform, key, ids } => self.on_hs_origin(platform, &key, ids),
      NetEvent::Gif(f) => self.on_gif(*f),
      NetEvent::Picks(f) => self.on_picks(*f),
      NetEvent::FollowColors(c) => self.on_follow_colors(c),
      NetEvent::Moment { platform, key, text } => self.on_moment(platform, &key, &text),
      NetEvent::Emotes(ch, p, set) => {
        self.res.emotes.arrived(ch.as_deref(), p, set);
        self.trim_soon();
        self.relayout_where(ch.as_deref());
        self.warm_variants();
      }
      NetEvent::EmoteFlags(ch, flags) => {
        self.res.emotes.stamp(&ch, flags);
        self.input_dirty = true;
        self.relayout_where(Some(&ch));
      }
      NetEvent::GlobalEmoteFlags(flags) => {
        self.res.emotes.stamp_global(flags);
        self.input_dirty = true;
        self.relayout_where(None);
      }
      NetEvent::Preview(url, p) => {
        if self.res.previews.answered(&url, p) {
          for t in &mut self.tabs {
            t.views().for_each(ChatView::relayout);
          }
          self.wake();
        }
      }
      NetEvent::Image(id, h, res) => {
        // a chip's picture may be the one that arrived
        self.input_dirty |= !self.line.chips.is_empty();
        if self.res.images.loaded(id, h, res) {
          if let Some(t) = self.tabs.get_mut(self.active) {
            t.view.relayout();
          }
        } else if let Some(t) = self.tabs.get_mut(self.active) {
          t.view.invalidate();
        }
        self.wake();
      }
      NetEvent::TwitchBadges(ch, set) => {
        self.res.badges.set_twitch(ch.as_deref(), set);
        self.relayout_where(ch.as_deref());
      }
      NetEvent::KickBadges(slug, art) => {
        self.res.badges.set_kick(&slug, art);
        self.route_kick();
        for i in self.tabs_with(Platform::Kick, &slug) {
          self.tabs[i].views().for_each(ChatView::relayout);
        }
        self.wake();
      }
      NetEvent::LegEmotes(leg, sets) => {
        let (p, key) = (leg.0, leg.1.clone());
        if self.res.emotes.set_leg(leg, sets) {
          for i in self.tabs_with(p, &key) {
            self.tabs[i].views().for_each(ChatView::relayout);
          }
          self.input_dirty = true;
          self.wake();
        }
      }
      NetEvent::OwnerEmotes(leg, set) => {
        let (p, key) = (leg.0, leg.1.clone());
        if self.res.emotes.set_owner(leg, set) {
          for i in self.tabs_with(p, &key) {
            self.tabs[i].views().for_each(ChatView::relayout);
          }
          self.input_dirty = true;
          self.wake();
        }
      }
      NetEvent::TitleRoom(leg, room) => self.title_room(leg, room),
      NetEvent::KickEmotes(slug, set) => {
        self.res.emotes.set_kick(&slug, set);
        self.route_kick();
        for i in self.tabs_with(Platform::Kick, &slug) {
          self.tabs[i].views().for_each(ChatView::relayout);
        }
        self.input_dirty = true;
        self.wake();
      }
      NetEvent::FfzRoomBadges(ch, set) => {
        let had = !set.is_empty();
        self.res.badges.set_ffz_room(&ch, set);
        if had {
          self.relayout_where(Some(&ch));
        }
      }
      NetEvent::UserBadges(src, set) => {
        self.res.badges.set_users(src, set);
        self.relayout_where(None);
        self.trim_soon();
      }
      NetEvent::Senders(sets, cut) => {
        if self.prof {
          eprintln!("senders {} owning {}", sets.len(), sets.iter().filter(|(_, s)| !s.is_empty()).count());
        }
        for (id, set) in sets {
          if self.res.senders.put_cut(id, set, cut) {
            self.touch_sender(id);
          }
        }
        self.trim_soon();
      }
      NetEvent::Me(me) => {
        // signed out: the device's own 18+ answer again
        if me.is_none() {
          self.on_age_signed_out();
        }
        // our own inventory feeds tab-complete: fetch it now, not on first sight of our own line
        self.net.send(Cmd::SevenTvMe(seventv_id(me.as_ref().and_then(|m| m.twitch_id), self.set.paints)));
        self.res.senders.set_me(me.as_ref().and_then(|m| m.twitch_id));
        let name = |f: fn(&crate::net::auth::Me) -> Option<&str>| me.as_ref().and_then(f);
        self.res.senders.set_names(
          name(|m| m.twitch.as_deref()),
          name(|m| m.kick.as_deref()),
          name(|m| m.youtube.as_deref()),
        );
        if let Some(id) = me.as_ref().and_then(|m| m.twitch_id) {
          self.res.senders.lookup(id, "", now_ms());
          self.wake();
        }
        // a different login starts with a clean whispers tab
        let switched = self.me.as_ref().map(|m| &m.username) != me.as_ref().map(|m| &m.username);
        // every re-check (reconnect, renewal, relink) re-sends who we are: only a new login is news
        if switched && let Some(m) = &me {
          self.say(f("app.logged_in_as", &[("name", &m.username)]));
          // what was followed on this device while signed out goes to the account
          self.merge_local_follows();
          self.merge_local_saved();
          self.merge_local_tags();
          self.fe_merge_device();
        }
        // logged out, or another account over this one: their mentions are not the next one's
        if me.is_none() || (switched && self.me.is_some()) {
          self.mentions_forget();
        }
        // the favorites are the account's: logged out, or another account, they are not the next one's
        if (me.is_none() || switched) && self.res.favorites.clear() {
          self.favorites_changed();
        }
        if me.is_none() || switched {
          self.res.emotes.forget_followers();
          self.fe_forget();
          self.privacy_forget();
          self.ownname_forget();
        }
        if switched {
          self.mrules_forget();
          self.whispers_reset();
          self.locks.clear_all();
          // the new account's own seen times arrive with SeenGet below
          self.unseen = Default::default();
          // nothing pending belongs to the new account
          self.acct.reset(&self.set);
          self.ui_get_at = None;
          self.tab_sync_login(me.as_ref().map(|m| &*m.username));
          self.filters_login_changed();
          self.feed_reset();
          self.res.blocked.clear_server();
          self.mod_in.clear();
          self.kick_mod.clear();
          self.yt_mod.clear();
          self.held = Default::default();
          self.following_reset();
          self.pushed.clear();
          self.import_reset();
          self.relayout_where(None);
        }
        self.me = me;
        // a login or a relink may have fixed what a send said was missing: the feeds are asked again
        self.lapsed.clear();
        self.feed_room_sync();
        self.list_sync();
        // a relink may have brought the automod permission
        self.held.reset();
        self.held_sweep();
        self.modwatch_sweep();
        if self.me.is_some() {
          if switched {
            // a list saved on this device: one question, once per account (nothing is sent before "yes")
            self.yours_offer();
          }
          self.following_arm();
          self.net.send(Cmd::Social(crate::net::social::Cmd::FollowedUsers));
          self.mrules_ask();
          self.ownname_ask();
          self.net.send(Cmd::Social(crate::net::social::Cmd::SeenGet));
          self.net.send(Cmd::Emote(crate::net::emote_ops::EmoteCmd::Subs));
          self.ui_state_fetch();
          self.tab_sync_ready();
          // your own 7tv set may have landed before the login did: its season copies are asked now
          self.warm_variants();
          if self.screen_is(super::screen::Page::Following) {
            self.following_ask();
          }
          if self.screen_is(super::screen::Page::Import) {
            self.import_reload();
          }
        } else {
          self.res.emotes.set_subs(Default::default());
        }
        self.whisper_empty();
        self.set_mention_names();
        if switched {
          self.mentions_restore();
          self.away_ask();
        }
        self.filter_names();
        self.entered();
        self.bar_dirty = true;
        self.input_dirty = true;
        self.wake();
      }
      NetEvent::Ticket(n, answer) => self.on_ticket(n, answer),
      NetEvent::HsOwn { chan, msg } => self.hold_own_copy(chan, *msg),
      NetEvent::HsRefs { chan, id, refs } => {
        let mut hit = false;
        for v in self.tabs.iter_mut().flat_map(Tab::views) {
          hit |= v.merge_hs(&id, &refs);
        }
        if hit {
          self.wake();
        } else {
          self.late_refs.hold(chan, id, refs);
        }
      }
      // linked or unlinked on heatsync.org: who you are (and so whose emotes are yours) is read again
      NetEvent::AccountChanged => {
        self.net.send(Cmd::Recheck);
        // a flair set or cleared on heatsync says so with this frame: ask again now, not after the ttl
        self.res.flairs.stale();
        self.wake();
      }
      NetEvent::SendersStale { ids, chans, ver, removed } => {
        if self.prof {
          eprintln!("senders stale {}", ids.len());
        }
        self.owner_stale(&ids, chans);
        for id in ids {
          let Some(scrubbed) = self.res.senders.stale(id, removed.as_deref()) else { continue };
          self.net.send(Cmd::Sender(id, ver.clone()));
          if scrubbed {
            self.touch_sender(id);
          }
        }
      }
      NetEvent::SenderUsed(login, pick) => {
        if let Some(id) = self.res.chatters.twitch_id(&login)
          && let Some(scrubbed) = self.res.senders.stale(id, None)
        {
          self.net.send(Cmd::Sender(id, Some(now_ms().to_string().into())));
          if scrubbed {
            self.touch_sender(id);
          }
        }
        // the pick is their line's: on the line when it is already here, else kept for it
        if let Some(pick) = pick {
          let since = now_ms() - LATE_PICK_MS;
          let mut hit = false;
          for v in self.tabs.iter_mut().flat_map(Tab::views) {
            hit |= v.late_pick(&login, &pick, since);
          }
          if hit {
            self.wake();
          } else if !self.mentions.is_me(&login) {
            // not our own: the lines we send wear their picks already (origins.picks_of), and a held copy of
            // our own vouch would dress the next hand-typed word of ours as the pick
            self.vouches.hold(&login, pick);
          }
        }
      }
      NetEvent::Cosmetics(got) => {
        for (id, c) in got {
          if self.res.cosmetics.put(&id, c) {
            self.touch_paint(&id);
          }
        }
        self.trim_soon();
      }
      NetEvent::Heat(got) => {
        for (login, heat) in got {
          if self.res.heats.put(&login, heat) {
            for v in self.tabs.iter_mut().flat_map(Tab::views) {
              v.touch_chatter(Platform::Twitch, &login);
            }
            self.wake();
          }
        }
      }
      NetEvent::Flair(got) => {
        for (id, badge) in got {
          if self.res.flairs.put(id, badge) {
            self.touch_sender(id);
          }
        }
        self.trim_soon();
      }
      NetEvent::Avatar(p, login, url) => {
        if self.res.avatars.put(p, &login, url) {
          for v in self.tabs.iter_mut().flat_map(Tab::views) {
            v.touch_chatter(p, &login);
          }
          self.wake();
        }
      }
      NetEvent::RoomLogin(id, login) => {
        if self.res.rooms.put(&id, login.as_deref()) {
          for v in self.tabs.iter_mut().flat_map(Tab::views) {
            v.touch_shared(&id);
          }
          self.wake();
        }
      }
      NetEvent::CosmeticsChanged(ids) => {
        self.card_paints_changed(&ids);
        ids.iter().for_each(|id| self.res.cosmetics.stale(id));
        // the server sends this for a flair or avatar change too: the sub flair is asked again for the same ids
        let twitch: Vec<u64> =
          ids.iter().filter_map(|id| if let PaintId::Twitch(n) = id { Some(*n) } else { None }).collect();
        self.res.flairs.stale_ids(&twitch);
        self.wake();
      }
      NetEvent::CosmeticsStale(id) => {
        self.res.cosmetics.stale(&id);
        self.wake();
      }
      NetEvent::Personal(ev) => self.on_personal(ev),
      NetEvent::EmoteDelta(ch, d) => {
        // the lines are read off the set before the patch: that is where a rename's old name lives
        let said = self.res.emotes.notices(&ch, &d);
        if self.res.emotes.patched(&ch, &d) {
          self.relayout_where(Some(&ch));
        }
        self.say_emote_edits(&ch, said);
      }
      NetEvent::BlockedHashes(h) => {
        self.res.blocked.set_server(h);
        self.blocked_emotes_sync();
        self.relayout_where(None);
      }
      // the account refused a block or an unblock made here: the change is taken back, as the line said
      NetEvent::EmoteUndone { block, name, hashes } => {
        for h in &hashes {
          match block {
            true => drop(self.res.blocked.unfile(h)),
            false => self.res.blocked.refile(h, &name),
          }
        }
        self.res.blocked.save();
        self.blocked_emotes_sync();
        self.relayout_where(None);
        self.input_dirty = true;
        self.wake();
      }
      NetEvent::Favorites(list) => {
        if self.me.is_some() && self.res.favorites.adopt(list) {
          self.favorites_changed();
        }
        // pins kept on this machine go to the account, as many as it has room for
        if self.me.is_some() {
          self.favorites_offer();
        }
        self.favorites_persist();
      }
      NetEvent::FavoritesSaved(taken) => self.favorites_answered(taken),
      NetEvent::TwitchSubEmotes(set) => {
        self.res.emotes.set_twitch_subs(set);
        self.place_own_rows(None);
        self.relayout_where(None);
        self.input_dirty = true;
        self.wake();
      }
      NetEvent::SubEmotes(set) => {
        self.res.emotes.set_subs(set);
        self.place_own_rows(None);
        self.relayout_where(None);
        self.input_dirty = true;
        self.wake();
      }
      NetEvent::FollowerEmotes { room, set } => {
        // an answer for an account that has since gone is nobody's
        if self.me.is_some() {
          self.res.emotes.set_followers(&room, set);
          self.place_own_rows(Some(&room));
          self.relayout_where(None);
          self.input_dirty = true;
          self.wake();
        }
      }
      NetEvent::Inventory { removed } => self.inventory_stale(removed.as_deref()),
      NetEvent::Brought(done) => self.on_brought(done),
      NetEvent::PastedCode(got) => self.on_code_pasted(got),
      NetEvent::PastedTheme(got) => self.on_theme_pasted(got),
      NetEvent::Relay { platform, key, msgs, history } => self.on_relay(platform, &key, msgs, history),
      NetEvent::CatchUp { platform, key, msgs } => self.on_catch_up(platform, &key, msgs),
      NetEvent::Replay { key, msgs } => self.on_replay(&key, msgs),
      NetEvent::LoginWait(on) => self.login_wait = on,
      NetEvent::Grant(p, login) => self.on_grant(p, login),
      NetEvent::Lock(p, key, cause) => self.lock_told(p, &key, cause),
      NetEvent::Unsent(id) => self.give_back(&id),
      NetEvent::NeedsLink(p, key, why) => self.needs_link(p, &key, &why),
      NetEvent::NotSent(r) => self.held_back(r),
      NetEvent::Leg { send, platform, chan, landed } => self.pending.posted(&send, platform, &chan, landed),
      NetEvent::RelayClear { platform, key, login, penalty, by } => {
        // a removal must find every line: what is still waiting shows first
        let waiting = self.pacer.flush(&key);
        self.relay_show(platform, &key, waiting, false);
        let row = removed(platform, Removed::User(&login, penalty, &by));
        self.chatlog.log(platform, &key, &row);
        for i in self.tabs_with(platform, &key) {
          let v = self.tabs[i].chat();
          v.clear_user(platform, &login);
          v.push_act(row.clone(), self.set.collapse_timeouts);
          self.touched(i);
        }
        self.mod_log(platform, &key, row.body.to_string());
      }
      NetEvent::RelayUnban { platform, key, login, by } => {
        // the lines still waiting show first, so the grey comes off the ones the ban took
        let waiting = self.pacer.flush(&key);
        self.relay_show(platform, &key, waiting, false);
        let row = unbanned(platform, &login, &by);
        self.chatlog.log(platform, &key, &row);
        for i in self.tabs_with(platform, &key) {
          let v = self.tabs[i].chat();
          v.lift_ban(platform, &login);
          v.push(row.clone());
          self.touched(i);
        }
        self.mod_log(platform, &key, row.body.to_string());
      }
      NetEvent::RelayModes { platform, key, sets } => {
        for set in sets {
          let row = Message::system(now_ms(), platform, set.done());
          self.chatlog.log(platform, &key, &row);
          for i in self.tabs_with(platform, &key) {
            self.tabs[i].chat().push(row.clone());
            self.touched(i);
          }
        }
      }
      NetEvent::RelayDelete { platform, key, id } => {
        // the line may still be waiting in the pacer: show it first, then grey it
        let waiting = self.pacer.flush(&key);
        self.relay_show(platform, &key, waiting, false);
        for i in self.tabs_with(platform, &key) {
          let v = self.tabs[i].chat();
          let held = v.sender_of(&id);
          v.clear_msg(&id);
          if let Some(who) = held {
            let row = removed(platform, Removed::Line(&who));
            self.chatlog.log(platform, &key, &row);
            v.push(row);
          }
          self.touched(i);
        }
        self.mod_log(platform, &key, t("app.net.deleted_a_message").to_owned());
      }
      NetEvent::YtGone { key, gone } => {
        // lines still waiting in the pacer are deleted too: show them first, then grey
        let waiting = self.pacer.flush(&key);
        self.relay_show(Platform::Youtube, &key, waiting, false);
        for i in self.tabs_with(Platform::Youtube, &key) {
          self.tabs[i].chat().clear_yt(&gone.ids, &gone.authors);
          self.touched(i);
        }
      }
      NetEvent::YtStatus { key, status } => {
        // the box's [Y] chip is struck while the relay says the channel is off the air; any other word (connected,
        // upcoming, an error) is not that, and a feed it has not answered yet is not struck either
        let lower: Box<str> = key.to_ascii_lowercase().into();
        match &*status {
          "not-live" | "ended" => {
            if self.yt_off.insert(lower) {
              self.input_dirty = true;
            }
          }
          _ => {
            if self.yt_off.remove(&lower) {
              self.input_dirty = true;
            }
          }
        }
        match &*status {
          // `upcoming` is chat connected with the broadcast not started: everything `connected` does for the
          // leg except the live dot
          "connected" | "upcoming" => {
            self.live_mark(Platform::Youtube, &key, &*status == "connected");
            // a tab opened by `@handle` has no channel id until its stream is live: its channel's emotes
            // are asked for now (net/chan_emotes.rs), when there are lines to draw them on
            if key.starts_with('@') && !self.tabs_with(Platform::Youtube, &key).is_empty() {
              self.net.send(Cmd::LegEmotes((Platform::Youtube, key.clone()), true));
            }
          }
          "not-live" | "ended" | "chat-off" => self.live_mark(Platform::Youtube, &key, false),
          _ => {}
        }
        let line = match &*status {
          "not-live" => t("app.net.yt_not_live"),
          "ended" => t("app.net.yt_ended"),
          "chat-off" => t("app.net.yt_chat_off"),
          "no-slot" => t("app.net.yt_no_slot"),
          "upcoming" => t("app.net.yt_upcoming"),
          _ => return,
        };
        for i in self.tabs_with(Platform::Youtube, &key) {
          self.tabs[i].chat().push(Message::system(
            now_ms(),
            Platform::Youtube,
            f("app.net.yt_line", &[("line", line), ("key", &key)]),
          ));
          self.touched(i);
        }
      }
      NetEvent::RoomFull(p, key) => {
        let line = f("app.net.rooms_full", &[("n", &crate::net::hs_ws::MAX_ROOMS.to_string())]);
        for i in self.tabs_with(p, &key) {
          self.tabs[i].chat().push(Message::system(now_ms(), p, line.clone()));
          self.touched(i);
        }
      }
      NetEvent::Links { tab, kick, yt } => self.on_links(&tab, kick, yt),
      NetEvent::Upload(u) => self.on_upload(u),
      NetEvent::Pasted { to_picker, got } => self.on_pasted(to_picker, got),
      NetEvent::Font { asked, found } => self.font_found(asked, found),
      // user_event answers it: making a window again needs the event loop
      NetEvent::Raise(_) | NetEvent::Clicked(_) | NetEvent::Access(_) => {}
      NetEvent::Inv { op, res } => self.on_inv(op, res),
      NetEvent::Status(s) => self.say(s),
    }
  }
}

mod removed;
pub(super) use removed::{Removed, removed, unbanned};

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::Net;
  use crate::net::auth::Me;

  fn me() -> Me {
    Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(42),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    }
  }

  fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Option<u64>> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::SevenTvMe(id) = c { Some(id) } else { None })
      .collect()
  }

  // privacy: with 7tv paints + badges off, your twitch id is not handed to the 7tv lookup
  #[test]
  fn your_id_goes_to_7tv_only_while_its_paints_are_on() {
    assert_eq!(seventv_id(Some(42), true), Some(42));
    assert_eq!(seventv_id(Some(42), false), None);
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.set.paints = false;
    app.on_net(NetEvent::Me(Some(me())));
    assert_eq!(asked(&mut rx), [None], "paints off: no id leaves");
    app.set.paints = true;
    app.applied(crate::model::schema::Fx::Paints);
    assert_eq!(asked(&mut rx), [Some(42)], "turned on: the lookup goes out");
    app.set.paints = false;
    app.applied(crate::model::schema::Fx::Paints);
    assert_eq!(asked(&mut rx), [None], "turned off: it is dropped");
  }

  // a reconnect or renewal re-sends who we are; the chat hears "logged in as" once per login
  #[test]
  fn logged_in_as_is_said_once_per_login() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let said = |app: &App| app.tabs[app.active].view.msgs().filter(|m| m.body.contains("logged in as")).count();
    for _ in 0..5 {
      app.on_net(NetEvent::Me(Some(me())));
    }
    assert_eq!(said(&app), 1, "re-checks of the same login say nothing");
    app.on_net(NetEvent::Me(Some(Me { username: "other".into(), ..me() })));
    assert_eq!(said(&app), 2, "another account is news");
    app.on_net(NetEvent::Me(None));
    app.on_net(NetEvent::Me(Some(me())));
    assert_eq!(said(&app), 3, "logging back in is news");
  }
}
