// which followed channels show their event lines (went live / switched / went offline): the settings screen
// that manages them (a list screen, app/lists.rs `Kind::Follows`) and the row menu's "hide events from <channel>".
// the SERVER holds the rule and applies it where follow events are sent (model/followevents.rs has the editing
// half of it); this edits the two account settings, one write at a time so two quick clicks can never land
// out of order, and shows what the server says it kept. the server's filter never sees a joined room's own frame,
// so the list is also read here (at sign-in, on a reconnect, when another device saves it) and `fe_hides` applies it
// to every yellow line, whichever door it came by
use winit::keyboard::{Key, NamedKey};

use super::App;
use super::screen::Target;
use crate::i18n::{f, t};
use crate::model::followevents::{self as fe, Channels, MAX_CHANNELS, Row};
use crate::model::message::Platform;
use crate::net::followevents::{Fail, Got, Op, Why};
use crate::net::{Cmd, social};
use crate::store;
use crate::ui::sheet::L;
use crate::ui::theme;

// what the account says, as far as we have read it
#[derive(Clone, Default)]
pub(super) struct State {
  // the twitch follows (login, name): None until they came, or why they did not
  pub follows: Option<Result<Vec<(String, String)>, Why>>,
  pub channels: Channels,
  pub games: Vec<String>,
  // a write is out; what changed meanwhile goes after it
  busy: bool,
  want_channels: bool,
  want_games: bool,
  signed_in: bool,
  // signed out: the channels hidden on this device (kept in DEVICE, moved to the account at login)
  pub device: Channels,
}

// the file the device's hidden channels are kept in
const DEVICE: &str = "followeventshidden";

impl State {
  // what the device kept from last time
  pub(super) fn kept() -> State {
    State { device: store::read(DEVICE).map(|t| fe::device_parse(&t)).unwrap_or_default(), ..State::default() }
  }
}

// one selectable line of the screen
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Slot {
  Search,
  All(bool),
  Chan(String),
  Game(String),
  AddGame,
}

// what the screen holds: the account's state, and the search being typed
#[derive(Clone, Default)]
pub(super) struct View {
  pub st: State,
  pub query: String,
  // the box under the list is the search (true) or a game being added (false)
  pub search: bool,
}

// does `list` hide this channel; a name that is no channel key is never hidden here
fn quiet(list: &Channels, p: Platform, channel: &str) -> bool {
  fe::key(p, channel).is_some_and(|k| !list.shown(&k))
}

impl View {
  fn rows(&self) -> Vec<Row> {
    let follows = self.st.follows.as_ref().and_then(|r| r.as_ref().ok()).map_or(&[][..], Vec::as_slice);
    fe::rows(follows, &self.st.channels.list)
  }

  pub(super) fn shown(&self) -> Vec<Row> {
    fe::filter(&self.rows(), &self.query)
  }

  pub(super) fn slots(&self) -> Vec<Slot> {
    let mut v = vec![Slot::Search, Slot::All(true), Slot::All(false)];
    v.extend(self.shown().into_iter().map(|r| Slot::Chan(r.key)));
    v.extend(self.st.games.iter().cloned().map(Slot::Game));
    v.push(Slot::AddGame);
    v
  }

