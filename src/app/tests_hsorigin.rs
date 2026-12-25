// heatsync's word that a line went through heatsync (`chat:origin`, the room's seed), for anyone's lines: keyed
// by message id, born [H] or flipped in place, one send on two feeds one row, and never matched by words
use super::*;
use crate::model::mark::Mark;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::irc::Chat;

fn app() -> App {
  let _ = std::fs::remove_dir_all(store::folder());
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one kick:x_q".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  a
}

fn said(p: Platform, id: &str, who: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MsgKind::Chat, id.into(), who.into(), who.into(), body.into());
  m
}

fn tw(a: &mut App, id: &str, body: &str) {
  a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, id, "amy", body)));
}

fn kick(a: &mut App, id: &str, body: &str) {
  a.on_relay(Platform::Kick, "x_q", vec![said(Platform::Kick, id, "amy", body)], false);
}

fn push(a: &mut App, p: Platform, key: &str, id: &str, sid: &str) {
  a.on_net(NetEvent::HsOrigin { platform: p, key: key.into(), ids: vec![(id.into(), sid.into())] });
}

fn marks(a: &App) -> Vec<Mark> {
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  a.tabs[i].view.msgs().map(Mark::of).collect()
}

fn shown(a: &App) -> usize {
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  a.tabs[i].view.found()
}

#[test]
fn a_line_on_screen_flips_to_h_when_the_push_lands() {
  let mut a = app();
  tw(&mut a, "t1", "gg");
  kick(&mut a, "k1", "gg");
  assert_eq!(marks(&a), [Mark::Twitch, Mark::Kick]);
  push(&mut a, Platform::Kick, "x_q", "k1", "");
  assert_eq!(marks(&a), [Mark::Twitch, Mark::Heatsync], "only the named line, only upward");
}

#[test]
fn a_push_before_the_line_makes_it_born_h() {
  let mut a = app();
  push(&mut a, Platform::Twitch, "fo_one", "t1", "");
  tw(&mut a, "t1", "gg");
  tw(&mut a, "t2", "gg");
  assert_eq!(marks(&a), [Mark::Heatsync, Mark::Twitch], "by id: the same words on another line stay [T]");
}

#[test]
fn words_alone_never_make_someone_elses_line_h() {
  let mut a = app();
  push(&mut a, Platform::Twitch, "fo_one", "t1", "");
  tw(&mut a, "t9", "same words");
  assert_eq!(marks(&a), [Mark::Twitch]);
}

#[test]
fn one_send_on_two_feeds_is_one_row() {
  let mut a = app();
  tw(&mut a, "t1", "gg");
  kick(&mut a, "k1", "gg");
  assert_eq!(shown(&a), 2);
  push(&mut a, Platform::Twitch, "fo_one", "t1", "S");
  push(&mut a, Platform::Kick, "x_q", "k1", "S");
  assert_eq!(shown(&a), 1, "equal send ids fold");
  tw(&mut a, "t2", "again");
  kick(&mut a, "k2", "again");
  push(&mut a, Platform::Twitch, "fo_one", "t2", "S2");
  push(&mut a, Platform::Kick, "x_q", "k2", "S3");
  assert_eq!(shown(&a), 3, "different send ids never fold");
}

// which rows read their words in the twitch room (the fold lent it): (platform, lent)
fn legs(a: &mut App) -> Vec<(Platform, bool)> {
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  // a row takes the room when its tab is next drawn
  a.active = i;
  a.redraw();
  let said = a.tabs[i].view.msgs().filter(|m| m.kind.said());
  said.map(|m| (m.platform, m.x.as_ref().is_some_and(|x| x.twitch_leg))).collect()
}

