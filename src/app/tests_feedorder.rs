// the feed's two list switches (the website's feed order and hide anonymous posts): both stay on this computer,
// a flip draws the list again from its newest post
use super::*;
use crate::model::feed::{MORE_ID, View};
use crate::model::post::parse;
use crate::net::NetEvent;
use crate::net::social::Page;

fn post(id: &str, user: &str, anon: bool) -> crate::model::post::Post {
  let uid = if anon { serde_json::Value::Null } else { serde_json::json!("9") };
  let mut p = parse(&serde_json::json!({"base36_id": id, "username": user, "user_id": uid, "content": id})).unwrap();
  p.ts = crate::util::time::now_ms() - 5000;
  p
}

// the feed tab up on the new view: two named posts and one anonymous, more pages behind them
fn boot() -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.set = Settings::default();
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let feed = app.tabs.iter().position(|t| t.kind == Kind::Feed).expect("a feed tab");
  app.select(feed);
  app.feed.set_view(View::New);
  let posts = vec![post("00003c", "bob", false), post("00002b", "x", true), post("00001a", "cat", false)];
  app.on_net(NetEvent::Feed(Page { view: View::New, page: 1, posts, hot: false, cold: false, more: true }));
  app.redraw();
  app
}

fn ids(app: &App) -> Vec<String> {
  // the status line a flip says is no row of the list (it has no id)
  app.tabs[app.active].view.msgs().filter(|m| !m.id.is_empty()).map(|m| m.id.to_string()).collect()
}

fn flip(app: &mut App, cmd: &str) {
  super::tests_sendto::type_and_send(app, cmd);
  app.redraw();
}

#[test]
fn hiding_anonymous_posts_takes_them_off_the_list_and_showing_brings_them_back() {
  let mut app = boot();
  assert!(ids(&app).iter().any(|i| i == "00002b"), "an anonymous post is on the list by default");
  flip(&mut app, "/hideanon on");
  assert!(app.set.hide_anon);
  let on = ids(&app);
  assert!(!on.iter().any(|i| i == "00002b") && on.iter().any(|i| i == "00003c") && on.iter().any(|i| i == "00001a"));
  flip(&mut app, "/hideanon off");
  assert!(ids(&app).iter().any(|i| i == "00002b"));
}

#[test]
fn oldest_first_puts_the_latest_post_at_the_bottom_and_the_more_line_at_the_top() {
  let mut app = boot();
  let newest = ids(&app);
  assert!(app.tabs[app.active].view.top);
  let at = |v: &[String], id: &str| v.iter().position(|i| i == id).unwrap();
  assert!(at(&newest, "00003c") < at(&newest, "00001a") && at(&newest, "00001a") < at(&newest, MORE_ID));
  flip(&mut app, "/feedoldest on");
  let oldest = ids(&app);
  assert!(!app.tabs[app.active].view.top, "a list read from the bottom, like chat");
  assert!(at(&oldest, MORE_ID) < at(&oldest, "00001a") && at(&oldest, "00001a") < at(&oldest, "00003c"));
  let posts: Vec<&String> = oldest.iter().filter(|i| i.starts_with("0000")).collect();
  assert_eq!(posts.last().map(|s| s.as_str()), Some("00003c"), "{oldest:?}");
  flip(&mut app, "/feedoldest off");
  assert!(app.tabs[app.active].view.top);
  assert_eq!(ids(&app), newest);
}

#[test]
fn a_live_anonymous_post_joins_the_new_view_unless_they_are_hidden() {
  let mut app = boot();
  app.on_net(NetEvent::FeedLive(post("00004d", "y", true)));
  assert!(ids(&app).iter().any(|i| i == "00004d"));
  flip(&mut app, "/hideanon on");
  assert!(!ids(&app).iter().any(|i| i == "00004d" || i == "00002b"));
}

#[test]
fn the_two_switches_stay_on_this_computer() {
  for id in ["hide_anon", "feed_oldest"] {
    let d = crate::model::schema::def(id).unwrap();
    assert!(matches!(d.wire, crate::model::schema::Wire::None), "{id} is not sent anywhere");
  }
}

#[test]
fn the_more_line_stays_pickable_when_the_order_flips() {
  let mut app = boot();
  flip(&mut app, "/feedoldest on");
  let h = app.chat_area().h;
  let i = app.active;
  assert!(app.tabs[i].view.select_id(MORE_ID, &mut app.res, h));
}