  // what is said where the list would be, when it can't be
  fn status(&self) -> Option<&'static str> {
    if !self.st.signed_in {
      return Some(t("settings.fe.device_note"));
    }
    match &self.st.follows {
      None => Some(t("settings.fe.loading")),
      Some(Err(Why::NoTwitch)) => Some(t("settings.fe.no_twitch")),
      Some(Err(Why::Relink)) => Some(t("settings.fe.relink")),
      Some(Err(Why::Failed)) => Some(t("settings.fe.failed")),
      Some(Ok(_)) if self.shown().is_empty() => Some(t("settings.fe.none")),
      Some(Ok(_)) => None,
    }
  }

  pub(super) fn lines(&self) -> (Vec<L>, Vec<Target>) {
    let dim = |a: &str| L::Tint { a: a.to_owned(), b: String::new(), ink: theme::dim() };
    let all = self.rows();
    let shown = self.shown();
    let head = f("settings.fe.count", &[("shown", &shown.len().to_string()), ("total", &all.len().to_string())]);
    let mut lines = vec![L::Head(format!("{} · {head}", t("settings.fe.channels")))];
    let mut marks = vec![Target::None];
    let mut at = 0;
    let mut put = |l: L, to_slot: bool, lines: &mut Vec<L>, marks: &mut Vec<Target>| {
      lines.push(l);
      marks.push(if to_slot {
        at += 1;
        Target::Item(at - 1)
      } else {
        Target::None
      });
    };
    let row = |a: String, b: &str, pill| L::Row { a, b: b.to_owned(), pill };
    let search = if self.query.is_empty() { t("settings.fe.search").to_owned() } else { format!("/ {}", self.query) };
    put(row(search, "/", None), true, &mut lines, &mut marks);
    put(row(t("settings.fe.check_all").into(), "c", None), true, &mut lines, &mut marks);
    put(row(t("settings.fe.uncheck_all").into(), "u", None), true, &mut lines, &mut marks);
    for r in &shown {
      let note = if r.key == r.label.to_lowercase() { "" } else { r.key.as_str() };
      put(row(r.label.clone(), note, Some(self.st.channels.shown(&r.key))), true, &mut lines, &mut marks);
    }
    if let Some(s) = self.status() {
      put(dim(s), false, &mut lines, &mut marks);
    }
    let new = if self.st.channels.only { "settings.fe.new_hidden" } else { "settings.fe.new_shown" };
    put(dim(t(new)), false, &mut lines, &mut marks);
    put(L::Head(t("settings.fe.games").into()), false, &mut lines, &mut marks);
    put(
      dim(t(if self.st.games.is_empty() { "settings.fe.games_all" } else { "settings.fe.games_hint" })),
      false,
      &mut lines,
      &mut marks,
    );
    for g in &self.st.games {
      put(row(g.clone(), "x", None), true, &mut lines, &mut marks);
    }
    lines.push(row(t("settings.fe.game_ph").into(), "a", None));
    marks.push(Target::AddItem);
    (lines, marks)
  }
}

impl App {
  // signed in, ask for the follows and both lists; the screen shows what has come
  pub(super) fn fe_load(&mut self) {
    self.fe.signed_in = self.me.is_some();
    if self.me.is_some() {
      self.net.send(Cmd::Social(social::Cmd::FollowEvents(Op::Load)));
    }
    self.fe_sync();
  }

  // logged out, or another account over this one: its lists are not the next one's
  pub(super) fn fe_forget(&mut self) {
    self.fe = State { device: std::mem::take(&mut self.fe.device), ..State::default() };
    self.fe_sync();
  }

  pub(super) fn fe_sync(&mut self) {
    let mut st = self.fe.clone();
    st.signed_in = self.me.is_some();
    // signed out the checklist is the channels hidden on this device: each one a row to show again
    if self.me.is_none() {
      st.channels = st.device.clone();
      st.follows = Some(Ok(Vec::new()));
    }
    if let Some(l) = self.ls() {
      l.fe.st = st;
    }
  }

  fn fe_slot(&mut self, i: usize) -> Option<Slot> {
    self.ls().and_then(|l| l.fe.slots().into_iter().nth(i))
  }

  fn fe_note(&mut self, text: String) {
    self.list_note(text);
  }

