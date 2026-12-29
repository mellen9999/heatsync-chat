// webp (animated), gif (animated), png, jpeg (a stream's live preview), flat svg → straight-alpha rgba frames scaled to a target height.
// decoding at display size is the whole memory story: a 28px frame is 3KB, a 128px one 64KB
use std::io::Cursor;

pub struct Frame {
  pub rgba: Box<[u8]>,
  pub delay_ms: u32,
}

pub struct Decoded {
  pub w: u32,
  pub h: u32,
  pub frames: Vec<Frame>,
}

impl Decoded {
  pub fn bytes(&self) -> usize {
    self.frames.iter().map(|f| f.rgba.len()).sum()
  }
}

// hostile-input bounds: no emote needs more than this
const MAX_SIDE: u32 = 4096;
// source frames held at once; a longer animation keeps every other one (twice the time each), so
// its loop still plays whole
const MAX_FRAMES: usize = 512;
// frames read from one file, and the source pixels read in all: a hostile file stops here
const MAX_READS: usize = 4096;
const MAX_READ_BYTES: usize = 256 << 20;
const MAX_CANVAS_PX: u64 = 1024 * 1024;
// a still picture (a feed photo, a linked image) may be a real camera size: decoded once, scaled down
// right away, so only the moment of decoding holds it
const MAX_STILL_PX: u64 = 4096 * 3072;
// source frames held at once while decoding (full size, before scaling down)
const MAX_SRC_BYTES: usize = 48 << 20;
// decoded frames of one chat picture
const EMBED_BYTES: usize = 6 << 20;
// decoded frames of one emote, badge or avatar: an animation keeps the frames that fit
const EMOTE_BYTES: usize = 8 << 20;
// an emote's box is this many times as wide as it is tall (the site's 96 x 32): a wider picture is
// fitted inside it, shrunk, never stretched to the row's height. a hostile strip is squeezed, not allocated
const ROW_ASPECT: u32 = 3;

// the size an emote of w x h is drawn at in a row `target_h` high: the row's height, as wide as its
// shape says, but never past the box. a picture too wide for the box keeps its shape inside it (a 96x1
// line stays a 96x1 line, it is not stretched into a 512x32 bar)
pub fn emote_size(w: u32, h: u32, target_h: u32) -> (u32, u32) {
  let (w, h) = (w.max(1) as u64, h.max(1) as u64);
  let cap = (target_h * ROW_ASPECT).min(MAX_SIDE) as u64;
  let tw = (w * target_h as u64).div_ceil(h).max(1);
  if tw <= cap { (tw as u32, target_h) } else { (cap as u32, ((cap * h + w / 2) / w).max(1) as u32) }
}

// browsers treat ≤10ms as "unset" and play it at 100ms; match them
fn delay(ms: u32) -> u32 {
  if ms <= 10 { 100 } else { ms }
}

// in `target`: a popup's picture, shown on its own at a set size. when its frames do not fit the
// budget at the height asked, it is decoded smaller (down to half) before frames are thinned
pub const POPUP: u32 = 1 << 15;

// `target` = height in the low 15 bits. a nonzero high half is a chat picture: fit inside that width
// and the height, never enlarge, and keep its frames under EMBED_BYTES. an emote keeps the frames that fit EMOTE_BYTES, and is never
// wider than ROW_ASPECT × its height. frames past the budget are thinned evenly, never cut off the end:
// the loop is as long as the file's, so every size of one animation runs on the same clock
pub fn decode(bytes: &[u8], target: u32) -> Result<Decoded, String> {
  let (target_h, max_w, popup) = ((target & 0x7fff).clamp(1, 512), target >> 16, target & POPUP != 0);
  let (w, h, frames) = if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
    webp(bytes)?
  } else if bytes.starts_with(b"GIF8") {
    gif(bytes)?
  } else if bytes.starts_with(b"\x89PNG") {
    png(bytes)?
  } else if bytes.starts_with(b"\xff\xd8\xff") {
    jpeg(bytes)?
  } else if super::svg::is_svg(bytes) {
    super::svg::render(bytes)?
  } else {
    return Err("unknown image format".into());
  };
  if frames.is_empty() {
    return Err("no frames".into());
  }
  let (tw, th) = if max_w == 0 {
    emote_size(w, h, target_h)
  } else {
    let k = 1f64.min(max_w as f64 / w as f64).min(target_h as f64 / h as f64);
    (((w as f64 * k).round() as u32).clamp(1, MAX_SIDE), ((h as f64 * k).round() as u32).max(1))
  };
  let budget = if max_w == 0 { EMOTE_BYTES } else { EMBED_BYTES };
  let (tw, th) = if popup { fit_frames(tw, th, frames.len(), budget) } else { (tw, th) };
  let keep = (budget / (tw as usize * th as usize * 4)).max(1);
  let frames = spread(frames, keep)
    .into_iter()
    .map(|f| Frame {
      rgba: if (tw, th) == (w, h) { f.rgba } else { resize(&f.rgba, w, h, tw, th) },
      delay_ms: f.delay_ms,
    })
    .collect();
  Ok(Decoded { w: tw, h: th, frames })
}

