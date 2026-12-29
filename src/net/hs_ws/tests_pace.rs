// the socket's one send line (pace.rs): the server drops every frame past 30 a second without a word, so a hello of
// many tabs goes one frame per 80ms, the sign-in first and the tab on screen first
use super::*;
use pace::{GAP, Pace};

fn ty(f: &Value) -> &str {
  f["type"].as_str().unwrap_or("")
}

// every frame the line gives, with the time it went, the clock moved on by hand to each next turn
fn drain(p: &mut Pace, mut now: Instant) -> Vec<(Instant, Value)> {
  let mut out = Vec::new();
  while let Some(at) = p.next_at(now) {
    now = now.max(at);
    out.push((now, p.take(now).expect("a waiting frame is due at its time")));
  }
  out
}

fn tabs(n: usize) -> State {
  let mut st = State { token: Some("t".into()), ..State::default() };
  for i in 0..n {
    apply(&mut st, Cmd::Join(Platform::Twitch, format!("tw{i:02}").into()));
    apply(&mut st, Cmd::Join(Platform::Kick, format!("kk{i:02}").into()));
    apply(&mut st, Cmd::YtSub(format!("@yy{i:02}").into()));
  }
  st.feeds.insert("new".into());
  st
}

#[test]
fn sixty_tabs_of_three_legs_go_out_one_frame_per_80ms_sign_in_first_and_the_tab_on_screen_first() {
  let mut st = tabs(60);
  // the rooms are capped at the server's 50: the rest are turned away, not sent
  assert_eq!(st.rooms.len(), MAX_ROOMS);
  // tab 7 is on screen
  apply(
    &mut st,
    Cmd::Front(vec![
      (Platform::Twitch, "tw07".into()),
      (Platform::Kick, "kk07".into()),
      (Platform::Youtube, "@yy07".into()),
    ]),
  );
  let mut p = Pace::default();
  for f in hello(&st) {
    p.push(f);
  }
  let t0 = Instant::now();
  let sent = drain(&mut p, t0);
  assert!(sent.len() > 80, "{}", sent.len());
  assert_eq!(ty(&sent[0].1), "authenticate");
  assert_eq!(sent[0].0, t0, "the sign-in goes at once");
  for w in sent.windows(2) {
    assert!(w[1].0 - w[0].0 >= GAP, "two frames {:?} apart", w[1].0 - w[0].0);
  }
  // the tab on screen joins right after the sign-in: twitch (2 frames), then its kick and youtube rooms
  let names: Vec<String> =
    sent[1..6].iter().map(|(_, f)| format!("{}:{}", ty(f), f["channel"].as_str().unwrap_or(""))).collect();
  assert_eq!(
    names,
    ["channel:join:tw07", "irc:join:tw07", "channel:join:kk07", "channel:join:yy07", "channel:join:tw00"],
    "{names:?}"
  );
  // the lanes: every join before every youtube subscribe before every feed
  let at = |name: &str| sent.iter().rposition(|(_, f)| ty(f) == name);
  let first = |name: &str| sent.iter().position(|(_, f)| ty(f) == name);
  assert!(at("channel:join") < first("youtube:subscribe"));
  assert!(at("youtube:subscribe") < first("feed:join"));
  // its subscribe is the first of them
  let sub = &sent[first("youtube:subscribe").unwrap()].1;
  assert_eq!(sub["channelId"], "@yy07");
  // every tab's room is asked for once, whole
  assert_eq!(sent.iter().filter(|(_, f)| ty(f) == "channel:join").count(), MAX_ROOMS);
}

#[test]
fn a_frame_goes_at_once_when_nothing_went_in_the_last_80ms_and_waits_out_the_rest() {
  let mut p = Pace::default();
  let t0 = Instant::now();
  p.push(json!({"type": "chat:origin_tag"}));
  assert!(p.take(t0).is_some(), "an idle line adds no wait");
  p.push(json!({"type": "chat:origin_tag"}));
  assert!(p.take(t0 + GAP - Duration::from_millis(1)).is_none());
  assert_eq!(p.next_at(t0), Some(t0 + GAP));
  assert!(p.take(t0 + GAP).is_some());
  p.push(json!({"type": "chat:origin_tag"}));
  assert!(p.take(t0 + Duration::from_secs(5)).is_some(), "a long quiet is idle too");
  assert!(p.next_at(t0).is_none(), "nothing waits");
}

