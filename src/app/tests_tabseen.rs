// a channel tab's read time and the dot that follows it, headless: opening a tab tells the account once, a read
// elsewhere clears the dot only when it came after what lit it, and signed out nothing is told or heard

use super::*;
use crate::model::tabsync::frame;
use crate::net::{Cmd, NetEvent};
use serde_json::json;

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.focused = true;
  app.me = Some(crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.hs_authed = true;
  let list = json!({"type": "multichat:config", "rev": 5, "channels": [
    {"id": "fo_one", "twitch": "fo_one"}, {"id": "x-q", "twitch": "x_q"}]});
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
  let (fo_one, x_q) = (tab_named(&app, "fo_one"), tab_named(&app, "x_q"));
  told(&mut rx);
  app.select(x_q);
  let got = told(&mut rx);
  assert_eq!(got.len(), 1);
  assert_eq!(got[0].0, "x-q", "the account's id for the tab, not its name");
  // the same tab again at once is one tell; another tab is its own
  app.select(fo_one);
  app.select(x_q);
  app.select(x_q);
  let got = told(&mut rx);
  assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["fo_one", "x-q"]);
  // a page tab is no channel
  let feed = app.tabs.iter().position(|t| t.kind == crate::model::tabs::Kind::Feed);
  if let Some(f) = feed {
    app.select(f);
    assert!(told(&mut rx).is_empty());
  }
  // signed out: nothing is told
  app.me = None;
  app.select(fo_one);
  assert!(told(&mut rx).is_empty());
}

#[test]
fn a_read_elsewhere_clears_the_dot_only_when_it_came_after_what_lit_it() {
  let (mut app, _rx) = boot();
  let (fo_one, x_q) = (tab_named(&app, "fo_one"), tab_named(&app, "x_q"));
  app.select(fo_one);
  line(&mut app, x_q);
  assert!(app.tabs[x_q].unread);
  let lit = app.tabs[x_q].unread_at;
  // a read from before the line: the dot stays
  app.on_net(NetEvent::TabSeen("x-q".into(), lit - 1));
  assert!(app.tabs[x_q].unread, "an older read leaves it lit");
  // a read after it: cleared
  app.on_net(NetEvent::TabSeen("x-q".into(), lit));
  assert!(!app.tabs[x_q].unread);
  // a new line lights it again, and a read of a different tab does nothing to it
  line(&mut app, x_q);
  assert!(app.tabs[x_q].unread);
  app.on_net(NetEvent::TabSeen("fo_one".into(), i64::MAX / 4));
  assert!(app.tabs[x_q].unread);
  // an id the list has no tab for is nothing
  app.on_net(NetEvent::TabSeen("nobody".into(), i64::MAX / 4));
  assert!(app.tabs[x_q].unread);
  // a stream event's yellow clears the same way
  app.tabs[x_q].unread = false;
  app.tabs[x_q].event = true;
  app.tabs[x_q].unread_at = 100;
  app.on_net(NetEvent::TabSeen("x-q".into(), 100));
  assert!(!app.tabs[x_q].event);
  // signed out: nothing is heard
  line(&mut app, x_q);
  app.me = None;
  app.on_net(NetEvent::TabSeen("x-q".into(), i64::MAX / 4));
  assert!(app.tabs[x_q].unread);
}
