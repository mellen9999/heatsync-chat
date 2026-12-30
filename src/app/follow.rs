// heatsync follows (ext pcToggleFollow, /follow /unfollow): from the user card's follow row or typed.
// the follow decides whose posts fill your feed; it doesn't follow them on twitch or kick
use super::App;
use super::card::Load;
use crate::i18n::{f, t};
use crate::model::card::shadow_id;
use crate::model::cardlinks;
use crate::model::ident;
use crate::model::localfollow::Add;
use crate::model::localwatch::Add as WAdd;
use crate::model::message::Platform;
use crate::net::Cmd;
use crate::net::social::{self, FollowFail};
use crate::store;

// the follows kept on this device while signed out
pub(super) const LOCAL: &str = "localfollows";
// the channels followed by name only, for live lines (model/localwatch.rs)
pub(super) const WATCH: &str = "localwatch";

impl App {
  // /follow <name>, /unfollow <name>: on this tab's platform (twitch when it has none)
  pub(super) fn follow_slash(&mut self, name: &str, want: bool) {
    let login = name.trim().trim_start_matches('@').to_ascii_lowercase();
    let platform = self.tabs.get(self.active).and_then(|t| t.sources.first()).map_or(Platform::Twitch, |s| s.0);
    // the tab's own platform decides what a name may hold: a kick name has `-`, a youtube handle `.`
    if !ident::person(platform, &login) {
      return self.say(if want { t("app.follow.usage_follow") } else { t("app.follow.usage_unfollow") });
    }
    self.follow(platform, login.into(), "", want);
  }

  // `uid` is the id on their chat line ("" when typed): a kick or youtube chatter who never signed up is
  // followed by the account heatsync makes for them
  pub(super) fn follow(&mut self, platform: Platform, login: Box<str>, uid: &str, want: bool) {
    if self.me.is_none() {
      return self.follow_local(platform, login, uid, want);
    }
    let profile_id = match self.cards.get(platform, &login) {
      Some(Load::Done(i)) if i.follow == Some(want) => {
        return self.say(f(if want { "app.follow.already" } else { "app.follow.not_following" }, &[("login", &login)]));
      }
      Some(Load::Done(i)) => i.profile_id.clone().or_else(|| shadow_id(platform, uid)),
      _ => shadow_id(platform, uid),
    };
    self.net.send(Cmd::Social(social::Cmd::Follow { platform, login, profile_id, want }));
  }

  // signed out a follow is kept on this device (model/localfollow.rs) and the login moves it to the account. the
  // id it is kept under comes from the card, the line's own id, or what the list already holds for the name; a
  // name none of those know is asked of heatsync once
  fn follow_local(&mut self, platform: Platform, login: Box<str>, uid: &str, want: bool) {
    // one kept by name only has no id: it is its own list's to take off
    if !want && self.local_watch.has(platform, &login) {
      return self.watch_set(platform, &login, false);
    }
    let carded = match self.cards.get(platform, &login) {
      Some(Load::Done(i)) => i.profile_id.clone(),
      _ => None,
    };
    let kept = || self.local_follows.id_of(&login).map(Box::<str>::from);
    match carded.or_else(|| shadow_id(platform, uid)).or_else(kept) {
      Some(id) => self.local_follow_set(platform, &login, &id, want),
      None if want => {
        self.net.send(Cmd::Social(social::Cmd::Follow { platform, login, profile_id: None, want }));
      }
      None => self.say(f("app.follow.not_following", &[("login", &login)])),
    }
  }

  // the id came back for a name followed signed out
  pub(super) fn on_follow_id(&mut self, platform: Platform, login: Box<str>, id: Result<Box<str>, FollowFail>) {
    if self.me.is_some() {
      return;
    }
    match id {
      Ok(id) => self.local_follow_set(platform, &login, &id, true),
      // heatsync has no account for them: the channel is still followed here, for its live lines (twitch and kick)
      Err(FollowFail::NotOnHeatsync) if matches!(platform, Platform::Twitch | Platform::Kick) => {
        self.watch_set(platform, &login, true)
      }
      Err(FollowFail::NotOnHeatsync) => self.say(f("app.follow.not_on_heatsync", &[("login", &login)])),
      Err(FollowFail::Limited) => self.say(t("app.follow.limited")),
      Err(_) => self.say(t("app.follow.misc")),
    }
  }

