// emotes in the message box: which words show as their emote, and when a typed word turns into one. a chip
// is only a name in the line's set, the text sent is unchanged; which picture a name is comes from the emote
// law (emotes/draft.rs), with the draft's own picks
use super::App;
use crate::emotes::block::{Blocked, Scope};
use crate::emotes::draft::{Draft, Found, From};
use crate::emotes::mods::Fx;

// a stack's pictures, and the modifiers folded onto each (by layer)
// the pictures of a stack, the modifiers on them, and the emoji on top (each after that many pictures)
type Read = (Vec<Found>, Vec<(u8, Fx)>, Vec<(u8, Box<str>)>);
use crate::model::catalog::{Rec, Registry};
use crate::model::message::Platform;
use crate::model::tabs::Kind;
use crate::ui::chat_view::{EmoteHit, Layer};
use crate::ui::input_bar::Chip;
use crate::ui::res::EMOTE_PX;
use crate::util::time::now_ms;

impl App {
  pub(super) fn own_id(&self) -> Option<u64> {
    self.me.as_ref().and_then(|m| m.twitch_id)
  }

  // your own heatsync emote of this name
  fn owned_emote(&self, word: &str) -> Option<Found> {
    let x = self.res.senders.peek(self.res.look.inventory_emotes.then(|| self.own_id()).flatten()?, word, now_ms())?;
    Some((x.url.clone(), (x.w, x.h), x.zero_width))
  }

  // the platform a line written now resolves against (the emote law: of the feeds it goes to, twitch, else
  // kick, else youtube). None where the box writes no chat line: a post, a reply, a whisper, a /w /dm /r line
  pub(super) fn leg(&self) -> Option<Platform> {
    if self.feedish() || self.edit.is_some() || matches!(self.kind(), Kind::Whispers | Kind::Mentions) {
      return None;
    }
    // a /w, /dm or /r line goes to a person, not a room: it reads no room, in tab, the picker and the box
    if self.line.text.trim_start().starts_with('/') && crate::model::whisper::command(&self.line.text).is_some() {
      return None;
    }
    let legs = self.legs();
    let first = [Platform::Twitch, Platform::Kick, Platform::Youtube];
    first.into_iter().find(|p| legs.iter().any(|(l, _)| l == p)).or_else(|| self.target().map(|t| t.0))
  }

  // the emote room a line written now is read in: the tab's, or the extra channel's when the line goes to one
  pub(super) fn draft_room(&self) -> &str {
    let Some(t) = self.tabs.get(self.active) else { return "" };
    self
      .leg()
      .and_then(|p| self.legs().into_iter().find(|(l, _)| *l == p))
      .and_then(|(p, key)| t.source_at(p, key))
      .map_or(&*t.view.channel, |i| t.room_of(i))
  }

