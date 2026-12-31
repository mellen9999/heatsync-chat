use super::layout::post_refs;
use super::*;
use crate::cosmetics::id::PaintId;
use crate::fake::Fake;
use crate::model::message::union_legs;
use crate::ui::canvas::Canvas;
use crate::ui::res::{EMBED_PX, Look};
use crate::ui::theme;
use std::time::{Duration, Instant};

#[test]
fn post_refs_are_whole_words() {
  let ids = |s: &str| post_refs(s, 0).into_iter().map(|r| r.1.into_string()).collect::<Vec<_>>();
  assert_eq!(ids(">>3t and >>4a, not a>>5 or >>xyz1234 or >>Ab"), ["00003t", "00004a"]);
  assert_eq!(post_refs("x >>9", 2)[0].0, 2..5);
  assert!(ids(">> >>").is_empty());
}

#[test]
fn picture_waits_for_its_size_then_folds_the_link() {
  use crate::images::decode::{Decoded, Frame};
  let mut res = Res::new(1.0);
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.nick = "bob".into();
  m.body = "look https://i.imgur.com/a.png".into();
  let boxes = |res: &mut Res| layout_row(res, "c", &m, 0, 400, NO_OPTS);
  // not loaded: no box, link stays as text, and nothing was requested by measuring
  let l = boxes(&mut res);
  assert!((l.boxes.len(), l.embed.is_some()) == (0, true));
  assert!(res.images.take_wanted().is_empty());
  // drawing asks for it, fit to the row width
  res.images.want(l.embed.unwrap());
  let (id, url, target) = res.images.take_wanted().remove(0);
  assert!(url.starts_with("https://heatsync.org/api/img?url="));
  assert_eq!((target & 0xffff, target >> 16), (EMBED_PX as u32, 400 - MARK_W as u32 - 8));
  let d = Decoded { w: 120, h: 80, frames: vec![Frame { rgba: vec![0; 120 * 80 * 4].into(), delay_ms: 0 }] };
  assert!(res.images.loaded(id, target, Ok(d)));
  let l = boxes(&mut res);
  assert_eq!(l.boxes.len(), 1);
  // the same size again needs no relayout; a failure removes the slot
  assert!(res.images.loaded(id, target, Err("x".into())), "a failure lays out again");
  assert_eq!(boxes(&mut res).boxes.len(), 0);
  res.media = false;
  assert!(boxes(&mut res).embed.is_none());
}

#[test]
fn seventv_badge_follows_the_cosmetics_answer() {
  use crate::badges::Badge;
  use crate::cosmetics::Cosmetic;
  let mut res = Res::new(1.0);
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.user_id = "42".into();
  m.nick = "bob".into();
  m.body = "hi".into();
  let n = |res: &mut Res| layout_row(res, "c", &m, 0, 400, NO_OPTS).boxes.len();
  // unknown chatter: no badge yet, but the ask is queued
  assert_eq!(n(&mut res), 0);
  assert_eq!(res.cosmetics.take_wanted(), vec![crate::cosmetics::id::PaintId::Twitch(42)]);
  let badge = Badge { url: "https://cdn.7tv.app/badge/B/2x.webp".into(), bg: None };
  res.cosmetics.put(
    &crate::cosmetics::id::PaintId::Twitch(42),
    Some(Cosmetic { paint: None, badge: Some(badge), ..Default::default() }),
  );
  assert_eq!(n(&mut res), 1);
  res.cosmetics.on = false;
  assert_eq!(n(&mut res), 0);
}

#[test]
fn bttv_badge_shows_for_its_holder_behind_its_switch() {
  use crate::badges::{Badge, Source, UserBadges};
  let mut res = Res::new(1.0);
  let badge = Badge { url: "https://cdn.betterttv.net/badges/developer.svg".into(), bg: None };
  res.badges.set_users(Source::Bttv, UserBadges { list: vec![badge], users: [(42, vec![0])].into() });
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.user_id = "42".into();
  m.nick = "bob".into();
  m.body = "hi".into();
  let n = |res: &mut Res, m: &Message| layout_row(res, "c", m, 0, 400, NO_OPTS).boxes.len();
  assert_eq!(n(&mut res, &m), 1);
  let mut other = m.clone();
  other.user_id = "43".into();
  assert_eq!(n(&mut res, &other), 0, "only its holder");
  res.look.third_badges = false;
  assert_eq!(n(&mut res, &m), 0, "bttv badges off");
}

#[test]
fn painted_name_draws_shaded_and_only_the_name() {
  use crate::cosmetics::{Cosmetic, paint::Paint as P};
  let mut res = Res::new(1.0);
  let paint = P::parse(&serde_json::json!({"id": "G", "function": "linear-gradient", "angle": 90,
    "stops": [{"at": 0, "color": 0xff0000ffu32 as i32}, {"at": 1, "color": 0x0000ffffu32 as i32}]}))
  .unwrap();
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.user_id = "42".into();
  m.nick = "wwwwwwwwwwww".into();
  m.color = theme::green();
  m.body = "wwwwwwwwwwww".into();
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  v.push(m);
  let area = Rect::new(0, 0, 400, 40);
  let mut c = Canvas::new(400, 40);
  // unknown chatter: plain green name, ask queued
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(res.cosmetics.take_wanted(), vec![crate::cosmetics::id::PaintId::Twitch(42)]);
  let tint = |c: &Canvas| {
    let (mut red, mut blue, mut green) = (0, 0, 0);
    for p in &c.px {
      let (r, g, b) = (p >> 16 & 255, p >> 8 & 255, p & 255);
      red += (r > 200 && g < 60 && b < 100) as u32;
      blue += (b > 200 && r < 100 && g < 60) as u32;
      green += (g > 200 && r < 60 && b < 60) as u32;
    }
    (red, blue, green)
  };
  let (r0, b0, g0) = tint(&c);
  assert!(g0 > 20 && r0 == 0 && b0 == 0);
  res.cosmetics.put(
    &crate::cosmetics::id::PaintId::Twitch(42),
    Some(Cosmetic { paint: Some(Arc::new(paint)), badge: None, ..Default::default() }),
  );
  v.touch_sender("42");
  v.draw(&mut c, &mut res, area, area);
  let (r1, b1, g1) = tint(&c);
  // the name now runs red to blue; the body line is untouched (still plain white, no green left)
  assert!(r1 > 10 && b1 > 10 && g1 == 0, "{r1} {b1} {g1}");
  assert!(res.arts.len() == 1);
  // switching paints off puts the plain name back
  res.cosmetics.on = false;
  v.relayout();
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(tint(&c).2, g0);
}

#[test]
fn heatsync_native_solid_paint_colors_the_name() {
  use crate::cosmetics::{Cosmetic, paint::Paint as P};
  for zoom in [1.0, 1.3, 2.0] {
    let mut res = Res::new(zoom);
    let spec = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]},
    "glow": null, "effects": [{"id": "twirl", "speed": 1}]});
    let paint = P::from_hs(&spec).unwrap();
    // a real history line, through the real irc parser
    let raw = "@flags;subscriber=1;first-msg=0;rm-received-ts=1793376500527;display-name=en_demo1;emotes;color=#FF0000;turbo=0;tmi-sent-ts=1793376500347;user-type;mod=0;badge-info=subscriber/55;user-id=10000003;badges=subscriber/2048,ewc-2026-diamond/1;id=2f3d789f;room-id=10000002;historical=1 :en_demo1!en_demo1@en_demo1.tmi.twitch.tv PRIVMSG #nl_demo1 :watching the mentalist while gaming Ratting";
    let (_, crate::net::irc::Chat::Msg(m)) = crate::net::irc::to_chat(&crate::net::irc::parse(raw).unwrap()).unwrap()
    else {
      panic!()
    };
    let mut v = ChatView::new(10, "c".into());
    v.zebra = false;
    v.resize(400);
    v.push(m);
    // tall enough for the whole wrapped row at this zoom (120px at 2x): it is drawn from the bottom, so a short
    // canvas clips the name away
    let h = (80.0 * zoom).ceil() as i32;
    let area = Rect::new(0, 0, 400, h);
    let mut c = Canvas::new(400, h);
    v.draw(&mut c, &mut res, area, area);
    assert_eq!(res.cosmetics.take_wanted(), vec![crate::cosmetics::id::PaintId::Twitch(10000003)]);
    res.cosmetics.put(
      &crate::cosmetics::id::PaintId::Twitch(10000003),
      Some(Cosmetic { paint: Some(Arc::new(paint)), badge: None, ..Default::default() }),
    );
    v.touch_sender("10000003");
    v.draw(&mut c, &mut res, area, area);
    let amber = c.px.iter().filter(|p| (*p >> 16 & 255) > 200 && (*p >> 8 & 255) > 120 && (*p & 255) < 60).count();
    let red = c.px.iter().filter(|p| (*p >> 16 & 255) > 200 && (*p >> 8 & 255) < 60 && (*p & 255) < 60).count();
    assert!(amber > 20 && red == 0, "zoom {zoom} amber {amber} red {red}");
  }
}

// a real paint: an animated name ticks only while it is on screen, and never with motion off
#[test]
fn animated_names_tick_only_while_visible() {
  use crate::cosmetics::{Cosmetic, paint::Paint as P};
  let spec = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]},
    "glow": null, "scene": {"weather": {"id": "petals", "tint": "#d7408c", "speed": 1, "density": 1},
    "backdrop": {"id": "synth", "tint": "#0ca43d", "speed": 1}}, "effects": [{"id": "twirl", "speed": 1}, {"id": "coin", "speed": 1}]});
  let paint = Arc::new(P::from_hs(&spec).unwrap());
  let mut m = said("en_demo1", "gg");
  m.user_id = "10000003".into();
  let setup = |motion: bool| {
    let mut res = Res::new(1.0);
    res.arts.set_motion(motion);
    let mut v = ChatView::new(10, "c".into());
    v.zebra = false;
    v.resize(400);
    v.push(m.clone());
    let area = Rect::new(0, 0, 400, 40);
    let mut c = Canvas::new(400, 40);
    v.draw(&mut c, &mut res, area, area);
    res.cosmetics.put(
      &crate::cosmetics::id::PaintId::Twitch(10000003),
      Some(Cosmetic { paint: Some(paint.clone()), badge: None, ..Default::default() }),
    );
    v.touch_sender("10000003");
    v.draw(&mut c, &mut res, area, area);
    (res, v, c, area)
  };
  let (mut res, mut v, mut c, area) = setup(true);
  assert_eq!(v.next_anim, Some(TICK_SMOOTH_MS), "a visible animated name asks for ticks");
  // a viewport that does not contain the name: no repaint, no further ticks
  let out = v.animate(&mut c, &mut res, Rect::new(300, 0, 100, 40));
  assert!(out.is_none() && v.next_anim.is_none(), "off-screen: idle");
  // on screen: only the name's own rect is damaged
  let (mut res, mut v, mut c, area2) = setup(true);
  let r = v.animate(&mut c, &mut res, area2).expect("damage");
  assert!(r.w < area.w && r.h <= 40);
  assert_eq!(v.next_anim, Some(TICK_SMOOTH_MS));
  // motion off: a still frame, nothing ever ticks
  let (mut res, mut v, mut c, area) = setup(false);
  assert_eq!(v.next_anim, None);
  assert!(v.animate(&mut c, &mut res, area).is_none());
}

// a name over a scene wears a plate that reaches past it: its row keeps 4px each side and 1px each line
// above and below. a row whose paint has no scene, and a row with no paint, do not move at all
#[test]
fn a_scene_plate_keeps_its_room_and_no_other_row_moves() {
  use crate::cosmetics::{Cosmetic, paint::Paint as P};
  let scene = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]},
    "glow": null, "scene": {"backdrop": {"id": "graveyard", "tint": "#808080", "speed": 1}}, "effects": []});
  let flat = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]},
    "glow": null, "effects": [{"id": "pulse", "speed": 1}]});
  // (the row's height, the name's x, width and whether it is drawn with the room, the line's width)
  let row = |spec: Option<&serde_json::Value>, scale: f32| {
    let mut res = Res::new(scale);
    let mut v = ChatView::new(10, "c".into());
    v.zebra = false;
    v.resize(600);
    let mut m = said("ennortix", "gg");
    m.user_id = "10000003".into();
    v.push(m);
    let area = Rect::new(0, 0, 600, 60);
    let mut c = Canvas::new(600, 60);
    v.draw(&mut c, &mut res, area, area);
    if let Some(s) = spec {
      res.cosmetics.put(
        &crate::cosmetics::id::PaintId::Twitch(10000003),
        Some(Cosmetic { paint: Some(Arc::new(P::from_hs(s).unwrap())), badge: None, ..Default::default() }),
      );
      v.touch_sender("10000003");
    }
    v.draw(&mut c, &mut res, area, area);
    let r = &v.rows[0];
    let laid = r.laid.as_ref().unwrap();
    (r.height, laid.names.first().map(|n| (n.x, n.w, n.hang)), laid.layout.full_width())
  };
  for scale in [1.0f32, 2.0] {
    let (h0, none, w0) = row(None, scale);
    let (h1, flat_name, w1) = row(Some(&flat), scale);
    let (h2, plate_name, w2) = row(Some(&scene), scale);
    let (px, py) = ((4.0 * scale).round() as i32, scale.round() as i32);
    assert!(none.is_none(), "no paint, no art");
    assert_eq!(h1, h0, "{scale}x: a paint with no scene keeps the row's height");
    assert_eq!(h2, h0 + 2 * py, "{scale}x: a plate keeps its 1px above and below");
    let (flat_name, plate_name) = (flat_name.unwrap(), plate_name.unwrap());
    assert!(!flat_name.2 && plate_name.2, "only the plate's name is drawn with its room");
    assert_eq!(plate_name.0, flat_name.0 + px as f32, "{scale}x: 4px before the name");
    assert_eq!(plate_name.1, flat_name.1, "the name is as wide as ever");
    assert_eq!(w1, w0, "{scale}x: no room kept without a plate");
    assert_eq!(w2, w1 + 2.0 * px as f32, "{scale}x: 4px after the name too, before the colon");
  }
}

// a name in the words over a scene wears the same plate, and the row keeps its room like the site's margin
// does: the plate (4px past the name each side) never lands on the glyphs beside it. a name with no scene, and a
// line with no painted name, do not move at all
#[test]
fn a_painted_mention_keeps_room_for_its_plate_off_the_neighbouring_glyphs() {
  use crate::cosmetics::{Cosmetic, paint::Paint as P};
  use parley::PositionedLayoutItem;
  let scene = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]},
    "glow": null, "scene": {"backdrop": {"id": "graveyard", "tint": "#808080", "speed": 1}}, "effects": []});
  let flat = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]},
    "glow": null, "effects": [{"id": "pulse", "speed": 1}]});
  // the glyph runs of the line: (text start, text end, x, right edge), in the order laid out
  let runs = |l: &Laid| {
    let mut out = Vec::new();
    for line in l.layout.lines() {
      for item in line.items() {
        if let PositionedLayoutItem::GlyphRun(gr) = item {
          let t = gr.run().text_range();
          out.push((t.start, t.end, gr.offset(), gr.offset() + gr.advance()));
        }
      }
    }
    out
  };
  let row = |spec: Option<&serde_json::Value>, scale: f32| {
    let mut res = Res::new(scale);
    let id = PaintId::Twitch(10000004);
    if let Some(spec) = spec {
      res.cosmetics.seed(
        id.clone(),
        Cosmetic { paint: Some(Arc::new(P::from_hs(spec).unwrap())), badge: None, ..Default::default() },
      );
      res.chatters.learned(Platform::Twitch, "carol", theme::cyan(), Some(id));
    } else {
      res.chatters.learned(Platform::Twitch, "carol", theme::cyan(), None);
    }
    // the mention touches the words either side (no space), so the room is all that parts them
    let m = said("bob", "yo,@carol,ok");
    let laid = layout_row(&mut res, "c", &m, 0, 600, NO_OPTS);
    let h = laid.layout.height();
    (laid, h)
  };
  for scale in [1.0f32, 2.0] {
    let (none, h0) = row(None, scale);
    let (flat_l, h1) = row(Some(&flat), scale);
    let (plate, h2) = row(Some(&scene), scale);
    let (px, py) = ((4.0 * scale).round(), scale.round());
    assert!(none.names.iter().all(|n| &*n.nick != "@carol"), "no paint, no art");
    assert_eq!(h1, h0, "{scale}x: a paint with no scene keeps the row's height");
    assert!((h2 - (h0 + 2.0 * py)).abs() < 0.01, "{scale}x: a plate keeps its 1px above and below ({h0} {h2})");
    assert_eq!(flat_l.layout.full_width(), none.layout.full_width(), "{scale}x: no room kept without a plate");
    assert!(
      (plate.layout.full_width() - (flat_l.layout.full_width() + 2.0 * px)).abs() < 0.01,
      "{scale}x: 4px before and 4px after the name"
    );
    let mention = |l: &Laid| l.names.iter().find(|n| &*n.nick == "@carol").map(|n| (n.x, n.w, n.hang));
    let (fx, fw, fhang) = mention(&flat_l).unwrap();
    let (x, w, hang) = mention(&plate).unwrap();
    assert!(!fhang && hang, "only the plate's name is drawn with its room");
    assert_eq!((x, w), (fx + px, fw), "{scale}x: the name moved 4px in, as wide as ever");
    // the plate: the name's box and the site's overhang each side. the glyphs just before and after the name
    // must end before its left edge and start after its right edge (the flat row touches them: no room)
    let at = &plate.mentions.iter().find(|n| n.hang).unwrap().range;
    let r = runs(&plate);
    let before = r.iter().filter(|r| r.1 <= at.start).map(|r| r.3).fold(0.0f32, f32::max);
    let after = r.iter().filter(|r| r.0 >= at.end).map(|r| r.2).fold(f32::MAX, f32::min);
    assert!(before <= x - px + 0.01, "{scale}x: the plate's left edge {} is on the words before it ({before})", x - px);
    assert!(
      after >= x + w + px - 0.01,
      "{scale}x: the plate's right edge {} is on the words after it ({after})",
      x + w + px
    );
    let r = runs(&flat_l);
    let at = &flat_l.mentions[0].range;
    let before = r.iter().filter(|r| r.1 <= at.start).map(|r| r.3).fold(0.0f32, f32::max);
    assert!(before > fx - px, "{scale}x: without the room the same plate would sit on the words before it");
  }
}

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };

// a feed post: its author's twitch id asks for their paint, the paint animates like in chat, and
// only the ▲ (not the heat or the replies beside it) answers a vote click
// archived history comes without ids: once one is known those lines take it and ask for the paint,
// but never someone else's lines or another platform's
#[test]
fn lines_without_an_id_adopt_it_and_ask_for_the_paint() {
  let line = |p: Platform, login: &str, uid: &str| {
    let mut m = Message::system(0, p, "hi");
    m.kind = Kind::Chat;
    m.login = login.into();
    m.nick = login.into();
    m.user_id = uid.into();
    m
  };
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "x".into());
  v.resize(500);
  v.push(line(Platform::Twitch, "en_demo1", ""));
  v.push(line(Platform::Twitch, "alice", ""));
  v.push(line(Platform::Kick, "en_demo1", ""));
  let area = Rect::new(0, 0, 500, 200);
  let mut c = Canvas::new(500, 200);
  v.draw(&mut c, &mut res, area, area);
  assert!(res.cosmetics.take_wanted().is_empty(), "no ids, nothing to ask");
  v.adopt_id("en_demo1", "10000003");
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(res.cosmetics.take_wanted(), vec![crate::cosmetics::id::PaintId::Twitch(10000003)]);
  let ids: Vec<&str> = v.rows.iter().map(|r| &*r.msg.user_id).collect();
  assert_eq!(ids, vec!["10000003", "", ""]);
}

#[test]
fn feed_rows_wear_animated_paints_and_the_arrow_alone_votes() {
  use crate::cosmetics::{Cosmetic, paint::Paint as P};
  let spec = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]},
    "glow": null, "scene": null, "effects": [{"id": "twirl", "speed": 1}]});
  let paint = Arc::new(P::from_hs(&spec).unwrap());
  let post = crate::model::post::parse(&serde_json::json!({"base36_id": "00abc1", "username": "en_demo1",
    "user_id": "10000003", "platform": "twitch", "content": "gg", "heat": 20, "reply_count": 2}))
  .unwrap();
  let mut res = Res::new(1.0);
  res.look.timestamps = true;
  let mut v = ChatView::new(10, "feed".into());
  v.top = true;
  v.zebra = false;
  v.resize(500);
  v.push(crate::model::post::message(&post, Some("me"), true));
  let area = Rect::new(0, 0, 500, 40);
  let mut c = Canvas::new(500, 40);
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(res.cosmetics.take_wanted(), vec![crate::cosmetics::id::PaintId::Twitch(10000003)]);
  res.cosmetics.put(
    &crate::cosmetics::id::PaintId::Twitch(10000003),
    Some(Cosmetic { paint: Some(paint), badge: None, ..Default::default() }),
  );
  v.touch_sender("10000003");
  v.draw(&mut c, &mut res, area, area);
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(v.next_anim, Some(TICK_SMOOTH_MS), "a painted feed name ticks while on screen");
  let hits: Vec<i32> = (0..500).filter(|&x| v.vote_at(area, x, 8, &mut res).is_some()).collect();
  assert!(!hits.is_empty(), "the arrow is hittable");
  assert!(hits.windows(2).all(|w| w[1] == w[0] + 1) && hits.len() < 30, "only the arrow: {hits:?}");
  assert_eq!(v.vote_at(area, hits[0], 8, &mut res).as_deref(), Some("00abc1"));
  assert!(v.vote_at(area, 2, 8, &mut res).is_none());
  // the >>id alone opens the thread: a short run at the line's start, not the name or the arrow
  let ids: Vec<i32> = (0..500).filter(|&x| v.thread_at(area, x, 8, &mut res).is_some()).collect();
  assert!(!ids.is_empty() && ids.windows(2).all(|w| w[1] == w[0] + 1) && ids.len() < 60, "only >>abc1: {ids:?}");
  assert_eq!(v.thread_at(area, ids[0], 8, &mut res).as_deref(), Some("00abc1"));
  assert!(!ids.contains(&hits[0]));
  // logged out: no arrow, nothing to hit
  let mut v = ChatView::new(10, "feed".into());
  v.top = true;
  v.resize(500);
  v.push(crate::model::post::message(&post, Some("me"), false));
  assert!((0..500).all(|x| v.vote_at(area, x, 8, &mut res).is_none()));
}

