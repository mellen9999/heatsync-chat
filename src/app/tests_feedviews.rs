// the feed's views (the website's feed sub-row): following, hot and new. the top line of the list names them, enter on
// it switches, each switch reads the list again and an answer for a view left behind is not the new list's
use super::*;
use crate::model::feed::{HOT_ID, VIEW_ID, View};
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
  NetEvent::Feed(Page { view, page: 1, posts, more: false })
}

// the feed tab up, signed out, with a following list of one post
fn boot() -> (App, Asked) {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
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
  app.on_net(NetEvent::Feed(Page { view: View::Following, page: 1, posts: vec![post("00004b", "bob")], more: true }));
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

// the following list: an empty answer is an empty list, one plain line, and nothing is ever asked of hot to fill it
fn empty_following(app: &mut App) {
  // someone is followed, and has posted nothing (signed out with nobody on the list the line offers the twitch import
  // instead, app/feedimport.rs)
  app.local_follows.add("9", "bob");
  app.feed.posts.clear();
  app.on_net(page(View::Following, vec![]));
  app.redraw();
}

#[test]
fn an_empty_following_list_stays_empty_and_never_asks_for_hot() {
  let (mut app, mut asked) = boot();
  empty_following(&mut app);
  assert_eq!(lines(&app)[1..], ["nobody you follow has posted yet · see hot ›"]);
  assert!(!lines(&app).iter().any(|l| l.contains("hello feed")), "no post of anyone's under it");
  assert!(app.feed.posts.is_empty());
  assert!(asked_views(&mut asked).is_empty(), "no read of hot, no read at all");
  assert!(lines(&app)[0].starts_with("[following]  hot  new"), "still on following");
}

#[test]
fn the_see_hot_line_shows_hot_by_enter_and_by_click() {
  let (mut app, mut asked) = boot();
  empty_following(&mut app);
  let h = app.chat_area().h;
  let i = app.active;
  assert!(app.tabs[i].view.select_id(HOT_ID, &mut app.res, h));
  assert!(app.pick_key(Key::Named(NamedKey::Enter)));
  assert_eq!(asked_views(&mut asked), [View::Hot]);
  assert!(lines(&app)[0].starts_with("following  [hot]  new"));
  app.on_net(page(View::Hot, vec![post("00005a", "carol")]));
  assert!(lines(&app).iter().any(|l| l.contains("hello feed")), "hot's posts show");
  // a click on the line does the same
  switch(&mut app);
  switch(&mut app);
  asked_views(&mut asked);
  assert_eq!(app.feed.view, View::Following);
  empty_following(&mut app);
  let a = app.chat_area();
  let row_y = (a.y..a.bottom()).find(|&y| {
    let res = &mut app.res;
    app.tabs[i].view.select_at(a, y, res) && app.tabs[i].view.selected().is_some_and(|m| &*m.id == HOT_ID)
  });
  app.tabs[i].view.deselect();
  let y = row_y.expect("the line is on screen");
  app.pointer = (a.x + 8, y);
  app.click();
  assert_eq!(asked_views(&mut asked), [View::Hot], "a click on the line");
}

// a live post goes where its view takes it: following the people you follow, hot nothing, new everything
#[test]
fn live_posts_go_to_the_view_that_takes_them() {
  let (mut app, _) = boot();
  app.feed.set_follows(vec!["bob".into()]);
  let ids = |app: &App| app.feed.posts.iter().map(|p| p.id.to_string()).collect::<Vec<_>>();
  let live = |app: &mut App, id: &str, user: &str| app.on_net(NetEvent::FeedLive(post(id, user)));
  live(&mut app, "00006a", "stranger");
  assert_eq!(ids(&app), ["00004a"], "a stranger's post stays out of following");
  live(&mut app, "00006b", "bob");
  assert_eq!(ids(&app), ["00006b", "00004a"], "a followed person's post joins");
  switch(&mut app);
  app.on_net(page(View::Hot, vec![post("00007a", "carol")]));
  live(&mut app, "00006c", "bob");
  live(&mut app, "00006d", "stranger");
  assert_eq!(ids(&app), ["00007a"], "hot takes none live");
  switch(&mut app);
  app.on_net(page(View::New, vec![post("00008a", "carol")]));
  live(&mut app, "00006e", "stranger");
  assert_eq!(ids(&app), ["00006e", "00008a"], "new takes every post");
}
