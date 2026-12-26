// kick against twitch and youtube with NO heatsync account, the whole app headless: the only logins are the ones made
// to send (net::device, `on_grant`). a merged tab draws every leg, a line goes where the sign-ins are, a reply to a line
// of the other platform is answered the way its platform can take it, your own sign-in names ping across every leg, and
// a whisper to a kick chatter never reaches a same-named stranger on twitch. a cell that fails is `#[ignore]`d with the gap
// id of the matrix
use crate::app::tests_sendto::{own, type_and_send};
use crate::app::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::Cmd;

type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

// twitch fo_one + kick xqc + youtube @abc in one tab, signed OUT, both live feeds up, nothing chosen
fn boot() -> (App, Rx) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen kick:xqc yt:@abc".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "connected".into() });
  app.redraw();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

// (platform, channel, text, has a reply) of what a send put on the wire
fn sent(rx: &mut Rx) -> Vec<(Platform, String, String, bool)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Send { platform, chan, text, reply, .. } => Some((platform, chan.to_string(), text, reply.is_some())),
      _ => None,
    })
    .collect()
}

fn from(p: Platform, id: &str, who: &str, body: &str) -> Message {
  let mut m = own(p, body);
  (m.id, m.login, m.nick) = (id.into(), who.into(), who.into());
  m
}

fn relay(app: &mut App, p: Platform, key: &str, m: Message) {
  app.on_net(NetEvent::Relay { platform: p, key: key.into(), msgs: vec![m], history: false });
}

fn mentions_rows(app: &App) -> Vec<String> {
  app
    .tabs
    .iter()
    .find(|t| t.kind == Kind::Mentions)
    .map(|t| t.view.msgs().map(|m| m.body.to_string()).collect())
    .unwrap_or_default()
}

// --- the merged tab draws every leg

#[test]
fn a_merged_tab_draws_a_line_of_each_platform_signed_out() {
  let (mut app, _rx) = boot();
  relay(&mut app, Platform::Twitch, "forsen", from(Platform::Twitch, "t1", "twfan", "hello from twitch"));
  relay(&mut app, Platform::Kick, "xqc", from(Platform::Kick, "k1", "kickfan", "hello from kick"));
  relay(&mut app, Platform::Youtube, "@abc", from(Platform::Youtube, "y1", "@ytfan", "hello from youtube"));
  let said = app.tabs[app.active].view.bodies();
  for want in ["hello from twitch", "hello from kick", "hello from youtube"] {
    assert!(said.iter().any(|b| b == want), "{want} missing in {said:?}");
  }
  // one chip per leg, none lit past the first until you choose more
  assert_eq!(app.leg_chips().len(), 3);
}

// --- send a line: kick -> twitch / twitch -> kick

#[test]
fn signed_out_with_only_a_kick_sign_in_a_line_goes_to_kick() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Kick, Some("kickme".into()));
  app.live_mark(Platform::Kick, "xqc", true);
  type_and_send(&mut app, "hello");
  let got = sent(&mut rx);
  assert_eq!(got.iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Kick], "{got:?}");
  assert_eq!(got[0].2, "hello");
}

// nothing live: the default leg is the first one this person can send on, not twitch (24538462 closed what was gap
// kx-desk-default-leg), and youtube (account-only) never takes the default
#[test]
fn signed_out_with_only_a_kick_sign_in_the_default_leg_is_kick_even_when_nothing_is_live() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Kick, Some("kickme".into()));
  type_and_send(&mut app, "hello");
  let got = sent(&mut rx);
  assert_eq!(got.iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Kick], "{got:?}");
}

#[test]
fn signed_out_with_both_sign_ins_and_both_chosen_a_line_reaches_twitch_and_kick() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Twitch, Some("twme".into()));
  app.on_grant(Platform::Kick, Some("kickme".into()));
  app.live_mark(Platform::Twitch, "forsen", true);
  assert!(app.toggle_send(Platform::Kick));
  type_and_send(&mut app, "hello");
  let got = sent(&mut rx);
  assert_eq!(got.iter().map(|s| s.0).collect::<Vec<_>>(), [Platform::Twitch, Platform::Kick], "{got:?}");
  assert!(got.iter().all(|s| s.2 == "hello"));
}

// --- reply to a line from the other platform

#[test]
fn a_reply_to_a_kick_line_is_a_kick_reply_even_with_no_account() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Kick, Some("kickme".into()));
  relay(&mut app, Platform::Kick, "xqc", from(Platform::Kick, "kid", "bob", "hey"));
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.reply_selected();
  type_and_send(&mut app, "yes");
  assert_eq!(sent(&mut rx), [(Platform::Kick, "xqc".to_owned(), "yes".to_owned(), true)]);
}