  pub(super) fn on_follow_events(&mut self, res: Result<Got, Fail>) {
    if self.me.is_none() {
      return;
    }
    match res {
      Ok(Got::Loaded { follows, channels, games }) => {
        self.fe.follows = Some(follows);
        self.fe_adopt(channels, games);
      }
      Ok(Got::Lists { channels, games }) => {
        // lines already drawn stay (the site drops them only for the hide made on that screen): hiding stops new ones
        self.fe_adopt(channels, games);
      }
      Ok(Got::Saved { channels, games }) => {
        self.fe.busy = false;
        if !self.fe.want_channels
          && let Some(c) = channels
        {
          self.fe.channels = c;
        }
        if !self.fe.want_games
          && let Some(g) = games
        {
          self.fe.games = g;
        }
        self.fe_flush();
      }
      Ok(Got::Hidden(channel)) => {
        self.fe_hidden_done(&channel);
        return;
      }
      Ok(Got::Merged(done)) => {
        self.fe_merged(done);
        return;
      }
      Err(why) => {
        // only a failed write leaves the screen ahead of the server; a failed read or hide changes nothing here
        let was_write = std::mem::take(&mut self.fe.busy);
        self.fe_flush();
        let words = match why {
          Fail::Auth => t("app.login_first_ctrl_l").to_owned(),
          Fail::Full => f("settings.fe.full", &[("n", &MAX_CHANNELS.to_string())]),
          Fail::Limited => t("app.follow.limited").to_owned(),
          Fail::Other => t("settings.fe.failed_save").to_owned(),
        };
        if self.ls().is_some() {
          self.fe_note(words);
        } else {
          self.say(words);
        }
        if was_write && self.ls().is_some() && !self.fe.busy {
          self.fe_load();
        }
      }
    }
    self.fe_sync();
    self.wake();
  }

  // the two lists as the account holds them. what we changed and have not sent yet is newer than what the server held
  fn fe_adopt(&mut self, channels: Option<Channels>, games: Option<Vec<String>>) {
    if !self.fe.want_channels
      && let Some(c) = channels
    {
      self.fe.channels = c;
    }
    if !self.fe.want_games
      && let Some(g) = games
    {
      self.fe.games = g;
    }
  }

  // signed in, read the two lists alone: at sign-in, when the socket is back (a change sent while it was away is never
  // replayed), and when another copy of the account changed them (`site-settings:patch`). without it the lists are only
  // known once the checklist screen has been opened, and every yellow line of a channel hidden elsewhere was drawn
  pub(super) fn fe_read_lists(&mut self) {
    if self.me.is_some() {
      self.net.send(Cmd::Social(social::Cmd::FollowEvents(Op::Lists)));
    }
  }

  // does the list hide this channel's yellow lines: the account's, signed in; this device's, signed out. one answer for
  // every door a line comes by (the server's follow frame, the room's own frame, the poll, the replay), a tab's own
  // channel included. never decides for a channel it cannot key
  pub(super) fn fe_quiet(&self, p: Platform, channel: &str) -> bool {
    quiet(if self.me.is_some() { &self.fe.channels } else { &self.fe.device }, p, channel)
  }

  // does the person's list hide this line: the channel's own yellow kinds (went live, switched, offline, a hot-chat spike,
  // raids and shoutouts). what the channel's points, subs, predictions and hype train say is not an "event line" of the list
  pub(super) fn fe_hides(&self, l: &crate::model::stream_events::Line) -> bool {
    use crate::model::stream_events::Tone;
    let list = if self.me.is_some() { &self.fe.channels } else { &self.fe.device };
    matches!(l.tone, Tone::Online | Tone::Offline | Tone::Switch | Tone::Moment | Tone::Raid | Tone::Shout)
      && (quiet(list, l.platform, &l.channel)
        // a youtube line names its channel by the UC id as often as by handle: the list may hold either
        || (l.platform == Platform::Youtube && l.user_id.as_deref().is_some_and(|id| quiet(list, l.platform, id))))
  }

  // send the next write, if one waits and none is out
  fn fe_flush(&mut self) {
    if self.fe.busy {
      return;
    }
    let op = if self.fe.want_channels {
      self.fe.want_channels = false;
      Op::Channels(self.fe.channels.clone())
    } else if self.fe.want_games {
      self.fe.want_games = false;
      Op::Games(self.fe.games.clone())
    } else {
      return;
    };
    self.fe.busy = true;
    self.net.send(Cmd::Social(social::Cmd::FollowEvents(op)));
  }

