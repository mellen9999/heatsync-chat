// the edit form's rows under the fields, as the ext's edit panel has them (channel-mgmt.js makePlatformFilterRow,
// makeSendTargetsRow, makeMoveRow, makePingMuteRow, makeSubLinksRow): label, then controls that act at once while the
// form stays open. the go-live toast row is the bell here: the ext's picks live on the site account, this app's on
// this device (the streamer tools that used to be buttons here are commands: /status /predictions /summary /announce
// /poll /prediction, and alt-o for a window of its own)
use super::App;
use super::platforms::ALL;
use crate::i18n::{f, t};
use crate::model::chan::{Ctl, CtlItem, CtlRow, Stop};
use crate::model::message::Platform;
use crate::model::platfilter::bit;
use crate::model::settings::Side;
use crate::model::video;

impl App {
  // the rows under the fields, as the ext's edit panel has them: show and send to (a letter per platform, bright when
  // on) for a tab that merges platforms, move, mute, and a subscribe link per platform. each acts at once
  pub(super) fn form_ctls(&self, i: usize) -> Vec<CtlRow> {
    let Some(tab) = self.tabs.get(i) else { return Vec::new() };
    let mut rows = Vec::new();
    let plats: Vec<Platform> = ALL.into_iter().filter(|p| tab.sources.iter().any(|s| s.0 == *p)).collect();
    let letter = |p: Platform, on: bool| {
      let l = p.name()[..1].to_owned();
      if on { l.to_uppercase() } else { l }
    };
    let toggles = |ctl: fn(Platform) -> Ctl, on: &dyn Fn(Platform) -> bool| -> Vec<CtlItem> {
      plats.iter().map(|&p| CtlItem { ctl: ctl(p), text: letter(p, on(p)), on: on(p) }).collect()
    };
    if plats.len() > 1 {
      let hides = self.tab_hides(i);
      let items = toggles(Ctl::Show, &|p| hides & bit(p) == 0);
      rows.push(CtlRow { label: t("ui.form.show").into(), items });
      // a tab that reads several channels of a platform chooses its send channels on the strip above the box
      if tab.sources.len() == plats.len() {
        let on = tab.send.resolve(&tab.linked(), &self.unable(), &tab.live_legs(&self.live), None);
        let items = toggles(Ctl::Send, &|p| {
          tab.sources.iter().position(|s| s.0 == p).is_some_and(|k| on.iter().any(|l| l == tab.leg_id(k)))
        });
        rows.push(CtlRow { label: t("ui.form.send_to").into(), items });
      }
    }
    // moving, named for where the strip really runs; a channel at an end has nowhere to go that way
    let column = matches!(self.set.tab_side, Side::Left | Side::Right);
    let (before, after) = if column {
      (t("app.tabs.move_up"), t("app.tabs.move_down"))
    } else {
      (t("app.tabs.move_left"), t("app.tabs.move_right"))
    };
    let items: Vec<CtlItem> = [(false, before), (true, after)]
      .into_iter()
      .filter(|(down, _)| self.carry_target(i, *down).is_some())
      .map(|(down, label)| CtlItem { ctl: Ctl::Move(down), text: label.into(), on: false })
      .collect();
    if !items.is_empty() {
      rows.push(CtlRow { label: t("ui.form.move").into(), items });
    }
    // the bell is this app's go-live toast: default follows the settings switch, on tells you always, off never
    rows.push(CtlRow {
      label: t("ui.form.golive").into(),
      items: vec![CtlItem { ctl: Ctl::Bell, text: self.tab_bell(i).label().into(), on: false }],
    });
    let muted = self.tab_muted(i);
    let word = t(if muted { "ui.form.on" } else { "ui.form.off" });
    rows.push(CtlRow {
      label: t("ui.form.mute").into(),
      items: vec![CtlItem { ctl: Ctl::Mute, text: word.into(), on: false }],
    });
    let subs: Vec<CtlItem> = plats
      .iter()
      .filter(|&&p| tab.sources.iter().any(|s| s.0 == p && video::sub_page(p, &s.1).is_some()))
      .map(|&p| CtlItem { ctl: Ctl::Sub(p), text: f("ui.form.sub", &[("platform", p.name())]), on: false })
      .collect();
    if !subs.is_empty() {
      rows.push(CtlRow { label: String::new(), items: subs });
    }
    rows
  }

  // press control `n` (counted across the rows) of the open edit form: it acts on the tab being edited and the form
  // stays open, its rows redrawn from what is now true
  pub(super) fn form_ctl(&mut self, n: usize) {
    let Some(ctl) = self.form.as_ref().and_then(|f| f.ctl(n)).map(|c| c.ctl) else { return };
    let Some(tab) = self.form_tab() else { return };
    match ctl {
      Ctl::Show(p) => self.toggle_plat(tab, p),
      Ctl::Send(p) => {
        if let Some(k) = self.tabs[tab].sources.iter().position(|s| s.0 == p) {
          self.toggle_leg_of(tab, k);
        }
      }
      Ctl::Move(down) => {
        self.carry_tab(tab, down);
      }
      Ctl::Bell => self.cycle_tab_bell(tab),
      Ctl::Mute => self.toggle_tab_mute(tab),
      Ctl::Sub(p) => {
        let url = self.tabs[tab].sources.iter().find(|s| s.0 == p).and_then(|s| video::sub_page(p, &s.1));
        if let Some(u) = url {
          self.open_link(&u);
        }
      }
    }
    // the tab may have moved in the list: its rows are read again from where it is now. focus stays on the same
    // control when it is still there (a move button at an end goes), else on the first field
    if let Some(at) = self.form_tab() {
      let rows = self.form_ctls(at);
      if let Some(f) = &mut self.form {
        f.ctls = rows;
        let keep = (0..f.ctl_count()).find(|&i| f.ctl(i).is_some_and(|c| c.ctl == ctl));
        f.go(keep.map_or(Stop::Field(0), Stop::Ctl));
      }
    }
    self.wake();
  }
}
