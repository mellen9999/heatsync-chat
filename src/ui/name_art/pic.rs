// a 7tv picture paint that moves (an animated webp under `url`): the name's coverage and shadows are built once, then
// each frame of the picture is shaded onto them. only what the picture changes is redone, a name whose frame has not
// changed is not touched, and nothing is kept per frame (a frame is the bitmap of the last one drawn)
use std::sync::Arc;

use super::{Art, ArtKey, Cov, MAX_ANIMS, NameArts, Picture, shade, shadow_layers};
use crate::cosmetics::paint::Paint;

pub(super) struct PicEntry {
  nick: Box<str>,
  paint: Arc<Paint>,
  cov: Cov,
  shadows: Vec<Vec<[f32; 4]>>,
  art: Art,
  // which frame `art` shows (the address of its pixels: a frame is one allocation for as long as it is held)
  shown: usize,
  used: u64,
}

// which frame this is, for "has it changed"
pub fn stamp(px: &[u8]) -> usize {
  px.as_ptr() as usize
}

impl NameArts {
  // paint motion is on: the paints that move do
  pub fn motion(&self) -> bool {
    self.motion
  }

  // the name wearing a frame of its picture: built the first time (`cov` measures the glyphs then, `frame` is what it
  // wears), after that the frame last shaded. a redraw of the row (a key, a scroll) shades nothing; the name's own tick
  // (`pic_next`) moves it on. a changed display name, or a changed picture under the same key, starts over
  pub fn pic(
    &mut self,
    key: &ArtKey,
    nick: &str,
    paint: &Arc<Paint>,
    cov: impl FnOnce() -> Cov,
    frame: Picture,
    at: usize,
  ) -> &Art {
    self.tick += 1;
    let hit = self.pics.get(key).is_some_and(|e| *e.nick == *nick && Arc::ptr_eq(&e.paint, paint));
    if !hit {
      if self.pics.len() >= MAX_ANIMS && !self.pics.contains_key(key) {
        let oldest = self.pics.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone());
        if let Some(k) = oldest {
          self.pics.remove(&k);
        }
      }
      let cov = cov();
      let shadows = shadow_layers(&cov, paint);
      let art = shade(&cov, &shadows, key.color, paint, Some(frame));
      let entry = PicEntry { nick: nick.into(), paint: paint.clone(), cov, shadows, art, shown: at, used: self.tick };
      self.pics.insert(key.clone(), entry);
    }
    let e = self.pics.get_mut(key).expect("present");
    e.used = self.tick;
    &e.art
  }

  // the next frame of a name already drawn: None when its frame is the one on screen (nothing to repaint) or the
  // name is gone from the cache (the next full draw builds it again)
  pub fn pic_next(&mut self, key: &ArtKey, frame: Picture, at: usize) -> Option<&Art> {
    let e = self.pics.get_mut(key)?;
    if e.shown == at {
      return None;
    }
    e.art = shade(&e.cov, &e.shadows, key.color, &e.paint, Some(frame));
    e.shown = at;
    Some(&e.art)
  }
}
