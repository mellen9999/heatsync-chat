// said your name, headless: read at login and when the account says it changed, listed from the settings screen
// (settings › your name), marked seen when looked at, and said once as a count when a login finds lines waiting
use super::lists::Kind as ListKind;
use super::*;
use crate::model::ownname::View;
use crate::net::ownname::{Fail, Op};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use serde_json::json;

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn boot() -> (App, Asked) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.focused = true;
  (app, asked)
}

fn login(app: &mut App) {
  app.on_net(NetEvent::Me(Some(crate::net::auth::Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: None,
    twitch_id: Some(77),
    names: vec!["mellen".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  })));
}

// the own-name ops among what was sent
fn ops(asked: &mut Asked) -> Vec<Op> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| if let Cmd::Social(social::Cmd::OwnName(op)) = c { Some(op) } else { None })
    .collect()
}

fn view(state: &str, unread: u32, hits: usize) -> View {
  let hit = |i: usize| {
    json!({"platform": "kick", "channel": "xqc", "username": format!("bob{i}"), "display_name": format!("Bob{i}"),
      "snippet": "hey mellen", "matched_at": crate::util::time::utc_iso(crate::util::time::now_ms() - 3 * 3_600_000), "url": "/logs/kick/xqc?m=1"})
  };
  let hits: Vec<_> = (0..hits).map(hit).collect();
  crate::model::ownname::read(&json!({"state": state, "on": true, "unread": unread, "seen": 0, "hits": hits})).unwrap()
}

fn rows(app: &App) -> Vec<String> {
  let l = app.screen.as_ref().and_then(|s| s.ls.as_deref()).expect("the list is open");
  l.lines().0.iter().filter_map(|l| if let L::Row { a, b, .. } = l { Some(format!("{a}|{b}")) } else { None }).collect()
}

fn said(app: &App) -> Vec<String> {
  app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect()
}

#[test]
fn a_login_reads_the_list_once_and_signed_out_reads_nothing() {
  let (mut app, mut asked) = boot();
  assert!(ops(&mut asked).is_empty(), "signed out: nothing is asked");
  login(&mut app);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Load]));
  // signed out again: what was held goes, and an answer that lands late is nothing
  app.on_net(NetEvent::Me(None));
  app.on_net(NetEvent::OwnName(Ok(view("done", 3, 1))));
  assert!(!said(&app).iter().any(|s| s.contains("said your name")));
  assert!(ops(&mut asked).is_empty());
}

#[test]
fn lines_waiting_at_login_are_counted_once_and_a_quiet_list_says_nothing() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  ops(&mut asked);
  app.on_net(NetEvent::OwnName(Ok(view("done", 0, 2))));
  assert!(said(&app).iter().all(|s| !s.contains("new")), "no unread, no count");
  app.on_net(NetEvent::OwnName(Ok(view("done", 3, 3))));
  let counts = |a: &App| said(a).into_iter().filter(|s| s.starts_with("3 new")).count();
  assert_eq!(counts(&app), 1);
  // another push, still unread: the count is said once a login, not on every read
  app.on_net(NetEvent::OwnName(Ok(view("done", 4, 4))));
  assert_eq!(counts(&app), 1);
  assert!(ops(&mut asked).is_empty(), "a count said is not a look: nothing is marked seen");
}

#[test]
fn the_list_shows_each_line_and_looking_at_it_marks_them_seen() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  ops(&mut asked);
  app.on_net(NetEvent::OwnName(Ok(view("done", 2, 2))));
  app.list_open(ListKind::Named);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Load, Op::Seen]), "opened: read again, and the count restarts");
  assert_eq!(rows(&app), ["Bob0: hey mellen|kick xqc · 3h", "Bob1: hey mellen|kick xqc · 3h"].map(|s| s.to_owned()));
  // a line that lands while it is open is seen at once
  app.on_net(NetEvent::OwnName(Ok(view("done", 1, 3))));
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Seen]));
  assert_eq!(rows(&app).len(), 3);
  // nothing unread: nothing to mark
  app.on_net(NetEvent::OwnName(Ok(view("done", 0, 3))));
  assert!(ops(&mut asked).is_empty());
}

#[test]
fn an_empty_list_says_why() {
  let (mut app, mut asked) = boot();
  app.list_open(ListKind::Named);
  assert!(rows(&app)[0].contains("log in"), "{:?}", rows(&app));
  login(&mut app);
  ops(&mut asked);
  for (state, word) in
    [("off", "off"), ("no-name", "link"), ("setting-up", "again"), ("pending", "checking"), ("done", "nobody")]
  {
    app.on_net(NetEvent::OwnName(Ok(view(state, 0, 0))));
    let r = rows(&app);
    assert_eq!(r.len(), 1, "{state}: {r:?}");
    assert!(r[0].contains(word), "{state}: {r:?}");
  }
}

#[test]
fn a_read_that_failed_says_so_and_a_lapsed_session_is_a_sign_in_again() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  ops(&mut asked);
  app.list_open(ListKind::Named);
  app.on_net(NetEvent::OwnName(Err(Fail::Other)));
  assert!(rows(&app)[0].contains("couldn't"), "{:?}", rows(&app));
  app.on_net(NetEvent::OwnName(Err(Fail::Auth)));
  assert!(std::iter::from_fn(|| asked.try_recv().ok()).any(|c| matches!(c, Cmd::Unauthorized)));
}

#[test]
fn a_push_reads_again_through_the_gate() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  ops(&mut asked);
  for _ in 0..5 {
    app.on_net(NetEvent::Refetch(crate::model::livegate::Ask::OwnName));
  }
  assert_eq!(ops(&mut asked).len(), 1, "a burst of pushes is one read");
}