fn max_frames(w: u32, h: u32) -> usize {
  (MAX_SRC_BYTES / (w as usize * h as usize * 4).max(1)).clamp(1, MAX_FRAMES)
}

fn max_reads(w: u32, h: u32) -> usize {
  (MAX_READ_BYTES / (w as usize * h as usize * 4).max(1)).clamp(1, MAX_READS)
}

// a popup's frames that would not all fit: smaller first, never below half the size asked
fn fit_frames(tw: u32, th: u32, n: usize, budget: usize) -> (u32, u32) {
  let need = n * tw as usize * th as usize * 4;
  if need <= budget {
    return (tw, th);
  }
  let k = (budget as f64 / need as f64).sqrt().max(0.5);
  (((tw as f64 * k) as u32).max(1), ((th as f64 * k) as u32).max(1))
}

// at most `keep` frames spread evenly over the loop, each shown for the time of the frames it stands for
fn spread(frames: Vec<Frame>, keep: usize) -> Vec<Frame> {
  let n = frames.len();
  if n <= keep {
    return frames;
  }
  let mut out: Vec<Frame> = Vec::with_capacity(keep);
  for (i, f) in frames.into_iter().enumerate() {
    // frame i starts a new kept frame when it is the first of its share of the loop
    if out.len() < keep && i == out.len() * n / keep {
      out.push(f);
    } else if let Some(last) = out.last_mut() {
      last.delay_ms = last.delay_ms.saturating_add(f.delay_ms);
    }
  }
  out
}

// source frames as they are read: past `cap`, every other held frame goes (its time to the one before)
// and from then on only every other frame read is kept, so a long loop is held whole at half the rate
struct Held {
  frames: Vec<Frame>,
  cap: usize,
  stride: usize,
  seen: usize,
}

impl Held {
  fn new(cap: usize) -> Self {
    Self { frames: Vec::new(), cap: cap.max(2), stride: 1, seen: 0 }
  }

  // false = this frame is not kept: give its time to the last kept one, skip building its pixels
  fn wants(&mut self, delay_ms: u32) -> bool {
    let keep = self.seen.is_multiple_of(self.stride);
    self.seen += 1;
    if !keep && let Some(last) = self.frames.last_mut() {
      last.delay_ms = last.delay_ms.saturating_add(delay_ms);
    }
    keep
  }

  fn push(&mut self, f: Frame) {
    if self.frames.len() == self.cap {
      let old = std::mem::take(&mut self.frames);
      let mut it = old.into_iter();
      while let Some(mut a) = it.next() {
        if let Some(b) = it.next() {
          a.delay_ms = a.delay_ms.saturating_add(b.delay_ms);
        }
        self.frames.push(a);
      }
      self.stride *= 2;
      // the frame in hand was asked for under the old stride: it is kept only if it still lands on one
      if !(self.seen - 1).is_multiple_of(self.stride) {
        if let Some(last) = self.frames.last_mut() {
          last.delay_ms = last.delay_ms.saturating_add(f.delay_ms);
        }
        return;
      }
    }
    self.frames.push(f);
  }
}

// `still` = one frame: a bigger canvas is fine; every frame of an animation is held, so those stay small
fn check_dims(w: u32, h: u32, still: bool) -> Result<(), String> {
  let cap = if still { MAX_STILL_PX } else { MAX_CANVAS_PX };
  if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || w as u64 * h as u64 > cap {
    return Err(format!("bad dimensions {w}x{h}"));
  }
  Ok(())
}

