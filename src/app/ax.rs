// the app's side of the screen reader: new lines go to the window that shows them, one announcement a window at a
// time, and the window's tree is handed over when what it shows changed. all of it is skipped, line for line, while no
// reader is connected: a window's `ax.on` is only true between a reader asking and leaving
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use accesskit::{Action, ActionRequest};

use super::App;
use crate::a11y::announce::Kind as Said;
use crate::a11y::tree::{self, Snapshot, Target};
use crate::model::message::flag;
use crate::model::tabs::Kind;
use crate::util::time::now_ms;

// which window a line or a tree is for: the main one, or the pop at this place
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Where {
  Main,
  Pop(usize),
}

impl App {
  pub(super) fn on_access(&mut self, ev: accesskit_winit::Event) {
    use accesskit_winit::WindowEvent as W;
    let id = ev.window_id;
    match ev.window_event {
      W::InitialTreeRequested => {
        if let Some(v) = self.where_of(id).and_then(|w| self.ax_win(w)) {
          v.connected(true);
        }
        self.ax_seed();
        self.ax_push(true);
      }
      W::AccessibilityDeactivated => {
        if let Some(v) = self.where_of(id).and_then(|w| self.ax_win(w)) {
          v.connected(false);
        }
      }
      W::ActionRequested(req) => self.ax_action(id, &req),
    }
  }

  // the reader asked for something: take its focus to a line or the box, or open a tab
  fn ax_action(&mut self, id: winit::window::WindowId, req: &ActionRequest) {
    let Some(target) = tree::target(req.target_node) else { return };
    let w = self.where_of(id);
    match (req.action, target) {
      (Action::Focus | Action::Click, Target::Tab(n)) if w == Some(Where::Main) => {
        if let Some(i) = (0..self.tabs.len()).filter(|&i| self.visible(i)).nth(n) {
          self.select(i);
        }
      }
      (Action::Focus, t) => {
        if let Some(v) = w.and_then(|w| self.ax_win(w)) {
          v.focus = Some(t);
          v.sig = 0;
        }
      }
      _ => {}
    }
    self.wake();
  }

  fn ax_on(&self) -> bool {
    self.voice.on || self.pops.iter().any(|p| p.other.as_ref().is_some_and(|w| w.voice.on))
  }

  // the window with this handle, as the main one or a pop's place
  fn where_of(&self, id: winit::window::WindowId) -> Option<Where> {
    if self.gfx.as_ref().is_some_and(|g| g.window.id() == id) {
      return Some(Where::Main);
    }
    self.pops.iter().position(|p| p.id == Some(id)).map(Where::Pop)
  }

  // what window `w` says to a reader (outside a swap, every pop's own set is the one it holds)
  pub(super) fn ax_win(&mut self, w: Where) -> Option<&mut crate::a11y::win::Voice> {
    match w {
      Where::Main => Some(&mut self.voice),
      Where::Pop(i) => self.pops.get_mut(i)?.other.as_mut().map(|win| &mut win.voice),
    }
  }

  fn ax_adapter(&mut self, w: Where) -> Option<&mut crate::a11y::win::Access> {
    match w {
      Where::Main => self.gfx.as_mut(),
      Where::Pop(i) => self.pops.get_mut(i)?.other.as_mut()?.gfx.as_mut(),
    }
    .map(|g| &mut g.ax)
  }

  // a reader just connected: what is already there is not news
  pub(super) fn ax_seed(&mut self) {
    self.ax_seen.clear();
    for t in &mut self.tabs {
      let n = t.chat().newest();
      self.ax_seen.insert(t.uid, n);
    }
  }

  // when the next waiting announcement may be said
  pub(super) fn ax_due(&self) -> Option<Instant> {
    if !self.ax_on() {
      return None;
    }
    let now = now_ms();
    let pops = self.pops.iter().filter_map(|p| p.other.as_ref()).map(|w| &w.voice);
    std::iter::once(&self.voice)
      .chain(pops)
      .filter_map(|v| v.announcer.due(now))
      .min()
      .map(|ms| Instant::now() + Duration::from_millis(ms as u64))
  }

  pub(super) fn ax_tick(&mut self) {
    if !self.ax_on() || self.in_pop() {
      return;
    }
    self.ax_hear();
    self.ax_push(false);
  }

