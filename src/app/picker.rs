// the emote picker: ctrl-; or the logo button. filter box, then a grid of local emotes
use crate::i18n::f;
use winit::keyboard::{Key, NamedKey};

use super::App;
use crate::model::picker::{Focus, Item, Picker, Sec, Tab, Verdict};
use crate::ui::picker::{Geo, draw, geo_of};
use crate::util::time::now_ms;

impl App {
  pub fn toggle_picker(&mut self) {
    if self.picker.is_some() {
      return self.close_picker();
    }
    self.follower_ask();
    let chan: Box<str> = self.draft_room().into();
    let item = |sec, name: &str, url: &str, w, h| Item {
      sec,
      name: name.into(),
      url: url.into(),
      w,
      h,
      verdict: Verdict::Unjudged,
    };
    // yours: your heatsync emotes, your 7tv personal set, then your twitch sub emotes
    let mut mine: Vec<Item> = match self.me.as_ref().and_then(|m| m.twitch_id) {
      Some(id) => {
        self.res.senders.entries(id, now_ms()).into_iter().map(|(n, e)| item(Sec::Mine, n, &e.url, e.w, e.h)).collect()
      }
      None => Vec::new(),
    };
    // what you saved on this device, under the word you type for it (the account's own words lead)
    let kept: Vec<Item> = (self.res.yours.entries().iter().enumerate())
      .filter(|(_, e)| !mine.iter().any(|m| m.name.to_lowercase() == e.word().to_lowercase()))
      .map(|(i, e)| item(Sec::Mine, e.word(), self.res.yours.url(i), 0, 0))
      .collect();
    mine.extend(kept);
    // your 7tv personal set, if 7tv says you own one
    let personal = self.me.as_ref().and_then(|m| m.twitch_id).map_or_else(Vec::new, |id| self.res.personal.entries(id));
    let personal = personal.into_iter().filter(|(n, _)| !mine.iter().any(|m| &*m.name == *n));
    let personal: Vec<Item> = personal.map(|(n, e)| item(Sec::Mine, n, &e.url, e.w, e.h)).collect();
    mine.extend(personal);
    let subs = self.res.emotes.sub_entries(&chan).into_iter().filter(|(n, _)| !mine.iter().any(|m| &*m.name == *n));
    let subs: Vec<Item> = subs.map(|(n, e)| item(Sec::Mine, n, &e.url, e.w, e.h)).collect();
    mine.extend(subs);
    // the room's: the streamer's own heatsync emotes, then the channel's sets for the names those leave
    let owner = self.leg().filter(|_| self.res.look.inventory_emotes);
    let owner = owner.map_or_else(Vec::new, |p| self.res.emotes.owner_all(&chan, p));
    let mut channel: Vec<Item> = owner.into_iter().map(|(n, e)| item(Sec::Channel, n, &e.url, e.w, e.h)).collect();
    let rest = self.leg().map_or_else(Vec::new, |p| self.res.emotes.channel_entries(&chan, p));
    let rest = rest.into_iter().filter(|(n, _)| !channel.iter().any(|c| &*c.name == *n));
    let rest: Vec<Item> = rest.map(|(n, e)| item(Sec::Channel, n, &e.url, e.w, e.h)).collect();
    channel.extend(rest);
    let global =
      self.res.emotes.global_entries().into_iter().map(|(n, e)| item(Sec::Global, n, &e.url, e.w, e.h)).collect();
    self.close_menu();
    let mut p = Picker::new(mine, channel, global, &self.recents);
    p.prefs = crate::model::picker_search::Prefs::load();
    p.prefs.here = self.set.picker_room_only;
    p.set_favs(self.res.favorites.list());
    // back where it was left: the tab, the text (picked), the pick and the scroll
    let gifs = self.picker_kept.as_ref().is_some_and(|k| {
      p.resume(k);
      p.tab == Tab::Gifs
    });
    self.picker = Some(p);
    if gifs {
      self.gifs_enter();
    }
    self.picker_changed();
  }

  pub fn close_picker(&mut self) {
    self.hide_tip();
    if let Some(p) = self.picker.take() {
      self.picker_kept = Some(p.keep());
    }
    self.pick_due = None;
    self.gifs_leave();
    self.ime.clear();
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    self.input_dirty = true;
    self.trim_soon();
    self.wake();
  }