// the same number from twitch, kick and youtube asks for three different people's paints,
// and a paint arriving for one dresses only that one's lines
#[test]
fn chat_lines_ask_for_paints_in_their_own_namespace() {
  use crate::cosmetics::{Cosmetic, id::PaintId, paint::Paint as P};
  let spec = serde_json::json!({"v": 2, "base": {"type": "solid", "angle": 0, "stops": [{"pos": 0, "color": "#ffb000"}]}, "glow": null, "scene": null, "effects": []});
  let paint = Arc::new(P::from_hs(&spec).unwrap());
  let yt = "UC0123456789abcdefghij_-";
  let line = |p: Platform, id: &str| {
    let mut m = said("bob", "hi");
    m.platform = p;
    m.user_id = id.into();
    m
  };
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(500);
  for m in
    [line(Platform::Twitch, "5"), line(Platform::Kick, "5"), line(Platform::Youtube, yt), line(Platform::Kick, "")]
  {
    v.push(m);
  }
  let area = Rect::new(0, 0, 500, 120);
  let mut c = Canvas::new(500, 120);
  v.draw(&mut c, &mut res, area, area);
  let mut asked = res.cosmetics.take_wanted();
  asked.sort_by_key(PaintId::wire);
  assert_eq!(asked, vec![PaintId::Twitch(5), PaintId::Kick(5), PaintId::Youtube(yt.into())]);
  // kick 5 wears a paint: twitch 5's line stays plain
  res.cosmetics.put(&PaintId::Kick(5), Some(Cosmetic { paint: Some(paint), badge: None, ..Default::default() }));
  assert!(res.cosmetics.get(&PaintId::Twitch(5)).is_none());
  assert!(res.cosmetics.get(&PaintId::Kick(5)).is_some());
}

fn said(login: &str, body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = login.into();
  m.nick = login.into();
  m.body = body.into();
  m
}

#[test]
fn avatars_off_ask_for_nothing_and_hold_no_room() {
  let mut res = Res::new(1.0);
  let m = said("bob", "hi");
  let boxes = |res: &mut Res| {
    layout_row(res, "c", &m, 0, 400, Opts { ts: false, tags: false, find: None, yt: ("", "") }).boxes.len()
  };
  assert!(!res.look.avatars, "off like the ext");
  assert_eq!(boxes(&mut res), 0);
  assert!(res.avatars.take_wanted().is_empty() && res.avatars.len() == 0);
  res.look.avatars = true;
  // on: the square is held at once, one ask queued, however often the line is laid out
  assert_eq!(boxes(&mut res), 1);
  assert_eq!(boxes(&mut res), 1);
  assert_eq!(res.avatars.take_wanted(), vec![(Platform::Twitch, "bob".into())]);
  // the answer turns the stand-in into the picture, with the box unchanged
  let url = "https://static-cdn.jtvnw.net/jtv_user_pictures/a-70x70.png";
  assert!(res.avatars.put(Platform::Twitch, "bob", Some(url.into())));
  let laid = layout_row(&mut res, "c", &m, 0, 400, Opts { ts: false, tags: false, find: None, yt: ("", "") });
  assert_eq!(laid.boxes.len(), 1);
  assert_ne!(laid.boxes[0].img, ImgId::MAX);
  assert!(laid.boxes[0].stand_in.is_some());
  // a notice never gets one
  let sys = Message::system(1, Platform::Twitch, "x");
  let n =
    layout_row(&mut res, "c", &sys, 0, 400, Opts { ts: false, tags: false, find: None, yt: ("", "") }).boxes.len();
  assert_eq!(n, 0);
}

// a superchat's row is support: the navy fill every paid event wears, as in the ext
#[test]
fn a_youtube_superchat_row_wears_the_support_fill() {
  let line = |kind: &str| {
    crate::net::relay::youtube(
      &serde_json::json!({"type": kind, "user": "@redacted3", "text": "hi", "amount": "$4.99"}),
    )
    .unwrap()
  };
  assert_eq!(fill::of(&line("superchat"), 0, true).map(|f| f.bg), Some(theme::fill_navy()));
  assert!(fill::of(&line("text"), 0, true).is_none(), "a plain line gets none");
}

// a youtube chatter's picture rides in with the line: no ask is made, the stand-in holds the box until it lands,
// and an older line of the same name picks it up too
#[test]
fn a_youtube_line_wears_the_face_its_frame_brought() {
  let mut res = Res::new(1.0);
  res.look.avatars = true;
  let mut m = said("@alpha_one", "hi");
  m.platform = Platform::Youtube;
  let laid =
    |res: &mut Res| layout_row(res, "c", &m, 0, 400, Opts { ts: false, tags: false, find: None, yt: ("", "") });
  assert_eq!(laid(&mut res).boxes[0].img, ImgId::MAX, "the stand-in until the picture lands");
  assert!(res.avatars.take_wanted().is_empty(), "youtube is never asked");
  assert!(res.avatars.put(Platform::Youtube, "@alpha_one", Some("https://yt4.ggpht.com/aaaa=s64-c-k".into())));
  let after = laid(&mut res);
  assert_eq!(after.boxes.len(), 1);
  assert_ne!(after.boxes[0].img, ImgId::MAX);
}

#[test]
fn a_missing_picture_draws_its_letter_in_a_box() {
  let mut res = Res::new(1.0);
  res.look.avatars = true;
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(300);
  v.push(said("bob", "hi"));
  let area = Rect::new(0, 0, 300, 40);
  let mut c = Canvas::new(300, 40);
  v.draw(&mut c, &mut res, area, area);
  let (_, ink) = crate::avatars::tile("bob", "bob");
  let n = (0..300 * 40).filter(|&i| c.px[i] & 0xffffff == ink).count();
  assert!(n >= 4 * 17, "the box outline and letter are in the avatar color, got {n}");
}

#[test]
fn filtered_lines_take_no_room_and_come_back() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.filtered = true;
  v.resize(400);
  filter::edit(|f| f.bots = true);
  v.push(said("bob", "hi"));
  let one = v.content_height(&mut res);
  v.push(said("nightbot", "!commands"));
  v.push(said("nightbot", "!discord"));
  assert_eq!(v.content_height(&mut res), one);
  // can't select what is hidden
  v.select_move(-1, &mut res, 100);
  assert_eq!(&*v.selected().unwrap().login, "bob");
  v.select_move(-1, &mut res, 100);
  assert_eq!(&*v.selected().unwrap().login, "bob");
  // the switch goes off: they are all back
  filter::edit(|f| f.bots = false);
  v.refilter();
  assert_eq!(v.content_height(&mut res), one * 3);
  // a list tab (not filtered) ignores the rules
  filter::edit(|f| f.bots = true);
  let mut list = ChatView::new(50, "feed".into());
  list.resize(400);
  list.push(said("nightbot", "!x"));
  assert_eq!(list.content_height(&mut res), one);
}

#[test]
fn search_keeps_matching_lines_walks_them_and_clears() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  for (who, what) in [("bob", "hello world"), ("alice", "bye"), ("bobby", "HELLO again")] {
    v.push(said(who, what));
  }
  let h = v.height_at(0, &mut res);
  assert_eq!(v.content_height(&mut res), 3 * h);
  assert_eq!(v.set_search("hello", &mut res, 200), 2);
  assert_eq!(v.content_height(&mut res), 2 * h);
  // lines that arrive later are judged too
  v.push(said("carl", "hello!"));
  v.push(said("dan", "nope"));
  assert_eq!(v.found(), 3);
  assert_eq!(v.set_search("@bob", &mut res, 200), 2);
  assert_eq!(v.set_search("hello", &mut res, 200), 3);
  // n / N wrap round the three
  assert_eq!(v.search_step(1, &mut res, 200), Some((1, 3)));
  assert_eq!(&*v.selected().unwrap().login, "bob");
  assert_eq!(v.search_step(1, &mut res, 200), Some((2, 3)));
  assert_eq!(v.search_step(1, &mut res, 200), Some((3, 3)));
  assert_eq!(v.search_step(1, &mut res, 200), Some((1, 3)));
  assert_eq!(v.search_step(-1, &mut res, 200), Some((3, 3)));
  assert_eq!(v.set_search("zzz", &mut res, 200), 0);
  assert!(v.selected().is_none() && v.search_step(1, &mut res, 200).is_none());
  // clearing brings every line back
  assert_eq!(v.set_search("", &mut res, 200), 5);
  assert!(!v.searching());
  assert_eq!(v.content_height(&mut res), 5 * h);
}

#[test]
fn a_hit_is_drawn_in_reverse_video() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  v.push(said("bob", "hello world"));
  let (mut c, area) = (Canvas::new(400, 60), Rect::new(0, 0, 400, 60));
  let white = |c: &Canvas| c.px.iter().filter(|&&p| p == theme::fg()).count();
  v.draw(&mut c, &mut res, area, area);
  let plain = white(&c);
  v.set_search("hello", &mut res, 60);
  v.draw(&mut c, &mut res, area, area);
  // a solid bar behind five letters is far more white than the glyphs ever were
  assert!(white(&c) > plain + 300, "{} vs {plain}", white(&c));
}

// the picked line is reversed like the active tab: white behind black words, no outline
#[test]
fn the_picked_line_is_drawn_reversed() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  v.push(said("bob", "hello world"));
  let (mut c, area) = (Canvas::new(400, 60), Rect::new(0, 0, 400, 60));
  let white = |c: &Canvas| c.px.iter().filter(|&&p| p == theme::fg()).count();
  v.draw(&mut c, &mut res, area, area);
  let before = white(&c);
  v.select_move(-1, &mut res, 60);
  assert!(v.selected().is_some());
  c.fill(area, theme::bg());
  v.draw(&mut c, &mut res, area, area);
  // most of the line is a white fill, not a 1px edge; the words are dark shades on it
  let line = res.text.line_px as usize;
  assert!(white(&c) > before + 400 * line / 2, "{} vs {before}", white(&c));
  let words = c.px.iter().filter(|&&p| p != theme::fg() && p != 0).count();
  assert!(words > 0, "the words are antialiased dark shades on the white");
  crate::bench::dump(&c);
  v.deselect();
  c.fill(area, theme::bg());
  v.draw(&mut c, &mut res, area, area);
  assert!(white(&c) < before + 400, "unpicked, the fill goes away");
}

#[test]
fn a_muted_line_keeps_its_name_but_not_its_words() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.filtered = true;
  v.resize(120);
  filter::edit(|f| _ = f.mute("quiet", None));
  // far longer than one row
  v.push(said("quiet", &"word ".repeat(80)));
  v.push(said("loud", &"word ".repeat(80)));
  let h = |v: &mut ChatView, res: &mut Res, i| v.height_at(i, res);
  assert!(h(&mut v, &mut res, 0) < h(&mut v, &mut res, 1));
}

// the yellow edge on a person's first line since the app opened is gone; twitch's own first-message row stays purple
#[test]
fn a_first_line_since_the_app_opened_has_no_yellow_edge_and_a_twitch_first_message_stays_purple() {
  let mk = |login: &str, first: bool| {
    let mut m = said(login, "hello");
    m.login = login.into();
    if first {
      m.flags |= flag::FIRST;
    }
    m
  };
  // each row alone on a fresh view: the person's first line since the app opened
  let (plain, _) = painted(vec![mk("a", false)], 30);
  let row = (plain.h - 6) as usize * plain.w as usize;
  assert!(
    plain.px[row..row + MARK_W as usize].iter().all(|&p| p == theme::bg()),
    "no mark at the left of a plain first line"
  );
  assert_eq!(plain.inked(theme::yellow()), 0, "no yellow anywhere on it");
  // a regular's next line looks the same as the first
  let (again, _) = painted(vec![mk("a", false), mk("A", false)], 60);
  assert_eq!(again.inked(theme::yellow()), 0);
  // twitch's first message ever in the channel: the purple row, and its label, as before
  let (first, _) = painted(vec![mk("b", true)], 60);
  assert_eq!(first.px[(first.h - 6) as usize * first.w as usize], theme::fill_purple());
  assert!(first.inked(theme::magenta()) > 200, "the label's words");
  assert_eq!(first.inked(theme::yellow()), 0);
  // the first-message switch off: the same line is a plain row with no label
  let mut res = Res::new(1.0);
  res.look.first_row = false;
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  v.push(mk("b", true));
  let (mut c, area) = (Canvas::new(400, 60), Rect::new(0, 0, 400, 60));
  v.draw(&mut c, &mut res, area, area);
  assert_ne!(c.px[(c.h - 6) as usize * c.w as usize], theme::fill_purple());
  assert_eq!(c.inked(theme::magenta()), 0, "no label either");
}

#[test]
fn selection_walks_lines_and_skips_system() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(100, "c".into());
  v.resize(400);
  let mut f = Fake::new(1);
  for i in 0..5 {
    let mut m = f.message(i);
    m.kind = Kind::Chat;
    m.id = format!("m{i}").into();
    v.push(m);
  }
  v.push(Message::system(9, Platform::Twitch, "joined"));
  assert!(v.selected().is_none());
  v.select_move(-1, &mut res, 1000);
  assert_eq!(&*v.selected().unwrap().id, "m4");
  v.select_move(-2, &mut res, 1000);
  assert_eq!(&*v.selected().unwrap().id, "m2");
  // past the newest line it stays put rather than landing on the system line
  v.select_move(5, &mut res, 1000);
  assert_eq!(&*v.selected().unwrap().id, "m4");
  v.deselect();
  assert!(v.selected().is_none());
}

#[test]
fn emote_hit_testing_and_blocked_slot() {
  use crate::emotes::{Emote, Provider};
  let mut res = Res::new(1.0);
  let url = "https://cdn.7tv.app/emote/01ABC/1x.webp";
  let emote = Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  res.emotes.set(None, Provider::SevenTv, [("Kappa".into(), emote)].into());
  let mut v = ChatView::new(10, "c".into());
  v.resize(400);
  let mut m = Fake::new(1).message(1);
  m.kind = Kind::Chat;
  m.emotes = Box::new([]);
  m.body = "hi Kappa yo".into();
  v.push(m);
  let area = Rect::new(0, 0, 400, 200);
  let scan = |v: &mut ChatView, res: &mut Res| {
    (0..400).step_by(2).find_map(|x| (150..200).find_map(|y| v.emote_at(area, x, y, res)))
  };
  let hit = scan(&mut v, &mut res).expect("emote under the pointer");
  assert_eq!((&*hit.name, &*hit.url), ("Kappa", url));
  // plain words are not emotes
  assert!(v.emote_at(area, 10, 199, &mut res).is_none());
  // blocked: still hit-testable (so a click can unblock) and still holds its slot
  res.blocked.block("Kappa", url, Scope::Channel);
  v.relayout();
  assert_eq!(&*scan(&mut v, &mut res).unwrap().name, "Kappa");
}

