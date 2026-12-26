// the built-in tabs (feed, whispers, mentions, pinned, mod log): created once at boot in the ext's order, shown or
// hidden with /show and /hide, and the helpers that keep every tab-stepping key off hidden ones
use super::{App, SCROLLBACK, Tab};
use crate::i18n::t;
use crate::model::tabs::{BUILTIN, Kind};
use crate::ui::chat_view::ChatView;

// the ext keeps 500 mentions (MAX_BUFFER) and 150 feed posts
const MENTIONS: usize = 500;
const POSTS: usize = 150;
const WHISPERS: usize = 500;
// the ext keeps 300 mod actions
const MOD_LOG: usize = 300;
// the pinned list is a handful the server caps
const PINNED: usize = 50;

pub(super) fn make_all() -> Vec<Tab> {
  BUILTIN.into_iter().map(make).collect()
}

// what a built-in tab's empty box says
fn empty_of(kind: Kind) -> &'static str {
  match kind {
    Kind::Mentions => t("app.builtin.empty_mentions"),
    Kind::Pinned => t("app.builtin.empty_pinned"),
    Kind::ModLog => t("app.builtin.empty_modlog"),
    Kind::Whispers => t("app.builtin.empty_whispers"),
    Kind::Feed => t("app.builtin.empty_feed"),
    Kind::Chat => "",
  }
}

impl App {
  // the language changed: the built-in tabs' empty boxes say it in the new one
  pub(super) fn refresh_empties(&mut self) {
    for tab in self.tabs.iter_mut().filter(|t| t.kind != Kind::Chat) {
      tab.view.set_empty(empty_of(tab.kind));
    }
    if let Some(i) = self.tab_of(Kind::Feed) {
      let text = self.feed.empty_text();
      self.tabs[i].chat().set_empty(text);
    }
    self.whisper_empty();
    self.pinned_empty();
  }
}

fn make(kind: Kind) -> Tab {
  let name = kind.name();
  let cap = match kind {
    Kind::Feed => POSTS,
    Kind::Whispers => WHISPERS,
    Kind::Mentions => MENTIONS,
    Kind::Pinned => PINNED,
    Kind::ModLog => MOD_LOG,
    Kind::Chat => SCROLLBACK,
  };
  let mut view = ChatView::new(cap, name.into());
  // a copied or synthesized line is no chatter: no first-line glow, no relative-time clash
  view.glow = false;
  view.top = kind == Kind::Feed;
  view.timestamps = kind != Kind::Feed;
  view.tags = kind == Kind::Mentions;
  view.set_empty(empty_of(kind));
  Tab::new(name.into(), kind, view, Vec::new())
}

impl App {
  pub(super) fn visible(&self, i: usize) -> bool {
    // a popped window shows its one tab; the main window shows every shown tab but the popped ones
    match self.cur {
      Some((uid, _)) => self.tabs.get(i).is_some_and(|t| t.uid == uid),
      None => self.tabs.get(i).is_some_and(|t| self.set.shown(t.kind)) && !self.is_popped(i),
    }
  }

  pub(super) fn tab_of(&self, k: Kind) -> Option<usize> {
    self.tabs.iter().position(|t| t.kind == k)
  }

  // the next shown tab from `from` (wraps); `from` itself when it is the only one
  pub(super) fn step_tab(&self, from: usize, back: bool) -> usize {
    let n = self.tabs.len();
    (1..=n)
      .map(|d| if back { (from + n - d % n) % n } else { (from + d) % n })
      .find(|&i| self.visible(i))
      .unwrap_or(from)
  }

  // the n-th shown tab (alt-1 .. alt-9)
  pub(super) fn nth_visible(&self, n: usize) -> Option<usize> {
    (0..self.tabs.len()).filter(|&i| self.visible(i)).nth(n)
  }

  // a tab came into view: load what it shows the first time (or when stale)
  pub(super) fn entered(&mut self) {
    match self.kind() {
      Kind::Whispers => self.whispers_load(),
      Kind::Feed => self.feed_entered(),
      Kind::Pinned => self.pinned_entered(),
      _ => {}
    }
  }