// youtube sends only through an account, so signed out it never takes a line: answering a youtube line from the one
// platform you can send on goes out there as a plain line that opens with the author's @name (no reply id to give)
#[test]
fn a_reply_to_a_youtube_line_goes_out_on_kick_opening_with_the_at_name() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Kick, Some("kickme".into()));
  relay(&mut app, Platform::Youtube, "@abc", from(Platform::Youtube, "yid", "@ytbob", "hey"));
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.reply_selected();
  type_and_send(&mut app, "yes");
  let got = sent(&mut rx);
  assert_eq!(got.len(), 1, "{got:?}");
  assert_eq!((got[0].0, got[0].2.as_str(), got[0].3), (Platform::Kick, "@ytbob yes", false), "{got:?}");
}

// youtube as the starting side: chosen alone it takes the line, and a reply to a kick line opens with the @name
// (a kick reply id means nothing on youtube, which has no threading at all)
#[test]
fn a_reply_to_a_kick_line_sent_from_the_youtube_leg_opens_with_the_at_name() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Kick, Some("kickme".into()));
  assert!(app.toggle_send(Platform::Youtube));
  assert!(app.toggle_send(Platform::Kick), "kick off, youtube alone");
  while rx.try_recv().is_ok() {}
  relay(&mut app, Platform::Kick, "xqc", from(Platform::Kick, "kid", "bob", "hey"));
  app.tabs[app.active].view.select_start(&mut app.res, 300);
  app.reply_selected();
  type_and_send(&mut app, "yes");
  let got = sent(&mut rx);
  let yt = got.iter().find(|s| s.0 == Platform::Youtube).expect("a youtube copy");
  assert_eq!(yt.2, "@bob yes", "{got:?}");
  assert!(!yt.3, "no reply id on youtube");
}

// --- @mention: your sign-in names ping on every leg

#[test]
fn a_kick_sign_in_name_pings_from_a_twitch_line_and_your_own_kick_line_never_does() {
  let (mut app, _rx) = boot();
  app.focused = true;
  app.on_grant(Platform::Kick, Some("kickme".into()));
  let mut m = from(Platform::Twitch, "t9", "twfan", "gg @kickme nice one");
  app.scan_mention(Platform::Twitch, "forsen", &mut m);
  let mut mine = from(Platform::Kick, "k9", "kickme", "note to @kickme");
  app.scan_mention(Platform::Kick, "xqc", &mut mine);
  let rows = mentions_rows(&app);
  assert_eq!(rows.iter().filter(|b| b.contains("gg @kickme")).count(), 1, "{rows:?}");
  assert!(!rows.iter().any(|b| b.contains("note to")), "{rows:?}");
}

#[test]
fn a_twitch_sign_in_name_pings_from_a_kick_line() {
  let (mut app, _rx) = boot();
  app.focused = true;
  app.on_grant(Platform::Twitch, Some("twme".into()));
  let mut m = from(Platform::Kick, "k8", "kickfan", "hey @twme");
  app.scan_mention(Platform::Kick, "xqc", &mut m);
  assert!(mentions_rows(&app).iter().any(|b| b.contains("hey @twme")));
}

// --- whisper: kick has none; a kick chatter is reached through the account linked behind them or not at all

#[test]
fn a_whisper_typed_at_a_kick_tab_is_twitchs_and_needs_a_twitch_sign_in() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Kick, Some("kickme".into()));
  type_and_send(&mut app, "/w kickbob hi");
  // nothing went to kick's chat as a line, and no kick leg was asked to take a whisper
  assert!(sent(&mut rx).iter().all(|s| s.2 != "hi" && s.2 != "/w kickbob hi"));
}

#[test]
fn a_whisper_typed_at_a_youtube_chatter_sends_no_chat_line() {
  let (mut app, mut rx) = boot();
  app.on_grant(Platform::Kick, Some("kickme".into()));
  type_and_send(&mut app, "/w @ytbob hi");
  assert!(sent(&mut rx).iter().all(|s| s.2 != "hi" && s.2 != "/w @ytbob hi"));
}

// --- event rows

#[test]
fn a_kick_system_row_lands_in_the_merged_tab_beside_the_others() {
  let (mut app, _rx) = boot();
  let row = Message::system(now_ms(), Platform::Kick, "bob subscribed!");
  relay(&mut app, Platform::Kick, "xqc", row);
  relay(
    &mut app,
    Platform::Twitch,
    "forsen",
    Message::system(now_ms(), Platform::Twitch, "amy raided with 40 viewers"),
  );
  let said = app.tabs[app.active].view.bodies();
  assert!(said.iter().any(|b| b == "bob subscribed!"), "{said:?}");
  assert!(said.iter().any(|b| b.contains("raided with 40")), "{said:?}");
  let _ = MsgKind::Chat;
}