#[test]
fn an_emote_that_failed_to_load_is_its_name() {
  use crate::emotes::{Emote, Provider};
  let mut res = Res::new(1.0);
  let url = "https://cdn.7tv.app/emote/01ABC/1x.webp";
  res.emotes.set(
    None,
    Provider::SevenTv,
    [("Kappa".into(), Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into(),
  );
  let mut m = Fake::new(1).message(1);
  m.kind = Kind::Chat;
  m.emotes = Box::new([]);
  m.body = "hi Kappa yo".into();
  let lay = |res: &mut Res| layout_row(res, "c", &m, 0, 400, NO_OPTS);
  let before = lay(&mut res);
  assert_eq!(before.boxes.len(), 1, "still loading: its slot");
  let id = before.boxes[0].img;
  res.images.want(id);
  let (id, _, target) = res.images.take_wanted().remove(0);
  assert!(res.images.loaded(id, target, Err("x".into())));
  let after = lay(&mut res);
  assert_eq!(after.boxes.len(), 0, "failed: no slot, the word is text");
}

#[test]
fn a_hit_on_a_stacked_emote_yields_every_layer() {
  use crate::emotes::{Emote, Provider};
  let mut res = Res::new(1.0);
  let (base, ice, spark) = (
    "https://cdn.7tv.app/emote/a/1x.webp",
    "https://cdn.7tv.app/emote/b/1x.webp",
    "https://cdn.7tv.app/emote/c/1x.webp",
  );
  let e = |url: &str, zero_width| Emote { url: url.into(), w: 28, h: 28, zero_width, season: None, cw: 0 };
  res.emotes.set(
    None,
    Provider::SevenTv,
    [("Kappa".into(), e(base, false)), ("frozen0".into(), e(ice, true)), ("spark".into(), e(spark, true))].into(),
  );
  let mut v = ChatView::new(10, "c".into());
  v.resize(400);
  let mut m = Fake::new(1).message(1);
  m.kind = Kind::Chat;
  m.emotes = Box::new([]);
  m.body = "hi Kappa frozen0 spark yo".into();
  v.push(m);
  let area = Rect::new(0, 0, 400, 200);
  let hit = (0..400)
    .step_by(2)
    .find_map(|x| (150..200).find_map(|y| v.emote_at(area, x, y, &mut res)))
    .expect("the stack under the pointer");
  assert_eq!((&*hit.name, &*hit.url), ("Kappa", base));
  let over: Vec<(&str, &str)> = hit.over.iter().map(|l| (&*l.name, &*l.url)).collect();
  assert_eq!(over, [("frozen0", ice), ("spark", spark)]);
  // a blocked overlay is not drawn, so it is not listed
  res.blocked.block("frozen0", ice, Scope::Channel);
  v.relayout();
  let hit = (0..400).step_by(2).find_map(|x| (150..200).find_map(|y| v.emote_at(area, x, y, &mut res))).unwrap();
  assert_eq!(hit.over.len(), 1);
}

#[test]
fn a_stream_line_s_name_answers_the_pointer_and_a_notice_does_not() {
  let mut res = Res::new(1.0);
  let area = Rect::new(0, 0, 700, 40);
  let hits = |m: Message, res: &mut Res| {
    let mut v = ChatView::new(10, "c".into());
    v.zebra = false;
    v.resize(700);
    v.push(m);
    let mut c = Canvas::new(700, 40);
    v.draw(&mut c, res, area, area);
    (0..700).step_by(2).filter_map(|x| (0..40).find_map(|y| v.who_at(area, x, y, res))).collect::<Vec<_>>()
  };
  let mut ev = Message::system(0, Platform::Twitch, "");
  ev.kind = Kind::Event;
  ev.login = "x_q".into();
  ev.nick = "x_q".into();
  ev.x = Some(Box::new(crate::model::message::Extra {
    tail: vec![crate::model::message::Seg { text: " switched — fo_one".into(), ink: theme::cyan(), bold: false }]
      .into(),
    ..Default::default()
  }));
  let got = hits(ev, &mut res);
  assert!(!got.is_empty(), "the streamer's name is hoverable");
  assert!(got.iter().all(|h| h.mention.is_none()), "names in its words are not people");
  assert!(hits(Message::system(0, Platform::Twitch, "x_q was timed out"), &mut res).is_empty());
}

#[test]
fn names_in_words_wear_their_color_and_answer_the_pointer() {
  let mut res = Res::new(1.0);
  let mut alice = said("alice", "x");
  alice.color = theme::green();
  res.chatters.heard(&alice);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(700);
  let mut m = said("bob", "hi alice, welcome @carol you what https://alice.example/x");
  m.color = theme::magenta();
  v.push(m);
  let area = Rect::new(0, 0, 700, 200);
  let mut c = Canvas::new(700, 200);
  v.draw(&mut c, &mut res, area, area);
  let who = |v: &mut ChatView, res: &mut Res| {
    let mut seen: Vec<(Option<Box<str>>, u32)> = Vec::new();
    for x in (0..700).step_by(2) {
      if let Some(h) = (150..200).find_map(|y| v.who_at(area, x, y, res)) {
        let k = h.mention.map(|n| (Some(n.login), n.color)).unwrap_or((None, theme::magenta()));
        if !seen.contains(&k) {
          seen.push(k);
        }
      }
    }
    seen
  };
  // the sender, a spoken name (bare, with its comma left out), an unknown @name (white until looked up);
  // plain words, the everyday "you"/"what" and the link's words are none of them
  let got = who(&mut v, &mut res);
  assert_eq!(
    got,
    vec![(None, theme::magenta()), (Some("alice".into()), theme::green()), (Some("carol".into()), theme::fg())]
  );
  assert!(c.inked(theme::green()) > 20, "alice is drawn green");
  assert_eq!(res.chatters.take_wanted(), vec![(Platform::Twitch, "carol".into())]);
  // the answer arrives: carol's lines are laid out again in her color
  res.chatters.learned(Platform::Twitch, "carol", theme::cyan(), None);
  v.touch_person(Platform::Twitch, "carol");
  v.draw(&mut c, &mut res, area, area);
  assert!(who(&mut v, &mut res).contains(&(Some("carol".into()), theme::cyan())));
  assert!(c.inked(theme::cyan()) > 20);
  // a deleted line stays dim: no colors, nothing to hover
  v.clear_msg("");
  let mut gone = said("bob", "hi alice");
  gone.id = "g".into();
  gone.flags |= flag::CLEARED;
  let mut w = ChatView::new(10, "c".into());
  w.resize(700);
  w.push(gone);
  assert!(
    (0..700).step_by(2).all(|x| (150..200).all(|y| w.who_at(area, x, y, &mut res).is_none_or(|h| h.mention.is_none())))
  );
}

#[test]
fn a_reply_shows_its_parents_words_on_one_line() {
  let mut res = Res::new(1.0);
  let mut m = said("bob", "lol");
  m.reply_to = Some("wo_one".into());
  m.reply_text = Some("short one".into());
  let text = |l: &Laid| l.layout.lines().map(|ln| ln.text_range()).collect::<Vec<_>>();
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!(text(&l).len(), 2);
  // long words (and a newline from a tag) are cut with …, never a third line
  m.reply_text = Some(format!("{}\nline two", "words ".repeat(60)).into());
  for w in [140, 400, 900] {
    let l = layout_row(&mut res, "c", &m, 0, w, NO_OPTS);
    assert_eq!(text(&l).len(), 2, "at {w}px");
  }
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert!(l.layout.lines().next().is_some_and(|ln| ln.text_range().len() > 20), "the line is filled, not emptied");
}

// the reply line names who a line answers, so the `@name ` twitch typed at the front of the words is not drawn twice
#[test]
fn a_reply_does_not_draw_its_leading_mention_twice() {
  let mut res = Res::new(1.0);
  let drawn = |res: &mut Res, parent: Option<&str>, body: &str| {
    let mut m = said("ennortix", body);
    m.reply_to = parent.map(Into::into);
    m.reply_text = parent.map(|_| "the deck".into());
    let l = layout_row(res, "c", &m, 0, 900, NO_OPTS);
    let words = l.text.get(l.hdr.end..).unwrap_or("").trim_start_matches('\n').to_owned();
    (l.hdr.clone(), words)
  };
  let (hdr, words) = drawn(&mut res, Some("deadlockb"), "@deadlockb compare it with other ai decks");
  assert_eq!(words, "ennortix: compare it with other ai decks");
  assert!(!hdr.is_empty(), "the reply line is still drawn");
  // case and display name against login: the same person
  assert_eq!(drawn(&mut res, Some("DeadlockB"), "@deadlockb hi").1, "ennortix: hi");
  assert_eq!(drawn(&mut res, Some("deadlockb"), "@DEADLOCKB hi").1, "ennortix: hi");
  // other names stay, in the front or after it
  assert_eq!(drawn(&mut res, Some("deadlockb"), "@carol hi").1, "ennortix: @carol hi");
  assert_eq!(drawn(&mut res, Some("deadlockb"), "@deadlockb ask @carol").1, "ennortix: ask @carol");
  assert_eq!(drawn(&mut res, Some("deadlockb"), "hi @deadlockb").1, "ennortix: hi @deadlockb");
  assert_eq!(drawn(&mut res, Some("deadlockb"), "@deadlockbx hi").1, "ennortix: @deadlockbx hi");
  // nothing left to say: the line is not emptied
  assert_eq!(drawn(&mut res, Some("deadlockb"), "@deadlockb").1, "ennortix: @deadlockb");
  // no reply line, no strip
  assert_eq!(drawn(&mut res, None, "@deadlockb hi").1, "ennortix: @deadlockb hi");
}

// the words after the cut keep their body offsets: links, placed emotes, search and copy still read the whole body
#[test]
fn a_cut_mention_leaves_links_emotes_and_the_body_whole() {
  let mut res = Res::new(1.0);
  let mut m = said("ennortix", "@deadlockb see https://example.com/x Kappa");
  m.reply_to = Some("deadlockb".into());
  m.emotes = Box::new([(37..42, "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0".into())]);
  let l = layout_row(&mut res, "c", &m, 0, 900, NO_OPTS);
  assert_eq!(l.links.len(), 1);
  let (run, k) = l.link_runs[0].clone();
  assert_eq!((&l.text[run], &*l.links[k].url), ("https://example.com/x", "https://example.com/x"));
  assert_eq!(l.boxes.len(), 1);
  assert_eq!(l.boxes[0].word, (37, 42));
  assert_eq!(&*m.body, "@deadlockb see https://example.com/x Kappa", "the line itself is untouched");
  // copying the whole line gives the whole body
  assert!(super::select::line_words(&m, &l, 0..l.text.len()).contains("@deadlockb see"));
}

// the red for-you row writes its words white, but a name in them keeps its color on a black plate (as the sender's
// name does, and as the terminal draws it): white on the dim red read as no name at all
#[test]
fn a_name_in_a_for_you_row_keeps_its_color_on_a_black_plate() {
  let mut res = Res::new(1.0);
  let mut alice = said("alice", "x");
  alice.color = theme::green();
  res.chatters.heard(&alice);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(700);
  let mut m = said("bob", "hello alice");
  m.flags |= flag::ALERT;
  v.push(m);
  let area = Rect::new(0, 0, 700, 200);
  let mut c = Canvas::new(700, 200);
  v.draw(&mut c, &mut res, area, area);
  let hits: Vec<(i32, i32, super::Mentioned)> = (0..700)
    .flat_map(|x| (150..200).map(move |y| (x, y)))
    .filter_map(|(x, y)| v.who_at(area, x, y, &mut res).and_then(|h| h.mention).map(|n| (x, y, n)))
    .collect();
  assert!(hits.iter().any(|h| &*h.2.login == "alice" && h.2.color == theme::green()), "alice keeps her color");
  assert!(c.inked(theme::green()) > 20, "and is drawn in it");
  // the pad left of her name is black, the row around it is the red fill
  let (x, y) = hits.iter().filter(|h| &*h.2.login == "alice").map(|h| (h.0, h.1)).min().unwrap();
  assert_eq!(c.px[(y * 700 + x - 2) as usize], theme::bg(), "on a black plate");
  assert_eq!(c.px[(y * 700 + 650) as usize], theme::mention_bg(), "the row stays red around it");
}

#[test]
fn a_reply_headers_name_is_a_mention() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(700);
  let mut m = said("bob", "lol");
  m.reply_to = Some("NL_Demo1".into());
  v.push(m);
  let area = Rect::new(0, 0, 700, 200);
  let mut c = Canvas::new(700, 200);
  v.draw(&mut c, &mut res, area, area);
  let ids = |v: &mut ChatView, res: &mut Res| {
    let mut seen: Vec<(Box<str>, u32)> = Vec::new();
    for x in (0..700).step_by(2) {
      for y in 0..200 {
        if let Some(n) = v.who_at(area, x, y, res).and_then(|h| h.mention) {
          let k = (n.login, n.color);
          if !seen.contains(&k) {
            seen.push(k);
          }
        }
      }
    }
    seen
  };
  // unknown: white, and a lookup is asked for
  assert_eq!(ids(&mut v, &mut res), vec![("nl_demo1".into(), theme::fg())]);
  assert_eq!(res.chatters.take_wanted(), vec![(Platform::Twitch, "nl_demo1".into())]);
  res.chatters.learned(Platform::Twitch, "nl_demo1", theme::cyan(), None);
  v.touch_person(Platform::Twitch, "nl_demo1");
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(ids(&mut v, &mut res), vec![("nl_demo1".into(), theme::cyan())]);
}

#[test]
fn a_reply_headers_line_answers_a_click_with_the_replys_id_and_the_words_below_it_do_not() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(700);
  let mut m = said("bob", "lol");
  m.id = "r1".into();
  m.reply_to = Some("wo_one".into());
  m.reply_text = Some("short one".into());
  v.push(m);
  v.push(said("amy", "plain"));
  let area = Rect::new(0, 0, 700, 200);
  let mut c = Canvas::new(700, 200);
  v.draw(&mut c, &mut res, area, area);
  let hits: Vec<(i32, i32)> = (0..200)
    .step_by(2)
    .flat_map(|y| (0..700).step_by(4).map(move |x| (x, y)))
    .filter(|&(x, y)| v.reply_at(area, x, y, &mut res).is_some())
    .collect();
  assert!(!hits.is_empty(), "the header line is a target");
  assert!(v.reply_at(area, hits[0].0, hits[0].1, &mut res).as_deref() == Some("r1"));
  let (top, bottom) = (hits.iter().map(|h| h.1).min().unwrap(), hits.iter().map(|h| h.1).max().unwrap());
  assert!(bottom - top < 40, "one line tall, not the whole row: {top}..{bottom}");
}

#[test]
fn a_channel_owner_answers_the_pointer_by_bare_name_without_speaking() {
  let mut res = Res::new(1.0);
  res.chatters.host(Platform::Twitch, "nl_demo1");
  assert_eq!(res.chatters.take_wanted(), vec![(Platform::Twitch, "nl_demo1".into())]);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(700);
  v.push(said("bob", "gg nl_demo1"));
  let area = Rect::new(0, 0, 700, 200);
  let mut c = Canvas::new(700, 200);
  v.draw(&mut c, &mut res, area, area);
  let hit = |v: &mut ChatView, res: &mut Res| {
    (0..700)
      .step_by(2)
      .find_map(|x| (0..200).find_map(|y| v.who_at(area, x, y, res)?.mention))
      .map(|n| (n.login, n.color))
  };
  assert_eq!(hit(&mut v, &mut res), Some(("nl_demo1".into(), theme::fg())));
  // their color lands from the lookup
  res.chatters.learned(Platform::Twitch, "nl_demo1", theme::cyan(), None);
  v.touch_person(Platform::Twitch, "nl_demo1");
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(hit(&mut v, &mut res), Some(("nl_demo1".into(), theme::cyan())));
}

#[test]
fn a_painted_mention_is_drawn_from_its_bitmap() {
  use crate::cosmetics::{Cosmetic, paint::Paint as P};
  let mut res = Res::new(1.0);
  let paint = P::parse(&serde_json::json!({"id": "G", "function": "linear-gradient", "angle": 90,
    "stops": [{"at": 0, "color": 0xff0000ffu32 as i32}, {"at": 1, "color": 0x0000ffffu32 as i32}]}))
  .unwrap();
  let mut alice = said("alice", "x");
  alice.user_id = "42".into();
  alice.color = theme::green();
  res.chatters.heard(&alice);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  v.push(said("bob", "wwwwwwwwwwww alice"));
  let area = Rect::new(0, 0, 400, 40);
  let mut c = Canvas::new(400, 40);
  v.draw(&mut c, &mut res, area, area);
  // their cosmetics are asked for, and alice is plain green meanwhile
  assert_eq!(res.cosmetics.take_wanted(), vec![PaintId::Twitch(42)]);
  let green = |c: &Canvas| c.inked(theme::green());
  assert!(green(&c) > 20);
  res
    .cosmetics
    .put(&PaintId::Twitch(42), Some(Cosmetic { paint: Some(Arc::new(paint)), badge: None, ..Default::default() }));
  v.touch_paint(&PaintId::Twitch(42));
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(green(&c), 0, "the name now runs red to blue");
  let (red, blue) = c.px.iter().fold((0, 0), |(r, b), p| {
    let (pr, pg, pb) = (p >> 16 & 255, p >> 8 & 255, p & 255);
    (r + (pr > 200 && pg < 60 && pb < 100) as u32, b + (pb > 200 && pr < 100 && pg < 60) as u32)
  });
  assert!(red > 5 && blue > 5, "{red} {blue}");
}

#[test]
fn links_hit_test_to_their_canonical_target() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.resize(600);
  let mut m = Fake::new(1).message(1);
  m.kind = Kind::Chat;
  m.emotes = Box::new([]);
  m.body = "aaaa watch?v=Gz0fAz9n_Os bbbb".into();
  v.push(m);
  let area = Rect::new(0, 0, 600, 200);
  let scan = |v: &mut ChatView, res: &mut Res| {
    (0..600).step_by(2).filter_map(|x| (150..200).find_map(|y| v.link_at(area, x, y, res))).collect::<Vec<_>>()
  };
  let urls = scan(&mut v, &mut res);
  assert!(!urls.is_empty() && urls.iter().all(|u| u == "https://www.youtube.com/watch?v=Gz0fAz9n_Os"), "{urls:?}");
  // plain words are not links
  assert!(v.link_at(area, 2, 199, &mut res).is_none());
}