  // a channel kept by name only, for its went-live and switched lines (model/localwatch.rs): on this machine, no
  // account, no id. a login to heatsync takes none of them off
  pub(super) fn watch_set(&mut self, platform: Platform, login: &str, want: bool) {
    let line = if want {
      match self.local_watch.add(platform, login) {
        WAdd::Added => f("app.follow.on_device", &[("login", login)]),
        WAdd::Have => f("app.follow.already", &[("login", login)]),
        WAdd::Full => t("app.follow.local_full").into(),
        WAdd::Bad => t("app.follow.misc").into(),
      }
    } else if self.local_watch.remove(platform, login) {
      f("app.follow.undone", &[("login", login)])
    } else {
      f("app.follow.not_following", &[("login", login)])
    };
    self.watch_kept_changed();
    self.say(line);
  }

  // the list changed (or was filled by a paste): it is kept on disk and read again
  pub(super) fn watch_kept_changed(&mut self) {
    let _ = store::write(WATCH, &self.local_watch.text());
    self.following_watch_changed();
    self.wake();
  }

  fn local_follow_set(&mut self, platform: Platform, login: &str, id: &str, want: bool) {
    let mut offer = false;
    let line = if want {
      match self.local_follows.add(id, login) {
        Add::Added => {
          offer = true;
          f("app.follow.done", &[("login", login)])
        }
        Add::Have => f("app.follow.already", &[("login", login)]),
        Add::Full => t("app.follow.local_full").into(),
        Add::Bad => t("app.follow.misc").into(),
      }
    } else if self.local_follows.remove(id) {
      f("app.follow.undone", &[("login", login)])
    } else {
      f("app.follow.not_following", &[("login", login)])
    };
    let _ = store::write(LOCAL, &self.local_follows.text());
    self.following_kept_changed();
    self.card_refresh(platform, login);
    self.feed_refollowed();
    self.say(line);
    if offer {
      self.also_on(platform, login);
    }
    self.wake();
  }

  // after a new heatsync follow: their twitch or kick page, when the card heatsync already gave holds a linked
  // account there. no follow is made there (neither platform has a follow api this app can use) and no lookup
  fn also_on(&mut self, platform: Platform, login: &str) {
    let Some(Load::Done(i)) = self.cards.get(platform, login) else { return };
    for (site, url) in cardlinks::offers(i, platform) {
      let shown = url.strip_prefix("https://").unwrap_or(&url);
      let line = f("app.follow.also", &[("site", site), ("url", shown)]);
      self.say(line);
    }
  }

  // a login: the follows kept on this device go to the account
  pub(super) fn merge_local_follows(&mut self) {
    if !self.local_follows.is_empty() {
      let list = self.local_follows.entries().iter().map(|e| (e.id.clone(), e.name.clone())).collect();
      self.net.send(Cmd::Social(social::Cmd::MergeFollows(list)));
    }
  }

  pub(super) fn on_follows_merged(&mut self, done: Vec<Box<str>>) {
    if done.is_empty() || self.me.is_none() {
      return;
    }
    for id in &done {
      self.local_follows.remove(id);
    }
    let _ = store::write(LOCAL, &self.local_follows.text());
    self.net.send(Cmd::Social(social::Cmd::FollowedUsers));
    self.feed_refollowed();
    self.say(f("app.follow.merged", &[("n", &done.len().to_string())]));
  }

