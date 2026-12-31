// ui-side image registry: url → id, decoded frames under a byte cap, lru eviction back to disk
pub mod cache;
pub mod decode;
pub mod logo;
pub mod svg;
pub mod url;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::ui::res::EMOTE_PX;
use decode::Decoded;

// an id is the slot's index (low 20 bits) and its era (high 12): a slot that was recycled for
// another picture has a new era, so an id a chat line kept from before can never show the new one
pub type ImgId = u32;

const IX_BITS: u32 = 20;
const IX_MASK: u32 = (1 << IX_BITS) - 1;
const ERA_MASK: u32 = 0xfff;
// the id handed out if the registry were ever full: no slot answers to it
// the id of no picture: a slot that is only emoji holds it, and it draws nothing
pub const NO_IMG: ImgId = u32::MAX;

enum State {
  Idle,
  Loading,
  Ready(Decoded),
  Failed,
}

struct Slot {
  // false once recycled: waiting on the free list for the next url
  live: bool,
  era: u32,
  // ms since epoch when last registered, drawn or asked for; a picture quiet this long is recycled
  used_ms: u64,
  url: Box<str>,
  // logical display height; physical = × scale
  lh: u16,
  state: State,
  last_used: u64,
  // ms since epoch when last drawn; idle frames go back to the disk cache
  seen_ms: u64,
  // width the layout assumed before the image arrived; a mismatch forces a relayout
  guessed_w: u32,
  // chat pictures only: fit inside this many px of width and never enlarge (0 = emote sizing)
  max_w: u32,
  // a popup's picture: a long animation is decoded smaller before it loses frames (decode::POPUP)
  popup: bool,
  // size once decoded, kept after the frames are dropped so rows hold their height
  dims: (u32, u32),
  // how many times in a row it failed, and when (ms since epoch): a failure is tried again later
  fails: u8,
  failed_ms: u64,
  // kept ready for a first tab (`hold`): its frames survive the idle sweep and the lru, its slot is never recycled
  held: bool,
  // a row or a chip has asked to draw it: someone is waiting on it
  drawn: bool,
  // the last ask was for a taller file than the url names; `plain` once that failed
  up: bool,
  plain: bool,
}

pub struct Images {
  slots: Vec<Slot>,
  free: Vec<u32>,
  by_url: HashMap<(Box<str>, u16), ImgId>,
  bytes: usize,
  cap: usize,
  tick: u64,
  epoch: Instant,
  scale: f32,
  wanted: Vec<(ImgId, Box<str>, u32)>,
  swept_ms: u64,
  // a failed picture was given another chance since the app last asked
  revived: bool,
  // ms since epoch when the soonest failed upload of ours is due another go (`OWN_WAITS_MS`)
  own_due: Option<u64>,
}

pub const DEFAULT_CAP: usize = 24 << 20;
// off-screen emotes re-decode from disk in ~1ms, so holding them in ram buys nothing
const IDLE_MS: u64 = 60_000;
const SWEEP_MS: u64 = 10_000;
// a picture that failed (offline, a 5xx, a bad file) is tried again after this, doubling each time it
// fails again, up to 8×: 2, 4, 8, 16 minutes
const RETRY_FAILED_MS: u64 = 120_000;
// a new upload is advertised seconds (sometimes a minute) before the cdn mirror has its file, so its first load
// answers 404. a failed picture of ours is asked for again after each of these, then by the wait above
const OWN_WAITS_MS: [u64; 4] = [2_000, 5_000, 15_000, 45_000];
// `fails` of an upload our own server answered 404 for: taken down, never asked for again
const GONE: u8 = u8::MAX;
// a picture nobody has drawn or asked for in this long (and holding no frames) gives its slot back
const RECYCLE_MS: u64 = 30 * 60_000;

// ms on the clock since `epoch`; saturating, so it never panics
fn ms_since(epoch: Instant) -> u64 {
  crate::util::clock::now().saturating_duration_since(epoch).as_millis() as u64
}

// how long after its `fails`th failure a picture waits to be asked for again: ours (a mirror that has not synced a
// new file yet) 2s, 5s, 15s, 45s, then like any other; the rest 2, 4, 8, 16 minutes
fn retry_wait(url: &str, fails: u8) -> u64 {
  let n = fails.max(1) as usize - 1;
  if !url::own_upload(url) {
    return RETRY_FAILED_MS << n.min(3);
  }
  OWN_WAITS_MS.get(n).copied().unwrap_or_else(|| RETRY_FAILED_MS << (n - OWN_WAITS_MS.len()).min(3))
}

// the wait after a failure of ours that is still inside the quick tries
fn own_wait(url: &str, fails: u8) -> Option<u64> {
  (url::own_upload(url) && (1..=OWN_WAITS_MS.len() as u8).contains(&fails)).then(|| OWN_WAITS_MS[fails as usize - 1])
}

