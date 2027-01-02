// stream lines (went live, switched game, went offline) of tabbed and followed channels in every chat tab
// (ext stream-event + follow_stream_event handlers), and the chat-spike line in every tab (ext
// handleMomentSpike: personal, so only for channels you have a tab for)
use crate::i18n::f;
use std::collections::HashMap;

use super::App;
use crate::emotes::live::Said;
use crate::model::chatters::Chatters;
use crate::model::color;
use crate::model::ident;
use crate::model::message::{Extra, Kind as MsgKind, Message, Notice, Platform, Seg, flag};
use crate::model::pings::Bell;
use crate::model::status::Info;
use crate::model::stream_events::{Line, Tone, Train};
use crate::net::Cmd;
use crate::ui::theme;
use crate::util::notify::{self, Click};
use crate::util::time::now_ms;

// the label's colour on the row's fill (tokens `labels`): a went-live or switched line wears the stream fill's white, every other stream note olive's yellow
fn color(t: Tone) -> u32 {
  match t {
    Tone::Online | Tone::Switch => theme::label_stream(),
    Tone::Offline | Tone::Moment | Tone::Pred | Tone::Hype | Tone::Shout => theme::label_olive(),
    Tone::Raid => theme::label_purple(),
    Tone::Gift => theme::label_navy(),
    Tone::Redeem => theme::label_teal(),
  }
}

// the notice that picks the row's fill: a raid is purple, a gift navy, a redeem teal; the rest stay olive
fn notice(t: Tone) -> Notice {
  match t {
    Tone::Raid => Notice::Raid,
    Tone::Gift => Notice::Sub,
    Tone::Redeem => Notice::Redeem,
    _ => Notice::Plain,
  }
}

// the words of a went-live or switched line, the terminal's look: `● went live — game` in green, dot, label and
// game one run, then ` · ` white and the stream's title white; `● switched — game` is the same shape in cyan, no
// title. red does not read on the stream fill, so the dot wears the label's colour (red dots elsewhere stay red).
// the title is the row's body (`row`), so it is drawn like any line's words, emotes included: the tail ends on
// the white dot and the row's own space after it
fn look_tail(l: &Line) -> Vec<Seg> {
  let verb = l.verb.strip_prefix("◆ ").unwrap_or(&l.verb);
  let ink = if l.tone == Tone::Online { theme::green() } else { theme::cyan() };
  let mut tail = vec![Seg { text: format!(" ● {verb}{}", l.game).into(), ink, bold: false }];
  if has_title(l) {
    tail.push(Seg { text: " ·".into(), ink: theme::fg(), bold: false });
  }
  tail
}

// a went-live line with a title to draw
fn has_title(l: &Line) -> bool {
  l.tone == Tone::Online && !l.title.is_empty()
}

// the room a title's emotes are read in: the streamer's own channel on its platform. youtube has no named
// room, so its title reads the globals alone
fn title_leg(l: &Line) -> Option<(Platform, Box<str>)> {
  matches!(l.platform, Platform::Twitch | Platform::Kick).then(|| (l.platform, l.channel.to_ascii_lowercase().into()))
}

// a stream line (ext .hs-mc-stream-event): the streamer's lowercase login as in chat (their color, their
// paint), then `◆ went live — ` in the tone's label color and the game white, on the tone's fill
// (ui::chat_view::fill); a went-live or switched line wears the terminal's words instead: see `look_tail`.
// `user_id` is their id on the line's platform, which their paint and badges hang off
fn row(l: &Line, color: u32, user_id: Option<Box<str>>) -> Message {
  let ink = self::color(l.tone);
  let mut m = Message::system(now_ms(), l.platform, "");
  m.kind = MsgKind::Event;
  m.login = l.person();
  // a redeem keeps the redeemer's own casing; the streamer is always the lowercase login
  m.nick = if l.tone == Tone::Redeem { l.name.clone() } else { m.login.clone() };
  m.color = color;
  let late_id = user_id.is_none();
  m.user_id = user_id.unwrap_or_default();
  let tail = if matches!(l.tone, Tone::Online | Tone::Switch) {
    look_tail(l)
  } else {
    let mut tail = vec![Seg { text: format!(" {}", l.verb).into(), ink, bold: false }];
    if !l.game.is_empty() {
      tail.push(Seg { text: l.game.clone(), ink: theme::fg(), bold: false });
    }
    tail
  };
  let opens = l.tone == Tone::Online;
  // the title is the row's words: the same road a chat line's go, in its streamer's room
  let title = has_title(l).then(|| title_leg(l)).flatten();
  if has_title(l) {
    m.body = l.title.clone();
  }
  m.x = Some(Box::new(Extra {
    title,
    tail: tail.into(),
    notice: notice(l.tone),
    late: l.color.is_none(),
    late_id,
    opens,
    hideable: matches!(l.tone, Tone::Online | Tone::Offline | Tone::Switch),
    beat: matches!(l.tone, Tone::Online | Tone::Switch).then(|| (l.tone == Tone::Online, l.game.to_lowercase().into())),
    ..Extra::default()
  }));
  // a youtube notice names its own channel: youtube's logo links there whatever tab the row lands in, so [Y] stands nowhere
  m.stamp_feed(&l.channel);
  m
}

// a stream line's name color without the frame's: followed colors (twitch only), else who chat or a
// lookup on that platform says they are (the lookup is queued if no one has), else the heatsync name palette
fn hue(follow: &HashMap<Box<str>, u32>, chatters: &mut Chatters, p: Platform, login: &str) -> u32 {
  let c = (p == Platform::Twitch)
    .then(|| follow.get(login.to_ascii_lowercase().as_str()).copied())
    .flatten()
    .or(chatters.known(p, login).map(|x| x.color))
    .unwrap_or_else(|| color::heatsync_for(login));
  color::readable(c)
}

impl App {
  // a streamer's room landed: every row that is that streamer's title is laid out again
  pub(super) fn title_room(&mut self, leg: crate::emotes::Leg, room: Option<crate::emotes::title::Room>) {
    if self.res.emotes.titles.put(leg, room) {
      self.tabs.iter_mut().for_each(|t| t.views().for_each(crate::ui::chat_view::ChatView::relayout));
      self.wake();
    }
  }

  // every stream line still waiting on its streamer's color learns what is known now
  pub(super) fn restyle_stream_lines(&mut self) {
    let (follow, chatters) = (&self.follow_colors, &mut self.res.chatters);
    for t in self.tabs.iter_mut() {
      for v in t.views() {
        v.restyle_late(|p, login| (hue(follow, chatters, p, login), chatters.id_of(p, login)));
      }
    }
    self.wake();
  }