// anyone's send: when twitch's copy is the one that folds away, the row that stands (kick's) stands for both legs
// and reads its words in the twitch room, whether the copies were already on screen or are born folded. when
// twitch's copy stands, nothing is lent
#[test]
fn the_row_standing_for_a_send_reads_the_twitch_room_when_twitchs_copy_folds() {
  let mut a = app();
  tw(&mut a, "t1", "gg");
  kick(&mut a, "k1", "gg");
  push(&mut a, Platform::Kick, "x_q", "k1", "S");
  assert_eq!(legs(&mut a), [(Platform::Twitch, false), (Platform::Kick, false)], "kick claimed it, nothing folded yet");
  push(&mut a, Platform::Twitch, "fo_one", "t1", "S");
  assert_eq!(shown(&a), 1);
  assert_eq!(legs(&mut a), [(Platform::Twitch, false), (Platform::Kick, true)], "twitch's copy folded into kick's row");
  // born folded: the push came before both lines
  let mut a = app();
  push(&mut a, Platform::Kick, "x_q", "k1", "S");
  push(&mut a, Platform::Twitch, "fo_one", "t1", "S");
  kick(&mut a, "k1", "gg");
  tw(&mut a, "t1", "gg");
  assert_eq!(legs(&mut a), [(Platform::Kick, true), (Platform::Twitch, false)]);
  // twitch claims first: kick's copy folds, and twitch's row is in its own room already
  let mut a = app();
  tw(&mut a, "t1", "gg");
  kick(&mut a, "k1", "gg");
  push(&mut a, Platform::Twitch, "fo_one", "t1", "S");
  push(&mut a, Platform::Kick, "x_q", "k1", "S");
  assert_eq!(legs(&mut a), [(Platform::Twitch, false), (Platform::Kick, false)]);
}

#[test]
fn the_seed_marks_what_it_names_and_a_born_copy_folds() {
  let mut a = app();
  tw(&mut a, "t1", "gg");
  a.on_net(NetEvent::HsOrigin {
    platform: Platform::Twitch,
    key: "fo_one".into(),
    ids: vec![("t1".into(), "S".into())],
  });
  push(&mut a, Platform::Kick, "x_q", "k1", "S");
  kick(&mut a, "k1", "gg");
  assert_eq!(shown(&a), 1, "the kick copy is born [H] with the same send id: folded");
}

// a socket that came back re-reads the origins of every open room: a push missed in the drop must not leave
// a line [T]/[K]/[Y]
#[test]
fn a_reconnect_reseeds_every_open_room_once() {
  let (net, mut rx) = Net::tap();
  let _ = std::fs::remove_dir_all(store::folder());
  let mut a = App::new(net, vec!["fo_one kick:x_q".into(), "fo_one".into()], false);
  a.resized(720, 400);
  while rx.try_recv().is_ok() {}
  a.on_net(NetEvent::HsUp);
  let mut got: Vec<(Platform, String)> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| if let crate::net::Cmd::Seed(p, k) = c { Some((p, k.to_string())) } else { None })
    .collect();
  got.sort_by_key(|(p, k)| (p.name(), k.clone()));
  assert_eq!(got, [(Platform::Kick, "x_q".into()), (Platform::Twitch, "fo_one".into())], "each room once");
}

// one send's events in every order they can arrive: the own-send notice (only on the sender's devices), each
// feed's echo, each feed's push. whatever the order, the send is one row. the case that broke it: a send from
// a phone to twitch + kick read twice on the desktop — the notice made the twitch echo [H] before its send id came, the
// push then skipped it as already [H], so it never claimed the send and the kick copy stood beside it
#[derive(Clone, Copy, Debug)]
enum Ev {
  Notice,
  Tw,
  Kick,
  Yt,
  PushTw,
  PushKick,
  PushYt,
}

fn orders(evs: &[Ev]) -> Vec<Vec<Ev>> {
  if evs.len() <= 1 {
    return vec![evs.to_vec()];
  }
  let mut out = Vec::new();
  for i in 0..evs.len() {
    let mut rest = evs.to_vec();
    let e = rest.remove(i);
    for mut tail in orders(&rest) {
      tail.insert(0, e);
      out.push(tail);
    }
  }
  out
}

fn play(order: &[Ev], tw_login: &str, kick_login: &str, me: bool) -> usize {
  let _ = std::fs::remove_dir_all(store::folder());
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one kick:x_q yt:@lofi".into()], false);
  a.resized(720, 400);
  if me {
    a.mentions.set(["me_dev"]);
  }
  for e in order {
    match e {
      Ev::Notice => a.on_net(NetEvent::Origin("gfm".into())),
      Ev::Tw => a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, "t1", tw_login, "gfm"))),
      Ev::Kick => a.on_relay(Platform::Kick, "x_q", vec![said(Platform::Kick, "k1", kick_login, "gfm")], false),
      Ev::Yt => a.on_relay(Platform::Youtube, "@lofi", vec![said(Platform::Youtube, "y1", "@me_devpvp", "gfm")], false),
      Ev::PushTw => push(&mut a, Platform::Twitch, "fo_one", "t1", "S"),
      Ev::PushKick => push(&mut a, Platform::Kick, "x_q", "k1", "S"),
      Ev::PushYt => push(&mut a, Platform::Youtube, "@lofi", "y1", "S"),
    }
  }
  shown(&a)
}