impl Images {
  pub fn new(scale: f32) -> Self {
    Self {
      slots: Vec::new(),
      free: Vec::new(),
      by_url: HashMap::new(),
      bytes: 0,
      cap: DEFAULT_CAP,
      tick: 0,
      epoch: crate::util::clock::now(),
      scale,
      wanted: Vec::new(),
      swept_ms: 0,
      revived: false,
      own_due: None,
    }
  }

  // drop every decoded frame (e.g. hidpi change); they reload at the new size
  pub fn set_scale(&mut self, scale: f32) {
    if scale == self.scale {
      return;
    }
    self.scale = scale;
    for s in &mut self.slots {
      if !matches!(s.state, State::Failed) {
        s.state = State::Idle;
      }
    }
    self.bytes = 0;
  }

  pub fn px(&self, logical: u16) -> u32 {
    (logical as f32 * self.scale).round().max(1.0) as u32
  }

  fn now_ms(&self) -> u64 {
    ms_since(self.epoch)
  }

  // the clock every moving picture is read off, ms: a moving modifier (`p!`, `ffzSpin`) runs on it too
  pub fn clock_ms(&self) -> u64 {
    self.now_ms()
  }

  // tests: the clock runs `ms` ahead, so a frame that is a second away is one call away. it moves the shared test
  // clock forward: moving `epoch` back would panic on windows, where an Instant can't be older than the boot
  #[cfg(test)]
  pub fn fast_forward(&mut self, ms: u64) {
    crate::util::clock::age_by(Duration::from_millis(ms));
  }

  // screen px to a css px: what a modifier's shift in css px is on this screen
  pub fn scale(&self) -> f32 {
    self.scale
  }

  // the slot an id still points at; None for an id from before its slot was recycled
  fn ix(&self, id: ImgId) -> Option<usize> {
    let i = (id & IX_MASK) as usize;
    self.slots.get(i).filter(|s| s.live && s.era == id >> IX_BITS).map(|_| i)
  }

  // an id whose slot was recycled: whoever holds it must lay out again and ask by url
  fn note_stale(&mut self, id: ImgId) {
    if id != NO_IMG && self.ix(id).is_none() && ((id & IX_MASK) as usize) < self.slots.len() {
      self.revived = true;
    }
  }

  pub fn id(&mut self, url: &str, lh: u16) -> ImgId {
    let key = (Box::<str>::from(url), lh);
    let now = self.now_ms();
    if let Some(&id) = self.by_url.get(&key) {
      if let Some(i) = self.ix(id) {
        self.slots[i].used_ms = now;
      }
      return id;
    }
    let fresh = Slot {
      live: true,
      era: 0,
      used_ms: now,
      url: key.0.clone(),
      lh,
      state: State::Idle,
      last_used: 0,
      seen_ms: 0,
      guessed_w: 0,
      max_w: 0,
      popup: false,
      dims: (0, 0),
      fails: 0,
      failed_ms: 0,
      held: false,
      drawn: false,
      up: false,
      plain: false,
    };
    let id = if let Some(i) = self.free.pop() {
      let era = (self.slots[i as usize].era + 1) & ERA_MASK;
      self.slots[i as usize] = Slot { era, ..fresh };
      i | era << IX_BITS
    } else if self.slots.len() < IX_MASK as usize {
      self.slots.push(fresh);
      (self.slots.len() - 1) as ImgId
    } else {
      return NO_IMG;
    };
    self.by_url.insert(key, id);
    id
  }

  // a chat picture: at most `lh` high and `max_w` px wide, kept at its own size when smaller
  pub fn id_fit(&mut self, url: &str, lh: u16, max_w: u32) -> ImgId {
    let id = self.id(url, lh);
    let Some(i) = self.ix(id) else { return id };
    let s = &mut self.slots[i];
    let max_w = max_w.clamp(1, 0xffff);
    if s.max_w != max_w {
      s.max_w = max_w;
      // the window got narrower: the picture decoded for the old width no longer fits
      if let State::Ready(d) = &s.state
        && d.w > max_w
      {
        self.bytes -= d.bytes();
        s.state = State::Idle;
      }
    }
    id
  }

  // a popup's picture (the emote hover popup): as id_fit, and its frames fit by size first
  pub fn id_popup(&mut self, url: &str, lh: u16, max_w: u32) -> ImgId {
    let id = self.id_fit(url, lh, max_w);
    let Some(i) = self.ix(id) else { return id };
    let s = &mut self.slots[i];
    if !s.popup {
      s.popup = true;
      // decoded before for something else: decode again the popup's way
      if let State::Ready(d) = std::mem::replace(&mut s.state, State::Idle) {
        self.bytes -= d.bytes();
      }
    }
    id
  }

  // where a picture comes from
  pub fn url(&self, id: ImgId) -> Option<&str> {
    self.ix(id).map(|i| &*self.slots[i].url)
  }

