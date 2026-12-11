// your settings follow your heatsync account, like the ext's: what the account says is applied the way
// flipping the switch would, and what you change here goes out (model/sync.rs holds the rules)
use std::time::{Duration, Instant};

use super::App;
use crate::model::filter;
use crate::model::schema::Ctl;
use crate::model::settings::PingSound;
use crate::model::sync::{self, Inbound};
use crate::net::Cmd;
use crate::net::hs_ws::Cmd as HsCmd;
use crate::net::social;
use crate::util::time::now_ms;

// a fetch just made already holds what a second one would
const FETCH_GAP: Duration = Duration::from_secs(2);

impl App {
  // ask the account for its settings (at login, and each time the heatsync socket signs in)
  pub(super) fn ui_state_fetch(&mut self) {
    let now = Instant::now();
    if self.me.is_none() || self.ui_get_at.is_some_and(|t| now.duration_since(t) < FETCH_GAP) {
      return;
    }
    self.ui_get_at = Some(now);
    self.net.send(Cmd::Social(social::Cmd::UiStateGet));
    self.net.send(Cmd::Social(social::Cmd::ContentGet));
  }

  // the account's values: the same apply a flip in the settings screen does, saved, never sent back
  pub(super) fn on_ui_state(&mut self, st: Inbound) {
    let moved = self.acct.inbound(&st, &mut self.set, now_ms());
    self.on_texts(&st);
    if self.prof && self.acct.ignored > 0 {
      eprintln!("ui-state: {} values ignored", self.acct.ignored);
    }
    if moved.is_empty() {
      return;
    }
    let mut fx = Vec::new();
    for d in moved {
      match d.ctl {
        Ctl::Side => self.relayout_body(),
        Ctl::Counter => self.bar_dirty = true,
        _ => {}
      }
      // the mention sound is not played back when the account changes it (the ext's sync is silent too)
      if !fx.contains(&d.fx) && d.fx != crate::model::schema::Fx::Ping {
        fx.push(d.fx);
      }
    }
    for f in fx {
      self.applied(f);
    }
    self.set.save();
    self.input_dirty = true;
    self.bar_dirty = true;
    self.wake();
  }

  // the account's free-text settings (filter rules, ban reasons, the people whose paint you hid). the first word from the account about
  // one that says nothing, while we hold some, is not a delete: ours goes up instead
  fn on_texts(&mut self, st: &Inbound) {
    let now = now_ms();
    let mut changed = false;
    for (key, value, first) in self.acct.text_inbound(st, now) {
      let blank = |t: &str| matches!(t.trim(), "" | "[]");
      let mine = match key {
        sync::PAINTS => self.res.cosmetics.hidden.to_json(),
        sync::THEME => self.set.theme_wire(),
        sync::MENTION_NAME => self.set.ping_name(),
        _ => filter::with(|f| match key {
          sync::REASONS => f.reasons_text(),
          _ => f.rules().json(),
        }),
      };
      if first && blank(&value) && !blank(&mine) {
        self.acct.text_queue(key, mine, now);
        continue;
      }
      if key == sync::PAINTS {
        if !self.paints_in(&value) {
          self.acct.ignored += 1;
        }
        continue;
      }
      if key == sync::MENTION_NAME {
        self.ping_name_in(&value);
        continue;
      }
      if key == sync::THEME {
        if !self.theme_in(&value) {
          self.acct.ignored += 1;
        }
        continue;
      }
      let ok = filter::edit(|f| match key {
        sync::REASONS => f.set_reasons_text(&value),
        _ => f.set_rules_text(&value),
      });
      if ok {
        changed = true;
        // rules folded here from old words that the account does not hold yet go up with the next patch
        if key == sync::RULES && first && filter::edit(|f| f.keep_old_rules_of(&mine)) {
          self.acct.text_queue(key, filter::with(|f| f.rules().json()), now);
        }
      } else {
        self.acct.ignored += 1;
      }
    }
    if changed {
      self.saved();
    }
  }

  // the account's word for the mention sound file's name. empty, after it held one, means the file was taken away
  // elsewhere: ours goes too, as the ext's does on the same word. any name leaves our file alone (the bytes never sync)
  fn ping_name_in(&mut self, name: &str) {
    if !name.trim().is_empty() || self.set.ping_file.is_empty() {
      return;
    }
    self.set.ping_file.set("");
    if self.set.ping_sound == PingSound::Custom {
      self.set.ping_sound = PingSound::Ping;
    }
    self.set.save();
  }

  // a sound file was picked or taken off here: its name goes to the account with the next patch
  pub(super) fn ping_name_edited(&mut self) {
    let name = self.set.ping_name();
    if self.me.is_some() && self.acct.text_synced(sync::MENTION_NAME) != Some(name.as_str()) {
      self.acct.text_queue(sync::MENTION_NAME, name, now_ms());
    }
  }

  // the account's list of hidden paints replaced ours: saved, and the names drawn again. false = not a list
  fn paints_in(&mut self, text: &str) -> bool {
    let Some(h) = crate::cosmetics::hidden::Hidden::from_json(text) else { return false };
    if h != self.res.cosmetics.hidden {
      self.res.cosmetics.hidden = h;
      self.res.cosmetics.hidden.save();
      self.relayout_where(None);
    }
    true
  }

  // you hid or showed someone's paint: the list goes to the account with the next patch
  pub(super) fn paints_edited(&mut self) {
    if self.me.is_some() {
      self.acct.text_queue(sync::PAINTS, self.res.cosmetics.hidden.to_json(), now_ms());
    }
  }

  // you edited the patterns or the rules: they go to the account with the next patch
  pub(super) fn texts_edited(&mut self) {
    if self.me.is_none() {
      return;
    }
    let now = now_ms();
    let (rules, reasons) = filter::with(|f| (f.rules().json(), f.reasons_text()));
    self.acct.text_queue(sync::REASONS, reasons, now);
    self.acct.text_queue(sync::RULES, rules, now);
  }

  // every wake: send what you changed (once the heatsync socket is signed in), ask again after a write
  // the server never echoed
  pub(super) fn ui_state_tick(&mut self) {
    let now = now_ms();
    if self.acct.stale(now) {
      self.ui_state_fetch();
    }
    let ready = self.me.is_some() && self.hs_authed;
    if let Some(patch) = self.acct.outbound(&self.set, now, ready) {
      self.net.send(Cmd::Hs(HsCmd::UiSync(patch)));
    }
  }

  // the window is closing: a change still inside its 100ms wait goes up now, so the account's older copy
  // does not come back over it at the next start. true = something was sent
  pub(super) fn ui_state_flush(&mut self) -> bool {
    let ready = self.me.is_some() && self.hs_authed;
    let Some(patch) = self.acct.outbound_now(&self.set, now_ms(), ready) else { return false };
    self.net.send(Cmd::Hs(HsCmd::UiSync(patch)));
    true
  }

  pub(super) fn ui_state_due(&self, now: Instant) -> Option<Instant> {
    self.acct.due().map(|t| now + Duration::from_millis((t - now_ms()).max(0) as u64))
  }
}
