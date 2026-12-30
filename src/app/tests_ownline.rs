// a line of yours typed on another device (the extension, the site) reaches this app as an irc line from your own
// login, with nothing sent from here to explain it. it is a line nobody here has drawn: it must be drawn.
use super::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::net::auth::Me;
use crate::net::irc::Chat;

fn me() -> Me {
  Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: Some("me_dev".into()),
    youtube: None,
    packs: vec![],
  }
}

fn app(tabs: &[&str]) -> App {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, tabs.iter().map(|t| (*t).into()).collect(), false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  a.on_net(NetEvent::Me(Some(me())));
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

// the tab that carries this room
fn drawn(a: &App, tab: &str) -> Vec<String> {
  let p = if tab == "fo_one" { Platform::Twitch } else { Platform::Kick };
  let key = if tab == "fo_one" { "fo_one" } else { "x_q" };
  let i = a.tabs_with(p, key)[0];
  a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(|m| m.body.to_string()).collect()
}

#[test]
fn your_line_from_another_device_is_drawn_in_a_twitch_tab() {
  let mut a = app(&["fo_one"]);
  tw(&mut a, "t1", "me_dev", "from the ext");
  assert_eq!(drawn(&a, "fo_one"), ["from the ext"]);
}

#[test]
fn your_line_from_another_device_is_drawn_in_a_merged_tab_once_the_wait_is_up() {
  let mut a = app(&["fo_one kick:x_q"]);
  tw(&mut a, "t1", "me_dev", "from the ext");
  a.own_wait_over();
  assert_eq!(drawn(&a, "fo_one"), ["from the ext"]);
}

// the site's send went to twitch and kick, and this app has them as two tabs: each tab must have its line. one
// feed's copy only folds into a row that feed's tab is drawing
#[test]
fn a_send_to_two_feeds_is_a_line_in_each_separate_tab() {
  let mut a = app(&["fo_one", "kick:x_q"]);
  a.on_net(NetEvent::Origin("gg".into()));
  kick(&mut a, "k1", "me_dev", "gg");
  tw(&mut a, "t1", "me_dev", "gg");
  assert_eq!(drawn(&a, "kick:x_q"), ["gg"]);
  assert_eq!(drawn(&a, "fo_one"), ["gg"], "twitch's tab had no copy: kick's line was drawn in another tab");
}

#[test]
fn the_same_two_tabs_with_twitch_first() {
  let mut a = app(&["fo_one", "kick:x_q"]);
  a.on_net(NetEvent::Origin("gg".into()));
  tw(&mut a, "t1", "me_dev", "gg");
  kick(&mut a, "k1", "me_dev", "gg");
  assert_eq!(drawn(&a, "fo_one"), ["gg"]);
  assert_eq!(drawn(&a, "kick:x_q"), ["gg"], "kick's tab had no copy: twitch's line was drawn in another tab");
}

#[test]
fn a_merged_tab_still_folds_the_two_copies_into_one() {
  let mut a = app(&["fo_one kick:x_q"]);
  a.on_net(NetEvent::Origin("gg".into()));
  kick(&mut a, "k1", "me_dev", "gg");
  tw(&mut a, "t1", "me_dev", "gg");
  a.own_wait_over();
  assert_eq!(drawn(&a, "fo_one").len(), 1);
}

// the catch-up after a restart or a dropped socket hands back lines too, yours among them
#[test]
fn history_keeps_your_lines_from_other_devices() {
  let mut a = app(&["fo_one"]);
  let lines = ["site", "ext", "someone"].into_iter().zip(["me_dev", "me_dev", "amy"]);
  let history: Vec<Chat> =
    lines.enumerate().map(|(i, (b, who))| Chat::Msg(said(Platform::Twitch, &format!("h{i}"), who, b))).collect();
  a.on_net(NetEvent::Backfill("fo_one".into(), history));
  assert_eq!(drawn(&a, "fo_one"), ["site", "ext", "someone"]);
}

// the owner's own tab: twitch merged with youtube. another device (the site, the extension) sent to both legs
mod merged_yt {
  use super::*;
  use crate::util::time::set_now;

  const T0: i64 = 1_800_000_000_000;

  fn pair() -> App {
    set_now(T0);
    let mut a = app(&["nl_kripp yt:@kripparrian"]);
    a.mentions.set(["me_dev", "@me_devpvp"]);
    a
  }

  fn tw(a: &mut App, id: &str, body: &str) {
    a.on_chat("nl_kripp", Chat::Msg(said(Platform::Twitch, id, "me_dev", body)));
  }

  fn yt(a: &mut App, id: &str, body: &str) {
    a.on_relay(Platform::Youtube, "@kripparrian", vec![said(Platform::Youtube, id, "@me_devpvp", body)], false);
  }

  // time passes: the own-line wait runs out and youtube's drip is let out
  fn later(a: &mut App, ms: i64) {
    set_now(now_ms() + ms);
    a.own_wait_tick();
    a.pace_tick();
  }

  fn rows(a: &App) -> Vec<(Platform, String)> {
    let i = a.tabs_with(Platform::Twitch, "nl_kripp")[0];
    a.tabs[i].view.shown_msgs().filter(|m| m.kind.said()).map(|m| (m.platform, m.body.to_string())).collect()
  }

  fn words(a: &App) -> Vec<String> {
    rows(a).into_iter().map(|r| r.1).collect()
  }

  #[test]
  fn word_then_twitch_then_youtube_is_one_row() {
    let mut a = pair();
    a.on_net(NetEvent::Origin("gg".into()));
    tw(&mut a, "t1", "gg");
    yt(&mut a, "y1", "gg");
    later(&mut a, 5000);
    assert_eq!(words(&a), ["gg"]);
  }

  #[test]
  fn word_then_youtube_then_twitch_is_one_row() {
    let mut a = pair();
    a.on_net(NetEvent::Origin("gg".into()));
    yt(&mut a, "y1", "gg");
    tw(&mut a, "t1", "gg");
    later(&mut a, 5000);
    assert_eq!(words(&a), ["gg"]);
  }

  #[test]
  fn twitch_then_word_then_youtube_is_one_row() {
    let mut a = pair();
    tw(&mut a, "t1", "gg");
    a.on_net(NetEvent::Origin("gg".into()));
    yt(&mut a, "y1", "gg");
    later(&mut a, 5000);
    assert_eq!(words(&a), ["gg"]);
  }

  #[test]
  fn youtube_never_comes_after_the_word() {
    let mut a = pair();
    a.on_net(NetEvent::Origin("gg".into()));
    tw(&mut a, "t1", "gg");
    later(&mut a, 60_000);
    assert_eq!(rows(&a), [(Platform::Twitch, "gg".to_owned())]);
  }

  #[test]
  fn youtube_never_comes_and_the_word_is_late() {
    let mut a = pair();
    tw(&mut a, "t1", "gg");
    later(&mut a, 600);
    assert_eq!(words(&a), ["gg"], "drawn once the wait is up");
    a.on_net(NetEvent::Origin("gg".into()));
    later(&mut a, 60_000);
    assert_eq!(words(&a), ["gg"]);
  }

  #[test]
  fn youtube_never_comes_and_no_word_ever_does() {
    let mut a = pair();
    tw(&mut a, "t1", "gg");
    later(&mut a, 60_000);
    assert_eq!(words(&a), ["gg"]);
  }

  #[test]
  fn twitch_refused_the_line_and_only_youtube_has_it() {
    let mut a = pair();
    a.on_net(NetEvent::Origin("gg".into()));
    yt(&mut a, "y1", "gg");
    later(&mut a, 60_000);
    assert_eq!(rows(&a), [(Platform::Youtube, "gg".to_owned())]);
  }

  // a youtube copy that comes long after (youtube polls) is the same send, not a second line
  #[test]
  fn a_late_youtube_copy_folds_into_the_twitch_row() {
    let mut a = pair();
    a.on_net(NetEvent::Origin("gg".into()));
    tw(&mut a, "t1", "gg");
    later(&mut a, 20_000);
    yt(&mut a, "y1", "gg");
    later(&mut a, 5000);
    assert_eq!(words(&a), ["gg"]);
  }

  // youtube's leg of an earlier send never came; the same words sent again must still draw on twitch
  #[test]
  fn the_same_words_sent_again_still_draw_when_the_first_youtube_copy_never_came() {
    let mut a = pair();
    for n in 1..=3 {
      a.on_net(NetEvent::Origin("LUL".into()));
      tw(&mut a, &format!("t{n}"), "LUL");
      later(&mut a, 3000);
    }
    assert_eq!(words(&a), ["LUL", "LUL", "LUL"]);
  }

  // youtube's copy of the first of two quick sends of the same words lands after the second's twitch echo
  #[test]
  fn youtube_copy_of_the_first_send_after_the_seconds_twitch_echo() {
    let mut a = pair();
    a.on_net(NetEvent::Origin("LUL".into()));
    tw(&mut a, "t1", "LUL");
    later(&mut a, 3000);
    a.on_net(NetEvent::Origin("LUL".into()));
    tw(&mut a, "t2", "LUL");
    later(&mut a, 3000);
    yt(&mut a, "y1", "LUL");
    yt(&mut a, "y2", "LUL");
    later(&mut a, 5000);
    assert_eq!(words(&a), ["LUL", "LUL"]);
  }

  // heatsync names the twitch line by id only (no words frame), youtube refused
  #[test]
  fn the_id_alone_names_twitch_and_youtube_never_comes() {
    let mut a = pair();
    tw(&mut a, "t1", "gg");
    a.on_net(NetEvent::HsOrigin {
      platform: Platform::Twitch,
      key: "nl_kripp".into(),
      ids: vec![("t1".into(), "S1".into(), 0, 0)],
    });
    later(&mut a, 60_000);
    assert_eq!(rows(&a), [(Platform::Twitch, "gg".to_owned())]);
  }

  #[test]
  fn ids_name_both_legs_in_either_order() {
    for first_twitch in [true, false] {
      let mut a = pair();
      let t = (Platform::Twitch, "nl_kripp", "t1");
      let y = (Platform::Youtube, "@kripparrian", "y1");
      tw(&mut a, "t1", "gg");
      yt(&mut a, "y1", "gg");
      for (p, k, id) in if first_twitch { [t, y] } else { [y, t] } {
        a.on_net(NetEvent::HsOrigin { platform: p, key: k.into(), ids: vec![(id.into(), "S1".into(), 0, 0)] });
      }
      later(&mut a, 5000);
      assert_eq!(words(&a), ["gg"], "twitch first: {first_twitch}");
    }
  }

  // the id is named for the youtube leg only (twitch's leg unnamed): the twitch row still draws
  #[test]
  fn ids_name_only_the_youtube_leg() {
    let mut a = pair();
    tw(&mut a, "t1", "gg");
    yt(&mut a, "y1", "gg");
    a.on_net(NetEvent::HsOrigin {
      platform: Platform::Youtube,
      key: "@kripparrian".into(),
      ids: vec![("y1".into(), "S1".into(), 0, 0)],
    });
    later(&mut a, 60_000);
    assert!(!words(&a).is_empty());
  }

  // the tab hides its youtube feed (the tab menu's `show youtube: off`): the send is two copies and one of them
  // can't be seen, so a copy of it folding into the hidden one would leave nothing at all
  fn hide(a: &mut App, p: Platform) {
    let i = a.tabs_with(Platform::Twitch, "nl_kripp")[0];
    a.toggle_plat(i, p);
    assert_ne!(a.tab_hides(i), 0, "the feed is hidden");
  }

  #[test]
  fn youtube_hidden_and_its_copy_first_the_twitch_line_still_draws() {
    let mut a = pair();
    hide(&mut a, Platform::Youtube);
    a.on_net(NetEvent::Origin("gg".into()));
    yt(&mut a, "y1", "gg");
    tw(&mut a, "t1", "gg");
    later(&mut a, 5000);
    assert_eq!(rows(&a), [(Platform::Twitch, "gg".to_owned())]);
  }

  #[test]
  fn youtube_hidden_and_twitch_first_it_draws_once() {
    let mut a = pair();
    hide(&mut a, Platform::Youtube);
    a.on_net(NetEvent::Origin("gg".into()));
    tw(&mut a, "t1", "gg");
    yt(&mut a, "y1", "gg");
    later(&mut a, 5000);
    assert_eq!(rows(&a), [(Platform::Twitch, "gg".to_owned())]);
  }

  #[test]
  fn twitch_hidden_and_its_copy_first_the_youtube_line_still_draws() {
    let mut a = pair();
    hide(&mut a, Platform::Twitch);
    a.on_net(NetEvent::Origin("gg".into()));
    tw(&mut a, "t1", "gg");
    yt(&mut a, "y1", "gg");
    later(&mut a, 5000);
    assert_eq!(rows(&a), [(Platform::Youtube, "gg".to_owned())]);
  }

  #[test]
  fn youtube_hidden_and_the_ids_name_youtube_first() {
    let mut a = pair();
    hide(&mut a, Platform::Youtube);
    yt(&mut a, "y1", "gg");
    tw(&mut a, "t1", "gg");
    for (p, k, id) in [(Platform::Youtube, "@kripparrian", "y1"), (Platform::Twitch, "nl_kripp", "t1")] {
      a.on_net(NetEvent::HsOrigin { platform: p, key: k.into(), ids: vec![(id.into(), "S1".into(), 0, 0)] });
    }
    later(&mut a, 5000);
    assert_eq!(rows(&a), [(Platform::Twitch, "gg".to_owned())]);
  }
}

// the whole way in: twitch's irc line (from the parser, as the socket reads it) for your own login, nothing sent from here
mod raw_irc {
  use super::*;
  use crate::net::irc;

  fn line(id: &str, body: &str) -> String {
    format!(
      "@badge-info=;badges=moderator/1;client-nonce=abc;color=#FF0000;display-name=Me_Dev;emotes=;first-msg=0;flags=;id={id};mod=1;returning-chatter=0;room-id=9;subscriber=0;tmi-sent-ts={};turbo=0;user-id=1;user-type=mod :me_dev!me_dev@me_dev.tmi.twitch.tv PRIVMSG #fo_one :{body}",
      now_ms()
    )
  }

  fn feed(a: &mut App, id: &str, body: &str) {
    let (ch, ev) = irc::to_chat(&irc::parse(&line(id, body)).unwrap()).unwrap();
    a.on_net(NetEvent::Chat(ch, ev));
  }

  #[test]
  fn your_own_irc_line_from_your_phone_is_drawn() {
    for tabs in [&["fo_one"][..], &["fo_one kick:x_q"], &["fo_one yt:@abc"], &["fo_one", "kick:x_q"]] {
      let mut a = app(tabs);
      feed(&mut a, "t1", "from my phone");
      a.own_wait_over();
      assert_eq!(drawn(&a, "fo_one"), ["from my phone"], "{tabs:?}");
    }
  }

  // sent from the terminal app: twitch's line, heatsync's word on its text, and heatsync naming its id, in any order
  #[test]
  fn your_line_from_the_terminal_app_is_drawn_in_every_order() {
    #[derive(Clone, Copy, Debug)]
    enum Ev {
      Line,
      Word,
      Id,
    }
    use Ev::*;
    let orders =
      [[Line, Word, Id], [Line, Id, Word], [Word, Line, Id], [Word, Id, Line], [Id, Line, Word], [Id, Word, Line]];
    for tabs in [&["fo_one"][..], &["fo_one kick:x_q"], &["fo_one yt:@abc"], &["fo_one", "kick:x_q"]] {
      for order in orders {
        for ids in [false, true] {
          let mut a = app(tabs);
          for ev in order {
            match ev {
              Line => feed(&mut a, "t1", "ennortix test"),
              Word => a.on_net(NetEvent::Origin("ennortix test".into())),
              Id if ids => a.on_net(NetEvent::HsOrigin {
                platform: Platform::Twitch,
                key: "fo_one".into(),
                ids: vec![("t1".into(), "S1".into(), 0, 0)],
              }),
              Id => {}
            }
          }
          a.own_wait_over();
          assert_eq!(drawn(&a, "fo_one"), ["ennortix test"], "{tabs:?} {order:?} ids {ids}");
        }
      }
    }
  }
}

// the room's copy from heatsync: the way a line of yours still shows live when twitch's irc socket never hands it over
mod room_copy {
  use super::*;
  use crate::net::hs_ws;
  use serde_json::json;

  // heatsync's frame for a line of yours, through the real frame reader, then into the app
  fn frame(id: &str, body: &str) -> serde_json::Value {
    json!({"type": "irc:message", "channel": "fo_one", "message": {"type": "privmsg", "id": id, "username": "me_dev",
      "displayName": "Me_Dev", "userId": "1", "content": body, "color": "#FF0000", "badges": "moderator/1",
      "emotes": "", "timestamp": now_ms()}})
  }

  fn heard(a: &mut App, v: &serde_json::Value) {
    for ev in hs_ws::heard_by(v, &["me_dev", "@me_dev_yt"]) {
      a.on_net(ev);
    }
  }

  fn irc_line(a: &mut App, id: &str, body: &str) {
    a.on_chat("fo_one", Chat::Msg(said(Platform::Twitch, id, "me_dev", body)));
  }

  #[test]
  fn a_line_the_socket_never_handed_over_is_drawn_from_heatsyncs_copy() {
    for tabs in [&["fo_one"][..], &["fo_one kick:x_q"]] {
      let mut a = app(tabs);
      heard(&mut a, &frame("t1", "ennortix test"));
      assert!(drawn(&a, "fo_one").is_empty(), "held a moment: the socket may still bring it");
      a.own_copy_over();
      a.own_wait_over();
      assert_eq!(drawn(&a, "fo_one"), ["ennortix test"], "{tabs:?}");
    }
  }

  #[test]
  fn the_socket_first_then_the_copy_is_one_row() {
    let mut a = app(&["fo_one"]);
    irc_line(&mut a, "t1", "ennortix test");
    heard(&mut a, &frame("t1", "ennortix test"));
    a.own_copy_over();
    assert_eq!(drawn(&a, "fo_one"), ["ennortix test"]);
  }

  #[test]
  fn the_copy_first_then_the_socket_is_one_row() {
    let mut a = app(&["fo_one"]);
    heard(&mut a, &frame("t1", "ennortix test"));
    irc_line(&mut a, "t1", "ennortix test");
    a.own_copy_over();
    assert_eq!(drawn(&a, "fo_one"), ["ennortix test"]);
  }

  // a line this app sent is on screen from twitch's USERSTATE, with its real id: the copy of it is that line
  #[test]
  fn a_line_this_app_sent_is_never_drawn_twice() {
    let mut a = app(&["fo_one"]);
    let mut own = said(Platform::Twitch, "t1", "me_dev", "sent from here");
    own.flags |= crate::model::message::flag::OWN;
    a.on_chat("fo_one", Chat::Msg(own));
    heard(&mut a, &frame("t1", "sent from here"));
    a.own_copy_over();
    assert_eq!(drawn(&a, "fo_one"), ["sent from here"]);
  }

  #[test]
  fn two_copies_and_other_peoples_lines_draw_nothing_extra() {
    let mut a = app(&["fo_one"]);
    heard(&mut a, &frame("t1", "once"));
    heard(&mut a, &frame("t1", "once"));
    let mut other = frame("t2", "not mine");
    other["message"]["username"] = json!("bob");
    heard(&mut a, &other);
    a.own_copy_over();
    assert_eq!(drawn(&a, "fo_one"), ["once"]);
  }

  #[test]
  fn a_copy_dressed_as_a_reply_or_an_action_keeps_its_kind() {
    let mut a = app(&["fo_one"]);
    let mut act = frame("t1", "waves");
    act["message"]["isAction"] = json!(true);
    let mut rep = frame("t2", "yes");
    rep["message"]["replyTo"] = json!({"username": "Bob", "content": "is it on", "messageId": "p1", "threadId": "p1"});
    heard(&mut a, &act);
    heard(&mut a, &rep);
    a.own_copy_over();
    let i = a.tabs_with(Platform::Twitch, "fo_one")[0];
    let rows: Vec<_> = a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(|m| (m.kind, m.reply_to.clone())).collect();
    assert_eq!(rows, [(MsgKind::Action, None), (MsgKind::Chat, Some("Bob".into()))]);
  }
}

// the real desktop setup: no heatsync account, a twitch sign-in made only to send as mellen, one tab that is
// twitch + youtube. the lines are the ones heatsync's recent-messages handed back for mellen's phone sends (12-28)
mod twitch_only {
  use super::*;
  use crate::net::irc;

  const PHONE: [&str; 5] = [
    r#"@flags;id=896c9fa4-6097-4ffa-8127-69dc6ca9ffa1;subscriber=1;room-id=29795919;client-nonce=171c22b041604c1aa85062054b5a5886;emotes;historical=1;tmi-sent-ts=1798481640262;turbo=0;rm-received-ts=1798481642573;first-msg=0;color=#FF8700;user-id=73266147;returning-chatter=0;badge-info=subscriber/111;badges=moderator/1,subscriber/108;mod=1;user-type=mod;display-name=mellen :mellen!mellen@mellen.tmi.twitch.tv PRIVMSG #nl_kripp test"#,
    r#"@room-id=29795919;subscriber=1;user-id=73266147;badge-info=subscriber/111;returning-chatter=0;display-name=mellen;flags;emotes;user-type=mod;first-msg=0;tmi-sent-ts=1798481684934;id=4e5ee706-a4e5-4238-b1b0-26b3848607b5;badges=moderator/1,subscriber/108;color=#FF8700;turbo=0;mod=1;historical=1;rm-received-ts=1798481685092;client-nonce=934daee2f90142e4b4962de207e96370 :mellen!mellen@mellen.tmi.twitch.tv PRIVMSG #nl_kripp abc"#,
    r#"@emotes;tmi-sent-ts=1798481687887;color=#FF8700;client-nonce=52217205810947fa9e3809ca0e8220f1;turbo=0;historical=1;room-id=29795919;subscriber=1;flags;first-msg=0;mod=1;user-id=73266147;rm-received-ts=1798481688057;id=5bb41bd0-30d7-4dc4-8b9d-04086a16a146;badges=moderator/1,subscriber/108;badge-info=subscriber/111;user-type=mod;display-name=mellen;returning-chatter=0 :mellen!mellen@mellen.tmi.twitch.tv PRIVMSG #nl_kripp 123"#,
    r#"@room-id=29795919;color=#FF8700;user-id=73266147;id=618011bb-dae4-4d22-83e8-3c3f2fac5687;subscriber=1;rm-received-ts=1798481757189;emote-only=1;badges=moderator/1,subscriber/108;emotes=92:0-6;mod=1;flags;badge-info=subscriber/111;user-type=mod;historical=1;client-nonce=6e4f6e2aab15461195c52447453a417a;tmi-sent-ts=1798481757037;display-name=mellen;first-msg=0;returning-chatter=0;turbo=0 :mellen!mellen@mellen.tmi.twitch.tv PRIVMSG #nl_kripp PMSTwin"#,
    r#"@emotes;user-id=73266147;turbo=0;user-type=mod;tmi-sent-ts=1798481759796;subscriber=1;display-name=mellen;mod=1;badge-info=subscriber/111;id=96199ab6-5502-4211-9aea-8d832ad34313;badges=moderator/1,subscriber/108;client-nonce=10c04452839f4e2e99301b3a422c5a9e;room-id=29795919;flags;historical=1;rm-received-ts=1798481759948;color=#FF8700;returning-chatter=0;first-msg=0 :mellen!mellen@mellen.tmi.twitch.tv PRIVMSG #nl_kripp 123"#,
  ];

  pub(super) fn only() -> App {
    let (net, _rx) = Net::tap();
    let mut a = App::new(net, vec!["nl_kripp yt:@kripparrian".into()], false);
    a.dpi = 1.0;
    a.res.set_scale(a.scale());
    a.resized(720, 400);
    a.on_grant(Platform::Twitch, Some("mellen".into()));
    a
  }

  pub(super) fn parsed(live: bool) -> Vec<Chat> {
    PHONE
      .iter()
      .map(|raw| {
        // live, twitch writes the words after a colon and none of the history tags
        let raw = if live { raw.replace("PRIVMSG #nl_kripp ", "PRIVMSG #nl_kripp :") } else { (*raw).to_owned() };
        irc::to_chat(&irc::parse(&raw).unwrap()).unwrap().1
      })
      .collect()
  }

  pub(super) fn drawn_here(a: &App) -> Vec<String> {
    let i = a.tabs_with(Platform::Twitch, "nl_kripp")[0];
    a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(|m| m.body.to_string()).collect()
  }

  #[test]
  fn phone_lines_on_the_socket_are_drawn() {
    let mut a = only();
    for ev in parsed(true) {
      a.on_net(NetEvent::Chat("nl_kripp".into(), ev));
    }
    a.own_wait_over();
    assert_eq!(drawn_here(&a), ["test", "abc", "123", "PMSTwin", "123"]);
  }

  #[test]
  fn phone_lines_in_the_restart_history_are_drawn() {
    let mut a = only();
    a.on_net(NetEvent::Backfill("nl_kripp".into(), parsed(false)));
    assert_eq!(drawn_here(&a), ["test", "abc", "123", "PMSTwin", "123"]);
  }
}

// the same through the loop's own turn: heatsync's copy of a line of yours, held for the socket, is let go when its
// time is up, on a desktop that hears nothing else from heatsync
#[test]
fn twitch_only_phone_line_is_drawn_by_the_loop_turn() {
  use crate::util::time::set_now;
  let t0 = 1_800_000_000_000;
  set_now(t0);
  let mut a = twitch_only::only();
  for ev in twitch_only::parsed(true) {
    a.on_net(NetEvent::Chat("nl_kripp".into(), ev));
  }
  assert!(twitch_only::drawn_here(&a).is_empty(), "held a moment for heatsync's word");
  set_now(t0 + super::own_wait::WAIT_MS + 10);
  a.waits_tick(std::time::Instant::now());
  assert_eq!(twitch_only::drawn_here(&a), ["test", "abc", "123", "PMSTwin", "123"]);
}

// a restart's history goes straight to the tab (no wait), and a line of yours the socket holds meanwhile is not a
// second row when its wait ends
#[test]
fn history_and_a_held_live_copy_are_one_row_each() {
  use crate::util::time::set_now;
  let t0 = 1_800_000_000_000;
  set_now(t0);
  let mut a = twitch_only::only();
  for ev in twitch_only::parsed(true) {
    a.on_net(NetEvent::Chat("nl_kripp".into(), ev));
  }
  a.on_net(NetEvent::Backfill("nl_kripp".into(), twitch_only::parsed(false)));
  assert_eq!(twitch_only::drawn_here(&a), ["test", "abc", "123", "PMSTwin", "123"], "history draws at once");
  set_now(t0 + super::own_wait::WAIT_MS + 10);
  a.waits_tick(std::time::Instant::now());
  assert_eq!(twitch_only::drawn_here(&a).len(), 5, "the held copies add no second row");
}

// a tab of two twitch channels: the second has no tab named after it, and its history is still drawn
#[test]
fn a_tab_with_two_twitch_channels_draws_the_history_of_both() {
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one +x_q".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  let hist = |id: &str, who: &str, body: &str| Chat::Msg(said(Platform::Twitch, id, who, body));
  a.on_net(NetEvent::Backfill("fo_one".into(), vec![hist("a1", "amy", "first room")]));
  a.on_net(NetEvent::Backfill("x_q".into(), vec![hist("b1", "bob", "second room")]));
  let i = a.tabs_with(Platform::Twitch, "x_q")[0];
  assert_eq!(a.tabs_with(Platform::Twitch, "fo_one"), [i], "one tab carries both");
  let rows: Vec<String> = a.tabs[i].view.msgs().filter(|m| m.kind.said()).map(|m| m.body.to_string()).collect();
  assert_eq!(rows.len(), 2, "{rows:?}");
}