  // drop the decoded frames of one picture now (a popup that closed); it reloads from disk if asked again
  pub fn release(&mut self, id: ImgId) {
    if let Some(i) = self.ix(id)
      && let State::Ready(d) = std::mem::replace(&mut self.slots[i].state, State::Idle)
    {
      self.bytes -= d.bytes();
    }
  }

  // the file fetched for a slot. an emote whose named file is shorter than it is drawn (twitch's and
  // betterttv's 1x are 28px in a 32px slot) is fetched one rung up and decoded down once, never stretched.
  // the slot keeps the url it was asked by: hits, blocks and menus are about that one
  fn taller(&self, s: &Slot) -> Option<Box<str>> {
    if s.plain || s.lh < EMOTE_PX {
      return None;
    }
    let key = (Box::<str>::from(url::rung(&s.url, self.px(s.lh))?), s.lh);
    // a row already asked for that file by its own url and got nothing
    (!self.by_url.get(&key).is_some_and(|&id| self.failed(id))).then_some(key.0)
  }

  // ask for the picture now (draw time), without drawing it
  pub fn want(&mut self, id: ImgId) {
    let Some(i) = self.ix(id) else { return self.note_stale(id) };
    let (want, now) = (self.target(&self.slots[i]), self.now_ms());
    self.slots[i].used_ms = now;
    if !matches!(self.slots[i].state, State::Idle) {
      return;
    }
    // worked out only when something is fetched: a draw of a loaded picture does none of it
    let file = self.taller(&self.slots[i]);
    let s = &mut self.slots[i];
    s.up = file.is_some();
    s.state = State::Loading;
    self.wanted.push((id, file.unwrap_or_else(|| s.url.clone()), want));
  }

  // keep the picture decoded and ready, and start loading it if it is not: true when a load was started. held
  // frames stay through the idle sweep and the lru (the caller bounds them: `held_bytes`)
  pub fn hold(&mut self, id: ImgId) -> bool {
    let Some(i) = self.ix(id) else { return false };
    // a picture a row is loading, or that failed for a row, is that row's: it is left as it is
    if matches!(self.slots[i].state, State::Loading | State::Failed) {
      return false;
    }
    self.slots[i].held = true;
    let before = self.wanted.len();
    self.want(id);
    self.wanted.len() > before
  }

  // let a held picture go back to the ordinary rules
  pub fn unhold(&mut self, id: ImgId) {
    if let Some(i) = self.ix(id) {
      self.slots[i].held = false;
    }
  }

  // decoded bytes the held pictures hold now
  pub fn held_bytes(&self) -> usize {
    let held = self.slots.iter().filter(|s| s.live && s.held);
    held.map(|s| if let State::Ready(d) = &s.state { d.bytes() } else { 0 }).sum()
  }

  // whether the picture is decoded and in hand (a draw would find it)
  #[cfg(test)]
  pub fn ready(&self, id: ImgId) -> bool {
    self.ix(id).is_some_and(|i| matches!(self.slots[i].state, State::Ready(_)))
  }

  // decoded size, if it ever decoded; layout reserves exactly this
  pub fn dims(&mut self, id: ImgId) -> Option<(u32, u32)> {
    let Some(i) = self.ix(id) else {
      self.note_stale(id);
      return None;
    };
    let s = &mut self.slots[i];
    (s.dims.0 > 0).then(|| {
      s.guessed_w = s.dims.0;
      s.dims
    })
  }

  pub fn failed(&self, id: ImgId) -> bool {
    self.ix(id).is_some_and(|i| matches!(self.slots[i].state, State::Failed))
  }

  // what the decoder is asked for: physical height, a popup's flag, and (chat pictures) max width in the high half
  fn target(&self, s: &Slot) -> u32 {
    self.px(s.lh).min(0x7fff) | (s.max_w << 16) | if s.popup { decode::POPUP } else { 0 }
  }

  // width at target height: real if decoded, else from provider dims, else square
  pub fn width(&mut self, id: ImgId, native: (u16, u16)) -> u32 {
    let Some(i) = self.ix(id) else {
      self.note_stale(id);
      return 1;
    };
    let th = self.px(self.slots[i].lh);
    let s = &mut self.slots[i];
    if let State::Ready(d) = &s.state {
      return d.w;
    }
    // an emote (no max width) is guessed the way the decoder will size it, so a 96x1 line does not
    // reserve a 3072px gap and snap back when it lands
    let w = match (native.0 > 0 && native.1 > 0, s.max_w) {
      (true, 0) => decode::emote_size(native.0 as u32, native.1 as u32, th).0,
      (true, _) => (native.0 as u32 * th).div_ceil(native.1 as u32),
      _ => th,
    };
    s.guessed_w = w;
    w
  }