// a channel page is youtube content: a line with no video of its own draws the icon and links the tab's live video,
// else the channel (its UC id or handle); only a line with no video and no channel keeps the letter [Y]. a twitch
// line of a send that also reached youtube takes the tab's the same way
#[test]
fn youtubes_logo_falls_back_to_the_tabs_video_then_the_channel() {
  const UC: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";
  let mut res = Res::new(1.0);
  let tags = |yt| Opts { ts: false, tags: true, find: None, yt };
  let href = |res: &mut Res, m: &Message, yt| {
    let l = layout_row(res, "c", m, 0, 600, tags(yt));
    (l.boxes.len(), l.mark_links.first().map(|l| l.1.to_string()))
  };
  let yt_line = |chan: &str| {
    let mut m = said("amy", "hi");
    m.platform = Platform::Youtube;
    m.stamp_feed(chan);
    m
  };
  // a youtube line with no video: the channel it came from
  assert_eq!(
    href(&mut res, &yt_line(UC), ("", "")).1.as_deref(),
    Some("https://www.youtube.com/channel/UCaaaaaaaaaaaaaaaaaaaaaa")
  );
  assert_eq!(
    href(&mut res, &yt_line("@theburntpeanut"), ("", "")).1.as_deref(),
    Some("https://www.youtube.com/@theburntpeanut")
  );
  // the tab's live video comes before the channel, for a line of the tab's own channel
  assert_eq!(
    href(&mut res, &yt_line(UC), (UC, "dQw4w9WgXcQ")).1.as_deref(),
    Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
  );
  // another youtube channel's line never takes this tab's video
  assert_eq!(
    href(&mut res, &yt_line("@other.one"), (UC, "dQw4w9WgXcQ")).1.as_deref(),
    Some("https://www.youtube.com/@other.one")
  );
  // a line that names no feed takes the tab's
  let mut bare = said("amy", "hi");
  bare.platform = Platform::Youtube;
  assert_eq!(
    href(&mut res, &bare, (UC, "")).1.as_deref(),
    Some("https://www.youtube.com/channel/UCaaaaaaaaaaaaaaaaaaaaaa")
  );
  // a twitch line of a send that also reached youtube: its youtube mark links the tab's video, else channel
  let mut multi = said("amy", "hi");
  multi.extra().multi = true;
  multi.extra().legs = [Platform::Twitch, Platform::Youtube].into();
  assert_eq!(
    href(&mut res, &multi, (UC, "dQw4w9WgXcQ")),
    (2, Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ".into()))
  );
  assert_eq!(
    href(&mut res, &multi, (UC, "")).1.as_deref(),
    Some("https://www.youtube.com/channel/UCaaaaaaaaaaaaaaaaaaaaaa")
  );
  // no video and no channel anywhere (or ids of no shape): the letter
  for bad in [("", ""), ("not a channel!", "short")] {
    let off = layout_row(&mut res, "c", &bare, 0, 600, tags(bad));
    assert_eq!((off.boxes.len(), off.mark_links.len()), (0, 0), "{bad:?}: the letter [Y]");
  }
}

// a view learns its live video from its channel's lines, and the rows that were drawn as the letter gain the link
#[test]
fn a_tab_learns_its_live_video_and_relinks_the_rows_that_had_none() {
  const UC: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.resize(600);
  v.tags = true;
  v.set_youtube(UC);
  let mut multi = said("amy", "hi");
  multi.extra().multi = true;
  multi.extra().legs = [Platform::Twitch, Platform::Youtube].into();
  v.push(multi);
  let mut live = said("bo", "yo");
  live.platform = Platform::Youtube;
  live.stamp_feed(UC);
  live.extra().video = "dQw4w9WgXcQ".into();
  v.push(live);
  let area = Rect::new(0, 0, 600, 80);
  let mut c = Canvas::new(600, 80);
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(&*v.yt_video, "dQw4w9WgXcQ");
  let l = layout_row(&mut res, "c", &v.rows[0].msg, 0, 600, opts!(v));
  assert_eq!(l.mark_links[0].1.as_ref(), "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "the earlier row links it too");
}

// youtube's icon must link to youtube content: it is drawn only on a line that knows its video (a valid id), and a
// click on the picture opens that video. a line with none, or an id of the wrong shape, keeps the letter [Y]
#[test]
fn youtubes_logo_is_a_link_to_its_video_or_the_letter() {
  let mut res = Res::new(1.0);
  let row = |video: &str| {
    let mut m = said("amy", "hi");
    m.platform = Platform::Youtube;
    m.extra().video = video.into();
    m
  };
  let tags = Opts { ts: false, tags: true, find: None, yt: ("", "") };
  let lay = |res: &mut Res, m: &Message| layout_row(res, "c", m, 0, 600, tags);
  let on = lay(&mut res, &row("dQw4w9WgXcQ"));
  assert_eq!((on.boxes.len(), on.nick.start), (1, 0), "the icon, no letters");
  assert_eq!(on.mark_links.len(), 1);
  assert_eq!(&*on.mark_links[0].1, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
  for bad in ["", "short", "dQw4w9WgXc?", "dQw4w9WgXcQ&x=1"] {
    let off = lay(&mut res, &row(bad));
    assert_eq!((off.boxes.len(), off.nick.start, off.mark_links.len()), (0, 3, 0), "{bad:?}: the letter [Y]");
  }
  // the click: on the picture, the video; elsewhere on the line, nothing
  let mut v = ChatView::new(10, "c".into());
  v.resize(600);
  v.push(row("dQw4w9WgXcQ"));
  v.tags = true;
  let area = Rect::new(0, 0, 600, 40);
  let mut c = Canvas::new(600, 40);
  v.draw(&mut c, &mut res, area, area);
  let hits: Vec<String> = (0..600).filter_map(|x| (0..40).find_map(|y| v.link_at(area, x, y, &mut res))).collect();
  assert!(!hits.is_empty() && hits.iter().all(|u| u == "https://www.youtube.com/watch?v=dQw4w9WgXcQ"), "{hits:?}");
  assert!(hits.len() < 40, "only the picture is the link, not the line: {}", hits.len());
}

// resting the pointer on a platform logo names the platform (twitch, kick, youtube): the hover title; the words and
// the empty space of the line say nothing
#[test]
fn a_hover_on_a_logo_names_its_platform() {
  let mut res = Res::new(1.0);
  let mut m = said("amy", "hi");
  m.extra().multi = true;
  m.extra().legs = [Platform::Twitch, Platform::Kick].into();
  let mut v = ChatView::new(10, "c".into());
  v.resize(600);
  v.tags = true;
  v.push(m);
  let area = Rect::new(0, 0, 600, 40);
  let mut c = Canvas::new(600, 40);
  v.draw(&mut c, &mut res, area, area);
  let names: Vec<&str> = {
    let mut out = Vec::new();
    for x in 0..120 {
      if let Some(n) = (0..40).find_map(|y| v.mark_at(area, x, y, &mut res))
        && out.last() != Some(&n)
      {
        out.push(n);
      }
    }
    out
  };
  assert_eq!(names, ["twitch", "kick"], "each logo says its own platform, left to right");
  assert!((300..600).all(|x| (0..40).all(|y| v.mark_at(area, x, y, &mut res).is_none())), "the words say nothing");
}

fn plain(id: &str, body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.id = id.into();
  m.nick = "bob".into();
  m.body = body.into();
  m
}

// renderInventoryEmotes: the sender's own emote and a server-resolved ref both draw, or neither does
#[test]
fn inventory_emotes_draw_only_while_their_switch_is_on() {
  let mut res = Res::new(1.0);
  let ts = 1_793_399_211_099;
  let mut m = plain("a", "kek hi");
  m.user_id = "42".into();
  m.ts = ts;
  let n = |res: &mut Res, m: &Message| layout_row(res, "c", m, 0, 400, NO_OPTS).boxes.len();
  // the sender's own set, the privacy-safe source
  res.senders.lookup(42, "kek", ts);
  let row = serde_json::json!({"custom_name": "kek", "url": "https://cdn.7tv.app/emote/x/1x.webp", "width": 32,
    "height": 32, "added_at": "2026-10-30T22:26:51.099Z"});
  res.senders.put(42, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
  assert_eq!(n(&mut res, &m), 1);
  res.look.inventory_emotes = false;
  assert_eq!(n(&mut res, &m), 0, "off: their own emote is the plain word");
  // a ref the server resolved for the line is an inventory emote too
  let mut r = plain("b", "pog hi");
  r.hs = Box::new([("pog".into(), "https://cdn.7tv.app/emote/y/1x.webp".into(), false)]);
  assert_eq!(n(&mut res, &r), 0);
  res.look.inventory_emotes = true;
  assert_eq!(n(&mut res, &r), 1);
}

// privacy invariant, archived lines: the archive's own render may name a heatsync emote, but it draws
// only while the SENDER's set has it (in its window, with the switch on) — the one gate. a provider
// emote in the same render draws as before
#[test]
fn archived_heatsync_emotes_draw_only_from_the_senders_own_set() {
  use crate::model::logs::{Who, parse_row};
  let mut res = Res::new(1.0);
  let who = Who { platform: Platform::Twitch, login: "bob".into(), nick: "bob".into(), user_id: "42".into() };
  let row = serde_json::json!({"message": "kek LUL", "timestamp": "2026-10-30T22:30:00.000Z",
    "message_html": "<img src=\"/e/hs/abc\" alt=\"kek\"> <img src=\"/e/7tv/9\" alt=\"LUL\">"});
  let m = parse_row(&row, &who).unwrap().msg;
  let n = |res: &mut Res, m: &Message| layout_row(res, "c", m, 0, 400, NO_OPTS).boxes.len();
  assert_eq!(n(&mut res, &m), 1, "the render's word is not enough: kek stays text, LUL is the channel's");
  res.senders.lookup(42, "kek", m.ts);
  let owns = |from: &str| {
    let row = serde_json::json!({"custom_name": "kek", "url": "https://cdn.7tv.app/emote/x/1x.webp", "width": 32,
      "height": 32, "added_at": from});
    crate::heatsync::senders::parse_set(&serde_json::json!([row]))
  };
  // they added it after this line: not theirs yet
  res.senders.put(42, owns("2026-11-01T00:00:00.000Z"));
  assert_eq!(n(&mut res, &m), 1);
  res.senders.put(42, owns("2026-10-30T22:26:51.099Z"));
  assert_eq!(n(&mut res, &m), 2, "theirs when they said it");
  res.look.inventory_emotes = false;
  assert_eq!(n(&mut res, &m), 1, "the switch off: only the channel's");
  res.look.inventory_emotes = true;
  // someone else's set never reaches this sender's line
  let mut other = m.clone();
  other.user_id = "43".into();
  assert_eq!(n(&mut res, &other), 1);
  // and a heatsync image placed on a line by position (any producer) goes the same road
  let mut placed = plain("p", "kek hi");
  placed.user_id = "44".into();
  placed.ts = m.ts;
  placed.emotes = Box::new([(0..3, "https://heatsync.org/e/hs/abc".into())]);
  assert_eq!(n(&mut res, &placed), 0, "not 44's");
  placed.emotes = Box::new([(0..3, "https://heatsync.org/e/7tv/abc".into())]);
  assert_eq!(n(&mut res, &placed), 1, "a provider mirror placed by position is native");
}

// an overlay emote right after a lone emoji stacks on it (ext): the emoji becomes the slot's base,
// drawn as itself; anything between them, or no overlay, leaves the emoji as text
#[test]
fn an_overlay_after_an_emoji_stacks_on_it() {
  use crate::emotes::{Emote, Provider};
  let mut res = Res::new(1.0);
  let fog =
    Emote { url: "https://cdn.7tv.app/emote/fog/1x.webp".into(), w: 28, h: 28, zero_width: true, season: None, cw: 0 };
  let base =
    Emote { url: "https://cdn.7tv.app/emote/b/1x.webp".into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  res.emotes.set(Some("c"), Provider::SevenTv, [("fog0".into(), fog), ("Base".into(), base)].into());
  let laid = |res: &mut Res, body: &str| {
    let l = layout_row(res, "c", &plain("a", body), 0, 400, NO_OPTS);
    l.boxes.iter().map(|b| (b.glyph.as_deref().map(str::to_owned), b.zw.len())).collect::<Vec<_>>()
  };
  let on = |g: &str| vec![(Some(g.to_owned()), 0)];
  assert_eq!(laid(&mut res, "🏙  fog0"), on("🏙"), "two spaces between, like the report");
  assert_eq!(laid(&mut res, "hi 🏙\u{fe0f} fog0 there"), on("🏙\u{fe0f}"));
  assert_eq!(laid(&mut res, "👍🏽 fog0"), on("👍🏽"));
  assert_eq!(laid(&mut res, "🏙 fog0 fog0"), vec![(Some("🏙".to_owned()), 1)], "a second overlay stacks too");
  assert!(laid(&mut res, "🏙 hi fog0").iter().all(|b| b.0.is_none()), "a word between: not stacked");
  assert!(laid(&mut res, "hi🏙 fog0").iter().all(|b| b.0.is_none()), "not a lone emoji");
  assert!(laid(&mut res, "🏙 hi").is_empty(), "no overlay: the emoji stays text");
  assert_eq!(laid(&mut res, "Base fog0"), vec![(None, 1)], "an emote base as before");
}

// linksEnabled: off, a url is plain text, not a link and not a partial one either
#[test]
fn links_off_leaves_urls_plain() {
  let mut res = Res::new(1.0);
  let m = plain("a", "see https://example.com/x and watch?v=Gz0fAz9n_Os");
  assert_eq!(layout_row(&mut res, "c", &m, 0, 600, NO_OPTS).links.len(), 2);
  res.links = false;
  assert!(layout_row(&mut res, "c", &m, 0, 600, NO_OPTS).links.is_empty());
}

// a tab that reads several channels of a platform numbers that platform's mark, tags switch on or off: it is which
// channel, not decoration. [H] and an un-numbered row keep their plain mark
#[test]
fn a_row_of_a_tab_with_several_channels_wears_a_numbered_mark() {
  let mut res = Res::new(1.0);
  let row = |p: Platform, tile: u8| {
    let mut m = Message::system(1, p, "");
    m.kind = Kind::Chat;
    m.login = "amy".into();
    m.nick = "amy".into();
    m.body = "hi".into();
    m.extra().tile = tile;
    m
  };
  let start = |res: &mut Res, m: &Message| layout_row(res, "c", m, 0, 600, NO_OPTS).nick.start;
  // the logo is a picture, no letters: the number is the only text before the name
  assert_eq!(start(&mut res, &row(Platform::Twitch, 1)), "1".len(), "the tile's number follows the logo");
  assert_eq!(start(&mut res, &row(Platform::Twitch, 2)), "2".len());
  assert_eq!(start(&mut res, &row(Platform::Kick, 2)), "2".len());
  res.look.tags = false;
  assert_eq!(start(&mut res, &row(Platform::Twitch, 2)), "2".len(), "numbered even with platform tags off");
  assert_eq!(start(&mut res, &row(Platform::Twitch, 0)), 0, "no number, tags off: no mark");
  let mut sent = row(Platform::Twitch, 2);
  sent.extra().multi = true;
  assert_eq!(
    start(&mut res, &sent),
    0,
    "a send the server only counts: the one logo of the chat it was seen in, no letters"
  );
  let drawn = layout_row(&mut res, "c", &sent, 0, 600, NO_OPTS).boxes.len();
  assert_eq!(drawn, 1, "a bare count draws the one platform the row can see");
}

// the ext tags every stream line with its platform unless that is the host's (`platformBadgesEnabled ||
// platform !== hostPlatform`). twitch is the host here, so a kick or youtube went-live wears [K] / [Y] even in a
// tab that shows no tags and with the platform-tags switch off; a twitch one and a chat line stay as they were
#[test]
fn a_stream_line_of_another_platform_wears_its_tag_off_a_merged_tab() {
  let mut res = Res::new(1.0);
  let live = |p: Platform| {
    let mut m = Message::system(1, p, "");
    m.kind = Kind::Event;
    m.login = "x_q".into();
    m.nick = "x_q".into();
    m
  };
  let start = |res: &mut Res, m: &Message| layout_row(res, "c", m, 0, 600, NO_OPTS).nick.start;
  assert_eq!(start(&mut res, &live(Platform::Twitch)), 0, "the host's own platform is the unmarked one");
  assert_eq!(start(&mut res, &live(Platform::Kick)), 0, "kick's logo: a picture, no letters");
  assert_eq!(start(&mut res, &live(Platform::Youtube)), 3, "[Y]: no video to link, so no icon");
  res.look.tags = false;
  assert_eq!(start(&mut res, &live(Platform::Kick)), 0, "the switch governs the tab's tags, not this one");
  let mut chat = live(Platform::Kick);
  chat.kind = Kind::Chat;
  assert_eq!(start(&mut res, &chat), 0, "a chat line still follows its tab and the switch");
}

// the chat look: the clock before a line, its format, platform tags, emote size
#[test]
fn the_look_changes_what_a_row_is_made_of() {
  let mut res = Res::new(1.0);
  let mut m = plain("a", "hi");
  m.ts = 1_700_000_000_000;
  let at = |res: &mut Res, o: Opts| layout_row(res, "c", &m, 0, 600, o).nick.start;
  let on = Opts { ts: true, tags: true, find: None, yt: ("", "") };
  // off (the ext's default): no time column at all
  assert_eq!(at(&mut res, on), 0, "just twitch's logo, no letters: the clock is off");
  res.look.tags = false;
  assert_eq!(at(&mut res, on), 0, "no tags, no clock: the name leads");
  res.look.timestamps = true;
  assert_eq!(at(&mut res, on), "00:00 ".len(), "24h");
  assert_eq!(at(&mut res, Opts { ts: false, ..on }), 0, "a view that never shows time still doesn't");
  res.look.twelve = true;
  let n = at(&mut res, on);
  assert!(n == "4:05pm ".len() || n == "12:05pm ".len(), "12h with am/pm, no leading zero: {n}");
  // seconds widen the clock by ":ss" in both forms, and only while they are on
  res.look.seconds = true;
  assert_eq!(at(&mut res, on), n + ":09".len(), "12h with seconds");
  res.look.twelve = false;
  assert_eq!(at(&mut res, on), "00:00:00 ".len(), "24h with seconds");
  res.look.seconds = false;
  res.look.twelve = true;
  // rows are one height, the 20px line: there is no spacing option
  let h = |res: &mut Res| layout_row(res, "c", &m, 0, 600, NO_OPTS).layout.height().round() as i32;
  assert_eq!(h(&mut res), 20);
}

// readable names off keeps the platform's raw color; dim timeouts off leaves a timed-out line as it was
#[test]
fn the_look_picks_name_colors_and_dimming() {
  let look = Look::default();
  assert_ne!(look.ink(0x0000ff), 0x0000ff, "readable lifts dark blue");
  assert_eq!(Look { readable: false, ..look }.ink(0x0000ff), 0x0000ff, "off: as sent");
  let mut res = Res::new(1.0);
  res.chatters.learned(Platform::Twitch, "carol", theme::cyan(), None);
  let mut m = said("bob", "hi @carol");
  m.flags |= flag::CLEARED;
  let seen = |res: &mut Res| layout_row(res, "c", &m, 0, 600, NO_OPTS).mentions.len();
  assert_eq!(seen(&mut res), 0, "a timed-out line is dim: no colored names");
  res.look.dim_timeouts = false;
  assert_eq!(seen(&mut res), 1, "off: the line reads as normal");
}

// animate emotes never: an animated picture holds its first frame and asks for no ticks
#[test]
fn animate_never_holds_the_first_frame() {
  use crate::images::decode::{Decoded, Frame};
  let mut res = Res::new(1.0);
  let id = res.images.id("https://x/a.gif", 28);
  assert!(res.images.frame(id).is_none());
  let (_, _, want) = res.images.take_wanted().remove(0);
  let frame = |v: u8| Frame { rgba: vec![v; 4].into(), delay_ms: 50 };
  res.images.loaded(id, want, Ok(Decoded { w: 1, h: 1, frames: vec![frame(1), frame(2)] }));
  assert!(res.images.frame_with(id, true).is_some_and(|f| f.3.is_some()), "plays: a flip is due");
  let still = res.images.frame_with(id, false).map(|f| (f.0.rgba[0], f.3));
  assert_eq!(still, Some((1, None)), "never: frame one, no ticks");
}

// a timed-out or deleted line is dimmed, and the dim stays readable on a zebra stripe (the reply line's does)
#[test]
fn a_cleared_line_on_a_stripe_dims_to_the_lifted_grey() {
  let mut res = Res::new(1.0);
  res.look.zebra = true;
  let mut v = ChatView::new(10, "c".into());
  v.zebra = true;
  v.resize(400);
  for id in ["a", "b", "c", "d"] {
    let mut m = plain(id, "this line was cleared");
    m.flags |= flag::CLEARED;
    v.push(m);
  }
  let area = Rect::new(0, 0, 400, 120);
  let mut c = Canvas::new(400, 120);
  v.draw(&mut c, &mut res, area, area);
  // the brightest grey the body paints on the stripe rows: the lifted dim is #bcbcbc, the plain dim #808080
  let mut top = 0;
  for y in 0..120usize {
    if c.px[y * 400 + 390] != theme::zebra() {
      continue;
    }
    for x in 40..380usize {
      let p = c.px[y * 400 + x];
      if p >> 16 == (p >> 8) & 0xff && p >> 16 == p & 0xff && p != theme::zebra() {
        top = top.max(p & 0xff);
      }
    }
  }
  assert!(
    top > 0xa0,
    "the body of a cleared line on a stripe peaks at #{top:02x}{top:02x}{top:02x}, not the lifted grey"
  );
}

// a youtube leg's "not live right now": a system line, so its words wear the dim gray (#808080) and the row no fill
#[test]
fn a_youtube_not_live_row_is_dim_gray_with_no_fill() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  v.push(Message::system(1, Platform::Youtube, "youtube: not live right now (@abc)"));
  let area = Rect::new(0, 0, 400, 60);
  let mut c = Canvas::new(400, 60);
  c.fill(area, theme::bg());
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(theme::dim(), 0x808080, "the dim ink is #808080");
  // the words are drawn in #808080 over black, so every inked pixel is a blend of the two: never brighter than the
  // gray in any channel, and there are enough of them to be words (`inked` knows only the palette's pure inks, and counts any lit pixel as white)
  let inked: Vec<u32> = c.px.iter().copied().filter(|&p| p != theme::bg()).collect();
  assert!(inked.len() > 20, "the words are drawn");
  assert!(
    inked.iter().all(|&p| [16, 8, 0].iter().all(|&s| (p >> s) & 0xff <= 0x80)),
    "nothing brighter than the dim gray"
  );
  assert_eq!(c.inked(theme::red()) + c.inked(theme::yellow()), 0, "no red or yellow ink");
  // no fill: the row's far edge is the box's own background all the way down
  assert!((0..60usize).all(|y| c.px[y * 400 + 399] == theme::bg()), "no fill behind the row");
}

#[test]
fn alert_lines_get_the_mention_fill_and_copies_keep_their_room() {
  use crate::model::message::{Extra, Seg};
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  let mut m = plain("a", "hello");
  v.push(m.clone());
  m.flags |= flag::ALERT;
  m.id = "b".into();
  v.push(m);
  let area = Rect::new(0, 0, 400, 80);
  let mut c = Canvas::new(400, 80);
  v.draw(&mut c, &mut res, area, area);
  let edge = |y: usize| c.px[y * 400];
  // newest line sits at the bottom, on the dark red fill; the one above it stays black
  assert_eq!(edge(70), theme::mention_bg());
  assert_eq!(edge(50), theme::bg());
  // a filled row skips the zebra: the mention stays the one dark red, the plain row above still stripes
  v.zebra = true;
  res.look.zebra = true;
  v.draw(&mut c, &mut res, area, area);
  let (ping, plain_row) = (c.px[70 * 400 + 200], c.px[50 * 400 + 200]);
  assert_eq!(ping, theme::mention_bg());
  assert!([theme::bg(), theme::zebra()].contains(&plain_row), "{plain_row:06x}");
  // a copied line draws a room tag and head/tail segs around the name
  let mut x = plain("c", "hi");
  x.x = Some(Box::new(Extra {
    chan: "fo_one".into(),
    head: Box::new([Seg { text: ">>1 ".into(), ink: theme::yellow(), bold: true }]),
    tail: Box::new([Seg { text: " 5".into(), ink: theme::fg(), bold: false }]),
    edge: 0,
    paint: None,
    pic: None,
    late: false,
    held: None,
    ..Default::default()
  }));
  let l = layout_row(&mut res, "tab", &x, 0, 400, NO_OPTS);
  let n = l.layout.lines().count();
  assert_eq!(n, 1);
  assert!(l.layout.width() > layout_row(&mut res, "tab", &plain("c", "hi"), 0, 400, NO_OPTS).layout.width());
}

#[test]
fn home_in_a_chat_puts_the_oldest_line_at_the_top_of_the_view_not_above_it() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(200, "fo_one".into());
  v.zebra = false;
  v.resize(400);
  for i in 0..60 {
    v.push(plain(&format!("p{i}"), &format!("post {i}")));
  }
  let area = Rect::new(0, 0, 400, 100);
  let mut c = Canvas::new(400, 100);
  let ink = |c: &Canvas, y0: usize, y1: usize| (y0 * 400..y1 * 400).any(|i| c.px[i] != theme::bg());
  v.take_paint(&mut res, 100);
  v.scroll_to_top(&mut res);
  v.take_paint(&mut res, 100);
  c.px.fill(theme::bg());
  v.draw(&mut c, &mut res, area, area);
  assert!(ink(&c, 0, 20), "the oldest line is the first thing drawn, the view is not blank");
  assert!(ink(&c, 80, 100), "and the view is full below it");
  assert!(v.at_oldest(&mut res, 100), "the top asks for older lines");
  // a short list never leaves the tail
  let mut short = ChatView::new(200, "fo_one".into());
  short.resize(400);
  short.push(plain("a", "one"));
  short.take_paint(&mut res, 100);
  short.scroll_to_top(&mut res);
  assert_eq!(short.scroll_px(), 0);
}

#[test]
fn a_chat_read_at_its_top_never_scrolls_out_above_it_as_the_ring_trims() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(40, "fo_one".into());
  v.zebra = false;
  v.resize(400);
  for i in 0..40 {
    v.push(plain(&format!("p{i}"), &format!("post {i}")));
  }
  let area = Rect::new(0, 0, 400, 100);
  let mut c = Canvas::new(400, 100);
  let ink = |c: &Canvas, y0: usize, y1: usize| (y0 * 400..y1 * 400).any(|i| c.px[i] != theme::bg());
  v.take_paint(&mut res, 100);
  v.scroll_to_top(&mut res);
  v.take_paint(&mut res, 100);
  // a busy room: far more lines arrive than the ring holds, each one the reader's place is kept under
  for i in 40..400 {
    v.push(plain(&format!("p{i}"), &format!("post {i}")));
    v.take_paint(&mut res, 100);
  }
  c.px.fill(theme::bg());
  v.draw(&mut c, &mut res, area, area);
  assert!(ink(&c, 0, 20) && ink(&c, 80, 100), "the view still shows the oldest held lines, not blank space");
  assert!(v.jump().is_some_and(|n| n <= v.len()), "no more unread than lines held: {:?}", v.jump());
}

// end of a list is a place held as "as far as it goes" until the next paint: a wheel turn before that paint must
// stay at the end, not wrap round to the top (it overflowed)
#[test]
fn a_wheel_turn_right_after_the_end_key_stays_at_the_end_of_a_list() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "feed".into());
  v.top = true;
  v.resize(400);
  for i in 0..30 {
    v.push(plain(&format!("p{i}"), &format!("post {i}")));
  }
  v.take_paint(&mut res, 100);
  v.scroll_to_bottom();
  v.scroll_by(-40, &mut res);
  v.scroll_by(40, &mut res);
  assert!(v.scroll_px() > 0, "still down the list, not back at its first row");
}

