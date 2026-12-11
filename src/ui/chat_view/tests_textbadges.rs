//! twitch badges as words (ext textBadges): a role with a word draws it, a role with none draws nothing, and the
//! pictures are not asked for; with the switch off the line is as it was
use super::layout::layout_row;
use super::*;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None };

fn line(platform: Platform, roles: &[&str]) -> Message {
  let mut m = Message::system(1, platform, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = "hi".into();
  m.badges = roles.iter().map(|r| ((*r).into(), "1".into())).collect();
  m
}

fn text(res: &mut Res, m: &Message) -> String {
  layout_row(res, "room", m, 0, 600, NO_OPTS).text.to_string()
}

#[test]
fn a_twitch_role_is_its_word_and_an_unknown_one_is_nothing() {
  let mut res = Res::new(1.0);
  res.look.text_badges = true;
  let t = text(&mut res, &line(Platform::Twitch, &["moderator", "vip", "some-channel-badge", "subscriber"]));
  assert!(t.contains(" mod ") && t.contains(" vip ") && t.contains(" sub "), "{t}");
  assert!(!t.contains("some-channel-badge"), "{t}");
}

#[test]
fn off_there_are_no_words_and_kick_keeps_its_own() {
  let mut res = Res::new(1.0);
  let t = text(&mut res, &line(Platform::Twitch, &["moderator"]));
  assert!(!t.contains(" mod "), "{t}");
  // kick draws its roles as words whatever the switch says
  assert!(text(&mut res, &line(Platform::Kick, &["moderator"])).contains(" mod "));
}
