// who you follow is live (the ext's live-followed snapshot): a list screen over the chat from ctrl-b,
// /following or /live. a row is the person, their game, viewers and how long they have been live; enter
// opens them as a chat tab (or goes to the one you have), w plays the stream, r asks again, / filters.
// the list is kept by the socket (catch-up on sign-in, then every go-live, game switch and sign-off) and
// asked in full every two minutes while signed in, like the ext's poll, and when the screen opens; the
// uptime moves once a minute, only while the screen shows. the poll is also how a kick or youtube go-live
// is ever seen (heatsync pushes twitch's): someone none of whose channels was live at the last ask gets
// one went-live line (ext announceWentLive). the first answer after sign-in is only the baseline
use crate::i18n::{f, t};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use winit::keyboard::Key;

use super::App;
use super::screen::{Page, Target};
use crate::model::chan::Spec;
use crate::model::following::{self, Change, Follows, Live};
use crate::model::message::Platform;
use crate::model::stream_events::Line;
use crate::model::video;
use crate::net::Cmd;
use crate::net::following::Fail;
use crate::ui::sheet::L;
use crate::util::time::now_ms;

// the ext's poll gap, and how often the uptime is read again
const REFRESH: Duration = Duration::from_secs(60);
const MINUTE: Duration = Duration::from_secs(60);
// an ask that never came back is forgotten after this
const LOST: Duration = Duration::from_secs(20);
// the first background ask after sign-in: the baseline, soon, so a go-live after it is caught
const FIRST: Duration = Duration::from_secs(10);
// youtube sends no sign-off: a youtube channel off the list this long has ended, and its next go-live is
// news again. shorter gaps are a missed check or a restart, not a new stream
const SIGNED_OFF: Duration = Duration::from_secs(600);

#[derive(Default)]
pub(super) struct Following {
  list: Follows,
  // an answer or the socket's catch-up has landed
  loaded: bool,
  failed: Option<Fail>,
  // how many people the account follows, per the last full answer
  pub(super) count: Option<u64>,
  asked: Option<Instant>,
  fetched: Option<Instant>,
  // when the open screen next reads the clock
  tick: Option<Instant>,
  // when the background poll next asks (None = signed out)
  bg: Option<Instant>,
  // every (platform, channel) live at the last answer; None = no answer yet, the next is the baseline
  seen: Option<HashSet<(Platform, Box<str>)>>,
  // the game each of those was on (by the channel the list names them by)
  games: HashMap<(Platform, Box<str>), Box<str>>,
  // youtube channels gone from the list, since when (see SIGNED_OFF)
  gone: HashMap<(Platform, Box<str>), Instant>,
}

// why the screen has no rows to show, in plain words
fn nothing(me: bool, loaded: bool, failed: Option<Fail>, q: &str, follows: Option<u64>) -> &'static str {
  match (me, failed) {
    // signed out with none kept on this device: the same two lines as an account that follows nobody
    (false, _) => t("app.following.none"),
    (_, Some(Fail::Auth)) => t("app.following.auth"),
    (_, Some(_)) if !loaded => t("app.following.unreachable"),
    _ if !loaded => t("app.following.loading"),
    _ if !q.is_empty() => t("app.following.nomatch"),
    _ if follows == Some(0) => t("app.following.none"),
    _ => t("app.following.nobody"),
  }
}

// the screen's rows: one per live person that the filter keeps, each pointing at its place in the list
fn rows(f: &Following, me: bool, q: &str, now: i64) -> (Vec<L>, Vec<Target>) {
  let q = q.trim().to_lowercase();
  let shown: Vec<(usize, &Live)> =
    f.list.rows().iter().enumerate().filter(|(_, l)| me && q.split_whitespace().all(|w| l.hay().contains(w))).collect();
  if shown.is_empty() {
    let say = nothing(me, f.loaded, f.failed, &q, f.count);
    let mut lines = vec![L::Row { a: say.into(), b: String::new(), pill: None }];
    // follows nobody at all: the next line says how, not just that
    if !me || (f.loaded && f.failed.is_none() && q.is_empty() && f.count == Some(0)) {
      lines.push(L::Row { a: t("app.following.none_how").into(), b: String::new(), pill: None });
    }
    let marks = vec![Target::None; lines.len()];
    return (lines, marks);
  }
  let lines = shown
    .iter()
    .map(|(_, l)| L::Row { a: format!("{} {}", following::tag(l), l.name), b: following::detail(l, now), pill: None })
    .collect();
  (lines, shown.iter().map(|(i, _)| Target::Live(*i)).collect())
}

impl Following {
  // every channel of the person live on this one, per the list (none if the list doesn't have them)
  pub(super) fn legs_of(&self, p: Platform, key: &str) -> &[(Platform, Box<str>)] {
    self.list.person(p, key).map_or(&[], |l| &l.legs)
  }

  // when this channel's stream began, where the followed list says so
  pub(super) fn since(&self, p: Platform, key: &str) -> Option<i64> {
    self.list.person(p, &key.to_ascii_lowercase())?.since
  }

  // the screen's heading: how many are live, and how many of them the filter keeps
  pub(super) fn title(&self, me: bool, filtering: bool, shown: usize) -> String {
    let n = self.list.rows().len();
    match (me && n > 0, filtering) {
      (false, _) => t("app.following.title").into(),
      (true, false) => f("app.following.title_live", &[("n", &n.to_string())]),
      (true, true) => f("app.following.title_shown", &[("shown", &shown.to_string()), ("n", &n.to_string())]),
    }
  }

