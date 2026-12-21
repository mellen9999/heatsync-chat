// /readall, headless: one command marks every dm and whisper read on the account. signed out it says to log in and
// asks nothing; the answer says what happened and the whispers dot goes
use super::*;
use crate::model::unseen::Surface;
use crate::net::readall::Fail;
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

fn asks(asked: &mut Asked) -> usize {
  std::iter::from_fn(|| asked.try_recv().ok()).filter(|c| matches!(c, Cmd::Social(social::Cmd::ReadAll))).count()
}

fn said(app: &App) -> Vec<String> {
  app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect()
}

#[test]
fn the_command_asks_once_and_signed_out_asks_nothing() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/readall");
  assert_eq!(asks(&mut asked), 0, "signed out: nothing is sent");
  assert!(said(&app).iter().any(|s| s.contains("log in")), "{:?}", said(&app));
  login(&mut app);
  asks(&mut asked);
  run(&mut app, "/readall");
  assert_eq!(asks(&mut asked), 1);
  assert!(app.line.text.is_empty(), "the line is taken, not sent to a room");
}

#[test]
fn an_answer_says_what_happened_and_clears_the_whispers_dot() {
  let (mut app, _asked) = boot();
  login(&mut app);
  let w = app.tab_of(crate::model::tabs::Kind::Whispers).expect("a whispers tab");
  app.unseen.note(Surface::Whispers, now_ms() - 10);
  app.tabs[w].unread = true;
  app.on_net(NetEvent::ReadAll(Ok(())));
  assert!(said(&app).iter().any(|s| s.contains("read")), "{:?}", said(&app));
  assert!(!app.unseen.lit(Surface::Whispers) && !app.tabs[w].unread);
}

#[test]
fn a_refusal_is_one_plain_line_and_a_lapsed_session_a_sign_in_again() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  asks(&mut asked);
  app.on_net(NetEvent::ReadAll(Err(Fail::Other)));
  assert!(said(&app).iter().any(|s| s.contains("couldn't")), "{:?}", said(&app));
  app.on_net(NetEvent::ReadAll(Err(Fail::Auth)));
  assert!(std::iter::from_fn(|| asked.try_recv().ok()).any(|c| matches!(c, Cmd::Unauthorized)));
}
