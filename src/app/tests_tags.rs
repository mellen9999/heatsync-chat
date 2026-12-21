// /tag, /untag and /tags, headless: one command asks the account once, a bad word or no login asks nothing, and each
// answer is one plain line
use super::*;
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
fn signed_out_a_bad_word_or_no_word_asks_nothing_and_says_why() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/tag gaming");
  run(&mut app, "/tags");
  assert!(asks(&mut asked).is_empty(), "signed out: nothing is sent");
  assert!(said(&app).iter().filter(|s| s.contains("log in")).count() == 2, "{:?}", said(&app));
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
