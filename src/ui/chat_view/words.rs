// a line's words become text and emote boxes: its emotes by position or by name, the overlays stacked on
// them, the modifiers that change them, links and names in the rest. and, read as it goes, whether the line
// is only pictures (emotes/only.rs), in which case it is laid out again at twice the height

use super::layout::inline;
use super::modify::{bindings, land, look, settle, stub_width};
use super::{EmoteBox, Mention, Words};
use crate::emotes::mods::Fx;
use crate::emotes::only::{self, BIG_SCALE};
use crate::images::{ImgId, NO_IMG, url};
use crate::model::markup::Style;
use crate::model::message::{Message, Platform};
use crate::ui::res::Res;
use crate::ui::text;
use parley::InlineBox;

// a gigantified emote's height before the display scale (ext .hs-mc-gigantified: 56px)
const GIANT_PX: u16 = 56;

// words become text or emote boxes. twitch's own emotes come by position, the rest by name. `giant`: the
// last emote is drawn big, decoded at that height through the same picture path (the cache's cap holds).
// `big`: Some(the width a picture may take) when the row may draw a line of only pictures big. the line is
// read as it is drawn, one `only::Kind` per word, and when it is only pictures it is built again at twice the
// height from the same words (an overlay, a modifier, an emoji all grow with their picture). a picture that
// would not fit the row keeps the line as it was. true = it was drawn big
#[allow(clippy::too_many_arguments)]
pub(super) fn body(
  res: &mut Res,
  chan: &str,
  m: &Message,
  fold: Option<&std::ops::Range<usize>>,
  (giant, big): (bool, Option<f32>),
  s: &mut String,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
) -> (Words, bool) {
  let (at, slots, held) = (s.len(), ib.len(), boxes.len());
  let (words, read) = lay_words(res, chan, m, fold, giant, 1, s, ib, boxes);
  let Some(room) = big.filter(|_| read.verdict().big) else { return (words, false) };
  s.truncate(at);
  ib.truncate(slots);
  boxes.truncate(held);
  let (words, _) = lay_words(res, chan, m, fold, false, BIG_SCALE, s, ib, boxes);
  if ib[slots..].iter().all(|b| b.width <= room) {
    return (words, true);
  }
  s.truncate(at);
  ib.truncate(slots);
  boxes.truncate(held);
  (lay_words(res, chan, m, fold, giant, 1, s, ib, boxes).0, false)
}

// is the word at a..b one the picture replaced: the link it came from, or a gif's caption (words of the range)
pub(super) fn folded(fold: Option<&std::ops::Range<usize>>, a: usize, b: usize) -> bool {
  fold.is_some_and(|f| f.start <= a && b <= f.end)
}

// the height an emote of provider size `dims` is drawn at in a row whose emote height is `px`: its own 1x
// height, never past the row's (the site's rule: native size, 32px at most, times the size setting; a
// picture is never stretched up). the slot keeps the row's height, the picture sits centred in it. no known
// size: the row's height
pub(super) fn native_px(px: u16, dims: (u16, u16)) -> u16 {
  if dims.0 == 0 || dims.1 >= NATIVE_CAP || dims.1 == 0 {
    return px;
  }
  ((u32::from(px) * u32::from(dims.1) + NATIVE_CAP as u32 / 2) / NATIVE_CAP as u32).clamp(1, u32::from(px)) as u16
}

// the tallest 1x picture the site draws (`--emote-max-height`): at that size and over, an emote fills the row
const NATIVE_CAP: u16 = 32;

// the picture for an emote word at the height the line draws it. a big line asks for the provider's file
// that is tall enough (the 2x where chat has the 1x), and while that file fails it draws chat's own at the
// big height. the clock is the picture's own frames, whichever file it is: see Images::frame_at
fn pic(res: &mut Res, url: &str, px: u16, scaled: bool) -> ImgId {
  if scaled && let Some(r) = url::rung(url, res.images.px(px)) {
    let id = res.images.id(&r, px);
    if !res.images.failed(id) {
      return id;
    }
  }
  res.images.id(url, px)
}