  // the dim line under the list: the picked stream's title, or why the list may be old
  pub(super) fn tip(&self, picked: Option<usize>) -> &str {
    if let Some(l) = picked.and_then(|i| self.list.rows().get(i)) {
      return &l.title;
    }
    match self.failed {
      Some(_) if self.loaded => t("app.following.stale"),
      _ => "",
    }
  }
}

impl App {
  // ctrl-b, /following, /live
  pub(super) fn toggle_following(&mut self) {
    if self.screen_is(Page::Following) {
      return self.close_screen();
    }
    self.open_screen(Page::Following);
    self.following.tick = Some(Instant::now() + MINUTE);
    self.following_ask();
    self.following_refresh();
  }

  // /allowfollows (a silent keyboard command, never prompted for): an older twitch sign-in is made again, this time also
  // with the permission that reads who you follow (the went-live rows of a device with no heatsync login)
  pub(super) fn allow_follows(&mut self) {
    self.net.send(Cmd::DeviceFollowRows);
  }

  // ask for the full list (not while one ask is out)
  pub(super) fn following_ask(&mut self) {
    let now = Instant::now();
    if !self.reads_following() || self.following.asked.is_some_and(|t| now.duration_since(t) < LOST) {
      return;
    }
    self.following.asked = Some(now);
    self.net.send(Cmd::Following(self.device_authors(), self.local_watch.entries().to_vec()));
  }

  // who the list is read for: the account, or (signed out) the follows kept on this device. channels kept by name
  // only (localwatch.rs) are read with either
  pub(super) fn reads_following(&self) -> bool {
    self.me.is_some() || !self.local_follows.is_empty() || !self.local_watch.is_empty()
  }

  // signed out, the ids of the follows kept on this device (the read is public, by id); signed in, none
  fn device_authors(&self) -> Vec<Box<str>> {
    if self.me.is_some() {
      return Vec::new();
    }
    self.local_follows.entries().iter().map(|e| e.id.clone()).collect()
  }

  // a push says your follows changed on another device: ask at once (the caller holds the rate)
  pub(super) fn following_ask_now(&mut self) {
    if self.me.is_some() {
      self.following.asked = Some(Instant::now());
      self.net.send(Cmd::Following(Vec::new(), self.local_watch.entries().to_vec()));
    }
  }

  // when the open screen next wants a look (None = it isn't showing)
  pub(super) fn following_due(&self) -> Option<Instant> {
    let screen = self.following.tick.filter(|_| self.screen_is(Page::Following) && !self.occluded);
    let bg = self.following.bg.filter(|_| self.reads_following());
    screen.into_iter().chain(bg).min()
  }

  pub(super) fn following_tick(&mut self, now: Instant) {
    let stale = self.following.fetched.is_none_or(|t| now.duration_since(t) >= REFRESH);
    if self.following.bg.is_some_and(|t| t <= now) {
      self.following.bg = Some(now + REFRESH);
      if stale {
        self.following_ask();
      }
    }
    if self.following.tick.is_some_and(|t| t <= now) && self.screen_is(Page::Following) {
      self.following.tick = Some(now + MINUTE);
      if stale {
        self.following_ask();
      }
      self.wake();
    }
  }

  // the follows kept on this device changed (signed out): the live list is asked again for the new set, and with
  // none left it is empty
  // the channels kept by name only changed (localwatch.rs): the list is read again, signed in or not
  pub(super) fn following_watch_changed(&mut self) {
    self.following.fetched = None;
    self.following.asked = None;
    self.following_arm();
    if self.screen_is(Page::Following) {
      self.following_ask();
    }
  }

  pub(super) fn following_kept_changed(&mut self) {
    if self.me.is_some() {
      return;
    }
    if !self.reads_following() {
      return self.following_reset();
    }
    self.following.fetched = None;
    self.following.asked = None;
    self.following_arm();
    if self.screen_is(Page::Following) {
      self.following_ask();
    }
  }

  // a different login starts with nobody
  pub(super) fn following_reset(&mut self) {
    self.following = Default::default();
  }

  // signed in, or signed out with follows kept on this device: the background poll starts (its first answer is
  // the baseline)
  pub(super) fn following_arm(&mut self) {
    if self.following.bg.is_none() && self.reads_following() {
      self.following.bg = Some(Instant::now() + FIRST);
    }
  }

  // the people live now with none of their channels live at the last answer: one went-live line each, on
  // the channel the list names them by (ext pollFollowedLive keys on the card). a channel joining a stream
  // already live (a youtube simulcast folded into a twitch card) is the same stream, not news. someone with
  // a tab open is told here too: the room's own frames can miss (a socket that was down when they came live),
  // and `told` keeps it to one line whichever of the two says it first
  fn went_live(&mut self, rows: &[Live]) -> Vec<Line> {
    let now: HashSet<(Platform, Box<str>)> = rows.iter().flat_map(|l| l.legs.iter().cloned()).collect();
    let Some(prev) = self.following.seen.replace(now.clone()) else { return Vec::new() };
    self.youtube_sign_offs(&prev, &now, crate::util::clock::now());
    // signed out, the channels hidden on this device stay quiet (the account's list is the server's to apply)
    let hidden = |l: &Live| {
      let (p, c) = l.primary();
      self.me.is_none() && crate::model::followevents::key(*p, c).is_some_and(|k| !self.fe.device.shown(&k))
    };
    rows
      .iter()
      .filter(|l| !l.legs.iter().any(|g| prev.contains(g)) && !hidden(l))
      .map(|l| Line::went_live(l.primary().0, &l.primary().1, &l.game))
      .collect()
  }

