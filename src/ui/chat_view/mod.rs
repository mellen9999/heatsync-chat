// virtualized chat rows: heights for every row, layouts only for rows on screen. this file is the view's
// state and its public api; layout.rs turns a line into a row, draw.rs paints rows and the repaints of
// what animates, hit.rs answers what is under the pointer
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use super::canvas::Rect;
use super::name_art::ArtKey;
use super::res::Res;
use super::scrollbar;
use super::text::TextLayout;
use super::theme;
use crate::cosmetics::id::PaintId;
use crate::cosmetics::paint::Paint as NamePaint;
use crate::emotes::block::Scope;
use crate::emotes::mods::Fx;
use crate::images::ImgId;
use crate::model::filter;
use crate::model::find::Find;
use crate::model::hsorigin::Sends;
use crate::model::links::Link;
use crate::model::mark::Mark;
use crate::model::markup::Style;
use crate::model::message::{Kind, Message, Platform, flag};
use crate::model::platfilter;
use crate::util::time::now_ms;

// one emote slot in a line; zero-width overlays stack on the base image
struct EmoteBox {
  img: ImgId,
  zw: Vec<ImgId>,
  // the body words of those overlays, same order
  zw_words: Vec<(u32, u32)>,
  // tile color behind the image (ffz badges)
  bg: Option<u32>,
  // byte range of the word in the message body; 0..0 for badges
  word: (u32, u32),
  // blocked: the image is never drawn or fetched, a dashed outline holds the slot
  blocked: bool,
  // a hidden emote (the viewer's content switches): its category word and colour. a dashed box of that colour
  // holds the slot with the word inside; the picture is never asked for
  stub: Option<(&'static str, u32)>,
  // a name's picture: what stands in until it is drawn (or when there is none)
  stand_in: Option<(char, u32)>,
  // an emoji under the images (an overlay emote sent right after it, like the ext): drawn first
  glyph: Option<Box<str>>,
  // the body word of that emoji as written (`🌐0` for a base that is the emoji of one)
  glyph_word: (u32, u32),
  // emoji drawn on top of the stack (`🌐0`), each after that many of the pictures, and the body words they were
  over: Vec<(u8, Box<str>)>,
  over_words: Vec<(u32, u32)>,
  // the modifiers typed after a layer (`Kappa w!`): the layer (0 = the base) and what they add up to
  fx: Vec<(u8, Fx)>,
  // the modifier words that changed it (`w!`, `ffzX`), as byte ranges of the body in the order they act: the
  // hover popup names them
  mods: Vec<(u32, u32)>,
}

// an emote under the pointer
pub struct EmoteHit {
  pub name: Box<str>,
  pub url: Box<str>,
  pub zero_width: bool,
  pub scope: Scope,
  // the zero-width overlays drawn on it, bottom to top (a blocked one is not drawn, so not here)
  pub over: Vec<Layer>,
  // the modifier words on it, as typed (`w!`, `ffzX`), for the hover popup to name
  pub mods: Vec<Box<str>>,
  // what they do to each layer of it (0 = the base), as the line draws it: the popup previews the same
  pub fx: Vec<(u8, Fx)>,
  // a hidden emote's category word: it has no picture to show, only its name
  pub hidden: Option<&'static str>,
}

// one piece of a stacked emote
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Layer {
  pub name: Box<str>,
  pub url: Box<str>,
  pub scope: Scope,
}

// a username wearing a 7tv paint: where the shaded bitmap goes (layout coords)
struct PaintedName {
  uid: PaintId,
  nick: Box<str>,
  color: u32,
  paint: Arc<NamePaint>,
  x: f32,
  w: f32,
  baseline: f32,
  // the row keeps room for the plate's overhang (a scene's plate reaches past the name): drawn whole
  hang: bool,
}

// a person named in a line's words: where the name sits in the laid-out text, who, and their paint
struct Mention {
  range: std::ops::Range<usize>,
  // lowercase, without the `@`
  login: Box<str>,
  color: u32,
  paint: Option<PaintId>,
  // the paint it wears, once their cosmetics are here
  art: Option<Arc<NamePaint>>,
  // a scene's plate reaches past the name and the row kept room for it (4px before and after, as the site's
  // margin gives an inline painted mention): drawn whole
  hang: bool,
}

// what a line's words gave: its links, where their text sits, the people named, and its marked runs
type Words = (Vec<Link>, Vec<(std::ops::Range<usize>, usize)>, Vec<Mention>, Vec<(std::ops::Range<usize>, Style)>);

struct Laid {
  layout: TextLayout,
  // px of black plate either side of the name on a filled row (0 = none): the name stays readable on any fill
  cut: i32,
  // the laid-out text as it was set (a pick of it is read back from here), and where each emote box sits in
  // it: its byte and its box
  text: Box<str>,
  at: Vec<(usize, u64)>,
  // where the name sits in the laid-out text (empty for notices)
  nick: std::ops::Range<usize>,
  // the feed's ▲ and the post's own >>id (empty on every other line)
  vote: std::ops::Range<usize>,
  thread: std::ops::Range<usize>,
  // a reply's `↪@name words` line (the chain it opens)
  hdr: std::ops::Range<usize>,
  // a feed post's media: its `[img]` tag, the held box's button, and the frames drawn around them
  media: std::ops::Range<usize>,
  reveal: std::ops::Range<usize>,
  // an automod hold's allow and deny buttons
  allow: std::ops::Range<usize>,
  deny: std::ops::Range<usize>,
  // `>>id` written in the words: where, and the post (server id) it names
  refs: Vec<(std::ops::Range<usize>, Box<str>)>,
  // `#tag` in the words: where, and the tag
  tags: Vec<(std::ops::Range<usize>, Box<str>)>,
  // a #tag in a went-live title (before the words): magenta, on a black plate when the row is filled
  plates: Vec<std::ops::Range<usize>>,
  frames: Vec<(std::ops::Range<usize>, Frame)>,
  // a feed post's reaction chips
  chips: Vec<react::Spot>,
  // the post's pictures, asked for at draw time like `embed`
  pics: Vec<ImgId>,
  // the pictures that are a video's still (a ▶ over them), and what a click plays
  plays: Vec<(ImgId, Box<str>)>,
  boxes: Vec<EmoteBox>,
  // names wearing a paint: the sender's and any mentioned in the words
  names: Vec<PaintedName>,
  // people named in the words (`@bob`, or `bob` once bob has spoken), in text order
  mentions: Vec<Mention>,
  // the line's inline picture, asked for at draw time (never for rows only measured)
  embed: Option<ImgId>,
  // links in the words, and where each one's text sits in the laid-out text
  links: Vec<Link>,
  link_runs: Vec<(std::ops::Range<usize>, usize)>,
  // a picture mark that links (youtube's logo on its own line): its emote box, and the video a click on it opens
  mark_links: Vec<(u64, Box<str>)>,
  // every platform logo in the row's mark: its emote box and the platform's name, the words a hover says
  mark_names: Vec<(u64, &'static str)>,
  // a feed post's underlined runs (vt320 underline), merged and in text order
  unders: Vec<std::ops::Range<usize>>,
}

#[derive(Clone, Copy)]
enum Frame {
  // the held box: the dashed cyan the ext's flagged things wear
  Held,
  // its button: 1px white
  Button,
  // an automod hold's allow / deny: 1px yellow (ext .hs-mc-automod-btn)
  Hold,
  // a cheer's `N bits`: 1px twitch color
  Bits,
  // a badge as a word: 1px in its own color
  Chip(u32),
}

struct Row {
  // parity drives zebra; backfill counts down from 0 so stripes stay alternating
  seq: i64,
  msg: Message,
  height: i32,
  laid: Option<Box<Laid>>,
  // the filters' verdict (model::filter HIDDEN / MUTED / MARKED), kept off the data so it can change
  look: u8,
  // the tab's search doesn't match this line: out of sight like a filtered one
  miss: bool,
  // another feed's copy of a send this view already shows: out of sight
  folded: bool,
}

impl Row {
  fn hidden(&self) -> bool {
    self.look & filter::HIDDEN != 0 || self.miss || self.folded
  }