#[test]
fn a_new_tabs_joins_wait_behind_the_hello_only_by_the_pace_and_live_frames_pass_the_subscribes() {
  let mut p = Pace::default();
  let t0 = Instant::now();
  for f in [
    json!({"type": "feed:join", "feed": "new"}),
    json!({"type": "youtube:subscribe", "channelId": "@a"}),
    json!({"type": "channel:join", "platform": "twitch", "channel": "a"}),
    json!({"type": "presence:heartbeat"}),
    json!({"type": "authenticate", "token": "t"}),
    json!({"type": "channel:leave", "platform": "twitch", "channel": "a"}),
  ] {
    p.push(f);
  }
  let order: Vec<_> = drain(&mut p, t0).iter().map(|(_, f)| ty(f).to_owned()).collect();
  assert_eq!(
    order,
    ["authenticate", "channel:join", "channel:leave", "presence:heartbeat", "youtube:subscribe", "feed:join"]
  );
}

// switching tabs while the hello is still going moves that tab's waiting joins up, never a room's leave before its join
#[test]
fn a_tab_opened_while_the_line_is_long_goes_to_the_front_and_a_leave_stays_after_its_join() {
  let mut st = tabs(10);
  let mut p = Pace::default();
  for f in hello(&st) {
    p.push(f);
  }
  p.push(json!({"type": "channel:leave", "platform": "kick", "channel": "kk09"}));
  let t0 = Instant::now();
  // the sign-in is out; tab 9 is picked
  p.take(t0);
  apply(&mut st, Cmd::Front(vec![(Platform::Kick, "kk09".into())]));
  p.promote(&st.order);
  let rest: Vec<_> = drain(&mut p, t0 + GAP).into_iter().map(|(_, f)| f).collect();
  let kk: Vec<_> = rest.iter().filter(|f| f["channel"] == "kk09").map(ty).collect();
  assert_eq!(kk, ["channel:join", "channel:leave"]);
  assert_eq!(rest[0]["channel"], "kk09", "{:?}", rest[0]);
}

#[test]
fn a_room_past_the_cap_is_told_once_to_its_tab_and_not_sent() {
  let mut st = State::default();
  for i in 0..MAX_ROOMS {
    assert_eq!(apply(&mut st, Cmd::Join(Platform::Twitch, format!("c{i:02}").into())).len(), 2);
  }
  assert!(apply(&mut st, Cmd::Join(Platform::Kick, "over".into())).is_empty());
  assert!(apply(&mut st, Cmd::Join(Platform::Kick, "over".into())).is_empty());
  assert!(apply(&mut st, Cmd::YtSub("@Late".into())).is_empty(), "no room to join: no subscribe either");
  assert!(st.yt.is_empty());
  let (tx, rx) = std::sync::mpsc::channel();
  assert!(tell_full(&mut st, &Out::Pipe(tx)));
  let got: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(got.as_slice(), [NetEvent::RoomFull(Platform::Kick, k), NetEvent::RoomFull(Platform::Youtube, y)]
      if &**k == "over" && &**y == "@late"),
    "{} told",
    got.len()
  );
  // told once: asking again says nothing; leaving makes a seat, and the same room is told again if it is turned away again
  apply(&mut st, Cmd::Join(Platform::Kick, "over".into()));
  assert!(st.said_full.is_empty());
}

// the server's own answer names no room: it is the join sent last
#[test]
fn the_servers_max_channels_answer_is_told_to_the_room_joined_last() {
  let mut st = State::default();
  apply(&mut st, Cmd::YtSub("@Chan".into()));
  st.last_join = pace::room_of(&json!({"type": "channel:join", "platform": "youtube", "channel": "chan"}));
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let frame = json!({"type": "error", "message": "max channels reached"});
  assert!(dispatch(&frame, &mut st, &out).is_none());
  assert!(dispatch(&frame, &mut st, &out).is_none());
  let got: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(got.as_slice(), [NetEvent::RoomFull(Platform::Youtube, k)] if &**k == "@chan"),
    "told once, by the feed's own name"
  );
}