  // the people live at the last answer and now on another game: one "switched" line each. signed in, the server's
  // `follow:stream:update` frame says it too, and may not reach this device (one frame, one socket): the list is a
  // second way to hear it, and a game already told (`Rows::tell`) is not told again. the account's own channel and game
  // choices apply here as the server applies them to a frame. twitch's go to the sign-in's own read (followrows.rs)
  // while it runs
  fn switched(&mut self, rows: &[Live]) -> Vec<Line> {
    let now: HashMap<_, _> = rows.iter().map(|l| (l.primary().clone(), l.game.clone())).collect();
    let prev = std::mem::replace(&mut self.following.games, now);
    let signed = self.me.is_some();
    rows
      .iter()
      .filter_map(|l| {
        let (p, c) = l.primary();
        let was = prev.get(&(*p, c.clone()))?;
        let key = crate::model::followevents::key(*p, c);
        let quiet = if signed {
          let games = &self.fe.games;
          key.is_some_and(|k| !self.fe.channels.shown(&k))
            || (!games.is_empty()
              && !games
                .iter()
                .any(|g| crate::model::followevents::game_key(g) == crate::model::followevents::game_key(&l.game)))
        } else {
          (self.rows_twitch && *p == Platform::Twitch) || key.is_some_and(|k| !self.fe.device.shown(&k))
        };
        (!quiet && !l.game.is_empty() && *was != l.game).then(|| Line::switched(*p, c, &l.game, was))
      })
      .collect()
  }

  // a youtube channel long enough off the list has signed off: its went-live may be told again
  fn youtube_sign_offs(
    &mut self,
    prev: &HashSet<(Platform, Box<str>)>,
    now: &HashSet<(Platform, Box<str>)>,
    t: Instant,
  ) {
    let left = prev.iter().filter(|g| g.0 == Platform::Youtube && !now.contains(*g));
    for g in left {
      self.following.gone.entry(g.clone()).or_insert(t);
    }
    let told = &mut self.told;
    self.following.gone.retain(|g, at| {
      let ended = t.duration_since(*at) >= SIGNED_OFF;
      if ended {
        told.remove(g);
      }
      !now.contains(g) && !ended
    });
  }

  pub(super) fn on_following(&mut self, res: Result<Vec<Live>, Fail>) {
    self.following.asked = None;
    match res {
      Ok(rows) => {
        // the list first: a line's simulcast check reads the cards it is about
        let mut lines = self.went_live(&rows);
        lines.extend(self.switched(&rows));
        self.following.list.replace(rows);
        for l in lines {
          self.on_stream(l);
        }
        (self.following.loaded, self.following.failed) = (true, None);
        self.following.fetched = Some(Instant::now());
        // signed out the answer carries no count: it is the device's own list
        if self.me.is_none() {
          self.following.count = Some((self.local_follows.entries().len() + self.local_watch.entries().len()) as u64);
        }
      }
      // the list we have stays: the screen says it could not be refreshed
      Err(f) => {
        if f == Fail::Auth {
          self.lapsed();
        }
        self.following.failed = Some(f)
      }
    }
    self.following_changed();
  }

  pub(super) fn on_follow_snapshot(&mut self, rows: Vec<Live>) {
    self.following.list.union(rows);
    self.following.loaded = true;
    self.following_changed();
  }

  pub(super) fn on_follow_change(&mut self, c: Change) {
    if self.following.list.change(c) {
      self.following_changed();
    }
  }

  fn following_changed(&mut self) {
    if self.screen_is(Page::Following) {
      self.following_refresh();
      self.wake();
    }
  }

  // the screen's rows, read fresh from the list
  pub(super) fn following_refresh(&mut self) {
    let Some(s) = self.screen.as_ref().filter(|s| s.page() == Page::Following) else { return };
    let (lines, marks) = rows(&self.following, self.reads_following(), &s.q.text, now_ms());
    if let Some(s) = &mut self.screen {
      (s.shown, s.marks) = (lines, marks);
      let (l, _) = s.lines(&self.set);
      s.st.settle(&l);
    }
  }

  // r asks now, w plays the picked stream. false = not mine (the screen's own keys, or a filter being typed)
  pub(super) fn following_key(&mut self, key: &Key<&str>) -> bool {
    if self.mods.control_key() || self.screen.as_ref().is_some_and(|s| s.typing()) {
      return false;
    }
    match key {
      Key::Character("r") => {
        self.following.asked = None;
        self.following_ask();
        true
      }
      Key::Character("w") => {
        if let Some(Target::Live(i)) = self.screen.as_ref().and_then(|s| s.target()) {
          self.following_watch(i);
        }
        true
      }
      _ => false,
    }
  }

  // the person at `i`: the screen steps aside and the stream plays
  fn following_watch(&mut self, i: usize) {
    let Some(l) = self.following.list.rows().get(i).cloned() else { return };
    let (p, key) = l.primary();
    let Some(url) = video::stream(*p, key) else { return self.say(t("app.following.no_stream")) };
    self.close_screen();
    self.say(f("app.following.watching", &[("name", &l.name)]));
    self.play(&url);
  }

