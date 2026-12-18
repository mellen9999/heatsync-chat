// the account's privacy switches, on the account screen (the website's settings › safety › privacy holds the same
// five). account-only: signed out there is nothing to read or write and nothing is sent. a row shows the account's
// value only once it has been read; a flip is shown at once, written one switch at a time, and put back if the
// account does not take it (model/privacy.rs has the names, net/privacy.rs the wire)
use super::App;
use crate::i18n::t;
use crate::model::privacy::{ALL, N, Pref, Prefs};
use crate::net::privacy::{Fail, Got, Op};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;

#[derive(Default)]
pub(super) struct State {
  // the account's values, as far as they have been read
  held: Prefs,
  // a flip made here the account has not answered yet (what the row shows meanwhile)
  want: [Option<bool>; N],
  // the switch whose write is out: one at a time, so two quick flips never land out of order
  busy: Option<(Pref, bool)>,
  // a read is out
  asked: bool,
  // the last read failed
  failed: bool,
  // what the account screen says under its rows
  pub(super) msg: &'static str,
}

impl State {
  // what a row shows: a flip waiting for its answer, else what the account holds, else nothing (not read)
  pub(super) fn shown(&self, p: Pref) -> Option<bool> {
    self.want[p.at()].or(self.held.0[p.at()])
  }

  // the rows the account screen shows for these: a head, then each switch (not read yet = no state drawn)
  pub(super) fn rows(&self) -> Vec<(Pref, L)> {
    ALL
      .iter()
      .map(|&p| {
        let on = self.shown(p);
        // not read yet: "…" while it is asked, "?" when it could not be
        let b = match (on, self.failed) {
          (Some(_), _) => "",
          (None, false) => "…",
          (None, true) => "?",
        };
        (p, L::Row { a: label(p).to_owned(), b: b.to_owned(), pill: on })
      })
      .collect()
  }

  // the first switch with a flip not yet sent
  fn next(&self) -> Option<Pref> {
    ALL.iter().copied().find(|p| self.want[p.at()].is_some())
  }
}

pub(super) fn label(p: Pref) -> &'static str {
  match p {
    Pref::PublicCrossPlatform => t("app.privacy.public_cross_platform"),
    Pref::HideChatterStats => t("app.privacy.hide_chatter_stats"),
    Pref::HideChatLogs => t("app.privacy.hide_chat_logs"),
    Pref::DelistChannelLogs => t("app.privacy.delist_channel_logs"),
    Pref::OwnNameAlerts => t("app.privacy.own_name_alerts"),
  }
}

pub(super) fn tip(p: Pref) -> &'static str {
  match p {
    Pref::PublicCrossPlatform => t("app.privacy.public_cross_platform.tip"),
    Pref::HideChatterStats => t("app.privacy.hide_chatter_stats.tip"),
    Pref::HideChatLogs => t("app.privacy.hide_chat_logs.tip"),
    Pref::DelistChannelLogs => t("app.privacy.delist_channel_logs.tip"),
    Pref::OwnNameAlerts => t("app.privacy.own_name_alerts.tip"),
  }
}

impl App {
  // the account screen opened (signed in): ask what the account holds, every time, so another client's change shows
  pub(super) fn privacy_load(&mut self) {
    if self.me.is_none() || self.privacy.asked {
      return;
    }
    self.privacy.asked = true;
    self.privacy.failed = false;
    self.privacy.msg = "";
    self.net.send(Cmd::Social(social::Cmd::Privacy(Op::Load)));
  }

  // logged out, or another account over this one: its switches are not the next one's
  pub(super) fn privacy_forget(&mut self) {
    self.privacy = State::default();
  }

  // a picked row: flip it. a switch not read yet is not flipped (there is no value to flip from)
  pub(super) fn privacy_flip(&mut self, p: Pref) {
    if self.me.is_none() {
      return self.say(t("app.login_first_ctrl_l"));
    }
    let Some(now) = self.privacy.shown(p) else {
      // still being read: nothing to say; read and failed: say so, and ask again
      self.privacy_load();
      return;
    };
    self.privacy.msg = "";
    self.privacy.want[p.at()] = Some(!now);
    self.privacy_flush();
  }

  // send the next flip, if one waits and none is out
  fn privacy_flush(&mut self) {
    if self.privacy.busy.is_some() {
      return;
    }
    let Some(p) = self.privacy.next() else { return };
    let Some(on) = self.privacy.want[p.at()] else { return };
    // a flip back to what the account already holds is nothing to send
    if self.privacy.held.0[p.at()] == Some(on) {
      self.privacy.want[p.at()] = None;
      return self.privacy_flush();
    }
    self.privacy.busy = Some((p, on));
    self.net.send(Cmd::Social(social::Cmd::Privacy(Op::Set(p, on))));
  }

  pub(super) fn on_privacy(&mut self, res: Result<Got, Fail>) {
    if self.me.is_none() {
      return;
    }
    match res {
      Ok(Got::Loaded(read)) => {
        self.privacy.asked = false;
        self.privacy.failed = false;
        for p in ALL {
          // a flip not answered yet is newer than what the account said a moment ago
          if let Some(v) = read.0[p.at()]
            && self.privacy.want[p.at()].is_none()
          {
            self.privacy.held.0[p.at()] = Some(v);
          }
        }
      }
      Ok(Got::Saved(p, read)) => {
        let sent = self.privacy.busy.take().filter(|(b, _)| *b == p).map(|(_, v)| v);
        // what the account now holds wins; a flip made while the write was out still waits its turn
        for q in ALL {
          if let Some(v) = read.0[q.at()]
            && (q == p || self.privacy.want[q.at()].is_none())
          {
            self.privacy.held.0[q.at()] = Some(v);
          }
        }
        if self.privacy.want[p.at()] == sent {
          self.privacy.want[p.at()] = None;
        }
        self.privacy_flush();
      }
      Err(why) => {
        // a failed write puts its switch back; a failed read says the switches could not be read
        match self.privacy.busy.take() {
          Some((p, _)) => {
            self.privacy.want[p.at()] = None;
            self.privacy.msg = t("settings.fe.failed_save");
            self.privacy_flush();
          }
          None => {
            self.privacy.asked = false;
            self.privacy.failed = true;
            self.privacy.msg = t("app.privacy.unread");
          }
        }
        if why == Fail::Auth {
          self.privacy.msg = t("app.login_first_ctrl_l");
        }
        if self.screen.is_none() {
          let words = self.privacy.msg;
          self.say(words);
        }
      }
    }
    self.wake();
  }
}
