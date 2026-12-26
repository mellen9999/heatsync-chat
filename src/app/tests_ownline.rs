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
      ids: vec![("t1".into(), "S1".into(), 0)],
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
        a.on_net(NetEvent::HsOrigin { platform: p, key: k.into(), ids: vec![(id.into(), "S1".into(), 0)] });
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
      ids: vec![("y1".into(), "S1".into(), 0)],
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
      a.on_net(NetEvent::HsOrigin { platform: p, key: k.into(), ids: vec![(id.into(), "S1".into(), 0)] });
    }
    later(&mut a, 5000);
    assert_eq!(rows(&a), [(Platform::Twitch, "gg".to_owned())]);
  }
}
