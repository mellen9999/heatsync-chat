// the signed-out feed's empty following list offers one thing: bring the twitch follows onto this device's follow
// list (model/feedimport.rs says where it stands). enter or a click on the line starts it. the follows are read with
// this device's own twitch sign-in through the code /import uses (net/import.rs): no sign-in is asked for first, a
// sign-in that cannot read follows makes twitch ask for that one permission, and twitch asks the person before
// anything is read. heatsync is then asked, with no login, which of them have an account (net/hsids.rs); those go on
// the list, it is kept on disk, and the feed is read again
use super::App;
use crate::i18n::{f, t};
use crate::model::feedimport::Phase;
use crate::model::localfollow::Add;
use crate::model::message::Platform;
use crate::net::Cmd;
use crate::net::auth::Provider;
use crate::net::import::{Fail, Got};
use crate::store;

impl App {
  // enter or a click on the import line
  pub(super) fn feed_import_press(&mut self) {
    // only while signed out with nobody on the list: the line is not there otherwise
    if self.me.is_some() || !self.local_follows.is_empty() {
      return;
    }
    match self.feed.import.phase {
      Phase::Idle | Phase::Down | Phase::Heatsync => {
        // a sign-in on this device reads them; with none the person is asked to sign in first
        if self.sendas.on(Platform::Twitch).is_some() {
          self.feed.import.phase = Phase::Reading;
          self.net.send(Cmd::Import);
        } else {
          self.feed.import.phase = Phase::Login;
        }
      }
      // the sign-in (made once more when it cannot read follows yet) is twitch's own screen, which asks the person
      Phase::Login | Phase::Scope | Phase::Refused => {
        self.feed.import.phase = Phase::Reading;
        self.feed.import.asked_perm = true;
        self.net.send(Cmd::DeviceLogin(Provider::Twitch, true));
      }
      Phase::Reading | Phase::Looking | Phase::Done => return,
    }
    self.feed_show();
  }

  // twitch's answer (or why there is none)
  pub(super) fn on_feed_import(&mut self, res: Result<Got, Fail>) {
    let asked_perm = std::mem::take(&mut self.feed.import.asked_perm);
    match res {
      Ok(got) => {
        self.feed.import.read = got.rows.len();
        // the ones twitch gave a number for: the number is how a heatsync account is told from a namesake
        let people: Vec<_> = got.rows.into_iter().filter(|r| !r.id.is_empty()).map(|r| (r.id, r.login)).collect();
        self.feed.import.phase = Phase::Looking;
        if people.is_empty() {
          return self.on_hs_people(Vec::new(), true);
        }
        self.net.send(Cmd::HsPeople(people));
      }
      Err(Fail::Login) => self.feed.import.phase = Phase::Login,
      // the sign-in cannot read follows (or twitch turned it down): asked again; a "no" there is a refusal
      Err(Fail::Scope | Fail::Expired) => {
        self.feed.import.phase = if asked_perm { Phase::Refused } else { Phase::Scope };
      }
      Err(Fail::Down) => self.feed.import.phase = Phase::Down,
    }
    self.feed_show();
  }