  fn muted(&self) -> bool {
    self.look & filter::MUTED != 0
  }

  // a folded run of timeouts: a click or enter opens it
  fn run(&self) -> Option<&crate::model::runs::Run> {
    self.msg.x.as_ref().and_then(|x| x.run.as_deref()).filter(|r| r.many())
  }
}

// an animated emote currently on screen: redrawn alone when its frame flips
struct Anim {
  rect: Rect,
  bg: u32,
  imgs: Vec<ImgId>,
  glyph: Option<Box<str>>,
  over: Vec<(u8, Box<str>)>,
  fx: Vec<(u8, Fx)>,
  // which frames of its pictures are on the canvas now (0: none yet): a tick that finds the same ones repaints nothing
  shown: u64,
}

// an animated painted name on screen: redrawn alone on its tick, only while it is in view
struct NameAnim {
  rect: Rect,
  bg: u32,
  key: ArtKey,
  // motion effects tick at the display cap, a scene alone at the ext's 24 steps a second
  smooth: bool,
  // a picture paint that moves: its picture and the ms until its frame changes (it ticks then, at the display cap
  // at the soonest, and repaints only when the frame is another one)
  pic: Option<(crate::images::ImgId, u32)>,
}

const TICK_SMOOTH_MS: u32 = 33;
const TICK_SCENE_MS: u32 = 42;

impl NameAnim {
  // ms until this name wants its next frame: a picture paint when its picture turns (never faster than the display
  // cap), motion effects at the cap, a scene alone at its own step
  fn tick_ms(&self) -> u32 {
    match self.pic {
      Some((_, flip)) => flip.max(TICK_SMOOTH_MS),
      None if self.smooth => TICK_SMOOTH_MS,
      None => TICK_SCENE_MS,
    }
  }
}

// animation repaint ceiling: the screen's own ~60fps, so a file that flips every 20ms plays at its 50fps and a
// 40ms one at 25: the pictures set the pace, the cap only stops a file asking for more than a screen shows. it was
// 30fps (33ms), which showed every 20ms frame at about 30 draws a second, a third of its frames skipped. a draw
// repaints only the pictures whose frame changed (`draw::animate`), so the faster tick costs nothing for the rest
const ANIM_MIN_MS: u32 = 16;

// when the next repaint of a moving picture is due, from the ms until its next frame
pub(crate) fn anim_wait(ms: u32) -> std::time::Duration {
  std::time::Duration::from_millis(ms.max(ANIM_MIN_MS) as u64)
}

// someone under the pointer: where (line, text offset: tells two spots on a line apart) and who
#[derive(Debug, PartialEq, Eq)]
pub struct WhoHit {
  pub seq: i64,
  pub start: usize,
  // None = the line's sender
  pub mention: Option<Mentioned>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Mentioned {
  pub login: Box<str>,
  pub color: u32,
  pub paint: Option<PaintId>,
}

pub struct ChatView {
  pub channel: Box<str>,
  // the tab's youtube channel and live video (see Opts::yt)
  yt_chan: Box<str>,
  yt_video: Box<str>,
  rows: VecDeque<Row>,
  cap: usize,
  seq_back: i64,
  // when /lclear last emptied this view: history and gap-fills older than it do not bring lines back
  cleared_at: i64,
  pub width: i32,
  // px scrolled up from the bottom; 0 = pinned to newest
  scroll: i32,
  // rows appended since the last draw, for the scroll-blit fast path
  pending: usize,
  // lines that arrived (and showed) while scrolled up; the jump bar's count, zero once back at the bottom
  unread: usize,
  // something above the newest rows changed: next frame repaints everything
  stale: bool,
  // the pointer resting on an emote, a name or a link holds the list still (hold.rs)
  hold: hold::Hold,
  anims: Vec<Anim>,
  name_anims: Vec<NameAnim>,
  // ms until the soonest on-screen animation flips
  pub next_anim: Option<u32>,
  pub zebra: bool,
  pub timestamps: bool,
  // [T]/[K]/[Y] before each line once a tab merges platforms
  pub tags: bool,
  // the line picked with `v` / a click (by seq), outlined; replies and actions act on it
  selected: Option<i64>,
  // text picked by dragging across lines (select.rs): copied with ctrl-c
  pick: Option<select::Pick>,
  // visual mode: the line the stretch began on (visual.rs)
  visual: Option<visual::Visual>,
  // the inline button the pointer is on (its line's seq and where its words start): drawn reversed
  hot: Option<(i64, usize)>,
  // the sends already shown here: another feed's copy of one folds out of sight (model::hsorigin)
  sends: Sends,
  // the last line read (by seq) when the tab was left at the bottom: a red line is drawn under it.
  // it only moves when the tab is left again; once its line is trimmed off, nothing matches and it hides
  last_read: Option<i64>,
  // a list read from the top (the feed, newest first): `scroll` counts px down from the first row
  // instead of up from the last, and it never auto-follows
  pub top: bool,
  view_h: i32,
  // dim text shown while there are no lines (what this tab is for, or why it is empty)
  empty: Box<str>,
  // a channel tab: the chat filters (hide bots, mutes, blocks…) apply to its lines
  pub filtered: bool,
  // people hidden in this tab only (/hide name); gone on restart, like the ext
  tab_hidden: HashSet<Box<str>>,
  // platforms whose lines this tab hides (model::platfilter bits): a view choice, nothing is deleted
  hide_plat: u8,
  // people the channel's crowd muted (model::crowd, a switch): their lines stay out of this tab
  crowd: HashSet<Box<str>>,
  // the text of the last line shown, for hide duplicates
  last_text: Box<str>,
  // the search typed with / or ctrl-f: only matching lines show, hits in reverse video
  search: Option<Find>,
}

pub enum Paint {
  Nothing,
  // rows appended while pinned: blit up by `shift`, draw only the freed strip
  Append { shift: i32 },
  Full,
}

const MARK_W: i32 = 2;
// narrowest width a row lays out at: a transient 0 (view born before the first resize) must not wrap one word per line
const MIN_W: i32 = 160;

// the room a line resolves its emotes and badges against: its own when copied into another tab, an extra
// channel's own when the tab reads several, else the tab's
fn room<'a>(m: &'a Message, tab: &'a str) -> &'a str {
  let x = m.x.as_deref();
  x.map(|x| &*x.chan).filter(|c| !c.is_empty()).or(x.map(|x| &*x.leg).filter(|c| !c.is_empty())).unwrap_or(tab)
}

// what a row's layout depends on besides the line itself
#[derive(Clone, Copy)]
struct Opts<'a> {
  ts: bool,
  tags: bool,
  find: Option<&'a Find>,
  // the tab's youtube channel (a UC id or handle) and the video its newest line was said in: where youtube's logo
  // links on a line that names neither of its own
  yt: (&'a str, &'a str),
}

// built from fields, not a method, so a row can be borrowed mutably next to it
macro_rules! opts {
  ($v:expr) => {
    $crate::ui::chat_view::Opts {
      ts: $v.timestamps,
      tags: $v.tags,
      find: $v.search.as_ref(),
      yt: (&$v.yt_chan, &$v.yt_video),
    }
  };
}

mod clear;
mod crowd;
mod draw;
mod enrich;
mod fill;
mod gif;
mod heat;
mod hit;
mod hold;
mod layout;
// rows laid out on this thread so far (tests count them)
#[cfg(test)]
pub(crate) fn layouts() -> u32 {
  layout::LAYOUTS.with(|n| n.get())
}
mod hints;
mod marks;
mod modify;
#[cfg(test)]
pub(crate) mod parity;
mod react;
mod refs;
mod select;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_badge;
#[cfg(test)]
pub(crate) mod tests_big;
#[cfg(test)]
mod tests_cheer;
#[cfg(test)]
mod tests_cw;
#[cfg(test)]
mod tests_gif;
#[cfg(test)]
mod tests_mods;
#[cfg(test)]
mod tests_own;
#[cfg(test)]
mod tests_paintpic;
#[cfg(test)]
mod tests_select;
#[cfg(test)]
mod tests_space;
#[cfg(test)]
mod tests_stamp;
#[cfg(test)]
mod tests_tag;
mod visual;
mod words;

pub use draw::{blit_fx, blit_fx_at, blit_layer, emoji_glyph};
use layout::layout_row;

impl ChatView {
  pub fn new(cap: usize, channel: Box<str>) -> Self {
    Self {
      channel,
      yt_chan: "".into(),
      yt_video: "".into(),
      rows: VecDeque::with_capacity(cap.min(1024)),
      cap,
      seq_back: 0,
      cleared_at: 0,
      width: MIN_W,
      scroll: 0,
      pending: 0,
      unread: 0,
      stale: true,
      hold: hold::Hold::default(),
      anims: Vec::new(),
      name_anims: Vec::new(),
      next_anim: None,
      zebra: true,
      timestamps: true,
      tags: false,
      selected: None,
      pick: None,
      visual: None,
      hot: None,
      sends: Sends::default(),
      last_read: None,
      top: false,
      view_h: 0,
      empty: "".into(),
      filtered: false,
      tab_hidden: HashSet::new(),
      hide_plat: 0,
      crowd: HashSet::new(),
      last_text: "".into(),
      search: None,
    }
  }

