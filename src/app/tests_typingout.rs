// typing a dm tells its other side, headless: once per 3s per thread, only for a heatsync dm to a person with a
// one-to-one thread, never for a twitch whisper, a command, an empty box or another tab
use std::time::{Duration, Instant};

use super::*;
use crate::model::tabs::Kind;
use crate::model::whisper::{Status, Via, Whisper, Who};
use crate::net::{Cmd, NetEvent, social};
use winit::keyboard::Key;

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn dm(id: &str, name: &str, via: Via) -> Whisper {
  Whisper {
    key: 0,
    ext: "".into(),
    ts: 1_000,
    out: false,
    who: Who { via, id: id.into(), login: name.to_lowercase().into(), name: name.into(), color: 0xffffff },
    text: "hi".into(),
    status: Status::Sent,
    refs: Box::default(),
  }
}

// signed in as heatsync user 5, the whispers tab up, a dm from amy (77) with a one-to-one thread 3 with her, a dm
// from bob (9) whose thread is not listed, and a twitch whisper from cat (31)
fn boot() -> (App, Asked) {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  app.me = Some(crate::net::auth::Me {
    username: "me".into(),
    platform: "twitch".into(),
    twitch: Some("me".into()),
    twitch_id: Some(1),
    names: vec!["me".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.hs_uid = Some("5".into());
  let i = app.tab_of(Kind::Whispers).expect("a whispers tab");
  app.select(i);
  app.on_whispers(
    vec![dm("9", "bob", Via::Heatsync), dm("31", "cat", Via::Twitch), dm("77", "amy", Via::Heatsync)],
    false,
  );
  let list = serde_json::json!({ "threads": [
    { "id": 3, "is_group": false, "members": [{ "user_id": "5" }, { "user_id": "77" }] },
  ]});
  app.on_net(NetEvent::DmThreads { list: crate::model::dmplace::directory(&list), unread: 0 });
  while asked.try_recv().is_ok() {}
  (app, asked)
}

fn told(asked: &mut Asked) -> Vec<String> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| if let Cmd::Social(social::Cmd::DmTyping { thread }) = c { Some(thread.to_string()) } else { None })
    .collect()
}

// the list asks among everything sent, and no typing among it
fn asked_list(asked: &mut Asked) -> usize {
  let all: Vec<Cmd> = std::iter::from_fn(|| asked.try_recv().ok()).collect();
  assert!(!all.iter().any(|c| matches!(c, Cmd::Social(social::Cmd::DmTyping { .. }))));
  all.iter().filter(|c| matches!(c, Cmd::Social(social::Cmd::DmThreads))).count()
}

#[test]
fn a_key_in_a_dm_draft_tells_the_thread_once_per_three_seconds() {
  let (mut app, mut asked) = boot();
  app.on_key(Key::Character("h"), Some("h"));
  assert_eq!(told(&mut asked), ["3"], "the last person in a dm is amy: her thread");
  app.on_key(Key::Character("i"), Some("i"));
  assert!(told(&mut asked).is_empty(), "the next key inside the gap says nothing");
  let t = Instant::now();
  app.dm_typing_out(t + Duration::from_secs(2));
  assert!(told(&mut asked).is_empty());
  app.dm_typing_out(t + Duration::from_secs(4));
  assert_eq!(told(&mut asked), ["3"], "past the gap it says it again");
}

#[test]
fn reply_and_dm_lines_find_their_person_and_a_command_finds_nobody() {
  let (mut app, mut asked) = boot();
  app.line.set_text("/r hello".into());
  app.dm_typing_out(Instant::now());
  assert_eq!(told(&mut asked), ["3"]);
  app.whisper.told = None;
  app.line.set_text("/dm amy hello".into());
  app.dm_typing_out(Instant::now());
  assert_eq!(told(&mut asked), ["3"]);
  for line in ["", "   ", "/dm amy", "/dm nobody hello", "/w amy hello", "/follow amy", "//hello", "/mute amy"] {
    app.whisper.told = None;
    app.line.set_text(line.into());
    app.dm_typing_out(Instant::now());
    assert!(told(&mut asked).is_empty(), "{line:?}");
  }
}

#[test]
fn a_whisper_a_stranger_another_tab_and_a_signed_out_box_say_nothing() {
  let (mut app, mut asked) = boot();
  // the last person is a twitch whisper: no thread, no signal
  app.on_whispers(vec![dm("31", "cat", Via::Twitch)], true);
  app.whisper.timeline.last = Some(dm("31", "cat", Via::Twitch).who);
  app.line.set_text("hello".into());
  app.dm_typing_out(Instant::now());
  assert!(told(&mut asked).is_empty());
  app.whisper.timeline.last = Some(dm("77", "amy", Via::Heatsync).who);
  app.select(0);
  app.dm_typing_out(Instant::now());
  assert!(told(&mut asked).is_empty(), "only from the whispers tab");
  let i = app.tab_of(Kind::Whispers).unwrap();
  app.select(i);
  app.me = None;
  app.dm_typing_out(Instant::now());
  assert!(told(&mut asked).is_empty(), "signed out");
}

#[test]
fn a_thread_not_listed_yet_asks_for_the_list_and_tells_nothing() {
  let (mut app, mut asked) = boot();
  // the list was not asked for lately
  app.whisper.threads = Default::default();
  app.whisper.timeline.last = Some(dm("9", "bob", Via::Heatsync).who);
  app.line.set_text("hello".into());
  app.dm_typing_out(Instant::now());
  assert_eq!(asked_list(&mut asked), 1, "the list is asked for, and nothing else");
}