  fn fe_apply(&mut self, next: Option<Channels>) {
    match next {
      None => self.fe_note(f("settings.fe.full", &[("n", &fe::MAX_CHANNELS.to_string())])),
      Some(c) if self.me.is_none() => self.fe_device_set(c),
      Some(c) => {
        self.fe.channels = c;
        self.fe.want_channels = true;
        self.fe_flush();
        self.fe_sync();
      }
    }
  }

  fn fe_toggle(&mut self, key: &str) {
    let mine = if self.me.is_none() { &self.fe.device } else { &self.fe.channels };
    let on = mine.shown(key);
    self.fe_apply(mine.set(&[key], !on, false));
  }

  // signed out the hidden list is the device's: kept in a file, and a hide is only ever "hidden" (no mode)
  fn fe_device_set(&mut self, c: Channels) {
    self.fe.device = Channels { only: false, list: c.list };
    let _ = store::write(DEVICE, &fe::device_text(&self.fe.device));
    self.fe_sync();
    self.wake();
  }

  // check all / uncheck all: what the search shows, or everything when nothing is typed
  fn fe_all(&mut self, shown: bool) {
    // signed out there is only the hidden list: check all shows every one of them again, uncheck all has nothing to do
    if self.me.is_none() {
      if shown {
        self.fe_device_set(Channels::default());
      }
      return;
    }
    let Some(v) = self.ls().map(|l| l.fe.clone()) else { return };
    let typed = !v.query.trim().is_empty();
    let rows = v.shown();
    let keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
    self.fe_apply(self.fe.channels.set(&keys, shown, !typed));
  }

  fn fe_games_set(&mut self, games: Vec<String>) {
    self.fe.games = games;
    self.fe.want_games = true;
    self.fe_flush();
    self.fe_sync();
  }

  fn fe_start(&mut self, search: bool) {
    let Some(s) = self.screen.as_mut() else { return };
    let Some(l) = s.ls.as_deref_mut() else { return };
    (l.adding, s.typing, l.fe.search) = (true, true, search);
    l.add.set_text(if search { l.fe.query.clone() } else { String::new() });
    l.add.end();
    l.msg.clear();
  }

  // enter on the typed line: a search is kept and typing ends, a game is added
  pub(super) fn fe_enter(&mut self) {
    let Some(l) = self.ls() else { return };
    if l.fe.search {
      l.adding = false;
      if let Some(s) = self.screen.as_mut() {
        s.typing = false;
      }
      return;
    }
    let typed = l.add.text.clone();
    match fe::with_game(&self.fe.games, &typed) {
      Some(g) => {
        self.fe_games_set(g);
        if let Some(l) = self.ls() {
          l.add.set_text(String::new());
          l.add.home();
        }
      }
      None => {
        let said = if typed.trim().is_empty() {
          String::new()
        } else {
          f("settings.fe.games_full", &[("n", &fe::MAX_GAMES.to_string())])
        };
        self.fe_note(said);
      }
    }
  }

  // the search box is typed into: the list narrows as it goes
  pub(super) fn fe_typed(&mut self) {
    if let Some(l) = self.ls().filter(|l| l.fe.search) {
      l.fe.query = l.add.text.clone();
    }
  }

  // enter / a click on a line
  pub(super) fn fe_pick(&mut self, t: Target) {
    match t {
      Target::AddItem => self.fe_start(false),
      Target::Item(i) => match self.fe_slot(i) {
        Some(Slot::Search) => self.fe_start(true),
        Some(Slot::All(on)) => self.fe_all(on),
        Some(Slot::Chan(k)) => self.fe_toggle(&k),
        Some(Slot::AddGame) => self.fe_start(false),
        Some(Slot::Game(_)) | None => {}
      },
      _ => {}
    }
  }