  // an empty view that reads like this one (room, look, filters, hidden people): a reply chain over the tab
  pub fn sibling(&self, cap: usize) -> Self {
    let mut v = Self::new(cap, self.channel.clone());
    (v.zebra, v.timestamps, v.tags, v.filtered) = (self.zebra, self.timestamps, self.tags, self.filtered);
    v.tab_hidden = self.tab_hidden.clone();
    v.hide_plat = self.hide_plat;
    v.crowd = self.crowd.clone();
    v.resize(self.width);
    v
  }

  #[cfg(test)]
  pub fn empty_text(&self) -> &str {
    &self.empty
  }

  pub fn set_empty(&mut self, text: &str) {
    if *self.empty != *text {
      self.empty = text.into();
      self.stale = true;
    }
  }

  pub fn len(&self) -> usize {
    self.rows.len()
  }

  // the words of every line, oldest first (probes)
  #[cfg(test)]
  pub fn bodies(&self) -> Vec<String> {
    self.rows.iter().map(|r| r.msg.body.to_string()).collect()
  }

  // the said lines on screen (not folded or filtered away)
  #[cfg(test)]
  pub fn shown_msgs(&self) -> impl Iterator<Item = &Message> {
    self.rows.iter().filter(|r| !r.hidden() && r.msg.kind.said()).map(|r| &r.msg)
  }

  /// a theme changed: what the rows stored of the old palette (a mark's ink, an edge, a no-colour name) takes
  /// the new one, so a feed, inbox or whisper row made before it recolours with the rest. laid out again by the caller
  pub fn recolour(&mut self, was: &crate::ui::theme::Was) {
    for r in &mut self.rows {
      r.msg.color = was.name(r.msg.color);
      if let Some(x) = r.msg.x.as_mut() {
        x.edge = was.now(x.edge);
        x.head.iter_mut().chain(x.tail.iter_mut()).for_each(|s| s.ink = was.now(s.ink));
      }
    }
  }

  pub fn push(&mut self, msg: Message) {
    if self.rows.len() == self.cap {
      self.rows.pop_front();
    }
    self.seq_back += 1;
    let look = self.look_of(&msg);
    let miss = self.missed(&msg);
    let folded = self.fold_of(&msg);
    let said_in = self.learn_video(&msg);
    self.rows.push_back(Row { seq: self.seq_back, msg, height: 0, laid: None, look, miss, folded });
    self.pending += 1;
    self.settle_joined(heat::LEG_ROWS);
    if said_in {
      self.relink();
    }
  }

  // the tab's youtube channel is these keys (the first youtube leg, as the tabs name it). rows that wear the youtube
  // logo and name no link of their own are laid out again when it changed
  pub fn set_youtube(&mut self, chan: &str) {
    if *self.yt_chan == *chan {
      return;
    }
    self.yt_chan = chan.into();
    self.yt_video = "".into();
    self.relink();
  }

  // a live youtube line of the tab's channel names the video it was said in: that is the tab's live video. true when
  // it is the first one the tab learns (rows laid out before it have a link to gain)
  fn learn_video(&mut self, m: &Message) -> bool {
    let Some(x) = m.x.as_deref().filter(|x| m.platform == Platform::Youtube && !x.video.is_empty()) else {
      return false;
    };
    if self.yt_chan.is_empty() || !self.yt_chan.eq_ignore_ascii_case(&x.ytchan) || *self.yt_video == *x.video {
      return false;
    }
    let first = self.yt_video.is_empty();
    self.yt_video = x.video.clone();
    first
  }

