// opening a thread, headless: a signed-in reader counts one heat click for the post, once a minute, never for
// their own post, and a signed-out reader counts nothing
use super::*;
use crate::model::post::{Post, parse};
use crate::net::{Cmd, social};
use serde_json::json;

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn post(id: &str, user: &str) -> Post {
  parse(&json!({"base36_id": id, "username": user, "user_id": "9", "content": "hello feed"})).unwrap()
}

fn boot() -> (App, Asked) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), false);
  app.set = Settings::default();
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  posts(&mut app);
  (app, asked)
}

// a login clears the feed to read it again, so the posts are put back after it
fn posts(app: &mut App) {
  app.feed.posts = vec![post("00004c", "bob"), post("00004d", "me_dev")];
  app.feed.loaded = true;
}

fn login(app: &mut App) {
  app.on_net(NetEvent::Me(Some(crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: None,
    twitch_id: Some(77),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  })));
}

fn clicks(asked: &mut Asked) -> Vec<Box<str>> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(social::Cmd::HeatClick { id }) => Some(id),
      _ => None,
    })
    .collect()
}

#[test]
fn opening_a_thread_counts_one_click_for_its_post() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  clicks(&mut asked);
  app.feed_open("00004c");
  assert_eq!(clicks(&mut asked), ["00004c".into()]);
  app.feed_open("00004c");
  assert!(clicks(&mut asked).is_empty(), "the same post inside its minute is not asked again");
}

#[test]
fn your_own_post_and_a_signed_out_reader_count_nothing() {
  let (mut app, mut asked) = boot();
  app.feed_open("00004c");
  assert!(clicks(&mut asked).is_empty(), "signed out");
  login(&mut app);
  posts(&mut app);
  clicks(&mut asked);
  app.feed_open("00004d");
  assert!(clicks(&mut asked).is_empty(), "your own post");
}