  // with a word in the box the emotes tab is the emote law's list for it (docs/emote-law.md, offer): the
  // same order tab steps through, so the first tile is the emote typing the word would send
  fn picker_rank(&mut self) {
    let Some(q) = self.picker.as_ref().and_then(|p| p.unranked_word()).map(str::to_owned) else { return };
    let order: Vec<(Box<str>, Box<str>, &'static str)> = if q.is_empty() {
      Vec::new()
    } else {
      let found = self.offer(&q, None).0;
      found.into_iter().filter_map(|c| Some((c.name, c.pic?.url, c.what))).collect()
    };
    if let Some(p) = &mut self.picker {
      p.set_rank(&q, &order);
    }
  }

  // every tile says who sees it (law::mark). the picture of its name this room sends is the one tile of that name,
  // so a tile the room answers with another picture is not drawn; the rest get their corner letter. a tile is
  // asked once, when it first turns up: at open, a search page, a pin, an upload
  pub(super) fn picker_judge(&mut self) {
    let Some(p) = &self.picker else { return };
    let todo = p.unjudged();
    if todo.is_empty() {
      return;
    }
    let d = self.draft();
    let mut w = d.world(&self.res.blocked, self.res.favorites.list());
    w.season = self.season_at(now_ms());
    let judge = w.judge();
    let says: Vec<(u32, Verdict)> = todo
      .iter()
      .map(|&(n, name, url, tier)| {
        let s = judge.tile(name, url, tier);
        (n, if s.offered { Verdict::Shown(s.mark) } else { Verdict::Hidden })
      })
      .collect();
    if let Some(p) = &mut self.picker {
      p.judged(&says);
    }
  }

  pub(super) fn picker_changed(&mut self) {
    self.picker_judge();
    self.picker_rank();
    self.picker_settle();
    self.gifs_sync();
    self.picker_search_sync();
    self.input_dirty = true;
    self.wake();
  }

  // a reopened picker's pick and scroll go back once the list is here, clamped to what the list holds
  fn picker_settle(&mut self) {
    let g = self.picker_geo();
    if let Some(p) = &mut self.picker {
      p.settle();
      p.scroll_by(0, g.m, g.grid.h);
    }
  }

  pub(super) fn picker_geo(&self) -> Geo {
    geo_of(self.chat_area(), &self.res, self.picker.as_ref().map_or(Tab::Emotes, |p| p.tab))
  }

  // go to the other tab (or `to`): each keeps its own text and place
  pub(super) fn picker_tab(&mut self, to: Option<Tab>) {
    let Some(p) = &mut self.picker else { return };
    let to = to.unwrap_or(p.tab.next());
    if to == p.tab {
      return;
    }
    p.switch(to);
    if to == Tab::Gifs {
      self.gifs_enter();
    } else {
      self.gifs_leave();
    }
    self.picker_reveal();
    self.picker_changed();
  }

  pub fn picker_reveal(&mut self) {
    let g = self.picker_geo();
    if let Some(p) = &mut self.picker {
      p.reveal(g.m, g.grid.h);
    }
    self.wake();
  }

  // pin the picked tile to your favorites, or unpin it (alt-f, or a right-click on the tile): any emote
  // tile, a catalog one too
  pub(super) fn picker_fav(&mut self) {
    let Some(p) = self.picker.as_ref().filter(|p| p.tab == Tab::Emotes) else { return };
    let Some(it) = p.selected() else { return };
    let (name, url) = (it.name.clone(), it.url.clone());
    let zw = p.selected_hit().map_or_else(|| self.pick_of(&name, &url).zero_width, |h| h.zero_width);
    self.fav_toggle(&name, &url, zw);
  }

  // a right-click in the picker: on a tile it opens that emote's menu (pin first); an open menu closes; anywhere
  // else it does nothing
  pub(super) fn picker_right_click(&mut self) {
    if self.menu().is_some() {
      self.close_menu();
      return self.menu_changed();
    }
    let g = self.picker_geo();
    let (x, y) = self.pointer;
    let Some(p) = &mut self.picker else { return };
    let chip = p.view.chips.iter().position(|r| r.w > 0 && r.contains(x, y));
    if p.chip_over(chip) {
      self.wake();
      return;
    }
    if g.grid.contains(x, y)
      && let Some(i) = p.cell_at(x - g.grid.x, y - g.grid.y, g.m)
    {
      p.sel = i;
      self.picker_menu((x, y));
    }
  }

