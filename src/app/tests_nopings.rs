// "no pings from <person>": their lines show as ever but never ping (edge, rule highlight, sound, popup, mentions
// tab), the list is kept across runs signed out, syncs with the account signed in, and is reachable from the
// line menu and the people list. headless: an away window flashes its title when something would ping
use super::lists::Kind as ListKind;
use super::pop::{Act, Subject};
use super::*;
use crate::model::filter::{self, Filters};
use crate::model::message::{Kind as MsgKind, Message, flag};
use crate::net::auth::Me;
use crate::net::mutes::{Lists, Op, Sync};
use crate::net::{Cmd, NetEvent};
use serde_json::json;
use winit::keyboard::Key;

fn me() -> Me {
  Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  // away, so a ping shows as a title flash
  a.focused = false;
  (a, rx)
}

fn signed_in() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (mut a, rx) = boot();
  a.on_net(NetEvent::Me(Some(me())));
  (a, rx)
}

fn line(p: Platform, login: &str, body: &str) -> Message {
  let mut m = Message::system(now_ms(), p, "");
  (m.kind, m.login, m.nick, m.body) = (MsgKind::Chat, login.into(), login.into(), body.into());
  m
}

fn mention_rows(a: &App) -> usize {
  a.tabs.iter().find(|t| t.kind == Kind::Mentions).map_or(0, |t| t.view.msgs().count())
}

// the line goes through the ping scan; true = it pinged (the title flashes)
fn pings(a: &mut App, m: &mut Message) -> bool {
  a.flash = None;
  a.scan_mention(m.platform, "fo_one", m);
  a.flash.is_some()
}

