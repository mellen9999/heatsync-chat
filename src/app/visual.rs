// visual mode (ext row-vim.js `v`), inside the picked-line keys: j k g G stretch it, o swaps its ends, y copies the
// lines, a their permalinks, m mutes their authors, b bookmarks the feed posts among them, esc or v leaves.
// the stretch itself is the view's (`chat_view/visual.rs`); this is what each key does with it. bulk mod
// actions are not here: a delete / timeout / ban on a range is a footgun (same call as the ext and the site)
use super::App;
use crate::i18n::{f, t};
use crate::model::filter;
use crate::model::message::Platform;
use crate::net::{Cmd, social};
use crate::util::time::now_ms;
use winit::keyboard::{Key, NamedKey};

impl App {
  // `v` on a picked line: start a stretch there; false with no line picked
  pub(super) fn visual_begin(&mut self) -> bool {
    if !self.view().is_some_and(|v| v.visual_start()) {
      return false;
    }
    // the keys once, as a dim line (a line a keystroke would fill the chat with them)
    self.say(f("app.visual.status", &[("n", "1")]));
    self.wake();
    true
  }

  // a key while visual mode is on: true = it was ours. a chord (ctrl, alt) is not, a stray letter is swallowed
  pub(super) fn visual_key(&mut self, key: &Key<&str>) -> bool {
    if self.mods.control_key() || self.mods.alt_key() {
      return false;
    }
    let h = self.chat_area().h;
    let digit = match key {
      Key::Character(c) if c.len() == 1 => c.chars().next().and_then(|c| c.to_digit(10)),
      _ => None,
    };
    if let Some(d) = digit
      && self.view().is_some_and(|v| v.visual_digit(d))
    {
      return true;
    }
    let res = &mut self.res;
    let Some(tab) = self.tabs.get_mut(self.active) else { return false };
    let v = &mut tab.view;
    match key {
      Key::Named(NamedKey::Escape) | Key::Character("v") => v.visual_end(),
      Key::Character("j") | Key::Named(NamedKey::ArrowDown) => {
        let n = v.visual_take();
        v.select_move(n, res, h)
      }
      Key::Character("k") | Key::Named(NamedKey::ArrowUp) => {
        let n = v.visual_take();
        v.select_move(-n, res, h)
      }
      Key::Character("g") | Key::Named(NamedKey::Home) => v.select_edge(true, res, h),
      Key::Character("G") | Key::Named(NamedKey::End) => v.select_edge(false, res, h),
      Key::Character("o") => v.visual_swap(res, h),
      Key::Character("y") => return self.visual_copy(),
      Key::Character("a") => return self.visual_links(),
      Key::Character("m") => return self.visual_mute(),
      Key::Character("b") => return self.visual_bookmark(),
      _ => return true,
    }
    self.wake();
    true
  }

  // leave visual mode and say what came of it
  fn visual_done(&mut self, said: String) -> bool {
    if let Some(v) = self.view() {
      v.visual_end();
    }
    if !said.is_empty() {
      self.say(said);
    }
    self.wake();
    true
  }

  fn visual_copy(&mut self) -> bool {
    let res = &mut self.res;
    let text = self.tabs.get_mut(self.active).and_then(|t| t.view.pick_text(res));
    let n = self.view().map_or(0, |v| v.visual_lines().len());
    match text {
      Some(text) => {
        self.copy(
          &text,
          if n > 1 { f("app.visual.copied_n", &[("n", &n.to_string())]) } else { t("app.clip.message_copied").into() },
        );
        self.visual_done(String::new())
      }
      None => self.visual_done(t("app.visual.nothing").into()),
    }
  }

  fn visual_links(&mut self) -> bool {
    let links: Vec<String> = match self.tabs.get(self.active) {
      Some(tab) => tab.view.visual_lines().into_iter().filter_map(|m| self.link_of(m)).collect(),
      None => Vec::new(),
    };
    if links.is_empty() {
      return self.visual_done(t("app.visual.no_links").into());
    }
    self.copy(&links.join("\n"), f("app.visual.links_n", &[("n", &links.len().to_string())]));
    self.visual_done(String::new())
  }

  // each author once, never an unmute (like the ext)
  fn visual_mute(&mut self) -> bool {
    let mut who: Vec<(Platform, String)> = Vec::new();
    if let Some(tab) = self.tabs.get(self.active) {
      for m in tab.view.visual_lines() {
        let Some(s) = self.subject_of(m) else { continue };
        let key = filter::ukey(Some(s.platform), &s.login);
        if !who.iter().any(|(p, l)| *p == s.platform && **l == *s.login) && !filter::with(|f| f.muted(&key, now_ms())) {
          who.push((s.platform, s.login.to_string()));
        }
      }
    }
    if who.is_empty() {
      return self.visual_done(t("app.visual.nothing").into());
    }
    for (p, l) in &who {
      self.mute(&filter::ukey(Some(*p), l), Some(now_ms() + filter::DEFAULT_MUTE_MS));
    }
    self.visual_done(f("app.visual.muted", &[("n", &who.len().to_string())]))
  }

  // the feed posts among the lines, bookmarked (a toggle, like the row menu's)
  fn visual_bookmark(&mut self) -> bool {
    let ids: Vec<Box<str>> = match self.tabs.get(self.active) {
      Some(tab) => tab.view.visual_lines().into_iter().filter_map(|m| self.row_post(m)).map(|p| p.id.clone()).collect(),
      None => Vec::new(),
    };
    if ids.is_empty() {
      return self.visual_done(t("app.visual.nothing").into());
    }
    if self.me.is_none() {
      return self.visual_done(super::feed::login_first().into());
    }
    let mut sent = 0;
    for id in ids {
      if let Some(on) = self.feed.marks.begin(&id) {
        self.net.send(Cmd::Social(social::Cmd::Bookmark { id, on }));
        sent += 1;
      }
    }
    self.visual_done(f("app.visual.bookmarked", &[("n", &sent.to_string())]))
  }
}