  // enter or a click on a row: the tab you already have for them, else the temporary one
  pub(super) fn following_pick(&mut self, i: usize) {
    let Some(l) = self.following.list.rows().get(i).cloned() else { return };
    self.close_screen();
    let has = |t: &super::Tab| !t.temp && t.sources.iter().any(|s| l.legs.iter().any(|g| g.0 == s.0 && g.1 == s.1));
    if let Some(t) = self.tabs.iter().position(has) {
      return if self.visible(t) {
        self.select(t)
      } else {
        self.say(f("app.tab_hidden", &[("name", &l.name), ("key", &l.primary().1)]))
      };
    }
    let key = |p: Platform| l.legs.iter().find(|g| g.0 == p).map_or("", |g| &*g.1);
    let spec = Spec::parse(key(Platform::Twitch), key(Platform::Kick), key(Platform::Youtube));
    match spec.and_then(|s| s.check(&self.other_specs(None)).map(|_| s)) {
      Ok(s) => self.open_look(&s),
      Err(e) => self.say(e.msg()),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::NetEvent;
  use crate::net::social::FollowFail;
  use serde_json::json;

  fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, asked) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(720, 400);
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: None,
      twitch_id: None,
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    (app, asked)
  }

  fn t_temp(app: &App) -> bool {
    app.tabs.last().is_some_and(|t| t.temp)
  }

  fn streams() -> Vec<Live> {
    following::parse(Some(&json!([
      {"platform": "twitch", "username": "small", "displayName": "Small", "category": "Chess", "title": "late game", "viewerCount": 12},
      {"platform": "twitch", "username": "big", "displayName": "Big", "category": "Just Chatting", "title": "hello", "viewerCount": 4200,
       "startedAt": "2026-11-04T10:00:00.000Z", "platformUsernames": {"twitch": "big", "kick": "big-k"}},
      {"platform": "youtube", "username": "yt_person", "displayName": "Yt", "viewerCount": 80},
    ])))
  }