fn webp(bytes: &[u8]) -> Result<(u32, u32, Vec<Frame>), String> {
  let mut d = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
  let (w, h) = d.dimensions();
  check_dims(w, h, !d.is_animated())?;
  // a disposed frame clears to transparent, as browsers do (the file's own background hint is often
  // opaque white). left unset, the decoder never clears, so every frame smears over the last
  if d.is_animated() {
    d.set_background_color([0; 4]).map_err(|e| e.to_string())?;
  }
  let alpha = d.has_alpha();
  let len = d.output_buffer_size().ok_or("too large")?;
  let mut buf = vec![0u8; len];
  let to_rgba = |buf: &[u8]| -> Box<[u8]> {
    if alpha { buf.into() } else { buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect() }
  };
  if !d.is_animated() {
    d.read_image(&mut buf).map_err(|e| e.to_string())?;
    return Ok((w, h, vec![Frame { rgba: to_rgba(&buf), delay_ms: 0 }]));
  }
  let mut held = Held::new(max_frames(w, h));
  while held.seen < max_reads(w, h) {
    match d.read_frame(&mut buf) {
      Ok(ms) => {
        let delay_ms = delay(ms);
        if held.wants(delay_ms) {
          held.push(Frame { rgba: to_rgba(&buf), delay_ms });
        }
      }
      Err(image_webp::DecodingError::NoMoreFrames) => break,
      Err(e) if held.frames.is_empty() => return Err(e.to_string()),
      Err(_) => break,
    }
  }
  Ok((w, h, held.frames))
}

