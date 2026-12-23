// ctrl-k: the site's search box (ctrl+k there). type a name; channels, people, posts, emotes and chat logs come back
// ranked by the server (model/omni.rs reads them) and enter opens the top hit, or the picked row, on heatsync.org.
// read with no login: signed out it works the same. keys: arrows move from the box; tab leaves it for the list (j k g G
// move, / i or tab come back); enter opens; esc closes. the box asks 300ms after the last keystroke, one answer at a
// time (an answer for words already changed is dropped by its number)
use std::time::{Duration, Instant};

use winit::keyboard::{Key, NamedKey};

use super::App;
use super::screen::{Page, Target};
use crate::i18n::{f, t};
use crate::model::browse;
use crate::model::omni::{self, Group, Row};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use crate::ui::theme;
use crate::util::time::now_ms;

const REST: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct Omni {
  // the number of the ask out now: an answer with another number is for words already changed
  id: u32,
  groups: Vec<Group>,
  // the groups' rows in order: what a pick names
  pub(super) rows: Vec<Row>,
  busy: bool,
  // the status that said why not (0 = no answer, 1 = an answer with no groups in it)
  err: Option<u16>,
  // the words as last typed / as last asked
  want: String,
  asked: String,
  due: Option<Instant>,
  // when a first g was pressed (ms)
  armed_g: i64,
}

fn group_label(kind: &str) -> &'static str {
  match kind {
    "channels" => t("app.omni.g_channels"),
    "profiles" => t("app.omni.g_profiles"),
    "posts" => t("app.omni.g_posts"),
    "emotes" => t("app.omni.g_emotes"),
    _ => t("app.omni.g_logs"),
  }
}

// 1234 -> "1,234"
fn thousands(n: u64) -> String {
  let s = n.to_string();
  let mut out = String::new();
  for (i, c) in s.chars().enumerate() {
    if i > 0 && (s.len() - i).is_multiple_of(3) {
      out.push(',');
    }
    out.push(c);
  }
  out
}

// the dim words after a row's name
fn meta(r: &Row) -> String {
  match r.kind {
    "channels" if r.live => {
      format!("{} · {}", t("app.omni.live"), f("app.omni.watching", &[("n", &thousands(r.viewers))]))
    }
    "channels" if !r.ago.is_empty() => f("app.omni.active", &[("n", &r.ago)]),
    "channels" => t("app.omni.archived").into(),
    "emotes" if r.uses > 0 => f("app.omni.uses", &[("n", &thousands(r.uses))]),
    "emotes" => String::new(),
    "profiles" => r.sub.clone(),
    _ => r.line.clone(),
  }
}

impl Omni {
  fn note(&self) -> &'static str {
    if self.busy || self.due.is_some() {
      t("app.omni.searching")
    } else if self.err.is_some() {
      t("app.omni.failed")
    } else if self.asked.is_empty() {
      ""
    } else {
      t("app.omni.none")
    }
  }

  fn lines(&self) -> (Vec<L>, Vec<Target>) {
    let (mut lines, mut marks) = (Vec::new(), Vec::new());
    let dim = |a: String| L::Tint { a, b: String::new(), ink: theme::dim() };
    if self.groups.is_empty() || self.err.is_some() {
      let note = self.note();
      if !note.is_empty() {
        lines.push(dim(note.into()));
        marks.push(Target::None);
      }
    }
    let mut i = 0;
    for g in &self.groups {
      let degraded = if g.degraded { format!(" · {}", t("app.omni.degraded")) } else { String::new() };
      lines.push(L::Head(format!("{}{degraded}", group_label(g.kind))));
      marks.push(Target::None);
      if g.rows.is_empty() {
        let words = if g.hint.is_empty() { t("app.omni.group_failed").to_owned() } else { g.hint.clone() };
        lines.push(dim(words));
        marks.push(Target::None);
      }
      for r in &g.rows {
        let mark = match r.plat {
          "" => "",
          p => &p[..1],
        };
        let a = if mark.is_empty() { r.name.clone() } else { format!("{mark} {}", r.name) };
        lines.push(L::Row { a, b: meta(r), pill: None });
        marks.push(Target::Omni(i));
        i += 1;
      }
    }
    (lines, marks)
  }

  pub(super) fn title(&self) -> &'static str {
    t("app.omni.title")
  }

  pub(super) fn due(&self) -> Option<Instant> {
    self.due
  }
}

fn key_name<'a>(key: &'a Key<&'a str>) -> &'a str {
  match key {
    Key::Named(NamedKey::ArrowDown) => "ArrowDown",
    Key::Named(NamedKey::ArrowUp) => "ArrowUp",
    Key::Named(NamedKey::Enter) => "Enter",
    Key::Named(NamedKey::Tab) => "Tab",
    Key::Named(NamedKey::Escape) => "Escape",
    Key::Character(c) => c,
    _ => "",
  }
}