#[test]
fn a_top_list_reads_from_the_first_row_and_scrolls_down() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "feed".into());
  v.top = true;
  v.zebra = false;
  v.resize(400);
  for i in 0..30 {
    v.push(plain(&format!("p{i}"), &format!("post {i}")));
  }
  let area = Rect::new(0, 0, 400, 100);
  let mut c = Canvas::new(400, 100);
  let ink = |c: &Canvas, y0: usize, y1: usize| (y0 * 400..y1 * 400).any(|i| c.px[i] != theme::bg());
  assert!(matches!(v.take_paint(&mut res, 100), Paint::Full));
  v.draw(&mut c, &mut res, area, area);
  // first post at the very top, and a short list hangs from the top too
  assert!(ink(&c, 0, 20));
  // scrolling "down the list" (wheel down = negative px) moves content up
  v.scroll_by(-40, &mut res);
  assert!(matches!(v.take_paint(&mut res, 100), Paint::Full));
  v.draw(&mut c, &mut res, area, area);
  assert!(ink(&c, 0, 20));
  // end of list clamps
  v.scroll_to_bottom();
  v.draw(&mut c, &mut res, area, area);
  assert!(ink(&c, 80, 100));
  v.scroll_to_top(&mut res);
  // selection starts at the top post and reveals what it moves to
  v.select_start(&mut res, 100);
  assert_eq!(&*v.selected().unwrap().id, "p0");
  v.select_move(25, &mut res, 100);
  assert_eq!(&*v.selected().unwrap().id, "p25");
  v.draw(&mut c, &mut res, area, area);
  assert!(v.select_id("p3", &mut res, 100));
  assert_eq!(&*v.selected().unwrap().id, "p3");
  assert!(!v.select_id("nope", &mut res, 100));
  // a click lands on the row drawn there
  v.scroll_to_top(&mut res);
  v.draw(&mut c, &mut res, area, area);
  assert!(v.select_at(area, 5, &mut res));
  assert_eq!(&*v.selected().unwrap().id, "p0");
}
#[test]
fn a_view_made_after_startup_lays_a_system_line_on_one_row() {
  let mut res = Res::new(1.0);
  let sys = || Message::system(1, Platform::Kick, "not sent: log in to send (ctrl-l)");
  let mut v = ChatView::new(10, "dellor".into());
  v.push(sys());
  v.resize(600);
  let one = v.height_at(0, &mut res);
  let line = layout_row(&mut res, "dellor", &plain("c", "x"), 0, 600, NO_OPTS).layout.height().ceil() as i32;
  assert_eq!(one, line, "one row at a normal width");
  // a transient 0 clamps: a few rows at worst, never a word per line (9 words)
  let mut w = ChatView::new(10, "dellor".into());
  w.push(sys());
  w.resize(0);
  assert!(w.height_at(0, &mut res) <= 4 * line);
  w.resize(600);
  assert_eq!(w.height_at(0, &mut res), one);
}
#[test]
fn replace_and_clear() {
  let mut v = ChatView::new(10, "c".into());
  v.push(plain("a", "one"));
  v.push(plain("b", "two"));
  assert!(v.replace("b", plain("b", "TWO")));
  assert!(!v.replace("zz", plain("zz", "x")));
  v.clear();
  assert_eq!(v.len(), 0);
  v.push(plain("c", "three"));
  assert_eq!(v.len(), 1);
  assert!(v.selected().is_none());
}

#[test]
fn reload_keeps_scroll_and_selection() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "c".into());
  v.top = true;
  v.resize(400);
  for id in ["a", "b", "c"] {
    v.push(plain(id, id));
  }
  assert!(v.select_id("b", &mut res, 200));
  v.reload(vec![plain("z", "new"), plain("a", "a"), plain("b", "b")]);
  assert_eq!(v.len(), 3);
  assert_eq!(&*v.selected().unwrap().id, "b");
  v.reload(vec![plain("q", "only")]);
  assert!(v.selected().is_none());
}

fn at(id: &str, ts: i64) -> Message {
  let mut m = plain(id, id);
  m.ts = ts;
  m
}

fn ids(v: &ChatView) -> Vec<String> {
  v.rows.iter().map(|r| r.msg.id.to_string()).collect()
}

#[test]
fn lclear_stays_cleared_against_history_and_gap_fills() {
  let now = crate::util::time::now_ms();
  let mut v = ChatView::new(50, "c".into());
  v.push(at("a", now - 20_000));
  v.clear_here();
  assert_eq!(v.fill_gap(vec![at("b", now - 10_000), at("c", now - 5_000)]), 0);
  v.prepend(vec![at("d", now - 30_000)]);
  assert!(ids(&v).is_empty(), "nothing older than the clear comes back");
  assert_eq!(v.fill_gap(vec![at("e", now + 10_000)]), 1);
  assert_eq!(ids(&v), ["e"], "a newer line still lands");
}

#[test]
fn a_gap_is_filled_in_time_order_without_doubling_a_line() {
  let mut v = ChatView::new(50, "c".into());
  for (id, ts) in [("a", 10), ("b", 20), ("e", 50), ("f", 60)] {
    v.push(at(id, ts));
  }
  // the socket was down for b..e: c and d were said meanwhile; b and e came through
  let n = v.fill_gap(vec![at("b", 20), at("c", 30), at("d", 40), at("e", 50), at("old", 1), at("", 35)]);
  assert_eq!(n, 2, "only c and d are new: b/e are had, `old` is older than the view, no id can't be placed");
  assert_eq!(ids(&v), ["a", "b", "c", "d", "e", "f"]);
  assert!(v.rows[2].msg.has(flag::HISTORY));
  // asking again changes nothing
  assert_eq!(v.fill_gap(vec![at("c", 30), at("d", 40)]), 0);
  assert_eq!(v.len(), 6);
  // later pushes carry on from the renumbered run
  v.push(at("g", 70));
  assert_eq!(ids(&v).last().map(String::as_str), Some("g"));
  let seqs: Vec<i64> = v.rows.iter().map(|r| r.seq).collect();
  assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
}

// youtube's own backlog meets the archive's lean copy of the same lines: where a line is already up as history
// the richer one takes its place (greyed stays grey), a line not up yet goes in by its time, a line that was said
// live is left as it is, and a second backlog changes nothing more
#[test]
fn a_richer_history_line_takes_the_place_of_its_lean_copy() {
  let hist = |id: &str, ts: i64, body: &str| {
    let mut m = at(id, ts);
    m.body = body.into();
    m.flags |= flag::HISTORY;
    m
  };
  let mut v = ChatView::new(50, "c".into());
  v.prepend(vec![hist("a", 10, "lean a"), hist("b", 20, "lean b"), hist("c", 30, "lean c")]);
  v.push(at("live", 100));
  v.clear_msg("b");
  let rich = vec![hist("b", 20, "rich b"), hist("c", 30, "rich c"), hist("d", 40, "rich d"), hist("live", 100, "late")];
  v.enrich(rich.clone());
  assert_eq!(ids(&v), ["a", "b", "c", "d", "live"]);
  assert_eq!(v.bodies(), ["lean a", "rich b", "rich c", "rich d", "live"]);
  assert!(v.rows[1].msg.has(flag::CLEARED), "a line a mod took back stays grey");
  assert!(v.rows.iter().all(|r| r.laid.is_none()), "the swapped lines are laid out again");
  v.enrich(rich);
  assert_eq!(v.len(), 5, "a second backlog adds nothing");
  let seqs: Vec<i64> = v.rows.iter().map(|r| r.seq).collect();
  assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
}

#[test]
fn a_gap_fill_keeps_the_picked_line_and_the_cap() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(5, "c".into());
  v.resize(400);
  for (id, ts) in [("a", 10), ("d", 40), ("e", 50)] {
    v.push(at(id, ts));
  }
  assert!(v.select_id("e", &mut res, 200));
  v.fill_gap(vec![at("b", 20), at("c", 30), at("x", 45)]);
  assert_eq!(ids(&v), ["b", "c", "d", "x", "e"], "six lines in a view of five: the oldest goes");
  assert_eq!(&*v.selected().unwrap().id, "e", "the pick moves with its line");
}

#[test]
fn a_merged_tabs_history_interleaves_by_time_whatever_order_it_lands_in() {
  let mut v = ChatView::new(50, "c".into());
  v.push(at("live", 100));
  // youtube's history answers first, then twitch's: before, twitch's stacked on top of youtube's
  v.prepend(vec![at("y1", 15), at("y2", 35), at("y3", 55)]);
  v.prepend(vec![at("t1", 10), at("t2", 30), at("t3", 50), at("y2", 35)]);
  assert_eq!(ids(&v), ["t1", "y1", "t2", "y2", "t3", "y3", "live"], "time order, the repeat skipped");
  let seqs: Vec<i64> = v.rows.iter().map(|r| r.seq).collect();
  assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
  v.push(at("next", 101));
  assert_eq!(v.rows.back().unwrap().seq, seqs[6] + 1);
}

#[test]
fn plain_history_keeps_the_numbers_of_the_lines_already_shown() {
  let mut v = ChatView::new(50, "c".into());
  v.push(at("l1", 10));
  let seq = v.rows[0].seq;
  v.prepend(vec![at("h1", 1), at("h2", 2)]);
  assert_eq!(ids(&v), ["h1", "h2", "l1"]);
  assert_eq!(v.rows[2].seq, seq, "a popup holding l1's number still finds it");
}

#[test]
fn history_then_live_lines_can_be_picked() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  v.prepend(vec![at("h1", 1), at("h2", 2)]);
  v.push(at("l1", 10));
  v.push(at("l2", 11));
  assert!(v.select_id("l2", &mut res, 200));
  assert_eq!(&*v.selected().unwrap().id, "l2");
}

// event rows draw in their kind's color with that color down the left; a cheer's amount sits in a twitch
// box. HSC_DUMP=x.ppm writes the frame
#[test]
fn event_rows_wear_their_color() {
  use crate::model::message::Notice;
  let mut res = Res::new(1.0);
  let mut sub = Message::system(1, Platform::Twitch, "bob subscribed at tier 1");
  sub.extra().notice = Notice::Sub;
  let mut resub = said("amy", "hype");
  resub.system = Some("amy subscribed for 5 months".into());
  resub.extra().notice = Notice::Milestone;
  let mut cheer = said("cat", "Cheer100 gg");
  cheer.extra().bits = 100;
  let mut announce = said("eve", "listen up");
  announce.extra().notice = Notice::Announce;
  let mut redeem = said("dan", "play the song");
  redeem.system = Some("◆ channel point redeem".into());
  redeem.extra().notice = Notice::Redeem;
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  for m in [sub, resub, cheer, redeem, announce] {
    v.push(m);
  }
  let area = Rect::new(0, 0, 400, 200);
  let mut c = Canvas::new(400, 200);
  v.draw(&mut c, &mut res, area, area);
  if let Some(path) = std::env::var_os("HSC_DUMP") {
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(path, out);
  }
  let at = |x: i32, y: i32| c.px[(y * c.w + x) as usize];
  let rows: Vec<i32> = v.rows.iter().map(|r| r.height).collect();
  let y0 = area.bottom() - rows.iter().sum::<i32>();
  // support is navy (sub, milestone), the plain cheer stays black, redeem + announce are the broadcaster's teal
  assert_eq!(at(0, y0 + 2), theme::fill_navy());
  assert_eq!(at(0, y0 + rows[0] + 2), theme::fill_navy());
  // (the plain cheer carries no fill)
  assert!(![theme::fill_navy(), theme::fill_teal()].contains(&at(MARK_W + 1, y0 + rows[0] + rows[1] + 2)));
  assert_eq!(at(0, y0 + rows[..3].iter().sum::<i32>() + 2), theme::fill_teal());
  assert_eq!(at(MARK_W + 1, y0 + rows[..4].iter().sum::<i32>() + 2), theme::fill_teal());
  // two filled rows touching are split by a 1px black line; the teal pair here, the navy pair above
  assert_eq!(at(0, y0 + rows[0] - 1), theme::bg());
  assert_eq!(at(0, y0 + rows[..4].iter().sum::<i32>() - 1), theme::bg());
  let count = |ink| c.px.iter().filter(|&&p| p == ink).count();
  assert!(count(theme::TWITCH) > 60, "the bits box and its words");
  // the sub's words keep navy's blue label, not the dim of a plain notice
  // (regular weight antialiases to few pure pixels: any light blue counts)
  let lit = c.px.iter().filter(|&&p| (p & 255) > 0xa0 && (p >> 16 & 255) > 0x30 && (p >> 16 & 255) < 0x90).count();
  assert!(lit > 20, "{lit} light blue px");
  // the redeem's words are teal's cyan label
  assert!(count(theme::cyan()) > 20);
  // the announcement: its chip's box is a cyan line across the chip on a black plate, past the edge
  let y4 = y0 + rows[..4].iter().sum::<i32>();
  let boxed = (y4..y4 + rows[4]).any(|y| (MARK_W + 1..c.w).filter(|&x| at(x, y) == theme::cyan()).count() >= 40);
  assert!(boxed, "the announce chip is boxed");
  // no row of these is magenta any more: fills, not rings
  assert_eq!(count(theme::magenta()), 0);
}

// a row of two or more legs of one send wears the logo of each chat it is in, side by side, even with platform
// tags off; there is no [H] tag any more, and a send the server only counts draws the one chat it was seen in (never a guess)
#[test]
fn a_heatsync_send_wears_a_logo_per_chat() {
  let mut res = Res::new(1.0);
  res.look.tags = false;
  let mut m = said("me_dev", "gg");
  let plain = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!((plain.boxes.len(), plain.nick.start), (0, 0), "no mark");
  m.extra().multi = true;
  let counted = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!(
    (counted.boxes.len(), counted.nick.start),
    (1, 0),
    "counted, chats unknown: the one chat it was seen in, no [H]"
  );
  m.extra().legs = [Platform::Twitch, Platform::Kick].into();
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!((l.boxes.len(), l.nick.start), (2, 0), "a picture for each chat, no letters");
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  v.push(m);
  let area = Rect::new(0, 0, 400, 40);
  let mut c = Canvas::new(400, 40);
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(c.px.iter().filter(|&&p| p == theme::HEATSYNC).count(), 0, "no orange [H]");
}

// the chats the server names on chat:origin are the logos a row wears, in twitch, kick, youtube order, each once;
// a second channel of one platform is still one logo, and the row's own platform always shows
#[test]
fn a_row_wears_the_logo_of_each_chat_the_server_names() {
  let mut res = Res::new(1.0);
  let mut m = said("me_dev", "gg");
  m.extra().multi = true;
  m.extra().legs = union_legs(&[], &[Platform::Youtube, Platform::Kick, Platform::Twitch, Platform::Twitch]);
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  // youtube's icon is drawn only on a line that knows its video, so a named youtube is the letter [Y] here
  assert_eq!((l.boxes.len(), l.nick.start), (2, 3), "twitch and kick once each as logos, youtube as its letter");
  m.extra().legs = union_legs(&[Platform::Kick], &[Platform::Kick]);
  assert_eq!(
    layout_row(&mut res, "c", &m, 0, 400, NO_OPTS).boxes.len(),
    2,
    "own twitch always shows beside the named kick"
  );
}

fn relayed(p: Platform, badges: &[(&str, &str)]) -> Message {
  let mut m = said("bob", "hi");
  m.platform = p;
  m.color = theme::red();
  m.badges = badges.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
  m
}

#[test]
fn kick_lines_wear_sub_art_by_nearest_month_and_words_for_roles() {
  let mut res = Res::new(1.0);
  res.badges.set_kick("c", vec![(1, "https://files.kick.com/a/1".into()), (6, "https://files.kick.com/a/6".into())]);
  res.badges.route_kick([("c", "c")]);
  let m = relayed(Platform::Kick, &[("moderator", "1"), ("subscriber", "7"), ("og", "1"), ("tr_examplestv", "1")]);
  let at = |res: &mut Res, m: &Message, chan: &str| {
    let l = layout_row(res, chan, m, 0, 400, NO_OPTS);
    (l.boxes.len(), l.nick.start)
  };
  // the sub is a picture, the roles words, a channel's own badge name draws nothing
  assert_eq!(at(&mut res, &m, "c"), (1, " mod  og ".len()));
  // the sub art is the 6 month tier (7 months, nearest lower): nothing asked until drawn, so look at the box
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!(l.boxes[0].img, res.images.id("https://files.kick.com/a/6", crate::ui::res::BADGE_PX));
  // another tab has no art: the sub falls back to its word, like the ext
  assert_eq!(at(&mut res, &m, "other"), (0, " mod  sub  og ".len()));
  // a sub below the lowest tier has no art either
  res.badges.set_kick("c", vec![(3, "https://files.kick.com/a/3".into())]);
  assert_eq!(at(&mut res, &relayed(Platform::Kick, &[("subscriber", "1")]), "c"), (0, " sub ".len()));
  // a twitch-id badge set never dresses a kick chatter
  res.badges.set_users(
    crate::badges::Source::Ffz,
    crate::badges::UserBadges {
      list: vec![crate::badges::Badge { url: "https://cdn.frankerfacez.com/x".into(), bg: None }],
      users: [(42, vec![0])].into(),
    },
  );
  let mut k = relayed(Platform::Kick, &[]);
  k.user_id = "42".into();
  assert_eq!(at(&mut res, &k, "c"), (0, 0));
}

#[test]
fn a_youtube_member_wears_the_art_the_server_sent_and_nothing_without_it() {
  let mut res = Res::new(1.0);
  let art = "https://yt3.ggpht.com/abc=s16-c-k";
  let with = relayed(Platform::Youtube, &[("member", art)]);
  let l = layout_row(&mut res, "c", &with, 0, 400, NO_OPTS);
  assert_eq!(l.boxes.len(), 1);
  // asked at twice the drawn size (youtube cuts any `=s`), so it is shrunk and not stretched
  let cut = "https://yt3.ggpht.com/abc=s36-c-k";
  assert_eq!(l.boxes[0].img, res.images.id(cut, crate::ui::res::BADGE_PX));
  // no art (or a version that is not an allowed url): today's look, no picture
  for v in ["1", "https://evil.example/a.png"] {
    let l = layout_row(&mut res, "c", &relayed(Platform::Youtube, &[("member", v)]), 0, 400, NO_OPTS);
    assert_eq!(l.boxes.len(), 0, "{v}");
  }
}

fn drawn(res: &mut Res, m: Message, colors: [u32; 2]) -> (usize, usize) {
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  v.push(m);
  let area = Rect::new(0, 0, 400, 40);
  let mut c = Canvas::new(400, 40);
  v.draw(&mut c, res, area, area);
  (c.inked(colors[0]), c.inked(colors[1]))
}

// pixels of the periwinkle (theme::blue()) ink at any shade: blue well over red, red = green. the
// exact-channel `inked` can't say it (its channels are neither 0 nor 255)
fn periwinkle(m: Message, res: &mut Res) -> usize {
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(400);
  v.push(m);
  let area = Rect::new(0, 0, 400, 40);
  let mut c = Canvas::new(400, 40);
  v.draw(&mut c, res, area, area);
  let near = |p: &u32| {
    let (r, g, b) = (p >> 16 & 255, p >> 8 & 255, p & 255);
    r.abs_diff(g) < 6 && b > r + r / 2 + 24
  };
  c.px.iter().filter(|p| near(p)).count()
}

#[test]
fn kick_role_chips_are_drawn_in_their_colors() {
  let mut res = Res::new(1.0);
  let plain = drawn(&mut res, relayed(Platform::Kick, &[]), [theme::magenta(), theme::green()]);
  let dressed =
    drawn(&mut res, relayed(Platform::Kick, &[("vip", "1"), ("og", "1")]), [theme::magenta(), theme::green()]);
  assert!(dressed.0 > plain.0 + 10, "vip is magenta");
  assert!(dressed.1 > plain.1 + 10, "og is green");
}

#[test]
fn youtube_lines_wear_a_star_and_swords_and_nothing_for_members() {
  let mut res = Res::new(1.0);
  let m = relayed(Platform::Youtube, &[("broadcaster", "1"), ("moderator", "1"), ("member", "1"), ("verified", "1")]);
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!((l.boxes.len(), l.nick.start), (0, "\u{2606}\u{2694}".len()));
  let yellow = |res: &mut Res, m| drawn(res, m, [theme::yellow(), theme::yellow()]).0;
  let plain = relayed(Platform::Youtube, &[]);
  assert!(yellow(&mut res, m.clone()) > yellow(&mut res, plain.clone()), "the owner's star is yellow");
  assert!(periwinkle(m, &mut res) > periwinkle(plain, &mut res), "the moderator's swords are blue");
}

#[test]
fn lines_below_count_while_scrolled_up_and_clear_at_the_bottom() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(200, "c".into());
  v.resize(400);
  for i in 0..40 {
    v.push(plain(&format!("p{i}"), "hello"));
  }
  assert!(matches!(v.take_paint(&mut res, 100), Paint::Full));
  assert_eq!(v.jump(), None, "pinned: no bar");
  v.scroll_by(60, &mut res);
  assert_eq!(v.jump(), Some(0));
  for i in 0..3 {
    v.push(plain(&format!("q{i}"), "more"));
  }
  v.take_paint(&mut res, 100);
  assert_eq!(v.jump(), Some(3));
  v.scroll_to_bottom();
  assert_eq!(v.jump(), None);
  v.take_paint(&mut res, 100);
  v.scroll_by(60, &mut res);
  assert_eq!(v.jump(), Some(0), "back at the bottom forgot the count");
  v.clear();
  assert_eq!(v.jump(), None);
}

#[test]
fn a_list_that_fits_is_not_paused_by_a_wheel_notch() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(200, "c".into());
  v.resize(400);
  for i in 0..3 {
    v.push(plain(&format!("p{i}"), "hello"));
  }
  v.take_paint(&mut res, 600);
  v.scroll_by(120, &mut res);
  assert_eq!(v.jump(), None);
  assert!(v.pinned(), "a list that fits stays on the tail");
}

