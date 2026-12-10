// "no pings from <person>" (model::nopings): their lines still show, but never ping you. the list is kept in the
// filters file (so it works signed out), and while signed in it syncs with the account like the mutes do:
// changes go up on the mute queue, another device's changes come in as `pingignore:*` frames
use super::App;
use crate::i18n::{f, t};
use crate::model::filter;
use crate::net::Cmd as NetCmd;
use crate::net::mutes::{self, Lists, Op, Sync};

impl App {
  // `who` is a platform key ("twitch:bob"). signed in, the change also goes to the account
  pub(super) fn no_pings(&mut self, who: &str, on: bool) {
    let name = filter::key(who);
    let changed = filter::edit(|fl| {
      let l = fl.no_pings_mut();
      if on { l.add(&name, false) } else { l.remove(&name) }
    });
    if !changed {
      // nothing to do, unless a new entry did not fit
      if on && !filter::with(|fl| fl.no_pings().has_key(&name)) {
        self.say(t("net2.mutes.ping_full"));
      }
      return;
    }
    if self.me.is_some() && mutes::syncable(&name) {
      self.net.send(NetCmd::Mute(if on { Op::NoPing(name.clone()) } else { Op::AllowPing(name.clone()) }));
    }
    self.saved();
    self.say(f(if on { "mod.filter.no_pinged" } else { "mod.filter.ping_allowed" }, &[("name", &name)]));
  }

  // the account's list after a login: ours that it lacks go up, its entries come in
  pub(super) fn on_ping_list(&mut self, l: &Lists) -> bool {
    let Some(server) = &l.pings else { return false };
    let (changed, up) = filter::edit(|fl| {
      let p = fl.no_pings_mut();
      let mut changed = p.follow(server);
      for k in server {
        changed |= p.add(k, true);
      }
      (changed, p.missing_from(server))
    });
    if self.me.is_some() {
      for k in up.into_iter().filter(|k| mutes::syncable(k)) {
        self.net.send(NetCmd::Mute(Op::NoPing(k)));
      }
    }
    changed
  }

  // a no-ping entry changed on another device
  pub(super) fn on_ping_sync(&mut self, s: &Sync) {
    filter::edit(|fl| match s {
      Sync::PingAdded(k) => _ = fl.no_pings_mut().add(k, true),
      Sync::PingRemoved(k) => _ = fl.no_pings_mut().remove(k),
      _ => {}
    });
  }
}
