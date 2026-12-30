//! a 7tv picture paint that moves (an animated webp under `url`, 115 of the 145 picture paints) moves on a name:
//! the picture's own frames, only while the name is on screen, at most at the display cap, nothing with motion off.
//! the paint is a real `/api/cosmetics/batch` row (tests/fixtures/stv_paint_animated_url.json)
use super::*;
use crate::cosmetics::Cosmetic;
use crate::cosmetics::paint::Paint as P;
use crate::images::decode::{Decoded, Frame};
use crate::ui::canvas::Canvas;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn paint() -> Arc<P> {
  let row: serde_json::Value =
    serde_json::from_str(include_str!("../../../tests/fixtures/stv_paint_animated_url.json")).unwrap();
  Arc::new(P::parse(&row).expect("the fixture paints a name"))
}

fn said(login: &str, body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = login.into();
  m.nick = login.into();
  m.body = body.into();
  m
}

fn solid(px: [u8; 4], delay_ms: u32) -> Frame {
  Frame { rgba: px.repeat(32 * 16).into(), delay_ms }
}

// the shine's `1x_static.webp` is its first frame; `1x.webp` the whole loop (two frames of a second here, so a
// test reads either one without racing the clock)
fn serve(res: &mut Res) {
  for (id, url, h) in res.images.take_wanted() {
    let frames =
      if url.ends_with("_static.webp") { vec![solid(RED, 0)] } else { vec![solid(RED, 1000), solid(BLUE, 1000)] };
    res.images.loaded(id, h, Ok(Decoded { w: 32, h: 16, frames }));
  }
}

fn on_screen(motion: bool) -> (Res, ChatView, Canvas, Rect) {
  let mut res = Res::new(1.0);
  res.arts.set_motion(motion);
  let mut m = said("en_demo1", "gg");
  m.user_id = "10000003".into();
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  v.push(m);
  let area = Rect::new(0, 0, 400, 40);
  let mut c = Canvas::new(400, 40);
  v.draw(&mut c, &mut res, area, area);
  res.cosmetics.put(&PaintId::Twitch(10000003), Some(Cosmetic { paint: Some(paint()), ..Default::default() }));
  v.touch_sender("10000003");
  // the first draw asks for the pictures, they land, the next draw wears them
  for _ in 0..3 {
    v.draw(&mut c, &mut res, area, area);
    serve(&mut res);
  }
  v.draw(&mut c, &mut res, area, area);
  (res, v, c, area)
}

fn tint(c: &Canvas) -> (usize, usize) {
  let n = |f: fn(u32) -> bool| c.px.iter().filter(|p| f(**p)).count();
  (n(|p| (p >> 16 & 255) > 200 && (p & 255) < 60), n(|p| (p & 255) > 200 && (p >> 16 & 255) < 60))
}

#[test]
fn the_fixture_is_an_animated_picture_paint() {
  assert!(matches!(&paint().fill, crate::cosmetics::paint::Fill::Image { still, full }
    if still.ends_with("/1x_static.webp") && full.ends_with("/1x.webp")));
}

#[test]
fn an_animated_picture_paint_plays_its_frames_on_a_name() {
  let (mut res, mut v, mut c, area) = on_screen(true);
  let (red, blue) = tint(&c);
  assert!(red > 20 && blue == 0, "the first frame: red {red} blue {blue}");
  assert_eq!(v.animated_names(), 1, "a moving picture paint asks to be ticked");
  assert!(v.next_anim.is_some_and(|ms| ms >= 33), "at most the display cap: {:?}", v.next_anim);
  // nothing has moved on yet: a tick leaves the screen alone
  assert!(v.animate(&mut c, &mut res, area).is_none(), "the same frame is not repainted");
  res.images.fast_forward(1000);
  let r = v.animate(&mut c, &mut res, area).expect("the next frame repaints");
  assert!(r.w < area.w && r.h <= 40, "only the name's own rect: {r:?}");
  let (red, blue) = tint(&c);
  assert!(blue > 20 && red == 0, "the second frame: red {red} blue {blue}");
  // and round again
  res.images.fast_forward(1000);
  v.animate(&mut c, &mut res, area).expect("the loop restarts");
  assert!(tint(&c).0 > 20);
}

#[test]
fn a_picture_paint_holds_still_with_motion_off_and_off_screen() {
  let (mut res, mut v, mut c, area) = on_screen(false);
  assert_eq!((v.animated_names(), v.next_anim), (0, None), "motion off: a still, nothing ticks");
  res.images.fast_forward(1000);
  assert!(v.animate(&mut c, &mut res, area).is_none());
  let (red, blue) = tint(&c);
  assert!(red > 20 && blue == 0, "held on the first frame: red {red} blue {blue}");
  let (mut res, mut v, mut c, _) = on_screen(true);
  res.images.fast_forward(1000);
  assert!(v.animate(&mut c, &mut res, Rect::new(300, 0, 100, 40)).is_none(), "off screen: no repaint");
}
