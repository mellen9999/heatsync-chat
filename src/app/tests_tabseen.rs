// a channel tab's read time and the dot that follows it, headless: opening a tab tells the account once, a read
// elsewhere clears the dot only when it came after what lit it, and signed out nothing is told or heard

use super::*;
use crate::model::tabsync::frame;
use crate::net::{Cmd, NetEvent};
use serde_json::json;

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into(), "xqc".into()], false);
  app.focused = true;
  app.me = Some(crate::net::auth::Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: Some("mellen".into()),
    twitch_id: Some(1),
    names: vec!["mellen".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.hs_authed = true;
  let list = json!({"type": "multichat:config", "rev": 5, "channels": [
    {"id": "forsen", "twitch": "forsen"}, {"id": "x-q", "twitch": "xqc"}]});
  app.on_net(NetEvent::TabSync(frame(&list).unwrap()));
  (app, rx)
}

fn told(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(String, i64)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(crate::net::social::Cmd::TabSeen { tab, at }) => Some((tab.to_string(), at)),
      _ => None,
    })
    .collect()
}

// a line landed in a tab that is not the one in front
fn line(app: &mut App, tab: usize) {
  app.touched(tab);
}

fn tab_named(app: &App, name: &str) -> usize {
  app.tabs.iter().position(|t| &*t.name == name).unwrap()
}

#[test]
fn opening_a_channel_tab_tells_the_account_once_under_its_entry_id() {
  let (mut app, mut rx) = boot();
  let (forsen, xqc) = (tab_named(&app, "forsen"), tab_named(&app, "xqc"));
  told(&mut rx);
  app.select(xqc);
  let got = told(&mut rx);
  assert_eq!(got.len(), 1);
  assert_eq!(got[0].0, "x-q", "the account's id for the tab, not its name");
  // the same tab again at once is one tell; another tab is its own
  app.select(forsen);
  app.select(xqc);
  app.select(xqc);
  let got = told(&mut rx);
  assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["forsen", "x-q"]);
  // a page tab is no channel
  let feed = app.tabs.iter().position(|t| t.kind == crate::model::tabs::Kind::Feed);
  if let Some(f) = feed {
    app.select(f);
    assert!(told(&mut rx).is_empty());
  }
  // signed out: nothing is told
  app.me = None;
  app.select(forsen);
  assert!(told(&mut rx).is_empty());
}

#[test]
fn a_read_elsewhere_clears_the_dot_only_when_it_came_after_what_lit_it() {
  let (mut app, _rx) = boot();
  let (forsen, xqc) = (tab_named(&app, "forsen"), tab_named(&app, "xqc"));
  app.select(forsen);
  line(&mut app, xqc);
  assert!(app.tabs[xqc].unread);
  let lit = app.tabs[xqc].unread_at;
  // a read from before the line: the dot stays
  app.on_net(NetEvent::TabSeen("x-q".into(), lit - 1));
  assert!(app.tabs[xqc].unread, "an older read leaves it lit");
  // a read after it: cleared
  app.on_net(NetEvent::TabSeen("x-q".into(), lit));
  assert!(!app.tabs[xqc].unread);
  // a new line lights it again, and a read of a different tab does nothing to it
  line(&mut app, xqc);
  assert!(app.tabs[xqc].unread);
  app.on_net(NetEvent::TabSeen("forsen".into(), i64::MAX / 4));
  assert!(app.tabs[xqc].unread);
  // an id the list has no tab for is nothing
  app.on_net(NetEvent::TabSeen("nobody".into(), i64::MAX / 4));
  assert!(app.tabs[xqc].unread);
  // a stream event's yellow clears the same way
  app.tabs[xqc].unread = false;
  app.tabs[xqc].event = true;
  app.tabs[xqc].unread_at = 100;
  app.on_net(NetEvent::TabSeen("x-q".into(), 100));
  assert!(!app.tabs[xqc].event);
  // signed out: nothing is heard
  line(&mut app, xqc);
  app.me = None;
  app.on_net(NetEvent::TabSeen("x-q".into(), i64::MAX / 4));
  assert!(app.tabs[xqc].unread);
}