  // new lines in any tab: each goes to the window that has its tab, said or left, by the setting
  pub(super) fn ax_hear(&mut self) {
    let (now, mode) = (now_ms(), self.set.sr_announce);
    let mut heard: Vec<(Where, Said, i64, String, String)> = Vec::new();
    for i in 0..self.tabs.len() {
      let (uid, kind) = (self.tabs[i].uid, self.tabs[i].kind);
      let newest = self.tabs[i].chat().newest();
      let seen = *self.ax_seen.entry(uid).or_insert(newest);
      self.ax_seen.insert(uid, newest);
      if newest <= seen || kind == Kind::Mentions {
        continue;
      }
      let pop = self.pops.iter().position(|p| p.uid == uid);
      let (w, shown) = match pop {
        Some(p) => (Where::Pop(p), true),
        None => (Where::Main, i == self.active),
      };
      for (seq, m) in self.tabs[i].chat().tail(tree::ROWS) {
        let skip = m.flags & (flag::HISTORY | flag::OWN | flag::DELETED | flag::CLEARED | flag::STATUS) != 0;
        if seq <= seen || skip {
          continue;
        }
        let said = m.kind.said();
        let k = match (kind, m.flags & flag::ALERT != 0) {
          (Kind::Whispers, _) => Said::Whisper,
          (_, true) => Said::Mention,
          _ => Said::Line,
        };
        if k == Said::Line && !shown {
          continue;
        }
        let who = if said { m.nick.to_string() } else { String::new() };
        let body = tree::say(m.system.as_deref(), "", &m.body, false);
        heard.push((w, k, m.ts, who, body));
      }
    }
    for (w, k, ts, who, body) in heard {
      if let Some(v) = self.ax_win(w) {
        v.announcer.offer(mode, now, ts, k, &who, &body);
      }
    }
    for w in self.ax_wheres() {
      if let Some(v) = self.ax_win(w) {
        if mode == crate::model::settings::SrAnnounce::Off {
          v.announcer.clear();
        } else if let Some(said) = v.announcer.take(now) {
          v.said = said;
          v.sig = 0;
        }
      }
    }
  }

  fn ax_wheres(&self) -> Vec<Where> {
    std::iter::once(Where::Main).chain((0..self.pops.len()).map(Where::Pop)).collect()
  }

  // every connected window's tree, when it changed (or `force`)
  pub(super) fn ax_push(&mut self, force: bool) {
    for w in self.ax_wheres() {
      if !self.ax_win(w).is_some_and(|v| v.on) {
        continue;
      }
      let Some((snap, sig)) = self.ax_snapshot(w) else { continue };
      let Some(v) = self.ax_win(w) else { continue };
      if !force && sig == v.sig {
        continue;
      }
      v.sig = sig;
      if let Some(ax) = self.ax_adapter(w) {
        ax.push(&snap);
      }
    }
  }

  // what window `w` shows, as the reader gets it, and a short signature of it
  pub(super) fn ax_snapshot(&mut self, w: Where) -> Option<(Snapshot, u64)> {
    let (at, typed) = match w {
      Where::Main => (self.active, self.line.text.to_string()),
      Where::Pop(p) => {
        let uid = self.pops.get(p)?.uid;
        let win = self.pops[p].other.as_ref()?;
        (self.tabs.iter().position(|t| t.uid == uid)?, win.line.text.to_string())
      }
    };
    let names: Vec<(String, bool)> = match w {
      Where::Main => (0..self.tabs.len())
        .filter(|&i| self.visible(i))
        .map(|i| {
          let t = &self.tabs[i];
          (if t.kind == Kind::Chat { t.name.to_string() } else { t.kind.label().to_string() }, i == at)
        })
        .collect(),
      Where::Pop(_) => Vec::new(),
    };
    let t = &mut self.tabs[at];
    let title = if t.kind == Kind::Chat { t.name.to_string() } else { t.kind.label().to_string() };
    let rows: Vec<(i64, String)> = t
      .chat()
      .tail(tree::ROWS)
      .filter(|(_, m)| m.flags & (flag::DELETED | flag::CLEARED) == 0)
      .map(|(seq, m)| (seq, tree::say(m.system.as_deref(), &m.nick, &m.body, m.kind.said())))
      .collect();
    let newest = t.chat().newest();
    let focus = match w {
      Where::Main => self.voice.focus,
      Where::Pop(p) => self.pops.get(p)?.other.as_ref()?.voice.focus,
    };
    let said = self.ax_win(w).map(|v| v.said.clone()).unwrap_or_default();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&title, newest, rows.len(), &typed, &said, &names, focus).hash(&mut h);
    let snap = Snapshot {
      title: format!("{title} · heatsync"),
      tabs: names,
      log: title,
      rows,
      box_label: crate::i18n::t("app.input.lead").to_owned(),
      typed,
      said,
      focus,
    };
    Some((snap, h.finish()))
  }
}
