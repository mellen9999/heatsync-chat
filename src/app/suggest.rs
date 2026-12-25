// the `:` `@` `/` lists over the message box: kept in step with the text, driven by keys and clicks,
// and drawn with the tab tooltip (whichever is up) over the bottom of the chat
use winit::keyboard::{Key, NamedKey};

mod top;

use super::App;
use crate::model::complete::Complete;
use crate::model::message::Platform;
use crate::model::slash;
use crate::model::suggest::{Kind, Suggest, trigger};
use crate::model::vi::Mode;
use crate::ui::canvas::Rect;
use crate::ui::res::EMOTE_PX;
use crate::ui::suggest::{self as ui, Row};
use crate::ui::theme;

// the open `:` `@` `/` list, the text and cursor it was made for, its rows on screen (index, rect)
#[derive(Default)]
pub(super) struct SuggestUi {
  pub(super) list: Option<Suggest>,
  pub(super) at: (Box<str>, usize),
  pub(super) rows: Vec<(usize, Rect)>,
  // the row the pointer is on (reversed in place of the keyboard's pick until a key moves)
  pub(super) hot: Option<usize>,
  // the `:` list's catalog top-up (top.rs)
  pub(super) top: top::TopUp,
}

impl App {
  // the list for the text as it stands; esc keeps it shut until the text or cursor moves
  pub(super) fn sync_suggest(&mut self) {
    // only while typing in the box itself, and not mid tab-cycle; looked at afresh when that resumes
    if self.prompt.is_some() || self.mode != Mode::Insert || self.complete.is_some() {
      self.sug.list = None;
      self.sug.at.1 = usize::MAX;
      return;
    }
    let (text, cur) = (&self.line.text, self.line.cursor);
    if self.sug.at.1 == cur && *self.sug.at.0 == **text {
      return;
    }
    self.sug.at = (text.as_str().into(), cur);
    self.sug.top.due = None;
    let old = self.sug.list.take();
    let Some((kind, range)) = trigger(text, cur) else {
      // a bare word: its season copies are asked while it is typed
      return self.prewarm_word();
    };
    let colon = (kind == Kind::Emote).then_some(self.set.colon_list);
    let word: Box<str> = text[range.clone()].into();
    let mut items = self.candidates_in(&word, kind == Kind::Command, colon);
    items.truncate(kind.max());
    // the season's own pictures of what the list shows (holiday emotes first); a late one remakes the list
    if kind == Kind::Emote {
      self.ask_variants(&word, items.iter().filter(|p| p.emote).map(|p| p.name.clone()).collect());
      // the catalog's emotes join the end of the list when it lands (or at once, from a kept answer)
      self.top_up_plan(&word, &mut items);
    }
    if items.is_empty() {
      return;
    }
    // the same name stays picked as the list narrows
    let was = old.filter(|o| o.kind == kind).and_then(|o| o.items.get(o.sel).map(|p| p.name.clone()));
    let sel = was.and_then(|n| items.iter().position(|p| p.name == n)).unwrap_or(0);
    self.sug.hot = None;
    self.sug.list = Some(Suggest { kind, range, items, sel });
  }

  // setting `tab_list`: the first tab on a bare word opens the `:` list of emotes for it instead of completing in
  // place (ext tab-list.js). local emotes only; false = none match (or the word is a `:`/`@`/`/` one), so the
  // classic tab, catalog search and all, runs
  pub(super) fn open_tab_list(&mut self, range: std::ops::Range<usize>) -> bool {
    let word = &self.line.text[range.clone()];
    if word.starts_with([':', '@', '/']) {
      return false;
    }
    let mut items = self.candidates(&format!(":{word}"), false);
    items.retain(|p| p.emote);
    items.truncate(Kind::Emote.max());
    if items.is_empty() {
      return false;
    }
    self.sug.at = (self.line.text.as_str().into(), self.line.cursor);
    self.sug.hot = None;
    self.sug.list = Some(Suggest { kind: Kind::Emote, range, items, sel: 0 });
    self.input_dirty = true;
    self.wake();
    true
  }