  // what the box's words are read against: the room this line goes to, and what is yours
  pub(super) fn draft(&self) -> Draft<'_> {
    let leg = self.leg();
    Draft {
      emotes: &self.res.emotes,
      senders: &self.res.senders,
      personal: &self.res.personal,
      yours: &self.res.yours,
      me: self.own_id(),
      inventory: self.res.look.inventory_emotes,
      leg,
      // no room (a post, a whisper): no feeds either
      legs: if leg.is_some() { self.legs().into_iter().map(|(p, _)| p).collect() } else { Vec::new() },
      chan: self.draft_room(),
      now: now_ms(),
      fold: self.res.look.fold_emotes,
      variants: Some(&self.res.variants),
      season: self.season_at(now_ms()),
    }
  }

  // what the name will be once sent, by the emote law's send order (emotes/draft.rs): the chip is what
  // ships, and what the line draws when it comes back. a picture you blocked is not shown
  fn box_emote(&self, word: &str) -> Option<Found> {
    Self::drawn(&self.draft(), &self.line.picks, &self.res.blocked, word)
  }

  fn drawn(d: &Draft, picks: &Registry, blocked: &Blocked, word: &str) -> Option<Found> {
    let base = crate::emotes::overlay_base(word);
    let hidden = |url: &str| blocked.contains(word, url) || base.is_some_and(|b| blocked.contains(b, url));
    d.word(Some(picks), word).map(|f| f.0).filter(|(url, _, _)| !hidden(url))
  }

  // a box word as the emote a click on it means: the picture drawn there (the one the word sends), filed
  // for a block the way a chat line files the same picture (emotes/resolve.rs)
  fn box_hit(&self, word: &str) -> Option<EmoteHit> {
    let d = self.draft();
    // the name the picture is filed under: `name0` read as an overlay is `name`'s emote
    let (name, (url, _, zero_width), from) = d.named(Some(&self.line.picks), word)?;
    // a picture you blocked is not drawn in the box (`drawn`), so it is not there to click
    if self.res.blocked.contains(word, &url) || self.res.blocked.contains(name, &url) {
      return None;
    }
    let owners = |p| self.res.emotes.owner_on(d.chan, p, name).is_some_and(|x| *x.url == *url);
    let scope = match from {
      From::Pick | From::Own => Scope::Hs,
      From::Room if d.inventory && d.leg.is_some_and(owners) => Scope::Hs,
      From::Room | From::Personal => Scope::Channel,
      From::Native | From::Global => Scope::Global,
    };
    Some(EmoteHit {
      name: name.into(),
      url,
      zero_width,
      scope,
      over: Vec::new(),
      mods: Vec::new(),
      fx: Vec::new(),
      hidden: None,
    })
  }

  // the emote in the message box under the pointer. a stack answers as on a chat line: its base, with the
  // overlays on it
  pub(super) fn box_emote_under_pointer(&self) -> Option<EmoteHit> {
    let (x, y) = self.pointer;
    let r = self.input_hit.as_ref().filter(|_| self.input_area().contains(x, y))?.chip_at(x, y)?;
    let mut found = self.line.text.get(r)?.split(' ').filter_map(|w| self.box_hit(w));
    let mut hit = found.next()?;
    hit.over = found.map(|h| Layer { name: h.name, url: h.url, scope: h.scope }).collect();
    Some(hit)
  }

  // whether an emote here holds this name with this picture, and if so whether it is zero-width
  fn zw_of(&self, name: &str, url: &str) -> Option<bool> {
    let (res, chan, me) = (&self.res, self.draft_room(), self.own_id());
    let e = |e: &crate::emotes::Emote| (&*e.url == url).then_some(e.zero_width);
    let owner = self.leg().map_or_else(Vec::new, |p| res.emotes.owner_all(chan, p));
    let room = self.leg().map_or_else(Vec::new, |p| res.emotes.channel_all(chan, p));
    (room.iter())
      .chain(&res.emotes.global_all())
      .find_map(|(n, _, x)| (*n == name).then(|| e(x)).flatten())
      .or_else(|| owner.iter().find_map(|(n, x)| (*n == name).then(|| e(x)).flatten()))
      .or_else(|| me.and_then(|id| res.personal.peek(id, name)).and_then(e))
      .or_else(|| res.emotes.sub(chan, name).and_then(e))
      .or_else(|| {
        me.and_then(|id| res.senders.peek(id, name, now_ms())).filter(|x| &*x.url == url).map(|x| x.zero_width)
      })
      // a favorite nothing here holds is picked from its record
      .or_else(|| res.favorites.zero_width(name, url))
  }

  // an emote here under this name with this picture, as a pick: tab's, a picker tile's, one clicked in chat
  pub(super) fn pick_of(&self, name: &str, url: &str) -> Rec {
    Rec {
      url: url.into(),
      zero_width: self.zw_of(name, url).unwrap_or(false),
      provider: crate::emotes::draft::host(url),
    }
  }

  // an emote of this name went into the box on purpose (the picker, a click in chat): it is this draft's
  // pick, shown as its picture
  pub(super) fn insert_pick(&mut self, name: &str, rec: Rec) {
    self.insert_pick_as(name, name, rec)
  }

  // the same for a word typed as `word` whose pick is filed under `key`: an overlay `name0` is the pick of
  // `name` (the law reads the 0 off), so the line ships the picture of `name`
  fn insert_pick_as(&mut self, word: &str, key: &str, rec: Rec) {
    let url = rec.url.clone();
    self.line.picks.put(key, Some(rec));
    self.line.insert_chip(word);
    self.used_emote(word, &url);
  }

  // a stack clicked in chat goes into the box whole: the base, then each overlay as the word it was drawn from
  // (`waga0`), in order. an overlay no emote is literally named is the pick of its base name
  pub(super) fn insert_stack(&mut self, hit: &crate::ui::chat_view::EmoteHit) {
    let rec = self.pick_of(&hit.name, &hit.url);
    self.insert_pick(&hit.name, rec);
    for l in &hit.over {
      let base = crate::emotes::overlay_base(&l.name).filter(|_| self.zw_of(&l.name, &l.url).is_none());
      let key = base.unwrap_or(&l.name);
      let rec = self.pick_of(key, &l.url);
      self.insert_pick_as(&l.name, key, rec);
    }
  }

  // an emote went into the box: the picker's recents (the picture) and tab's ranking (the name) learn it
  pub(super) fn used_emote(&mut self, name: &str, url: &str) {
    self.recents.record(name, url);
  }

  // the picture an emote name shows in the box
  pub(super) fn box_url(&self, word: &str) -> Option<Box<str>> {
    self.box_emote(word).map(|f| f.0)
  }

  // which chips are overlays, so the line knows its stacks (drawing, and vi stepping over them whole)
  pub(super) fn sync_overlays(&mut self) {
    let d = self.draft();
    let over = |w: &str| Self::drawn(&d, &self.line.picks, &self.res.blocked, w).is_some_and(|f| f.2);
    let ov = self.line.chips.iter().filter(|w| over(w)).cloned().collect();
    self.line.overlays = ov;
  }

  // the line's emote stacks as boxes: a base and the overlays on it, one box, with the modifier words folded
  // into it drawn as the change they make (`Okayge p!` is a partying Okayge, as the line will read)
  pub(super) fn input_chips(&mut self) -> Vec<Chip> {
    self.line.settled = self.set.vi && self.mode == super::Mode::Normal;
    self.sync_overlays();
    let h = self.res.images.px(EMOTE_PX);
    let binds = self.line.mod_binds();
    // every stack's words read once, against one draft: its pictures, and each folded word on its picture
    let d = self.draft();
    let read = |r: &std::ops::Range<usize>| -> Read {
      let (mut found, mut at, mut layer_of, mut over) = (Vec::new(), r.start, Vec::new(), Vec::new());
      for (n, w) in self.line.text[r.clone()].split(' ').enumerate() {
        let wr = at..at + w.len();
        at = wr.end + 1;
        if binds.iter().any(|(m, _)| *m == wr) {
          continue;
        }
        if let Some(f) = Self::drawn(&d, &self.line.picks, &self.res.blocked, w) {
          layer_of.push((wr, found.len() as u8));
          found.push(f);
        } else if let Some(g) = crate::ui::text::emoji_overlay(w).filter(|_| n > 0 && !self.line.chips.contains(w)) {
          over.push((found.len() as u8, g.into()));
        }
      }
      let mut fx: Vec<(u8, Fx)> = Vec::new();
      for (m, to) in &binds {
        let Some(&(_, k)) = layer_of.iter().find(|(wr, _)| wr == to) else { continue };
        let i = fx.iter().position(|f| f.0 == k).unwrap_or_else(|| {
          fx.push((k, Fx::default()));
          fx.len() - 1
        });
        fx[i].1.add(&self.line.text[m.clone()]);
      }
      (found, fx, over)
    };
    let stacks: Vec<(std::ops::Range<usize>, Read)> =
      self.line.stacks().into_iter().map(|r| (r.clone(), read(&r))).collect();
    let mut out: Vec<Chip> = Vec::new();
    for (r, (found, fx, over)) in stacks {
      let words = &self.line.text[r.clone()];
      // a stack that starts on a lone emoji (not an emote): the emoji is drawn under its overlays
      let first = words.split(' ').next().unwrap_or("");
      let glyph = crate::ui::text::emoji_base(first).filter(|_| !self.line.chips.contains(first)).map(Into::into);
      // a stack of emoji alone is one emoji square; a base that cannot be drawn leaves its words as text
      if found.is_empty() && glyph.is_none() {
        continue;
      }
      let layers: Vec<_> = found.iter().map(|f| self.res.images.id(&f.0, EMOTE_PX)).collect();
      // the slot is the widest, tallest layer once turned and stretched
      let (w, h) = (0..layers.len()).fold((0, 0), |(mw, mh), k| {
        let lw = self.res.images.width(layers[k], found[k].1);
        let (lw, lh) = fx.iter().find(|f| f.0 as usize == k).map_or((lw, h), |f| f.1.size((lw, h)));
        (mw.max(lw), mh.max(lh))
      });
      let (w, h) = if layers.is_empty() { (h, h) } else { (w, h) };
      let w = if glyph.is_some() || !over.is_empty() { w.max(h) } else { w };
      out.push(Chip { range: r, glyph, layers, over, w, h, fx });
    }
    // every other emoji of the line is a box as tall as an emote, drawn centred in it (the chat row's emoji and its
    // emotes are one size): left in the text it was the text's 15px, or, drawn big on the text's baseline, taller
    // than the emote row and the whole box jumped when one landed. an ascii draft has none to look for
    if !self.line.text.is_ascii() {
      let text = &self.line.text;
      for r in crate::ui::text::emoji_runs(text) {
        if !out.iter().any(|c| c.range.start < r.end && r.start < c.range.end) {
          let glyph = Some(text[r.clone()].into());
          out.push(Chip { range: r, glyph, layers: Vec::new(), over: Vec::new(), w: h, h, fx: Vec::new() });
        }
      }
      out.sort_by_key(|c| c.range.start);
    }
    out
  }

  // the picks in a line that were a choice: the ones that change what their word sends from here. a tab
  // that took the first answer is what typing the name gives, so it is not one. these come back with the
  // line when it is recalled (model/line.rs `keep`): recalled in another channel, a word you tab-completed
  // is that channel's emote, never the first one's, and a copy you picked on purpose is still that copy
  pub(super) fn chosen(&self, text: &str, picked: &Registry) -> Registry {
    let mut out = picked.clone();
    out.prune(text);
    let d = self.draft();
    out.retain(|name, rec| d.word(None, name).is_none_or(|(f, _)| *f.0 != *rec.url));
    out
  }

  // a space was just typed: the word before it turns into its emote when it's yours, or when it's an
  // overlay landing on an emote (other names stay words, so "what" never turns into a picture)
  pub(super) fn chip_spaced(&mut self) {
    let l = &self.line;
    let Some(head) = l.text[..l.cursor].strip_suffix(' ') else { return };
    let a = head.rfind(' ').map_or(0, |i| i + 1);
    let word = &head[a..];
    if word.is_empty() || l.chips.contains(word) {
      return;
    }
    let owned = self.owned_emote(word).filter(|(url, _, _)| !self.res.blocked.contains(word, url));
    let on_base = self.base_before(a) && self.box_emote(word).is_some_and(|f| f.2);
    if owned.is_some() || on_base {
      let w = word.into();
      self.line.chips.insert(w);
    }
  }

  // whether an emote or a lone emoji sits right before the word that starts at byte `a`: what an overlay lands on
  pub(super) fn base_before(&self, a: usize) -> bool {
    let l = &self.line;
    let Some(before) = l.text[..a].strip_suffix(' ') else { return false };
    let prev = &before[before.rfind(' ').map_or(0, |i| i + 1)..];
    l.chips.contains(prev) || crate::ui::text::emoji_base(prev).is_some()
  }

  // tab on an overlay word (`LULE0`, `🌐0`) with something to land on: it is done, as a space would leave it.
  // the word gets its space and its picture, and the caret goes past it. a word that is not one (an ordinary
  // name, a part of one, an overlay with nothing before it) is left to the completion
  pub(super) fn settle_overlay(&mut self, r: std::ops::Range<usize>) -> bool {
    let word = &self.line.text[r.clone()];
    let overlay = crate::ui::text::emoji_overlay(word).is_some() || self.box_emote(word).is_some_and(|f| f.2);
    if word.is_empty() || self.line.chips.contains(word) || !overlay || !self.base_before(r.start) {
      return false;
    }
    // an emoji with a 0 is drawn the moment its 0 is typed (nothing more can be typed into it): tab on it, with
    // the caret on its end or past it, has nothing to finish, and is not a completion either
    if crate::ui::text::emoji_overlay(word).is_some() && self.line.cursor >= r.end {
      return true;
    }
    self.line.checkpoint(false);
    if !self.line.text[r.end..].starts_with(' ') {
      self.line.replace(r.end..r.end, " ");
    }
    self.line.cursor = r.end + 1;
    self.chip_spaced();
    self.input_dirty = true;
    self.wake();
    true
  }

  // a recalled message shows every emote it names, as it looked when sent
  pub(super) fn chip_recalled(&mut self) {
    let words: Vec<Box<str>> =
      self.line.text.split(' ').filter(|w| !w.is_empty() && self.box_emote(w).is_some()).map(Into::into).collect();
    self.line.chips.extend(words);
  }
}