#[test]
fn one_send_is_one_row_in_every_arrival_order() {
  use Ev::*;
  let mut bad = Vec::new();
  for order in orders(&[Notice, Tw, Kick, PushTw, PushKick]) {
    // the sender's own devices: kick knows them by another login, or by the same one
    for kick_login in ["me_dev2", "me_dev"] {
      let n = play(&order, "me_dev", kick_login, true);
      if n != 1 {
        bad.push(format!("sender kick={kick_login} {order:?} -> {n} rows"));
      }
    }
  }
  for order in orders(&[Tw, Kick, PushTw, PushKick]) {
    let n = play(&order, "amy", "amy", false);
    if n != 1 {
      bad.push(format!("viewer {order:?} -> {n} rows"));
    }
  }
  assert!(bad.is_empty(), "{} orders drew the send twice:\n{}", bad.len(), bad.join("\n"));
}

// three feeds: 5040 orders for the sender, too slow to run whole on every test run — every 11th of them,
// which still puts each event first, last and between every pair; every viewer order
#[test]
fn one_send_on_three_feeds_is_one_row_in_every_arrival_order() {
  use Ev::*;
  let mut bad = Vec::new();
  for order in orders(&[Notice, Tw, Kick, Yt, PushTw, PushKick, PushYt]).iter().step_by(11) {
    let n = play(order, "me_dev", "me_dev2", true);
    if n != 1 {
      bad.push(format!("sender {order:?} -> {n} rows"));
    }
  }
  for order in orders(&[Tw, Kick, Yt, PushTw, PushKick, PushYt]) {
    let n = play(&order, "amy", "amy", false);
    if n != 1 {
      bad.push(format!("viewer {order:?} -> {n} rows"));
    }
  }
  assert!(bad.is_empty(), "{} orders drew the send twice:\n{}", bad.len(), bad.join("\n"));
}

// a moderator removes ONE feed's copy of a send. the send is one row with its other copies folded under it, and
// a delete or ban aimed at a folded copy left the row on screen
fn greyed(a: &App) -> Vec<(String, bool)> {
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let v = &a.tabs[i].view;
  v.shown_msgs().map(|m| (m.body.to_string(), m.flags & crate::model::message::flag::CLEARED != 0)).collect()
}

fn one_send(a: &mut App, tw_login: &str, kick_login: &str) {
  a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, "t1", tw_login, "gfm")));
  a.on_relay(Platform::Kick, "x_q", vec![said(Platform::Kick, "k1", kick_login, "gfm")], false);
  push(a, Platform::Twitch, "fo_one", "t1", "S");
  push(a, Platform::Kick, "x_q", "k1", "S");
  tw(a, "t2", "bystander");
  assert_eq!(shown(a), 2, "the send is one row");
}

#[test]
fn a_delete_of_either_copy_greys_the_sends_row() {
  for (p, id) in [(Platform::Twitch, "t1"), (Platform::Kick, "k1")] {
    let mut a = app();
    one_send(&mut a, "amy", "amy");
    match p {
      Platform::Twitch => a.on_chat("fo_one", Chat::ClearMsg("t1".into(), "amy".into())),
      _ => a.on_net(NetEvent::RelayDelete { platform: p, key: "x_q".into(), id: id.into() }),
    }
    assert_eq!(greyed(&a), [("gfm".into(), true), ("bystander".into(), false)], "{p:?} copy deleted");
  }
}

