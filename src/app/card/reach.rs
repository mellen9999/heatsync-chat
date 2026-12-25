// a dm or a whisper to someone on a row or a card (ext input.js _openDmFor / _openWhisperFor): a kick or
// youtube chatter is reached through the heatsync account behind them. heatsync's card answer already says who
// that is (their heatsync name, their linked twitch name), so a person we have not looked up yet is asked once
// (the same ask the card makes) and the line is begun when the answer lands. the line only goes into the box:
// sending it is the usual `/dm` and `/w`
use crate::i18n::{f, t};

use super::super::App;
use super::super::pop::{Act, Subject};
use super::Load;
use crate::model::card::Info;
use crate::model::message::Platform;
use crate::net::{Cmd, social};

impl App {
  // `act` is Act::Dm or Act::Whisper on someone not on twitch (a twitch person's whisper needs no lookup)
  pub(in crate::app) fn reach(&mut self, act: Act, who: Subject) {
    if let Some(Load::Done(i)) = self.cards.get(who.platform, &who.login) {
      let info = i.clone();
      return self.reach_with(act, &who, &info);
    }
    self.say(t("app.card.looking_up"));
    if self.cards.want(who.platform, &who.login) {
      let channel = (who.platform == Platform::Twitch).then(|| who.chan.clone());
      self.net.send(Cmd::Social(social::Cmd::Card { platform: who.platform, login: who.login.clone(), channel }));
    }
    self.cards.reach = Some((act, who));
  }

  // heatsync answered (or failed) for someone: finish what waited on them
  pub(in crate::app) fn reach_answered(&mut self, platform: Platform, login: &str) {
    let Some((act, who)) = self.cards.reach.take_if(|(_, w)| w.platform == platform && *w.login == *login) else {
      return;
    };
    match self.cards.get(platform, login) {
      Some(Load::Done(i)) => {
        let info = i.clone();
        self.reach_with(act, &who, &info)
      }
      Some(Load::Failed(why)) => self.say(*why),
      _ => {}
    }
  }

  fn reach_with(&mut self, act: Act, who: &Subject, info: &Info) {
    let named = [("who", &*who.nick)];
    match (act, &info.username, &info.twitch_name) {
      (Act::Dm, Some(name), _) => self.type_into_line(&format!("/dm {name} ")),
      (Act::Dm, None, _) => self.say(f("app.dm.not_on_heatsync", &named)),
      (Act::Whisper, _, Some(name)) => self.type_into_line(&format!("/w {name} ")),
      (Act::Whisper, _, None) => self.say(f("app.dm.no_twitch", &named)),
      _ => {}
    }
  }
}

#[cfg(test)]
mod tests {
  use super::super::super::*;
  use super::*;
  use crate::net::{Net, NetEvent};

  fn who(p: Platform, login: &str) -> Subject {
    Subject {
      platform: p,
      chan: "room".into(),
      login: login.into(),
      nick: login.into(),
      user_id: "7".into(),
      msg_id: "".into(),
      color: 0,
      own: false,
      paint: None,
    }
  }

  // asked once, the line begun when the answer lands; a person with no heatsync account is told so, nothing typed
  #[test]
  fn a_dm_or_whisper_to_a_kick_chatter_goes_through_the_account_behind_them() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let asked = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
      std::iter::from_fn(|| rx.try_recv().ok()).filter(|c| matches!(c, Cmd::Social(social::Cmd::Card { .. }))).count()
    };
    let typed = |app: &App| app.line.text.to_string();
    app.act(Act::Dm, Some(who(Platform::Kick, "kim")), None);
    assert_eq!((asked(&mut rx), typed(&app)), (1, String::new()), "asked, nothing typed yet");
    let known =
      Info { registered: true, username: Some("kimmy".into()), twitch_name: Some("kim_tv".into()), ..Info::default() };
    app.on_net(NetEvent::Card { platform: Platform::Kick, login: "kim".into(), res: Ok(known) });
    assert_eq!(typed(&app), "/dm kimmy ");
    // known now: no second ask
    app.line.take();
    app.act(Act::Whisper, Some(who(Platform::Kick, "kim")), None);
    assert_eq!((asked(&mut rx), typed(&app)), (0, "/w kim_tv ".to_string()));
    // an answer for someone else finishes nothing
    app.line.take();
    app.act(Act::Dm, Some(who(Platform::Youtube, "@zed")), None);
    app.on_net(NetEvent::Card { platform: Platform::Kick, login: "kim".into(), res: Ok(Info::default()) });
    assert_eq!(typed(&app), "");
    // no account behind them: told, nothing typed. no twitch linked: told
    app.on_net(NetEvent::Card { platform: Platform::Youtube, login: "@zed".into(), res: Ok(Info::default()) });
    assert_eq!(typed(&app), "");
    assert!(app.tabs[app.active].view.bodies().last().is_some_and(|b| b == "@zed is not on heatsync"));
    app.act(Act::Whisper, Some(who(Platform::Youtube, "@zed")), None);
    assert!(app.tabs[app.active].view.bodies().last().is_some_and(|b| b == "no twitch linked to @zed: try a dm"));
  }

  // a failed lookup says why and leaves nothing waiting
  #[test]
  fn a_failed_lookup_says_why_and_ends_the_wait() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.act(Act::Dm, Some(who(Platform::Kick, "kim")), None);
    app.on_net(NetEvent::Card { platform: Platform::Kick, login: "kim".into(), res: Err(500) });
    assert!(app.cards.reach.is_none());
    assert!(app.tabs[app.active].view.bodies().last().is_some_and(|b| b == t("app.peek.failed")));
  }
}