  // heatsync's answer: who of them has an account. they go on this device's list
  pub(super) fn on_hs_people(&mut self, found: Vec<(Box<str>, Box<str>)>, whole: bool) {
    if self.feed.import.phase != Phase::Looking {
      return;
    }
    if !whole && found.is_empty() {
      self.feed.import.phase = Phase::Heatsync;
      self.feed_show();
      return self.say(t("chat1.feed.import_hs_down"));
    }
    let (mut added, mut full) = (0, false);
    for (id, login) in &found {
      match self.local_follows.add(id, login) {
        Add::Added => added += 1,
        Add::Full => full = true,
        Add::Have | Add::Bad => {}
      }
    }
    self.feed.import.phase = Phase::Done;
    let n = self.feed.import.read.to_string();
    let key = if full { "chat1.feed.import_full" } else { "chat1.feed.import_done" };
    // the list is drawn first: the line under it is said after, so the redraw does not take it
    self.feed_show();
    self.say(f(key, &[("n", &n), ("m", &added.to_string())]));
    if added > 0 {
      let _ = store::write(super::follow::LOCAL, &self.local_follows.text());
      self.following_kept_changed();
      self.feed_refollowed();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::feed::{HOT_ID, View};
  use crate::model::feedimport::IMPORT_ID;
  use crate::model::import::Follow;
  use crate::model::tabs::Kind;
  use crate::net::Net;
  use crate::net::NetEvent;
  use crate::net::social::{self, Page};
  use winit::keyboard::{Key, NamedKey};

  type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

  fn boot() -> (App, Asked) {
    let (net, mut asked) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.canvas.resize(720, 360);
    for t in &mut app.tabs {
      t.view.resize(720);
    }
    let feed = app.tabs.iter().position(|t| t.kind == Kind::Feed).expect("a feed tab");
    app.select(feed);
    // signed out, nobody followed: the read comes back empty
    app.on_net(NetEvent::Feed(Page { view: View::Following, page: 1, posts: vec![], more: false }));
    app.redraw();
    while asked.try_recv().is_ok() {}
    (app, asked)
  }

  fn sent(asked: &mut Asked) -> Vec<Cmd> {
    std::iter::from_fn(|| asked.try_recv().ok()).collect()
  }

  fn line(app: &App) -> String {
    app.tabs[app.active].view.msgs().nth(1).map(|m| m.body.to_string()).unwrap_or_default()
  }

  // the dim line under the list says this
  fn said(app: &App, text: &str) -> bool {
    app.tabs[app.active].view.msgs().any(|m| m.body.as_ref() == text)
  }

  fn follow(id: &str, login: &str) -> Follow {
    Follow { login: login.into(), name: "".into(), live: false, id: id.into() }
  }

  fn got(rows: Vec<Follow>) -> NetEvent {
    NetEvent::Import(Ok(Got { rows, truncated: false }))
  }

  fn person(id: &str, login: &str) -> (Box<str>, Box<str>) {
    (id.into(), login.into())
  }

  // pick the line and press enter, as a person does
  fn enter(app: &mut App) {
    let (h, i) = (app.chat_area().h, app.active);
    assert!(app.tabs[i].view.select_id(IMPORT_ID, &mut app.res, h), "the import line is on screen");
    assert!(app.pick_key(Key::Named(NamedKey::Enter)));
  }

  #[test]
  fn signed_out_with_nobody_followed_the_line_offers_the_import_and_enter_starts_it() {
    let (mut app, mut asked) = boot();
    assert_eq!(line(&app), "you follow nobody here yet · add your twitch follows ›");
    // no twitch sign-in on this device: nothing is asked of twitch, the line offers the sign-in
    enter(&mut app);
    assert_eq!(line(&app), "log in with twitch to read who you follow ›");
    assert!(sent(&mut asked).is_empty(), "nothing leaves before the person says so");
    // pressed again: twitch's own screen, with the follows permission asked for, once
    enter(&mut app);
    let cmds = sent(&mut asked);
    assert_eq!(cmds.iter().filter(|c| matches!(c, Cmd::DeviceLogin(Provider::Twitch, true))).count(), 1);
    assert_eq!(cmds.len(), 1);
    assert_eq!(line(&app), "reading your twitch follows…");
    // a "no" at twitch says so and offers it again
    app.on_net(NetEvent::Import(Err(Fail::Scope)));
    assert_eq!(line(&app), "twitch didn't allow it · try again ›");
  }

  #[test]
  fn a_sign_in_that_cannot_read_follows_asks_in_plain_words_and_twitch_down_says_so() {
    let (mut app, mut asked) = boot();
    app.on_grant(Platform::Twitch, Some("mellen".into()));
    sent(&mut asked);
    enter(&mut app);
    assert_eq!(sent(&mut asked).iter().filter(|c| matches!(c, Cmd::Import)).count(), 1, "read with this sign-in");
    app.on_net(NetEvent::Import(Err(Fail::Scope)));
    assert_eq!(line(&app), "twitch will ask to let heatsync read who you follow · continue to twitch ›");
    enter(&mut app);
    assert!(sent(&mut asked).iter().any(|c| matches!(c, Cmd::DeviceLogin(Provider::Twitch, true))));
    app.on_net(NetEvent::Import(Err(Fail::Down)));
    assert_eq!(line(&app), "couldn't reach twitch · try again ›");
    enter(&mut app);
    assert_eq!(sent(&mut asked).iter().filter(|c| matches!(c, Cmd::Import)).count(), 1, "again reads again");
  }

  // the twitch list goes to heatsync by id and login; only the ones heatsync knows go on the device list, which is
  // kept and read again so the feed fills without a restart
  #[test]
  fn the_answer_adds_only_heatsync_people_keeps_the_list_and_reads_the_feed_again() {
    let (mut app, mut asked) = boot();
    app.on_grant(Platform::Twitch, Some("mellen".into()));
    enter(&mut app);
    sent(&mut asked);
    app.on_net(got(vec![follow("11", "alpha"), follow("12", "beta"), follow("", "noid"), follow("13", "gamma")]));
    assert_eq!(line(&app), "checking who posts on heatsync…");
    let asked_for: Vec<_> =
      sent(&mut asked).into_iter().filter_map(|c| if let Cmd::HsPeople(p) = c { Some(p) } else { None }).collect();
    assert_eq!(
      asked_for,
      [vec![person("11", "alpha"), person("12", "beta"), person("13", "gamma")]],
      "a follow with no twitch number can't be told from a namesake, so it is not asked about"
    );
    app.on_net(NetEvent::HsPeople { found: vec![person("11", "alpha"), person("13", "gamma")], whole: true });
    assert_eq!(app.local_follows.authors(), [Box::from("11"), Box::from("13")], "only the heatsync ones");
    let kept = crate::model::localfollow::List::parse(&store::read(super::super::follow::LOCAL).unwrap());
    assert_eq!(kept.authors().len(), 2, "kept on disk");
    assert!(said(&app, "read 4 follows · 2 added"));
    let again: Vec<_> = sent(&mut asked)
      .into_iter()
      .filter_map(|c| if let Cmd::Social(social::Cmd::Feed { authors, .. }) = c { Some(authors) } else { None })
      .collect();
    assert_eq!(again, [vec![Box::from("11"), Box::from("13")]], "the feed reads the new list at once");
    // they have posted nothing yet: the usual line, not the import
    app.on_net(NetEvent::Feed(Page { view: View::Following, page: 1, posts: vec![], more: false }));
    assert_eq!(line(&app), "nobody you follow has posted yet · see hot ›");
  }

  #[test]
  fn when_none_of_them_are_on_heatsync_it_says_so_and_never_offers_the_import_again() {
    let (mut app, mut asked) = boot();
    app.on_grant(Platform::Twitch, Some("mellen".into()));
    enter(&mut app);
    app.on_net(got(vec![follow("11", "alpha"), follow("12", "beta")]));
    sent(&mut asked);
    app.on_net(NetEvent::HsPeople { found: vec![], whole: true });
    assert!(app.local_follows.is_empty());
    assert!(said(&app, "read 2 follows · 0 added"));
    assert_eq!(line(&app), "none of your 2 twitch follows post on heatsync yet · see hot ›");
    assert!(sent(&mut asked).is_empty(), "nothing to read again");
    // the line now goes to hot, and hot is the only thing offered: no second import, no hot posts under following
    let (h, i) = (app.chat_area().h, app.active);
    assert!(!app.tabs[i].view.select_id(IMPORT_ID, &mut app.res, h));
    assert!(app.tabs[i].view.select_id(HOT_ID, &mut app.res, h));
    // they follow nobody on twitch at all: a different true sentence
    app.feed.import.phase = Phase::Reading;
    app.on_net(got(vec![]));
    assert_eq!(line(&app), "you don't follow anyone on twitch yet · see hot ›");
  }

  #[test]
  fn a_heatsync_that_does_not_answer_says_so_and_a_partial_walk_keeps_what_it_found() {
    let (mut app, mut asked) = boot();
    app.on_grant(Platform::Twitch, Some("mellen".into()));
    enter(&mut app);
    app.on_net(got(vec![follow("11", "alpha")]));
    app.on_net(NetEvent::HsPeople { found: vec![], whole: false });
    assert_eq!(line(&app), "couldn't reach heatsync · try again ›");
    enter(&mut app);
    assert_eq!(sent(&mut asked).iter().filter(|c| matches!(c, Cmd::Import)).count(), 2, "asked again from the top");
    app.on_net(got(vec![follow("11", "alpha"), follow("12", "beta")]));
    app.on_net(NetEvent::HsPeople { found: vec![person("11", "alpha")], whole: false });
    assert_eq!(app.local_follows.authors(), [Box::from("11")]);
    assert!(said(&app, "read 2 follows · 1 added"));
  }

  #[test]
  fn a_full_list_says_so_and_a_login_or_a_stray_answer_changes_nothing() {
    let (mut app, _asked) = boot();
    // an answer nobody asked for is not taken
    app.on_net(NetEvent::HsPeople { found: vec![person("11", "alpha")], whole: true });
    assert!(app.local_follows.is_empty());
    app.on_grant(Platform::Twitch, Some("mellen".into()));
    enter(&mut app);
    app.on_net(got(vec![follow("1", "a")]));
    let many = (0..crate::model::localfollow::CAP + 1).map(|i| person(&format!("u{i}"), "x")).collect();
    app.on_net(NetEvent::HsPeople { found: many, whole: true });
    assert_eq!(app.local_follows.authors().len(), crate::model::localfollow::CAP);
    assert!(said(&app, "read 1 follows · 200 added · list full"));
  }
}