  // keys an open list takes first. true = handled
  pub(super) fn suggest_key(&mut self, key: &Key<&str>) -> bool {
    let Some(s) = &mut self.sug.list else { return false };
    let plain = !self.mods.shift_key() && !self.mods.control_key();
    match key {
      Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) if plain => s.step(*key == Key::Named(NamedKey::ArrowDown)),
      // shift-tab goes the other way: the one above, the last from the top
      Key::Named(NamedKey::Tab) if self.mods.shift_key() => {
        let n = s.items.len().max(1);
        let sel = (s.sel + n - 1) % n;
        self.suggest_pick(sel);
      }
      // the whole command is typed and needs nothing more: Enter closes the list and falls through to send
      Key::Named(NamedKey::Enter) if whole_command(s, &self.line.text) => {
        self.sug.list = None;
        return false;
      }
      Key::Named(NamedKey::Tab | NamedKey::Enter) => {
        let sel = s.sel;
        self.suggest_pick(sel);
      }
      // with vi on the same press goes on to normal mode
      Key::Named(NamedKey::Escape) => {
        self.sug.list = None;
        if self.set.vi {
          self.input_dirty = true;
          return false;
        }
      }
      _ => return false,
    }
    self.sug.hot = None;
    self.input_dirty = true;
    self.wake();
    true
  }

  // the pointer moved: the row under it reverses (a key takes the pick back)
  pub(super) fn suggest_hover(&mut self) {
    let (x, y) = self.pointer;
    let hot = self.sug.list.as_ref().and_then(|_| self.sug.rows.iter().find(|r| r.1.contains(x, y)).map(|r| r.0));
    if hot != self.sug.hot {
      self.sug.hot = hot;
      self.input_dirty = true;
      self.wake();
    }
  }

  // a pick replaces what was typed; the list stays on as the tab cycle
  fn suggest_pick(&mut self, i: usize) {
    let Some(s) = self.sug.list.take() else { return };
    // the list was made from the line as it was: an edit since (before the next paint) may have taken its words away
    let t = &self.line.text;
    if s.range.end > t.len() || !t.is_char_boundary(s.range.start) || !t.is_char_boundary(s.range.end) {
      return;
    }
    self.line.checkpoint(false);
    self.complete = Some(Complete {
      start: s.range.start,
      end: s.range.end,
      matches: s.items,
      typed: "".into(),
      at: i,
      chipped: None,
      passed: None,
      remote: None,
    });
    self.show_pick();
  }

  // a click on a row picks it. true = the press was the list's
  pub(super) fn suggest_click(&mut self) -> bool {
    let (x, y) = self.pointer;
    let Some(i) = self.sug.list.as_ref().and_then(|_| self.sug.rows.iter().position(|r| r.1.contains(x, y))) else {
      return false;
    };
    let at = self.sug.rows[i].0;
    self.suggest_pick(at);
    true
  }

  // the list, or else the cycle's tooltip, over the bottom of the chat; remembers that it covered it
  pub(super) fn draw_over_input(&mut self) -> Option<Rect> {
    self.sug.rows.clear();
    let tip = self.complete.as_ref().and_then(Complete::tip);
    self.over_input = self.input_h > 0 && (self.sug.list.is_some() || tip.is_some());
    if !self.over_input {
      return None;
    }
    let input = self.input_area();
    let Some(s) = &self.sug.list else {
      return Some(ui::tip(&mut self.canvas, &mut self.res.text, input, &tip?));
    };
    let (kind, sel) = (s.kind, s.sel);
    let names: Vec<Box<str>> = s.items.iter().map(|p| p.shown().into()).collect();
    // each row draws its own candidate's picture: two of one name are two rows
    let pics: Vec<Option<Box<str>>> = s.items.iter().map(|p| p.pic.as_ref().map(|r| r.url.clone())).collect();
    let marks: Vec<Option<char>> = s.items.iter().map(|p| p.mark).collect();
    let platform = self.target().map_or(Platform::Twitch, |t| t.0);
    let cmds = if kind == Kind::Command { slash::all() } else { Vec::new() };
    let own: Vec<(String, String)> = if kind == Kind::Command {
      self.ucmds.iter().map(|(n, e)| (format!("/{n}"), e.to_owned())).collect()
    } else {
      Vec::new()
    };
    let mut rows = Vec::with_capacity(names.len());
    for ((name, pic), mark) in names.iter().zip(pics).zip(marks) {
      let mut row = Row { img: None, name, ink: theme::fg(), bold: false, args: "", desc: "", mark: None };
      match kind {
        Kind::Emote => {
          row.img = pic.or_else(|| self.box_url(name)).map(|u| self.res.images.id(&u, EMOTE_PX));
          row.mark = mark;
        }
        Kind::People => {
          let who = self.res.chatters.person(platform, name.trim_start_matches('@'), true);
          row.ink = who.map_or(theme::fg(), |w| w.color);
          row.bold = true;
        }
        Kind::Command => {
          if let Some((_, e)) = own.iter().find(|(n, _)| **n == **name) {
            row.desc = e;
          } else if let Some(c) = cmds.iter().find(|c| *c.name == **name) {
            (row.args, row.desc) = (c.args, crate::i18n::t(c.desc));
          }
        }
      }
      rows.push(row);
    }
    let top = self.chat_area().y;
    let (r, hits) = ui::list(
      &mut self.canvas,
      &mut self.res.text,
      &mut self.res.images,
      input,
      top,
      &rows,
      (sel, self.sug.hot.filter(|&h| h < rows.len())),
    );
    self.sug.rows = hits;
    Some(r)
  }
}

// the open list's pick is a command that is already all of what the box holds and takes no argument
fn whole_command(s: &Suggest, typed: &str) -> bool {
  s.kind == Kind::Command
    && s
      .items
      .get(s.sel)
      .is_some_and(|p| slash::all().iter().any(|c| *c.name == *p.name && slash::runs_as_typed(c, typed)))
}
