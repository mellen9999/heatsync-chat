// the account's privacy switches on the account screen: account-only, shown only once read, written one at a time,
// put back when the account refuses. these watch what goes out and what the screen shows of the answers
use super::account::Step;
use super::screen::Target;
use super::*;
use crate::model::privacy::{Pref, Prefs};
use crate::net::privacy::{Fail, Got, Op};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use tokio::sync::mpsc::UnboundedReceiver;
use winit::keyboard::{Key, NamedKey};

fn boot() -> (App, UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  (app, rx)
}

fn me() -> crate::net::auth::Me {
  crate::net::auth::Me {
    username: "mellen".into(),
    platform: "twitch".into(),
    twitch: Some("mellen".into()),
    twitch_id: Some(1),
    names: vec!["mellen".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

fn ops(rx: &mut UnboundedReceiver<Cmd>) -> Vec<Op> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(social::Cmd::Privacy(op)) => Some(op),
      _ => None,
    })
    .collect()
}

// what the account says: the two switches that differ from the defaults
fn account_says(on: bool) -> Prefs {
  Prefs([Some(false), Some(false), Some(on), Some(false), Some(true)])
}

fn open(app: &mut App) {
  app.account_open();
  app.account_refresh();
}

// the privacy row for this switch: its label, its drawn state ("[x]", "[ ]", or none) and the words beside it
fn row(app: &App, p: Pref) -> (String, Option<bool>, String) {
  let s = app.screen.as_ref().unwrap();
  let (lines, targets) = s.lines(&app.set);
  let at = targets.iter().position(|t| matches!(t, Target::Account(Step::Privacy(q)) if *q == p)).expect("its row");
  match &lines[at] {
    L::Row { a, b, pill } => (a.clone(), *pill, b.clone()),
    _ => panic!("a row"),
  }
}

fn pick(app: &mut App, p: Pref) {
  let s = app.screen.as_mut().unwrap();
  let (lines, targets) = s.lines(&app.set);
  s.st.at = targets.iter().position(|t| matches!(t, Target::Account(Step::Privacy(q)) if *q == p)).unwrap();
  s.st.settle(&lines);
  app.on_key(Key::Named(NamedKey::Enter), None);
  app.account_refresh();
}

fn answer(app: &mut App, res: Result<Got, Fail>) {
  app.on_net(NetEvent::Privacy(res));
  app.account_refresh();
}

#[test]
fn signed_out_the_account_screen_says_privacy_needs_an_account_and_sends_nothing() {
  let (mut app, mut rx) = boot();
  while rx.try_recv().is_ok() {}
  open(&mut app);
  let s = app.screen.as_ref().unwrap();
  let (lines, targets) = s.lines(&app.set);
  assert!(!targets.iter().any(|t| matches!(t, Target::Account(Step::Privacy(_)))), "no switch to pick");
  assert!(lines.iter().any(|l| matches!(l, L::Tint { a, .. } if a == crate::i18n::t("app.privacy.out"))));
  assert!(ops(&mut rx).is_empty(), "nothing is asked of the account");
  // a stray answer with no login changes nothing
  answer(&mut app, Ok(Got::Loaded(account_says(true))));
  assert!(ops(&mut rx).is_empty());
}

#[test]
fn signed_in_the_screen_asks_the_account_and_draws_no_state_until_it_answers() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  while rx.try_recv().is_ok() {}
  open(&mut app);
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Load]), "one read when the screen opens");
  for p in crate::model::privacy::ALL {
    let (_, pill, b) = row(&app, p);
    assert_eq!((pill, b.as_str()), (None, "…"), "{p:?} is not drawn as on or off before it is read");
  }
  // a flip with nothing to flip from sends no write
  pick(&mut app, Pref::HideChatLogs);
  assert!(ops(&mut rx).iter().all(|o| !matches!(o, Op::Set(..))), "an unread switch is not written");
  assert_eq!(row(&app, Pref::HideChatLogs).1, None);
}