// a cheer word's art at the size this display draws an emote (the 1x, 2x or 4x file) and its amount. only a twitch
// line tagged with bits is read, and only when its room's art is here (the app asks for it, app/cheers.rs)
fn cheer_art(res: &mut Res, room: &str, m: &Message, word: &str) -> Option<(Box<str>, u32)> {
  if m.platform != Platform::Twitch || m.x.as_ref().is_none_or(|x| x.bits == 0) || word.len() > 40 {
    return None;
  }
  let rung = match res.images.px(res.look.emote_px()) {
    ..=28 => 0,
    29..=56 => 1,
    _ => 2,
  };
  let animated = res.look.animate_emotes;
  let hit = res.cheers.art(&room.to_ascii_lowercase())?.word(word)?;
  Some((hit.tier.art(rung, animated)?.into(), hit.amount))
}

// a reply's body opens with `@parent ` (twitch's reply box types it); the reply line above the row already names
// them, so the row leaves that word out (ext: the same). only the one word naming the person replied to, in any
// case, and only when words follow it. the body is untouched: copy, search, hover and sending read all of it
fn lead_is_parent(m: &Message) -> bool {
  let Some(parent) = m.reply_to.as_deref().filter(|p| !p.is_empty()) else { return false };
  let Some(rest) = m.body.trim_start().strip_prefix('@') else { return false };
  let (name, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
  name.to_lowercase() == parent.trim_start_matches('@').to_lowercase() && !tail.trim().is_empty()
}

// the words of the line at `scale` times the emote height (1 = usual). also what each word was drawn as
#[allow(clippy::too_many_arguments)]
fn lay_words(
  res: &mut Res,
  chan: &str,
  m: &Message,
  fold: Option<&std::ops::Range<usize>>,
  giant: bool,
  scale: u16,
  s: &mut String,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
) -> (Words, only::Read) {
  let links = if res.links { crate::model::links::find(&m.body) } else { Vec::new() };
  // a feed post's bold / underlined runs, in bytes of the body
  let marks = m.x.as_deref().map_or(&[][..], |x| &x.marks[..]);
  let mut runs = Vec::new();
  let mut styled = Vec::new();
  let mut people = Vec::new();
  // `px` is the emote's usual height, what a word is looked up at; `dpx` the height it is drawn at
  let px = res.look.emote_px();
  let dpx = px * scale;
  let h = res.images.px(dpx);
  let mut read = only::Read::default();
  let mut prev_emote = false;
  // a lone emoji just written as text (where it starts in `s`, its body bytes): an overlay emote right
  // after it stacks on it, like on an emote
  // (and the end of its word, which holds the 0 of a `🌐0`)
  let mut emoji: Option<(usize, usize, usize, usize)> = None;
  let mut first = true;
  // the last emote drawn as a base: its box and its native size
  let mut last: Option<(usize, (u16, u16))> = None;
  // the top picture of the stack being built, at its drawn size, and the room the layers under it take
  let (mut layer, mut under) = ((0u32, 0u32), (0f32, 0f32));
  // the modifier words of the line and the emote each changes (`w! Kappa`, `Kappa ffzX`); the ones for
  // an emote still to come wait here
  let binds = bindings(res, chan, m, fold, px);
  let mut ahead = Fx::default();
  // the words of `ahead`, kept for the emote they land on
  let mut waiting: Vec<(u32, u32)> = Vec::new();
  // cheer words drawn as art so far on this line
  let mut cheers = 0;
  let lead = lead_is_parent(m);
  for (i, (a, b, word)) in crate::emotes::resolve::words(&m.body).enumerate() {
    // the reply line says who this answers: its `@name` is not drawn, nor the one space after it
    if lead && i == 0 {
      continue;
    }
    // a link folded into its picture is still a link: not a picture of the line
    if folded(fold, a, b) {
      read.push(only::Kind::Text);
      continue;
    }
    // a modifier changes its emote and leaves the line: before any emote of its own name
    if let Some(&Some(to)) = binds.get(i) {
      if to > i {
        read.push(only::Kind::Mod);
        ahead.add(word);
        waiting.push((a as u32, b as u32));
        continue;
      }
      if prev_emote && let Some(top) = boxes.last() {
        read.push(only::Kind::Mod);
        // it lands on an emoji overlay, which a glyph cannot carry: the word is spent and nothing turns
        if crate::emotes::resolve::words(&m.body).nth(to).is_some_and(|(_, _, w)| text::emoji_overlay(w).is_some()) {
          continue;
        }
        let mut fx = top.fx.iter().find(|f| f.0 as usize == top.zw.len()).map(|f| f.1.clone()).unwrap_or_default();
        fx.add(word);
        settle(ib, boxes, layer, under, fx);
        if let Some(top) = boxes.last_mut() {
          top.mods.push((a as u32, b as u32));
        }
        continue;
      }
    }
    let (found, blocked) = look(res, chan, m, (a, b), word, px);
    // an emote the viewer's switches hide: a stub with its category word, in the room its picture would take
    let hidden =
      if found.is_none() { crate::emotes::resolve::hidden_word(&mut res.sources(), chan, m, a, b, word) } else { None };
    // a twitch cheer word on a line twitch tagged with bits: its art, then its amount
    let mut cheer = if found.is_none() && hidden.is_none() && cheers < crate::model::cheermotes::MAX_PER_LINE {
      cheer_art(res, chan, m, word)
    } else {
      None
    };
    // `🌐0` where no emote of that name is: an emoji on top of the emote or emoji before it, else the emoji alone
    let over = if found.is_none() && cheer.is_none() && hidden.is_none() { text::emoji_overlay(word) } else { None };
    if let Some(g) = over {
      if prev_emote && let Some(last) = boxes.last_mut() {
        read.push(only::Kind::Overlay);
        last.over.push((1 + last.zw.len() as u8, g.into()));
        last.over_words.push((a as u32, b as u32));
        // a modifier waiting for this emoji has nothing to turn
        ahead = Fx::default();
        waiting.clear();
        let id = boxes.len().wrapping_sub(1) as u64;
        if let Some(slot) = ib.iter_mut().rev().find(|i| i.id == id) {
          slot.width = slot.width.max(h as f32);
        }
        continue;
      }
      if let Some((p, ea, eb, end)) = emoji.take() {
        read.push(only::Kind::Overlay);
        s.truncate(p);
        ahead = Fx::default();
        waiting.clear();
        (layer, under) = ((h, h), (h as f32, h as f32));
        ib.push(inline(boxes.len(), s.len(), h, h));
        boxes.push(EmoteBox {
          img: NO_IMG,
          zw: Vec::new(),
          zw_words: Vec::new(),
          mods: Vec::new(),
          bg: None,
          word: (a as u32, b as u32),
          blocked: false,
          stub: None,
          stand_in: None,
          glyph: Some(m.body[ea..eb].into()),
          glyph_word: (ea as u32, end as u32),
          over: vec![(1, g.into())],
          over_words: vec![(a as u32, b as u32)],
          fx: Vec::new(),
        });
        prev_emote = true;
        continue;
      }
    }
    match found {
      // a blocked overlay just vanishes; a blocked base keeps its slot
      Some((_, _, true, _)) if (prev_emote || emoji.is_some()) && blocked => continue,
      // an overlay on an emoji: the emoji's text becomes a slot with the emoji drawn under the overlay
      Some((url, dims, true, _)) if !prev_emote && let Some((p, ea, eb, end)) = emoji.take() => {
        read.push(only::Kind::Overlay);
        s.truncate(p);
        let img = pic(res, &url, native_px(dpx, dims), scale > 1);
        let w = res.images.width(img, dims).max(h);
        (layer, under) = ((res.images.width(img, dims), h), (h as f32, h as f32));
        ib.push(inline(boxes.len(), s.len(), w, h));
        boxes.push(EmoteBox {
          img,
          zw: Vec::new(),
          zw_words: Vec::new(),
          mods: Vec::new(),
          bg: None,
          word: (a as u32, b as u32),
          blocked: false,
          stub: None,
          stand_in: None,
          glyph: Some(m.body[ea..eb].into()),
          glyph_word: (ea as u32, end as u32),
          over: Vec::new(),
          over_words: Vec::new(),
          fx: Vec::new(),
        });
        settle(ib, boxes, layer, under, std::mem::take(&mut ahead));
        land(boxes, &mut waiting);
        prev_emote = true;
      }
      Some((url, dims, true, _)) if prev_emote => {
        read.push(only::Kind::Overlay);
        let img = pic(res, &url, native_px(dpx, dims), scale > 1);
        // an overlay wider than its base widens the slot: the whole stack is the slot, so each animation
        // frame repaints all of it (a slot only as wide as the base left the overlay's sides frozen)
        let w = res.images.width(img, dims) as f32;
        let id = boxes.len().wrapping_sub(1) as u64;
        if let Some(slot) = ib.iter_mut().rev().find(|i| i.id == id) {
          (layer, under) = ((w as u32, h), (slot.width, slot.height));
          slot.width = slot.width.max(w);
        }
        if let Some(last) = boxes.last_mut() {
          last.zw.push(img);
          last.zw_words.push((a as u32, b as u32));
        }
        settle(ib, boxes, layer, under, std::mem::take(&mut ahead));
        land(boxes, &mut waiting);
        continue;
      }
      Some((url, dims, _, _)) => {
        // a blocked emote is a dashed box that holds its place, not a picture
        read.push(if blocked { only::Kind::Text } else { only::Kind::Emote });
        if !first {
          s.push(' ');
        }
        let img = pic(res, &url, native_px(dpx, dims), scale > 1);
        let w = res.images.width(img, dims);
        emoji = None;
        (layer, under) = ((w, h), (0.0, h as f32));
        ib.push(inline(boxes.len(), s.len(), w, h));
        last = Some((boxes.len(), dims));
        boxes.push(EmoteBox {
          img,
          zw: Vec::new(),
          zw_words: Vec::new(),
          mods: Vec::new(),
          bg: None,
          word: (a as u32, b as u32),
          blocked,
          stub: None,
          stand_in: None,
          glyph: None,
          glyph_word: (0, 0),
          over: Vec::new(),
          over_words: Vec::new(),
          fx: Vec::new(),
        });
        settle(ib, boxes, layer, under, std::mem::take(&mut ahead));
        land(boxes, &mut waiting);
        prev_emote = true;
      }
      None if let Some(hd) = hidden => {
        read.push(only::Kind::Text);
        // modifiers wait for an emote, never for a later one past a stub
        ahead = Fx::default();
        waiting.clear();
        if !first {
          s.push(' ');
        }
        let w = stub_width(res, hd.word, hd.dims, h);
        emoji = None;
        ib.push(inline(boxes.len(), s.len(), w, h));
        boxes.push(EmoteBox {
          img: NO_IMG,
          zw: Vec::new(),
          zw_words: Vec::new(),
          mods: Vec::new(),
          bg: None,
          word: (a as u32, b as u32),
          blocked: false,
          stub: Some((hd.word, crate::ui::theme::stub_ink(hd.word))),
          stand_in: None,
          glyph: None,
          glyph_word: (0, 0),
          over: Vec::new(),
          over_words: Vec::new(),
          fx: Vec::new(),
        });
        prev_emote = false;
      }
      None if let Some((url, amount)) = cheer.take() => {
        cheers += 1;
        read.push(only::Kind::Text);
        ahead = Fx::default();
        waiting.clear();
        if !first {
          s.push(' ');
        }
        let img = res.images.id(&url, px);
        let w = res.images.width(img, (0, 0));
        emoji = None;
        ib.push(inline(boxes.len(), s.len(), w, res.images.px(px)));
        boxes.push(EmoteBox {
          img,
          zw: Vec::new(),
          zw_words: Vec::new(),
          mods: Vec::new(),
          bg: None,
          word: (a as u32, b as u32),
          blocked: false,
          stub: None,
          stand_in: None,
          glyph: None,
          glyph_word: (0, 0),
          over: Vec::new(),
          over_words: Vec::new(),
          fx: Vec::new(),
        });
        let p0 = s.len();
        s.push_str(&amount.to_string());
        styled.push((p0..s.len(), Style::Ink(crate::model::cheermotes::ink(amount))));
        prev_emote = false;
      }
      None => {
        // modifiers wait for an emote, never for a later one past text
        ahead = Fx::default();
        waiting.clear();
        // an emoji with a 0 that sat on nothing: the emoji, without the 0 (and a base like any lone emoji)
        let end = b;
        let (word, b) = over.map_or((word, b), |g| (g, a + g.len()));
        // a run carries on over the space before this word only when that word is text too
        let joined = !first && !prev_emote;
        if !first {
          s.push(' ');
        }
        let p0 = s.len();
        s.push_str(word);
        if !word.is_empty() {
          // emoji written as text are pictures too, one each; any other word is a word
          let pictures = text::emoji_only(word);
          if pictures == 0 {
            read.push(only::Kind::Text);
          }
          (0..pictures).for_each(|_| read.push(only::Kind::Emoji));
          emoji = (pictures == 1).then_some((p0, a, b, end));
          for mk in marks {
            let (lo, hi) = (mk.range.start as usize, mk.range.end as usize);
            if lo < b && a < hi {
              let from = if lo > a {
                p0 + lo - a
              } else if joined && lo < a {
                p0 - 1
              } else {
                p0
              };
              styled.push((from..p0 + hi.min(b) - a, mk.style));
            }
          }
        }
        // the words of a link answer clicks
        let mut linked = false;
        for (k, _) in links.iter().enumerate().filter(|(_, l)| l.range.start < b && a < l.range.end) {
          runs.push((p0..s.len(), k));
          linked = true;
        }
        // names in the words (a link's words are not names)
        if !linked && word.len() >= 3 {
          for f in crate::model::chatters::names(word) {
            let Some(p) = res.chatters.person(m.platform, &word[f.name.clone()], f.at) else { continue };
            people.push(Mention {
              range: p0 + f.full.start..p0 + f.full.end,
              login: word[f.name].to_ascii_lowercase().into(),
              color: p.color,
              paint: p.paint,
              art: None,
              hang: false,
            });
          }
        }
        prev_emote = false;
      }
    }
    first = false;
  }
  if let (true, Some((k, dims))) = (giant, last) {
    gigantify(res, k, dims, ib, boxes);
  }
  ((links, runs, people, styled), read)
}

// the emote in box `k` drawn at the big height: its picture asked for at that size, its slot widened to
// match. one with overlays stacked on it, or a blocked one, stays as it was
fn gigantify(res: &mut Res, k: usize, dims: (u16, u16), ib: &mut [InlineBox], boxes: &mut [EmoteBox]) {
  let Some(b) = boxes.get_mut(k).filter(|b| b.zw.is_empty() && b.over.is_empty() && !b.blocked) else { return };
  let Some(url) = res.images.url(b.img).map(Box::<str>::from) else { return };
  let big = res.look.emote_px().max(GIANT_PX);
  let img = res.images.id(&url, big);
  let (w, h) = (res.images.width(img, dims), res.images.px(big));
  let (w, h) = b.fx.first().map_or((w, h), |f| f.1.size((w, h)));
  b.img = img;
  if let Some(slot) = ib.iter_mut().rev().find(|i| i.id == k as u64) {
    slot.width = w as f32;
    slot.height = h as f32;
  }
}