  // insert the selected emote; shift keeps the picker open for another
  fn picker_pick(&mut self, keep: bool) {
    if self.picker.as_ref().is_some_and(|p| p.tab == Tab::Gifs) {
      return self.gif_pick(keep);
    }
    if self.picker.as_ref().is_some_and(|p| p.tab == Tab::Emoji) {
      return self.emoji_pick(keep);
    }
    let Some(it) = self.picker.as_ref().and_then(|p| p.selected()) else { return };
    let (name, url) = (it.name.clone(), it.url.clone());
    // a tile is the picture you mean by its name in this message, catalog or local: the draft's pick, as a
    // tab-completed one is. sending the line is what adds a catalog one to your inventory
    let remote = self.picker.as_ref().and_then(|p| p.selected_hit()).cloned();
    if self.res.blocked.contains(&name, &url) {
      self.say(f("app.picker.blocked", &[("name", &name)]));
      self.bar_dirty = true;
      return self.wake();
    }
    let rec = remote.as_ref().map_or_else(|| self.pick_of(&name, &url), crate::model::catalog::Rec::of);
    self.insert_pick(&name, rec);
    self.complete = None;
    if !keep {
      self.close_picker();
      self.enter_insert();
    } else {
      self.input_dirty = true;
      self.wake();
    }
  }

  // the emoji tab's pick: the glyph itself goes in the box (the ext types :name:, which turns into this on send)
  fn emoji_pick(&mut self, keep: bool) {
    let Some(glyph) = self.picker.as_ref().and_then(|p| p.selected()).map(|i| i.url.clone()) else { return };
    self.line.insert_word(&glyph);
    self.complete = None;
    if keep {
      self.input_dirty = true;
      return self.wake();
    }
    self.close_picker();
    self.enter_insert();
  }

  pub fn picker_wheel(&mut self, px: i32) {
    let g = self.picker_geo();
    if let Some(p) = &mut self.picker {
      p.scroll_by(-px, g.m, g.grid.h);
    }
    self.picker_search_scrolled();
    self.wake();
  }

  pub fn picker_hover(&mut self) {
    // a menu over the grid owns the pointer
    if self.overlay.is_some() {
      return;
    }
    let g = self.picker_geo();
    let (x, y) = self.pointer;
    let Some(p) = &mut self.picker else { return };
    if g.grid.contains(x, y)
      && let Some(i) = p.cell_at(x - g.grid.x, y - g.grid.y, g.m)
      && i != p.sel
    {
      p.sel = i;
      self.gifs_sync();
      self.wake();
    }
  }

  // a click: on a cell inserts it, on the filter row focuses it, anywhere else closes
  pub fn picker_click(&mut self) {
    let g = self.picker_geo();
    let (x, y) = self.pointer;
    let tab = self.picker.as_ref().and_then(|p| Tab::ALL.into_iter().zip(p.view.tabs).find(|(_, r)| r.contains(x, y)));
    if let Some((t, _)) = tab {
      return self.picker_tab(Some(t));
    }
    let chip = self.picker.as_ref().and_then(|p| p.view.chips.iter().position(|r| r.w > 0 && r.contains(x, y)));
    if let Some(i) = chip {
      return self.picker_chip(i);
    }
    let hit = self
      .picker
      .as_ref()
      .and_then(|p| g.grid.contains(x, y).then(|| p.cell_at(x - g.grid.x, y - g.grid.y, g.m)).flatten());
    if let Some(i) = hit {
      if let Some(p) = &mut self.picker {
        p.sel = i;
      }
      return self.picker_pick(self.mods.shift_key());
    }
    if g.search.contains(x, y) || g.chips.contains(x, y) || g.grid.contains(x, y) {
      if let Some(p) = &mut self.picker {
        p.focus = Focus::Search;
      }
      return self.wake();
    }
    self.close_picker();
  }