  // rows that draw the youtube logo are laid out again: the link it needs has changed
  fn relink(&mut self) {
    for r in self.rows.iter_mut().filter(|r| Mark::drawn(&r.msg).contains(&Mark::Youtube)) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // a timeout or ban row: with `fold` on, it joins the timeout row just above it (that row, and only a row
  // like it: a chat line between them ends the run). nothing is added, so a fold costs one look at the last row
  pub fn push_act(&mut self, msg: Message, fold: bool) {
    let inc = msg.x.as_ref().and_then(|x| x.run.as_deref());
    if let (true, Some(inc), Some(last)) = (fold, inc, self.rows.back_mut())
      && let Some(run) = last.msg.x.as_mut().and_then(|x| x.run.as_deref_mut())
    {
      run.add(inc);
      Self::reword(last);
      self.stale = true;
      return;
    }
    self.push(msg);
  }

  // the row says what its run says, in the run's ink
  fn reword(r: &mut Row) {
    let Some(run) = r.msg.x.as_deref().and_then(|x| x.run.as_deref()) else { return };
    r.msg.body = run.text().into();
    r.msg.color = if run.red() { theme::red() } else { theme::green() };
    Self::touch(r);
  }

  // open or close the run under y (a click on it). false = no run there
  pub fn toggle_run_at(&mut self, area: Rect, y: i32, res: &mut Res) -> bool {
    let mut bottom = self.edge(area, res);
    for i in (0..self.rows.len()).rev() {
      if bottom <= area.y {
        break;
      }
      let top = bottom - self.height_at(i, res);
      if y >= top && y < bottom {
        return self.toggle_run(i);
      }
      bottom = top;
    }
    false
  }

  // enter on the picked row
  pub fn toggle_run_picked(&mut self) -> bool {
    self.selected.and_then(|s| self.index_of(s)).is_some_and(|i| self.toggle_run(i))
  }

  // is the picked row a run (enter opens it)
  pub fn picked_run(&self) -> bool {
    self.selected.and_then(|s| self.index_of(s)).is_some_and(|i| self.rows[i].run().is_some())
  }

  fn toggle_run(&mut self, i: usize) -> bool {
    let r = &mut self.rows[i];
    if r.run().is_none() {
      return false;
    }
    if let Some(run) = r.msg.x.as_mut().and_then(|x| x.run.as_deref_mut()) {
      run.open = !run.open;
    }
    Self::reword(r);
    self.stale = true;
    true
  }

  // when the oldest line here was said
  pub fn oldest_ts(&self) -> Option<i64> {
    self.rows.front().map(|r| r.msg.ts)
  }

  // history arrives after live lines may already be showing, and a merged tab gets one batch per platform:
  // each line goes where its time puts it, so twitch, kick and youtube history interleave instead of
  // stacking in arrival order. a line we already have (same id) is skipped
  // returns (put in, already here, older than a clear)
  pub fn prepend(&mut self, history: Vec<Message>) -> (usize, usize, usize) {
    let have: HashSet<&str> = self.rows.iter().map(|r| &*r.msg.id).filter(|id| !id.is_empty()).collect();
    let (mut here, mut cleared) = (0, 0);
    let fresh: Vec<Message> = history
      .into_iter()
      .filter(|m| {
        let (old, dup) = (m.ts < self.cleared_at, !m.id.is_empty() && have.contains(&*m.id));
        (here, cleared) = (here + usize::from(!old && dup), cleared + usize::from(old));
        !old && !dup
      })
      .collect();
    let put = fresh.len();
    self.slot_in(fresh);
    (put, here, cleared)
  }

  // lines that landed while the feed was down, fetched once it was back: each goes where its time puts it
  // among the lines already here (new ones may have come in since), and one we already have (same id) is
  // skipped. an older line than the oldest shown is history's job, not a gap's. returns how many went in
  pub fn fill_gap(&mut self, msgs: Vec<Message>) -> usize {
    let mut have: HashSet<Box<str>> = self.rows.iter().map(|r| r.msg.id.clone()).filter(|id| !id.is_empty()).collect();
    let oldest = self.rows.front().map(|r| r.msg.ts);
    let fresh: Vec<Message> = msgs
      .into_iter()
      .filter(|m| {
        m.ts >= self.cleared_at && !m.id.is_empty() && oldest.is_none_or(|t| m.ts >= t) && have.insert(m.id.clone())
      })
      .map(|mut m| {
        m.flags |= flag::HISTORY;
        m
      })
      .collect();
    let n = fresh.len();
    self.slot_in(fresh);
    n
  }

  // merge lines from earlier in time into the rows by timestamp (one pass; a line goes in front of the first
  // row newer than it). seq stays one unbroken run (index_of counts on it): when every new line is older
  // than every row (plain history) the rows keep their numbers, else the ones after a slotted-in line move
  // up. over the cap, the oldest go
  fn slot_in(&mut self, mut fresh: Vec<Message>) {
    if fresh.is_empty() {
      return;
    }
    fresh.sort_by_key(|m| m.ts);
    let base = self.rows.front().map_or(self.seq_back + 1, |r| r.seq) - fresh.len() as i64;
    let picked = self.selected;
    let old = std::mem::take(&mut self.rows);
    let mut rows = VecDeque::with_capacity(old.len() + fresh.len());
    let mut fresh = fresh.into_iter().peekable();
    let mut moved = None;
    for r in old {
      while let Some(m) = fresh.next_if(|m| m.ts < r.msg.ts) {
        let (miss, folded) = (self.missed(&m), self.fold_of(&m));
        rows.push_back(Row { seq: 0, msg: m, height: 0, laid: None, look: 0, miss, folded });
      }
      if picked == Some(r.seq) {
        moved = Some(rows.len());
      }
      rows.push_back(r);
    }
    for m in fresh {
      let (miss, folded) = (self.missed(&m), self.fold_of(&m));
      rows.push_back(Row { seq: 0, msg: m, height: 0, laid: None, look: 0, miss, folded });
    }
    let drop = rows.len().saturating_sub(self.cap);
    rows.drain(..drop);
    for (i, r) in rows.iter_mut().enumerate() {
      r.seq = base + (drop + i) as i64;
    }
    self.seq_back = base + (drop + rows.len()) as i64 - 1;
    self.selected = moved.and_then(|p| p.checked_sub(drop)).map(|p| base + (drop + p) as i64);
    self.rows = rows;
    self.settle_joined(usize::MAX);
    self.refilter();
    self.stale = true;
  }

  // the search says this line is not one of its matches
  fn missed(&self, m: &Message) -> bool {
    self.search.as_ref().is_some_and(|f| !f.test(&m.nick, &m.login, &m.body))
  }

  // start, change or (empty query) end the search: lines that don't match go out of sight. returns how
  // many lines show. a picked line stays on screen; otherwise the view goes to the newest
  pub fn set_search(&mut self, q: &str, res: &mut Res, view_h: i32) -> usize {
    self.search = Find::compile(q);
    let find = self.search.as_ref();
    for r in &mut self.rows {
      r.miss = find.is_some_and(|f| !f.test(&r.msg.nick, &r.msg.login, &r.msg.body));
      Self::touch(r);
    }
    self.stale = true;
    match self.selected.and_then(|s| self.index_of(s)) {
      Some(i) if !self.rows[i].hidden() => self.reveal(i, res, view_h),
      _ => {
        self.selected = None;
        self.scroll = 0;
      }
    }
    self.found()
  }

  pub fn searching(&self) -> bool {
    self.search.is_some()
  }

  // lines on show (system notices don't count as matches)
  pub fn found(&self) -> usize {
    self.rows.iter().filter(|r| !r.hidden() && r.msg.kind.said()).count()
  }

  // n / N: the next or previous match, wrapping; (place, of) for the status line. starts at the oldest (n)
  // or newest (N) like the ext
  pub fn search_step(&mut self, dir: i32, res: &mut Res, view_h: i32) -> Option<(usize, usize)> {
    let hits: Vec<usize> =
      (0..self.rows.len()).filter(|&i| !self.rows[i].hidden() && self.rows[i].msg.kind.said()).collect();
    let n = hits.len() as i32;
    if n == 0 {
      return None;
    }
    let cur = self.selected.and_then(|s| self.index_of(s)).and_then(|i| hits.iter().position(|&h| h == i));
    let k = match cur {
      Some(c) => (c as i32 + dir).rem_euclid(n),
      None if dir > 0 => 0,
      None => n - 1,
    };
    let i = hits[k as usize];
    self.selected = Some(self.rows[i].seq);
    self.reveal(i, res, view_h);
    Some((k as usize + 1, n as usize))
  }

  // the filters' verdict on a new line (a list tab shows everything)
  fn look_of(&mut self, m: &Message) -> u8 {
    if !self.filtered {
      return 0;
    }
    let plat = self.plat_look(m);
    let (hid, last) = (&self.tab_hidden, &mut self.last_text);
    plat | filter::with(|f| f.judge(m, &self.channel, now_ms(), hid, last))
  }

  // a line of a platform this tab hides (notices and stream lines are never filtered)
  fn plat_look(&self, m: &Message) -> u8 {
    if self.hide_plat & platfilter::bit(m.platform) != 0 && m.kind.said() || crowd::hides(&self.crowd, m) {
      filter::HIDDEN
    } else {
      0
    }
  }

  // this tab hides the platform's lines: a copy of a send from it is no copy anyone can see
  pub fn hides_platform(&self, p: Platform) -> bool {
    self.hide_plat & platfilter::bit(p) != 0
  }

  // the platforms this tab hides changed: every line is judged again
  pub fn set_hidden_platforms(&mut self, bits: u8) {
    if self.hide_plat != bits {
      self.hide_plat = bits;
      self.refilter();
    }
  }

  // the rules changed: judge every line again, oldest first
  pub fn refilter(&mut self) {
    if !self.filtered {
      return;
    }
    let now = now_ms();
    let mut last: Box<str> = "".into();
    let mut changed = false;
    filter::with(|f| {
      for r in &mut self.rows {
        let look = f.judge(&r.msg, &self.channel, now, &self.tab_hidden, &mut last)
          | if self.hide_plat & platfilter::bit(r.msg.platform) != 0 && r.msg.kind.said()
            || crowd::hides(&self.crowd, &r.msg)
          {
            filter::HIDDEN
          } else {
            0
          };
        if look != r.look {
          r.look = look;
          Self::touch(r);
          changed = true;
        }
      }
    });
    self.last_text = last;
    if changed {
      // a hidden line can't stay selected
      if self.selected.and_then(|s| self.index_of(s)).is_some_and(|i| self.rows[i].hidden()) {
        self.selected = None;
      }
      self.stale = true;
    }
  }

  // /hide name and /unhide name: this tab only
  pub fn hidden_user(&self, who: &str) -> bool {
    self.tab_hidden.contains(&filter::key(who))
  }

  // everyone hidden in this tab, sorted
  pub fn hidden_users(&self) -> Vec<Box<str>> {
    let mut v: Vec<Box<str>> = self.tab_hidden.iter().cloned().collect();
    v.sort_unstable();
    v
  }

  pub fn hide_user(&mut self, who: &str, hide: bool) -> bool {
    let k = filter::key(who);
    let changed = if hide { self.tab_hidden.insert(k) } else { self.tab_hidden.remove(&k) };
    if changed {
      self.refilter();
    }
    changed
  }

  fn touch(r: &mut Row) {
    r.laid = None;
    r.height = 0;
  }

  // a went-live or switch row another platform told too: it wears that platform's mark as well, where it stands
  // (what a lookup taught the row since stays)
  pub fn join_row(&mut self, row: &str, also: &[Platform]) -> bool {
    let Some(r) = self.rows.iter_mut().rev().find(|r| r.msg.x.as_ref().is_some_and(|x| &*x.row == row)) else {
      return false;
    };
    r.msg.extra().also = also.into();
    Self::touch(r);
    self.stale = true;
    true
  }

  // swap a line for a new version of itself (a vote landed, a send settled); the selection stays
  pub fn replace(&mut self, id: &str, m: Message) -> bool {
    let Some(i) = self.rows.iter().position(|r| &*r.msg.id == id) else { return false };
    let look = if self.filtered {
      filter::with(|f| f.judge(&m, &self.channel, now_ms(), &self.tab_hidden, &mut "".into()))
        | if crowd::hides(&self.crowd, &m) { filter::HIDDEN } else { 0 }
    } else {
      0
    };
    let miss = self.missed(&m);
    let r = &mut self.rows[i];
    r.msg = m;
    r.look = look;
    r.miss = miss;
    Self::touch(r);
    self.stale = true;
    true
  }

  // an automod hold's row moved on (asked, settled, lapsed): every row of it, in place
  pub fn set_held(&mut self, id: &str, state: &crate::model::held::State) -> bool {
    let mut hit = false;
    for r in &mut self.rows {
      if let Some(h) = r.msg.x.as_mut().and_then(|x| x.held.as_mut()).filter(|h| &*h.id == id)
        && h.state != *state
      {
        h.state = state.clone();
        Self::touch(r);
        hit = true;
      }
    }
    self.stale |= hit;
    hit
  }

  // swap the whole list for a new one (a list that changes under the reader): the scroll stays and
  // the selection follows its line by id
  pub fn reload(&mut self, msgs: Vec<Message>) {
    let keep = self.selected().map(|m| m.id.clone()).filter(|id| !id.is_empty());
    let scroll = self.scroll;
    self.clear();
    self.scroll = scroll;
    for m in msgs {
      self.seq_back += 1;
      let (miss, folded) = (self.missed(&m), self.fold_of(&m));
      self.rows.push_back(Row { seq: self.seq_back, msg: m, height: 0, laid: None, look: 0, miss, folded });
    }
    while self.rows.len() > self.cap {
      self.rows.pop_back();
    }
    self.settle_joined(usize::MAX);
    self.refilter();
    self.selected = keep.and_then(|id| self.rows.iter().find(|r| *r.msg.id == *id).map(|r| r.seq));
  }

  // forget every line (a list reloading)
  pub fn clear(&mut self) {
    self.rows.clear();
    self.anims.clear();
    self.name_anims.clear();
    self.selected = None;
    self.pick = None;
    self.visual = None;
    self.scroll = 0;
    self.pending = 0;
    self.unread = 0;
    self.last_read = None;
    self.seq_back = 0;
    self.sends = Sends::default();
    self.stale = true;
  }

  // /lclear: forget every line, and keep forgetting the ones older than now that history or a gap-fill brings
  pub fn clear_here(&mut self) {
    self.clear();
    self.cleared_at = now_ms();
  }

  // one of the recent lines `f` picks is here (every one is asked: `f` may note what it sees)
  pub fn recent_any(&self, f: impl Fn(&Message) -> bool) -> bool {
    self.rows.iter().rev().take(60).fold(false, |any, r| f(&r.msg) | any)
  }

  // the recent lines `f` picks stand for two or more legs of one send now (a copy of it folded into them): [H]
  pub fn mark_legs(&mut self, joiner: Platform, f: impl Fn(&Message) -> bool) -> bool {
    let mut any = false;
    for r in self.rows.iter_mut().rev().take(60).filter(|r| !r.msg.x.as_ref().is_some_and(|x| x.multi) && f(&r.msg)) {
      let own = r.msg.platform;
      let x = r.msg.extra();
      x.multi = true;
      x.stand_for(own, joiner);
      Self::touch(r);
      any = true;
    }
    self.stale |= any;
    any
  }

  // a twitch chatter's numeric id, from their latest line here
  pub fn user_id_of(&self, login: &str) -> Option<Box<str>> {
    let r = self.rows.iter().rev().find(|r| &*r.msg.login == login && !r.msg.user_id.is_empty())?;
    Some(r.msg.user_id.clone())
  }

  // recent chatters, newest first (tab-complete after `@`)
  pub fn chatters(&self) -> Vec<&str> {
    let mut seen = HashSet::new();
    self
      .rows
      .iter()
      .rev()
      .filter(|r| r.msg.kind.said() && !r.msg.nick.is_empty())
      .map(|r| &*r.msg.nick)
      .filter(|n| seen.insert(*n))
      .take(300)
      .collect()
  }

  // who spoke here since `since` (ms), newest first, at most `cap`; muted senders left out
  pub fn recent_chatters(&self, since: i64, cap: usize) -> Vec<&str> {
    let mut seen = HashSet::new();
    (self.rows.iter().rev())
      .take_while(|r| r.msg.ts >= since)
      .filter(|r| r.msg.kind.said() && !r.msg.nick.is_empty() && !r.muted())
      .map(|r| &*r.msg.nick)
      .filter(|n| seen.insert(*n))
      .take(cap)
      .collect()
  }

  // a twitch sender's heatsync inventory arrived or changed: re-resolve only their lines
  pub fn touch_sender(&mut self, uid: &str) {
    for r in self.rows.iter_mut().filter(|r| r.msg.platform == Platform::Twitch && &*r.msg.user_id == uid) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // a twitch login's id is known now: their lines that came without one (heatsync's archived
  // history) take it, so they ask for and wear the paint
  pub fn adopt_id(&mut self, login: &str, uid: &str) {
    let bare = |r: &Row| r.msg.platform == Platform::Twitch && r.msg.user_id.is_empty() && &*r.msg.login == login;
    for r in self.rows.iter_mut().filter(|r| bare(r)) {
      r.msg.user_id = uid.into();
      Self::touch(r);
      self.stale = true;
    }
  }

  // their paint or badge arrived or changed: re-lay out only the lines that name them
  pub fn touch_paint(&mut self, id: &PaintId) {
    let wears = |r: &Row| {
      PaintId::of_message(&r.msg).as_ref() == Some(id)
        || r.laid.as_ref().is_some_and(|l| l.mentions.iter().any(|n| n.paint.as_ref() == Some(id)))
    };
    for r in self.rows.iter_mut().filter(|r| wears(r)) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // something drawn before this chatter's name arrived (their picture, their heat bar): re-lay out their lines
  pub fn touch_chatter(&mut self, p: Platform, login: &str) {
    for r in self.rows.iter_mut().filter(|r| r.msg.platform == p && *r.msg.login == *login) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // a shared-chat room's channel name arrived: its lines' chips are laid out again
  pub fn touch_shared(&mut self, id: &str) {
    for r in self.rows.iter_mut().filter(|r| r.msg.x.as_ref().is_some_and(|x| *x.shared == *id)) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // a lookup learned someone's color or id: lines on screen that name them are laid out again
  pub fn touch_person(&mut self, p: Platform, login: &str) {
    for r in self
      .rows
      .iter_mut()
      .filter(|r| r.msg.platform == p && r.laid.as_ref().is_some_and(|l| l.mentions.iter().any(|n| *n.login == *login)))
    {
      Self::touch(r);
      self.stale = true;
    }
  }

  // stream lines whose name color or streamer id the frame didn't give take what the app knows of them now:
  // `f` says (color, id on the line's platform) for a login. a frame's own color stays; an id seats once.
  // stream lines are rare; this runs on a lookup or a color frame, never per frame
  pub fn restyle_late(&mut self, mut f: impl FnMut(Platform, &str) -> (u32, Option<Box<str>>)) {
    for r in self.rows.iter_mut() {
      let Some((late, late_id)) = r.msg.x.as_ref().map(|x| (x.late, x.late_id)).filter(|(a, b)| *a || *b) else {
        continue;
      };
      let (color, id) = f(r.msg.platform, &r.msg.login);
      let color = if late { color } else { r.msg.color };
      let id = if late_id { id.unwrap_or_else(|| r.msg.user_id.clone()) } else { r.msg.user_id.clone() };
      if r.msg.color != color || r.msg.user_id != id {
        r.msg.color = color;
        r.msg.user_id = id;
        Self::touch(r);
        self.stale = true;
      }
    }
  }

  // the width lines wrap at: the view's own less the scrollbar's lane. the lane is kept whether or not the bar
  // shows, so a list growing past the window never rewraps its lines
  fn lay_w(&self, res: &Res) -> i32 {
    self.width - scrollbar::lane(res.text.line_px as i32)
  }

  pub fn resize(&mut self, width: i32) {
    let width = width.max(MIN_W);
    if width != self.width {
      self.width = width;
      self.relayout();
    }
  }

  pub fn relayout(&mut self) {
    self.rows.iter_mut().for_each(Self::touch);
    self.stale = true;
  }

  // the inline button under the pointer changed; true = it did (the caller wakes for a repaint)
  pub fn set_hot(&mut self, hot: Option<(i64, usize)>) -> bool {
    let changed = self.hot != hot;
    if changed {
      self.hot = hot;
      self.stale = true;
    }
    changed
  }

  pub fn invalidate(&mut self) {
    self.stale = true;
  }

  // the tab was left (switched away, or the window lost focus): when it sat at the bottom, the line goes
  // under its newest line. scrolled up, the old line stays; a list read from the top has none
  pub fn mark_read(&mut self) {
    if self.top || self.scroll > 0 {
      return;
    }
    let seq = self.rows.back().map(|r| r.seq);
    if seq != self.last_read {
      self.last_read = seq;
      self.stale = true;
    }
  }

  pub fn clear_read(&mut self) {
    if self.last_read.take().is_some() {
      self.stale = true;
    }
  }

  // the line is set and still has its line (not trimmed off) with something newer below it
  pub fn has_read_line(&self) -> bool {
    self.last_read.is_some_and(|s| self.index_of(s).is_some_and(|i| i + 1 < self.rows.len()))
  }

  // scroll so the line sits a quarter down the view; false when there is none to go to
  pub fn jump_read(&mut self, res: &mut Res) -> bool {
    let Some(seq) = self.last_read.filter(|_| self.has_read_line()) else { return false };
    let from = self.index_of(seq).map_or(0, |i| i + 1);
    let mut below = 0;
    for i in from..self.rows.len() {
      below += self.height_at(i, res);
    }
    let max = self.content_height(res);
    // never past the oldest line held: from the very top the view cannot scroll out above it
    self.scroll = (below - self.view_h * 3 / 4).clamp(0, (max - self.view_h).max(0));
    self.stale = true;
    true
  }

  pub fn pinned(&self) -> bool {
    self.scroll == 0
  }

  // the jump-to-bottom bar (ext #hs-mc-new-msgs): Some(lines that arrived below) while scrolled up in a
  // chat that follows its newest line. a list read from the top never shows it
  pub fn jump(&self) -> Option<usize> {
    // never more than the lines still held: the ring trims the oldest while you read
    (!self.top && self.scroll > 0 && !self.hold.held()).then_some(self.unread.min(self.rows.len()))
  }

  fn height_at(&mut self, i: usize, res: &mut Res) -> i32 {
    let (w, o) = (self.lay_w(res), opts!(self));
    let r = &mut self.rows[i];
    if r.hidden() {
      return 0;
    }
    if r.height == 0 {
      r.height = layout_row(res, &self.channel, &r.msg, r.look, w, o).layout.height().ceil() as i32;
    }
    r.height
  }

  fn index_of(&self, seq: i64) -> Option<usize> {
    let i = seq.checked_sub(self.rows.front()?.seq)?;
    usize::try_from(i).ok().filter(|&i| self.rows.get(i).is_some_and(|r| r.seq == seq))
  }

  // the picked line (a folded run is picked too, but it is not a line to reply to or copy: see picked_run)
  pub fn selected(&self) -> Option<&Message> {
    Some(&self.rows[self.index_of(self.selected?)?].msg).filter(|m| m.kind.said() || m.has(flag::ACTION))
  }

  // the picked went-live / game / offline line (a right-click can land on one: its menu hides that channel's events)
  pub fn selected_event(&self) -> Option<&Message> {
    Some(&self.rows[self.index_of(self.selected?)?].msg).filter(|m| m.hideable())
  }

  pub fn deselect(&mut self) {
    self.visual_end();
    if self.selected.take().is_some() {
      self.stale = true;
    }
  }

  // move the selection `by` lines (negative = older), skipping system lines; starts at the newest.
  // scrolls just enough to keep it on screen
  pub fn select_move(&mut self, by: i32, res: &mut Res, view_h: i32) {
    let Some(last) = self.rows.len().checked_sub(1) else { return };
    let mut i = match self.selected.and_then(|s| self.index_of(s)) {
      Some(i) => i as i64,
      None if self.top => -1,
      None => last as i64 + 1,
    };
    let mut left = by.unsigned_abs().max(1);
    let step = if by < 0 { -1 } else { 1 };
    let mut found = None;
    while left > 0 {
      i += step;
      let Some(r) = usize::try_from(i).ok().and_then(|j| self.rows.get(j)) else { break };
      if (r.msg.kind.said() || r.run().is_some() || r.msg.has(flag::ACTION)) && !r.hidden() {
        found = Some(i as usize);
        left -= 1;
      }
    }
    let Some(i) = found.or_else(|| self.selected.and_then(|s| self.index_of(s))) else { return };
    self.selected = Some(self.rows[i].seq);
    self.reveal(i, res, view_h);
    self.visual_sync(res);
  }

  // pick the oldest (`first`) or newest line held that can be picked, and bring it on screen. a no-op when none can
  pub fn select_edge(&mut self, first: bool, res: &mut Res, view_h: i32) {
    let pickable = |r: &Row| (r.msg.kind.said() || r.run().is_some()) && !r.hidden();
    let i = if first { self.rows.iter().position(pickable) } else { self.rows.iter().rposition(pickable) };
    let Some(i) = i else { return };
    self.selected = Some(self.rows[i].seq);
    self.reveal(i, res, view_h);
    self.visual_sync(res);
  }

  // scroll just enough to show row `i`
  fn reveal(&mut self, i: usize, res: &mut Res, view_h: i32) {
    let h = self.height_at(i, res);
    if self.top {
      let above: i32 = (0..i).map(|j| self.height_at(j, res)).sum();
      if above < self.scroll {
        self.scroll = above;
      } else if above + h > self.scroll + view_h {
        self.scroll = above + h - view_h;
      }
    } else {
      // distance from the bottom of the content to the bottom of this row
      let below: i32 = (i + 1..self.rows.len()).map(|j| self.height_at(j, res)).sum();
      if below < self.scroll {
        self.scroll = below;
      } else if below + h > self.scroll + view_h {
        self.scroll = below + h - view_h;
      }
    }
    self.stale = true;
  }

  // the first press of `v`: the newest line in a chat, the top post in a list
  pub fn select_start(&mut self, res: &mut Res, view_h: i32) {
    self.select_move(if self.top { 1 } else { -1 }, res, view_h);
  }

  // pick the line with this id and bring it on screen. false = it is not here (scrolled out of the ring)
  pub fn select_id(&mut self, id: &str, res: &mut Res, view_h: i32) -> bool {
    if id.is_empty() {
      return false;
    }
    let Some(i) = self.rows.iter().position(|r| &*r.msg.id == id) else { return false };
    self.selected = Some(self.rows[i].seq);
    self.reveal(i, res, view_h);
    true
  }

  // the y of the last row's bottom edge as drawn
  fn edge(&mut self, area: Rect, res: &mut Res) -> i32 {
    if !self.top {
      return area.bottom() + self.scroll;
    }
    let h = self.content_height(res);
    self.scroll = self.scroll.clamp(0, (h - area.h).max(0));
    area.y + h - self.scroll
  }

  // the newest line's seq (0 = none): what a screen reader's cursor follows
  pub fn newest(&self) -> i64 {
    self.rows.back().map_or(0, |r| r.seq)
  }

  // the newest `n` lines, oldest first, with their seq
  pub fn tail(&self, n: usize) -> impl Iterator<Item = (i64, &Message)> {
    self.rows.iter().skip(self.rows.len().saturating_sub(n)).map(|r| (r.seq, &r.msg))
  }

  #[cfg(test)]
  pub fn last_msg(&self) -> Option<&Message> {
    self.rows.back().map(|r| &r.msg)
  }

  // every line held, oldest first
  pub fn msgs(&self) -> impl DoubleEndedIterator<Item = &Message> {
    self.rows.iter().map(|r| &r.msg)
  }

  pub fn message(&self, seq: i64) -> Option<&Message> {
    self.index_of(seq).map(|i| &self.rows[i].msg)
  }

  // what this person said here lately (oldest first), for their card
  pub fn recent_by(&self, login: &str, n: usize) -> Vec<(i64, Box<str>)> {
    let mut v: Vec<_> = self
      .rows
      .iter()
      .rev()
      .filter(|r| &*r.msg.login == login && r.msg.kind.said() && !r.msg.body.is_empty())
      .take(n)
      .map(|r| (r.msg.ts, r.msg.body.clone()))
      .collect();
    v.reverse();
    v
  }

  // px > 0 moves toward older lines (up the screen)
  pub fn scroll_by(&mut self, px: i32, res: &mut Res) {
    self.hold_cancel();
    let max = self.content_height(res);
    // a list that fits on screen has nothing above the view to read: it never leaves the tail
    let room = (max - self.view_h).max(0);
    let to = self.scroll.saturating_add(if self.top { px.saturating_neg() } else { px });
    self.scroll = to.clamp(0, room);
    self.stale = true;
  }

  // px scrolled up from the newest line (tests read it)
  #[cfg(test)]
  pub fn scroll_px(&self) -> i32 {
    self.scroll
  }

  pub fn scroll_to_bottom(&mut self) {
    self.hold_cancel();
    self.scroll = if self.top { i32::MAX } else { 0 };
    self.stale = true;
  }

  pub fn scroll_to_top(&mut self, res: &mut Res) {
    self.hold_cancel();
    // a chat holds the oldest line at the view's top edge, not above it: past the room there is nothing to draw
    self.scroll = if self.top { 0 } else { (self.content_height(res) - self.view_h).max(0) };
    self.stale = true;
  }

  // what the scrollbar draws: the list's height, and how far its top is above the view's top. None = it all
  // fits (no bar). a chat counts `scroll` up from its newest line, a list read from the top counts it down.
  // it lays nothing out (a window resize or a tab's first look would lay the whole ring): a line not measured yet
  // counts as the mean of the measured ones (`line` before any is), and the next scroll measures them all
  pub fn extent(&self, view_h: i32, line: i32) -> Option<(i32, i32)> {
    let (mut sum, mut known, mut unknown) = (0i64, 0i64, 0i64);
    for r in self.rows.iter().filter(|r| !r.hidden()) {
      if r.height > 0 {
        sum += i64::from(r.height);
        known += 1;
      } else {
        unknown += 1;
      }
    }
    let mean = if known > 0 { sum / known } else { i64::from(line) };
    let content = (sum + unknown * mean).min(i64::from(i32::MAX / 2)) as i32;
    (content > view_h).then(|| (content, if self.top { self.scroll } else { content - view_h - self.scroll }))
  }

  // the oldest line is on screen (or every line fits): a log view asks for older ones now
  pub fn at_oldest(&mut self, res: &mut Res, view_h: i32) -> bool {
    let max = self.content_height(res);
    self.scroll + view_h >= max
  }

  fn content_height(&mut self, res: &mut Res) -> i32 {
    let (w, o) = (self.lay_w(res), opts!(self));
    let mut total = 0;
    for r in self.rows.iter_mut().filter(|r| !r.hidden()) {
      if r.height == 0 {
        r.height = layout_row(res, &self.channel, &r.msg, r.look, w, o).layout.height().ceil() as i32;
      }
      total += r.height;
    }
    total
  }

  // what the next frame needs, given what changed since the last draw
  pub fn take_paint(&mut self, res: &mut Res, view_h: i32) -> Paint {
    self.view_h = view_h;
    self.lend_owed();
    let n = std::mem::take(&mut self.pending);
    let mut shift = 0;
    let (w, o) = (self.lay_w(res), opts!(self));
    let mut shown = 0;
    for r in self.rows.iter_mut().rev().take(n).filter(|r| !r.hidden()) {
      let laid = layout_row(res, &self.channel, &r.msg, r.look, w, o);
      r.height = laid.layout.height().ceil() as i32;
      shift += r.height;
      shown += 1;
      r.laid = Some(Box::new(laid));
    }
    // hidden lines add nothing to paint
    let n = shown;
    if self.top {
      // a list never blits: whatever changed, repaint it whole
      return if std::mem::take(&mut self.stale) || n > 0 { Paint::Full } else { Paint::Nothing };
    }
    if self.pinned() && !self.hold.held() {
      self.unread = 0;
    } else {
      // keep the reader's place: content grew under them
      self.scroll += shift;
      self.unread += n;
      // reading the oldest lines while the ring trims them off the top: the place held is past what is left,
      // so it stays on the oldest line still held. here, not where lines are measured for a hit: a moved
      // place is a whole repaint (animations sit where the last paint put them)
      let room = (self.content_height(res) - view_h).max(0);
      if self.scroll > room {
        self.scroll = room;
        self.stale = true;
      }
    }
    if std::mem::take(&mut self.stale) {
      return Paint::Full;
    }
    match () {
      _ if n == 0 || !self.pinned() => Paint::Nothing,
      _ if shift >= view_h => Paint::Full,
      _ => Paint::Append { shift },
    }
  }

  // the pixels in `area` moved up by `dy`: keep tracked animations on their emotes
  pub fn scrolled(&mut self, area: Rect, dy: i32) {
    self.anims.retain_mut(|a| {
      a.rect.y -= dy;
      a.rect.bottom() > area.y
    });
    self.name_anims.retain_mut(|a| {
      a.rect.y -= dy;
      a.rect.bottom() > area.y
    });
  }
}
#[cfg(test)]
mod tests_hostile;
