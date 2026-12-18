// the feed's views (the website's feed sub-row): following, hot and new. the top line of the list names them, enter on
// it switches, each switch reads the list again and an answer for a view left behind is not the new list's
use super::*;
use crate::model::feed::{VIEW_ID, View};
use crate::model::post::parse;
use crate::net::social::{self, Page};
use crate::net::{Cmd, NetEvent};
use winit::keyboard::{Key, NamedKey};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn post(id: &str, user: &str) -> crate::model::post::Post {
  let mut p =
    parse(&serde_json::json!({"base36_id": id, "username": user, "user_id": "9", "content": "hello feed"})).unwrap();
  p.ts = crate::util::time::now_ms() - 5000;
  p
}

fn page(view: View, posts: Vec<crate::model::post::Post>) -> NetEvent {
  NetEvent::Feed(Page { view, page: 1, posts, hot: false, cold: false, more: false })
}

// the feed tab up, signed out, with a following list of one post
fn boot() -> (App, Asked) {
  let (net, mut asked) = Net::tap();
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
  app.on_net(page(View::Following, vec![post("00004a", "bob")]));
  app.redraw();
  while asked.try_recv().is_ok() {}
  (app, asked)
}

fn asked_views(asked: &mut Asked) -> Vec<View> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(social::Cmd::Feed { view, .. }) => Some(view),
      _ => None,
    })
    .collect()
}

fn lines(app: &App) -> Vec<String> {
  app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect()
}

// pick the top line and press enter, as a person does
fn switch(app: &mut App) {
  let h = app.chat_area().h;
  let i = app.active;
  assert!(app.tabs[i].view.select_id(VIEW_ID, &mut app.res, h), "the top line is on screen");
  assert!(app.pick_key(Key::Named(NamedKey::Enter)));
  app.redraw();
}

#[test]
fn the_top_line_names_the_views_and_marks_the_one_shown() {
  let (app, _) = boot();
  assert!(lines(&app)[0].starts_with("[following]  hot  new"), "{:?}", lines(&app)[0]);
}

#[test]
fn enter_on_the_top_line_goes_through_hot_and_new_and_back_reading_each_list() {
  let (mut app, mut asked) = boot();
  switch(&mut app);
  assert_eq!(asked_views(&mut asked), [View::Hot]);
  assert!(lines(&app)[0].starts_with("following  [hot]  new"));
  // the old list is gone at once: nothing of following under the hot line
  assert!(!lines(&app).iter().any(|l| l.contains("hello feed")));
  app.on_net(page(View::Hot, vec![post("00005a", "carol")]));
  assert!(lines(&app).iter().any(|l| l.contains("hello feed")));
  switch(&mut app);
  assert_eq!(asked_views(&mut asked), [View::New]);
  assert!(lines(&app)[0].starts_with("following  hot  [new]"));
  switch(&mut app);
  assert_eq!(asked_views(&mut asked), [View::Following]);
}

#[test]
fn an_answer_for_a_view_left_behind_is_not_the_new_list() {
  let (mut app, mut asked) = boot();
  switch(&mut app);
  asked_views(&mut asked);
  // the following answer that was still on its way
  app.on_net(page(View::Following, vec![post("00004b", "dave")]));
  assert!(app.feed.posts.is_empty(), "{:?}", app.feed.posts.len());
  app.on_net(NetEvent::FeedFailed { status: 500, view: View::Following });
  assert!(app.feed.failed.is_none());
  app.on_net(NetEvent::FeedFailed { status: 500, view: View::Hot });
  assert_eq!(app.feed.failed, Some(500));
}

#[test]
fn a_failed_list_still_has_its_views_so_you_can_leave_it() {
  let (mut app, mut asked) = boot();
  app.on_net(NetEvent::FeedFailed { status: 500, view: View::Following });
  app.feed.posts.clear();
  app.feed_show();
  switch(&mut app);
  assert_eq!(asked_views(&mut asked), [View::Hot]);
}

// the "more" line was a row nothing could pick (j k and a click skip a line no person said), so a feed past its
// first page could not be read on: it is a pressable line now, like the views line
#[test]
fn the_more_line_can_be_picked_and_enter_asks_for_the_next_page() {
  let (mut app, mut asked) = boot();
  app.on_net(NetEvent::Feed(Page {
    view: View::Following,
    page: 1,
    posts: vec![post("00004b", "bob")],
    hot: false,
    cold: false,
    more: true,
  }));
  app.redraw();
  asked_views(&mut asked);
  let h = app.chat_area().h;
  let i = app.active;
  // j from the last post lands on it
  assert!(app.tabs[i].view.select_id("00004b", &mut app.res, h));
  assert!(app.pick_key(Key::Character("j")));
  assert_eq!(app.tabs[i].view.selected().map(|m| m.id.to_string()), Some("more".into()));
  assert!(app.pick_key(Key::Named(NamedKey::Enter)));
  let pages: Vec<u32> = std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(social::Cmd::Feed { page, .. }) => Some(page),
      _ => None,
    })
    .collect();
  assert_eq!(pages, [2]);
}

// the keys that act on a person's line do nothing harmful on the views line
#[test]
fn the_other_line_keys_leave_the_views_line_alone() {
  let (mut app, mut asked) = boot();
  let h = app.chat_area().h;
  let i = app.active;
  assert!(app.tabs[i].view.select_id(VIEW_ID, &mut app.res, h));
  for k in ["u", "r", "c", "o", "s", "m"] {
    app.pick_key(Key::Character(k));
    app.close_pop();
  }
  assert!(app.feed.thread.is_none() && app.screen.is_none());
  assert!(asked_views(&mut asked).is_empty());
}