// the hover hold: rows that arrive while the pointer rests on a thing do not move what is under it, show no
// "new" bar, and the list pins back to its tail when the pointer lets go
#[test]
fn a_hold_keeps_the_row_under_the_pointer_and_leaving_pins_back() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(200, "c".into());
  v.resize(400);
  let area = Rect::new(0, 0, 400, 100);
  for i in 0..40 {
    v.push(plain(&format!("p{i}"), "hello"));
  }
  assert!(matches!(v.take_paint(&mut res, 100), Paint::Full));
  let under = |v: &mut ChatView, res: &mut Res| v.line_at(area, 50, res).unwrap();
  let before = under(&mut v, &mut res);
  let now = Instant::now();
  assert!(!v.hold_moved((10, 50)), "the first sighting is not a move");
  assert!(v.hold_moved((12, 50)));
  v.hold_over(true, now);
  assert!(v.held());
  for i in 0..5 {
    v.push(plain(&format!("q{i}"), "more"));
  }
  assert!(matches!(v.take_paint(&mut res, 100), Paint::Nothing), "nothing slides");
  assert_eq!(under(&mut v, &mut res), before, "the row under the pointer is the same row at the same place");
  assert_eq!(v.jump(), None, "a hold shows no bar");
  assert!(v.hold_leave());
  assert!(!v.held() && v.pinned());
  assert!(matches!(v.take_paint(&mut res, 100), Paint::Full), "the held rows show at once");
  assert_eq!(v.last_msg().map(|m| &*m.id), Some("q4"));
  assert_eq!(v.jump(), None);
}

#[test]
fn a_hold_lets_go_after_a_beat_off_its_thing_and_a_real_scroll_ends_it() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(200, "c".into());
  v.resize(400);
  for i in 0..40 {
    v.push(plain(&format!("p{i}"), "hello"));
  }
  v.take_paint(&mut res, 100);
  let now = Instant::now();
  v.hold_moved((1, 1));
  v.hold_moved((2, 2));
  v.hold_over(true, now);
  v.push(plain("q", "more"));
  v.take_paint(&mut res, 100);
  // onto plain text: let go only after the beat, and back onto a thing cancels it
  v.hold_over(false, now);
  assert!(!v.hold_tick(now), "not yet");
  v.hold_over(true, now + Duration::from_millis(50));
  assert!(v.hold_due().is_none());
  v.hold_over(false, now + Duration::from_millis(60));
  assert!(v.hold_tick(now + Duration::from_millis(200)));
  assert!(v.pinned() && !v.held());
  // a wheel while held is a plain pause where it is
  v.hold_moved((3, 3));
  v.hold_over(true, now);
  v.push(plain("r", "more"));
  v.take_paint(&mut res, 100);
  v.scroll_by(60, &mut res);
  assert!(!v.held());
  assert!(!v.hold_leave(), "nothing to let go of");
  assert!(v.jump().is_some(), "now it is a real pause with its bar");
}

#[test]
fn a_list_scrolled_up_or_read_from_the_top_is_never_held() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(200, "c".into());
  v.resize(400);
  for i in 0..40 {
    v.push(plain(&format!("p{i}"), "hello"));
  }
  v.take_paint(&mut res, 100);
  v.scroll_by(60, &mut res);
  v.hold_moved((1, 1));
  v.hold_moved((2, 2));
  v.hold_over(true, Instant::now());
  assert!(!v.held());
  let mut f = ChatView::new(50, "feed".into());
  f.top = true;
  f.hold_moved((1, 1));
  f.hold_moved((2, 2));
  f.hold_over(true, Instant::now());
  assert!(!f.held());
}

#[test]
fn a_list_read_from_the_top_has_no_jump_bar() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "feed".into());
  v.top = true;
  v.resize(400);
  for i in 0..30 {
    v.push(plain(&format!("p{i}"), "post"));
  }
  v.take_paint(&mut res, 100);
  v.scroll_by(-40, &mut res);
  v.push(plain("z", "late"));
  v.take_paint(&mut res, 100);
  assert_eq!(v.jump(), None);
}

// ---- heatsync's marks before a name: sub flair, the sub badge, heat badge

fn marked(uid: &str) -> Message {
  let mut m = said("bob", "hi");
  m.user_id = uid.into();
  m
}

// how much text sits before the name, and how many pictures (badges) the line holds
fn before_name(res: &mut Res, m: &Message) -> (usize, usize) {
  let l = layout_row(res, "c", m, 0, 400, NO_OPTS);
  (l.nick.start, l.boxes.len())
}

// a heat score landed for bob, and his set says he uses heatsync
fn heated(res: &mut Res, heat: u32, known: bool) {
  res.heats.get("bob");
  res.heats.put("bob", heat);
  if known {
    let row = serde_json::json!({"custom_name": "kek", "url": "https://cdn.7tv.app/emote/x/1x.webp", "width": 32,
      "height": 32, "added_at": "2026-10-30T22:26:51.099Z"});
    res.senders.lookup(42, "kek", 1);
    res.senders.put(42, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
  }
}

// the warm badge (100..500): what the scores used below (120, 300) wear, as bytes of text before the name
const BAR_W: usize = "\u{1f321}\u{fe0f}".len();

#[test]
fn the_heat_badge_follows_the_ladder_and_is_one_emoji_of_text() {
  let mut res = Res::new(1.0);
  let m = marked("42");
  let at = |res: &mut Res, heat| {
    res.heats.put("bob", heat);
    before_name(res, &m)
  };
  heated(&mut res, 0, false);
  assert_eq!(before_name(&mut res, &m), (0, 0), "no score: nothing");
  for (heat, bytes) in [
    (9, 0),
    (10, "\u{26a1}".len()),
    (99, 3),
    (100, BAR_W),
    (499, BAR_W),
    (500, BAR_W),
    (1999, BAR_W),
    (2000, 4),
    (u32::MAX, 4),
  ] {
    assert_eq!(at(&mut res, heat), (bytes, 0), "{heat}: text only, no picture box");
  }
  // it takes room before the name
  let width = |res: &mut Res, heat| {
    res.heats.put("bob", heat);
    layout_row(res, "c", &m, 0, 400, NO_OPTS).layout.width()
  };
  let (cold, spark, blowing) = (width(&mut res, 9), width(&mut res, 10), width(&mut res, 5000));
  assert!(spark > cold + 4.0 && blowing > cold + 4.0, "the badge takes room");
}

// the heatsync sub badge: the logo, its art by months subbed (one of 20 steps), before the name. months are whole
// months over the average month since the first-subscribed date
const MONTH_MS: i64 = 2_629_746_000;

// `id` is an active plus member `months` whole months in (a minute past the mark, so the clock moving on while a
// test runs never tips a count down or up)
fn subbed(res: &mut Res, id: PaintId, months: i64) {
  let since = crate::util::time::now_ms() - months * MONTH_MS - 60_000;
  res.cosmetics.seed(id, crate::cosmetics::Cosmetic { plus: Some(since), ..Default::default() });
}

// the picture ids of a row's badges
fn badge_ids(res: &mut Res, m: &Message) -> Vec<crate::images::ImgId> {
  layout_row(res, "c", m, 0, 400, NO_OPTS).boxes.iter().map(|b| b.img).collect()
}

// the picture a sub at step `tier` is asked for with, on this screen and these motion settings
fn sub_url(res: &Res, tier: u32) -> String {
  crate::cosmetics::plus::url(tier, res.images.px(crate::ui::res::BADGE_PX), res.look.animate_emotes)
}

fn sub_id(res: &mut Res, tier: u32) -> crate::images::ImgId {
  let url = sub_url(res, tier);
  res.images.id(&url, crate::ui::res::BADGE_PX)
}

// the flame is gone: a stranger, you and a kick user all wear nothing before the name, and the heat badge still shows
#[test]
fn nobody_wears_a_flame_any_more() {
  let mut res = Res::new(1.0);
  let m = marked("42");
  heated(&mut res, 0, true);
  assert_eq!(before_name(&mut res, &m), (0, 0), "cold: nothing");
  res.heats.put("bob", 3);
  assert_eq!(before_name(&mut res, &m), (0, 0), "under 10 has no badge: still nothing");
  res.heats.put("bob", 120);
  assert_eq!(before_name(&mut res, &m), (BAR_W, 0), "the heat badge is the only heat mark");
  res.heats.put("bob", 0);
  res.senders.set_me(Some(42));
  assert_eq!(before_name(&mut res, &m), (0, 0), "your own line too");
  res.senders.set_me(None);
  // kick: nothing drawn
  let mut k = marked("99");
  (k.platform, k.login) = (Platform::Kick, "bob".into());
  assert_eq!(before_name(&mut res, &k), (0, 0));
}

// a picked heatsync badge trails the name; unknown ids draw nothing
#[test]
fn a_non_subs_picked_badge_trails_the_name() {
  use crate::cosmetics::{Cosmetic, hsbadge};
  let mut res = Res::new(1.0);
  let m = marked("42");
  let width = |res: &mut Res| layout_row(res, "c", &m, 0, 400, NO_OPTS).layout.width();
  let before = width(&mut res);
  let def = hsbadge::parse(Some(&serde_json::json!("plus_12m")));
  res.cosmetics.seed(PaintId::Twitch(42), Cosmetic { hs_badge: def, ..Default::default() });
  assert_eq!(before_name(&mut res, &m), (0, 0), "after the name, not before it, and no picture");
  assert!(width(&mut res) > before + 4.0, "the glyph takes room after the name");
  // a badged chatter's heat badge still shows
  res.heats.put("bob", 120);
  assert_eq!(before_name(&mut res, &m).0, BAR_W);
  // someone else's badge never moves this chatter's
  res.heats.put("bob", 0);
  let mut other = marked("43");
  other.login = "other".into();
  assert_eq!(before_name(&mut res, &other), (0, 0));
}

// every active plus member has the badge from the first day, the art of the highest step at or under their whole
// months, before the name
#[test]
fn a_sub_wears_the_logo_badge_of_their_step() {
  let mut res = Res::new(1.0);
  let m = marked("42");
  for (months, tier) in [
    (0, 0),
    (1, 1),
    (2, 2),
    (3, 3),
    (5, 3),
    (6, 6),
    (11, 9),
    (12, 12),
    (23, 18),
    (24, 24),
    (59, 48),
    (60, 60),
    (119, 108),
    (120, 120),
    (999, 120),
  ] {
    subbed(&mut res, PaintId::Twitch(42), months);
    let want = sub_id(&mut res, tier);
    assert_eq!(badge_ids(&mut res, &m), [want], "{months} months");
    let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
    assert_eq!(l.nick.start, 0, "a picture, no text before the name");
  }
  // the 17 steps are 17 pictures
  let ids: Vec<_> = crate::cosmetics::plus::TIERS.iter().map(|&t| sub_id(&mut res, t)).collect();
  assert!(ids.iter().enumerate().all(|(i, a)| ids[i + 1..].iter().all(|b| a != b)));
  // asked for at the badge's height through the one image loader, nothing else
  subbed(&mut res, PaintId::Twitch(42), 14);
  badge_ids(&mut res, &m);
  let id = sub_id(&mut res, 12);
  res.images.want(id);
  let (_, url, target) = res.images.take_wanted().remove(0);
  assert_eq!(
    (&*url, target),
    ("https://heatsync.org/assets/badges/sub/sub-012-18.png", crate::ui::res::BADGE_PX as u32)
  );
}

// a 2x screen is asked for the 36px file, at the badge's physical height
#[test]
fn a_sub_badge_is_the_36px_file_on_a_2x_screen() {
  let mut res = Res::new(2.0);
  subbed(&mut res, PaintId::Twitch(42), 14);
  let m = marked("42");
  let id = sub_id(&mut res, 12);
  assert_eq!(badge_ids(&mut res, &m), [id]);
  res.images.want(id);
  let (_, url, target) = res.images.take_wanted().remove(0);
  assert_eq!(&*url, "https://heatsync.org/assets/badges/sub/sub-012-36.png");
  assert_eq!(target & 0x7fff, 36, "the badge's height on this screen");
  // the layout holds the same square as every other badge until it lands
  assert_eq!(res.images.px(crate::ui::res::BADGE_PX), 36);
}

// five years and up are animated, unless emotes are set not to move: then the still
#[test]
fn from_five_years_the_badge_moves_unless_motion_is_off() {
  let mut res = Res::new(1.0);
  let m = marked("42");
  let asked = |res: &mut Res, months: i64| {
    subbed(res, PaintId::Twitch(42), months);
    let ids = badge_ids(res, &m);
    res.images.want(ids[0]);
    res.images.take_wanted().remove(0).1.to_string()
  };
  assert!(asked(&mut res, 61).ends_with("sub-060-18.webp"));
  assert!(asked(&mut res, 300).ends_with("sub-120-18.webp"));
  assert!(asked(&mut res, 59).ends_with("sub-048-18.png"), "under five years: a still");
  res.look.animate_emotes = false;
  assert!(asked(&mut res, 61).ends_with("sub-060-18.png"), "motion off: the png");
  assert!(asked(&mut res, 300).ends_with("sub-120-18.png"));
}

// no plus, no badge: a stranger, someone with a pick, someone whose plus ran out (the answer carries no date)
#[test]
fn a_non_sub_and_a_lapsed_sub_wear_no_sub_badge() {
  use crate::cosmetics::Cosmetic;
  let mut res = Res::new(1.0);
  let m = marked("42");
  assert!(badge_ids(&mut res, &m).is_empty(), "a stranger");
  res.cosmetics.seed(PaintId::Twitch(42), Cosmetic { plus: None, ..Default::default() });
  assert!(badge_ids(&mut res, &m).is_empty(), "lapsed: the answer has no date");
  subbed(&mut res, PaintId::Twitch(42), 30);
  assert_eq!(badge_ids(&mut res, &m).len(), 1);
  res.cosmetics.put(&PaintId::Twitch(42), Some(Cosmetic { plus: None, ..Default::default() }));
  assert!(badge_ids(&mut res, &m).is_empty(), "a later answer without the date takes it away");
  // a junk date is no date
  let junk = crate::cosmetics::parse(
    &serde_json::json!({}),
    None,
    Some(&serde_json::json!("not a date")),
    None,
    &mut Default::default(),
  );
  assert!(junk.is_none());
}

// one heatsync mark per name: a sub's picked badge stays quiet, a non-sub keeps theirs, never both, never a `+`
#[test]
fn a_sub_wears_one_mark_and_never_a_plus() {
  use crate::cosmetics::{Cosmetic, hsbadge};
  let mut res = Res::new(1.0);
  let mut m = marked("42");
  m.color = theme::blue();
  let width = |res: &mut Res, m: &Message| layout_row(res, "c", m, 0, 400, NO_OPTS).layout.width();
  let ember = hsbadge::parse(Some(&serde_json::json!("ember")));
  let since = crate::util::time::now_ms() - 14 * MONTH_MS - 60_000;
  res.cosmetics.seed(PaintId::Twitch(42), Cosmetic { plus: Some(since), ..Default::default() });
  let sub_only = width(&mut res, &m);
  res.cosmetics.seed(PaintId::Twitch(42), Cosmetic { plus: Some(since), hs_badge: ember, ..Default::default() });
  assert_eq!(width(&mut res, &m), sub_only, "the pick draws nothing beside the sub badge");
  assert_eq!(badge_ids(&mut res, &m).len(), 1, "one picture");
  // the bare name row, for what the name alone takes
  let bare = width(&mut Res::new(1.0), &m);
  assert!(sub_only > bare, "the badge takes room before the name");
  // nothing after the name: no `+` (bold, dim pixels) and no glyph; the room is the picture's alone
  let badge_room = sub_only - bare;
  assert!(badge_room < 40.0, "a picture and its gap, not a picture and a `+`: {badge_room}");
  // a non-sub's pick still shows
  res.cosmetics.seed(PaintId::Twitch(42), Cosmetic { hs_badge: ember, ..Default::default() });
  assert!(width(&mut res, &m) > bare + 4.0 && badge_ids(&mut res, &m).is_empty());
}

// the badge is for every platform the plus answer covers, by that platform's own account id, and sits first
// before the heat badge
#[test]
fn a_kick_sub_wears_it_and_the_bar_follows_the_badge() {
  let mut res = Res::new(1.0);
  let mut k = marked("99");
  (k.platform, k.login) = (Platform::Kick, "bob".into());
  subbed(&mut res, PaintId::Kick(99), 7);
  let want = sub_id(&mut res, 6);
  assert_eq!(badge_ids(&mut res, &k), [want]);
  // the same number as a twitch id is someone else
  let mut twitch = marked("99");
  twitch.platform = Platform::Twitch;
  assert!(badge_ids(&mut res, &twitch).is_empty());
  // twitch: badge then heat badge
  let m = marked("42");
  subbed(&mut res, PaintId::Twitch(42), 0);
  res.heats.get("bob");
  res.heats.put("bob", 300);
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!((l.nick.start, l.boxes.len()), (BAR_W, 1));
  // a system line has none
  let mut s = Message::system(1, Platform::Twitch, "raid");
  s.user_id = "42".into();
  s.login = "bob".into();
  assert!(badge_ids(&mut res, &s).is_empty());
}

// the parent of a reply is a name too: a sub parent wears the badge before their @name, not a `+` after it
#[test]
fn a_reply_to_a_sub_shows_the_badge_before_the_parent() {
  let mut res = Res::new(1.0);
  let mut m = said("amy", "lol");
  m.reply_to = Some("wo_one".into());
  m.reply_text = Some("short one".into());
  res.chatters.learned(Platform::Twitch, "wo_one", theme::cyan(), Some(PaintId::Twitch(7)));
  assert!(badge_ids(&mut res, &m).is_empty());
  subbed(&mut res, PaintId::Twitch(7), 25);
  let want = sub_id(&mut res, 24);
  assert_eq!(badge_ids(&mut res, &m), [want]);
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  // the picture is part of the header's first line, before the mention
  assert!(l.mentions.first().is_some_and(|r| r.range.start > 0), "the mention starts after the picture's slot");
}

// the sub's words are on the card and the name popup, the plus is not
#[test]
fn the_plus_mark_is_gone_from_rows() {
  let mut res = Res::new(1.0);
  let mut m = marked("42");
  m.color = theme::blue();
  let base = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  subbed(&mut res, PaintId::Twitch(42), 2);
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!(l.nick, base.nick);
  // the text is the same: the badge is a picture, no `+` is added after the name
  assert_eq!(l.text, base.text, "no + in the words");
}

// the badge really draws: a sub's row with the picture landed lights the badge's square before the name. with
// the site's art on disk (HSC_LADDER=<the folder of sub-MMM-NN.png files>) the real art is used, and HSC_PNG=/path.png
// saves rows for every step (1x on top, 2x below) to look at; without it the picture is a solid square
#[test]
fn the_sub_badge_rows_draw_the_picture_at_1x_and_2x() {
  let steps = crate::cosmetics::plus::TIERS;
  let ladder = std::env::var("HSC_LADDER").ok();
  let mut shots: Vec<Canvas> = Vec::new();
  for scale in [1.0f32, 2.0] {
    let mut res = Res::new(scale);
    let mut v = ChatView::new(40, "c".into());
    v.zebra = false;
    let (w, rows) = ((220.0 * scale) as i32, steps.len() as i32);
    v.resize(w);
    for (i, months) in steps.iter().enumerate() {
      let mut m = said(&format!("sub{months:03}m"), "hello");
      m.user_id = (100 + i).to_string().into();
      m.color = theme::fg();
      subbed(&mut res, PaintId::Twitch(100 + i as u64), i64::from(*months));
      v.push(m);
    }
    let line = res.text.line_px.round() as i32;
    // room to spare: a row with a picture in it may stand a little taller than a bare line
    let area = Rect::new(0, 0, w, rows * (line + 8 * scale as i32));
    let mut c = Canvas::new(area.w, area.h);
    v.draw(&mut c, &mut res, area, area);
    // the first draw asked for the pictures; hand them over the way the net thread does, then draw again
    let asked = res.images.take_wanted();
    assert_eq!(asked.len(), steps.len(), "each step asked for once");
    for (id, url, target) in asked {
      let h = target & 0x7fff;
      let file = url.rsplit('/').next().unwrap().replace(".webp", ".png");
      let real = ladder.as_ref().and_then(|d| std::fs::read(std::path::Path::new(d).join(file)).ok());
      let made = match real {
        Some(bytes) => crate::images::decode::decode(&bytes, target),
        None => Ok(crate::images::decode::Decoded {
          w: h,
          h,
          frames: vec![crate::images::decode::Frame {
            rgba: [255, 0, 255, 255].repeat((h * h) as usize).into(),
            delay_ms: 0,
          }],
        }),
      };
      assert!(made.is_ok(), "{url} decodes");
      // true when the row must lay out again; a picture the size the row guessed needs no relayout
      res.images.loaded(id, target, made);
    }
    v.relayout();
    let mut c = Canvas::new(area.w, area.h);
    v.draw(&mut c, &mut res, area, area);
    if ladder.is_none() {
      let side = 18 * scale as usize;
      let magenta = c.px.iter().filter(|&&p| p == 0xff00ff).count();
      assert_eq!(
        magenta,
        steps.len() * side * side,
        "every row's badge is a square, at {scale}x, canvas {}x{}",
        c.w,
        c.h
      );
    }
    shots.push(c);
  }
  if let Ok(path) = std::env::var("HSC_PNG") {
    let (w, h) = (shots[1].w as usize, (shots[0].h + shots[1].h) as usize);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for c in &shots {
      for y in 0..c.h as usize {
        for x in 0..w {
          let p = if x < c.w as usize { c.px[y * c.w as usize + x] } else { 0 };
          rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
      }
    }
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).unwrap()), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&rgb).unwrap();
  }
}