  pub(super) fn on_follow_colors(&mut self, colors: Vec<(Box<str>, u32)>) {
    // the ext clears its map past 500; ours holds a frame's worth more
    if self.follow_colors.len() > 2000 {
      self.follow_colors.clear();
    }
    self.follow_colors.extend(colors);
    self.restyle_stream_lines();
  }

  // a stream line in one tab. news about other channels never lights a tab: only chat does (unread)
  // and the channel's own news (yellow)
  fn put_line(&mut self, tab: usize, m: Message) {
    self.tabs[tab].chat().push(m);
    if tab == self.active {
      self.wake();
    }
  }

  // the channel's own news in its own tab
  pub(super) fn say_line(&mut self, tab: usize, m: Message, tone: Tone) {
    self.tabs[tab].chat().push(m);
    self.touched(tab);
    // the channel's own news (not the chat-spike line, a gift bomb or a redeem) turns an unwatched tab yellow
    if self.set.tab_light
      && !matches!(tone, Tone::Moment | Tone::Gift | Tone::Redeem)
      && tab != self.active
      && !self.tabs[tab].event
    {
      self.tabs[tab].event = true;
      self.tabs[tab].unread_at = now_ms();
      self.bar_dirty = true;
    }
  }

  // the desktop notification for a stream line (ext notifyStreamEvent): a channel went live or
  // switched game while the window is away, if desktop notifications are on. no sound, like the ext.
  // the line already passed the ext's dedupe (model::stream_events::Gate) and its show toggle
  pub(super) fn stream_alert(&self, l: &Line) -> Option<(String, String)> {
    // the channel's bell: off silences it, on tells you of its go-live even with notifications off
    let bell = self.pings.bell(l.platform, &l.channel);
    if self.focused || bell == Bell::Off || !(self.set.notify || bell == Bell::On && l.tone == Tone::Online) {
      return None;
    }
    let name = notify::name(&l.channel);
    let title = match l.tone {
      Tone::Online => f("app.stream.went_live", &[("name", &name)]),
      Tone::Switch => f("app.stream.switched_game", &[("name", &name)]),
      _ => return None,
    };
    Some((title, l.game.to_string()))
  }

  // a burst of go-lives held back by the 3s limit: one popup says how many
  pub(super) fn live_pace_tick(&mut self, now: std::time::Instant) {
    if let Some(text) = self.live_pace.tick(now) {
      notify::send_click("went-live", "heatsync", &text, Click::Raise);
    }
  }

  // the row for a line. their color: the frame's, else the followed colors, else what chat has seen of them
  // on that platform (a lookup is queued if nobody has), else the heatsync name palette. their id: the frame's
  // `userId`, else what chat learned, else a lookup (queued). a color or id still missing follows the
  // lookup when it lands (`restyle_stream_lines`); a frame's color stays
  fn stream_row(&mut self, l: &Line) -> Message {
    let who = l.person();
    // a went-live and a switch of one channel name the streamer alike: a line with no id of its own takes the one the
    // channel's last line carried, else what chat learned
    let key = (l.platform, who.clone());
    if let Some(id) = &l.user_id {
      if self.stream_ids.len() >= 500 {
        self.stream_ids.clear();
      }
      self.stream_ids.insert(key.clone(), id.clone());
    }
    let id = l
      .user_id
      .clone()
      .or_else(|| self.stream_ids.get(&key).cloned())
      .or_else(|| self.res.chatters.id_of(l.platform, &who));
    let c = match l.color {
      Some(c) => color::readable(c),
      None => hue(&self.follow_colors, &mut self.res.chatters, l.platform, &who),
    };
    row(l, c, id)
  }

  // `follow:history`: switched and offline lines of the last 15 min come back at their own times. no
  // notification, no lit tab; online is never replayed; a line the live frames already showed is skipped
  pub(super) fn on_stream_history(&mut self, rows: Vec<(i64, Line)>) {
    for (at, l) in rows.into_iter().take(200) {
      let shown = match l.tone {
        Tone::Switch => self.set.ev_game,
        Tone::Offline => self.set.ev_offline,
        _ => false,
      };
      if !shown || self.fe_hides(&l) {
        continue;
      }
      // one dedupe for the live line and the replay: a channel already told to be on this game has its row, however far
      // apart the two arrive (the clock match below only catches a twin inside a minute)
      if !self.live.rows.replayed(&l) {
        continue;
      }
      let mut m = self.stream_row(&l);
      m.ts = at;
      m.id = format!("stream-history:{}:{}:{}{}:{at}", l.platform.name(), l.channel, l.verb, l.game).into();
      m.flags |= flag::HISTORY;
      // the label and game (the first run): a title edited between the live frame and the history row is the same news
      let words = |m: &Message| -> Vec<Box<str>> {
        m.x.as_ref().map(|x| x.tail.iter().take(1).map(|s| s.text.clone()).collect()).unwrap_or_default()
      };
      let mine = words(&m);
      for i in 0..self.tabs.len() {
        if self.tabs[i].sources.is_empty() {
          continue;
        }
        let v = self.tabs[i].chat();
        let twin = v.msgs().rev().any(|o| {
          o.kind == MsgKind::Event
            && o.platform == m.platform
            && o.login == m.login
            && o.ts.abs_diff(at) < 60_000
            && words(o) == mine
        });
        if !twin {
          v.prepend(vec![m.clone()]);
          if i == self.active {
            self.wake();
          }
        }
      }
      self.drop_start_echoes(m.platform, &m.login);
    }
  }

