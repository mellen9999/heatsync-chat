// dms told by the thread store. the site's dm page sends through the thread routes, which tell `dm:message` and
// never `dm:new`, so a dm written to you there is a line in the whispers tab only through this. the frame names a
// thread, not whether it holds two people or many: that is read from the frame when it says so, else from the
// account's thread list (asked for once, then again only for a thread it did not list). a group's line is never
// drawn in a one-to-one conversation; groups themselves are not shown yet, so it waits for nothing
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::App;
use crate::model::dmplace::{MAX_THREADS, Place, ThreadDm};
use crate::model::unseen::Surface;
use crate::net::{Cmd, social};
use crate::util::time::now_ms;

// lines held while the thread list is on its way
const PARKED: usize = 16;
// the thread list is asked for at most this often
const ASK_EVERY: Duration = Duration::from_secs(20);
// a dm read elsewhere asks for the count at most this often
const READ_ASK_EVERY: Duration = Duration::from_secs(1);
// a thread is marked read from here at most this often, and this many are remembered
const MARK_EVERY: Duration = Duration::from_secs(2);
const MARKED_MAX: usize = 200;

#[derive(Default)]
pub(super) struct Threads {
  known: HashMap<Box<str>, Place>,
  parked: Vec<ThreadDm>,
  asked: Option<Instant>,
  // a dm was read elsewhere and the next answer decides whether the whispers dot goes
  clear_if_none: bool,
  read_asked: Option<Instant>,
  // when each thread was last marked read from here
  marked: HashMap<Box<str>, Instant>,
}

impl Threads {
  pub(super) fn place(&self, thread: &str) -> Option<&Place> {
    self.known.get(thread)
  }

  // the one-to-one thread with this person, seen from `me`
  pub(super) fn thread_with(&self, peer: &str, me: &str) -> Option<Box<str>> {
    self.known.iter().find(|(_, p)| p.peer(me).is_some_and(|x| *x == *peer) && p.holds(peer)).map(|(t, _)| t.clone())
  }

  fn learn(&mut self, thread: Box<str>, place: Place) {
    if self.known.len() >= MAX_THREADS && !self.known.contains_key(&thread) {
      self.known.clear();
    }
    self.known.insert(thread, place);
  }

  // true = ask now (and the clock restarts); false = asked lately
  fn due(&mut self, now: Instant) -> bool {
    if self.asked.is_some_and(|at| now.duration_since(at) < ASK_EVERY) {
      return false;
    }
    self.asked = Some(now);
    true
  }
}

impl App {
  // the thread list, unless it was asked for lately
  pub(super) fn dm_threads_ask(&mut self, now: Instant) {
    if self.me.is_some() && self.whisper.threads.due(now) {
      self.net.send(Cmd::Social(social::Cmd::DmThreads));
    }
  }

  // you are looking at the conversation with this person (a line of theirs landed while the whispers tab is up, or
  // you sent them one): the account marks that one thread read. opening the tab reads no conversation as read
  pub(super) fn dm_looked_at(&mut self, peer: &str) {
    let Some(me) = self.hs_uid.clone().filter(|_| self.me.is_some() && !peer.is_empty()) else { return };
    let now = Instant::now();
    let th = &mut self.whisper.threads;
    let Some(thread) = th.thread_with(peer, &me) else {
      // not known which thread it is yet: the list is asked for, and the next look marks it
      return self.dm_threads_ask(now);
    };
    if th.marked.get(&thread).is_some_and(|at| now.duration_since(*at) < MARK_EVERY) {
      return;
    }
    if th.marked.len() >= MARKED_MAX {
      th.marked.clear();
    }
    th.marked.insert(thread.clone(), now);
    self.net.send(Cmd::Social(social::Cmd::DmMark { thread }));
  }

  pub(super) fn on_thread_dm(&mut self, d: ThreadDm) {
    self.file_thread_dm(d, Instant::now(), true);
  }

  // `park`: a line of a thread nobody has listed waits for the list; one that still is not listed after it is
  // dropped (a brand new thread, or a list that failed), never asked about in a loop
  fn file_thread_dm(&mut self, d: ThreadDm, now: Instant, park: bool) {
    let (Some(_), Some(me)) = (&self.me, self.hs_uid.clone()) else { return };
    if let Some(p) = &d.place {
      self.whisper.threads.learn(d.thread.clone(), p.clone());
    }
    let Some(place) = d.place.clone().or_else(|| self.whisper.threads.place(&d.thread).cloned()) else {
      if park {
        let parked = &mut self.whisper.threads.parked;
        if parked.len() >= PARKED {
          parked.remove(0);
        }
        parked.push(d);
        self.dm_threads_ask(now);
      }
      return;
    };
    let Some(peer) = place.peer(&me) else { return };
    let mut w = d.line;
    if *d.from == *me {
      // your own line, said on the site or another device: drawn once where that conversation is shown
      w.out = true;
      w.who.id = peer;
      w.who.login = "".into();
      w.who.name = "".into();
      self.on_echo(w);
    } else if place.holds(&d.from) {
      self.on_whispers(vec![w], true);
    }
  }