// your own line on kick or youtube wears your twitch self's heat badge (the kept copy of a multi-feed send), a
// stranger's never does
#[test]
fn your_own_kick_and_youtube_lines_wear_your_twitch_bar() {
  let mut res = Res::new(1.0);
  res.senders.set_me(Some(42));
  res.senders.set_names(Some("Bob"), Some("kick_bob"), Some("@YtBob"));
  let on = |p: Platform, login: &str| {
    let mut m = marked("777");
    (m.platform, m.login, m.nick) = (p, login.into(), login.into());
    m
  };
  let (own_k, own_y) = (on(Platform::Kick, "Kick-Bob"), on(Platform::Youtube, "@ytbob"));
  let (other_k, other_y) = (on(Platform::Kick, "bob"), on(Platform::Youtube, "@bob"));
  for m in [&own_k, &own_y] {
    assert_eq!(before_name(&mut res, m).0, 0, "no heat yet: nothing, and no flame");
  }
  res.heats.get("bob");
  res.heats.put("bob", 120);
  for m in [&own_k, &own_y] {
    assert_eq!(before_name(&mut res, m).0, BAR_W, "your twitch heat drives the badge");
  }
  for m in [&other_k, &other_y] {
    assert_eq!(before_name(&mut res, m).0, 0, "a stranger, even one named like your twitch, wears nothing");
  }
  res.senders.set_names(None, None, None);
  assert_eq!(before_name(&mut res, &own_k).0, 0, "no linked names, no marks");
}

#[test]
fn the_marks_come_flair_then_sub_badge_then_bar_and_flair_and_bar_only_on_twitch() {
  use crate::badges::Badge;
  let mut res = Res::new(1.0);
  let m = marked("42");
  heated(&mut res, 0, true);
  res.flairs.get(42);
  let sub = Badge { url: "https://static-cdn.jtvnw.net/badges/v1/a/1".into(), bg: None };
  res.flairs.put(42, Some(sub));
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!((l.boxes.len(), l.nick.start), (1, 0), "the flair is a picture, and nothing else is added");
  let at = |l: &Laid| l.boxes.iter().map(|b| b.img).collect::<Vec<_>>();
  let flair = res.images.id("https://static-cdn.jtvnw.net/badges/v1/a/1", crate::ui::res::BADGE_PX);
  assert_eq!(at(&l), [flair]);
  // a sub: the flair, then the sub badge
  subbed(&mut res, PaintId::Twitch(42), 8);
  let badge = sub_id(&mut res, 6);
  assert_eq!(at(&layout_row(&mut res, "c", &m, 0, 400, NO_OPTS)), [flair, badge], "flair first, then the sub badge");
  res.heats.put("bob", 300);
  let l = layout_row(&mut res, "c", &m, 0, 400, NO_OPTS);
  assert_eq!((l.nick.start, at(&l)), (BAR_W, vec![flair, badge]), "then the heat badge");
  res.look.sub_flair = false;
  assert_eq!(
    at(&layout_row(&mut res, "c", &m, 0, 400, NO_OPTS)),
    [badge],
    "flair off: the sub badge stays, no switch hides it"
  );
  // kick and youtube lines never wear a flair or heat badge, and never ask
  res.heats.take_wanted();
  res.flairs.take_wanted();
  res.look.sub_flair = true;
  for p in [Platform::Kick, Platform::Youtube] {
    let mut k = marked("42");
    k.platform = p;
    k.login = "kickbob".into();
    assert_eq!(before_name(&mut res, &k), (0, 0));
  }
  assert!(res.heats.take_wanted().is_empty() && res.flairs.take_wanted().is_empty());
  // a system line has no marks either
  let mut s = Message::system(1, Platform::Twitch, "raid");
  s.user_id = "42".into();
  s.login = "bob".into();
  assert_eq!(before_name(&mut res, &s), (0, 0));
}

#[test]
fn seeing_a_twitch_chatter_asks_once_for_their_heat_and_flair() {
  let mut res = Res::new(1.0);
  let m = marked("42");
  before_name(&mut res, &m);
  assert_eq!(res.heats.take_wanted(), ["bob".into()]);
  assert_eq!(res.flairs.take_wanted(), [42]);
  before_name(&mut res, &m);
  assert!(res.heats.take_wanted().is_empty() && res.flairs.take_wanted().is_empty(), "not asked twice");
  // switches off: nothing is asked
  let mut res = Res::new(1.0);
  res.look.heat_bars = false;
  res.look.sub_flair = false;
  before_name(&mut res, &m);
  assert!(res.heats.take_wanted().is_empty() && res.flairs.take_wanted().is_empty());
  // a line with no twitch id (heatsync's archive) still gets a badge by login, but no flair
  let mut res = Res::new(1.0);
  let bare = marked("");
  heated(&mut res, 120, false);
  assert_eq!(before_name(&mut res, &bare).0, BAR_W);
  assert!(res.flairs.take_wanted().is_empty());
}

#[test]
fn a_heat_answer_lays_out_only_that_chatters_lines_again() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(10, "x".into());
  v.resize(500);
  for who in ["bob", "amy", "bob"] {
    let mut m = said(who, "hi");
    m.user_id = "42".into();
    v.push(m);
  }
  let area = Rect::new(0, 0, 500, 200);
  let mut c = Canvas::new(500, 200);
  v.draw(&mut c, &mut res, area, area);
  let bars = |v: &ChatView| v.rows.iter().map(|r| r.laid.as_ref().map_or(99, |l| l.nick.start)).collect::<Vec<_>>();
  assert_eq!(bars(&v), [0, 0, 0]);
  assert!(res.heats.put("bob", 300));
  v.touch_chatter(Platform::Twitch, "bob");
  assert_eq!(bars(&v), [99, 0, 99], "bob's two lines are stale, amy's is not");
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(bars(&v), [BAR_W, 0, BAR_W]);
}

fn reacted(n: usize, name: &str) -> Message {
  let list: Vec<_> = (1..=n)
    .map(|i| serde_json::json!({"emote_id": i, "emote_name": format!("{name}{i}"), "count": i, "reacted": i == 1}))
    .collect();
  let p = crate::model::post::parse(&serde_json::json!(
    {"base36_id": "00004a", "username": "bob", "user_id": "9", "content": "hello feed", "reactions": list}
  ))
  .unwrap();
  crate::model::post::message(&p, None, false)
}

// chips take no height of their own: on the post's line when they fit, one extra line when they do not,
// and what still does not fit folds into `+N`
#[test]
fn reaction_chips_fit_on_the_line_or_take_one_extra() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(420);
  v.push(reacted(0, "e"));
  v.push(reacted(2, "e"));
  v.push(reacted(32, "emote"));
  let h = |v: &mut ChatView, res: &mut Res, i| v.height_at(i, res);
  let (none, fits, many) = (h(&mut v, &mut res, 0), h(&mut v, &mut res, 1), h(&mut v, &mut res, 2));
  assert_eq!(fits, none, "chips that fit add no height");
  let line = res.text.line_px.round() as i32;
  assert_eq!(many, none + line, "too many: exactly one extra line");
  let laid = layout_row(&mut res, "c", &v.rows[2].msg, 0, 420, opts!(v));
  assert!(laid.chips.len() < 32 && !laid.chips.is_empty(), "the rest folded into +N");
  assert!(laid.layout.len() == 2);
  // a post with no reactions has no chip to hit
  let none_laid = layout_row(&mut res, "c", &v.rows[0].msg, 0, 420, opts!(v));
  assert!(none_laid.chips.is_empty());
}

