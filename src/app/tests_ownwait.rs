// a line of yours from another device waits up to 450ms for heatsync's word, so it is drawn once as [H] and never
// twice (a [T] and a [K]) with one taken away after: the app watching while the extension sends
use super::*;
use crate::model::mark::Mark;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::auth::Me;
use crate::net::irc::Chat;

fn app() -> App {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one kick:x_q".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  let me = Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: Some("me_dev".into()),
    youtube: None,
    packs: vec![],
  };
  a.on_net(NetEvent::Me(Some(me)));
  a
}

fn said(p: Platform, id: &str, who: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "x");
  (m.kind, m.id, m.login, m.nick, m.body) = (MsgKind::Chat, id.into(), who.into(), who.into(), body.into());
  m
}

fn tw(a: &mut App, id: &str, who: &str, body: &str) {
  a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, id, who, body)));
}

fn kick(a: &mut App, id: &str, who: &str, body: &str) {
  a.on_relay(Platform::Kick, "x_q", vec![said(Platform::Kick, id, who, body)], false);
}

fn marks(a: &App) -> Vec<Mark> {
  let i = a.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(Mark::of).collect()
}

#[test]
fn both_echoes_then_the_word_is_one_h_row_and_nothing_drew_before_it() {
  let mut a = app();
  tw(&mut a, "t1", "me_dev", "gg");
  kick(&mut a, "k1", "me_dev", "gg");
  assert!(marks(&a).is_empty(), "nothing drawn while heatsync has not said");
  a.on_net(NetEvent::Origin("gg".into()));
  assert_eq!(marks(&a), [Mark::Heatsync], "one row, drawn once, as [H]");
}

#[test]
fn the_word_first_draws_the_echoes_at_once() {
  let mut a = app();
  a.on_net(NetEvent::Origin("gg".into()));
  tw(&mut a, "t1", "me_dev", "gg");
  assert_eq!(marks(&a).len(), 1, "the word was already here: no wait");
  assert!(a.own_wait.due(Instant::now()).is_none());
}

#[test]
fn the_ids_heatsync_names_let_go_the_lines_they_name() {
  let mut a = app();
  tw(&mut a, "t1", "me_dev", "gg");
  kick(&mut a, "k1", "me_dev", "gg");
  a.on_net(NetEvent::HsOrigin {
    platform: Platform::Kick,
    key: "x_q".into(),
    ids: vec![("k1".into(), "s".into(), 0, 0)],
  });
  assert_eq!(marks(&a), [Mark::Kick], "the named line is drawn, one leg so far: [K]");
  assert!(a.own_wait.due(Instant::now()).is_some(), "the twitch leg still waits its turn");
}

#[test]
fn no_word_at_all_draws_both_once_the_wait_is_up() {
  let mut a = app();
  tw(&mut a, "t1", "me_dev", "gg");
  kick(&mut a, "k1", "me_dev", "gg");
  assert!(marks(&a).is_empty());
  a.own_wait_over();
  assert_eq!(marks(&a).len(), 2, "what it always was: both legs, nothing lost");
}

#[test]
fn the_wait_ends_by_itself() {
  let mut a = app();
  tw(&mut a, "t1", "me_dev", "gg");
  assert!(a.own_wait.due(Instant::now()).is_some(), "a wake is asked for");
  std::thread::sleep(std::time::Duration::from_millis(own_wait::WAIT_MS as u64 + 30));
  a.own_wait_tick();
  assert_eq!(marks(&a).len(), 1);
  assert!(a.own_wait.due(Instant::now()).is_none());
}

#[test]
fn a_line_of_this_apps_own_send_is_never_held() {
  let mut a = app();
  a.origins.note(now_ms(), "gg".into());
  tw(&mut a, "t1", "me_dev", "gg");
  assert_eq!(marks(&a).len(), 1);
}

#[test]
fn someone_elses_line_is_never_held() {
  let mut a = app();
  tw(&mut a, "t1", "amy", "gg");
  assert_eq!(marks(&a).len(), 1);
}

#[test]
fn a_tab_with_one_feed_holds_nothing() {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  a.mentions.set(["me_dev"]);
  tw(&mut a, "t1", "me_dev", "gg");
  assert_eq!(marks(&a).len(), 1, "there is no twin to fold");
}

// the loop asks each wait "are you due" against its own `now`, taken before the ask. a wait that is over must read as
// due then: it once never did (the ask rebuilt the time from the clock, a hair past `now`), so a line of yours from
// another device in a twitch+youtube tab stayed held for good unless heatsync spoke for it, which a twitch-only
// desktop never hears
#[test]
fn a_wait_that_is_over_runs_when_the_loop_asks() {
  use crate::util::time::set_now;
  let t0 = 1_800_000_000_000;
  set_now(t0);
  let mut a = app();
  tw(&mut a, "t1", "me_dev", "gg");
  assert!(marks(&a).is_empty(), "held");
  set_now(t0 + own_wait::WAIT_MS + 10);
  a.waits_tick(Instant::now());
  assert_eq!(marks(&a).len(), 1, "the loop's own turn let it go");
  assert!(a.own_wait.due(Instant::now()).is_none());
}
