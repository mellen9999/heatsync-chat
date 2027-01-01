//! a gray notice or status line of a platform ("youtube: not live right now", "not sent", "room is full") wears that
//! platform's logo like a chat row, never the letters [T] [K] [Y]

use super::layout::layout_row;
use super::*;
use crate::ui::res::Res;
use crate::ui::theme;

const TAGS: Opts = Opts { ts: false, tags: true, find: None, yt: ("", "") };

fn lay(res: &mut Res, m: &Message, o: Opts) -> (usize, String) {
  let l = layout_row(res, "c", m, 0, 600, o);
  (l.boxes.len(), l.text.to_string())
}

#[test]
fn a_platform_notice_wears_the_logo_not_the_letters() {
  let mut res = Res::new(1.0);
  for (p, letters) in [(Platform::Twitch, "[T]"), (Platform::Kick, "[K]"), (Platform::Youtube, "[Y]")] {
    let mut m = Message::system(1, p, "a notice");
    m.stamp_feed("@kripparrian");
    let (boxes, text) = lay(&mut res, &m, TAGS);
    assert_eq!(boxes, 1, "{p:?}: the logo picture");
    assert!(!text.contains(letters), "{p:?}: no {letters} in {text:?}");
  }
}

// youtube's logo must link: a notice that names its own channel (the feed key it is about) links there and wears the
// logo, whatever the tab's own channel is; one that names nothing anywhere keeps the letter, as every youtube line does
#[test]
fn a_youtube_notice_names_its_channel_and_wears_the_logo() {
  let mut res = Res::new(1.0);
  let mut m = Message::system(1, Platform::Youtube, "youtube: not live right now (@kripparrian)");
  m.stamp_feed("@kripparrian");
  let l = layout_row(&mut res, "c", &m, 0, 600, TAGS);
  assert_eq!(l.boxes.len(), 1, "the logo picture");
  assert!(!l.text.contains("[Y]"), "no letters in {:?}", l.text);
  assert_eq!(&*l.mark_links[0].1, "https://www.youtube.com/@kripparrian", "a click opens the channel");
  let bare = Message::system(1, Platform::Youtube, "youtube: not live right now");
  assert!(lay(&mut res, &bare, TAGS).1.contains("[Y]"), "no video and no channel anywhere: the letter");
}

// the app's own status line (Message::status) is no chat row: it wears no mark at all
#[test]
fn a_status_line_wears_no_mark() {
  let mut res = Res::new(1.0);
  let (boxes, text) = lay(&mut res, &Message::status(1, "added x to slot 1"), TAGS);
  assert_eq!(boxes, 0);
  assert!(!text.contains("[T]"));
}

// the three notices drawn for real, logos landed: HSC_SHOT=path.png keeps the frame for eyeballing
#[test]
fn the_notices_are_drawn_with_their_logos() {
  use crate::ui::canvas::{Canvas, Rect};
  let mut res = Res::new(2.0);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.tags = true;
  v.resize(760);
  v.set_youtube("@kripparrian");
  let mut yt = Message::system(1, Platform::Youtube, "youtube: not live right now (@kripparrian)");
  yt.stamp_feed("@kripparrian");
  v.push(Message::system(1, Platform::Twitch, "twitch: room is full"));
  v.push(Message::system(2, Platform::Kick, "kick: chat is off"));
  v.push(yt);
  let area = Rect::new(0, 0, 760, 150);
  let mut c = Canvas::new(760, 150);
  v.draw(&mut c, &mut res, area, area);
  for (id, url, h) in res.images.take_wanted() {
    // true means the rows must lay out again, which is done next
    res.images.loaded(id, h, crate::images::logo::picture(&url, h));
  }
  v.relayout();
  c.fill(area, theme::bg());
  v.draw(&mut c, &mut res, area, area);
  // the logos are brand colours: twitch purple, kick green, youtube red, none of them in the dim gray words
  let has = |want: fn(u32) -> bool| c.px.iter().any(|&p| want(p));
  assert!(has(|p| (p >> 16) & 0xff > 0x80 && (p >> 8) & 0xff < 0x60 && p & 0xff > 0xc0), "twitch's purple");
  assert!(has(|p| (p >> 8) & 0xff > 0xc0 && (p >> 16) & 0xff < 0x60 && p & 0xff < 0x60), "kick's green");
  assert!(has(|p| (p >> 16) & 0xff > 0xc0 && (p >> 8) & 0xff < 0x40 && p & 0xff < 0x40), "youtube's red");
  if let Ok(path) = std::env::var("HSC_SHOT") {
    let mut rgb = Vec::with_capacity(c.px.len() * 3);
    for p in &c.px {
      rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).unwrap()), 760, 150);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&rgb).unwrap();
  }
}