// an overlay wider than its base (`:3 lift0`) widens the slot to itself, so the slot an animation frame
// repaints covers the whole stack and its sides don't freeze
#[test]
fn a_wide_overlay_widens_its_slot() {
  use crate::emotes::{Emote, Provider};
  use parley::PositionedLayoutItem;
  let mut res = Res::new(1.0);
  let lift =
    Emote { url: "https://cdn.7tv.app/emote/lift/1x.webp".into(), w: 84, h: 28, zero_width: true, season: None, cw: 0 };
  let base =
    Emote { url: "https://cdn.7tv.app/emote/b/1x.webp".into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  res.emotes.set(Some("c"), Provider::SevenTv, [("lift0".into(), lift), (":3".into(), base)].into());
  let slot_w = |res: &mut Res, body: &str| {
    let l = layout_row(res, "c", &plain("a", body), 0, 400, NO_OPTS);
    l.layout
      .lines()
      .flat_map(|l| l.items().collect::<Vec<_>>())
      .find_map(|it| match it {
        PositionedLayoutItem::InlineBox(b) if b.id == 0 => Some(b.width),
        _ => None,
      })
      .unwrap()
  };
  let alone = slot_w(&mut res, ":3");
  let stacked = slot_w(&mut res, ":3 lift0");
  assert!(stacked >= 3.0 * alone - 1.0, "{alone} → {stacked}");
}

// the rows that are one color across the whole width, top to bottom
fn lines_of(c: &Canvas, ink: u32) -> Vec<i32> {
  // up to the scrollbar's lane: the rows and what they draw stop there
  (0..c.h).filter(|&y| (0..c.w - 6).all(|x| c.px[(y * c.w + x) as usize] == ink)).collect()
}

// a feed post's **bold** is heavier than the same word plain, and its *underline* is a rule under the run
// (vt320 attrs: no colour, no other weight); the markers themselves are never drawn, so the words are the
// same width, and a picked (reversed) row draws its rule black
#[test]
fn a_posts_bold_is_heavier_and_its_underline_is_a_rule_under_the_run() {
  let draw = |text: &str, pick: bool| -> Canvas {
    let mut res = Res::new(1.0);
    let p = crate::model::post::parse(&serde_json::json!({
      "base36_id": "00004a", "username": "bob", "user_id": "9", "content": text,
    }))
    .unwrap();
    let mut v = ChatView::new(50, "c".into());
    v.resize(400);
    v.push(crate::model::post::message(&p, None, false));
    if pick {
      v.select_start(&mut res, 200);
    }
    let (mut c, area) = (Canvas::new(400, 200), Rect::new(0, 0, 400, 200));
    v.take_paint(&mut res, 200);
    v.draw(&mut c, &mut res, area, area);
    c
  };
  let count = |c: &Canvas, ink: u32| c.px.iter().filter(|&&p| p == ink).count();
  // a horizontal run of one colour this long can only be a rule: no letter of the word has one. black counts
  // only inside the white of a picked row (the rest of the canvas is black)
  let rule = |c: &Canvas, ink: u32| {
    (0..c.h).any(|y| {
      let row = &c.px[(y * c.w) as usize..((y + 1) * c.w) as usize];
      let inside = ink == theme::fg() || row.iter().filter(|&&p| p == theme::fg()).count() > 300;
      inside && row.chunk_by(|a, b| a == b).any(|run| run[0] == ink && run.len() >= 24)
    })
  };
  let (plain, bold, under) = (draw("hello", false), draw("**hello**", false), draw("*hello*", false));
  assert!(count(&bold, theme::fg()) > count(&plain, theme::fg()), "heavier");
  assert!(!rule(&plain, theme::fg()) && !rule(&bold, theme::fg()), "no rule without the mark");
  assert!(rule(&under, theme::fg()), "the underline");
  assert!(count(&under, theme::fg()) > count(&plain, theme::fg()) + 20, "the rule is a row of pixels");
  // `_` inside a name is no mark
  assert!(!rule(&draw("snake_case_name", false), theme::fg()));
  // a picked row is white: its rule is black on it, and a plain picked row has none
  assert!(rule(&draw("*hello*", true), theme::bg()));
  assert!(!rule(&draw("hello", true), theme::bg()));
}

fn read_view(n: usize) -> (ChatView, Res, Canvas, Rect) {
  let res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  for i in 0..n {
    v.push(said("bob", &format!("line {i}")));
  }
  (v, res, Canvas::new(400, 200), Rect::new(0, 0, 400, 200))
}

// leaving at the bottom puts a 1px red line on the seam above the first line that came after
#[test]
fn the_last_read_line_is_drawn_above_what_came_after() {
  let (mut v, mut res, mut c, area) = read_view(3);
  v.take_paint(&mut res, 200);
  v.draw(&mut c, &mut res, area, area);
  assert!(lines_of(&c, theme::red()).is_empty(), "nothing set: nothing drawn");
  v.mark_read();
  v.take_paint(&mut res, 200);
  v.draw(&mut c, &mut res, area, area);
  assert!(lines_of(&c, theme::red()).is_empty(), "nothing came after yet");
  v.push(said("eve", "new one"));
  v.push(said("eve", "new two"));
  let h = v.height_at(3, &mut res) + v.height_at(4, &mut res);
  // as the app does it: the append fast path must agree with a full repaint
  let Paint::Append { shift } = v.take_paint(&mut res, 200) else { panic!("appends while pinned") };
  c.scroll_up(area, shift);
  v.draw(&mut c, &mut res, area, Rect::new(0, 200 - shift, 400, shift));
  assert_eq!(lines_of(&c, theme::red()), [200 - h], "on the seam, 1px");
  c.fill(area, theme::bg());
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(lines_of(&c, theme::red()), [200 - h]);
  v.clear_read();
  c.fill(area, theme::bg());
  v.draw(&mut c, &mut res, area, area);
  assert!(lines_of(&c, theme::red()).is_empty(), "cleared");
}

// it moves only when the tab is left again, and only from the bottom
#[test]
fn the_last_read_line_stays_put_while_reading_and_scrolled_up() {
  let (mut v, mut res, _c, _area) = read_view(3);
  v.mark_read();
  let first = v.last_read;
  v.push(said("eve", "x"));
  assert_eq!(v.last_read, first, "new lines don't move it");
  assert!(v.has_read_line());
  v.scroll_by(30, &mut res);
  v.mark_read();
  assert_eq!(v.last_read, first, "left while scrolled up: it stays");
  v.scroll_to_bottom();
  v.mark_read();
  assert_ne!(v.last_read, first, "left at the bottom: read up to the newest");
  assert!(!v.has_read_line());
}

// its line trimmed off the scrollback: the line hides
#[test]
fn the_last_read_line_hides_when_its_line_is_trimmed() {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(4, "c".into());
  v.resize(400);
  v.push(said("bob", "a"));
  v.mark_read();
  for i in 0..4 {
    v.push(said("bob", &format!("n{i}")));
  }
  assert!(!v.has_read_line());
  let (mut c, area) = (Canvas::new(400, 200), Rect::new(0, 0, 400, 200));
  v.draw(&mut c, &mut res, area, area);
  assert!(lines_of(&c, theme::red()).is_empty());
}

// the jump key brings the line into view from far up the scrollback
#[test]
fn jumping_to_the_last_read_line_shows_it() {
  let (mut v, mut res, mut c, area) = read_view(2);
  v.mark_read();
  for i in 0..30 {
    v.push(said("eve", &format!("m{i}")));
  }
  v.take_paint(&mut res, 200);
  assert!(v.jump_read(&mut res));
  v.draw(&mut c, &mut res, area, area);
  assert_eq!(lines_of(&c, theme::red()).len(), 1, "on screen");
  v.clear_read();
  assert!(!v.jump_read(&mut res));
}

// the read line near the top of the scrollback: the jump stops at the oldest line, it never leaves blank space above it
#[test]
fn jumping_to_a_last_read_line_at_the_top_does_not_scroll_out_above_the_chat() {
  let (mut v, mut res, mut c, area) = read_view(1);
  v.take_paint(&mut res, 200);
  v.mark_read();
  for i in 0..20 {
    v.push(said("eve", &format!("m{i}")));
  }
  v.take_paint(&mut res, 200);
  assert!(v.jump_read(&mut res));
  c.px.fill(theme::bg());
  v.draw(&mut c, &mut res, area, area);
  let top_ink = (0..400 * 20).any(|i| c.px[i] != theme::bg());
  assert!(top_ink, "the oldest line is at the top of the view");
}

// ---- twitch tags a row wears: shared chat, power-ups, first / intro / returning ----

fn tagged(f: impl FnOnce(&mut crate::model::message::Extra)) -> Message {
  let mut m = said("bob", "hello world");
  f(m.extra());
  m
}

// the rows drawn on a 400px-wide canvas `h` tall (the newest sits at the bottom)
fn painted(rows: Vec<Message>, h: i32) -> (Canvas, Res) {
  let mut res = Res::new(1.0);
  let mut v = ChatView::new(50, "c".into());
  v.resize(400);
  for m in rows {
    v.push(m);
  }
  let (mut c, area) = (Canvas::new(400, h), Rect::new(0, 0, 400, h));
  v.draw(&mut c, &mut res, area, area);
  (c, res)
}

fn lay(res: &mut Res, m: &Message) -> Laid {
  layout_row(res, "c", m, 0, 400, NO_OPTS)
}

#[test]
fn a_shared_chat_line_wears_a_cyan_chip_that_names_its_room_once_known() {
  let mut res = Res::new(1.0);
  let plain = lay(&mut res, &said("bob", "hi"));
  assert!(plain.frames.is_empty() && res.rooms.take_wanted().is_empty());
  let m = tagged(|x| x.shared = "222".into());
  let bare = lay(&mut res, &m);
  assert_eq!(bare.frames.len(), 1);
  assert!(matches!(bare.frames[0].1, Frame::Chip(ink) if ink == theme::cyan()));
  assert_eq!(res.rooms.take_wanted(), vec![Box::<str>::from("222")], "the room's name is asked for, once");
  lay(&mut res, &m);
  assert!(res.rooms.take_wanted().is_empty());
  // the name arrives: the chip is wider by `:partner`
  res.rooms.put("222", Some("partner"));
  let named = lay(&mut res, &m);
  assert!(named.layout.full_width() > bare.layout.full_width() + 40.0);
  // drawn: cyan words and box on the shared line, none on another
  let (c, _) = painted(vec![m.clone()], 30);
  assert!(c.inked(theme::cyan()) > 40);
  let (plain_c, _) = painted(vec![said("amy", "hi")], 30);
  assert_eq!(plain_c.inked(theme::cyan()), 0);
  crate::bench::dump(&c);
}

// the first pixel of the row at height `y`: the colored edge down its left, when it has one
fn edge_at(c: &Canvas, y: i32) -> u32 {
  c.px[(y * c.w) as usize]
}

#[test]
fn a_message_effect_wears_a_chip_naming_it_on_a_teal_fill() {
  let (plain, _) = painted(vec![said("bob", "hello")], 30);
  assert_eq!((plain.inked(theme::magenta()), edge_at(&plain, 10)), (0, theme::bg()));
  let fx = |name: &str| tagged(|x| x.fx = name.into());
  let (c, mut res) = painted(vec![fx("rainbow-eclipse")], 30);
  assert!(c.inked(theme::cyan()) > 40, "chip words and box in teal's label colour");
  assert_eq!(edge_at(&c, 10), theme::fill_teal(), "the row's fill");
  assert!(matches!(lay(&mut res, &fx("simmer")).frames[0].1, Frame::Chip(ink) if ink == theme::cyan()));
  // the chip carries the effect's name, so a longer name makes a wider chip
  let w = |res: &mut Res, name: &str| lay(res, &fx(name)).layout.full_width();
  assert!(w(&mut res, "cosmic-abyss") > w(&mut res, "simmer"));
  crate::bench::dump(&c);
}

#[test]
fn an_intro_wears_a_new_here_chip_on_a_purple_fill() {
  let intro = tagged(|x| x.intro = true);
  let (c, mut res) = painted(vec![intro.clone()], 30);
  assert!(c.inked(theme::fg()) > 40, "chip words and box");
  assert_eq!(edge_at(&c, 10), theme::fill_purple(), "the row's fill");
  let laid = lay(&mut res, &intro);
  assert!(matches!(laid.frames[0].1, Frame::Chip(ink) if ink == theme::fg()));
  assert!(laid.layout.full_width() > lay(&mut res, &said("bob", "hello world")).layout.full_width() + 40.0);
}

#[test]
fn a_returning_chatter_gets_a_white_edge_that_a_fill_still_outranks() {
  // rows sit at the bottom of the canvas: look a few pixels up from it
  let edge = |c: &Canvas| {
    let row = (c.h - 6) as usize * c.w as usize;
    (c.px[row], c.px[row + 1], c.px[row + MARK_W as usize])
  };
  let (c, _) = painted(vec![tagged(|x| x.returning = true)], 30);
  assert_eq!(edge(&c), (theme::fg(), theme::fg(), theme::bg()), "MARK_W wide");
  let (c, _) = painted(vec![said("bob", "hello")], 30);
  assert_eq!(edge(&c).0, theme::bg());
  // a first message is the purple fill, whatever else it is
  let mut both = tagged(|x| x.returning = true);
  both.flags |= flag::FIRST;
  let (c, _) = painted(vec![both], 60);
  assert_eq!(edge(&c).0, theme::fill_purple());
}

#[test]
fn a_first_message_says_so_above_the_line_in_the_exts_words() {
  let mut res = Res::new(1.0);
  let mut first = said("bob", "hello");
  first.flags |= flag::FIRST;
  let (a, b) = (lay(&mut res, &said("bob", "hello")), lay(&mut res, &first));
  assert!(b.layout.height() > a.layout.height() + res.text.line_px / 2.0, "a line of its own");
  let (c, _) = painted(vec![first.clone()], 60);
  assert!(c.inked(theme::magenta()) > 200, "the label's words, and the edge");
  // a notice or a stream line is nobody's first message
  let mut notice = Message::system(1, Platform::Twitch, "x");
  notice.flags |= flag::FIRST;
  assert!(lay(&mut res, &notice).layout.height() < b.layout.height());
  crate::bench::dump(&c);
}

// a gigantified message draws its last emote at 56px, asked for at that size through the usual image path
#[test]
fn a_gigantified_message_draws_only_its_last_emote_big() {
  let (a, b): (Box<str>, Box<str>) = (crate::emotes::twitch_url("25").into(), crate::emotes::twitch_url("1902").into());
  let mut m = said("bob", "Kappa hi Keepo");
  m.emotes = vec![(0..5, a), (9..14, b)].into();
  let mut giant = m.clone();
  giant.extra().giant = true;
  // the heights the pictures are asked for at, in the row's order
  let ask = |scale: f32, m: &Message| -> (Vec<u32>, f32) {
    let mut res = Res::new(scale);
    let l = lay(&mut res, m);
    for b in &l.boxes {
      res.images.want(b.img);
    }
    (res.images.take_wanted().into_iter().map(|w| w.2 & 0xffff).collect(), l.layout.height())
  };
  let (plain, plain_h) = ask(1.0, &m);
  assert_eq!(plain, [32, 32], "ordinarily every emote is the usual height");
  let (big, big_h) = ask(1.0, &giant);
  assert_eq!(big, [32, 56], "only the last is asked for at 56");
  assert!(big_h >= 56.0 && plain_h < 56.0, "the row makes room: {plain_h} vs {big_h}");
  // the display scale applies to the big height like to every picture
  assert_eq!(ask(2.0, &giant).0, [64, 112]);
  // nothing to enlarge is no problem
  let mut none = said("bob", "no emotes here");
  none.extra().giant = true;
  assert!(lay(&mut Res::new(1.0), &none).boxes.is_empty());
}

// a mod anniversary is its own family: dim green fill, white label (never the navy support fill)
#[test]
fn a_mod_anniversary_wears_the_green_fill_with_a_white_label() {
  use crate::model::message::Notice;
  let mut m = said("amy", "");
  m.system = Some("amy is celebrating 6 months as a mod!".into());
  m.extra().notice = Notice::ModAnniv;
  let f = super::fill::of(&m, 0, true).expect("filled");
  assert_eq!((f.bg, f.label), (0x008000, theme::fg()));
  let mut sub = said("amy", "");
  sub.extra().notice = Notice::Bits;
  assert_eq!(super::fill::of(&sub, 0, true).unwrap().bg, theme::fill_navy());
}

// every brand row side by side with plain chat (zebra on): HSC_DUMP=x.ppm writes the frame
#[test]
fn brand_rows_each_wear_their_fill_and_plain_chat_none() {
  use crate::model::message::{Notice, Seg};
  let mut res = Res::new(1.0);
  let stream = |tone_ink: u32, verb: &str, game: &str, n: Notice, opens: bool| {
    let mut m = said("streamer", "");
    m.kind = Kind::Event;
    m.color = theme::green();
    let x = m.extra();
    x.notice = n;
    x.opens = opens;
    x.beat = (verb.starts_with("went live") || verb.starts_with("switched")).then(|| (opens, game.into()));
    x.tail = vec![
      Seg { text: format!(" {verb}").into(), ink: tone_ink, bold: false },
      Seg { text: game.into(), ink: theme::fg(), bold: false },
    ]
    .into();
    m
  };
  let mut mention = said("amy", "hey @me_dev check https://a.example/x");
  mention.flags |= flag::ALERT;
  mention.color = theme::magenta();
  let mut first = said("newbie", "hi chat");
  first.flags |= flag::FIRST;
  first.color = theme::yellow();
  let mut sub = said("sub", "so hyped");
  sub.system = Some("sub subscribed with prime".into());
  sub.extra().notice = Notice::Sub;
  let mut announce = said("mod", "read the rules");
  announce.extra().notice = Notice::Announce;
  let mut redeem = said("dan", "play the song");
  redeem.system = Some("dan redeemed hydrate".into());
  redeem.extra().notice = Notice::Redeem;
  let rows = vec![
    said("plain", "ordinary chat"),
    said("plain", "ordinary chat again"),
    stream(theme::label_olive(), "went live \u{2014} ", "just chatting", Notice::Plain, true),
    stream(theme::label_olive(), "switched — ", "minecraft", Notice::Plain, false),
    stream(theme::label_olive(), "went offline", "", Notice::Plain, false),
    stream(theme::label_purple(), "raided with 40 viewers", "", Notice::Raid, false),
    first,
    sub,
    announce,
    redeem,
    mention.clone(),
    mention,
    said("rule", "gg wp"),
    said("plain", "ordinary chat"),
  ];
  let n = rows.len();
  let mut v = ChatView::new(50, "c".into());
  v.resize(520);
  v.zebra = true;
  for m in rows {
    v.push(m);
  }
  // a green rule (the second ink in rules::INKS)
  v.rows[n - 2].look = crate::model::filter::MARKED | 2 << 3;
  let area = Rect::new(0, 0, 520, 490);
  let mut c = Canvas::new(520, 490);
  v.draw(&mut c, &mut res, area, area);
  crate::bench::dump(&c);
  let heights: Vec<i32> = v.rows.iter().map(|r| r.height).collect();
  let mut y = area.bottom() - heights.iter().sum::<i32>();
  // sampled in the right pad: text stops PAD_X short of the scrollbar's lane whatever the font's advance
  let x = area.right() - 6 - 2;
  let mut bgs = Vec::new();
  for h in &heights {
    bgs.push(c.px[((y + h / 2) * c.w + x) as usize]);
    y += h;
  }
  let want = [
    None,
    None,
    Some(theme::fill_stream()),
    Some(theme::fill_stream()),
    Some(theme::fill_olive()),
    Some(theme::fill_purple()),
    Some(theme::fill_purple()),
    Some(theme::fill_navy()),
    Some(theme::fill_teal()),
    Some(theme::fill_teal()),
    Some(theme::mention_bg()),
    Some(theme::mention_bg()),
    Some(theme::fill_green()),
    None,
  ];
  for (i, (got, want)) in bgs.iter().zip(want).enumerate() {
    match want {
      Some(w) => assert_eq!(*got, w, "row {i}"),
      None => assert!([theme::bg(), theme::zebra()].contains(got), "row {i} is plain: {got:06x}"),
    }
  }
}

// M1: a whisper or notification row carries its own one mark (its head), never a platform tag on top of it
#[test]
fn a_whisper_or_notification_row_wears_one_mark() {
  use crate::model::{inbox, whisper};
  let mut res = Res::new(1.0);
  let on = Opts { ts: false, tags: true, find: None, yt: ("", "") };
  let who =
    whisper::Who { via: whisper::Via::Heatsync, id: "1".into(), login: "amy".into(), name: "amy".into(), color: 0 };
  let w = whisper::Whisper {
    key: 1,
    ext: "".into(),
    ts: 1,
    out: false,
    who,
    text: "hi".into(),
    status: whisper::Status::Sent,
    refs: Box::default(),
  };
  let mut at = |m: &Message| layout_row(&mut res, "c", m, 0, 600, on).nick.start;
  assert_eq!(at(&whisper::message(&w, false, 0)), 0, "no mark at all: a heatsync-only line names no chat");
  let it = inbox::Item { at: 1, what: inbox::What::Mention, post: None, text: "x".into() };
  assert_eq!(at(&inbox::message(&it)), 0, "no mark at all");
}

// M1: a status line is the app's own words about what you just did ("added MeN to slot 12"). no platform said
// it and heatsync did not carry it, so it wears no mark: not [T] because the field's placeholder says twitch.
// a row a platform did say still wears its platform's, and a line sent through heatsync still wears [H]
#[test]
fn a_status_line_wears_no_mark_but_a_platform_row_and_a_heatsync_line_do() {
  let mut res = Res::new(1.0);
  let (on, off) = (
    Opts { ts: false, tags: true, find: None, yt: ("", "") },
    Opts { ts: false, tags: false, find: None, yt: ("", "") },
  );
  let width = |res: &mut Res, m: &Message, o: Opts| layout_row(res, "c", m, 0, 600, o).layout.width();
  let status = Message::status(1, "added MeN to slot 12");
  assert_eq!(width(&mut res, &status, on), width(&mut res, &status, off), "tags on or off, a status line is the same");
  // the same words said by twitch (a timeout, a notice) do wear [T], and [K] on kick
  for p in [Platform::Twitch, Platform::Kick] {
    let said = Message::system(1, p, "added MeN to slot 12");
    assert!(width(&mut res, &said, on) > width(&mut res, &said, off), "{p:?}: a platform's own row keeps its mark");
    assert_eq!(width(&mut res, &said, off), width(&mut res, &status, off), "same words, same row without the mark");
  }
  // a row of two or more legs of one send wears a logo per known chat even where platform tags are off, never [H]
  let mut sent = plain("a", "hi");
  sent.extra().multi = true;
  sent.extra().legs = [Platform::Twitch, Platform::Youtube].into();
  assert_eq!(layout_row(&mut res, "c", &sent, 0, 600, off).nick.start, "[Y]".len(), "twitch's logo, youtube's letter");
  assert_eq!(layout_row(&mut res, "c", &plain("a", "hi"), 0, 600, off).nick.start, 0, "one leg, no mark");
}

// M1: a feed post carries its own platform mark in its head (none for a heatsync-native post);
// the tab's platform tag never adds a [T] in front of it
#[test]
fn a_feed_post_wears_only_its_own_mark() {
  use crate::model::post;
  let mut res = Res::new(1.0);
  let on = Opts { ts: false, tags: true, find: None, yt: ("", "") };
  let mk = |platform: Option<&str>| {
    let mut v = serde_json::json!({"base36_id": "abc123", "content": "hi", "username": "amy", "user_id": 5});
    if let Some(p) = platform {
      v["platform"] = p.into();
    }
    post::message(&post::parse(&v).unwrap(), None, false)
  };
  let mut at = |m: &Message| layout_row(&mut res, "c", m, 0, 600, on).nick.start;
  // a post the site names "heatsync" (a heatsync-only post) wears no [H] either: its head is empty and so is the row's front
  for p in [None, Some("kick"), Some("twitch"), Some("heatsync")] {
    let m = mk(p);
    let head: usize = m.x.as_ref().unwrap().head.iter().map(|g| g.text.len()).sum();
    assert!(!m.x.as_ref().unwrap().head.iter().any(|g| g.text.contains('H')), "{p:?}: no [H] in the head");
    assert_eq!(at(&m), head, "{p:?}: nothing but the head's own marks before the name");
  }
}

#[test]
fn an_unban_lifts_the_ban_grey_but_not_a_delete() {
  let mut v = ChatView::new(10, "c".into());
  for (id, p) in [("a", Platform::Twitch), ("b", Platform::Twitch), ("k", Platform::Kick)] {
    let mut m = said("bob", "hi");
    (m.id, m.platform) = (id.into(), p);
    v.push(m);
  }
  v.clear_user(Platform::Twitch, "bob");
  v.clear_user(Platform::Kick, "bob");
  v.clear_msg("b");
  let grey = |v: &ChatView| v.msgs().map(|m| m.has(flag::CLEARED)).collect::<Vec<_>>();
  assert_eq!(grey(&v), [true, true, true]);
  v.lift_ban(Platform::Twitch, "bob");
  assert_eq!(grey(&v), [false, true, true], "the banned line is back; the deleted one and the kick one stay");
}

// the site's `.chat-notice` is weight 400: only the label of a filled row is bold. the desktop drew the
// whole sub line bold, with a third more ink than the same words in regular weight
#[test]
fn a_notice_row_is_regular_weight_like_the_sites() {
  use crate::model::message::Notice;
  use crate::ui::text::{Ink, Span};
  let body = "★ tico_xo subscribed at Tier 1. They've subscribed for 19 months!";
  let mut res = Res::new(1.0);
  let mut m = Message::system(1, Platform::Twitch, body);
  m.extra().notice = Notice::Sub;
  let mut v = ChatView::new(10, "c".into());
  v.zebra = false;
  v.resize(900);
  v.push(m);
  let area = Rect::new(0, 0, 900, 40);
  let mut c = Canvas::new(900, 40);
  v.draw(&mut c, &mut res, area, area);
  let navy = theme::fill_navy();
  let row = c.px.iter().filter(|p| **p != navy && **p != theme::bg()).count();
  // the same words, regular, on the same fill
  let l =
    res.text.layout(body, &[Span { range: 0..body.len(), ink: Ink(theme::label_navy()), bold: false }], &[], f32::MAX);
  let mut r = Canvas::new(900, 40);
  r.fill(r.bounds(), navy);
  let rb = r.bounds();
  res.text.draw(&l, &mut r, 4.0, 0.0, rb, |_, _| {});
  let plain = r.px.iter().filter(|p| **p != navy).count();
  assert!(row * 100 <= plain * 105, "ink {row} against {plain} regular: the line is bold");
}

// a whisper's words are cyan in the whispers tab, yours and theirs,
// as on the inline row; the names keep their own colours (green here), so any cyan on the row is the words
#[test]
fn a_whisper_rows_words_are_cyan_in_the_whispers_tab_both_ways() {
  use crate::model::whisper::{Status, Via, Whisper, Who};
  let who = Who { via: Via::Twitch, id: "1".into(), login: "bob".into(), name: "Bob".into(), color: theme::green() };
  let cyan = |out: bool| {
    let w = Whisper {
      key: 1,
      ext: "".into(),
      ts: 1,
      out,
      who: who.clone(),
      text: "hello there".into(),
      status: Status::Sent,
      refs: Box::default(),
    };
    let m = crate::model::whisper::message(&w, false, 0);
    assert_eq!(m.x.as_ref().map(|x| x.words), Some(theme::cyan()), "the row carries cyan words (out: {out})");
    let mut res = Res::new(1.0);
    let mut v = ChatView::new(10, "w".into());
    v.resize(400);
    v.push(m);
    let area = Rect::new(0, 0, 400, 40);
    let mut c = Canvas::new(400, 40);
    v.draw(&mut c, &mut res, area, area);
    // the glyphs' edges blend into the row, so count the pixels that read cyan: no red, green and blue high
    let ch = |p: u32, s: u32| (p >> s) & 0xff;
    c.px.iter().filter(|&&p| ch(p, 16) < 0x40 && ch(p, 8) > 0xc0 && ch(p, 0) > 0xc0).count()
  };
  for out in [false, true] {
    let n = cyan(out);
    assert!(n > 40, "the words draw cyan (out: {out}): {n} cyan pixels");
  }
}

// your own whisper row has a white left edge, never orange (orange is the [H] mark's alone), and its text
// starts where an incoming row's does
#[test]
fn an_outgoing_whisper_row_has_a_white_edge_and_aligns_with_an_incoming_one() {
  use crate::model::whisper::{Status, Via, Whisper, Who};
  let who = Who { via: Via::Twitch, id: "1".into(), login: "bob".into(), name: "Bob".into(), color: theme::green() };
  let row = |out: bool| {
    let w = Whisper {
      key: 1,
      ext: "".into(),
      ts: 1,
      out,
      who: who.clone(),
      text: "hello there".into(),
      status: Status::Sent,
      refs: Box::default(),
    };
    let mut res = Res::new(1.0);
    let mut v = ChatView::new(10, "w".into());
    v.resize(400);
    v.push(crate::model::whisper::message(&w, false, 0));
    let area = Rect::new(0, 0, 400, 40);
    let mut c = Canvas::new(400, 40);
    v.draw(&mut c, &mut res, area, area);
    c
  };
  let (out, inc) = (row(true), row(false));
  let edge = |c: &Canvas, ink: u32| (0..40usize).any(|y| (0..MARK_W as usize).all(|x| c.px[y * 400 + x] == ink));
  assert!(edge(&out, theme::fg()), "a white edge on your own whisper");
  assert!(!out.px.contains(&theme::HEATSYNC), "no orange anywhere on it");
  let first_ink = |c: &Canvas| {
    (MARK_W as usize..400usize)
      .find(|&x| (0..40usize).any(|y| ![theme::bg(), theme::zebra(), theme::fill_teal()].contains(&c.px[y * 400 + x])))
  };
  assert!(first_ink(&out).is_some(), "text is drawn past the edge column");
  assert_eq!(first_ink(&out), first_ink(&inc), "text starts where an incoming row's does");
}

// a whisper's arrow is drawn big (it was a hairline at the text size), and the row stays as tall as any other
#[test]
fn a_whisper_arrow_is_drawn_big_and_the_row_keeps_its_height() {
  use crate::model::whisper::{Status, Via, Whisper, Who};
  use parley::PositionedLayoutItem;
  let who = Who { via: Via::Twitch, id: "1".into(), login: "bob".into(), name: "Bob".into(), color: theme::green() };
  let w = Whisper {
    key: 1,
    ext: "".into(),
    ts: 1,
    out: false,
    who,
    text: "hi".into(),
    status: Status::Sent,
    refs: Box::default(),
  };
  let mut res = Res::new(1.0);
  let font = res.text.font_px;
  let row = lay(&mut res, &crate::model::whisper::message(&w, false, 0));
  let plain = lay(&mut res, &said("bob", "hi"));
  let sizes = |l: &TextLayout| -> Vec<(String, f32)> {
    l.lines()
      .flat_map(|ln| ln.items().collect::<Vec<_>>())
      .filter_map(|it| match it {
        PositionedLayoutItem::GlyphRun(g) => {
          let r = g.run();
          Some((r.text_range().len().to_string(), r.font_size()))
        }
        _ => None,
      })
      .collect()
  };
  let big = sizes(&row.layout).iter().filter(|(_, px)| *px > font).count();
  assert_eq!(big, 1, "one run, the arrow, is drawn bigger than the text: {:?}", sizes(&row.layout));
  assert!(sizes(&row.layout).iter().any(|(_, px)| (*px - font * crate::ui::text::Ink::BIG_K).abs() < 0.01));
  assert_eq!(
    row.layout.height(),
    plain.layout.height(),
    "the row is as tall as a plain one: {:?}",
    (row.layout.len(), plain.layout.len())
  );
}

// the rows wrap and fill short of the scrollbar's lane at the right edge, and the lane is kept whether or not the
// bar shows: a line wraps the same with one line above it or a hundred, so nothing rewraps when the list overflows
#[test]
fn rows_stop_short_of_the_scrollbar_lane_whether_or_not_it_shows() {
  let mut res = Res::new(1.0);
  res.look.zebra = true;
  let long = "word ".repeat(120);
  let shot = |res: &mut Res, n: usize| {
    let mut v = ChatView::new(200, "c".into());
    v.zebra = true;
    v.resize(400);
    for i in 0..n {
      v.push(plain(&format!("f{i}"), "filler"));
    }
    v.push(plain("long", &long));
    let area = Rect::new(0, 0, 400, 120);
    let mut c = Canvas::new(400, 120);
    v.draw(&mut c, res, area, area);
    (v.extent(120, 20), v.lay_w(res), c)
  };
  let (few, w_few, _) = shot(&mut res, 0);
  let (many, w_many, _) = shot(&mut res, 100);
  assert!(few.is_some_and(|(h, _)| h > 120), "the long line alone is taller than 120px at 394px: it wraps");
  assert!(many.is_some());
  assert_eq!((w_few, w_many), (394, 394), "the lane comes off the wrap width either way");
  // a stripe fills up to the lane and no further
  let mut v = ChatView::new(20, "c".into());
  v.zebra = true;
  v.resize(400);
  for i in 0..6 {
    v.push(plain(&format!("s{i}"), "short"));
  }
  let area = Rect::new(0, 0, 400, 120);
  let mut c = Canvas::new(400, 120);
  v.draw(&mut c, &mut res, area, area);
  let stripe = (0..120usize).find(|&y| c.px[y * 400 + 390] == theme::zebra()).expect("a striped row");
  assert_eq!(c.px[stripe * 400 + 393], theme::zebra());
  assert_eq!(c.px[stripe * 400 + 394], theme::bg());
  assert_eq!(c.px[stripe * 400 + 399], theme::bg());
  // a short list has nothing to scroll; a bottom-anchored one counts its offset from the top, a list from the top
  // counts it down
  let mut v = ChatView::new(200, "c".into());
  v.resize(400);
  assert_eq!(v.extent(100, 20), None);
  for i in 0..30 {
    v.push(plain(&format!("g{i}"), "x"));
  }
  v.draw(&mut Canvas::new(400, 100), &mut res, Rect::new(0, 0, 400, 100), Rect::new(0, 0, 400, 100));
  let (content, off) = v.extent(100, 20).unwrap();
  assert_eq!(off, content - 100, "following: the view is at the end");
  v.scroll_by(30, &mut res);
  assert_eq!(v.extent(100, 20).unwrap().1, content - 130);
  v.top = true;
  v.scroll_to_top(&mut res);
  assert_eq!(v.extent(100, 20).unwrap().1, 0);
}