  // frame to draw now, plus ms until it changes (None = static). queues a load if needed
  pub fn frame(&mut self, id: ImgId) -> Option<(&decode::Frame, u32, u32, Option<u32>)> {
    self.frame_with(id, true)
  }

  // `play` false holds an animated image on its first frame (and asks for no ticks)
  pub fn frame_with(&mut self, id: ImgId, play: bool) -> Option<(&decode::Frame, u32, u32, Option<u32>)> {
    let now = self.now_ms();
    self.frame_at(id, play, now)
  }

  // the frame at `now` ms: the one clock every moving picture is read off, whatever its size or file, so
  // the same emote drawn big and drawn small shows the same frame at the same instant
  pub fn frame_at(&mut self, id: ImgId, play: bool, now: u64) -> Option<(&decode::Frame, u32, u32, Option<u32>)> {
    let Some(i) = self.ix(id) else {
      self.note_stale(id);
      return None;
    };
    // one way to queue a load, so a picture first asked for by a draw gets the same file
    if matches!(self.slots[i].state, State::Idle) {
      self.want(id);
    }
    let s = &mut self.slots[i];
    s.drawn = true;
    s.used_ms = now;
    s.last_used = self.tick;
    s.seen_ms = now;
    let State::Ready(d) = &s.state else { return None };
    if d.frames.len() == 1 || !play {
      return Some((&d.frames[0], d.w, d.h, None));
    }
    let total: u64 = d.frames.iter().map(|f| f.delay_ms as u64).sum::<u64>().max(1);
    let mut t = now % total;
    for f in &d.frames {
      if t < f.delay_ms as u64 {
        return Some((f, d.w, d.h, Some((f.delay_ms as u64 - t) as u32)));
      }
      t -= f.delay_ms as u64;
    }
    d.frames.first().map(|f| (f, d.w, d.h, Some(f.delay_ms)))
  }

  pub fn take_wanted(&mut self) -> Vec<(ImgId, Box<str>, u32)> {
    std::mem::take(&mut self.wanted)
  }

  // returns true when rows must relayout: the real width differs from what layout guessed, or it failed and
  // its slot is now the emote's name
  pub fn loaded(&mut self, id: ImgId, h: u32, res: Result<Decoded, String>) -> bool {
    let Some(i) = self.ix(id) else { return false };
    let want = self.target(&self.slots[i]);
    let s = &mut self.slots[i];
    if h != want {
      // decoded for a stale scale; ask again
      s.state = State::Idle;
      return false;
    }
    match res {
      Ok(d) => {
        s.fails = 0;
        let relayout = d.w != s.guessed_w;
        s.dims = (d.w, d.h);
        self.bytes += d.bytes();
        s.state = State::Ready(d);
        self.evict();
        relayout
      }
      // a warm's load that failed is nobody's failure: it is dropped, with no count and no wait, so a row that
      // draws it asks at once as if the warm had never been (and fails or loads on its own). told to lay out again
      // only when a row was already waiting on it
      Err(_) if s.held => {
        s.held = false;
        s.state = State::Idle;
        s.drawn
      }
      // no taller file after all: ask again for the one the url names
      Err(_) if s.up => {
        s.plain = true;
        s.state = State::Idle;
        true
      }
      Err(e) => {
        s.state = State::Failed;
        s.fails = s.fails.saturating_add(1);
        // our own server has no such file (the one answer that is final: it was taken down): never asked again
        if url::own_upload(&s.url) && e == "http 404" {
          s.fails = GONE;
        }
        s.failed_ms = ms_since(self.epoch);
        if let Some(w) = own_wait(&s.url, s.fails) {
          let at = s.failed_ms + w;
          self.own_due = Some(self.own_due.map_or(at, |d| d.min(at)));
        }
        // rows that laid out the picture's slot take the name's width instead
        true
      }
    }
  }

  // called once per frame: anything drawn this frame survives eviction.
  // true when idle frames were dropped (worth a malloc_trim)
  pub fn next_tick(&mut self) -> bool {
    self.tick += 1;
    let now = self.now_ms();
    if now < self.swept_ms + SWEEP_MS {
      return false;
    }
    self.swept_ms = now;
    self.sweep(now)
  }

  // when the soonest failed upload of ours is due another go: the loop wakes for it
  pub fn own_due(&self) -> Option<Instant> {
    self.own_due.map(|ms| self.epoch + Duration::from_millis(ms))
  }

  // the failed uploads of ours whose wait is up go back to idle. a picture asked for again only when a row draws
  // it, so one nobody draws (a row scrolled away, another tab) costs no request and no more waiting
  pub fn own_tick(&mut self) {
    let now = self.now_ms();
    let mut next: Option<u64> = None;
    for s in self.slots.iter_mut().filter(|s| s.live && matches!(s.state, State::Failed)) {
      let Some(w) = own_wait(&s.url, s.fails) else { continue };
      let at = s.failed_ms + w;
      if at <= now {
        s.state = State::Idle;
        self.revived = true;
      } else {
        next = Some(next.map_or(at, |n| n.min(at)));
      }
    }
    self.own_due = next;
  }