  // after tabs come and go: never rest on a hidden one
  pub(super) fn fix_active(&mut self) {
    self.feed_room_sync();
    if !self.visible(self.active) {
      let i = self.step_tab(self.active, false);
      self.active = i;
      if let Some(t) = self.tabs.get_mut(i) {
        t.unread = false;
        t.view.invalidate();
      }
      self.input_dirty = true;
    }
    self.bar_dirty = true;
    self.wake();
  }

  pub(super) fn set_shown(&mut self, k: Kind, on: bool) {
    self.set.show(k, on);
    self.set.save();
    if on && let Some(i) = self.tab_of(k) {
      self.select(i);
    }
    self.fix_active();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_builtin_empty_box_and_permission_name_has_words() {
    for kind in BUILTIN {
      assert!(!empty_of(kind).is_empty(), "{kind:?}");
    }
    for what in ["clipping", "blocked terms", "automod holds", "moderating", "mod tools", "chat modes", "whispers"] {
      let said = super::super::feed::needs_twitch(what);
      assert!(said.starts_with(what) && said.ends_with(super::super::feed::ALLOW_IT), "{said}");
    }
  }

  #[test]
  fn builtins_are_in_the_ext_order_and_sized_like_it() {
    let tabs = make_all();
    let names: Vec<&str> = tabs.iter().map(|t| &*t.name).collect();
    assert_eq!(names, ["feed", "whispers", "mentions", "pinned", "modlog"]);
    assert!(tabs[0].view.top && !tabs[1].view.top && !tabs[2].view.top);
    assert!(tabs.iter().all(|t| t.sources.is_empty() && !t.view.glow));
  }

  #[test]
  fn bans_timeouts_and_deletes_land_in_the_mod_log() {
    use crate::net::Net;
    use crate::net::irc::Chat;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    assert!(!app.set.shown(Kind::ModLog), "hidden until shown, like the ext");
    app.on_chat("fo_one", Chat::ClearUser { login: "bob".into(), secs: Some(600) });
    app.on_chat("fo_one", Chat::ClearMsg("m1".into(), "amy".into()));
    let i = app.tab_of(Kind::ModLog).unwrap();
    let v = &app.tabs[i].view;
    assert_eq!(v.len(), 2);
    assert_eq!(&*v.last_msg().unwrap().body, "fo_one · deleted amy's message");
    assert!(app.tabs[i].unread);
  }

  // twitch's echo of a ban says no mod: the mod log watch's frame names it, whether the frame comes after the echo or
  // before it; an unban or a lifted timeout has no echo and is a row of its own; another room or person is never named
  #[test]
  fn a_mod_frame_names_the_mod_of_twitchs_echo_either_way_round() {
    use crate::model::modactor::{Do, Named};
    use crate::net::irc::Chat;
    use crate::net::{Net, NetEvent};
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
    let i = app.tab_of(Kind::ModLog).unwrap();
    let now = crate::util::time::now_ms();
    let frame = |chan: &str, what: Do, target: &str, by: &str| {
      NetEvent::ModActor(Named { chan: chan.into(), what, target: target.into(), by: by.into(), at: now })
    };
    let last = |app: &App| app.tabs[i].view.last_msg().unwrap().body.to_string();
    // the echo, then the frame: the row is named in place
    app.on_chat("fo_one", Chat::ClearUser { login: "bob".into(), secs: Some(600) });
    assert!(!last(&app).contains("by modman"));
    let n = app.tabs[i].view.len();
    app.on_net(frame("x_q", Do::Timeout, "bob", "wrongroom"));
    app.on_net(frame("fo_one", Do::Timeout, "cat", "wrongperson"));
    assert!(!last(&app).contains("by "), "another room or person is never named");
    app.on_net(frame("fo_one", Do::Timeout, "bob", "modman"));
    assert_eq!(app.tabs[i].view.len(), n, "named in place, not a second row");
    assert!(last(&app).starts_with("fo_one \u{b7} bob") && last(&app).ends_with("\u{b7} by modman"), "{}", last(&app));
    // the frame, then the echo: the row is born named
    app.on_net(frame("fo_one", Do::Delete, "amy", "other"));
    app.on_chat("fo_one", Chat::ClearMsg("m1".into(), "amy".into()));
    assert!(last(&app).contains("amy") && last(&app).ends_with("\u{b7} by other"), "{}", last(&app));
    // an unban and a lifted timeout are rows of their own
    let n = app.tabs[i].view.len();
    app.on_net(frame("fo_one", Do::Unban, "bob", "modman"));
    assert_eq!(app.tabs[i].view.len(), n + 1);
    assert_eq!(last(&app), "fo_one \u{b7} bob was unbanned \u{b7} by modman");
    app.on_net(frame("fo_one", Do::Untimeout, "cat", "modman"));
    assert_eq!(last(&app), "fo_one \u{b7} cat's timeout was lifted \u{b7} by modman");
  }

  // the site's word of a line you sent (one chat's) never makes it [H], before or after its echo; it is [H] once
  // the send's second leg folds into the row. someone else saying the same words never is
  #[test]
  fn a_line_sent_through_heatsync_is_tagged_only_when_two_legs_folded() {
    use crate::model::message::{Kind as MsgKind, Message, Platform};
    use crate::net::irc::Chat;
    use crate::net::{Net, NetEvent};
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.mentions.set(["me_dev"]);
    let line = |who: &str, words: &str| {
      let mut m = Message::system(crate::util::time::now_ms(), Platform::Twitch, words);
      (m.kind, m.login, m.nick) = (MsgKind::Chat, who.into(), who.into());
      Chat::Msg(m)
    };
    let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    let tagged = |app: &App| {
      crate::model::mark::Mark::of(app.tabs[i].view.last_msg().unwrap()) == crate::model::mark::Mark::Heatsync
    };
    // the echo first, then the site's word: one chat's line, its own letter
    app.on_chat("fo_one", line("me_dev", "first"));
    assert!(!tagged(&app));
    app.on_net(NetEvent::Origin("first".into()));
    assert!(!tagged(&app), "the word names no second leg");
    // the word first, then the echo
    app.on_net(NetEvent::Origin("gg wp".into()));
    app.on_chat("fo_one", line("bob", "gg wp"));
    assert!(!tagged(&app), "not your line");
    app.on_chat("fo_one", line("me_dev", "gg wp"));
    assert!(!tagged(&app), "one chat's line sent through heatsync is its platform's");
    app.on_chat("fo_one", line("me_dev", "something else"));
    assert!(!tagged(&app));
    // the site sent to twitch and kick: the kick copy of the same send folds into the twitch line
    app.tabs[i].sources.push((Platform::Kick, "fo_one".into()));
    app.on_chat("fo_one", line("me_dev", "both"));
    app.on_net(NetEvent::Origin("both".into()));
    let n = app.tabs[i].view.len();
    let mut k = Message::system(crate::util::time::now_ms(), Platform::Kick, "both");
    (k.kind, k.login, k.nick) = (MsgKind::Chat, "me_dev".into(), "me_dev".into());
    app.on_net(NetEvent::Relay { platform: Platform::Kick, key: "fo_one".into(), msgs: vec![k], history: false });
    assert_eq!(app.tabs[i].view.len(), n, "one send, one line");
    assert!(tagged(&app), "two legs folded into it: [H]");
  }

  // a redeem line lands only in its room's tab, headed by the redeemer, and is nobody's chat line
  #[test]
  fn a_redeem_line_stays_in_its_room() {
    use crate::model::message::{Kind as MsgKind, Platform};
    use crate::model::stream_events::Gate;
    use crate::net::Net;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
    let pos = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
    let before = app.tabs[pos(&app, "x_q")].view.len();
    let v = serde_json::json!({"user": "Bob", "title": "hydrate", "cost": 500});
    let l = Gate::default().redeem(0, Platform::Twitch, "fo_one".into(), &v).unwrap();
    app.on_stream(l);
    let m = app.tabs[pos(&app, "fo_one")].view.last_msg().unwrap();
    assert_eq!((m.kind, &*m.login, &*m.nick), (MsgKind::Event, "bob", "Bob"));
    assert!(!m.kind.said());
    assert_eq!(app.tabs[pos(&app, "x_q")].view.len(), before, "not in other rooms");
    app.set.ev_redeem = false;
    let v = serde_json::json!({"user": "Amy", "title": "hydrate"});
    app.on_stream(Gate::default().redeem(0, Platform::Twitch, "fo_one".into(), &v).unwrap());
    assert_eq!(&*app.tabs[pos(&app, "fo_one")].view.last_msg().unwrap().login, "bob", "off: not shown");
  }

  // a hype train line is on by default (every app ships it on), lands only in its room's tab, and its switch
  // takes it off
  #[test]
  fn a_hype_train_line_is_on_by_default_and_the_switch_hides_it() {
    use crate::model::message::Platform;
    use crate::model::stream_events::{Gate, Tone, hype_text};
    use crate::net::Net;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
    assert!(app.set.ev_hype, "on by default");
    let pos = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
    let (fi, xi) = (pos(&app, "fo_one"), pos(&app, "x_q"));
    let before = app.tabs[xi].view.len();
    let v = serde_json::json!({"level": 3});
    app.on_stream(
      Gate::default().news(0, Platform::Twitch, "fo_one".into(), Tone::Hype, &hype_text(&v, false)).unwrap(),
    );
    let n = app.tabs[fi].view.len();
    // an event row keeps its words in its tail
    let said = |app: &App, i: usize| -> String {
      let m = app.tabs[i].view.last_msg().unwrap();
      m.x.as_ref().map(|x| x.tail.iter().map(|s| s.text.to_string()).collect::<Vec<_>>().join("|")).unwrap_or_default()
    };
    assert!(said(&app, fi).contains("hype train \u{2014} level 3"), "drawn in its room: {}", said(&app, fi));
    assert_eq!(app.tabs[xi].view.len(), before, "not in other rooms");
    app.set.ev_hype = false;
    app
      .on_stream(Gate::default().news(0, Platform::Twitch, "fo_one".into(), Tone::Hype, &hype_text(&v, true)).unwrap());
    assert_eq!(app.tabs[fi].view.len(), n, "off: not shown");
  }

  // a hype train is one line: its standing frames re-word it in place, its end is a line of its own, and the next train
  // starts a fresh one. a shoutout is its own olive line, under the raids switch
  #[test]
  fn a_hype_trains_progress_re_words_its_one_line_and_a_shoutout_is_its_own() {
    use crate::model::message::Platform;
    use crate::model::stream_events::{Gate, Tone, Train, hype_standing_text, hype_text, shout_text};
    use crate::net::Net;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
    let pos = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
    let (fi, xi) = (pos(&app, "fo_one"), pos(&app, "x_q"));
    let said = |app: &App, i: usize| -> String {
      let m = app.tabs[i].view.last_msg().unwrap();
      m.x.as_ref().map(|x| x.tail.iter().map(|s| s.text.to_string()).collect::<Vec<_>>().join("|")).unwrap_or_default()
    };
    let mut gate = Gate::default();
    let mut train = |app: &mut App, at: i64, tr: Train, what: &str| {
      let mut l = gate.news(at, Platform::Twitch, "fo_one".into(), Tone::Hype, what).unwrap();
      l.train = Some(tr);
      app.on_stream(l);
    };
    let level = |n: u64, p: u64| hype_standing_text(&serde_json::json!({"level": n, "percent": p})).unwrap();
    let base = app.tabs[fi].view.len();
    train(&mut app, 0, Train::Running, &hype_text(&serde_json::json!({"level": 1}), false));
    assert_eq!(app.tabs[fi].view.len(), base + 1);
    for (n, p) in [(1, 20), (2, 5), (2, 40)] {
      train(&mut app, 1, Train::Standing, &level(n, p));
    }
    assert_eq!(app.tabs[fi].view.len(), base + 1, "its standing re-words the one line, it adds none");
    assert!(said(&app, fi).contains("level 2 \u{b7} 40%"), "{}", said(&app, fi));
    train(&mut app, 2, Train::Ended, &hype_text(&serde_json::json!({"level": 2}), true));
    assert_eq!(app.tabs[fi].view.len(), base + 2, "the end is a line of its own");
    train(&mut app, 3, Train::Standing, &level(1, 10));
    assert_eq!(app.tabs[fi].view.len(), base + 3, "a standing after the end is a new train's line");
    train(&mut app, 4, Train::Standing, &level(1, 30));
    assert_eq!(app.tabs[fi].view.len(), base + 3);
    assert!(said(&app, fi).contains("level 1 \u{b7} 30%"), "{}", said(&app, fi));
    assert_eq!(app.tabs[xi].view.len(), 0, "not in other rooms");
    app.set.ev_hype = false;
    train(&mut app, 5, Train::Standing, &level(1, 50));
    assert!(said(&app, fi).contains("30%"), "the hype switch hides the standing too");
    app.set.ev_hype = true;
    let n = app.tabs[fi].view.len();
    let shout = |dir: &str| shout_text(&serde_json::json!({"dir": dir, "user": "Beta"})).unwrap();
    app.on_stream(Gate::default().news(0, Platform::Twitch, "fo_one".into(), Tone::Shout, &shout("out")).unwrap());
    assert_eq!(app.tabs[fi].view.len(), n + 1);
    assert!(said(&app, fi).contains("shoutout to Beta"));
    app.set.ev_raid = false;
    app.on_stream(Gate::default().news(0, Platform::Twitch, "fo_one".into(), Tone::Shout, &shout("in")).unwrap());
    assert_eq!(app.tabs[fi].view.len(), n + 1, "the raids switch hides a shoutout");
  }

  // the room shows what a mod did in the ext's words and colors, and the line taken stays, dimmed
  #[test]
  fn a_deleted_line_is_dimmed_and_told() {
    use crate::model::message::{Message, Platform, flag};
    use crate::net::irc::Chat;
    use crate::net::{Net, NetEvent};
    use crate::ui::theme;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    // each removal in its own words: the fold has its own tests (tests_runs)
    app.set.collapse_timeouts = false;
    let mut m = Message::system(1, Platform::Twitch, "bad words");
    (m.kind, m.id, m.login, m.nick) = (crate::model::message::Kind::Chat, "m1".into(), "amy".into(), "amy".into());
    app.on_chat("fo_one", Chat::Msg(m));
    app.on_chat("fo_one", Chat::ClearMsg("m1".into(), "amy".into()));
    app.on_chat("fo_one", Chat::ClearUser { login: "bob".into(), secs: Some(600) });
    app.on_chat("fo_one", Chat::ClearUser { login: "cat".into(), secs: None });
    app.on_chat("fo_one", Chat::ClearAll);
    let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    let rows: Vec<(String, u32)> = app.tabs[i].view.msgs().map(|m| (m.body.to_string(), m.color)).collect();
    assert_eq!(
      rows[1..],
      [
        ("message from amy deleted".into(), theme::red()),
        ("bob timed out for 600s".into(), theme::green()),
        ("cat was permanently banned".into(), theme::red()),
        ("chat cleared".into(), theme::red()),
      ]
    );
    assert!(app.tabs[i].view.msgs().next().unwrap().has(flag::CLEARED));
    // kick's removals are told the same way
    app.tabs[i].sources.push((Platform::Kick, "x_q".into()));
    app.on_net(NetEvent::RelayClear {
      platform: Platform::Kick,
      key: "x_q".into(),
      login: "bob".into(),
      penalty: crate::model::runs::Penalty::Timeout(Some(60)),
      by: "".into(),
    });
    assert_eq!(&*app.tabs[i].view.last_msg().unwrap().body, "bob timed out for 60s");
    // and kick's deleted line, by the id it arrived with, even while it waits in the pacer
    let mut k = Message::system(2, Platform::Kick, "spam");
    (k.kind, k.id, k.login, k.nick) = (crate::model::message::Kind::Chat, "k-1".into(), "zed".into(), "zed".into());
    app.on_net(NetEvent::Relay { platform: Platform::Kick, key: "x_q".into(), msgs: vec![k], history: false });
    app.on_net(NetEvent::RelayDelete { platform: Platform::Kick, key: "x_q".into(), id: "k-1".into() });
    let line = app.tabs[i].view.msgs().find(|m| &*m.id == "k-1").expect("the kick line is shown");
    assert!(line.has(flag::CLEARED));
    assert_eq!(&*app.tabs[i].view.last_msg().unwrap().body, "message from zed deleted");
  }
}
