// the frame: what a redraw paints, how it reaches the window, and the canvas following the window's size

use super::{App, login_hint, screen};
use crate::i18n::t;
use crate::model::message::Platform;
use crate::model::settings::{Counter, Side};
use crate::model::tabs::Kind;
use crate::model::vi::Mode;
use crate::net::Cmd;
use crate::net::marks::Ask;
use crate::ui::canvas::Rect;
use crate::ui::chat_view::{ChatView, Paint, anim_wait};
use crate::ui::tab_bar::TabLabel;
use crate::ui::{input_bar, mode_label, tab_bar, union};
use crate::util::time::now_ms;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

// what the next present has to send: the window was resized or shown again (after a fullscreen app, a
// hidden tag), so the buffer or the compositor's copy of it may hold nothing and the whole frame goes;
// and the damage of recent presents, for buffers handed back with age > 1
#[derive(Default)]
pub(super) struct Damage {
  pub(super) expose: bool,
  pub(super) hist: [Option<Rect>; 2],
  // what the last present was handed to send (tests count the pixels of it)
  #[cfg(test)]
  pub(super) last: Option<Rect>,
}

impl App {
  // the vi mode line for what the box is doing right now, and the half-typed command
  pub(super) fn mode_line(&self) -> (Vec<mode_label::Seg>, String) {
    if self.prompt.is_some() && !self.bar_find() {
      return (Vec::new(), String::new());
    }
    if let Some(note) = self.rover_note() {
      return (Vec::new(), note);
    }
    let short = !self.line.text.is_empty() && !self.hidden();
    let segs = mode_label::segs(self.set.vi, self.mode, self.selecting(), short);
    let cmd = match self.chord {
      _ if segs.is_empty() || self.mode != Mode::Normal => String::new(),
      Some(' ') => t("app.render.space").into(),
      _ => Some(self.vi.showcmd()).filter(|c| !c.is_empty()).unwrap_or_default(),
    };
    (segs, cmd)
  }

  // an overlay drew over `r` last frame and may be gone or moved now: whatever strip it touched paints again
  // (the chat view repaints under any open overlay already; the bars above and below it only on a change)
  fn repaint_under(&mut self, r: Rect) {
    let hit = |a: Rect| a.h > 0 && !a.intersect(r).is_empty();
    if hit(self.pin_area()) {
      self.pin_bar.sig = Default::default();
    }
    if hit(self.pred_area()) {
      self.pred_bar.sig = Default::default();
    }
    if hit(self.find_area()) {
      self.find.sig = None;
    }
    if hit(self.refuse_area()) {
      self.refuse.sig_reset();
    }
    if hit(self.input_area()) {
      self.input_dirty = true;
    }
    if hit(self.bar()) {
      self.bar_dirty = true;
    }
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
  }

