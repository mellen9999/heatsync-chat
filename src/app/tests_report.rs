// reporting a feed post: the row shows on someone else's post only, the reasons are its own menu (keys
// j/k/enter like every menu), the body is what the site's route takes, and the answer is one plain line

use super::pop::Act;
use super::*;
use crate::model::post::parse;
use crate::model::report::{self, Reason};
use crate::net::social::{self, Page};
use crate::net::{Cmd, NetEvent};
use winit::keyboard::{Key, NamedKey};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

// signed in as a viewer with the feed up: bob's post 00004a and the viewer's own 00004b
fn boot(signed_in: bool) -> (App, Asked) {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.set = Settings::default();
  if signed_in {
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
  }
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let now = crate::util::time::now_ms();
  let post = |id: &str, user: &str| {
    let mut p =
      parse(&serde_json::json!({"base36_id": id, "username": user, "user_id": "9", "content": "hello feed"})).unwrap();
    p.ts = now - 5000;
    p
  };
  let feed = app.tabs.iter().position(|t| t.kind == Kind::Feed).expect("a feed tab");
  app.select(feed);
  let posts = vec![post("00004a", "bob"), post("00004b", "mellen")];
  app.on_net(NetEvent::Feed(Page { view: Default::default(), page: 1, posts, hot: false, cold: false, more: false }));
  app.redraw();
  while asked.try_recv().is_ok() {}
  (app, asked)
}

fn pick(app: &mut App, id: &str) {
  let h = app.chat_area().h;
  let i = app.active;
  assert!(app.tabs[i].view.select_id(id, &mut app.res, h), "{id} is on screen");
}

fn rows(app: &mut App, id: &str) -> Vec<String> {
  pick(app, id);
  app.line_menu_key();
  let r = app.pop().map(|p| p.menu.items.iter().map(|r| r.1.clone()).collect()).unwrap_or_default();
  app.close_pop();
  r
}

fn said(app: &App) -> String {
  app.tabs[app.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
}

fn sent(asked: &mut Asked) -> Vec<Cmd> {
  std::iter::from_fn(|| asked.try_recv().ok()).collect()
}

#[test]
fn the_report_row_is_on_someone_elses_post_and_not_on_yours() {
  let (mut app, _asked) = boot(true);
  let theirs = rows(&mut app, "00004a");
  assert!(theirs.contains(&"report".to_owned()), "{theirs:?}");
  let mine = rows(&mut app, "00004b");
  assert!(!mine.contains(&"report".to_owned()), "{mine:?}");
  // logged out the post rows are report and bookmark (kept on this device): nothing else acts without a login
  let (mut out, _asked) = boot(false);
  let r = rows(&mut out, "00004a");
  assert!(r.contains(&"report".to_owned()), "{r:?}");
  assert!(r.contains(&"bookmark".to_owned()), "{r:?}");
  for gone in ["upvote", "edit", "delete"] {
    assert!(!r.iter().any(|x| x.starts_with(gone)), "{gone} shows logged out: {r:?}");
  }
}

#[test]
fn logged_out_every_reason_picks_and_sends_with_no_login_line() {
  for (i, reason) in report::ALL.iter().enumerate() {
    let (mut app, mut asked) = boot(false);
    pick(&mut app, "00004a");
    app.act(Act::Report, None, None);
    assert!(app.pop().is_some(), "the reasons open logged out");
    for _ in 0..i {
      app.pop_key(Key::Character("j"));
    }
    app.pop_key(Key::Named(NamedKey::Enter));
    let got = sent(&mut asked);
    assert!(
      matches!(&got[..], [Cmd::Social(social::Cmd::Report { id, reason: r })] if &**id == "00004a" && r == reason),
      "{} sent for {}",
      got.len(),
      reason.word()
    );
    assert!(said(&app) != "log in at heatsync.org first");
  }
  // the answer is the same one line, and a refusal is never "reported"
  let (mut app, _asked) = boot(false);
  app.on_net(NetEvent::Reported { res: Ok(()) });
  assert_eq!(said(&app), "reported");
  app.on_net(NetEvent::Reported { res: Err(429) });
  assert_eq!(said(&app), "report failed \u{2014} try again");
}

#[test]
fn the_report_row_opens_the_reasons_and_picking_one_sends_its_body() {
  let (mut app, mut asked) = boot(true);
  pick(&mut app, "00004a");
  app.act(Act::Report, None, None);
  let p = app.pop().expect("the reasons open");
  assert_eq!(p.menu.head(), Some("report"));
  let labels: Vec<_> = p.menu.items.iter().map(|r| r.1.as_str()).collect();
  assert_eq!(labels, ["spam", "harassment", "csam", "ncii", "impersonation", "doxxing", "other"]);
  assert!(sent(&mut asked).is_empty(), "nothing goes before a reason is picked");
  // j j enter = csam
  app.pop_key(Key::Character("j"));
  app.pop_key(Key::Character("j"));
  app.pop_key(Key::Named(NamedKey::Enter));
  let got = sent(&mut asked);
  assert!(
    matches!(&got[..], [Cmd::Social(social::Cmd::Report { id, reason: Reason::Csam })] if &**id == "00004a"),
    "{} sent",
    got.len()
  );
  assert!(app.pop().is_none(), "the menu closed");
  // the body the route takes, the english word whatever the language
  assert_eq!(
    report::body("00004a", Reason::Csam),
    serde_json::json!({"content_id": "00004a", "content_type": "message", "reason": "csam", "details": ""})
  );
  let words: Vec<_> = report::ALL.iter().map(|r| r.word()).collect();
  assert_eq!(words, ["spam", "harassment", "csam", "ncii", "impersonation", "doxxing", "other"]);
  // esc sends nothing
  app.act(Act::Report, None, None);
  app.pop_key(Key::Named(NamedKey::Escape));
  assert!(app.pop().is_none() && sent(&mut asked).is_empty());
}

#[test]
fn ok_and_a_refusal_each_say_their_own_line() {
  let (mut app, _asked) = boot(true);
  app.on_net(NetEvent::Reported { res: Ok(()) });
  assert_eq!(said(&app), "reported");
  app.on_net(NetEvent::Reported { res: Err(400) });
  assert_eq!(said(&app), "report failed \u{2014} try again");
  app.on_net(NetEvent::Reported { res: Err(0) });
  assert_eq!(said(&app), "report failed \u{2014} try again");
  // a lapsed login says to log in again, and tells the session
  let (mut app, mut asked) = boot(true);
  app.on_net(NetEvent::Reported { res: Err(401) });
  assert_eq!(said(&app), "log in at heatsync.org first");
  assert!(sent(&mut asked).iter().any(|c| matches!(c, Cmd::Unauthorized)));
}