#[test]
fn a_read_shows_the_accounts_values_and_a_failed_read_says_it_could_not() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  while rx.try_recv().is_ok() {}
  answer(&mut app, Ok(Got::Loaded(account_says(true))));
  assert_eq!(row(&app, Pref::HideChatLogs).1, Some(true));
  assert_eq!(row(&app, Pref::HideChatterStats).1, Some(false));
  // the note-taking switch defaults on and the account says so
  assert_eq!(row(&app, Pref::OwnNameAlerts).1, Some(true));
  // a second look at another account that cannot be read draws "?" and says why, no value
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  answer(&mut app, Err(Fail::Other));
  let (_, pill, b) = row(&app, Pref::HideChatLogs);
  assert_eq!((pill, b.as_str()), (None, "?"));
  assert_eq!(app.privacy.msg, crate::i18n::t("app.privacy.unread"));
  // enter on it asks again, and the rows wait for the answer
  while rx.try_recv().is_ok() {}
  pick(&mut app, Pref::HideChatLogs);
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Load]));
  assert_eq!(row(&app, Pref::HideChatLogs).2, "…");
}

#[test]
fn a_flip_shows_at_once_writes_one_switch_and_the_answer_settles_it() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  answer(&mut app, Ok(Got::Loaded(account_says(false))));
  while rx.try_recv().is_ok() {}
  pick(&mut app, Pref::HideChatLogs);
  assert_eq!(row(&app, Pref::HideChatLogs).1, Some(true), "the switch shows the flip while the write is out");
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Set(Pref::HideChatLogs, true)]));
  assert!(app.screen.is_some(), "the screen stays");
  answer(&mut app, Ok(Got::Saved(Pref::HideChatLogs, account_says(true))));
  assert_eq!(row(&app, Pref::HideChatLogs).1, Some(true));
  assert!(ops(&mut rx).is_empty(), "nothing more to send");
}

#[test]
fn a_refused_write_puts_the_switch_back_and_says_so() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  answer(&mut app, Ok(Got::Loaded(account_says(false))));
  while rx.try_recv().is_ok() {}
  pick(&mut app, Pref::DelistChannelLogs);
  assert_eq!(row(&app, Pref::DelistChannelLogs).1, Some(true));
  answer(&mut app, Err(Fail::Other));
  assert_eq!(row(&app, Pref::DelistChannelLogs).1, Some(false), "back as the account holds it");
  assert_eq!(app.privacy.msg, crate::i18n::t("settings.fe.failed_save"));
}

#[test]
fn quick_flips_of_two_switches_go_out_one_at_a_time_in_order() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  answer(&mut app, Ok(Got::Loaded(account_says(false))));
  while rx.try_recv().is_ok() {}
  pick(&mut app, Pref::HideChatLogs);
  pick(&mut app, Pref::HideChatterStats);
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Set(Pref::HideChatLogs, true)]), "the second waits for the first");
  assert_eq!(row(&app, Pref::HideChatterStats).1, Some(true), "but it shows");
  answer(&mut app, Ok(Got::Saved(Pref::HideChatLogs, account_says(true))));
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Set(Pref::HideChatterStats, true)]));
}

#[test]
fn a_flip_back_while_the_write_is_out_is_sent_after_it() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  answer(&mut app, Ok(Got::Loaded(account_says(false))));
  while rx.try_recv().is_ok() {}
  pick(&mut app, Pref::HideChatLogs);
  pick(&mut app, Pref::HideChatLogs);
  assert_eq!(row(&app, Pref::HideChatLogs).1, Some(false));
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Set(Pref::HideChatLogs, true)]));
  answer(&mut app, Ok(Got::Saved(Pref::HideChatLogs, account_says(true))));
  // the account took the first; the person's last word was off, so it goes now
  assert!(matches!(ops(&mut rx).as_slice(), [Op::Set(Pref::HideChatLogs, false)]));
  assert_eq!(row(&app, Pref::HideChatLogs).1, Some(false));
}

#[test]
fn another_account_starts_unread() {
  let (mut app, mut rx) = boot();
  app.me = Some(me());
  open(&mut app);
  answer(&mut app, Ok(Got::Loaded(account_says(true))));
  while rx.try_recv().is_ok() {}
  app.privacy_forget();
  assert!(app.privacy.shown(Pref::HideChatLogs).is_none());
}
