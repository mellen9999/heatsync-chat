// /tag, /untag and /tags, headless: one command asks the account once, a bad word or no login asks nothing, and each
// answer is one plain line
use super::*;
use crate::i18n::t;
use crate::net::tags::{Fail, Op};
use crate::net::{Cmd, social};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn boot() -> (App, Asked) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.focused = true;
  (app, asked)
}

fn login(app: &mut App) {
  app.on_net(NetEvent::Me(Some(crate::net::auth::Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: None,
    twitch_id: Some(77),
    names: vec!["mellen".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  })));
}

fn run(app: &mut App, text: &str) {
  app.line.set_text(text.into());
  app.send();
}

fn asks(asked: &mut Asked) -> Vec<Op> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(social::Cmd::Tags(op)) => Some(op),
      _ => None,
    })
    .collect()
}

fn said(app: &App) -> Vec<String> {
  app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect()
}

#[test]
fn a_follow_asks_once_with_the_name_as_the_site_takes_it() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  asks(&mut asked);
  run(&mut app, "/tag #Gaming");
  assert_eq!(asks(&mut asked), [Op::Follow("gaming".into())]);
  assert!(app.line.text.is_empty(), "the line is taken, not sent to a room");
  run(&mut app, "/untag Gaming");
  assert_eq!(asks(&mut asked), [Op::Unfollow("gaming".into())]);
  run(&mut app, "/tags");
  assert_eq!(asks(&mut asked), [Op::List]);
}

#[test]
fn a_bad_word_or_no_word_asks_nothing_and_says_why() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  asks(&mut asked);
  for line in ["/tag", "/untag  ", "/tag 2fast", "/tag a b", "/untag ../x"] {
    run(&mut app, line);
  }
  assert!(asks(&mut asked).is_empty());
  let s = said(&app);
  assert!(s.iter().any(|s| s.contains("/tag ")) && s.iter().any(|s| s.contains("/untag ")), "{s:?}");
  assert_eq!(s.iter().filter(|s| s.contains("letters")).count(), 3, "{s:?}");
}

fn signed_out() -> (App, Asked) {
  let (mut app, asked) = boot();
  app.me = None;
  (app, asked)
}

#[test]
fn signed_out_a_follow_is_kept_on_the_device_sends_nothing_and_survives_a_restart() {
  let (mut app, mut asked) = signed_out();
  run(&mut app, "/tag #Gaming");
  run(&mut app, "/tag irl");
  run(&mut app, "/tag irl");
  run(&mut app, "/tags");
  assert!(asks(&mut asked).is_empty(), "signed out: nothing is sent");
  let s = said(&app);
  assert!(s.iter().all(|l| !l.contains("log in")), "no login wall: {s:?}");
  assert!(s.iter().any(|l| l.contains("following #gaming")), "{s:?}");
  assert!(s.iter().any(|l| l.contains("#irl #gaming")), "newest first, once each: {s:?}");
  // restart: a new app on the same config folder
  let (net, _rx) = crate::net::Net::tap();
  let again = App::new(net, vec!["forsen".into()], false);
  assert_eq!(again.local_tags.newest(), ["irl", "gaming"]);
  run(&mut app, "/untag gaming");
  run(&mut app, "/tags");
  assert!(said(&app).last().unwrap().contains("#irl") && !said(&app).last().unwrap().contains("#gaming"));
  run(&mut app, "/untag irl");
  run(&mut app, "/tags");
  assert!(said(&app).last().unwrap().contains("no tags"), "{:?}", said(&app));
}

#[test]
fn signed_out_a_full_device_says_so_and_keeps_what_it_has() {
  let (mut app, mut asked) = signed_out();
  for i in 0..crate::model::localtags::CAP {
    run(&mut app, &format!("/tag tag{i}"));
  }
  run(&mut app, "/tag extra");
  assert_eq!(app.local_tags.newest().len(), crate::model::localtags::CAP);
  assert!(!app.local_tags.has("extra"));
  assert_eq!(said(&app).last().unwrap(), t("app.tags.local_full"));
  assert!(asks(&mut asked).is_empty());
}

#[test]
fn a_login_moves_the_device_tags_oldest_first_and_only_what_the_account_took_leaves() {
  let (mut app, mut asked) = signed_out();
  for tag in ["gaming", "irl", "speedrun"] {
    run(&mut app, &format!("/tag {tag}"));
  }
  login(&mut app);
  let merge = std::iter::from_fn(|| asked.try_recv().ok())
    .find_map(|c| match c {
      Cmd::Social(social::Cmd::MergeTags(v)) => Some(v),
      _ => None,
    })
    .expect("a login sends the device's tags");
  assert!(merge.iter().map(|t| &**t).eq(["gaming", "irl", "speedrun"]));
  // the run stopped after two (a rate limit): the third waits for the next login
  app.on_tags_merged(&["gaming".into(), "irl".into()]);
  assert_eq!(app.local_tags.oldest(), [Box::<str>::from("speedrun")]);
  let (net, _rx) = crate::net::Net::tap();
  assert_eq!(App::new(net, vec!["forsen".into()], false).local_tags.oldest(), [Box::<str>::from("speedrun")]);
  // signed in, a press goes to the account again
  run(&mut app, "/tag music");
  assert_eq!(asks(&mut asked), [Op::Follow("music".into())]);
}

#[test]
fn each_answer_is_one_plain_line() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  asks(&mut asked);
  app.on_net(NetEvent::Tags { op: Op::Follow("irl".into()), res: Ok(vec![]) });
  app.on_net(NetEvent::Tags { op: Op::Unfollow("irl".into()), res: Ok(vec![]) });
  app.on_net(NetEvent::Tags { op: Op::List, res: Ok(vec!["gaming".into(), "irl".into()]) });
  app.on_net(NetEvent::Tags { op: Op::List, res: Ok(vec![]) });
  app.on_net(NetEvent::Tags { op: Op::Follow("nope".into()), res: Err(Fail::Missing) });
  app.on_net(NetEvent::Tags { op: Op::List, res: Err(Fail::Other) });
  let s = said(&app);
  for want in ["following #irl", "stopped following #irl", "#gaming #irl", "no tags", "no tag called #nope", "couldn't"]
  {
    assert!(s.iter().any(|l| l.contains(want)), "{want}: {s:?}");
  }
}

#[test]
fn a_lapsed_session_is_a_sign_in_again() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  asks(&mut asked);
  app.on_net(NetEvent::Tags { op: Op::List, res: Err(Fail::Auth) });
  assert!(std::iter::from_fn(|| asked.try_recv().ok()).any(|c| matches!(c, Cmd::Unauthorized)));
}
