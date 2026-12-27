// a kick leg nobody typed (model/kick_leg.rs): the account's list can hold a tab's kick leg that is only the twitch
// name, put there by a client that guessed it. kick lets anyone hold a name, so the guess is asked of heatsync
// once per run and taken off only on a conclusive "not a streamer"; no answer, or a maybe, keeps it
use super::App;
use super::tabs::spec_of;
use crate::model::kick_leg::{Entry, keep};
use crate::model::message::Platform;
use crate::net::Cmd;

impl App {
  // every guessed kick leg of the account's tabs not asked yet this run
  pub(super) fn ask_guessed_kicks(&mut self) {
    if self.me.is_none() {
      return;
    }
    for slug in self.tabsync.guessed_kicks() {
      if self.kick_asked.insert(slug.clone()) {
        self.net.send(Cmd::KickLeg(slug));
      }
    }
  }

  pub(super) fn on_kick_leg(&mut self, slug: &str, streamer: Option<bool>) {
    // the leg may have been typed since the ask went out: the list says whether it is still a guess, and the
    // shared rule (model/kick_leg.rs) says what the answer does to a guess
    let guess = Entry { twitch: slug, kick: slug, explicit: false };
    if keep(&guess, streamer, false) || !self.tabsync.guessed_kicks().iter().any(|k| **k == *slug) {
      return;
    }
    for i in 0..self.tabs.len() {
      let t = &self.tabs[i];
      let own = t.extras_from();
      if t.temp || !t.sources[..own].iter().any(|s| s.0 == Platform::Kick && *s.1 == *slug) {
        continue;
      }
      let mut spec = spec_of(t);
      spec.kick.clear();
      // a check took it off, not a person: it is not marked as a chat taken out on purpose
      self.tabsync.drop_unmarked("kick");
      self.edit_tab(i, &spec);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::{Value, json};

  fn boot(entries: Value) -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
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
    app.hs_authed = true;
    let f = crate::model::tabsync::frame(&json!({"channels": entries, "rev": 1})).unwrap();
    app.on_tab_sync(f);
    (app, rx)
  }

  fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Box<str>> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::KickLeg(s) => Some(s),
        _ => None,
      })
      .collect()
  }

  fn kicks<'a>(app: &'a App, name: &str) -> Vec<&'a str> {
    let t = app.tabs.iter().find(|t| &*t.name == name).unwrap();
    t.sources.iter().filter(|s| s.0 == Platform::Kick).map(|s| &*s.1).collect()
  }

  #[test]
  fn a_guessed_leg_is_asked_once_and_a_typed_one_never() {
    let (mut app, mut rx) = boot(json!([
      {"id": "x_q", "twitch": "x_q", "kick": "x_q"},
      {"id": "sxb", "twitch": "sxb", "kick": "sxb", "kickExplicit": true},
      {"id": "gamer", "twitch": "gamer", "kick": "gamer_k"}
    ]));
    assert_eq!(asked(&mut rx), [Box::from("x_q")]);
    app.ask_guessed_kicks();
    assert!(asked(&mut rx).is_empty(), "once a run");
  }

  #[test]
  fn a_conclusive_no_takes_the_leg_off_and_the_account_hears_it() {
    let (mut app, mut rx) = boot(json!([{"id": "x_q", "twitch": "x_q", "kick": "x_q", "sendTargets": {"kick": true}}]));
    let _ = asked(&mut rx);
    app.on_kick_leg("x_q", None);
    assert_eq!(kicks(&app, "x_q"), ["x_q"], "a maybe keeps it");
    app.on_kick_leg("x_q", Some(true));
    assert_eq!(kicks(&app, "x_q"), ["x_q"], "a streamer keeps it");
    app.on_kick_leg("x_q", Some(false));
    assert!(kicks(&app, "x_q").is_empty());
    let sent = std::iter::from_fn(|| rx.try_recv().ok()).find_map(|c| match c {
      Cmd::Hs(crate::net::hs_ws::Cmd::TabSync(l)) => Some(l),
      _ => None,
    });
    let l = sent.expect("the list went up");
    assert_eq!(l[0]["kick"], "");
    assert!(l[0].get("kickExplicit").is_none());
    assert!(l[0]["sendTargets"].get("kick").is_none());
  }

  #[test]
  fn a_leg_typed_here_is_marked_so_no_client_judges_it() {
    let (mut app, mut rx) = boot(json!([{"id": "x_q", "twitch": "x_q"}]));
    let i = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
    app.edit_tab(i, &crate::model::chan::Spec::from_line("x_q kick:x_q").unwrap());
    let l = std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Hs(crate::net::hs_ws::Cmd::TabSync(l)) => Some(l),
        _ => None,
      })
      .last()
      .unwrap();
    assert_eq!(l[0]["kickExplicit"], true);
    assert!(app.tabsync.guessed_kicks().is_empty());
  }

  #[test]
  fn a_leg_made_explicit_meanwhile_is_not_dropped_by_a_late_no() {
    let (mut app, _rx) = boot(json!([{"id": "x_q", "twitch": "x_q", "kick": "x_q", "kickExplicit": true}]));
    app.on_kick_leg("x_q", Some(false));
    assert_eq!(kicks(&app, "x_q"), ["x_q"]);
  }
}