  // true once if a failed picture was given another chance (rows that left it out must lay out again)
  pub fn take_revived(&mut self) -> bool {
    std::mem::take(&mut self.revived)
  }

  fn sweep(&mut self, now: u64) -> bool {
    let before = self.bytes;
    for (i, s) in self.slots.iter_mut().enumerate() {
      if !s.live {
        continue;
      }
      if matches!(s.state, State::Failed) && s.fails != GONE && now >= s.failed_ms + retry_wait(&s.url, s.fails) {
        s.state = State::Idle;
        self.revived = true;
      }
      if !s.held
        && s.seen_ms + IDLE_MS < now
        && let State::Ready(d) = &s.state
      {
        self.bytes -= d.bytes();
        s.state = State::Idle;
      }
      // nothing in it, nobody asking for a long while: the slot (and its url) go back for the next picture
      if !s.held && matches!(s.state, State::Idle | State::Failed) && s.used_ms + RECYCLE_MS < now {
        s.live = false;
        self.by_url.remove(&(std::mem::take(&mut s.url), s.lh));
        self.free.push(i as u32);
      }
    }
    self.bytes < before
  }

  fn evict(&mut self) {
    if self.bytes <= self.cap {
      return;
    }
    let mut ready: Vec<(u64, usize)> = self
      .slots
      .iter()
      .enumerate()
      .filter(|(_, s)| !s.held && matches!(s.state, State::Ready(_)) && s.last_used + 1 < self.tick)
      .map(|(i, s)| (s.last_used, i))
      .collect();
    ready.sort_unstable();
    for (_, i) in ready {
      if self.bytes <= self.cap {
        break;
      }
      let s = &mut self.slots[i];
      if let State::Ready(d) = std::mem::replace(&mut s.state, State::Idle) {
        self.bytes -= d.bytes();
      }
    }
  }