  pub(super) fn redraw(&mut self) {
    // another window changed what every line looks like (size, font, theme): this one paints whole again
    if std::mem::replace(&mut self.seen_look, self.look_gen) != self.look_gen {
      let (w, h) = (self.canvas.w, self.canvas.h);
      self.resized(w, h);
    }
    // the frame an animation asked for is being drawn
    self.anim_ask = None;
    self.card_room_sync();
    if let Some(r) = self.over_last.take() {
      self.repaint_under(r);
    }
    let mut dirty: Option<Rect> = None;
    let (label, showcmd) = self.mode_line();
    let hidden_now = self.hidden();
    // the tour card, a form or a screen has the keys: the box below shows no cursor (two carets read as two places to type)
    let above = self.tour.is_some() || self.form.is_some() || self.screen.is_some();
    if (&label, &showcmd, hidden_now, above)
      != (&self.shown_mode.0, &self.shown_mode.1, self.shown_mode.2, self.shown_mode.3)
    {
      self.shown_mode = (label.clone(), showcmd.clone(), hidden_now, above);
      self.input_dirty = true;
      self.bar_dirty = true;
    }
    if self.input_next.is_some_and(|t| t <= Instant::now()) {
      self.input_next = None;
      self.input_dirty = true;
    }
    if std::mem::take(&mut self.input_dirty) {
      self.sync_suggest();
      // the filter bar has its own box at the top: the input bar carries on with the message
      let bf = self.bar_find();
      let open = self.prompt.is_some() && !bf;
      let chips = if open { Vec::new() } else { self.input_chips() };
      // a lock shows in the empty box even while inserting (vi), and its countdown re-arms a redraw each second
      let locked = self.lock_here().filter(|_| !open && self.line.text.is_empty());
      self.lock_sec = locked
        .and_then(|l| l.flips_in(super::now_ms()))
        .map(|ms| Instant::now() + Duration::from_millis(ms.max(1) as u64));
      let prompt = self.prompt.as_ref().filter(|_| open);
      let show_hint = self.line.text.is_empty() && (!self.set.vi || self.mode == Mode::Normal);
      let hint = match prompt {
        Some(_) if self.find.on && self.logs_shown().is_some() => t("app.render.prompt_logs").to_owned(),
        Some(_) if self.find.on => t("app.render.prompt_filter").to_owned(),
        Some(_) => t("app.render.prompt_path").to_owned(),
        None if show_hint || locked.is_some() => self.hint(),
        None => String::new(),
      };
      // the picture view is no place to type (ext): the box steps aside
      let hidden = self.hidden() || self.img_view.is_some();
      let tag = match prompt {
        Some(_) if self.find.on => vec![(t("app.render.tag_find"), crate::ui::theme::yellow())],
        Some(_) => vec![(t("app.render.tag_path"), crate::ui::theme::yellow())],
        None => Vec::new(),
      };
      let reply = self.reply.as_ref().filter(|_| prompt.is_none()).map(|r| &*r.nick);
      // a tab that reads several channels: a chip each, and a reply to one line names its channel in the hint
      let leg_chips = if prompt.is_none() { self.leg_chips() } else { Vec::new() };
      let reply_hint = reply.is_some()
        && self.tabs.get(self.active).is_some_and(|t| t.kind == Kind::Chat && t.multi())
        && self.legs().len() == 1;
      // past what the platform takes, the words go red (ext updateCharCount)
      let typed = &self.line.text;
      let legs: Vec<Platform> = self.legs().into_iter().map(|l| l.0).collect();
      let over = match (prompt, legs.is_empty()) {
        (None, false) => crate::model::sendto::over_at(&legs, typed),
        _ => usize::MAX,
      };
      // near the cap, a n/limit counter (ext #hs-mc-charcount): yellow close to it, red past it
      let count = match (prompt, legs.is_empty()) {
        (None, false) => crate::model::sendto::counter(&legs, typed, crate::model::sendto::limit(&legs)),
        _ => None,
      };
      let count_ink =
        |f| if f == crate::model::sendto::Fill::Over { crate::ui::theme::red() } else { crate::ui::theme::yellow() };
      self.res.fit_logo();
      let bar = input_bar::Bar {
        line: prompt.unwrap_or(&self.line),
        mode: if prompt.is_some() { Mode::Insert } else { self.mode },
        target: &tag,
        hint: &hint,
        // the thread, mentions and whispers hints are lists of keys: they stay on one line
        keys: prompt.is_none() && (self.chain_shown() || matches!(self.kind(), Kind::Mentions | Kind::Whispers)),
        // the no-channels hint is a few things to try: its `·` groups give way, the middle one first, until it is two
        // lines (never cut, the log in at its end stays), so it never takes over a narrow window
        groups: (prompt.is_none() && !self.tabs.iter().any(|t| t.kind == Kind::Chat))
          .then_some(usize::from(self.me.is_none())),
        hint_ink: locked.map_or(crate::ui::theme::fg(), Self::lock_ink),
        over,
        count: count.as_ref().map(|(t, f)| (t.as_str(), count_ink(*f))),
        link: if prompt.is_none() && self.me.is_none() && hint.starts_with(login_hint()) {
          login_hint().len()
        } else {
          0
        },
        link_on: self.hover.link,
        reply,
        reply_hint,
        legs: &leg_chips,
        hot_leg: self.hover.leg,
        edit: self.edit.is_some() && prompt.is_none(),
        blur: bf || above,
        preedit: self.ime.preedit(),
        preedit_caret: self.ime.caret(),
        picker_on: self.picker.is_some() || self.hover.btn,
        upload_on: self.uploading || (prompt.is_some() && !self.find.on) || self.hover.up,
        logo: &self.res.logo,
        label: if hidden { &[] } else { &label },
        showcmd: &showcmd,
        chips: &chips,
        emote: self.res.images.px(crate::ui::res::EMOTE_PX),
        play: self.res.look.animate_emotes,
        sel: prompt.unwrap_or(&self.line).selection(),
      };
      let w = self.body().w;
      let h = if hidden { 0 } else { input_bar::height(&mut self.res.text, &bar, w) };
      if h != self.input_h {
        // the chat area changed size: repaint it whole
        self.input_h = h;
        if let Some(t) = self.tabs.get_mut(self.active) {
          t.view.invalidate();
        }
      }
      if h > 0 {
        let r = self.input_area();
        let (caret, next, hit) = input_bar::draw(&mut self.canvas, &mut self.res.text, &mut self.res.images, r, &bar);
        self.ime_win.area = Some(caret);
        self.login_link = hit.link;
        self.hover.legs = hit.legs.clone();
        self.input_hit = (prompt.is_none() && !self.line.text.is_empty()).then_some(hit);
        self.input_next = next.map(|ms| Instant::now() + anim_wait(ms));
        dirty = Some(r);
      } else {
        self.login_link = None;
        self.hover.legs.clear();
      }
    }
    if let Some(r) = self.sync_pin() {
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    if let Some(r) = self.sync_pred() {
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    if let Some(r) = self.sync_find() {
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    if let Some(r) = self.sync_refuse() {
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    let area = self.chat_area();
    if (self.overlay.is_some()
      || self.hints.is_some()
      || self.tip.is_some()
      || self.media_peek.is_some()
      || self.over_input)
      && let Some(t) = self.tabs.get_mut(self.active)
    {
      // the menu floats over the chat: repaint under it so blits and scrolls leave no ghosts
      t.view.invalidate();
    }
    if std::mem::take(&mut self.bar_dirty) && !self.in_pop() {
      let shown: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.visible(i)).collect();
      let (mode, now) = (self.set.tab_counter, now_ms() / 1000);
      let counts: Vec<String> = shown
        .iter()
        .map(|&i| {
          let active = i == self.active;
          let t = &mut self.tabs[i];
          if t.kind == Kind::Chat { t.count.text(mode, active, now) } else { String::new() }
        })
        .collect();
      self.heat_due = (mode == Counter::Heat && counts.iter().any(|c| !c.is_empty()))
        .then(|| Instant::now() + Duration::from_secs(1));
      let filt: Vec<bool> = (0..self.tabs.len()).map(|i| self.tab_filtered(i)).collect();
      let labels: Vec<TabLabel> = shown
        .iter()
        .zip(&counts)
        .map(|(&i, count)| {
          let t = &self.tabs[i];
          let hot = match t.kind {
            Kind::Mentions => crate::ui::theme::red(),
            Kind::Whispers => crate::ui::theme::cyan(),
            _ if t.event => crate::ui::theme::yellow(),
            _ => crate::ui::theme::fg(),
          };
          // a tab something took over reads `← back` while you look at it (ext takeover.js)
          let back = (t.under.is_some() || self.img_view.is_some()) && i == self.active;
          let name = if back { crate::i18n::t("app.render.back") } else { t.bar_name() };
          let count = if back { "" } else { count.as_str() };
          let cursor = self.rover.as_ref().is_some_and(|r| r.at == i);
          let live = self.live.tab(&t.sources);
          TabLabel {
            name,
            count,
            active: i == self.active,
            unread: !back && (t.unread || t.event),
            hot,
            cursor,
            live,
            temp: t.temp,
            muted: t.sources.first().is_some_and(|(p, k)| self.pings.muted(*p, k)),
            filtered: filt[i],
          }
        })
        .collect();
      let up = self.update_label();
      let mark = self.streamer_mark();
      // the tabs wrap onto more lines when they don't fit: the room the layout keeps follows, then it re-lays out
      let column = matches!(self.set.tab_side, Side::Left | Side::Right);
      let mut grew = false;
      if !column {
        let rows = tab_bar::rows(&mut self.res.text, self.canvas.w, &labels, up.as_deref(), mark);
        grew = rows != self.bar_rows;
        self.bar_rows = rows;
      }
      let bar = self.bar();
      let (gear, keys) = (
        self.hover.gear || self.screen_is(screen::Page::Settings),
        self.hover.keys || self.screen_is(screen::Page::Keys),
      );
      self.bar_hits = tab_bar::draw(
        &mut self.canvas,
        &mut self.res.text,
        bar,
        column,
        &labels,
        if hidden_now { (&label, &showcmd) } else { (&[], "") },
        tab_bar::Hot {
          tab: self.hover.tab,
          plus: self.hover.plus,
          gear,
          keys,
          update: up.as_deref().map(|l| (l, self.hover.update)),
          mark,
        },
      );
      self.bar_map = shown;
      dirty = Some(dirty.map_or(bar, |d| union(d, bar)));
      if grew {
        self.relayout_body();
      }
    }
    if self.res.images.next_tick() {
      self.trim_soon();
    }
    // pictures that failed a while ago get another go: rows that left one out lay out again and ask
    if self.res.images.take_revived() {
      for t in &mut self.tabs {
        t.views().for_each(ChatView::relayout);
      }
      self.wake();
    }
    if self.tour.is_some()
      || self.form.is_some()
      || self.screen.is_some()
      || self.img_view.is_some()
      || self.picker.is_some()
    {
      self.jump_forget();
      self.modbar_forget();
    }
    // the look card leaves the chat showing behind it: the chat paints whole every frame below, the card over it
    let see = self.tour.as_ref().is_some_and(|t| t.see_through());
    if self.tour.is_some() && !see {
      self.next_anim = None;
      if let Some(r) = self.draw_tour() {
        dirty = Some(dirty.map_or(r, |d| union(d, r)));
      }
    } else if self.form.is_some() {
      self.next_anim = None;
      if let Some(r) = self.draw_form() {
        dirty = Some(dirty.map_or(r, |d| union(d, r)));
      }
    } else if self.screen.is_some() {
      self.next_anim = None;
      if let Some(r) = self.draw_screen() {
        dirty = Some(dirty.map_or(r, |d| union(d, r)));
      }
    } else if self.img_view.is_some() {
      if let Some(r) = self.draw_img_view() {
        dirty = Some(dirty.map_or(r, |d| union(d, r)));
      }
    } else if self.picker.is_some() {
      // the picker covers the chat: paint only it
      self.next_anim = None;
      if let Some(r) = self.draw_picker() {
        dirty = Some(dirty.map_or(r, |d| union(d, r)));
      }
    } else {
      let (canvas, res) = (&mut self.canvas, &mut self.res);
      let add = |d: Option<Rect>, r: Rect| Some(d.map_or(r, |d| union(d, r)));
      let (mut full, mut animated, mut ghost, mut painted) = (false, None, 0, false);
      if let Some(t) = self.tabs.get_mut(self.active) {
        let paint = t.view.take_paint(res, area.h);
        // under the look card a paint is never a blit: the card would be carried up with the scrolled lines
        let paint = if see { Paint::Full } else { paint };
        painted = !matches!(paint, Paint::Nothing);
        match paint {
          Paint::Nothing => {}
          Paint::Full => {
            t.view.draw(canvas, res, area, area);
            dirty = add(dirty, area);
            full = true;
          }
          Paint::Append { shift } => {
            canvas.scroll_up(area, shift);
            t.view.scrolled(area, shift);
            t.view.draw(canvas, res, area, Rect::new(area.x, area.bottom() - shift, area.w, shift));
            dirty = add(dirty, area);
            ghost = shift;
          }
        }
        let due = !see && self.next_anim.is_some_and(|t| t <= Instant::now());
        if due && let Some(r) = t.view.animate(canvas, res, area) {
          dirty = add(dirty, r);
          animated = Some(r);
        }
        self.next_anim = t.view.next_anim.filter(|_| !see).map(|ms| Instant::now() + anim_wait(ms));
      } else {
        // no tab, no view to animate: a time left from the last one would ask for a frame for ever
        self.next_anim = None;
        if dirty.is_some() {
          canvas.fill(area, crate::ui::theme::bg());
          dirty = add(dirty, area);
          full = true;
        }
      }
      if ghost > 0
        && let Some(r) = self.modbar_shifted(ghost)
        && let Some(t) = self.tabs.get_mut(self.active)
      {
        t.view.draw(&mut self.canvas, &mut self.res, area, r);
      }
      if self.tabs.get(self.active).is_some()
        && let Some(r) = self.sync_bar(painted)
      {
        dirty = add(dirty, r);
      }
      if let Some(r) = self.sync_modbar(full, animated) {
        dirty = add(dirty, r);
      }
      if let Some(r) = self.sync_jump(full, animated) {
        dirty = add(dirty, r);
      }
    }
    if see && let Some(r) = self.draw_tour() {
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    let mut over: Option<Rect> = None;
    if let Some(r) = self.draw_over_input() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_card() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_menu() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_tab_menu() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_pop() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_peek() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_tag_peek() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_tab_card() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_media_peek() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_tip() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = self.draw_hints() {
      over = Some(over.map_or(r, |o| union(o, r)));
    }
    if let Some(r) = over {
      dirty = Some(dirty.map_or(r, |d| union(d, r)));
    }
    self.over_last = over;
    for t in [self.tip_next, self.input_next].into_iter().flatten() {
      self.next_anim = Some(self.next_anim.map_or(t, |n| n.min(t)));
    }
    for (id, url, h) in self.res.images.take_wanted() {
      // the flood's own pictures are made here, never fetched
      if self.flood.is_some() && crate::fake::is_picture(&url) {
        if self.res.images.loaded(id, h, Ok(crate::fake::picture(&url, h))) {
          self.tabs.iter_mut().for_each(|t| t.views().for_each(ChatView::relayout));
        }
        self.wake();
        continue;
      }
      // a platform's logo is inside the exe: made here, never fetched
      if crate::images::logo::is_logo(&url) {
        if self.res.images.loaded(id, h, crate::images::logo::picture(&url, h)) {
          self.tabs.iter_mut().for_each(|t| t.views().for_each(ChatView::relayout));
          // the box's channel chips wear them too
          self.input_dirty = true;
        }
        self.wake();
        continue;
      }
      self.net.send(Cmd::Image(id, url, h));
    }
    for url in self.res.previews.take_wanted() {
      self.net.send(Cmd::Preview(url));
    }
    for id in self.res.senders.take_wanted() {
      self.net.send(Cmd::Sender(id, None));
    }
    let sets = self.res.personal.take_wanted();
    if !sets.is_empty() {
      self.net.send(Cmd::PersonalSets(sets));
    }
    self.ask_people();
    for id in self.res.cosmetics.take_wanted() {
      self.net.send(Cmd::Cosmetics(id));
    }
    for login in self.res.heats.take_wanted() {
      self.net.send(Cmd::Mark(Ask::Heat(login)));
    }
    for id in self.res.flairs.take_wanted() {
      self.net.send(Cmd::Mark(Ask::Flair(id)));
    }
    for (p, login) in self.res.avatars.take_wanted() {
      self.net.send(Cmd::Avatar(p, login));
    }
    for id in self.res.rooms.take_wanted() {
      self.net.send(Cmd::RoomLogin(id));
    }
    self.present(dirty);
  }

  pub(super) fn present(&mut self, dirty: Option<Rect>) {
    let whole = self.canvas.bounds();
    let dirty = if std::mem::take(&mut self.damage.expose) { Some(whole) } else { dirty };
    #[cfg(test)]
    {
      self.damage.last = dirty;
    }
    let (Some(g), Some(d)) = (&mut self.gfx, dirty) else {
      return;
    };
    let Ok(mut buf) = g.surface.buffer_mut() else { return };
    if buf.len() != self.canvas.px.len() {
      return;
    }
    // a reused buffer is `age` presents old: copy this frame's damage plus what it missed since
    let copy = match buf.age() {
      1 => Some(d),
      2 => self.damage.hist[0].map(|h| union(h, d)),
      _ => None,
    };
    self.damage.hist = [Some(d), self.damage.hist[0]];
    match copy {
      Some(r) => {
        let r = r.intersect(self.canvas.bounds());
        let w = self.canvas.w as usize;
        for y in r.y..r.bottom() {
          let a = y as usize * w + r.x as usize;
          buf[a..a + r.w as usize].copy_from_slice(&self.canvas.px[a..a + r.w as usize]);
        }
      }
      None => buf.copy_from_slice(&self.canvas.px),
    }
    // a fresh buffer carries the whole frame: say so, or the compositor keeps only the damage of it
    let d = if copy.is_none() { whole } else { d };
    let r = softbuffer::Rect {
      x: d.x as u32,
      y: d.y as u32,
      width: NonZeroU32::new(d.w as u32).unwrap_or(NonZeroU32::MIN),
      height: NonZeroU32::new(d.h as u32).unwrap_or(NonZeroU32::MIN),
    };
    if let Err(e) = buf.present_with_damage(&[r]) {
      eprintln!("present: {e}");
    }
  }

  pub(super) fn resize(&mut self, w: u32, h: u32) {
    let (Some(g), Some(nw), Some(nh)) = (&mut self.gfx, NonZeroU32::new(w), NonZeroU32::new(h)) else {
      return;
    };
    if let Err(e) = g.surface.resize(nw, nh) {
      eprintln!("resize: {e}");
      return;
    }
    self.resized(w as i32, h as i32);
  }

  // the canvas at its new size, and everything on it due to paint again
  pub(super) fn resized(&mut self, w: i32, h: i32) {
    self.canvas.resize(w, h);
    self.damage.hist = [None; 2];
    // softbuffer keeps a resized buffer's age though its pixels are new (zeroed): send it all
    self.damage.expose = true;
    self.input_dirty = true;
    // the canvas came back zeroed: everything paints again, not only what changed width (a height-only
    // resize, e.g. a new window tiling beside this one, left the chat black but for its animations)
    let bw = self.body().w;
    for v in self.views_here() {
      v.resize(bw);
      v.invalidate();
    }
    self.pin_bar.sig = Default::default();
    self.pred_bar.sig = Default::default();
    self.find.sig = None;
    self.refuse.sig_reset();
    self.bar_dirty = true;
    self.wake();
  }
}

#[cfg(test)]
impl App {
  // the two buttons at the end of the input bar: where the logo's own colours are drawn
  pub(crate) fn button_rects(&self) -> [Rect; 2] {
    let (a, row) = (self.input_area(), self.res.text.last_row());
    [crate::ui::input_bar::button(a, row), crate::ui::input_bar::upload_button(a, row)]
  }

  // `inked` for the text: the whole canvas but the buttons
  pub(crate) fn text_inked(&self, ink: u32) -> usize {
    self.canvas.inked_outside(&self.button_rects(), ink)
  }
}
