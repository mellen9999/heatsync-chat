// /vod, headless: the command asks for the vod's facts, the answer takes over the channel's tab, buckets are
// drawn as the clock reaches them, keys drive the clock and leaving gives the tab back
use super::*;
use crate::model::replay::{parse_bucket, parse_vod};
use crate::net::{Cmd, social};
use serde_json::json;
use winit::keyboard::{Key, NamedKey};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn boot() -> (App, Asked) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.focused = true;
  (app, asked)
}

fn run(app: &mut App, text: &str) {
  app.line.set_text(text.into());
  app.send();
}

fn social_asks(asked: &mut Asked) -> Vec<social::Cmd> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(s @ (social::Cmd::Vod(_) | social::Cmd::VodChat { .. })) => Some(s),
      _ => None,
    })
    .collect()
}

fn shown(app: &App) -> Vec<String> {
  app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect()
}

// open vod 42 with one line two seconds in; returns the bucket it asked for
fn open(app: &mut App, asked: &mut Asked, kind: &str) -> Option<(u32, i64)> {
  run(app, "/vod https://www.twitch.tv/videos/42");
  assert!(matches!(social_asks(asked).as_slice(), [social::Cmd::Vod(id)] if &**id == "42"));
  let facts = json!({"channel_login": "fo_one", "created_at": "2026-12-22T10:00:00Z", "duration_seconds": 3600,
    "type": kind});
  app.on_net(NetEvent::Vod { id: "42".into(), res: Ok(parse_vod(&facts, "42").unwrap()) });
  social_asks(asked).into_iter().find_map(|c| match c {
    social::Cmd::VodChat { epoch, bucket, .. } => Some((epoch, bucket)),
    _ => None,
  })
}

fn land(app: &mut App, epoch: u32, bucket: i64) {
  let start = app.replay.as_ref().unwrap().r.vod.start;
  let line = json!([start, "bob", "Bob", null, [], "from the vod", null, null, 0, "a"]);
  let body = json!({"v": 1, "lines": [line], "events": [], "saved": {"day": true}});
  app.on_net(NetEvent::VodChat { epoch, bucket, res: parse_bucket(&body, "fo_one", start) });
}

#[test]
fn a_vod_takes_over_the_tab_and_q_gives_it_back() {
  let (mut app, mut asked) = boot();
  let (epoch, bucket) = open(&mut app, &mut asked, "archive").expect("the bucket under the clock is asked");
  assert!(app.replay_shown().is_some());
  land(&mut app, epoch, bucket);
  assert!(shown(&app).iter().any(|s| s.contains("from the vod")), "{:?}", shown(&app));
  assert!(app.replay_key(Key::Named(NamedKey::Space)));
  assert!(!app.replay.as_ref().unwrap().r.playing(), "space pauses");
  assert!(app.replay_key(Key::Character("l")));
  assert!(app.replay_key(Key::Character("g")));
  for k in ["2", ":", "0", "0"] {
    app.replay_key(Key::Character(k));
  }
  app.replay_key(Key::Named(NamedKey::Enter));
  assert_eq!(app.replay.as_ref().unwrap().r.pos(now_ms()), 120_000, "g jumps to the typed time");
  assert!(app.replay_key(Key::Character("q")));
  assert!(app.replay.is_none());
  assert!(!shown(&app).iter().any(|s| s.contains("from the vod")), "the live tab is back");
}

#[test]
fn a_late_bucket_and_a_highlight_change_nothing() {
  let (mut app, mut asked) = boot();
  assert!(open(&mut app, &mut asked, "highlight").is_none());
  assert!(app.replay.is_none(), "only a stream's own recording replays");
  let (epoch, bucket) = open(&mut app, &mut asked, "archive").unwrap();
  app.takeover_close();
  let before = shown(&app);
  app.on_net(NetEvent::VodChat { epoch, bucket, res: None });
  assert_eq!(shown(&app), before);
}

#[test]
fn a_bad_link_asks_nothing() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/vod https://evil.example/videos/1");
  run(&mut app, "/vod 1 nonsense");
  assert!(social_asks(&mut asked).is_empty());
  assert!(app.line.text.is_empty());
}