  pub fn bytes(&self) -> usize {
    self.bytes
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_28px_file_in_a_32px_slot_is_fetched_one_rung_up_and_falls_back() {
    let one = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
    let mut images = Images::new(1.0);
    let id = images.id(one, EMOTE_PX);
    let asked = |images: &mut Images| {
      images.want(id);
      images.take_wanted().into_iter().map(|w| (w.1.to_string(), w.2 & 0xffff)).collect::<Vec<_>>()
    };
    assert_eq!(asked(&mut images), [(one.replace("/1.0", "/2.0"), 32)]);
    assert_eq!(images.url(id), Some(one), "it stays the emote it was asked as");
    assert!(images.loaded(id, 32, Err("404".into())));
    assert_eq!(asked(&mut images), [(one.to_owned(), 32)]);
    // a file already tall enough, and anything smaller than an emote, is fetched as named
    for (url, lh) in [("https://cdn.7tv.app/emote/a/1x.webp", EMOTE_PX), (one, 18)] {
      let id = images.id(url, lh);
      images.want(id);
      assert_eq!(&*images.take_wanted()[0].1, url);
    }
  }

  // one picture asked for and failed at `at` ms
  fn failed_at(im: &mut Images, id: ImgId, at: u64) {
    let h = im.target(&im.slots[id as usize]);
    im.slots[id as usize].state = State::Loading;
    assert!(im.loaded(id, h, Err("http 503".into())));
    im.slots[id as usize].failed_ms = at;
  }

  #[test]
  fn a_failed_picture_is_tried_again_later_not_never() {
    let mut im = Images::new(1.0);
    let id = im.id("https://cdn.7tv.app/emote/x/1x.webp", 28);
    failed_at(&mut im, id, 1_000);
    assert!(im.failed(id));
    // soon after: still failed, no retry (a down server isn't hammered)
    im.sweep(1_000 + 60_000);
    assert!(im.failed(id) && !im.take_revived());
    // a couple of minutes on: it goes back to idle, and the app is told to lay rows out again
    im.sweep(1_000 + RETRY_FAILED_MS);
    assert!(!im.failed(id));
    assert!(im.take_revived());
    assert!(!im.take_revived(), "told once");
    // drawing it asks for it again
    assert!(im.frame(id).is_none());
    assert_eq!(im.take_wanted().len(), 1);
  }

  #[test]
  fn a_picture_that_keeps_failing_waits_longer_each_time() {
    let mut im = Images::new(1.0);
    let id = im.id("https://cdn.7tv.app/emote/y/1x.webp", 28);
    for round in 0..4u32 {
      failed_at(&mut im, id, 0);
      let wait = RETRY_FAILED_MS << round;
      im.sweep(wait - 1);
      assert!(im.failed(id), "round {round}: not before {wait}ms");
      im.sweep(wait);
      assert!(!im.failed(id), "round {round}: at {wait}ms");
    }
    // the wait stops growing at 8 times the first
    for _ in 0..4 {
      failed_at(&mut im, id, 0);
    }
    im.sweep(RETRY_FAILED_MS * 8);
    assert!(!im.failed(id));
  }

  const UP: &str = "https://cdn.heatsync.org/uploads/abc.webp";

  // the picture asked for once more, and answered: a 404 from the mirror, or the file
  fn ask_and_answer(im: &mut Images, id: ImgId, res: Result<(), &str>) {
    im.want(id);
    let asked = im.take_wanted();
    assert_eq!(asked.len(), 1, "it was asked for");
    let h = asked[0].2;
    im.loaded(id, h, res.map(|_| one_px()).map_err(String::from));
  }

  fn one_px() -> Decoded {
    Decoded { w: 4, h: 4, frames: vec![decode::Frame { rgba: vec![7; 64].into(), delay_ms: 0 }] }
  }

  #[test]
  fn a_new_upload_that_fails_first_is_drawn_when_asked_again_with_no_tab_switch() {
    let mut im = Images::new(1.0);
    let id = im.id(UP, 32);
    ask_and_answer(&mut im, id, Err("http 503"));
    assert!(im.failed(id));
    let due = im.own_due().expect("a wait is set");
    assert_eq!(due, im.epoch + Duration::from_millis(im.slots[id as usize].failed_ms + 2_000));
    // not before its time: nothing is revived
    im.own_tick();
    assert!(im.failed(id) && !im.take_revived());
    // 2s on, the loop's tick: it is idle again, the app is told, and the next draw asks for it
    im.slots[id as usize].failed_ms = 0;
    im.fast_forward(2_000);
    im.own_tick();
    assert!(!im.failed(id) && im.take_revived());
    assert!(im.frame(id).is_none(), "asked, not here yet");
    let h = im.take_wanted()[0].2;
    // the mirror has it now
    im.loaded(id, h, Ok(one_px()));
    assert!(im.ready(id) && im.frame(id).is_some(), "drawn");
    assert_eq!(im.slots[id as usize].fails, 0);
  }

  #[test]
  fn an_upload_our_own_server_has_no_file_for_is_final_but_any_other_failure_is_asked_again() {
    let mut im = Images::new(1.0);
    let gone = im.id("https://heatsync.org/uploads/gone.webp", 32);
    ask_and_answer(&mut im, gone, Err("http 404"));
    let blip = im.id("https://heatsync.org/uploads/blip.webp", 32);
    ask_and_answer(&mut im, blip, Err("http 503"));
    im.fast_forward(20 * 60 * 1_000);
    im.sweep(im.now_ms());
    im.own_tick();
    assert!(im.failed(gone), "a 404 from our own server is final");
    assert!(!im.failed(blip), "a blip is asked for again");
    assert!(im.own_due().is_none());
  }

  #[test]
  fn a_failed_upload_is_asked_at_2s_5s_15s_45s_then_by_the_slow_wait() {
    let mut im = Images::new(1.0);
    let id = im.id(UP, 32);
    let mut waits = Vec::new();
    for _ in 0..6 {
      im.slots[id as usize].state = State::Loading;
      let h = im.target(&im.slots[id as usize]);
      im.loaded(id, h, Err("http 503".into()));
      waits.push(retry_wait(&im.slots[id as usize].url, im.slots[id as usize].fails));
    }
    assert_eq!(waits, [2_000, 5_000, 15_000, 45_000, 120_000, 240_000]);
    // the quick clock runs for the first four only
    let id2 = im.id("https://heatsync.org/uploads/q.webp", 32);
    for n in 1..=5u8 {
      im.slots[id2 as usize].state = State::Loading;
      let h = im.target(&im.slots[id2 as usize]);
      im.loaded(id2, h, Err("http 503".into()));
      assert_eq!(own_wait(&im.slots[id2 as usize].url, n).is_some(), n <= 4, "failure {n}");
    }
  }

  #[test]
  fn a_failed_third_party_picture_keeps_its_slow_wait_and_sets_no_clock() {
    let mut im = Images::new(1.0);
    for url in ["https://cdn.7tv.app/emote/x/1x.webp", "https://cdn.heatsync.org/emotes/x.webp"] {
      let id = im.id(url, 32);
      failed_at(&mut im, id, 0);
      assert_eq!(retry_wait(url, 1), RETRY_FAILED_MS);
    }
    assert!(im.own_due().is_none());
  }

  #[test]
  fn an_upload_nobody_draws_is_not_asked_for() {
    let mut im = Images::new(1.0);
    let id = im.id(UP, 32);
    ask_and_answer(&mut im, id, Err("http 503"));
    im.fast_forward(3_000);
    im.own_tick();
    assert!(!im.failed(id));
    assert!(im.take_wanted().is_empty(), "idle until a row draws it: no request");
    assert!(im.own_due().is_none());
  }

  fn loaded_px(im: &mut Images, id: ImgId, px: u32) {
    let h = im.target(&im.slots[(id & 0xfffff) as usize]);
    im.slots[(id & 0xfffff) as usize].state = State::Loading;
    let frame = decode::Frame { rgba: vec![7; (px * px * 4) as usize].into(), delay_ms: 0 };
    im.loaded(id, h, Ok(Decoded { w: px, h: px, frames: vec![frame] }));
  }

  #[test]
  fn a_very_wide_emote_reserves_its_own_box_before_it_decodes() {
    let mut im = Images::new(1.0);
    let id = im.id("https://cdn.7tv.app/emote/line/1x.webp", 32);
    let th = im.px(32);
    // 7tv's 96x1 line: reserved 96 wide, not 3072; a normal emote still at the row's height
    assert_eq!(im.width(id, (96, 1)), 3 * th);
    let id2 = im.id("https://cdn.7tv.app/emote/norm/1x.webp", 32);
    assert_eq!(im.width(id2, (41, 32)), (41 * th).div_ceil(32));
  }

  #[test]
  fn pictures_nobody_looks_at_any_more_give_their_slots_back() {
    let mut im = Images::new(1.0);
    for round in 0..4u64 {
      for i in 0..500 {
        im.id(&format!("https://cdn.7tv.app/emote/r{round}x{i}/1x.webp"), 28);
      }
      // the next batch arrives well after the last went quiet
      im.sweep((round + 1) * (RECYCLE_MS + 1));
    }
    assert!(im.slots.len() <= 1_000, "the registry kept {} slots for 2000 urls", im.slots.len());
    assert!(im.by_url.len() <= 1_000);
  }

  #[test]
  fn an_old_id_never_shows_the_picture_that_took_its_slot() {
    let mut im = Images::new(1.0);
    let old = im.id("https://cdn.7tv.app/emote/old/1x.webp", 28);
    im.sweep(RECYCLE_MS + 1);
    let new = im.id("https://cdn.7tv.app/emote/new/1x.webp", 28);
    loaded_px(&mut im, new, 8);
    assert_ne!(old, new, "a recycled slot gets a fresh id");
    assert!(im.url(old).is_none());
    assert!(im.frame(old).is_none());
    assert!(im.dims(old).is_none());
    assert!(!im.failed(old));
    // rows holding the old id are told to lay out again, and ask by url
    assert!(im.take_revived());
    let again = im.id("https://cdn.7tv.app/emote/old/1x.webp", 28);
    assert_eq!(im.url(again), Some("https://cdn.7tv.app/emote/old/1x.webp"));
    assert_eq!(im.url(new), Some("https://cdn.7tv.app/emote/new/1x.webp"));
    assert!(im.dims(new).is_some());
  }

  // the clock is the picture's own delays against the time: two sizes of one animation (or two files of it) show
  // the same frame at the same instant, and a still one is its only frame
  #[test]
  fn every_size_of_an_animation_is_on_the_same_clock() {
    let mut im = Images::new(1.0);
    let (small, big) =
      (im.id("https://cdn.7tv.app/emote/c/1x.webp", 28), im.id("https://cdn.7tv.app/emote/c/2x.webp", 56));
    let anim = |side: u32| {
      let frames = [30, 50, 70].iter().enumerate().map(|(n, &delay_ms)| {
        let mut rgba = vec![0u8; (side * side * 4) as usize];
        rgba[0] = n as u8;
        decode::Frame { rgba: rgba.into(), delay_ms }
      });
      Decoded { w: side, h: side, frames: frames.collect() }
    };
    for (id, side) in [(small, 28), (big, 56)] {
      let h = im.target(&im.slots[id as usize]);
      im.slots[id as usize].state = State::Loading;
      im.loaded(id, h, Ok(anim(side)));
    }
    // 150ms a round: which frame, and how long until the next, at every instant of two rounds
    for now in 0..300u64 {
      let at = |im: &mut Images, id| im.frame_at(id, true, now).map(|f| (f.0.rgba[0], f.3));
      let (a, b) = (at(&mut im, small), at(&mut im, big));
      let want = match now % 150 {
        0..30 => (0, 30 - now % 150),
        30..80 => (1, 80 - now % 150),
        t => (2, 150 - t),
      };
      assert_eq!(a, Some((want.0, Some(want.1 as u32))), "at {now}ms");
      assert_eq!(a, b, "the two sizes at {now}ms");
    }
    // not playing: the first frame, no tick asked for
    assert_eq!(im.frame_at(big, false, 100).map(|f| (f.0.rgba[0], f.3)), Some((0, None)));
  }

  #[test]
  fn a_picture_that_is_on_screen_or_loading_keeps_its_slot() {
    let mut im = Images::new(1.0);
    let busy = im.id("https://cdn.7tv.app/emote/busy/1x.webp", 28);
    let shown = im.id("https://cdn.7tv.app/emote/shown/1x.webp", 28);
    assert!(im.frame(busy).is_none());
    loaded_px(&mut im, shown, 8);
    im.sweep(RECYCLE_MS / 2);
    // drawn again at that moment (the clock here is real time, so say when by hand)
    im.frame(shown);
    im.slots[(shown & 0xfffff) as usize].used_ms = RECYCLE_MS / 2;
    im.sweep(RECYCLE_MS + 1);
    assert_eq!(im.id("https://cdn.7tv.app/emote/busy/1x.webp", 28), busy, "still loading");
    assert_eq!(im.id("https://cdn.7tv.app/emote/shown/1x.webp", 28), shown, "drawn recently");
  }

  // a held picture (one a first tab is likely to land on) keeps its decoded frames through the idle sweep and the
  // lru, and its slot; once let go it is an ordinary picture again
  #[test]
  fn a_held_picture_survives_the_sweep_and_the_lru_until_it_is_let_go() {
    let mut im = Images::new(1.0);
    let held = im.id("https://cdn.7tv.app/emote/held/1x.webp", 28);
    let plain = im.id("https://cdn.7tv.app/emote/plain/1x.webp", 28);
    loaded_px(&mut im, held, 8);
    loaded_px(&mut im, plain, 8);
    assert!(!im.hold(held), "already decoded: no load started");
    assert!(im.held_bytes() > 0 && im.ready(held));
    im.tick = 5;
    im.cap = 0;
    im.evict();
    assert!(im.ready(held) && !im.ready(plain), "the lru passes a held picture by");
    loaded_px(&mut im, plain, 8);
    im.sweep(IDLE_MS + 1);
    assert!(im.ready(held) && !im.ready(plain), "the idle sweep drops only the plain one");
    im.sweep(RECYCLE_MS * 2);
    assert_eq!(im.id("https://cdn.7tv.app/emote/held/1x.webp", 28), held, "its slot is kept");
    im.unhold(held);
    im.sweep(RECYCLE_MS * 3);
    assert!(!im.ready(held), "let go, it is an ordinary picture again");
  }

  // holding asks for a picture that is not here, once
  #[test]
  fn holding_a_picture_starts_its_load_once() {
    let mut im = Images::new(1.0);
    let id = im.id("https://cdn.7tv.app/emote/cold/1x.webp", 28);
    assert!(im.hold(id), "a load was started");
    assert!(!im.hold(id), "and not twice");
    assert_eq!(im.take_wanted().len(), 1);
  }

  // a warm's load that fails is nobody's failure: no count, no wait, no hold; a row that draws the picture asks at
  // once, and its own failure is recorded as any is
  #[test]
  fn a_warm_that_fails_leaves_nothing_for_a_row_to_trip_on() {
    let mut im = Images::new(1.0);
    let id = im.id("https://cdn.7tv.app/emote/down/1x.webp", 28);
    assert!(im.hold(id));
    let h = im.take_wanted()[0].2;
    assert!(!im.loaded(id, h, Err("http 503".into())), "no row was waiting: no layout");
    assert!(!im.failed(id), "not a failure");
    assert!(!im.slots[(id & IX_MASK) as usize].held, "and not held");
    assert!(im.frame(id).is_none());
    let w = im.take_wanted();
    assert_eq!(w.len(), 1, "a row's draw asks at once");
    assert!(im.loaded(id, w[0].2, Err("http 503".into())), "its own failure is recorded as ever");
    assert!(im.failed(id));
    assert!(im.frame(id).is_none() && im.take_wanted().is_empty(), "and waits its schedule");
  }

  // a row that was waiting on the warm's load is told it failed, asks again, and draws it once the host answers
  #[test]
  fn a_row_waiting_on_a_failed_warm_asks_again_and_draws_when_the_host_answers() {
    let mut im = Images::new(1.0);
    let id = im.id("https://cdn.7tv.app/emote/late/1x.webp", 28);
    assert!(im.hold(id));
    let h = im.take_wanted()[0].2;
    assert!(im.frame(id).is_none(), "a row draws it: loading");
    assert!(im.loaded(id, h, Err("timeout".into())), "the row is told to lay out again");
    assert!(!im.failed(id));
    assert!(im.frame(id).is_none());
    let w = im.take_wanted();
    assert_eq!(w.len(), 1, "it asks again");
    let px = 28;
    let frame = decode::Frame { rgba: vec![7; (px * px * 4) as usize].into(), delay_ms: 0 };
    im.loaded(id, w[0].2, Ok(Decoded { w: px, h: px, frames: vec![frame] }));
    assert!(im.frame(id).is_some(), "drawn once the host answers");
  }
}
