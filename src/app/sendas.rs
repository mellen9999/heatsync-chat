// the sign-ins made only to send (no heatsync account): who you send as on each platform. the net task keeps the
// tokens on this machine and tells the app only the names, here, as they come and go
use super::App;
use super::pop::Act;
use crate::i18n::f;
use crate::model::catalog::Registry;
use crate::model::message::Platform;
use crate::net::Cmd;
use crate::net::auth::Provider;
use crate::net::ticketmint::{Ask, Pick, ref_of};

#[derive(Default)]
pub struct SendAs {
  twitch: Option<Box<str>>,
  kick: Option<Box<str>>,
}

impl SendAs {
  // the name you send as on `p`, when you have signed in to send there
  pub fn on(&self, p: Platform) -> Option<&str> {
    match p {
      Platform::Twitch => self.twitch.as_deref(),
      Platform::Kick => self.kick.as_deref(),
      Platform::Youtube => None,
    }
  }

  // every name you send as
  pub fn names(&self) -> impl Iterator<Item = &str> {
    self.twitch.as_deref().into_iter().chain(self.kick.as_deref())
  }

  pub(super) fn any(&self) -> bool {
    self.twitch.is_some() || self.kick.is_some()
  }

  pub(super) fn set(&mut self, p: Platform, login: Option<Box<str>>) {
    match p {
      Platform::Twitch => self.twitch = login,
      Platform::Kick => self.kick = login,
      Platform::Youtube => {}
    }
  }
}

pub(super) const SENDERS: [(Platform, Provider); 2] =
  [(Platform::Twitch, Provider::Twitch), (Platform::Kick, Provider::Kick)];

// a menu row to sign in to send on `p`, or (once you have) to sign out of it
pub(super) fn row(p: Platform, provider: Provider, as_name: Option<&str>) -> (Act, String) {
  match as_name {
    Some(name) => (Act::DeviceOut(p), f("app.pop.send_out", &[("name", name), ("platform", p.name())])),
    None => (Act::Device(provider), f("app.pop.send_as", &[("platform", p.name())])),
  }
}

impl App {
  // who counts as you: the account's names and every name you signed in to send as. your own lines are told by
  // these: their echo confirms the send and draws your picks and the [h] mark, they never ping you, no filter hides them
  pub(super) fn my_names(&self) -> Vec<Box<str>> {
    let account = self.me.iter().flat_map(|m| m.names.iter().cloned());
    account.chain(self.sendas.names().map(Box::from)).collect()
  }

  // what the signed-out ctrl-l menu offers: first, and pre-selected, the no-account way to send on each platform of the
  // open tab that has one (twitch, kick): the refusal that sent a person here promised no account. then the heatsync
  // login rows, then the sign-out rows for the ones already in
  pub(super) fn login_menu(&self) -> Vec<(Act, String)> {
    let here = self.tabs.get(self.active).map(|t| &t.sources[..]).unwrap_or_default();
    let (mut send, mut kept) = (Vec::new(), Vec::new());
    for (p, provider) in SENDERS {
      let name = self.sendas.on(p);
      if name.is_none() && here.iter().any(|s| s.0 == p) {
        send.push(row(p, provider, None));
      }
      if name.is_some() {
        kept.push(row(p, provider, name));
      }
      // a login that lacks permissions: the one combined ask is a row here, never a window that opens by itself
      if name.is_some() && self.older.contains(&p) {
        kept.push((Act::Device(provider), f("app.pop.allow_more", &[("platform", p.name())])));
      }
    }
    let logins =
      [Provider::Twitch, Provider::Kick, Provider::Youtube].into_iter().map(|p| (Act::Login(p), p.name().to_owned()));
    send.into_iter().chain(logins).chain(kept).collect()
  }

  // a line sent with no heatsync login but a sign-in made to send: its picks (or, once a day, a hello) are filed for a
  // ticket the line carries, so other heatsync apps draw them and the name wears the [H] mark. asked before the
  // legs go; the net waits a moment for the answer and sends the line plain without it. setting `share_emotes`
  // off files nothing: no picks, no hello, and a line with no ticket asked for leaves at once, exactly as typed
  pub(super) fn mint_ticket(
    &self,
    open: &[(Platform, Box<str>)],
    text: &str,
    picked: &Registry,
    yours: &[(Box<str>, Box<str>, bool)],
    send: &str,
  ) {
    if self.me.is_some() || !self.set.share_emotes {
      return;
    }
    let who: Vec<Box<str>> =
      open.iter().filter_map(|(p, _)| self.sendas.on(*p).map(|n| format!("{}:{n}", p.name()).into())).collect();
    if who.is_empty() {
      return;
    }
    // the picks of the line, and the pictures it carries from this device's list (a word of yours goes as the picture's
    // own name, filed under that name)
    let picks = self
      .told_picks(text, picked)
      .into_iter()
      .map(|(name, rec)| (name, rec.url))
      .chain(yours.iter().map(|(name, url, _)| (name.clone(), url.clone())))
      .filter_map(|(name, url)| ref_of(&url).map(|(provider, id)| Pick { name, provider, id }))
      .collect();
    self.net.send(Cmd::Mint(Ask { send: send.into(), picks, who }));
  }