fn said(a: &App) -> String {
  a.tabs[a.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
}

fn mods(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Op> {
  let mut v = Vec::new();
  while let Ok(c) = rx.try_recv() {
    if let Cmd::Mute(op) = c {
      v.push(op);
    }
  }
  v
}

#[test]
fn a_person_on_no_pings_never_pings_but_everyone_else_does() {
  let (mut a, _rx) = signed_in();
  a.no_pings("twitch:bob", true);
  // a name, and a reply to you: both are mentions for anyone else
  let mut named = line(Platform::Twitch, "bob", "hey @me_dev");
  assert!(!pings(&mut a, &mut named), "no sound, popup or flash");
  assert!(!named.has(flag::ALERT), "no red edge");
  let mut reply = line(Platform::Twitch, "bob", "yes");
  reply.reply_to = Some("me_dev".into());
  assert!(!pings(&mut a, &mut reply) && !reply.has(flag::ALERT));
  assert_eq!(mention_rows(&a), 0, "nothing in the mentions tab");
  // the line itself still shows
  assert!(named.kind.said() && &*named.body == "hey @me_dev");
  // another person, and the same login on another platform, still ping
  let mut other = line(Platform::Twitch, "ann", "hey @me_dev");
  assert!(pings(&mut a, &mut other) && other.has(flag::ALERT));
  let mut kick = line(Platform::Kick, "bob", "hey @me_dev");
  assert!(pings(&mut a, &mut kick), "the kick bob is someone else");
  assert_eq!(mention_rows(&a), 2);
  // allowed again: pings again
  a.no_pings("twitch:bob", false);
  let mut back = line(Platform::Twitch, "bob", "hey @me_dev again");
  assert!(pings(&mut a, &mut back) && back.has(flag::ALERT));
}

#[test]
fn a_blocked_person_never_pings_either() {
  let (mut a, _rx) = signed_in();
  a.block("twitch:troll");
  let mut m = line(Platform::Twitch, "troll", "hey @me_dev");
  assert!(!pings(&mut a, &mut m) && !m.has(flag::ALERT));
  assert_eq!(mention_rows(&a), 0);
}

// a highlight rule with notify and a sound is a ping too: for a person on no pings it neither lights, sounds nor lands
#[test]
fn a_highlight_rule_does_not_ping_for_a_person_on_no_pings() {
  let rules = json!([
    { "id": "a", "enabled": true, "scope": "all", "sound": "knock", "notify": true, "action": "highlight",
      "match": { "type": "keyword", "value": "gg" } },
  ]);
  let (mut a, _rx) = signed_in();
  assert!(filter::edit(|f| f.set_rules_text(&rules.to_string())));
  let m = line(Platform::Twitch, "bob", "gg wp");
  assert!(a.line_cue("fo_one", &m).notify && a.line_cue("fo_one", &m).sound.is_some());
  assert_ne!(filter::with(|f| f.judge(&m, "fo_one", 0, &Default::default(), &mut "".into())) & filter::MARKED, 0);
  a.no_pings("twitch:bob", true);
  let cue = a.line_cue("fo_one", &m);
  assert!(!cue.notify && cue.sound.is_none(), "no sound, no mentions row");
  let look = filter::with(|f| f.judge(&m, "fo_one", 0, &Default::default(), &mut "".into()));
  assert_eq!(look & filter::MARKED, 0, "no highlight edge");
  assert_eq!(look & filter::HIDDEN, 0, "the line still shows");
  let mut live = m.clone();
  assert!(!pings(&mut a, &mut live) && mention_rows(&a) == 0);
  let mut ann = line(Platform::Twitch, "ann", "gg wp");
  assert!(pings(&mut a, &mut ann) && mention_rows(&a) == 1, "someone else's still does");
}

#[test]
fn a_server_rule_hit_from_a_person_on_no_pings_is_dropped() {
  let (mut a, _rx) = signed_in();
  a.no_pings("twitch:bob", true);
  let hit = |user: &str| {
    crate::model::mrules::hit(&json!({ "type": "mention:rule-match", "username": user, "platform": "twitch",
      "channel": "fo_one", "snippet": "big news", "pattern": "news" }))
  };
  let (bob, ann) = (hit("bob"), hit("ann"));
  assert!(bob.is_some(), "the frame parses");
  a.on_rule_hit(bob.unwrap());
  assert_eq!(mention_rows(&a), 0);
  a.on_rule_hit(ann.unwrap());
  assert_eq!(mention_rows(&a), 1);
}

#[test]
fn the_list_is_kept_across_runs_signed_out_and_nothing_is_sent() {
  let (mut a, mut rx) = boot();
  a.no_pings("youtube:bob", true);
  assert!(mods(&mut rx).is_empty(), "signed out: nothing to sync");
  assert!(Filters::load().no_pings().has(Platform::Youtube, "BOB"), "written to the filters file");
  a.no_pings("youtube:bob", false);
  assert!(!Filters::load().no_pings().has(Platform::Youtube, "bob"));
}

#[test]
fn signed_in_changes_go_to_the_account() {
  let (mut a, mut rx) = signed_in();
  mods(&mut rx);
  a.no_pings("twitch:bob", true);
  a.no_pings("twitch:bob", false);
  assert_eq!(mods(&mut rx), [Op::NoPing("twitch:bob".into()), Op::AllowPing("twitch:bob".into())]);
  // a name the server would refuse stays on this machine
  a.no_pings("youtube:a.b", true);
  assert!(mods(&mut rx).is_empty() && filter::with(|f| f.no_pings().has(Platform::Youtube, "a.b")));
}

#[test]
fn another_devices_frames_change_the_list_and_logout_drops_the_accounts_entries() {
  let (mut a, mut rx) = signed_in();
  mods(&mut rx);
  a.no_pings("kick:mine", true);
  assert_eq!(mods(&mut rx), [Op::NoPing("kick:mine".into())]);
  a.on_net(NetEvent::MuteSync(Sync::PingAdded("twitch:bob".into())));
  assert!(filter::with(|f| f.no_pings().has(Platform::Twitch, "bob")));
  assert!(mods(&mut rx).is_empty(), "a change that came from the account is not sent back");
  a.on_net(NetEvent::MuteSync(Sync::PingRemoved("twitch:bob".into())));
  assert!(!filter::with(|f| f.no_pings().has(Platform::Twitch, "bob")));
  a.on_net(NetEvent::MuteSync(Sync::PingAdded("twitch:ann".into())));
  a.on_net(NetEvent::Me(None));
  filter::with(|f| {
    assert!(!f.no_pings().has(Platform::Twitch, "ann"), "the account's entry leaves with the login");
    assert!(f.no_pings().has(Platform::Kick, "mine"), "yours stays");
  });
}

#[test]
fn after_a_login_the_accounts_entries_come_in_and_ours_it_lacks_go_up() {
  let (mut a, mut rx) = boot();
  a.no_pings("twitch:local", true);
  a.on_net(NetEvent::Me(Some(me())));
  mods(&mut rx);
  let lists = |pings| Lists { mutes: vec![], blocks: vec![], blocks_known: false, pings };
  // an older server that has no list: nothing changes, nothing is sent
  a.on_net(NetEvent::Lists(lists(None)));
  assert!(mods(&mut rx).is_empty());
  a.on_net(NetEvent::Lists(lists(Some(vec!["twitch:bob".into()]))));
  filter::with(|f| assert!(f.no_pings().has(Platform::Twitch, "bob") && f.no_pings().has(Platform::Twitch, "local")));
  assert_eq!(mods(&mut rx), [Op::NoPing("twitch:local".into())]);
  // lifted on another device while we were away: it leaves; ours stays
  a.on_net(NetEvent::Lists(lists(Some(vec!["twitch:local".into()]))));
  filter::with(|f| assert!(!f.no_pings().has(Platform::Twitch, "bob") && f.no_pings().has(Platform::Twitch, "local")));
  assert!(mods(&mut rx).is_empty());
}

fn subject(login: &str) -> Subject {
  Subject {
    platform: Platform::Twitch,
    chan: "fo_one".into(),
    login: login.into(),
    nick: "Bob".into(),
    user_id: "".into(),
    msg_id: "".into(),
    color: 0,
    own: false,
    paint: None,
  }
}

#[test]
fn the_line_menu_offers_it_right_after_mute_and_flips() {
  let (mut a, _rx) = boot();
  let who = subject("bob");
  let labels = |a: &App| a.person_rows(&who).into_iter().map(|r| r.1).collect::<Vec<_>>();
  let at = |l: &[String], s: &str| l.iter().position(|r| r == s);
  let l = labels(&a);
  assert_eq!(at(&l, "no pings from Bob"), at(&l, "mute (24h)").map(|i| i + 1), "{l:?}");
  a.act(Act::NoPings, Some(who.clone()), None);
  assert!(filter::with(|f| f.no_pings().has(Platform::Twitch, "bob")));
  assert_eq!(said(&a), "no pings from twitch:bob now");
  let l = labels(&a);
  assert_eq!(at(&l, "allow pings from Bob"), at(&l, "mute (24h)").map(|i| i + 1), "{l:?}");
  a.act(Act::AllowPings, Some(who), None);
  assert!(!filter::with(|f| f.no_pings().has(Platform::Twitch, "bob")));
  assert!(said(&a).starts_with("pings from twitch:bob allowed"));
}

#[test]
fn the_people_list_shows_them_and_x_lets_their_pings_back() {
  let (mut a, _rx) = boot();
  a.no_pings("kick:bob", true);
  a.list_open(ListKind::People);
  let s = a.screen.as_ref().unwrap();
  let (lines, _) = s.lines(&a.set);
  let rows: Vec<String> = lines
    .into_iter()
    .filter_map(|l| if let crate::ui::sheet::L::Row { a, b, .. } = l { Some(format!("{a}|{b}")) } else { None })
    .collect();
  assert_eq!(rows, ["kick:bob|no pings"]);
  a.on_key(Key::Character("x"), Some("x"));
  assert!(!filter::with(|f| f.no_pings().has(Platform::Kick, "bob")));
}
