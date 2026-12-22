// signed out, a post made on this device can be edited and deleted from it: the site hands back a key with the post,
// the device keeps it, the line menu offers edit and delete on that post only (with the bookmark, never a report on your own), and both go out with the key and no
// login (model::postkeys):
//   cargo test -j2 --release headless_post_keys
use super::*;
use crate::app::pop::Act;
use crate::model::post::parse;
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::social::{self, Page};

fn key(n: u8) -> Box<str> {
  format!("{n:A<43}").into()
}

// the status line said this (it is a line in the tab the person is on)
fn said(app: &App, key: &str) -> bool {
  let want = crate::i18n::t(key);
  app.tabs[app.active].view.msgs().any(|m| &*m.body == want)
}

fn mk(id: &str, user: &str, at: i64) -> crate::model::post::Post {
  let mut p = parse(&serde_json::json!({"base36_id": id, "username": user, "content": "hello feed"})).unwrap();
  p.ts = at;
  p
}

#[test]
fn headless_post_keys() {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.set = Settings::default();
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let now = crate::util::time::now_ms();
  let cmds = |asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
    std::iter::from_fn(|| asked.try_recv().ok()).collect::<Vec<_>>()
  };
  let feed = app.tabs.iter().position(|t| t.kind == Kind::Feed).expect("a feed tab");
  app.select(feed);
  assert!(app.me.is_none(), "signed out");
  // a post made here: the answer carries the key, it is kept and the device is told it is the only one
  app.pending_post = Some(("feed".into(), "hello feed".into()));
  app.on_net(NetEvent::Posted { res: Ok(mk("00004b", "Anonymous", now - 60_000)), key: Some(key(1)) });
  assert_eq!(app.post_keys.get("00004b"), Some(&*key(1)));
  assert!(crate::store::read("post-tickets").unwrap().contains("00004b"), "kept on disk");
  // a key that is not the site's shape is never kept
  app.on_net(NetEvent::Posted { res: Ok(mk("00004z", "Anonymous", now)), key: Some("short".into()) });
  assert!(app.post_keys.get("00004z").is_none());
  let posts = vec![
    mk("00004a", "bob", now - 5000),
    mk("00004b", "Anonymous", now - 60_000),
    mk("00004c", "Anonymous", now - 3_600_000),
  ];
  app.on_net(NetEvent::Feed(Page { view: Default::default(), page: 1, posts, hot: false, cold: false, more: false }));
  app.redraw();
  let pick = |app: &mut App, id: &str| {
    let h = app.chat_area().h;
    let res = &mut app.res;
    assert!(app.tabs[feed].view.select_id(id, res, h), "{id} is on screen");
  };
  let rows = |app: &mut App, id: &str| {
    pick(app, id);
    app.line_menu_key();
    app.pop().map(|p| p.menu.items.iter().map(|r| r.1.clone()).collect::<Vec<_>>()).unwrap_or_default()
  };
  // this device's post: the bookmark that needs no login, edit with its clock and delete; no vote and no report (never your own)
  let r = rows(&mut app, "00004b");
  assert!(r.iter().any(|l| l.starts_with("edit (")) && r.last().map(String::as_str) == Some("delete"), "{r:?}");
  assert!(r.iter().any(|l| l.as_str() == t("app.engage.bookmark")), "{r:?}");
  assert!(!r.iter().any(|l| l.contains("upvote") || l.as_str() == t("app.engage.report")), "{r:?}");
  app.close_pop();
  // someone else's, and an anonymous post whose key this device does not hold: bookmark and report, no edit, no delete
  for id in ["00004a", "00004c"] {
    let r = rows(&mut app, id);
    assert!(!r.iter().any(|l| l.starts_with("edit") || l == "delete"), "{id}: {r:?}");
    assert!(r.iter().any(|l| l.as_str() == t("app.engage.bookmark")), "{id}: {r:?}");
    assert!(r.iter().any(|l| l.as_str() == t("app.engage.report")), "{id}: {r:?}");
    app.close_pop();
  }
  // edit: the key goes with it, and a refusal says only this device can
  while asked.try_recv().is_ok() {}
  pick(&mut app, "00004b");
  app.act(Act::Edit, None, None);
  assert!(app.edit.is_some());
  app.line.insert(" fixed");
  app.send();
  assert!(cmds(&mut asked).iter().any(|c| matches!(
    c,
    Cmd::Social(social::Cmd::Edit { id, text, key: Some(k) }) if &**id == "00004b" && text == "hello feed fixed" && **k == *key(1)
  )));
  app.on_net(NetEvent::Edited { id: "00004b".into(), res: Err(403) });
  assert!(said(&app, "app.engage.device_key"));
  assert!(app.post_keys.get("00004b").is_some(), "a refusal keeps the key");
  app.on_net(NetEvent::Edited { id: "00004b".into(), res: Ok("hello feed fixed".into()) });
  assert!(app.edit.is_none());
  // delete: asks first, goes with the key, and the key goes with the post
  pick(&mut app, "00004b");
  app.act(Act::Delete, None, None);
  assert!(cmds(&mut asked).is_empty(), "nothing before the yes");
  app.pop_key(winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter));
  assert!(cmds(&mut asked).iter().any(|c| matches!(
    c,
    Cmd::Social(social::Cmd::Delete { id, key: Some(k) }) if &**id == "00004b" && **k == *key(1)
  )));
  app.on_net(NetEvent::Deleted { id: "00004b".into(), res: Err(403) });
  assert!(said(&app, "app.engage.device_key"));
  assert!(app.post_keys.get("00004b").is_some());
  app.on_net(NetEvent::Deleted { id: "00004b".into(), res: Ok(()) });
  assert!(app.post_keys.get("00004b").is_none());
  assert!(crate::store::read("post-tickets").is_none(), "an empty list leaves no file");
}

#[test]
fn signed_in_a_post_keeps_no_key() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.me = Some(crate::net::auth::Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: None,
    twitch_id: None,
    names: vec!["mellen".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.pending_post = Some(("feed".into(), String::new()));
  app.on_net(NetEvent::Posted { res: Ok(mk("00004b", "mellen", 0)), key: Some(key(1)) });
  assert!(app.post_keys.get("00004b").is_none());
}