  pub fn picker_key(&mut self, key: Key<&str>, text: Option<&str>) {
    if self.emote_up_key(&key, text) {
      return;
    }
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    let half = self.picker_geo().grid.h / 2;
    let g = self.picker_geo();
    let Some(p) = &mut self.picker else { return };
    let focus = p.focus;
    match key {
      Key::Character(";") if ctrl => return self.close_picker(),
      Key::Named(NamedKey::Enter) => return self.picker_pick(self.mods.shift_key()),
      Key::Named(NamedKey::ArrowLeft) => p.step(-1, 0, g.m),
      Key::Named(NamedKey::ArrowRight) => p.step(1, 0, g.m),
      Key::Named(NamedKey::ArrowUp) => p.step(0, -1, g.m),
      Key::Named(NamedKey::ArrowDown) => p.step(0, 1, g.m),
      Key::Named(NamedKey::PageUp) => p.scroll_by(-half * 2, g.m, g.grid.h),
      Key::Named(NamedKey::PageDown) => p.scroll_by(half * 2, g.m, g.grid.h),
      Key::Named(NamedKey::Tab) if ctrl => return self.picker_tab(None),
      Key::Character("u") if alt && !ctrl => return self.emote_up_start(),
      Key::Character("f") if alt && !ctrl => return self.picker_fav(),
      // the menu of the picked tile, from the keyboard: it opens at the grid's top left
      Key::Character("m") if alt && !ctrl => return self.picker_menu((g.grid.x + 24, g.grid.y + 24)),
      Key::Character("h") if alt && !ctrl => return self.picker_chip(5),
      Key::Character(c @ ("1" | "2" | "3" | "4" | "5")) if alt && !ctrl => {
        return self.picker_chip(c.parse::<usize>().map_or(0, |n| n - 1));
      }
      Key::Named(NamedKey::Tab) => p.focus = if focus == Focus::Search { Focus::Grid } else { Focus::Search },
      Key::Named(NamedKey::Escape) if focus == Focus::Search && !p.query.is_empty() => p.clear_query(),
      Key::Named(NamedKey::Escape) => return self.close_picker(),
      _ if focus == Focus::Search => match key {
        Key::Named(NamedKey::Backspace) => p.backspace(),
        Key::Character("u" | "w") if ctrl => p.clear_query(),
        Key::Character(_) | Key::Named(NamedKey::Space) if !ctrl && !alt => {
          // mid-composition the input method owns the text; its commit arrives as an ime event
          if let Some(t) = text.filter(|_| self.ime.accepts_key_text()) {
            p.type_str(t);
          }
        }
        _ => return,
      },
      Key::Character("h") if !ctrl => p.step(-1, 0, g.m),
      Key::Character("l") if !ctrl => p.step(1, 0, g.m),
      Key::Character("k") if !ctrl => p.step(0, -1, g.m),
      Key::Character("j") if !ctrl => p.step(0, 1, g.m),
      Key::Character("]") if !ctrl => return self.picker_tab(None),
      Key::Character("[") if !ctrl => {
        let to = p.tab.prev();
        return self.picker_tab(Some(to));
      }
      Key::Character("g") => p.home(),
      Key::Character("G") => p.end(),
      Key::Character("d") if ctrl => p.scroll_by(half, g.m, g.grid.h),
      Key::Character("u") if ctrl => p.scroll_by(-half, g.m, g.grid.h),
      Key::Character("/" | "i") => p.focus = Focus::Search,
      Key::Character("q") => return self.close_picker(),
      _ => return,
    }
    // filtering or stepping changes what's selected; keep it in view
    let moved = !matches!(key, Key::Named(NamedKey::PageUp | NamedKey::PageDown)) && !ctrl;
    if moved {
      self.picker_reveal();
    }
    self.picker_changed();
  }

  // paints the picker over the whole chat area; animated cells repaint alone on their own clock
  pub fn draw_picker(&mut self) -> Option<crate::ui::canvas::Rect> {
    let area = self.chat_area();
    let p = self.picker.as_mut()?;
    let dirty = draw(&mut self.canvas, &mut self.res, area, p, self.ime.preedit());
    self.next_anim = p.view.next_anim();
    dirty
  }
}
