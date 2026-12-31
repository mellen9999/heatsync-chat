// a send that never confirms: told in its tab after the timeout, and alt-enter sends again only the legs that
// never confirmed, under the same send id (ext 7b9a530a)
use super::tests_sendto::{boot_all as boot, own, type_and_send};
use super::*;
use crate::model::message::Platform::{Kick, Twitch, Youtube};
use crate::model::pending::TIMEOUT_MS;
use crate::net::Cmd;
use crate::net::irc::Chat;
use winit::keyboard::{Key, ModifiersState, NamedKey};

// every send on the wire: (platform, text, send id)
fn out(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<(Platform, String, String)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Send { platform, text, send, .. } => Some((platform, text, send.map(|s| s.to_string()).unwrap_or_default())),
      _ => None,
    })
    .collect()
}

fn notices(app: &App, word: &str) -> usize {
  app.tabs[app.active].view.bodies().iter().filter(|b| b.contains(word)).count()
}

fn leg(app: &mut App, id: &str, p: Platform, chan: &str, landed: bool) {
  app.on_net(NetEvent::Leg { send: id.into(), platform: p, chan: chan.into(), landed });
}

const LATER: i64 = TIMEOUT_MS + 1000;

#[test]
fn an_unconfirmed_send_is_told_and_only_the_missing_leg_goes_again() {
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "gg");
  let first = out(&mut rx);
  assert_eq!(first.len(), 3);
  let id = first[0].2.clone();
  // twitch echoes; the kick POST was refused (it never went out); youtube's went through
  app.on_chat("fo_one", Chat::Msg(own(Twitch, "gg")));
  leg(&mut app, &id, Kick, "x_q", false);
  leg(&mut app, &id, Youtube, "@abc", true);
  // nothing is told before the timeout, and there is nothing to retry yet
  app.resend_tick(now_ms());
  assert_eq!(notices(&app, "never confirmed"), 0);
  assert!(!app.retry_send());
  // past it: one notice row, once
  app.resend_tick(now_ms() + LATER);
  app.resend_tick(now_ms() + LATER * 2);
  assert_eq!(notices(&app, "never confirmed"), 1);
  // alt-enter: only kick goes again (youtube's POST may be in chat), under the same id
  app.mods = ModifiersState::ALT;
  assert!(app.global_key(Key::Named(NamedKey::Enter)));
  assert_eq!(out(&mut rx), vec![(Kick, "gg".to_string(), id)]);
  // its echo comes: nothing is left to retry
  app.on_relay(Kick, "x_q", vec![own(Kick, "gg")], false);
  app.on_relay(Youtube, "@abc", vec![own(Youtube, "gg")], false);
  assert!(!app.retry_send());
}

#[test]
fn a_leg_whose_post_may_have_landed_is_never_posted_again() {
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "hello");
  let id = out(&mut rx)[0].2.clone();
  app.on_chat("fo_one", Chat::Msg(own(Twitch, "hello")));
  app.on_relay(Youtube, "@abc", vec![own(Youtube, "hello")], false);
  // kick took the POST and never echoed it
  leg(&mut app, &id, Kick, "x_q", true);
  app.resend_tick(now_ms() + LATER);
  assert_eq!(notices(&app, "may be in chat"), 1);
  assert!(app.retry_send());
  assert!(out(&mut rx).is_empty(), "nothing is posted twice");
}

#[test]
fn a_twitch_leg_that_never_echoed_goes_again() {
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "hi");
  let id = out(&mut rx)[0].2.clone();
  app.on_relay(Kick, "x_q", vec![own(Kick, "hi")], false);
  leg(&mut app, &id, Youtube, "@abc", false);
  app.resend_tick(now_ms() + LATER);
  assert!(app.retry_send());
  let again = out(&mut rx);
  assert_eq!(again.iter().map(|l| l.0).collect::<Vec<_>>(), vec![Twitch, Youtube]);
  assert!(again.iter().all(|l| l.1 == "hi" && l.2 == id));
}

fn held(app: &mut App, id: &str, p: Platform, chan: &str, why: crate::net::standing::Why) {
  let r = crate::net::standing::Refusal { send: Some(id.into()), platform: p, chan: chan.into(), why };
  app.on_net(NetEvent::NotSent(r));
}

// one send, one reason (no login at all): the three legs are held, the tab hears it once, nothing "never confirmed"
// follows, and alt-enter sends the line again once logged in
#[test]
fn a_send_with_no_login_says_log_in_once_and_stays_retryable() {
  use crate::net::standing::Why;
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "gg");
  let id = out(&mut rx)[0].2.clone();
  for (p, c) in [(Twitch, "fo_one"), (Kick, "x_q"), (Youtube, "@abc")] {
    held(&mut app, &id, p, c, Why::Out);
  }
  assert_eq!(notices(&app, "sign in with twitch to send, no account needed"), 1, "said once, not once per feed");
  app.resend_tick(now_ms() + LATER);
  assert_eq!(notices(&app, "never confirmed"), 0, "the refusal already said why");
  // the next send says it again (a new send, a new answer)
  // send ids are the clock in milliseconds: a second send in the same one would be the same send
  std::thread::sleep(std::time::Duration::from_millis(3));
  type_and_send(&mut app, "again");
  let id2 = out(&mut rx)[0].2.clone();
  held(&mut app, &id2, Twitch, "fo_one", Why::Out);
  assert_eq!(notices(&app, "sign in with twitch to send, no account needed"), 2);
  // alt-enter: the latest send goes out again, every leg, under its own id
  app.mods = ModifiersState::ALT;
  assert!(app.global_key(Key::Named(NamedKey::Enter)));
  let again = out(&mut rx);
  assert!(again.iter().all(|l| l.2 == id2), "{again:?}");
  assert!(again.iter().any(|l| l.0 == Twitch));
}

