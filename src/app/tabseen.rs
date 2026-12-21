// a channel tab's read time follows your account like the extension's (tabSeenAt): opening a channel tab tells
// the account (POST /api/user/tab-seen, under the tab's id in your synced list), and a read on another client
// (ws `tabseen:update`, or the account's own record asked after sign-in) clears the tab's dot here when it was at
// or after the newest thing that lit it. only tabs your synced list has an id for; signed out nothing is told or
// heard
use super::tabs::spec_of;
use super::{App, Tab};
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::social;
use crate::store;
use crate::util::time::now_ms;

// the same tab told again inside this is one tell: a flick through tabs is not a read of each
const GAP_MS: i64 = 2_000;

fn channel(t: &Tab) -> bool {
  t.kind == Kind::Chat && !t.sources.is_empty() && !t.temp
}

impl App {
  // a channel tab came up: the account hears it was read
  pub(super) fn tab_read(&mut self, i: usize) {
    if self.me.is_none() || store::tabs_pinned() {
      return;
    }
    let Some(t) = self.tabs.get(i).filter(|t| channel(t)) else { return };
    let Some(id) = self.tabsync.id_of(&spec_of(t)) else { return };
    let now = now_ms();
    if self.tab_told.as_ref().is_some_and(|(last, at)| *last == id && now - at < GAP_MS) {
      return;
    }
    self.tab_told = Some((id.clone(), now));
    self.net.send(Cmd::Social(social::Cmd::TabSeen { tab: id, at: now }));
  }

  // the account says tab `id` was read at `at`
  pub(super) fn on_tab_seen(&mut self, id: &str, at: i64) {
    if self.me.is_none() {
      return;
    }
    let Some(want) = self.tabsync.spec_of(id) else { return };
    let Some(i) = self.tabs.iter().position(|t| channel(t) && spec_of(t) == want) else { return };
    let t = &mut self.tabs[i];
    if (t.unread || t.event) && at >= t.unread_at {
      t.unread = false;
      t.event = false;
      self.bar_dirty = true;
      self.wake();
    }
  }
}