  fn asks(asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> usize {
    std::iter::from_fn(|| asked.try_recv().ok()).filter(|c| matches!(c, Cmd::Following(..))).count()
  }

  #[test]
  fn the_screen_asks_once_shows_the_biggest_first_and_follows_the_socket() {
    let (mut app, mut asked) = app();
    app.toggle_following();
    assert!(app.screen_is(Page::Following));
    assert_eq!(asks(&mut asked), 1);
    app.toggle_following();
    app.toggle_following();
    assert_eq!(asks(&mut asked), 0, "an ask already out is not asked twice");
    app.on_net(NetEvent::Following(Ok(streams())));
    let (lines, marks) = app.screen.as_ref().map(|s| (s.shown.clone(), s.marks.clone())).unwrap();
    let first = |l: &L| if let L::Row { a, b, .. } = l { (a.clone(), b.clone()) } else { Default::default() };
    assert_eq!(first(&lines[0]).0, "[TK] Big");
    assert!(first(&lines[0]).1.starts_with("Just Chatting · 4.2k · "), "{:?}", first(&lines[0]));
    assert_eq!(first(&lines[1]).0, "[Y] Yt");
    assert_eq!(first(&lines[2]), ("[T] Small".into(), "Chess · 12".into()));
    assert!(marks.iter().all(|t| matches!(t, Target::Live(_))));
    // the socket: a sign-off drops a row, a go-live adds one, a filter keeps the matches
    let off = json!({"platform": "twitch", "channel": "small"});
    app.on_net(NetEvent::FollowChange(Change::from_frame(crate::model::stream_events::Kind::Offline, &off).unwrap()));
    assert_eq!(app.screen.as_ref().unwrap().shown.len(), 2);
    let (lines, _) = rows(&app.following, true, "chat", 0);
    assert_eq!(lines.len(), 1, "the filter reads game and title too");
    assert_eq!(rows(&app.following, true, "zzz", 0).0.len(), 1, "one row that says nothing matches");
  }

  #[test]
  fn enter_opens_them_as_a_tab_with_every_leg_and_a_second_time_goes_to_it() {
    let (mut app, _asked) = app();
    app.toggle_following();
    app.on_net(NetEvent::Following(Ok(streams())));
    let n = app.tabs.len();
    app.following_pick(0);
    assert!(app.screen.is_none(), "the list steps aside");
    assert_eq!(app.tabs.len(), n + 1);
    let t = app.tabs.last().unwrap();
    let legs: Vec<_> = t.sources.iter().map(|s| (s.0.name(), &*s.1)).collect();
    assert_eq!(legs, [("twitch", "big"), ("kick", "big-k")], "one merged tab for a simulcaster");
    assert_eq!(app.active, n, "and you are in it");
    assert!(t_temp(&app), "opened to look at: the temp tab, not a saved one");
    // again: no second tab, the one you have
    app.select(0);
    app.toggle_following();
    app.following_pick(0);
    assert_eq!((app.tabs.len(), app.active), (n + 1, n));
    // a youtube person is a tab by handle
    app.toggle_following();
    app.following_pick(1);
    assert_eq!(&*app.tabs.last().unwrap().sources[0].1, "@yt_person");
    // an open tab for one leg is where a simulcaster row goes, nothing new
    app.toggle_following();
    app.on_net(NetEvent::Following(Ok(following::parse(Some(&json!([
      {"platform": "twitch", "username": "fo_one", "platformUsernames": {"kick": "fo_one-k"}}
    ]))))));
    let tabs = app.tabs.len();
    app.following_pick(0);
    assert_eq!(app.tabs.len(), tabs);
    assert_eq!(&*app.tabs[app.active].name, "fo_one");
  }

  #[test]
  fn w_plays_the_stream_r_asks_again_and_a_filter_keeps_its_letters() {
    use winit::keyboard::Key;
    let (mut app, mut asked) = app();
    app.toggle_following();
    app.on_net(NetEvent::Following(Ok(streams())));
    asks(&mut asked);
    app.screen_key(Key::Character("r"), Some("r"));
    assert_eq!(asks(&mut asked), 1);
    app.on_net(NetEvent::Following(Err(Fail::Other)));
    assert_eq!(app.screen.as_ref().unwrap().shown.len(), 3, "a failed ask keeps the list");
    assert!(app.following.tip(None).contains("couldn't refresh"));
    // typing a filter: r and w are letters, not commands
    app.screen_key(Key::Character("/"), Some("/"));
    app.screen_key(Key::Character("w"), Some("w"));
    app.screen_key(Key::Character("r"), Some("r"));
    assert_eq!(asks(&mut asked), 0);
    assert_eq!(app.screen.as_ref().unwrap().q.text, "wr");
    // the first row's stream goes to the player, the list steps aside
    app.screen_key(Key::Named(winit::keyboard::NamedKey::Escape), None);
    app.screen.as_mut().unwrap().q.set_text(String::new());
    app.following_refresh();
    app.screen_key(Key::Character("w"), Some("w"));
    let played: Vec<_> = std::iter::from_fn(|| asked.try_recv().ok())
      .filter_map(|c| if let Cmd::Play(u) = c { Some(u) } else { None })
      .collect();
    assert_eq!(played, ["https://www.twitch.tv/big".into()] as [Box<str>; 1]);
    assert!(app.screen.is_none());
  }

  #[test]
  fn following_nobody_says_how_to_follow_and_nobody_live_says_nothing_of_it() {
    let (mut app, _asked) = app();
    app.toggle_following();
    let said = |app: &App| {
      app
        .screen
        .as_ref()
        .unwrap()
        .shown
        .iter()
        .map(|l| if let L::Row { a, .. } = l { a.clone() } else { String::new() })
        .collect::<Vec<_>>()
    };
    app.on_net(NetEvent::FollowCount(Some(3)));
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    assert_eq!(said(&app), [t("app.following.nobody")], "follows people, none live");
    app.on_net(NetEvent::FollowCount(Some(0)));
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    assert_eq!(said(&app), [t("app.following.none"), t("app.following.none_how")]);
    app.on_net(NetEvent::FollowCount(None));
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    assert_eq!(said(&app), [t("app.following.nobody")], "an older server says nothing: the old line");
  }

  #[test]
  fn logged_out_and_empty_say_why_and_the_clock_only_runs_while_it_shows() {
    let (mut app, mut asked) = app();
    app.me = None;
    app.toggle_following();
    assert_eq!(asks(&mut asked), 0, "nobody to ask for");
    let (lines, _) = rows(&app.following, false, "", 0);
    assert!(matches!(&lines[0], L::Row { a, .. } if a.contains("follow anyone")));
    app.toggle_following();
    assert!(app.following_due().is_none(), "closed: nothing wakes");
    app.me = app_me();
    app.toggle_following();
    assert!(app.following_due().is_some());
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    assert!(matches!(&app.screen.as_ref().unwrap().shown[0], L::Row { a, .. } if a.contains("nobody")));
    // a tick inside the two minutes only moves the uptime; past it, it asks again
    asks(&mut asked);
    let now = Instant::now();
    app.following_tick(now);
    assert_eq!(asks(&mut asked), 0);
    app.following_tick(now + REFRESH + MINUTE);
    assert_eq!(asks(&mut asked), 1);
    // a different login starts empty
    app.on_net(NetEvent::FollowSnapshot(streams()));
    app.following_reset();
    assert!(app.following.list.rows().is_empty() && !app.following.loaded);
  }

  fn app_me() -> Option<crate::net::auth::Me> {
    app().0.me
  }

  #[test]
  fn the_picked_row_draws_reversed_and_a_row_shows_its_title_underneath() {
    let (mut app, _asked) = app();
    app.toggle_following();
    app.on_net(NetEvent::Following(Ok(streams())));
    app.redraw();
    let white = crate::ui::theme::fg();
    assert!(app.canvas.inked(white) > 400, "the picked row is a white bar");
    assert_eq!(app.following.tip(Some(0)), "hello");
  }

  // who the fo_one tab's stream lines are about (a stream line is a row with no id)
  fn told(app: &App) -> Vec<String> {
    let t = app.tabs.iter().find(|t| &*t.name == "fo_one").expect("the fo_one tab");
    t.view.msgs().filter(|m| m.id.is_empty()).map(|m| m.login.to_string()).collect()
  }

  #[test]
  fn the_background_poll_announces_who_came_live_since_the_last_answer() {
    let (mut app, mut asked) = app();
    // signed in: the poll runs with the screen closed, first soon, then every two minutes
    app.following_arm();
    let due = app.following_due().expect("armed");
    assert!(due <= Instant::now() + FIRST);
    app.following_tick(due);
    assert_eq!(asks(&mut asked), 1);
    assert!(app.following_due().is_some_and(|t| t >= due + REFRESH - Duration::from_secs(1)));
    // the first answer is the baseline: nobody already live is announced
    app.on_net(NetEvent::Following(Ok(streams())));
    assert!(told(&app).is_empty(), "{:?}", told(&app));
    // a kick channel comes live (no push for kick: the poll is the only word), and fo_one, who has a tab: the
    // poll tells his too, in case his room's own frames never came
    let more = following::parse(Some(&json!([
      {"platform": "kick", "username": "newk", "displayName": "NewK", "category": "Slots", "viewerCount": 5},
      {"platform": "twitch", "username": "fo_one", "category": "Chess", "viewerCount": 9000},
    ])));
    let mut rows = streams();
    rows.extend(more.clone());
    app.on_net(NetEvent::Following(Ok(rows.clone())));
    let t = told(&app);
    assert_eq!(t.len(), 2, "newk and fo_one, whose room may have missed it: {t:?}");
    assert!(t.iter().any(|n| n == "newk") && t.iter().any(|n| n == "fo_one"));
    // still live at the next answer: nothing more
    app.on_net(NetEvent::Following(Ok(rows.clone())));
    assert_eq!(told(&app).len(), 2);
    // the socket says it too (twitch push after the poll for a twitch leg): one line per go-live
    app.on_net(NetEvent::Following(Ok(streams())));
    let mut back = streams();
    back.extend(more);
    app.on_net(NetEvent::Following(Ok(back)));
    assert_eq!(told(&app).len(), 2, "newk dropped and came back without signing off: still one");
    app.on_stream(Line::went_live(Platform::Kick, "newk", ""));
    assert_eq!(told(&app).len(), 2, "the push after the poll: no double");
    app.on_stream(Line::went_live(Platform::Twitch, "fo_one", ""));
    assert_eq!(told(&app).len(), 2, "fo_one's own room after the poll: no double either");
    // after a sign-off the next go-live is news again
    let mut off = Line::went_live(Platform::Kick, "newk", "");
    off.tone = crate::model::stream_events::Tone::Offline;
    app.on_stream(off);
    app.on_stream(Line::went_live(Platform::Kick, "newk", ""));
    assert_eq!(told(&app).len(), 3);
  }

  #[test]
  fn a_simulcast_leg_joining_a_live_stream_is_not_a_second_go_live() {
    let (mut app, _asked) = app();
    let card = |first: &str, user: &str, legs: serde_json::Value| {
      following::parse(Some(
        &json!([{"platform": first, "username": user, "viewerCount": 9, "platformUsernames": legs}]),
      ))
    };
    let both = || card("twitch", "es_onetv", json!({"youtube": "Es_oneTV"}));
    let lines = |app: &App| -> Vec<(Platform, String)> {
      let t = app.tabs.iter().find(|t| &*t.name == "fo_one").unwrap();
      t.view.msgs().filter(|m| m.id.is_empty()).map(|m| (m.platform, m.login.to_string())).collect()
    };
    // live on twitch at the baseline; heatsync then folds his youtube simulcast into the same card
    app.on_net(NetEvent::Following(Ok(card("twitch", "es_onetv", json!({})))));
    app.on_net(NetEvent::Following(Ok(both())));
    assert!(lines(&app).is_empty(), "the youtube leg is the same stream: {:?}", lines(&app));
    // gone, then back on both at once: one line, on the channel the list names him by
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    app.on_net(NetEvent::Following(Ok(both())));
    assert_eq!(lines(&app), [(Platform::Twitch, "es_onetv".into())]);
    // the socket told a twitch go-live; the poll's card names youtube first (more viewers): no second line
    app.on_stream(Line::went_live(Platform::Twitch, "bigtw", ""));
    let mut rows = both();
    rows.extend(card("youtube", "bigyt", json!({"twitch": "bigtw"})));
    app.on_net(NetEvent::Following(Ok(rows)));
    assert_eq!(lines(&app).len(), 2, "{:?}", lines(&app));
    // the socket: tim on twitch, then his kick and youtube channels of the same name: one line
    app.on_stream(Line::went_live(Platform::Twitch, "tim", ""));
    app.on_stream(Line::went_live(Platform::Kick, "tim", ""));
    app.on_stream(Line::went_live(Platform::Youtube, "@tim", ""));
    assert_eq!(lines(&app).len(), 3, "{:?}", lines(&app));
    // a kick stream of his own long after the twitch one began is news
    let mut off = Line::went_live(Platform::Kick, "tim", "");
    off.tone = crate::model::stream_events::Tone::Offline;
    app.on_stream(off);
    app.told.values_mut().for_each(|t| *t -= 31 * 60_000);
    app.on_stream(Line::went_live(Platform::Kick, "tim", ""));
    assert_eq!(lines(&app).last(), Some(&(Platform::Kick, "tim".into())));
    assert_eq!(lines(&app).len(), 4);
  }

  #[test]
  fn a_youtube_channel_that_signed_off_is_news_when_it_comes_back() {
    let (mut app, _asked) = app();
    let yt = || following::parse(Some(&json!([{"platform": "youtube", "username": "lofi", "viewerCount": 9}])));
    let count = |app: &App| {
      app.tabs.iter().find(|t| &*t.name == "fo_one").unwrap().view.msgs().filter(|m| m.id.is_empty()).count()
    };
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    app.on_net(NetEvent::Following(Ok(yt())));
    assert_eq!(count(&app), 1);
    // one missed check: the same stream, no second line
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    app.on_net(NetEvent::Following(Ok(yt())));
    assert_eq!(count(&app), 1);
    // off for good (no youtube sign-off frame ever comes), then live again: news
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    crate::util::clock::age_by(SIGNED_OFF);
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    app.on_net(NetEvent::Following(Ok(yt())));
    assert_eq!(count(&app), 2);
    assert!(app.following.gone.is_empty(), "nothing kept for channels back or ended");
  }

  // signed out: who is live is read for the follows kept on this device, by id; with none kept nothing is asked and
  // the screen says how to follow
  fn watched(asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Vec<String>> {
    std::iter::from_fn(|| asked.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Following(_, w) => Some(w.iter().map(|(p, l)| format!("{} {l}", p.name())).collect()),
        _ => None,
      })
      .collect()
  }

  // a channel heatsync has no account for is still followed on this device, for its live lines: it starts the poll,
  // rides the ask, survives a login, and goes with /unfollow
  #[test]
  fn a_channel_kept_by_name_only_is_read_signed_out_and_signed_in() {
    let (mut app, mut asked) = app();
    app.me = None;
    assert!(app.following_due().is_none(), "nobody kept: no poll");
    app.on_follow_id(Platform::Kick, "some-slug".into(), Err(FollowFail::NotOnHeatsync));
    app.on_follow_id(Platform::Twitch, "shroud".into(), Err(FollowFail::NotOnHeatsync));
    assert!(app.following_due().is_some(), "a watch alone starts the poll");
    assert_eq!(app.local_watch.entries().len(), 2);
    assert!(app.local_follows.is_empty(), "no heatsync follow was invented for it");
    assert_eq!(crate::store::read(super::super::follow::WATCH).as_deref(), Some("kick\tsome-slug\ntwitch\tshroud\n"));
    app.toggle_following();
    assert_eq!(watched(&mut asked).last().unwrap(), &["kick some-slug", "twitch shroud"]);
    // a login to heatsync never takes them off, and the ask still carries them
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: None,
      twitch_id: None,
      names: vec![],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.following.asked = None;
    app.following_ask();
    assert_eq!(watched(&mut asked).last().unwrap(), &["kick some-slug", "twitch shroud"]);
    app.me = None;
    app.follow_slash("shroud", false);
    assert_eq!(app.local_watch.entries().len(), 1);
    app.local_watch.remove(Platform::Kick, "some-slug");
    app.watch_kept_changed();
    assert!(app.following_due().is_none() || app.screen_is(Page::Following));
  }

  #[test]
  fn signed_out_the_live_list_is_read_for_the_follows_kept_on_this_device() {
    let (mut app, mut asked) = app();
    app.me = None;
    app.following_arm();
    assert!(app.following_due().is_none(), "nobody kept: no poll");
    app.toggle_following();
    assert_eq!(asks(&mut asked), 0);
    let (lines, _) = rows(&app.following, app.reads_following(), "", now_ms());
    let text: Vec<String> = lines
      .iter()
      .map(|l| match l {
        L::Head(h) => h.to_string(),
        L::Row { a, .. } | L::Tint { a, .. } => a.clone(),
      })
      .collect();
    assert!(text[0].contains("you don't follow anyone yet") && text[1].contains("click a name"), "{text:?}");
    app.close_screen();
    // a follow kept here: the poll starts and the ask carries its id
    app.local_follows.add("abc123", "small");
    app.following_kept_changed();
    assert!(app.following_due().is_some());
    app.toggle_following();
    let sent: Vec<Cmd> = std::iter::from_fn(|| asked.try_recv().ok()).collect();
    assert!(
      sent.iter().any(|c| matches!(c, Cmd::Following(a, _) if a.len() == 1 && &*a[0] == "abc123")),
      "asked for the kept id"
    );
    app.on_net(NetEvent::Following(Ok(streams())));
    assert_eq!(app.following.list.rows().len(), 3);
    assert_eq!(app.following.count, Some(1), "the device's own count");
    // the last one unfollowed: the list is empty again and the poll stops
    app.local_follows.remove("abc123");
    app.following_kept_changed();
    assert!(app.following.list.rows().is_empty() && app.following_due().is_none_or(|_| app.screen_is(Page::Following)));
  }

  // signed out, a channel this device hides stays quiet in the poll's went-live lines; the others are told
  #[test]
  fn signed_out_the_poll_stays_quiet_about_channels_this_device_hides() {
    let (mut app, _asked) = app();
    app.me = None;
    app.local_follows.add("abc123", "small");
    app.on_net(NetEvent::Following(Ok(streams())));
    app.fe.device = crate::model::followevents::Channels { only: false, list: vec!["newk".into(), "kick/newk".into()] };
    let more = following::parse(Some(&json!([
      {"platform": "kick", "username": "newk", "displayName": "NewK", "category": "Slots", "viewerCount": 5},
      {"platform": "kick", "username": "other", "displayName": "Other", "category": "Slots", "viewerCount": 5},
    ])));
    let mut rows = streams();
    rows.extend(more);
    app.on_net(NetEvent::Following(Ok(rows)));
    let t = told(&app);
    assert!(t.iter().any(|n| n == "other") && !t.iter().any(|n| n == "newk"), "{t:?}");
  }

  // signed in, the device's own twitch/kick poll is not filtered by the server: the account's hidden list quiets it here
  #[test]
  fn signed_in_the_poll_stays_quiet_about_channels_the_account_hides() {
    let (mut app, _asked) = app();
    app.on_net(NetEvent::Following(Ok(streams())));
    app.fe.channels = crate::model::followevents::Channels { only: false, list: vec!["kick/newk".into()] };
    let mut rows = streams();
    rows.extend(following::parse(Some(&json!([
      {"platform": "kick", "username": "newk", "displayName": "NewK", "category": "Slots", "viewerCount": 5},
      {"platform": "kick", "username": "other", "displayName": "Other", "category": "Slots", "viewerCount": 5},
    ]))));
    app.on_net(NetEvent::Following(Ok(rows)));
    let t = told(&app);
    assert!(t.iter().any(|n| n == "other") && !t.iter().any(|n| n == "newk"), "{t:?}");
  }

  // signed out with follows kept on this device, the followed poll's game changes are "switched" lines in the open
  // tabs (the poll carries each stream's category); a first answer is a baseline and a signed-in account's are the
  // server's frames, so neither is drawn here; twitch's go to the sign-in's own read while it runs
  fn switch_rows(app: &App) -> Vec<String> {
    let t = app.tabs.iter().find(|t| &*t.name == "fo_one").unwrap();
    t.view
      .msgs()
      .filter(|m| m.id.is_empty())
      .map(|m| {
        format!(
          "{} {}",
          m.login,
          m.x.as_ref().map_or(String::new(), |x| x.tail.iter().map(|s| &*s.text).collect::<String>())
        )
      })
      .filter(|s| s.contains("switched"))
      .collect()
  }

  fn live(user: &str, plat: &str, game: &str) -> Vec<Live> {
    following::parse(Some(&json!([{"platform": plat, "username": user, "category": game, "viewerCount": 5}])))
  }

  #[test]
  fn signed_out_a_followed_channels_game_change_is_a_switch_line_once() {
    let (mut app, _asked) = app();
    app.me = None;
    app.local_follows.add("abc123", "small");
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Slots"))));
    assert!(switch_rows(&app).is_empty(), "the baseline says nothing");
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Slots"))));
    assert!(switch_rows(&app).is_empty(), "same game, nothing");
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Chess"))));
    let rows = switch_rows(&app);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].starts_with("newk") && rows[0].contains("switched — Chess"), "{rows:?}");
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Chess"))));
    assert_eq!(switch_rows(&app).len(), 1, "told once");
    // a stream that lost its category is no switch, and a hidden channel stays quiet
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", ""))));
    assert_eq!(switch_rows(&app).len(), 1);
    app.fe.device = crate::model::followevents::Channels { only: false, list: vec!["newk".into(), "kick/newk".into()] };
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Art"))));
    assert_eq!(switch_rows(&app).len(), 1);
  }

  #[test]
  fn a_signed_in_account_hears_a_switch_from_its_list_too_once_with_the_servers_frame_and_by_its_own_choices() {
    let (mut app, _asked) = app();
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Slots"))));
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Chess"))));
    // the server's frame may never reach this device: the list says it
    assert_eq!(switch_rows(&app).len(), 1, "{:?}", switch_rows(&app));
    // the frame for the same switch, or the next answer, is not a second row; a switch back is news
    app.on_stream(Line::switched(Platform::Kick, "newk", "Chess", "Slots"));
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Chess"))));
    assert_eq!(switch_rows(&app).len(), 1);
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Slots"))));
    assert_eq!(switch_rows(&app).len(), 2);
    // the account's own channel choice applies, as the server applies it to a frame
    app.fe.channels = crate::model::followevents::Channels { only: false, list: vec!["kick/newk".into()] };
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Art"))));
    assert_eq!(switch_rows(&app).len(), 2, "hidden by the account");
    app.fe.channels = Default::default();
    app.fe.games = vec!["Chess".into()];
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Doom"))));
    assert_eq!(switch_rows(&app).len(), 2, "a game the account did not choose");
    app.on_net(NetEvent::Following(Ok(live("newk", "kick", "Chess"))));
    assert_eq!(switch_rows(&app).len(), 3);
    app.me = None;
    app.local_follows.add("abc123", "small");
    let had = switch_rows(&app).len();
    app.on_net(NetEvent::FollowRows(true));
    app.on_net(NetEvent::Following(Ok(live("tw_one", "twitch", "Slots"))));
    app.on_net(NetEvent::Following(Ok(live("tw_one", "twitch", "Chess"))));
    assert_eq!(switch_rows(&app).len(), had, "twitch is read by the sign-in itself");
    app.on_net(NetEvent::FollowRows(false));
    app.on_net(NetEvent::Following(Ok(live("tw_one", "twitch", "Art"))));
    assert_eq!(switch_rows(&app).len(), had + 1, "and the poll takes it back when the read stops");
  }

  #[test]
  fn the_silent_command_starts_the_sign_in_with_nothing_imported_and_nothing_is_said() {
    let (mut app, mut asked) = app();
    app.allow_follows();
    assert!(app.tabs[app.active].view.last_msg().is_none_or(|m| !m.body.contains("allowfollows")));
    let sent: Vec<Cmd> = std::iter::from_fn(|| asked.try_recv().ok()).collect();
    assert!(sent.iter().any(|c| matches!(c, Cmd::DeviceFollowRows)));
    assert!(!sent.iter().any(|c| matches!(c, Cmd::DeviceLogin(..) | Cmd::Import)));
    assert_eq!(crate::model::settings::local_cmd("/allowfollows"), Some(crate::model::settings::Local::AllowFollows));
  }
}