// the words name the platform that is held: kick offers its own sign-in, youtube says it needs the account
#[test]
fn a_held_leg_names_its_own_platform_sign_in_and_youtube_needs_the_account() {
  use crate::net::standing::Why;
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "gg");
  let id = out(&mut rx)[0].2.clone();
  held(&mut app, &id, Kick, "x_q", Why::Out);
  assert_eq!(notices(&app, "sign in with kick to send, no account needed"), 1);
  std::thread::sleep(std::time::Duration::from_millis(3));
  type_and_send(&mut app, "again");
  let id2 = out(&mut rx)[0].2.clone();
  held(&mut app, &id2, Youtube, "@abc", Why::Out);
  assert_eq!(notices(&app, "youtube sending needs a heatsync login (ctrl-l)"), 1);
}

// a login in hand that heatsync has not vouched for yet: twitch's leg waits and the line says heatsync is slow,
// never "log in"; the line stays for alt-enter
#[test]
fn a_send_while_the_login_is_being_checked_says_so_plainly() {
  use crate::net::standing::Why;
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "gg");
  let id = out(&mut rx)[0].2.clone();
  held(&mut app, &id, Twitch, "fo_one", Why::Checking);
  assert_eq!(notices(&app, "still checking your login"), 1);
  assert_eq!(notices(&app, "log in"), 0);
  assert_eq!(notices(&app, "not sent"), 1);
  app.on_relay(Kick, "x_q", vec![own(Kick, "gg")], false);
  app.on_relay(Youtube, "@abc", vec![own(Youtube, "gg")], false);
  app.resend_tick(now_ms() + LATER);
  assert_eq!(notices(&app, "never confirmed"), 0, "it already said it, and said alt-enter");
  app.mods = ModifiersState::ALT;
  assert!(app.global_key(Key::Named(NamedKey::Enter)));
  assert_eq!(out(&mut rx).iter().map(|l| (l.0, l.2.clone())).collect::<Vec<_>>(), vec![(Twitch, id)]);
}

// signed out, with a sign-in made only to send: the name you send as is you, so your line's echo confirms the send
// (it used to be told "never confirmed" with the line in chat), and it never pings you
#[test]
fn a_send_only_sign_in_is_confirmed_by_its_own_echo() {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.on_grant(Twitch, Some("me_dev".into()));
  app.live_mark(Twitch, "fo_one", true);
  app.redraw();
  while rx.try_recv().is_ok() {}
  type_and_send(&mut app, "gg");
  assert_eq!(out(&mut rx).len(), 1);
  app.on_chat("fo_one", Chat::Msg(own(Twitch, "gg")));
  app.resend_tick(now_ms() + LATER);
  assert_eq!(notices(&app, "never confirmed"), 0);
  assert!(!app.retry_send());
  assert!(app.mentions.mine(&own(Twitch, "gg")));
  // signing out of it: the name is no longer you
  app.on_grant(Twitch, None);
  assert!(!app.mentions.mine(&own(Twitch, "gg")));
}

// a post that fails puts its words back in the box it left from, and only there, only while the box is empty: one
// that lands after you moved to another tab says so and leaves that tab's box alone
#[test]
fn a_failed_post_comes_back_only_to_the_tab_it_left_from() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let at = |app: &App, name: &str| app.tabs.iter().position(|t| &*t.name == name).unwrap();
  let (a, b) = (at(&app, "fo_one"), at(&app, "x_q"));
  app.select(a);
  type_and_send(&mut app, "/op the old words");
  assert_eq!(app.line.text, "");
  app.select(b);
  app.on_net(NetEvent::Posted { res: Err(429), key: None });
  assert_eq!(app.line.text, "", "another tab's box never gets a post's words");
  // the same refusal while still on its tab: the words are back
  app.select(a);
  type_and_send(&mut app, "/op the old words");
  app.on_net(NetEvent::Posted { res: Err(429), key: None });
  assert_eq!(app.line.text, "/op the old words");
}

// a reply into a thread an admin has locked is its own refusal (net::social::LOCKED, a 403 with the code thread_locked):
// the words come back into the box like any failed post, and it is not read as a lapsed login
#[test]
fn a_reply_to_a_locked_thread_comes_back_with_its_words() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  type_and_send(&mut app, "/op the late reply");
  assert_eq!(app.line.text, "");
  app.on_net(NetEvent::Posted { res: Err(crate::net::social::LOCKED), key: None });
  assert_eq!(app.line.text, "/op the late reply");
}