#[test]
fn a_ban_of_either_copys_login_greys_the_sends_row() {
  for p in [Platform::Twitch, Platform::Kick] {
    let mut a = app();
    one_send(&mut a, "me_dev", "me_dev2");
    match p {
      Platform::Twitch => a.on_chat("fo_one", Chat::ClearUser { login: "me_dev".into(), secs: Some(60) }),
      _ => a.on_net(NetEvent::RelayClear {
        platform: p,
        key: "x_q".into(),
        login: "me_dev2".into(),
        penalty: crate::model::runs::Penalty::Timeout(Some(60)),
        by: "".into(),
      }),
    }
    assert_eq!(greyed(&a), [("gfm".into(), true), ("bystander".into(), false)], "{p:?} ban");
  }
}

#[test]
fn a_twitch_ban_leaves_a_kick_chatter_of_the_same_name_alone() {
  let mut a = app();
  tw(&mut a, "t1", "on twitch");
  kick(&mut a, "k1", "on kick");
  a.on_chat("fo_one", Chat::ClearUser { login: "amy".into(), secs: Some(60) });
  assert_eq!(greyed(&a), [("on twitch".into(), true), ("on kick".into(), false)]);
}

// the server tags youtube's line of a heatsync send with its send id 2-6s after the send (70s when youtube is slow),
// and the `chat:origin` push can lag or never reach a viewer. the tagged line itself says which send it is, so the
// send is one row for a logged-out viewer, a signed-in one and the sender, in every order
fn yt_tagged(a: &mut App, behind_ms: i64, who: &str) {
  let v =
    serde_json::json!({"user": who, "text": "gfm", "id": "y1", "_sendId": "S", "timestamp": now_ms() + behind_ms});
  a.on_relay(Platform::Youtube, "@lofi", vec![crate::net::relay::youtube(&v).unwrap()], false);
}

fn fresh(sender: bool) -> App {
  let _ = std::fs::remove_dir_all(store::folder());
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one kick:x_q yt:@lofi".into()], false);
  a.resized(720, 400);
  if sender {
    a.mentions.set(["me_dev"]);
  }
  a
}

#[test]
fn a_tagged_youtube_line_joins_the_send_in_every_order_and_for_every_viewer() {
  use Ev::*;
  let mut bad = Vec::new();
  for behind in [2_000, 6_000, 70_000] {
    // a stranger or a signed-in viewer: no notice, and no push for youtube at all
    for order in orders(&[Tw, Kick, Yt, PushTw, PushKick]) {
      let mut a = fresh(false);
      for e in &order {
        match e {
          Tw => a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, "t1", "amy", "gfm"))),
          Kick => a.on_relay(Platform::Kick, "x_q", vec![said(Platform::Kick, "k1", "amy", "gfm")], false),
          Yt => yt_tagged(&mut a, behind, "@amy"),
          PushTw => push(&mut a, Platform::Twitch, "fo_one", "t1", "S"),
          _ => push(&mut a, Platform::Kick, "x_q", "k1", "S"),
        }
      }
      if shown(&a) != 1 {
        bad.push(format!("viewer {behind}ms {order:?} -> {} rows", shown(&a)));
      }
    }
    // the sender's own device: the notice, echoes under other logins
    for order in orders(&[Notice, Tw, Kick, Yt, PushTw, PushKick]).iter().step_by(7) {
      let mut a = fresh(true);
      for e in order {
        match e {
          Notice => a.on_net(NetEvent::Origin("gfm".into())),
          Tw => a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, "t1", "me_dev", "gfm"))),
          Kick => a.on_relay(Platform::Kick, "x_q", vec![said(Platform::Kick, "k1", "me_dev2", "gfm")], false),
          Yt => yt_tagged(&mut a, behind, "@me_devpvp"),
          PushTw => push(&mut a, Platform::Twitch, "fo_one", "t1", "S"),
          _ => push(&mut a, Platform::Kick, "x_q", "k1", "S"),
        }
      }
      if shown(&a) != 1 {
        bad.push(format!("sender {behind}ms {order:?} -> {} rows", shown(&a)));
      }
    }
  }
  assert!(bad.is_empty(), "{} orders drew the send twice:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn a_tagged_youtube_row_is_drawn_when_nothing_joins_it() {
  let mut a = fresh(false);
  tw(&mut a, "t1", "gfm");
  a.on_relay(Platform::Youtube, "@lofi", vec![said(Platform::Youtube, "y1", "@amy", "other")], false);
  assert_eq!(shown(&a), 2, "the test's youtube feed is on this tab: a row that does not show would prove nothing");
}