  // can the box send at all: a heatsync login, or a sign-in made to send
  pub(super) fn can_send(&self) -> bool {
    self.me.is_some() || self.sendas.any()
  }

  pub(super) fn on_grant(&mut self, p: Platform, login: Option<Box<str>>) {
    self.sendas.set(p, login);
    self.set_mention_names();
    self.filter_names();
    self.account_refresh();
    self.import_refresh();
    self.input_dirty = true;
    self.wake();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::catalog::{Hit, Source};
  use crate::net::Net;

  fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Ask> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::Mint(a) = c { Some(a) } else { None })
      .collect()
  }

  fn picked(name: &str, id: &str) -> Registry {
    let mut r = Registry::default();
    r.track(&Hit {
      name: name.into(),
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      source: Source::SevenTv,
      zero_width: false,
    });
    r
  }

  // a line sent with only a send-only sign-in files its picks (named as the server names an emote) and who it goes
  // out as; with a heatsync login, or no sign-in at all, nothing is filed
  #[test]
  fn a_signed_out_send_files_its_picks_for_a_ticket_and_a_signed_in_one_does_not() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let to = [(Platform::Twitch, Box::<str>::from("fo_one")), (Platform::Kick, "x_q".into())];
    let picks = picked("zzcatLol", "60ae958e229664e8667aea38");
    app.mint_ticket(&to, "zzcatLol hi", &picks, &[], "hsc-1");
    assert!(asked(&mut rx).is_empty(), "no sign-in at all: nothing to say as");
    app.on_grant(Platform::Twitch, Some("me_dev".into()));
    app.mint_ticket(&to, "zzcatLol hi", &picks, &[], "hsc-1");
    let got = asked(&mut rx);
    assert_eq!(got.len(), 1);
    assert_eq!((&*got[0].send, got[0].who.iter().map(|w| &**w).collect::<Vec<_>>()), ("hsc-1", vec!["twitch:me_dev"]));
    assert_eq!(
      got[0].picks,
      [Pick { name: "zzcatLol".into(), provider: "7tv", id: "60ae958e229664e8667aea38".into() }]
    );
    // no pick in the line: still asked, with none (the net says hello once a day, or files nothing)
    app.mint_ticket(&to, "hi", &picks, &[], "hsc-2");
    assert!(asked(&mut rx).iter().all(|a| a.picks.is_empty()));
    // a heatsync login stamps lines itself
    app.me = Some(crate::net::auth::Me {
      username: "m".into(),
      platform: "twitch".into(),
      twitch: None,
      twitch_id: None,
      names: vec![],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.mint_ticket(&to, "zzcatLol hi", &picks, &[], "hsc-3");
    assert!(asked(&mut rx).is_empty());
  }

  // setting `share_emotes` off: a send with only a send-only sign-in files nothing, picks or hello. its row and
  // `/shareemotes` are the same switch, and back on the next line files again
  #[test]
  fn with_share_emotes_off_a_signed_out_send_files_nothing() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let to = [(Platform::Twitch, Box::<str>::from("fo_one"))];
    let picks = picked("zzcatLol", "60ae958e229664e8667aea38");
    app.on_grant(Platform::Twitch, Some("amy".into()));
    let d = crate::model::schema::def("share_emotes").unwrap();
    assert_eq!(d.on(&app.set), Some(true), "on by default, like every other app");
    assert_eq!(crate::model::schema::by_cmd("/shareemotes").map(|d| d.id), Some("share_emotes"));
    app.flip(d);
    app.mint_ticket(&to, "zzcatLol hi", &picks, &[], "hsc-1");
    app.mint_ticket(&to, "hi", &picks, &[], "hsc-2");
    assert!(asked(&mut rx).is_empty(), "no picks filed, and no hello");
    app.flip(d);
    app.mint_ticket(&to, "zzcatLol hi", &picks, &[], "hsc-3");
    assert_eq!(asked(&mut rx).len(), 1);
  }

  // a send-only sign-in lets the box speak on its platform: the box names who you send as, the held-send and lock
  // gates see a sender; with nothing signed in it still asks to log in
  #[test]
  fn a_send_only_sign_in_opens_the_box_and_names_who_it_sends_as() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    assert!(!app.can_send());
    assert!(!app.hint().contains("sending as"));
    app.on_grant(Platform::Twitch, Some("me_dev".into()));
    assert!(app.can_send());
    assert!(app.hint().starts_with("sending as me_dev on twitch"), "{}", app.hint());
    app.on_grant(Platform::Twitch, None);
    assert!(!app.can_send());
  }
}