  // the screen's keys while it lists follow events. true = spent
  pub(super) fn fe_key(&mut self, key: &Key<&str>) -> bool {
    if self.mods.control_key() || self.mods.alt_key() {
      return false;
    }
    let slot = match self.screen.as_ref().and_then(|s| s.target()) {
      Some(Target::Item(i)) => self.fe_slot(i),
      _ => None,
    };
    match key {
      Key::Character("/") => self.fe_start(true),
      Key::Character("a") => self.fe_start(false),
      Key::Character("c") => self.fe_all(true),
      Key::Character("u") => self.fe_all(false),
      Key::Character("x") | Key::Named(NamedKey::Delete) | Key::Named(NamedKey::Space) | Key::Character(" ") => {
        match slot {
          Some(Slot::Chan(k)) => self.fe_toggle(&k),
          Some(Slot::Game(g)) if !matches!(key, Key::Named(NamedKey::Space) | Key::Character(" ")) => {
            self.fe_games_set(fe::without_game(&self.fe.games, &g));
          }
          _ => return false,
        }
      }
      _ => return false,
    }
    true
  }

  // the row menu's item on a went-live / switched / offline line: stop that channel's event lines
  pub(super) fn fe_hide_selected(&mut self) {
    let Some((p, channel)) = self
      .tabs
      .get(self.active)
      .and_then(|t| t.view.selected_event())
      .map(|m| (m.platform, m.login.trim_start_matches('@').to_owned()))
    else {
      return;
    };
    let Some(key) = fe::key(p, &channel) else { return };
    if self.me.is_none() {
      // no account to hold the rule: this device does, and the lines already here go
      return match self.fe.device.set(&[&key], false, false).filter(|c| c.list.len() <= fe::DEVICE_MAX) {
        Some(c) => {
          self.fe_device_set(c);
          self.fe_drop_lines(&channel);
          self.say(f("settings.fe.hidden_device", &[("channel", channel.trim_start_matches('@'))]));
        }
        None => self.say(f("settings.fe.full", &[("n", &fe::DEVICE_MAX.to_string())])),
      };
    }
    self.net.send(Cmd::Social(social::Cmd::FollowEvents(Op::Hide(p, channel.into()))));
  }

  // the server took the channel off: its lines already here go, and the toast says how to take it back
  fn fe_hidden_done(&mut self, channel: &str) {
    let name = channel.trim_start_matches('@');
    self.fe_drop_lines(name);
    // a read of the list as the server now holds it
    if self.ls().is_some() {
      self.fe_load();
    } else {
      self.fe.follows = None;
    }
    self.say(f("settings.fe.hidden", &[("channel", name)]));
    self.wake();
  }

  // a channel's event lines already in the tabs leave them
  fn fe_drop_lines(&mut self, channel: &str) {
    let name = channel.trim_start_matches('@');
    for tab in &mut self.tabs {
      let v = tab.chat();
      let keep: Vec<_> =
        v.msgs().filter(|m| !(m.hideable() && m.login.trim_start_matches('@') == name)).cloned().collect();
      if keep.len() != v.msgs().count() {
        v.reload(keep);
      }
    }
  }

  // a login: the channels hidden on this device go to the account's list
  pub(super) fn fe_merge_device(&mut self) {
    if !self.fe.device.list.is_empty() {
      let keys = self.fe.device.list.iter().map(|k| k.as_str().into()).collect();
      self.net.send(Cmd::Social(social::Cmd::FollowEvents(Op::Merge(keys))));
    }
  }

  fn fe_merged(&mut self, done: Vec<Box<str>>) {
    if done.is_empty() {
      return;
    }
    self.fe.device.list.retain(|k| !done.iter().any(|d| **d == **k));
    if self.fe.device.list.is_empty() {
      store::remove(DEVICE);
    } else {
      let _ = store::write(DEVICE, &fe::device_text(&self.fe.device));
    }
    self.say(f("settings.fe.merged", &[("n", &done.len().to_string())]));
    if self.ls().is_some() {
      self.fe_load();
    }
  }

  pub(super) fn hide_events_label(&self) -> Option<String> {
    let m = self.tabs.get(self.active).and_then(|t| t.view.selected_event())?;
    Some(f("settings.fe.hide", &[("channel", m.login.trim_start_matches('@'))]))
  }
}