  pub(super) fn on_followed(&mut self, platform: Platform, login: Box<str>, want: bool, res: Result<(), FollowFail>) {
    let line = match res {
      Ok(()) | Err(FollowFail::Already(_)) => {
        // who the live feed takes posts from just changed
        self.net.send(crate::net::Cmd::Social(crate::net::social::Cmd::FollowedUsers));
        if let Some(Load::Done(i)) = self.cards.get(platform, &login) {
          let mut i = i.clone();
          i.follow = Some(want);
          self.cards.put(platform, &login, Ok(i));
          self.card_refresh(platform, &login);
        }
        match (res, want) {
          (Err(_), true) => f("app.follow.already", &[("login", &login)]),
          (Err(_), false) => f("app.follow.not_following", &[("login", &login)]),
          (Ok(()), true) => f("app.follow.done", &[("login", &login)]),
          (Ok(()), false) => f("app.follow.undone", &[("login", &login)]),
        }
      }
      Err(FollowFail::Auth) => {
        self.lapsed();
        t("app.login_first_ctrl_l").into()
      }
      Err(FollowFail::NotOnHeatsync) => f("app.follow.not_on_heatsync", &[("login", &login)]),
      Err(FollowFail::Limited) => t("app.follow.limited").into(),
      Err(FollowFail::Other) => t("app.follow.misc").into(),
    };
    self.say(line);
    if matches!((res, want), (Ok(()), true)) {
      self.also_on(platform, &login);
    }
    self.wake();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::card::Info;
  use crate::net::{Net, NetEvent};

  #[test]
  fn follow_from_the_box_and_the_card_flips_on_the_answer() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let asked = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| -> Vec<String> {
      std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|c| match c {
          Cmd::Social(social::Cmd::Follow { login, profile_id, want, .. }) => {
            Some(format!("{login} {profile_id:?} {want}"))
          }
          _ => None,
        })
        .collect()
    };
    app.follow_slash("bob", true);
    assert_eq!(asked(&mut rx), ["bob None true"], "logged out: only who they are is asked, the follow stays here");
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.follow_slash("@Bob", true);
    assert_eq!(asked(&mut rx), ["bob None true"], "unknown: the net looks them up");
    let info = Info { registered: true, profile_id: Some("u42".into()), follow: Some(false), ..Info::default() };
    app.on_net(NetEvent::Card { platform: Platform::Twitch, login: "bob".into(), res: Ok(info) });
    app.follow_slash("bob", false);
    assert!(asked(&mut rx).is_empty(), "already not following: nothing asked");
    app.follow(Platform::Twitch, "bob".into(), "", true);
    assert_eq!(asked(&mut rx), ["bob Some(\"u42\") true"]);
    // a kick / youtube chatter with no account: the id on their line is the account heatsync makes
    let nobody = Info { follow: None, ..Info::default() };
    app.on_net(NetEvent::Card { platform: Platform::Kick, login: "kim".into(), res: Ok(nobody) });
    app.follow(Platform::Kick, "kim".into(), "123", true);
    app.follow(Platform::Youtube, "yan".into(), "UCexample000000000000002", true);
    app.follow(Platform::Twitch, "tom".into(), "55", true);
    assert_eq!(
      asked(&mut rx),
      ["kim Some(\"kick_123\") true", "yan Some(\"yt_UCexample000000000000002\") true", "tom None true"]
    );
    app.on_net(NetEvent::Followed { platform: Platform::Twitch, login: "bob".into(), want: true, res: Ok(()) });
    assert!(matches!(app.cards.get(Platform::Twitch, "bob"), Some(Load::Done(i)) if i.follow == Some(true)));
  }

  fn cmds(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
  }

  #[test]
  fn signed_out_a_follow_is_kept_on_the_device_and_read_back_by_the_feed() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let info = Info { registered: true, profile_id: Some("u42".into()), ..Info::default() };
    app.on_net(NetEvent::Card { platform: Platform::Twitch, login: "bob".into(), res: Ok(info) });
    let _ = cmds(&mut rx);
    app.follow(Platform::Twitch, "bob".into(), "", true);
    assert_eq!(app.local_follows.authors(), [Box::from("u42")]);
    assert!(
      !cmds(&mut rx).iter().any(|c| matches!(c, Cmd::Social(social::Cmd::Follow { .. }))),
      "nothing is sent to the account"
    );
    assert_eq!(crate::model::localfollow::List::parse(&store::read(LOCAL).unwrap()).authors().len(), 1, "kept on disk");
    // a name that is not on heatsync is told so, a kick chatter is kept under the account heatsync makes for them
    app.on_net(NetEvent::FollowId {
      platform: Platform::Twitch,
      login: "ghost".into(),
      id: Err(FollowFail::NotOnHeatsync),
    });
    app.follow(Platform::Kick, "kim".into(), "123", true);
    assert_eq!(app.local_follows.authors(), [Box::from("u42"), Box::from("kick_123")]);
    // the feed reads those authors
    app.feed.fetched = 0;
    app.feed_entered();
    let asked: Vec<_> = cmds(&mut rx)
      .into_iter()
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::Feed { authors, .. }) => Some(authors),
        _ => None,
      })
      .collect();
    assert_eq!(asked, [vec![Box::from("u42"), Box::from("kick_123")]]);
    // unfollow by the name it was kept under
    app.follow_slash("bob", false);
    assert_eq!(app.local_follows.authors(), [Box::from("kick_123")]);
  }

  #[test]
  fn a_login_moves_the_device_follows_to_the_account_and_they_leave_the_list() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.local_follows.add("u42", "bob");
    app.local_follows.add("kick_7", "kim");
    app.on_net(NetEvent::Me(Some(app_me())));
    let sent: Vec<_> = cmds(&mut rx)
      .into_iter()
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::MergeFollows(l)) => Some(l),
        _ => None,
      })
      .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].len(), 2);
    app.on_net(NetEvent::FollowsMerged(vec!["u42".into()]));
    assert_eq!(app.local_follows.authors(), [Box::from("kick_7")], "the one that stayed behind waits for next time");
  }

  fn app_me() -> crate::net::auth::Me {
    crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    }
  }

  #[test]
  fn signed_out_a_post_goes_out_with_no_login() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let _ = cmds(&mut rx);
    app.publish("hello".into(), None, "hello".into());
    assert!(cmds(&mut rx).iter().any(|c| matches!(c, Cmd::Social(social::Cmd::Post { .. }))));
  }

  // the lines said in the active tab, oldest first
  fn said(app: &App) -> Vec<String> {
    app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect()
  }

  fn linked(app: &mut App, platform: Platform, login: &str, pages: Vec<(Platform, Box<str>)>) {
    let info = Info { registered: true, profile_id: Some("u42".into()), follow: Some(false), pages, ..Info::default() };
    app.on_net(NetEvent::Card { platform, login: login.into(), res: Ok(info) });
  }

  #[test]
  fn a_follow_offers_the_same_person_on_the_other_platform() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.me = Some(app_me());
    let pages =
      vec![(Platform::Twitch, "bob".into()), (Platform::Kick, "bob-k".into()), (Platform::Youtube, "@bob".into())];
    linked(&mut app, Platform::Twitch, "bob", pages);
    let before = said(&app).len();
    // the follow came from twitch: only kick is offered, as a line whose own link is the exact page
    app.on_net(NetEvent::Followed { platform: Platform::Twitch, login: "bob".into(), want: true, res: Ok(()) });
    let got = said(&app);
    assert_eq!(got[before..], ["following bob on heatsync", "also on kick: kick.com/bob-k"]);
    let links = crate::model::links::find(&got[before + 1]);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].url, "https://kick.com/bob-k");
    // an unfollow, a follow that was already so, and a failed one offer nothing
    for (want, res) in [(false, Ok(())), (true, Err(FollowFail::Already(true))), (true, Err(FollowFail::Other))] {
      let n = said(&app).len();
      app.on_net(NetEvent::Followed { platform: Platform::Twitch, login: "bob".into(), want, res });
      assert!(said(&app)[n..].iter().all(|l| !l.starts_with("also on")), "{want} {res:?}");
    }
  }

  #[test]
  fn nothing_is_offered_without_a_linked_account_or_for_the_platform_it_came_from() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.me = Some(app_me());
    linked(&mut app, Platform::Twitch, "ann", vec![]);
    linked(&mut app, Platform::Kick, "kay", vec![(Platform::Kick, "kay".into())]);
    linked(&mut app, Platform::Youtube, "yan", vec![(Platform::Youtube, "@yan".into())]);
    for (p, who) in
      [(Platform::Twitch, "ann"), (Platform::Kick, "kay"), (Platform::Youtube, "yan"), (Platform::Twitch, "zed")]
    {
      app.on_net(NetEvent::Followed { platform: p, login: who.into(), want: true, res: Ok(()) });
    }
    assert!(said(&app).iter().all(|l| !l.starts_with("also on")), "{:?}", said(&app));
  }

  #[test]
  fn signed_out_a_device_follow_offers_the_page_too() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    linked(&mut app, Platform::Kick, "kim", vec![(Platform::Twitch, "kim_tv".into()), (Platform::Kick, "kim".into())]);
    let before = said(&app).len();
    app.follow(Platform::Kick, "kim".into(), "", true);
    assert_eq!(said(&app)[before..], ["following kim on heatsync", "also on twitch: www.twitch.tv/kim_tv"]);
    let n = said(&app).len();
    app.follow(Platform::Kick, "kim".into(), "", true);
    app.follow(Platform::Kick, "kim".into(), "", false);
    assert!(said(&app)[n..].iter().all(|l| !l.starts_with("also on")), "already and unfollow offer nothing");
  }
}