  pub(super) fn on_stream(&mut self, l: Line) {
    if matches!(l.tone, Tone::Online | Tone::Offline) {
      self.stats_stream(l.platform, &l.channel, l.tone == Tone::Online);
      self.live_mark(l.platform, &l.channel, l.tone == Tone::Online);
      // one went-live per channel until it signs off, whichever of the socket and the poll says it first
      // (ext sessionWentLiveSeen). a simulcast's other channel coming up is the same row, below
      let k = (l.platform, l.channel.clone());
      if l.tone == Tone::Offline {
        self.told.remove(&k);
      } else {
        if self.told.len() >= 2000 {
          self.told.clear();
        }
        if self.told.contains_key(&k) {
          return;
        }
        self.told.insert(k, now_ms());
      }
    }
    // a switch to the game this channel was already told to be on (the room said it, then a poll did) is not a second row
    if !self.live.rows.tell(&l) {
      return;
    }
    // a channel the person hid says nothing, by whichever door it spoke: no row, no popup. the go-live and game
    // bookkeeping above still ran, so showing the channel again brings back future lines only
    if self.fe_hides(&l) {
      return;
    }
    let shown = match l.tone {
      Tone::Online => self.set.ev_online,
      Tone::Offline => self.set.ev_offline,
      Tone::Switch => self.set.ev_game,
      Tone::Moment => self.set.moments,
      Tone::Raid | Tone::Shout => self.set.ev_raid,
      Tone::Gift => self.set.ev_sub,
      Tone::Redeem => self.set.ev_redeem,
      Tone::Pred => self.set.ev_pred,
      Tone::Hype => self.set.ev_hype,
    };
    if !shown {
      return;
    }
    // one stream start is ONE row: another platform telling the same go-live (or the same switch) inside ten
    // minutes of the row's first telling adds its mark to that row, in place. no second row, no popup
    let legs = self.following.legs_of(l.platform, &l.channel).to_vec();
    if let Some((row, also)) = self.live.joins.join(now_ms(), &l, &legs) {
      // the row is marked where it stands, in every tab holding it; youtube's mark links to the channel that told it
      let yt = self.live.joins.youtube_of(&row);
      let mut redone = false;
      for t in self.tabs.iter_mut() {
        for v in t.views() {
          redone |= v.join_row(&row, &also, yt.as_deref());
        }
      }
      if redone {
        self.wake();
        return;
      }
    }
    if let Some((title, body)) = self.stream_alert(&l)
      && self.live_pace.offer(std::time::Instant::now())
    {
      let chan: Box<str> = (*l.channel).into();
      let click = if l.tone == Tone::Online { Click::Live(l.platform, chan) } else { Click::Channel(l.platform, chan) };
      notify::send_click("went-live", &title, &body, click);
    }
    // in every chat tab (ext: wherever you are reading), followed channels too; only the channel's own
    // tab turns yellow
    let own = self.tabs_with(l.platform, &l.channel);
    let mut m = self.stream_row(&l);
    if matches!(l.tone, Tone::Online | Tone::Switch) {
      // a counter, not the clock: two go-lives in one millisecond must not share a row
      static ROW_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
      let row = format!("golive:{}", ROW_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
      self.live.joins.open(now_ms(), &l, &legs, &row);
      m.extra().row = row.into();
    }
    // the title's emotes are the streamer's own room's: asked once (bounded, kept), words till it lands
    if let Some(leg) = m.x.as_deref().and_then(|x| x.title.clone())
      && self.res.emotes.titles.want(&leg)
    {
      self.net.send(Cmd::TitleRoom(leg));
    }
    // a hype train is ONE line: its start, re-worded in place by every standing frame after it (a room with no such
    // line left on screen gets a new one, which the next frame rewrites). its end is a line of its own
    if let Some(train) = l.train {
      let key = (l.platform, l.channel.clone());
      if train == Train::Ended {
        self.train_rows.remove(&key);
      } else {
        if self.train_rows.len() >= 500 {
          self.train_rows.clear();
        }
        match self.train_rows.get(&key).cloned().filter(|_| train == Train::Standing) {
          Some(id) => {
            m.id = id.clone();
            let mut redone = false;
            for &i in &own {
              for v in self.tabs[i].views() {
                redone |= v.replace(&id, m.clone());
              }
            }
            if redone {
              self.wake();
              return;
            }
          }
          None => {
            // a counter, not the clock: two trains in one millisecond must not share a line
            static TRAIN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = TRAIN_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            m.id = format!("train:{}:{}:{n}", l.platform.name(), l.channel).into();
            self.train_rows.insert(key, m.id.clone());
          }
        }
      }
    }
    // a room's other news stays in its own tab (ext: the live channel's buffer)
    let everywhere = matches!(l.tone, Tone::Online | Tone::Offline | Tone::Switch);
    for i in 0..self.tabs.len() {
      if own.contains(&i) {
        self.say_line(i, m.clone(), l.tone);
      } else if everywhere && !self.tabs[i].sources.is_empty() {
        self.put_line(i, m.clone());
      }
    }
    // a go-live and the switch into its game are one stream start: only the go-live line stays, whichever came first
    if matches!(l.tone, Tone::Online | Tone::Switch) {
      self.drop_start_echoes(l.platform, &l.person());
    }
  }

  // the switch lines of one stream start that only echo its go-live come out of every chat (ChatView::drop_start_echoes)
  fn drop_start_echoes(&mut self, p: Platform, login: &str) {
    let mut gone = false;
    for t in self.tabs.iter_mut() {
      for v in t.views() {
        gone |= v.drop_start_echoes(p, login) > 0;
      }
    }
    if gone {
      self.wake();
    }
  }

  // a channel already live when its history loaded: twitch says since when (the /status query), and its
  // "went live" line goes in at that time if the history reaches back that far. the realtime line only
  // comes for a go-live while we run (the ws holds back its first 90s), so a launch had none; one from
  // before the oldest line shown would just sit at the top, so there is none then either. history: no
  // notification, no yellow tab, and the line's id keeps a second answer from doubling it
  pub(super) fn ask_went_live(&mut self, chan: &str) {
    if self.set.ev_online && ident::twitch_login(chan) && self.live_asked.insert(chan.into()) {
      self.net.send(Cmd::StreamInfo(chan.into()));
    }
  }

  pub(super) fn history_went_live(&mut self, chan: &str, info: &Info) {
    let Some((_, start)) = info.live.filter(|&(_, t)| t > 0 && t <= now_ms()) else { return };
    if !self.set.ev_online {
      return;
    }
    let l = Line::went_live(Platform::Twitch, chan, &info.game);
    if self.fe_hides(&l) {
      return;
    }
    let mut m = self.stream_row(&l);
    m.ts = start;
    m.id = format!("went-live:{chan}:{start}").into();
    m.flags |= flag::HISTORY;
    for i in self.tabs_with(Platform::Twitch, chan) {
      let v = self.tabs[i].chat();
      if v.oldest_ts().is_some_and(|t| t <= start) {
        v.prepend(vec![m.clone()]);
        if i == self.active {
          self.wake();
        }
      }
    }
    self.drop_start_echoes(Platform::Twitch, chan);
  }

  // what an editor just did to the room's 7tv set (site seventv-events.js): one olive stream-event row per
  // change in each tab reading that room, the room's own news (its tab turns yellow when unwatched). the
  // words are the yellow label, the emote's names white, the editor's name on its cutout; no editor named, no
  // cutout. the set speaks, no platform does: a status row, so it wears no mark in a kick or youtube tab
  pub(super) fn say_emote_edits(&mut self, ch: &str, said: Vec<Said>) {
    let seg = |(text, emote): (String, bool)| Seg {
      text: text.into(),
      ink: if emote { theme::fg() } else { theme::label_olive() },
      bold: false,
    };
    for s in said {
      let mut m = Message::status(now_ms(), "");
      m.kind = MsgKind::Event;
      m.nick = s.who.into();
      m.color = theme::fg();
      let x = m.extra();
      x.head = s.head.into_iter().map(seg).collect();
      x.tail = s.tail.into_iter().map(seg).collect();
      for i in 0..self.tabs.len() {
        if self.tabs[i].sources.iter().any(|s| *s.1 == *ch) {
          self.say_line(i, m.clone(), Tone::Online);
        }
      }
    }
  }

  pub(super) fn on_moment(&mut self, platform: Platform, key: &str, text: &str) {
    if !self.set.moments || self.tabs_with(platform, key).is_empty() || self.fe_quiet(platform, key) {
      return;
    }
    if !self.moments.allow(now_ms(), platform, key) {
      return;
    }
    let mut m = Message::system(now_ms(), platform, format!("🌋 {text}"));
    m.color = color(Tone::Moment);
    // the callout names its own channel: youtube's logo links there in a tab that reads another
    m.stamp_feed(key);
    for i in 0..self.tabs.len() {
      if !self.tabs[i].sources.is_empty() {
        self.put_line(i, m.clone());
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::tabs::Kind;
  use crate::net::Net;

  fn line(tone: Tone, game: &str) -> Line {
    Line {
      platform: Platform::Twitch,
      channel: "x_q".into(),
      text: "".into(),
      tone,
      name: "x_q".into(),
      color: None,
      user_id: None,
      verb: "".into(),
      game: game.into(),
      title: "".into(),
      train: None,
    }
  }

  #[test]
  fn went_live_and_a_switch_read_a_dot_and_words_green_for_live_cyan_for_a_switch_and_only_went_live_carries_a_title() {
    let ink = |m: &Message| -> Vec<(String, u32)> {
      m.x.as_ref().unwrap().tail.iter().map(|s| (s.text.to_string(), s.ink)).collect()
    };
    let mut live = Line::went_live(Platform::Twitch, "x_q", "Chess");
    live.title = "rated blitz".into();
    assert_eq!(
      ink(&row(&live, theme::fg(), None)),
      [(" ● went live — Chess".into(), theme::green()), (" ·".into(), theme::fg())]
    );
    // the title is the row's words, read in its streamer's room (emotes/title.rs)
    let m = row(&live, theme::fg(), None);
    assert_eq!(&*m.body, "rated blitz");
    assert_eq!(m.x.as_ref().unwrap().title, Some((Platform::Twitch, "x_q".into())));
    // youtube has no room: the same words, no room to ask
    let mut yt = Line::went_live(Platform::Youtube, "UCabc", "Chess");
    yt.title = "rated blitz".into();
    let m = row(&yt, theme::fg(), None);
    assert_eq!((&*m.body, m.x.as_ref().unwrap().title.clone()), ("rated blitz", None));
    // a switch carries no title
    let mut sw = Line::switched(Platform::Twitch, "x_q", "Go", "Chess");
    sw.title = "opening theory".into();
    assert_eq!(ink(&row(&sw, theme::fg(), None)), [(" ● switched — Go".into(), theme::cyan())]);
    assert!(row(&sw, theme::fg(), None).body.is_empty(), "a switch has no title words");
    // a line with no title (history's start row, a switch) has no room to ask: only a live frame with a title does
    assert!(
      row(&Line::went_live(Platform::Twitch, "x_q", "Chess"), theme::fg(), None).x.as_ref().unwrap().title.is_none()
    );
    assert!(row(&sw, theme::fg(), None).x.as_ref().unwrap().title.is_none());
    // no title: the label alone; no game: `● went live`
    assert_eq!(ink(&row(&Line::went_live(Platform::Twitch, "x_q", "Chess"), theme::fg(), None)).len(), 1);
    assert_eq!(ink(&row(&Line::went_live(Platform::Twitch, "x_q", ""), theme::fg(), None))[0].0, " ● went live");
    // a went-offline line keeps `◆` in white
    let off = Line::new(Platform::Twitch, "x_q", "", None, Tone::Offline, "went offline");
    assert_eq!(ink(&row(&off, theme::fg(), None))[0].0, " ◆ went offline");
  }

  #[test]
  fn a_stream_event_lights_the_other_tab_unless_the_switch_is_off() {
    for on in [true, false] {
      let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
      app.set.tab_light = on;
      app.active = 0;
      app.on_stream(line(Tone::Switch, "chess"));
      let tab = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
      assert_eq!(app.tabs[tab].event, on, "tab_light {on}");
    }
  }

  #[test]
  fn going_live_notifies_only_when_away_and_on() {
    let (net, _asked) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let live = line(Tone::Online, "just chatting");
    assert_eq!(app.stream_alert(&live), None, "off by default");
    app.set.notify = true;
    app.focused = true;
    assert_eq!(app.stream_alert(&live), None, "not while you are looking");
    app.focused = false;
    assert_eq!(app.stream_alert(&live), Some(("x_q went live".into(), "just chatting".into())));
    assert_eq!(app.stream_alert(&line(Tone::Online, "")), Some(("x_q went live".into(), "".into())));
    assert_eq!(app.stream_alert(&line(Tone::Switch, "chess")), Some(("x_q switched game".into(), "chess".into())));
    for t in [Tone::Offline, Tone::Moment, Tone::Raid, Tone::Gift, Tone::Redeem, Tone::Hype, Tone::Shout] {
      assert_eq!(app.stream_alert(&line(t, "x")), None);
    }
  }

  fn texts(app: &mut App, tab: usize) -> Vec<String> {
    app.tabs[tab]
      .chat()
      .msgs()
      .map(|m| match m.x.as_ref() {
        Some(x) => format!("{}{}{}", x.head.iter().map(|s| &*s.text).collect::<String>(), m.nick, {
          x.tail.iter().map(|s| &*s.text).collect::<String>()
        }),
        None => m.body.to_string(),
      })
      .collect()
  }

  // a device with no heatsync login: the red dot's poll of the open tabs carries the game of each channel, and what
  // changed between two answers is the went-live and switched-to rows. the answer is heatsync's own recorded shape
  #[test]
  fn with_no_login_the_polled_tabs_get_went_live_and_switched_rows_once() {
    use crate::model::live_dots::{facts, parse};
    let rec: serde_json::Value =
      serde_json::from_str(include_str!("../../tests/fixtures/live_status_2026-12-28.json")).unwrap();
    let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into(), "primevideo".into()], false);
    app.active = 0;
    let ask: Vec<Box<str>> = vec!["fo_one".into(), "primevideo".into(), "x_q".into()];
    let answer = |app: &mut App, v: &serde_json::Value| {
      let a = parse(v);
      let asked = crate::model::live_dots::answered(&ask, &a.twitch_unknown);
      app.on_live_dots(
        [
          (Platform::Twitch, asked, a.twitch),
          (Platform::Kick, vec![], Some(vec![])),
          (Platform::Youtube, vec![], None),
        ],
        facts(v),
      );
    };
    let tab = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
    // the first answer only starts the book: two channels already live are no news
    answer(&mut app, &rec["answer"]);
    for t in 0..app.tabs.len() {
      assert!(texts(&mut app, t).is_empty(), "tab {t}");
    }
    // fo_one moves to another game, primevideo goes live, x_q stays: one row each, in every tab
    let mut next = rec["answer"].clone();
    next["live"] = serde_json::json!(["x_q", "fo_one", "primevideo"]);
    next["games"] =
      serde_json::json!({"x_q": "Virtual Casino", "fo_one": "Diablo II: Resurrected", "primevideo": "Movies"});
    answer(&mut app, &next);
    let want = ["fo_one ● switched — Diablo II: Resurrected", "primevideo ● went live — Movies"];
    for n in ["fo_one", "x_q", "primevideo"] {
      let t = tab(&app, n);
      assert_eq!(texts(&mut app, t), want, "{n}");
    }
    // the same answer again, and a socket frame for the same switch past the 60s text dedupe: nothing more
    answer(&mut app, &next);
    app.on_stream(Line::switched(Platform::Twitch, "fo_one", "Diablo II: Resurrected", "Just Chatting"));
    let t = tab(&app, "fo_one");
    assert_eq!(texts(&mut app, t).len(), 2);
    // a server that could not ask about a name says "unknown" and names nobody: that is no sign-off
    let mut hiccup = next.clone();
    hiccup["live"] = serde_json::json!([]);
    hiccup["unknown"] = serde_json::json!(["x_q", "fo_one", "primevideo"]);
    for _ in 0..3 {
      answer(&mut app, &hiccup);
    }
    answer(&mut app, &next);
    assert_eq!(texts(&mut app, t).len(), 2, "still live: nothing told, and no second go-live");
  }

  // heatsync sends a followed channel's line to every device, the one reading that channel's chat too: the room's frame
  // and the line are one change, whichever comes first, and a switch back to the game it left is news again
  #[test]
  fn the_rooms_frame_and_the_followed_line_are_one_row_either_way_round_and_a_switch_back_shows() {
    use crate::model::stream_events::{Ev, Gate, Kind};
    let frame = |kind, game: &str, prev: &str| Ev {
      kind,
      platform: Platform::Twitch,
      channel: "fo_one".into(),
      game: game.into(),
      prev_game: prev.into(),
      title: "".into(),
      color: None,
      user_id: None,
      fresh: false,
    };
    let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
    let mut gate = Gate::default();
    gate.start(0);
    let mut now = 1_000_000;
    let mut say = |app: &mut App, e: Ev| {
      now += 100;
      // every switch waits a moment for a go-live it may echo (HOLD_MS); these frames have no go-live, so the wait is up
      for l in gate.event(now, e).into_iter().chain(gate.due(now + 2_000)) {
        app.on_stream(l);
      }
    };
    // before the server change: the room's frame alone
    say(&mut app, frame(Kind::Update, "Diablo II", "Chess"));
    // after it: the room's frame first, then the line (with and without a previous game), a few seconds apart
    say(&mut app, frame(Kind::Update, "Diablo II", "Chess"));
    say(&mut app, frame(Kind::Update, "Diablo II", ""));
    let t = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    assert_eq!(texts(&mut app, t), ["fo_one ● switched — Diablo II"]);
    // the line first, then the room's frame
    say(&mut app, frame(Kind::Update, "Chess", "Diablo II"));
    say(&mut app, frame(Kind::Update, "Chess", "Diablo II"));
    say(&mut app, frame(Kind::Update, "Chess", ""));
    assert_eq!(texts(&mut app, t), ["fo_one ● switched — Diablo II", "fo_one ● switched — Chess"]);
    // and back to the game it left a moment ago: news again, inside the same minute
    say(&mut app, frame(Kind::Update, "Diablo II", "Chess"));
    say(&mut app, frame(Kind::Update, "Diablo II", "Chess"));
    assert_eq!(
      texts(&mut app, t),
      ["fo_one ● switched — Diablo II", "fo_one ● switched — Chess", "fo_one ● switched — Diablo II"]
    );
    // every other open tab has the same three rows
    let x = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
    assert_eq!(texts(&mut app, x).len(), 3);
  }

  // itsaident 12-31: a stream start told as a go-live and as a switch into the same game is one line, the go-live's,
  // whichever the page hears first; a real switch later (or into another game) is a row of its own
  #[test]
  fn a_go_live_and_the_switch_into_its_game_are_one_line_and_a_real_switch_still_shows() {
    let tab = |app: &App| app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    let go = |game: &str| Line::went_live(Platform::Twitch, "fo_one", game);
    let sw = |game: &str, prev: &str| Line::switched(Platform::Twitch, "fo_one", game, prev);
    for first_live in [true, false] {
      let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
      app.active = 0;
      if first_live {
        app.on_stream(go("Just Chatting"));
        app.on_stream(sw("just chatting", "Valorant"));
      } else {
        app.on_stream(sw("Just Chatting", "Valorant"));
        app.on_stream(go("Just Chatting"));
      }
      let t = tab(&app);
      assert_eq!(texts(&mut app, t), ["fo_one ● went live — Just Chatting"], "first_live {first_live}");
      let x = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
      assert_eq!(texts(&mut app, x).len(), 1, "the other tab holds one line too");
      // a real switch later is its own row; so is the switch back to the go-live's game after it
      app.on_stream(sw("Elden Ring", "Just Chatting"));
      app.on_stream(sw("Just Chatting", "Elden Ring"));
      assert_eq!(
        texts(&mut app, t),
        ["fo_one ● went live — Just Chatting", "fo_one ● switched — Elden Ring", "fo_one ● switched — Just Chatting"],
        "first_live {first_live}"
      );
    }
  }

  // a channel live when its history loads gets its go-live at the stream's own start, and the switch the history brings
  // for the same minute is its echo: one line, in either arrival order
  #[test]
  fn a_history_switch_at_the_stream_start_is_the_go_lives_echo_either_way_round() {
    use crate::model::status::Info;
    use crate::net::NetEvent;
    for info_first in [true, false] {
      let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
      let now = now_ms();
      let mut old = Message::system(now - 3 * 3_600_000, Platform::Twitch, "old");
      old.id = "old".into();
      app.on_net(NetEvent::Backfill("fo_one".into(), vec![crate::net::irc::Chat::Msg(old)]));
      let start = now - 2 * 3_600_000;
      let info = Info { name: "fo_one".into(), live: Some((900, start)), game: "Chess".into(), ..Info::default() };
      let hist = || vec![(start + 30_000, Line::switched(Platform::Twitch, "fo_one", "Chess", "Go"))];
      let a = move |app: &mut App| app.on_net(NetEvent::StreamInfo { chan: "fo_one".into(), info: Some(info.clone()) });
      let b = |app: &mut App| app.on_stream_history(hist());
      if info_first {
        a(&mut app);
        b(&mut app);
      } else {
        b(&mut app);
        a(&mut app);
      }
      let t = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
      let rows: Vec<String> = app.tabs[t]
        .chat()
        .msgs()
        .filter(|m| m.x.as_ref().is_some_and(|x| x.beat.is_some()))
        .map(|m| m.x.as_ref().unwrap().tail.iter().map(|s| s.text.to_string()).collect())
        .collect();
      assert_eq!(rows, [" ● went live — Chess"], "info_first {info_first}");
    }
  }

  // the went-live row and the switched row of one channel name the streamer alike: a line whose frame had no id takes
  // the id the channel's other line carried, so both draw the same badges and paint
  #[test]
  fn a_went_live_and_a_switched_row_of_one_channel_carry_the_same_streamer_id() {
    let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
    let mut live = Line::went_live(Platform::Twitch, "fo_one", "Chess");
    live.user_id = Some("41234".into());
    let sw = Line::switched(Platform::Twitch, "fo_one", "Go", "Chess");
    assert!(sw.user_id.is_none(), "the switch frame named no id");
    assert_eq!(&*app.stream_row(&live).user_id, "41234");
    assert_eq!(&*app.stream_row(&sw).user_id, "41234", "the switch row borrows the go-live's id");
    // another channel, or another platform, never borrows it
    let other = Line::switched(Platform::Twitch, "x_q", "Go", "Chess");
    assert_eq!(&*app.stream_row(&other).user_id, "");
    let kick = Line::switched(Platform::Kick, "fo_one", "Go", "Chess");
    assert_eq!(&*app.stream_row(&kick).user_id, "");
  }

  // one stream start is one row: kick says it first and draws at once, twitch saying it later adds its mark to that row
  // in place (the first title stays, no second row, no popup); ten minutes on, the other platform's telling is its own row
  #[test]
  fn a_go_live_told_by_two_platforms_is_one_row_wearing_both_marks_until_ten_minutes_pass() {
    let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
    app.active = 0;
    let told = |app: &mut App, p: Platform, tone: Tone, game: &str, title: &str| {
      let mut l = Line::new(
        p,
        "peanut",
        "",
        None,
        tone,
        &if tone == Tone::Online { format!("went live — {game}") } else { format!("switched — {game}") },
      );
      l.title = title.into();
      app.on_stream(l);
    };
    let rows = |app: &mut App, t: usize| -> Vec<(Platform, Vec<Platform>, String)> {
      app.tabs[t]
        .chat()
        .msgs()
        .map(|m| {
          let tail: String = m.x.as_ref().unwrap().tail.iter().map(|s| s.text.to_string()).collect();
          (m.platform, m.x.as_ref().unwrap().also.to_vec(), format!("{tail} {}", m.body))
        })
        .collect()
    };
    told(&mut app, Platform::Kick, Tone::Online, "Just Chatting", "kick title");
    let t = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    assert_eq!(rows(&mut app, t).len(), 1, "the first teller draws at once");
    told(&mut app, Platform::Twitch, Tone::Online, "Just Chatting", "twitch title");
    let got = rows(&mut app, t);
    assert_eq!(got.len(), 1, "no second row");
    assert_eq!((got[0].0, got[0].1.clone()), (Platform::Kick, vec![Platform::Twitch]));
    assert!(
      got[0].2.contains("kick title") && !got[0].2.contains("twitch title"),
      "the first title stays: {}",
      got[0].2
    );
    let x = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
    assert_eq!(rows(&mut app, x)[0].1, vec![Platform::Twitch], "every tab holding the row got the mark");
    // the same switch told by both joins the one switch row; a different game is a row of its own
    told(&mut app, Platform::Kick, Tone::Switch, "Dune", "");
    told(&mut app, Platform::Twitch, Tone::Switch, "Dune", "");
    told(&mut app, Platform::Twitch, Tone::Switch, "Stonewards", "");
    let got = rows(&mut app, t);
    assert_eq!(got.len(), 3, "go-live, one joined switch, one other switch");
    assert_eq!(got[1].1, vec![Platform::Twitch]);
    assert!(got[2].1.is_empty());
    // past the window a platform's telling is a row of its own
    let mut late = App::new(Net::tap().0, vec!["fo_one".into()], false);
    late.active = 0;
    let lt = late.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    told(&mut late, Platform::Kick, Tone::Online, "Chess", "");
    late.live.joins = Default::default();
    told(&mut late, Platform::Twitch, Tone::Online, "Chess", "");
    assert_eq!(rows(&mut late, lt).len(), 2);
  }

  #[test]
  fn a_followed_channels_switch_lands_in_every_open_tab_and_the_switch_turns_it_off() {
    let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
    app.active = 0;
    let l = Line::new(Platform::Twitch, "gamesdonequick", "", None, Tone::Switch, "switched — Super Metroid");
    app.on_stream(l.clone());
    for name in ["fo_one", "x_q"] {
      let tab = app.tabs.iter().position(|t| &*t.name == name).unwrap();
      assert_eq!(texts(&mut app, tab), ["gamesdonequick ● switched — Super Metroid"], "{name}");
    }
    let mut off = App::new(Net::tap().0, vec!["fo_one".into()], false);
    off.set.ev_game = false;
    off.on_stream(l);
    let tab = off.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    assert!(texts(&mut off, tab).is_empty());
  }

  #[test]
  fn a_hot_chat_callout_lands_in_every_open_tab_for_a_channel_you_have_a_tab_for() {
    let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
    app.active = 0;
    app.on_moment(Platform::Twitch, "x_q", "x_q chat is exploding — 24 msgs/30s (usually ~3)");
    let tabs: Vec<usize> =
      ["fo_one", "x_q"].iter().map(|n| app.tabs.iter().position(|t| &*t.name == *n).unwrap()).collect();
    for &tab in &tabs {
      assert_eq!(texts(&mut app, tab), ["🌋 x_q chat is exploding — 24 msgs/30s (usually ~3)"], "tab {tab}");
    }
    // a second inside ten minutes, a channel with no tab, and the switch off: nothing more
    app.on_moment(Platform::Twitch, "x_q", "again");
    app.on_moment(Platform::Twitch, "stranger", "x");
    app.set.moments = false;
    app.on_moment(Platform::Twitch, "fo_one", "x");
    assert_eq!(texts(&mut app, tabs[0]).len(), 1);
  }

  // the mentions tab holds the lines that ping you and nothing else: no stream line of any tone and no hot-chat
  // callout reaches it, whether the channel is a tab or not, and it holds none of them after the tab is opened
  #[test]
  fn the_mentions_tab_never_holds_news() {
    let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
    let m = app.tab_of(Kind::Mentions).expect("mentions is open");
    for tone in [
      Tone::Online,
      Tone::Offline,
      Tone::Switch,
      Tone::Moment,
      Tone::Raid,
      Tone::Gift,
      Tone::Redeem,
      Tone::Pred,
      Tone::Hype,
      Tone::Shout,
    ] {
      for active in [0, m] {
        app.active = active;
        app.on_stream(line(tone, "Super Metroid"));
      }
    }
    app.on_stream_history(vec![(1, line(Tone::Online, "Super Metroid"))]);
    app.on_moment(Platform::Twitch, "x_q", "x_q chat is exploding — 24 msgs/30s (usually ~3)");
    assert_eq!(texts(&mut app, m), Vec::<String>::new());
    // and the tabs for the channel did get them: the filter is the mentions tab's, not a dead path
    let room = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
    assert!(!texts(&mut app, room).is_empty());
  }

  #[test]
  fn a_hostile_channel_name_is_escaped_and_bounded() {
    let (net, _asked) = Net::tap();
    let mut app = App::new(net, vec![], false);
    app.set.notify = true;
    app.focused = false;
    let mut l = line(Tone::Online, "");
    l.channel = format!("<b>\n{}", "z".repeat(100)).into();
    let (title, _) = app.stream_alert(&l).unwrap();
    assert!(title.starts_with("&lt;b&gt; zzz") && title.len() < 70, "{title}");
  }

  #[test]
  fn a_channel_live_when_its_history_loads_gets_its_went_live_line_in_place() {
    use crate::model::status::Info;
    use crate::net::{NetEvent, irc::Chat};
    let (net, mut asked) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let now = now_ms();
    let said = |id: &str, ago: i64| {
      let mut m = Message::system(now - ago, Platform::Twitch, id);
      m.id = id.into();
      Chat::Msg(m)
    };
    app.on_net(NetEvent::Backfill("fo_one".into(), vec![said("old", 3 * 3_600_000), said("new", 3_600_000)]));
    let asks: Vec<_> =
      std::iter::from_fn(|| asked.try_recv().ok()).filter(|c| matches!(c, Cmd::StreamInfo(_))).collect();
    assert_eq!(asks.len(), 1, "asked once, when the history landed");
    let live =
      |ago: i64| Info { name: "Fo_one".into(), live: Some((900, now - ago)), game: "Chess".into(), ..Info::default() };
    app.on_net(NetEvent::StreamInfo { chan: "fo_one".into(), info: Some(live(2 * 3_600_000)) });
    let tab = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    let rows = |app: &mut App| -> Vec<String> {
      app.tabs[tab]
        .chat()
        .msgs()
        .map(|m| {
          if m.id.starts_with("went-live") {
            m.x.as_ref().map(|x| x.tail.iter().map(|s| s.text.to_string()).collect()).unwrap_or_default()
          } else {
            m.id.to_string()
          }
        })
        .collect()
    };
    assert_eq!(rows(&mut app), ["old", " ● went live — Chess", "new"], "at the time it went live");
    // the status screen asking again changes nothing; nor does a second answer
    app.on_net(NetEvent::StreamInfo { chan: "fo_one".into(), info: Some(live(2 * 3_600_000)) });
    assert_eq!(rows(&mut app).len(), 3);
    // a go-live from before the oldest line shown would just sit on top: none
    let mut app2 = App::new(Net::tap().0, vec!["fo_one".into()], false);
    app2.on_net(NetEvent::Backfill("fo_one".into(), vec![said("new", 3_600_000)]));
    app2.on_net(NetEvent::StreamInfo { chan: "fo_one".into(), info: Some(live(5 * 3_600_000)) });
    assert_eq!(app2.tabs[tab].chat().msgs().count(), 1);
    // went-live lines off: nothing is asked
    let (net, mut asked) = Net::tap();
    let mut app3 = App::new(net, vec!["fo_one".into()], false);
    app3.set.ev_online = false;
    app3.on_net(NetEvent::Backfill("fo_one".into(), vec![said("new", 3_600_000)]));
    assert!(!std::iter::from_fn(|| asked.try_recv().ok()).any(|c| matches!(c, Cmd::StreamInfo(_))));
  }

  fn last(app: &App) -> Message {
    app.tabs.iter().find(|t| &*t.name == "fo_one").unwrap().view.last_msg().unwrap().clone()
  }

  #[test]
  fn the_name_is_the_lowercase_login() {
    let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
    app.on_stream(Line::went_live(Platform::Twitch, "X_Q", "chess"));
    let m = last(&app);
    assert_eq!((&*m.nick, &*m.login), ("x_q", "x_q"));
    let mut l = line(Tone::Switch, "chess");
    l.name = "X_Q".into();
    app.on_stream(l);
    assert_eq!(&*last(&app).nick, "x_q", "a frame's display casing is not used");
  }

  #[test]
  fn a_frame_coloured_row_gains_its_id_and_keeps_its_colour() {
    use crate::model::card::Info;
    let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
    let mut l = line(Tone::Switch, "chess");
    l.color = Some(0x00ff00);
    app.on_stream(l);
    let m = last(&app);
    assert_eq!((m.color, &*m.user_id), (color::readable(0x00ff00), ""));
    assert!(app.res.chatters.take_wanted().contains(&(Platform::Twitch, "x_q".into())), "the lookup is queued");
    app.learn_card(
      Platform::Twitch,
      "x_q",
      Ok(Info { color: Some(0xff0000), twitch_id: Some(4242), ..Info::default() }),
    );
    let m = last(&app);
    assert_eq!((m.color, &*m.user_id), (color::readable(0x00ff00), "4242"));
  }

  #[test]
  fn a_kick_row_wears_a_kick_paint_id() {
    use crate::cosmetics::id::PaintId;
    use crate::model::card::Info;
    let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
    let mut l = line(Tone::Switch, "chess");
    l.platform = Platform::Kick;
    app.on_stream(l);
    assert_eq!(PaintId::of_message(&last(&app)), None);
    // a same-named twitch lookup is not theirs
    app.learn_card(Platform::Twitch, "x_q", Ok(Info { twitch_id: Some(5), ..Info::default() }));
    assert_eq!(PaintId::of_message(&last(&app)), None);
    app.learn_card(Platform::Kick, "x_q", Ok(Info { kick_id: Some(77), ..Info::default() }));
    assert_eq!(PaintId::of_message(&last(&app)), Some(PaintId::Kick(77)));
  }

  #[test]
  fn a_frame_user_id_seats_the_paint_at_once() {
    use crate::cosmetics::id::PaintId;
    let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
    let mut l = line(Tone::Switch, "chess");
    l.user_id = Some("123".into());
    app.on_stream(l);
    assert_eq!(PaintId::of_message(&last(&app)), Some(PaintId::Twitch(123)));
  }

  #[test]
  fn history_replays_switched_and_offline_at_their_times_and_never_online() {
    let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
    app.set.ev_offline = true;
    let now = now_ms();
    let mut sw = line(Tone::Switch, "chess");
    sw.verb = "◆ switched — ".into();
    let mut off = line(Tone::Offline, "");
    off.verb = "◆ went offline".into();
    let on = line(Tone::Online, "chess");
    app.on_stream_history(vec![(now - 600_000, sw.clone()), (now - 300_000, off), (now - 200_000, on)]);
    let tab = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    let words = |app: &mut App| -> Vec<String> {
      app.tabs[tab]
        .chat()
        .msgs()
        .map(|m| m.x.as_ref().unwrap().tail.iter().map(|s| s.text.to_string()).collect())
        .collect()
    };
    assert_eq!(words(&mut app), [" ● switched — chess", " ◆ went offline"]);
    let ts: Vec<i64> = app.tabs[tab].chat().msgs().map(|m| m.ts).collect();
    assert_eq!(ts, [now - 600_000, now - 300_000]);
    assert!(!app.tabs[tab].event, "no tab light");
    // a second replay (a reconnect) and a live twin do not double: the channel was told to be on chess, so a switch to
    // chess is the same news ten minutes on as it is a second later (this pinned a second row for the live line, which
    // is how venalis's switch drew twice, live and from catch-up)
    app.on_stream_history(vec![(now - 600_000, sw.clone())]);
    app.on_stream(sw.clone());
    assert_eq!(words(&mut app).len(), 2, "the replay's row stands for the live line");
    app.on_stream_history(vec![(now, sw)]);
    assert_eq!(words(&mut app).len(), 2, "a replay next to a live line of the same game is skipped");
    // the other way round: a replay after a live line is skipped however old, and a real switch away still shows
    let mut b = App::new(Net::tap().0, vec!["fo_one".into()], false);
    let mut live = line(Tone::Switch, "Just Chatting");
    live.verb = "◆ switched — ".into();
    b.on_stream(live.clone());
    b.on_stream_history(vec![(now - 120_000, live.clone())]);
    let t = b.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    assert_eq!(b.tabs[t].chat().msgs().count(), 1, "live first, replay a couple of minutes older: one row");
    let mut other = line(Tone::Switch, "Elden Ring");
    other.verb = "◆ switched — ".into();
    b.on_stream_history(vec![(now - 100_000, other)]);
    assert_eq!(b.tabs[t].chat().msgs().count(), 2, "another game's replay is its own row");
  }
}

#[cfg(test)]
mod emote_notice_tests {
  use super::*;
  use crate::emotes::live::parse;
  use crate::net::{Net, NetEvent};
  use serde_json::{Value, json};

  fn pushed(id: &str, name: &str) -> Value {
    json!({"key": "emotes", "value": {"id": id, "name": name}})
  }

  fn send(app: &mut App, body: Value) {
    let (_, d) = parse(&body).unwrap();
    app.on_net(NetEvent::EmoteDelta("fo_one".into(), d));
  }

  fn rows(app: &mut App) -> Vec<String> {
    let tab = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    app.tabs[tab]
      .chat()
      .msgs()
      .filter(|m| m.kind == MsgKind::Event)
      .map(|m| {
        let x = m.x.as_ref().unwrap();
        let words = |v: &[Seg]| v.iter().map(|s| s.text.to_string()).collect::<String>();
        format!("{}{}{}", words(&x.head), m.nick, words(&x.tail))
      })
      .collect()
  }

  fn app() -> App {
    App::new(Net::tap().0, vec!["fo_one".into()], false)
  }

  #[test]
  fn an_add_says_who_and_what_once() {
    let mut app = app();
    let body = json!({"id": "SET1", "actor": {"display_name": "Ed"}, "pushed": [pushed("A1", "cat")]});
    send(&mut app, body.clone());
    assert_eq!(rows(&mut app), ["Ed added 7TV emote cat"]);
    send(&mut app, body);
    assert_eq!(rows(&mut app).len(), 1, "the same event twice is one row");
  }

  #[test]
  fn a_rename_carries_the_old_name_and_a_remove_the_held_one() {
    let mut app = app();
    send(&mut app, json!({"id": "SET1", "pushed": [pushed("A1", "cat")]}));
    let rename = json!({"id": "SET1", "actor": {"username": "ed"}, "updated": [pushed("A1", "Cat")]});
    send(&mut app, rename.clone());
    send(&mut app, rename);
    let gone =
      json!({"id": "SET1", "actor": {"username": "ed"}, "pulled": [{"key": "emotes", "old_value": {"id": "A1"}}]});
    send(&mut app, gone.clone());
    send(&mut app, gone);
    assert_eq!(rows(&mut app), ["added 7TV emote cat", "ed renamed 7TV emote cat → Cat", "ed removed 7TV emote Cat"]);
  }

  #[test]
  fn an_unknown_id_posts_nothing() {
    let mut app = app();
    send(&mut app, json!({"id": "SET1", "updated": [pushed("ZZ", "Cat")]}));
    send(&mut app, json!({"id": "SET1", "pulled": [{"key": "emotes", "old_value": {"id": "ZZ"}}]}));
    assert!(rows(&mut app).is_empty());
  }
}