fn gif(bytes: &[u8]) -> Result<(u32, u32, Vec<Frame>), String> {
  let mut opts = gif::DecodeOptions::new();
  opts.set_color_output(gif::ColorOutput::RGBA);
  let mut d = opts.read_info(Cursor::new(bytes)).map_err(|e| e.to_string())?;
  let (w, h) = (d.width() as u32, d.height() as u32);
  check_dims(w, h, false)?;
  let mut canvas = vec![0u8; (w * h * 4) as usize];
  let mut held = Held::new(max_frames(w, h));
  while held.seen < max_reads(w, h) {
    let f = match d.read_next_frame() {
      Ok(Some(f)) => f,
      Ok(None) => break,
      Err(e) if held.frames.is_empty() => return Err(e.to_string()),
      Err(_) => break,
    };
    let saved = (f.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
    let (fx, fy, fw, fh) = (f.left as u32, f.top as u32, f.width as u32, f.height as u32);
    for y in 0..fh {
      for x in 0..fw {
        let (cx, cy) = (fx + x, fy + y);
        if cx >= w || cy >= h {
          continue;
        }
        let s = ((y * fw + x) * 4) as usize;
        let Some(px) = f.buffer.get(s..s + 4) else { continue };
        if px[3] != 0 {
          let c = ((cy * w + cx) * 4) as usize;
          canvas[c..c + 4].copy_from_slice(px);
        }
      }
    }
    let delay_ms = delay(f.delay as u32 * 10);
    if held.wants(delay_ms) {
      held.push(Frame { rgba: canvas.clone().into(), delay_ms });
    }
    match f.dispose {
      // a frame may sit partly or wholly off the canvas: clear only the part on it
      gif::DisposalMethod::Background if fx < w => {
        for y in fy..(fy + fh).min(h) {
          let a = ((y * w + fx) * 4) as usize;
          let b = ((y * w + (fx + fw).min(w)) * 4) as usize;
          canvas[a..b].fill(0);
        }
      }
      gif::DisposalMethod::Previous => {
        if let Some(s) = saved {
          canvas = s;
        }
      }
      _ => {}
    }
  }
  let mut frames = held.frames;
  if frames.len() == 1 {
    frames[0].delay_ms = 0;
  }
  Ok((w, h, frames))
}

fn png(bytes: &[u8]) -> Result<(u32, u32, Vec<Frame>), String> {
  let mut d = png::Decoder::new(Cursor::new(bytes));
  d.set_transformations(png::Transformations::normalize_to_color8());
  let mut r = d.read_info().map_err(|e| e.to_string())?;
  let (w, h) = (r.info().width, r.info().height);
  check_dims(w, h, true)?;
  let mut buf = vec![0u8; r.output_buffer_size().ok_or("too large")?];
  let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
  let px = &buf[..info.buffer_size()];
  let rgba: Box<[u8]> = match info.color_type {
    png::ColorType::Rgba => px.into(),
    png::ColorType::Rgb => px.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
    png::ColorType::GrayscaleAlpha => px.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
    png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
    png::ColorType::Indexed => return Err("unexpanded palette".into()),
  };
  if rgba.len() != (w * h * 4) as usize {
    return Err("short png".into());
  }
  Ok((w, h, vec![Frame { rgba, delay_ms: 0 }]))
}

// a still, opaque picture: the live preview twitch and youtube keep of a stream
fn jpeg(bytes: &[u8]) -> Result<(u32, u32, Vec<Frame>), String> {
  use zune_jpeg::JpegDecoder;
  use zune_jpeg::zune_core::bytestream::ZCursor;
  use zune_jpeg::zune_core::colorspace::ColorSpace;
  use zune_jpeg::zune_core::options::DecoderOptions;
  let opts = DecoderOptions::default()
    .jpeg_set_out_colorspace(ColorSpace::RGBA)
    .set_max_width(MAX_SIDE as usize)
    .set_max_height(MAX_SIDE as usize);
  let mut d = JpegDecoder::new_with_options(ZCursor::new(bytes), opts);
  d.decode_headers().map_err(|e| e.to_string())?;
  let info = d.info().ok_or("no jpeg header")?;
  let (w, h) = (info.width as u32, info.height as u32);
  check_dims(w, h, true)?;
  let rgba = d.decode().map_err(|e| e.to_string())?;
  if rgba.len() != (w * h * 4) as usize {
    return Err("short jpeg".into());
  }
  Ok((w, h, vec![Frame { rgba: rgba.into(), delay_ms: 0 }]))
}

// area-average resample in premultiplied space (no dark fringes on transparent edges)
pub fn resize(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Box<[u8]> {
  let mut out = vec![0u8; (dw * dh * 4) as usize];
  let (fx, fy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
  for dy in 0..dh {
    let y0 = dy as f32 * fy;
    let y1 = (y0 + fy).min(sh as f32);
    for dx in 0..dw {
      let x0 = dx as f32 * fx;
      let x1 = (x0 + fx).min(sw as f32);
      let mut acc = [0f32; 4];
      let mut area = 0f32;
      let mut sy = y0.floor() as u32;
      while (sy as f32) < y1 && sy < sh {
        let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
        let mut sx = x0.floor() as u32;
        while (sx as f32) < x1 && sx < sw {
          let wx = (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
          let wgt = wx * wy;
          let i = ((sy * sw + sx) * 4) as usize;
          let a = src[i + 3] as f32;
          acc[0] += src[i] as f32 * a * wgt;
          acc[1] += src[i + 1] as f32 * a * wgt;
          acc[2] += src[i + 2] as f32 * a * wgt;
          acc[3] += a * wgt;
          area += wgt;
          sx += 1;
        }
        sy += 1;
      }
      let o = ((dy * dw + dx) * 4) as usize;
      if acc[3] > 0.0 {
        out[o] = (acc[0] / acc[3]).round() as u8;
        out[o + 1] = (acc[1] / acc[3]).round() as u8;
        out[o + 2] = (acc[2] / acc[3]).round() as u8;
        out[o + 3] = (acc[3] / area.max(1e-6)).round().min(255.0) as u8;
      }
    }
  }
  out.into()
}

#[cfg(test)]
mod tests {
  use super::*;

  // a 16x8 jpeg, the left half red and the right half blue
  const JPEG: &[u8] = include_bytes!("../../tests/fixtures/jpeg-16x8-red-blue.jpg");

  #[test]
  fn a_jpeg_decodes_to_opaque_pixels_at_the_height_asked_and_junk_is_refused() {
    let d = decode(JPEG, 8).unwrap();
    assert_eq!((d.w, d.h, d.frames.len()), (16, 8, 1));
    let px = |x: usize, y: usize| {
      let i = (y * 16 + x) * 4;
      let p = &d.frames[0].rgba[i..i + 4];
      [p[0], p[1], p[2], p[3]]
    };
    let (l, r) = (px(2, 3), px(13, 3));
    assert!(l[0] > 200 && l[1] < 60 && l[2] < 60 && l[3] == 255, "left is red: {l:?}");
    assert!(r[2] > 200 && r[0] < 60 && r[1] < 60 && r[3] == 255, "right is blue: {r:?}");
    // shown smaller, it is scaled down
    assert_eq!((decode(JPEG, 4).unwrap().w, decode(JPEG, 4).unwrap().h), (8, 4));
    // a cut file and a header of nothing are errors, not a crash
    assert!(decode(&JPEG[..JPEG.len() / 2], 8).is_err() || decode(&JPEG[..40], 8).is_err());
    assert!(decode(&JPEG[..40], 8).is_err());
    assert!(decode(b"\xff\xd8\xff", 8).is_err());
  }

  // an animated gif of `n` frames, `w`x`h`, all one colour: a hostile one asks for a huge strip
  fn strip_gif(w: u16, h: u16, n: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
      let mut e = gif::Encoder::new(&mut bytes, w, h, &[255, 0, 0, 0, 0, 0]).unwrap();
      for _ in 0..n {
        let f =
          gif::Frame { width: w, height: h, buffer: vec![0; w as usize * h as usize].into(), ..Default::default() };
        e.write_frame(&f).unwrap();
      }
    }
    bytes
  }

  #[test]
  fn a_hostile_animated_strip_stays_inside_the_frame_budget() {
    // 4096x1 × 512 frames used to decode to 4096x28 each: ~235MB
    for (w, h, th) in [(4096, 1, 28), (1, 1024, 28), (4096, 1, 56)] {
      let d = decode(&strip_gif(w, h, 512), th).unwrap();
      assert!(d.bytes() <= EMOTE_BYTES, "{w}x{h}: {} bytes", d.bytes());
      assert!(!d.frames.is_empty());
      assert!(d.w <= th * ROW_ASPECT, "{w}x{h}: wide {}", d.w);
    }
  }

  fn loop_ms(d: &Decoded) -> u32 {
    d.frames.iter().map(|f| f.delay_ms).sum()
  }

  #[test]
  fn an_animation_past_the_budget_keeps_its_whole_loop() {
    // 190 frames at 336x112 is ~29MB; the budget holds 41 of them. they used to be the first 41,
    // so the loop ran 4.1s of 19s and restarted early, out of step with the same emote in chat
    let d = decode(&strip_gif(336, 112, 190), 112 | (1000 << 16)).unwrap();
    assert_eq!((d.w, d.h), (336, 112), "a chat picture keeps its size");
    assert!(d.bytes() <= EMBED_BYTES);
    assert_eq!(d.frames.len(), EMBED_BYTES / (336 * 112 * 4));
    assert_eq!(loop_ms(&d), 190 * 100, "the loop is as long as the file's");
  }

  #[test]
  fn a_popup_decodes_a_long_animation_smaller_before_it_drops_frames() {
    let d = decode(&strip_gif(336, 112, 190), 112 | (1000 << 16) | POPUP).unwrap();
    assert_eq!((d.w, d.h), (168, 56), "never below half the size asked");
    assert!(d.bytes() <= EMBED_BYTES);
    assert!(d.frames.len() > 160, "{} frames", d.frames.len());
    assert_eq!(loop_ms(&d), 190 * 100);
    // a short one keeps its size and every frame
    let d = decode(&strip_gif(336, 112, 20), 112 | (1000 << 16) | POPUP).unwrap();
    assert_eq!((d.w, d.h, d.frames.len()), (336, 112, 20));
  }

  #[test]
  fn more_source_frames_than_can_be_held_still_play_the_whole_loop() {
    // 700x700 source frames: only 25 are held at once while reading; 61 are in the file
    let d = decode(&strip_gif(700, 700, 61), 28).unwrap();
    assert!(d.frames.len() <= max_frames(700, 700), "{} frames", d.frames.len());
    assert!(d.frames.len() >= max_frames(700, 700) / 2);
    assert_eq!(loop_ms(&d), 61 * 100);
  }

  #[test]
  fn thinning_spreads_the_kept_frames_and_their_time() {
    let fr = |ms| Frame { rgba: Box::new([]), delay_ms: ms };
    let out = spread((1..=10).map(fr).collect(), 4);
    let got: Vec<u32> = out.iter().map(|f| f.delay_ms).collect();
    // shares of 10 over 4: frames 0-1, 2-4, 5-6, 7-9
    assert_eq!(got, [1 + 2, 3 + 4 + 5, 6 + 7, 8 + 9 + 10]);
    for cap in [2, 3, 5, 8] {
      let mut held = Held::new(cap);
      for ms in 1..=40 {
        if held.wants(ms) {
          held.push(fr(ms));
        }
      }
      assert!(held.frames.len() <= cap, "cap {cap}: {}", held.frames.len());
      assert_eq!(held.frames.iter().map(|f| f.delay_ms).sum::<u32>(), (1..=40).sum::<u32>(), "cap {cap}");
    }
  }

  #[test]
  fn an_ordinary_emote_keeps_all_its_frames() {
    let d = decode(&strip_gif(84, 28, 60), 28).unwrap();
    assert_eq!((d.w, d.h, d.frames.len()), (84, 28, 60));
  }

  // 7tv's alphabet-named emote is a plain 96x1 white line: at the row's height it was a 512x32 bar
  #[test]
  fn a_very_wide_emote_is_fitted_inside_the_box_never_stretched_to_the_row() {
    let line = strip_gif(96, 1, 1);
    assert_eq!(emote_size(96, 1, 32), (96, 1));
    let d = decode(&line, 32).unwrap();
    assert_eq!((d.w, d.h), (96, 1));
    assert_eq!(d.frames[0].rgba.len(), 96 * 4);
    // the same line at 2x and on a big line keeps the site's 3:1 box and its shape
    assert_eq!(emote_size(96, 1, 64), (192, 2));
    assert_eq!((decode(&line, 28).unwrap().w, decode(&line, 28).unwrap().h), (84, 1));
    // a 4:1 and a 10:1 emote shrink into the 3:1 box with their aspect kept
    assert_eq!(emote_size(128, 32, 32), (96, 24));
    assert_eq!(emote_size(320, 32, 32), (96, 10));
    // a hostile strip is the same rule, never wider than the box
    assert_eq!(emote_size(4096, 1, 28), (84, 1));
  }

  #[test]
  fn emotes_inside_the_box_are_sized_as_ever() {
    // at the row's height, up or down: 28px twitch art fills a 32 row, a big one shrinks to it
    assert_eq!(emote_size(28, 28, 32), (32, 32));
    assert_eq!(emote_size(64, 64, 32), (32, 32));
    assert_eq!(emote_size(96, 32, 32), (96, 32));
    assert_eq!(emote_size(41, 32, 32), (41, 32));
    // tall and tiny
    assert_eq!(emote_size(1, 96, 32), (1, 32));
    assert_eq!(emote_size(1, 1, 32), (32, 32));
    assert_eq!(emote_size(2, 100, 28), (1, 28));
  }

  #[test]
  fn rejects_garbage() {
    assert!(decode(b"", 28).is_err());
    assert!(decode(b"RIFF\0\0\0\0WEBPjunk", 28).is_err());
    assert!(decode(b"GIF89a", 28).is_err());
    assert!(decode(b"\x89PNG\r\n\x1a\n", 28).is_err());
  }

  #[test]
  fn resize_keeps_flat_color_and_alpha() {
    let src: Vec<u8> = [255, 135, 0, 255].repeat(4 * 4);
    let out = resize(&src, 4, 4, 2, 2);
    assert_eq!(&out[..4], &[255, 135, 0, 255]);
    let clear = vec![0u8; 4 * 4 * 4];
    assert!(resize(&clear, 4, 4, 2, 2).iter().all(|&b| b == 0));
  }

  #[test]
  fn a_gif_frame_off_the_canvas_does_not_crash() {
    let mut bytes = Vec::new();
    {
      let mut e = gif::Encoder::new(&mut bytes, 2, 2, &[255, 0, 0, 0, 0, 0]).unwrap();
      for left in [10, 0] {
        let mut f = gif::Frame { width: 2, height: 2, left, buffer: vec![0; 4].into(), ..Default::default() };
        f.dispose = gif::DisposalMethod::Background;
        e.write_frame(&f).unwrap();
      }
    }
    let d = decode(&bytes, 2).unwrap();
    assert_eq!(d.frames.len(), 2);
  }

  // a 4x2 animation: red on the left half (disposed), then green on the right half
  fn two_frame_webp(white_hint: bool) -> Vec<u8> {
    let vp8l = |rgba: &[u8]| {
      let mut out = Vec::new();
      image_webp::WebPEncoder::new(&mut out).encode(rgba, 2, 2, image_webp::ColorType::Rgba8).unwrap();
      out.split_off(12)
    };
    let chunk = |tag: &[u8], body: &[u8]| {
      let mut c = [tag, &(body.len() as u32).to_le_bytes()[..], body].concat();
      if body.len() % 2 == 1 {
        c.push(0);
      }
      c
    };
    let anmf = |x: u8, rgba: &[u8]| {
      let head = [x / 2, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 100, 0, 0, 0b11];
      chunk(b"ANMF", &[&head[..], &vp8l(rgba)].concat())
    };
    let hint = if white_hint { [255; 4] } else { [0; 4] };
    let body = [
      &b"WEBP"[..],
      &chunk(b"VP8X", &[0x12, 0, 0, 0, 3, 0, 0, 1, 0, 0]),
      &chunk(b"ANIM", &[&hint[..], &[0, 0]].concat()),
      &anmf(0, &[255, 0, 0, 255].repeat(4)),
      &anmf(2, &[0, 255, 0, 255].repeat(4)),
    ]
    .concat();
    chunk(b"RIFF", &body)
  }

  #[test]
  fn a_disposed_webp_frame_clears_to_transparent_not_a_smear() {
    for white_hint in [false, true] {
      let d = decode(&two_frame_webp(white_hint), 2).unwrap();
      assert_eq!((d.w, d.h, d.frames.len()), (4, 2, 2));
      let px = |f: usize, x: usize| &d.frames[f].rgba[x * 4..x * 4 + 4];
      assert_eq!(px(0, 0), [255, 0, 0, 255]);
      assert_eq!(px(0, 3)[3], 0, "the untouched half starts clear");
      assert_eq!(px(1, 0)[3], 0, "frame 1 was disposed, so its red is gone");
      assert_eq!(px(1, 3), [0, 255, 0, 255]);
    }
  }

  #[test]
  fn decodes_png() {
    let mut bytes = Vec::new();
    {
      let mut e = png::Encoder::new(&mut bytes, 2, 2);
      e.set_color(png::ColorType::Rgba);
      e.set_depth(png::BitDepth::Eight);
      let mut w = e.write_header().unwrap();
      w.write_image_data(&[255, 0, 0, 255].repeat(4)).unwrap();
    }
    let d = decode(&bytes, 4).unwrap();
    assert_eq!((d.w, d.h, d.frames.len()), (4, 4, 1));
    assert_eq!(&d.frames[0].rgba[..4], &[255, 0, 0, 255]);
  }

  #[test]
  fn an_svg_badge_decodes_down_to_the_badge_height() {
    let svg = br##"<svg viewBox="0 0 10 10"><path fill="#27b161" d="M0 0h10v10H0z"/></svg>"##;
    let d = decode(svg, 18).unwrap();
    assert_eq!((d.w, d.h, d.frames.len()), (18, 18, 1));
    assert_eq!(&d.frames[0].rgba[..4], &[0x27, 0xb1, 0x61, 255]);
  }

  #[test]
  fn a_photo_sized_still_decodes_but_an_animation_that_big_does_not() {
    let (w, h) = (1620, 2160);
    let mut bytes = Vec::new();
    {
      let mut e = png::Encoder::new(&mut bytes, w, h);
      e.set_color(png::ColorType::Rgb);
      e.set_depth(png::BitDepth::Eight);
      let mut wr = e.write_header().unwrap();
      wr.write_image_data(&vec![9; (w * h * 3) as usize]).unwrap();
    }
    let d = decode(&bytes, 320).unwrap();
    assert_eq!(d.h, 320, "decoded straight down to the size it shows at");
    assert!(check_dims(w, h, false).is_err() && check_dims(w, h, true).is_ok());
    assert!(check_dims(4096, 4096, true).is_err(), "still bounded");
  }
}