impl App {
  // ctrl-k: open the box, ready to type
  pub(super) fn omni_open(&mut self) {
    if !self.screen_is(Page::Omni) {
      self.omni = Omni::default();
      self.open_screen(Page::Omni);
    }
    if let Some(s) = self.screen.as_mut() {
      s.typing = true;
    }
    self.screen_changed();
  }

  // the box's words changed (or the screen opened): ask after a rest, or clear the list for an empty box
  fn omni_changed(&mut self) {
    let Some(s) = self.screen.as_ref() else { return };
    let q = browse::query(&s.q.text).unwrap_or_default();
    if q == self.omni.want {
      return;
    }
    self.omni.want = q.clone();
    self.omni.id = self.omni.id.wrapping_add(1);
    self.omni.err = None;
    self.omni.busy = false;
    if q.is_empty() {
      self.omni.due = None;
      self.omni.asked.clear();
      self.omni.groups.clear();
      self.omni.rows.clear();
    } else {
      self.omni.due = Some(Instant::now() + REST);
    }
    self.omni_refresh();
  }

  pub(super) fn omni_tick(&mut self, now: Instant) {
    if self.omni.due.is_none_or(|t| t > now) {
      return;
    }
    self.omni.due = None;
    let q = self.omni.want.clone();
    if q.is_empty() || !self.screen_is(Page::Omni) {
      return;
    }
    self.omni.asked = q.clone();
    self.omni.busy = true;
    self.net.send(Cmd::Social(social::Cmd::Omni { id: self.omni.id, q }));
    self.omni_refresh();
  }

  pub(super) fn on_omni(&mut self, id: u32, res: Result<Vec<Group>, u16>) {
    if id != self.omni.id {
      return;
    }
    self.omni.busy = false;
    match res {
      Ok(groups) => {
        self.omni.rows = groups.iter().flat_map(|g| g.rows.iter().cloned()).collect();
        (self.omni.groups, self.omni.err) = (groups, None);
      }
      Err(status) => (self.omni.groups, self.omni.rows, self.omni.err) = (Vec::new(), Vec::new(), Some(status)),
    }
    self.omni_refresh();
    self.wake();
  }

  // the screen's lines, read fresh; the pick goes back to the top hit
  fn omni_refresh(&mut self) {
    if !self.screen_is(Page::Omni) {
      return;
    }
    let (lines, marks) = self.omni.lines();
    if let Some(s) = &mut self.screen {
      (s.shown, s.marks) = (lines, marks);
      s.st.at = 0;
      let (l, _) = s.lines(&self.set);
      s.st.settle(&l);
    }
    self.screen_changed();
  }

  // a key on the search screen. true = taken
  pub(super) fn omni_key(&mut self, key: &Key<&str>, text: Option<&str>) -> bool {
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    // ctrl-k (cmd-k on a mac) again: nothing more to open
    if (ctrl || self.mods.super_key()) && *key == Key::Character("k") {
      return true;
    }
    let accepts = self.ime.accepts_key_text();
    let Some(s) = self.screen.as_mut() else { return false };
    let at = match s.target() {
      Some(Target::Omni(i)) => i as i32,
      _ => -1,
    };
    let st = omni::St {
      n: self.omni.rows.len(),
      at,
      field: s.typing,
      armed_g: self.omni.armed_g,
      q: !s.q.text.trim().is_empty(),
    };
    let out = omni::key(st, if ctrl || alt { "" } else { key_name(key) }, now_ms(), false);
    if out.close {
      self.close_screen();
      return true;
    }
    if out.clear {
      s.q.set_text(String::new());
      s.q.home();
      self.omni_changed();
      return true;
    }
    if out.took {
      self.omni.armed_g = out.armed_g;
      s.typing = out.field;
      if let Some(line) = s.marks.iter().position(|t| matches!(t, Target::Omni(i) if *i as i32 == out.at)) {
        s.st.at = line;
      }
      if out.open >= 0 {
        self.omni_pick(out.open as usize);
      }
      return true;
    }
    if !s.typing {
      return false;
    }
    let before = s.q.text.clone();
    if !super::tabs::edit_line(&mut s.q, key, ctrl) {
      match (key, text.filter(|_| accepts)) {
        (Key::Character(_) | Key::Named(NamedKey::Space), Some(t)) if !ctrl && !alt => s.q.insert(t),
        _ => return true,
      }
    }
    if s.q.text != before {
      self.omni_changed();
    }
    true
  }

  // enter or a click on a row: its page on heatsync.org
  pub(super) fn omni_pick(&mut self, i: usize) {
    let Some(url) = self.omni.rows.get(i).map(|r| r.url.clone()).filter(|u| !u.is_empty()) else { return };
    self.close_screen();
    self.open_link(&url);
  }
}