  // dms were read on another device or the site. everything read: the whispers dot goes. one thread read: the
  // dot goes if the account counts nothing unread now (it asks, once a second at most)
  pub(super) fn on_dm_read(&mut self, all: bool) {
    if self.me.is_none() {
      return;
    }
    if all {
      return self.on_seen(Surface::Whispers, now_ms());
    }
    let th = &mut self.whisper.threads;
    th.clear_if_none = true;
    if th.read_asked.is_none_or(|at| at.elapsed() >= READ_ASK_EVERY) {
      th.read_asked = Some(Instant::now());
      self.net.send(Cmd::Social(social::Cmd::DmThreads));
    }
  }

  pub(super) fn on_dm_threads(&mut self, list: Vec<(Box<str>, Place)>, unread: u64) {
    if std::mem::take(&mut self.whisper.threads.clear_if_none) && unread == 0 {
      self.on_seen(Surface::Whispers, now_ms());
    }
    for (id, place) in list {
      self.whisper.threads.learn(id, place);
    }
    let parked = std::mem::take(&mut self.whisper.threads.parked);
    let now = Instant::now();
    for d in parked {
      self.file_thread_dm(d, now, false);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::dmplace::thread_dm;
  use crate::model::tabs::Kind;
  use crate::model::whisper::{Via, Who};
  use crate::net::NetEvent;
  use serde_json::{Value, json};

  fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.canvas.resize(720, 360);
    for t in &mut app.tabs {
      t.view.resize(720);
    }
    app.me = Some(crate::net::auth::Me {
      username: "me".into(),
      platform: "twitch".into(),
      twitch: Some("me".into()),
      twitch_id: Some(1),
      names: vec!["me".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.hs_uid = Some("5".into());
    let i = app.tab_of(Kind::Whispers).expect("a whispers tab");
    app.select(i);
    (app, rx)
  }

  fn frame(thread: &str, id: &str, from: &str, text: &str) -> Value {
    json!({ "type": "dm:message", "threadId": thread, "message": { "id": id, "thread_id": thread, "sender_id": from,
      "sender_username": format!("u{from}"), "sender_display_name": format!("User{from}"), "content": text,
      "created_at": "2026-12-18T10:00:00Z" } })
  }

  fn tell(app: &mut App, v: &Value) {
    app.on_net(NetEvent::ThreadDm(Box::new(thread_dm(v).expect("a dm line"))));
  }

  fn threads(app: &mut App, list: Value) {
    app.on_net(NetEvent::DmThreads {
      list: crate::model::dmplace::directory(&json!({ "threads": list })),
      unread: crate::model::dmplace::unread_total(&json!({ "threads": list })),
    });
  }

  fn rows(app: &App) -> Vec<String> {
    let i = app.tab_of(Kind::Whispers).unwrap();
    app.tabs[i].view.msgs().map(|m| m.body.to_string()).collect()
  }

  fn asks(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> usize {
    std::iter::from_fn(|| rx.try_recv().ok()).filter(|c| matches!(c, Cmd::Social(social::Cmd::DmThreads))).count()
  }

  // someone writes to you from the site's dm page: the thread frame is the only one that comes
  #[test]
  fn a_dm_from_the_sites_dm_page_shows_live_once_its_thread_is_known_to_be_one_to_one() {
    let (mut app, mut rx) = boot();
    tell(&mut app, &frame("12", "90", "7", "hi from the site"));
    assert!(rows(&app).is_empty(), "not drawn before it is known what the thread is");
    assert_eq!(asks(&mut rx), 1, "the thread list is asked for");
    threads(&mut app, json!([{ "id": 12, "is_group": false, "members": [{ "user_id": "5" }, { "user_id": "7" }] }]));
    assert_eq!(rows(&app), ["hi from the site"]);
    // the older route tells the same message by `dm:new` too: one row
    let old = json!({ "type": "dm:new", "id": 90, "from_user_id": "7", "from_display_name": "User7", "content": "hi from the site" });
    app.on_net(NetEvent::Whispers {
      items: vec![crate::model::whisper::parse_dm(&old, None).unwrap()],
      live: true,
      epoch: None,
    });
    assert_eq!(rows(&app), ["hi from the site"], "one stored id is one row, whichever frame came first");
    // a known thread draws at once, no second ask
    tell(&mut app, &frame("12", "91", "7", "and again"));
    assert_eq!(rows(&app), ["hi from the site", "and again"]);
    assert_eq!(asks(&mut rx), 0);
  }

  // the frame the server is moving to says what the thread is: no list needed
  #[test]
  fn a_frame_that_says_one_to_one_is_drawn_with_no_ask() {
    let (mut app, mut rx) = boot();
    let mut v = frame("12", "90", "7", "hello");
    v["message"]["is_group"] = json!(false);
    v["message"]["to_user_id"] = json!("5");
    tell(&mut app, &v);
    assert_eq!(rows(&app), ["hello"]);
    assert_eq!(asks(&mut rx), 0);
  }

  // a group's line is not a line of the one-to-one conversation with the person who wrote it
  #[test]
  fn a_group_line_is_never_filed_under_the_person_who_wrote_it() {
    let (mut app, _rx) = boot();
    tell(&mut app, &frame("3", "80", "7", "to the group"));
    threads(
      &mut app,
      json!([
        { "id": 3, "is_group": true, "members": [{ "user_id": "5" }, { "user_id": "7" }, { "user_id": "8" }] },
        { "id": 12, "is_group": false, "members": [{ "user_id": "5" }, { "user_id": "7" }] },
      ]),
    );
    assert!(rows(&app).is_empty(), "dropped, not misfiled");
    tell(&mut app, &frame("3", "81", "7", "again"));
    assert!(rows(&app).is_empty(), "known to be a group now");
    let mut v = frame("4", "82", "7", "by the frame");
    v["message"]["is_group"] = json!(true);
    tell(&mut app, &v);
    assert!(rows(&app).is_empty());
  }

  // a thread the list does not hold, even after the list came, is dropped and not asked about in a loop
  #[test]
  fn a_thread_nobody_lists_is_dropped_and_the_list_is_not_asked_in_a_loop() {
    let (mut app, mut rx) = boot();
    tell(&mut app, &frame("99", "90", "7", "who am i"));
    assert_eq!(asks(&mut rx), 1);
    threads(&mut app, json!([]));
    assert!(rows(&app).is_empty());
    assert!(app.whisper.threads.parked.is_empty());
    tell(&mut app, &frame("98", "91", "7", "and me"));
    assert_eq!(asks(&mut rx), 0, "asked lately");
    assert!(app.whisper.threads.parked.len() <= PARKED);
    for n in 0..40 {
      tell(&mut app, &frame("97", &format!("{}", 200 + n), "7", "x"));
    }
    assert_eq!(app.whisper.threads.parked.len(), PARKED, "what waits is bounded");
  }

  // your own line, written from the site's dm page, shows where that conversation is already open here
  #[test]
  fn your_own_line_from_another_device_is_yours_in_the_conversation_with_them() {
    let (mut app, _rx) = boot();
    let mut v = frame("12", "70", "7", "earlier");
    v["message"]["is_group"] = json!(false);
    v["message"]["to_user_id"] = json!("5");
    tell(&mut app, &v);
    let mut mine = frame("12", "71", "5", "from my phone");
    mine["message"]["is_group"] = json!(false);
    mine["message"]["to_user_id"] = json!("7");
    tell(&mut app, &mine);
    assert_eq!(rows(&app), ["earlier", "from my phone"]);
    let w = app.whisper.timeline.iter().find(|w| &*w.text == "from my phone").unwrap();
    assert!(w.out && &*w.who.id == "7" && w.who.via == Via::Heatsync, "yours, to them");
    // the same line told again (the older route's own echo) is no second row
    let echo = crate::model::whisper::Whisper {
      who: Who { via: Via::Heatsync, id: "7".into(), login: "".into(), name: "".into(), color: 0xffffff },
      ..w.clone()
    };
    app.on_net(NetEvent::Echo(echo));
    assert_eq!(rows(&app).len(), 2);
    // with no conversation with them shown, it waits for the history read, under no made-up name
    let mut stranger = frame("13", "72", "5", "to a stranger");
    stranger["message"]["is_group"] = json!(false);
    stranger["message"]["to_user_id"] = json!("9");
    tell(&mut app, &stranger);
    assert_eq!(rows(&app).len(), 2);
  }

  // no login, or a socket that has not said who you are, draws nothing and asks nothing
  #[test]
  fn nothing_is_drawn_signed_out_or_before_the_socket_knows_who_you_are() {
    let (mut app, mut rx) = boot();
    let mut v = frame("12", "90", "7", "hello");
    v["message"]["is_group"] = json!(false);
    v["message"]["to_user_id"] = json!("5");
    app.hs_uid = None;
    tell(&mut app, &v);
    assert!(rows(&app).is_empty());
    app.hs_uid = Some("5".into());
    app.me = None;
    tell(&mut app, &v);
    assert!(rows(&app).is_empty());
    assert_eq!(asks(&mut rx), 0);
  }

  // the whispers dot, lit by a dm that landed while the tab was not up
  fn lit(app: &App) -> bool {
    app.unseen.lit(Surface::Whispers)
  }

  fn dot(app: &mut App) {
    // the clock moves on past anything marked seen a moment ago
    std::thread::sleep(std::time::Duration::from_millis(3));
    app.select(0);
    app.unseen_note(Surface::Whispers);
    assert!(lit(app));
  }

  // dms read on the site or another device clear the dot here: all of them at once, or one thread when the
  // account counts nothing unread any more
  #[test]
  fn a_dm_read_elsewhere_clears_the_dot_here() {
    let (mut app, mut rx) = boot();
    dot(&mut app);
    app.on_net(NetEvent::DmRead { all: true });
    assert!(!lit(&app), "everything read: the dot goes");
    assert_eq!(asks(&mut rx), 0, "nothing asked");
    // one thread read: the dot waits for the account's count
    dot(&mut app);
    app.on_net(NetEvent::DmRead { all: false });
    assert!(lit(&app));
    assert_eq!(asks(&mut rx), 1);
    threads(
      &mut app,
      json!([{ "id": 12, "is_group": false, "unread_count": 2, "members": [{ "user_id": "5" }, { "user_id": "7" }] }]),
    );
    assert!(lit(&app), "another thread is still unread: the dot stays");
    // a second read, then the count is zero
    std::thread::sleep(std::time::Duration::from_millis(1100));
    app.on_net(NetEvent::DmRead { all: false });
    assert_eq!(asks(&mut rx), 1);
    threads(
      &mut app,
      json!([{ "id": 12, "is_group": false, "unread_count": 0, "members": [{ "user_id": "5" }, { "user_id": "7" }] }]),
    );
    assert!(!lit(&app), "nothing unread on the account: the dot goes");
    // an answer nobody asked for does not clear anything
    dot(&mut app);
    threads(&mut app, json!([]));
    assert!(lit(&app));
    // signed out: nothing
    app.me = None;
    app.on_net(NetEvent::DmRead { all: true });
    assert!(lit(&app));
  }

  fn marks(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::DmMark { thread }) => Some(thread.to_string()),
        _ => None,
      })
      .collect()
  }

  // opening the tab reads no conversation as read: only the one you are looking at when a line of theirs lands, or
  // that you write to, is marked
  #[test]
  fn a_conversation_is_marked_read_only_when_you_are_looking_at_it() {
    let (mut app, mut rx) = boot();
    threads(
      &mut app,
      json!([
        { "id": 12, "is_group": false, "members": [{ "user_id": "5" }, { "user_id": "7" }] },
        { "id": 13, "is_group": false, "members": [{ "user_id": "5" }, { "user_id": "8" }] },
      ]),
    );
    marks(&mut rx);
    let mut v = frame("12", "90", "7", "hello");
    v["message"]["is_group"] = json!(false);
    v["message"]["to_user_id"] = json!("5");
    tell(&mut app, &v);
    assert_eq!(marks(&mut rx), ["12"], "their line landed while the tab is up: that conversation, not the other");
    // a burst is one mark
    let mut v2 = frame("12", "91", "7", "again");
    v2["message"]["is_group"] = json!(false);
    v2["message"]["to_user_id"] = json!("5");
    tell(&mut app, &v2);
    assert!(marks(&mut rx).is_empty());
    // looking at something else: nothing is marked
    app.select(0);
    let mut v3 = frame("13", "92", "8", "psst");
    v3["message"]["is_group"] = json!(false);
    v3["message"]["to_user_id"] = json!("5");
    tell(&mut app, &v3);
    assert!(marks(&mut rx).is_empty());
    // a window that is not in front: nothing is marked
    let i = app.tab_of(Kind::Whispers).unwrap();
    app.select(i);
    app.focused = false;
    let mut v4 = frame("13", "93", "8", "psst2");
    v4["message"]["is_group"] = json!(false);
    v4["message"]["to_user_id"] = json!("5");
    tell(&mut app, &v4);
    assert!(marks(&mut rx).is_empty());
    // signed out: nothing
    app.focused = true;
    app.me = None;
    app.dm_looked_at("8");
    assert!(marks(&mut rx).is_empty());
  }
}
