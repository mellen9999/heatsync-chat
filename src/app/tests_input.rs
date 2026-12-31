// the whole app, no window and no event loop: real network in over a channel, real layout + redraw
// into the canvas. run with HOME/XDG_CONFIG_HOME/XDG_CACHE_HOME pointed at an empty dir
// typing, menus and the live probe

use super::*;
use crate::cosmetics::id::PaintId;
use crate::model::message::Message;
use crate::model::message::flag;
use crate::net::Cmd;
use crate::net::Out;
use winit::keyboard::Key;
use winit::keyboard::NamedKey;

// the real paint's solid #ffb000 base (the [H] brand orange is #ff8700, so it never counts)
fn amber(c: &crate::ui::canvas::Canvas) -> usize {
  c.px.iter().filter(|p| (*p >> 16 & 255) > 200 && (165..=190).contains(&(*p >> 8 & 255)) && (*p & 255) < 60).count()
}

// twitch line from a chatter with a heatsync paint -> paint fetched -> stored -> looked up by the renderer -> amber pixels
#[test]
#[ignore]
fn live_app_paints_en_demo1() {
  let _ = rustls::crypto::ring::default_provider().install_default();
  let (tx, rx) = std::sync::mpsc::channel();
  let net = Net::spawn_out(Out::Pipe(tx));
  let mut app = App::new(net, vec!["nl_demo1 yt:@kr_exarrian".into()], false);
  app.dpi = std::env::var("HSC_PROBE_DPI").ok().and_then(|v| v.parse().ok()).unwrap_or(1.5);
  app.res.set_scale(app.scale());
  app.canvas.resize(420, 800);
  for t in &mut app.tabs {
    t.view.resize(420);
  }
  let id = PaintId::Twitch(10000003);
  let deadline = Instant::now() + Duration::from_secs(25);
  let (mut stored, mut line, mut sent) = (false, None::<(Box<str>, Message)>, false);
  let mut px = 0;
  while Instant::now() < deadline && !(sent && px > 30) {
    if let Ok(ev) = rx.recv_timeout(Duration::from_millis(250)) {
      if let NetEvent::Backfill(ch, evs) = &ev {
        let hit = evs.iter().rev().find_map(|e| match e {
          Chat::Msg(m) if PaintId::of_message(m).as_ref() == Some(&id) => Some(m.clone()),
          _ => None,
        });
        line = line.or(hit.map(|m| (ch.clone(), m)));
      }
      app.on_net(ev);
    }
    app.redraw();
    stored = stored || app.res.cosmetics.get(&id).is_some_and(|c| c.paint.is_some());
    // their paint is in: a fresh live line from them lands at the bottom of the tab
    if let (true, Some((ch, m)), false) = (stored, &line, sent) {
      let mut m = m.clone();
      m.id = "live-probe".into();
      m.flags &= !flag::HISTORY;
      app.on_net(NetEvent::Chat(ch.clone(), Chat::Msg(m)));
      sent = true;
      app.tabs[app.active].view.scroll_to_bottom();
    }
    app.redraw();
    px = amber(&app.canvas);
  }
  // heatsync says their paint changed: the refetch must not lose the look
  let frame = serde_json::json!({"type": "cosmetic:changed", "ids": [id.wire()]});
  app.on_net(NetEvent::CosmeticsChanged(crate::net::hs_ws::cosmetic_ids(&frame)));
  let again = Instant::now() + Duration::from_secs(4);
  while Instant::now() < again {
    if let Ok(ev) = rx.recv_timeout(Duration::from_millis(250)) {
      app.on_net(ev);
    }
    app.redraw();
  }
  app.tabs[app.active].view.scroll_to_bottom();
  app.redraw();
  let after = amber(&app.canvas);
  assert!(after > 30, "paint lost after cosmetic:changed (amber px {after})");
  // the old lines too: scroll the whole history past the viewport, a painted name shows somewhere
  let mut seen = 0;
  app.tabs[app.active].view.scroll_to_top(&mut app.res);
  for _ in 0..400 {
    app.redraw();
    seen = seen.max(app.tabs[app.active].view.animated_names());
    app.tabs[app.active].view.scroll_by(-400, &mut app.res);
  }
  assert!(seen > 0, "no painted en_demo1 line anywhere in the history");
  let n = app.tabs[app.active].view.len();
  eprintln!("rows {n} amber px {px} has paint: {:?}", app.res.cosmetics.get(&id).map(|c| c.paint.is_some()));
  if let Some(path) = std::env::var_os("HSC_DUMP") {
    let c = &app.canvas;
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(path, out);
  }
  assert!(stored, "en_demo1 paint never stored under {id:?}");
  assert!(sent, "no en_demo1 line came through the tab");
  let painted = app.tabs[app.active].view.animated_names();
  assert!(painted > 0 && px > 30, "paint stored but the renderer shows none (painted names {painted}, amber px {px})");
}

// hovering a stacked emote opens the whole stack, offline:
//   HSC_DUMP=$d/x.ppm cargo test -j2 --release headless_stack
#[test]
fn headless_stack_hover() {
  use crate::emotes::{Emote, Provider};
  use crate::images::decode::{Decoded, Frame};
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let (base, ice) = ("https://cdn.7tv.app/emote/a/1x.webp", "https://cdn.betterttv.net/emote/b/1x.webp");
  let e = |url: &str, zero_width| Emote { url: url.into(), w: 28, h: 28, zero_width, season: None, cw: 0 };
  app.res.emotes.set(
    None,
    Provider::SevenTv,
    [("Kappa".into(), e(base, false)), ("frozen0".into(), e(ice, true))].into(),
  );
  let mut m = Message::system(now_ms(), Platform::Twitch, "x");
  m.kind = crate::model::message::Kind::Chat;
  m.id = "1".into();
  m.login = "alice".into();
  m.nick = "alice".into();
  m.color = 0x00ff00;
  m.body = "so cold Kappa frozen0 brr".into();
  app.on_net(NetEvent::Chat(FLOOD_TAB.into(), Chat::Msg(m)));
  app.redraw();
  // a ring and a dot: the picture, not a flat square, so alignment shows
  let art = |w: u32, rgb: [u8; 3]| {
    let px: Vec<u8> = (0..w * w)
      .flat_map(|i| {
        let (x, y) = ((i % w) as i32 - w as i32 / 2, (i / w) as i32 - w as i32 / 2);
        let r2 = x * x + y * y;
        let on = r2 < (w as i32 / 2).pow(2) && (w as i32 > 14 || r2 > 4);
        if on { [rgb[0], rgb[1], rgb[2], 255] } else { [0, 0, 0, 0] }
      })
      .collect();
    Decoded { w, h: w, frames: vec![Frame { rgba: px.into(), delay_ms: 0 }] }
  };
  let area = app.chat_area();
  let spot = (area.x..area.right()).step_by(2).find_map(|x| {
    (area.y..area.bottom()).find_map(|y| {
      let res = &mut app.res;
      let h = app.tabs[app.active].view.emote_at(area, x, y, res)?;
      (&*h.name == "Kappa").then_some((x, y))
    })
  });
  app.pointer = spot.expect("the stack answers the pointer");
  app.tip_hover();
  let tip = app.tip.as_ref().expect("hovering the stack opens the popup");
  assert!(tip.is(
    "Kappa",
    base,
    &[crate::ui::chat_view::Layer {
      name: "frozen0".into(),
      url: ice.into(),
      scope: crate::emotes::block::Scope::Global
    }],
    &[]
  ));
  // the chat's own pictures are in, the big rungs still out: the popup is already up, on the chat copy
  app.redraw();
  while let Ok(c) = asked.try_recv() {
    let Cmd::Image(id, url, h) = c else { continue };
    if h & 0xffff > 32 {
      continue;
    }
    let img = if url.contains("betterttv") { art(16, [0, 255, 255]) } else { art(32, [255, 0, 0]) };
    app.on_net(NetEvent::Image(id, h, Ok(img)));
  }
  app.redraw();
  assert!(app.draw_tip().is_some(), "the popup opens on the chat copy, not after the big rung loads");
  // the chat's own pictures first, then the popup's big rungs
  // (the wanted height packs the max width above bit 16)
  let mut drawn = None;
  for _ in 0..4 {
    app.redraw();
    while let Ok(c) = asked.try_recv() {
      let Cmd::Image(id, url, h) = c else { continue };
      let n = ((h & 0xffff) / 32).max(1);
      let img = if url.contains("betterttv") { art(16 * n, [0, 255, 255]) } else { art(32 * n, [255, 0, 0]) };
      app.on_net(NetEvent::Image(id, h, Ok(img)));
    }
    drawn = app.draw_tip();
  }
  let r = drawn.expect("the popup paints once every piece is here");
  // both pieces show in the popup: the base's ring and the overlay's dot
  let has = |rgb| (r.y..r.bottom()).any(|y| (r.x..r.right()).any(|x| app.canvas.px[(y * 720 + x) as usize] == rgb));
  assert!(has(0xff0000) && has(0x00ffff), "base and overlay both in the popup");
  if let Some(path) = std::env::var_os("HSC_DUMP") {
    let c = &app.canvas;
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(path, out);
  }
}

// the press that lands on a stack takes the whole stack into the box, and a base with a pick still draws when
// the overlay after it means nothing here (seen in a live room):
//   cargo test -j2 --release headless_stack_click
#[test]
fn headless_stack_click() {
  use crate::emotes::{Emote, Provider};
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let (kappa, ice) = ("https://cdn.7tv.app/emote/a/1x.webp", "https://cdn.betterttv.net/emote/b/1x.webp");
  let (cream, waga) = ("https://cdn.7tv.app/emote/c/1x.webp", "https://cdn.7tv.app/emote/d/1x.webp");
  let e = |url: &str, zero_width| Emote { url: url.into(), w: 28, h: 28, zero_width, season: None, cw: 0 };
  app.res.emotes.set(
    None,
    Provider::SevenTv,
    [("Kappa".into(), e(kappa, false)), ("frozen0".into(), e(ice, true))].into(),
  );
  let say = |app: &mut App, id: &str, body: &str, picks: &[(&str, &str)]| {
    let mut m = Message::system(now_ms(), Platform::Twitch, "x");
    m.kind = crate::model::message::Kind::Chat;
    m.id = id.into();
    m.login = "alice".into();
    m.nick = "alice".into();
    m.body = body.into();
    m.extra().picks = picks.iter().map(|(n, u)| ((*n).into(), (*u).into(), false)).collect();
    app.on_net(NetEvent::Chat(FLOOD_TAB.into(), Chat::Msg(m)));
    app.redraw();
  };
  // under the pointer: the emote the press would take, by its name
  let press = |app: &mut App, name: &str| {
    let area = app.chat_area();
    let spot = (area.x..area.right()).step_by(2).find_map(|x| {
      (area.y..area.bottom()).find_map(|y| {
        let h = app.tabs[app.active].view.emote_at(area, x, y, &mut app.res)?;
        (&*h.name == name).then_some((x, y))
      })
    });
    app.pointer = spot.unwrap_or_else(|| panic!("{name} is drawn"));
    assert!(app.emote_press(false));
  };
  // a stack of two emotes: the box gets both words, in order
  say(&mut app, "1", "so cold Kappa frozen0 brr", &[]);
  press(&mut app, "Kappa");
  assert_eq!(app.line.text.trim_end(), "Kappa frozen0");
  assert!(app.line.chips.contains("frozen0"), "the overlay goes in as its picture too");
  // a base with a pick beside an overlay nothing answers: the base is drawn, and its click is the base alone
  app.line.text.clear();
  app.line.cursor = 0;
  say(&mut app, "2", "icecreamsogood waga0", &[("icecreamsogood", cream)]);
  press(&mut app, "icecreamsogood");
  assert_eq!(app.line.text.trim_end(), "icecreamsogood");
  // the overlay has a pick of its own (filed under its base name): the stack is both words, and the line
  // ships the overlay's picture under `waga`
  app.line.text.clear();
  app.line.cursor = 0;
  say(&mut app, "3", "cone waga0", &[("cone", cream), ("waga", waga)]);
  press(&mut app, "cone");
  assert_eq!(app.line.text.trim_end(), "cone waga0");
  assert_eq!(app.line.picks.get("waga").map(|r| &*r.url), Some(waga), "the overlay is waga's pick");
  // copy takes the same words
  let area = app.chat_area();
  let hit = (area.x..area.right())
    .step_by(2)
    .find_map(|x| {
      (area.y..area.bottom()).find_map(|y| {
        let h = app.tabs[app.active].view.emote_at(area, x, y, &mut app.res)?;
        (&*h.name == "cone").then_some(h)
      })
    })
    .expect("the stack is drawn");
  assert_eq!(super::emote::stack_words(&hit), "cone waga0");
}

// tab-completed emotes draw as pictures in the box, an overlay typed after one stacks on it, a hand-typed
// channel emote stays a word, and backspace takes a picture whole:
//   cargo test -j2 --release headless_input_chips
#[test]
fn headless_input_chips() {
  use crate::emotes::{Emote, Provider};
  use crate::images::decode::{Decoded, Frame};
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  let (base, ice) = ("https://cdn.7tv.app/emote/a/1x.webp", "https://cdn.betterttv.net/emote/b/1x.webp");
  let e = |url: &str, zero_width| Emote { url: url.into(), w: 28, h: 28, zero_width, season: None, cw: 0 };
  app.res.emotes.set(
    None,
    Provider::SevenTv,
    [("Kappa".into(), e(base, false)), ("frozen0".into(), e(ice, true))].into(),
  );
  let space = |app: &mut App| app.key_insert(Key::Named(NamedKey::Space), Some(" "));
  // typed by hand, a channel or global name stays a word
  app.line.insert("Kappa");
  space(&mut app);
  assert!(app.line.chip_ranges().is_empty());
  app.line.take();
  app.line.insert("hi Kap");
  app.tab_complete(false);
  assert_eq!(app.line.text, "hi Kappa ", "a pick comes with a space to keep typing");
  let tip = app.complete.as_ref().and_then(Complete::tip);
  // the first tab asks the catalogs too (ext): the tip says so until they answer
  assert_eq!(tip.as_deref(), Some("1/1 Kappa · global · 7tv users · searching…"));
  app.redraw();
  assert!(app.over_input, "the cycle's tooltip shows over the box");
  app.line.insert("frozen0");
  space(&mut app);
  assert_eq!(app.line.text, "hi Kappa frozen0 ", "the words sent are unchanged");
  assert_eq!(app.line.chip_ranges(), vec![3..8, 9..16]);
  let solid = |w: u32, rgb: [u8; 3]| {
    let px: Vec<u8> = (0..w * w).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
    Decoded { w, h: w, frames: vec![Frame { rgba: px.into(), delay_ms: 0 }] }
  };
  for _ in 0..3 {
    app.input_dirty = true;
    app.redraw();
    while let Ok(c) = asked.try_recv() {
      let Cmd::Image(id, url, h) = c else { continue };
      let img = if url.contains("betterttv") { solid(10, [0, 255, 255]) } else { solid(28, [255, 0, 0]) };
      app.on_net(NetEvent::Image(id, h & 0xffff, Ok(img)));
    }
  }
  let r = app.input_area();
  let [logo, plus] = app.button_rects();
  let count = |app: &App, rgb| {
    (r.y..r.bottom())
      .map(|y| {
        (r.x..r.right())
          .filter(|&x| !logo.contains(x, y) && !plus.contains(x, y) && app.canvas.px[(y * 720 + x) as usize] == rgb)
          .count()
      })
      .sum::<usize>()
  };
  // the base's square with the overlay's smaller square on it: one stack, not two pictures
  assert!(count(&app, 0xff0000) > 28 * 20, "the base is drawn in the box");
  assert_eq!(count(&app, 0x00ffff), 100, "the overlay sits on the base");
  if let Some(path) = std::env::var_os("HSC_DUMP") {
    let c = &app.canvas;
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(path, out);
  }
  // a click puts the cursor there: before the first letter, past the end, on a picture's near side
  let hit = app.input_hit.as_ref().expect("the box remembers where its text is");
  let mid = r.y + r.h / 2;
  assert_eq!(hit.byte_at(r.x, mid), 0);
  assert_eq!(hit.byte_at(r.x + 400, mid), app.line.text.len());
  let red = (r.x..r.right()).find(|&x| app.canvas.px[(mid * 720 + x) as usize] == 0xff0000).expect("the base");
  assert_eq!(hit.byte_at(red + 1, mid), 3, "left half of the picture: before it");
  assert_eq!(hit.byte_at(red + 26, mid), 16, "right half: after the whole stack");
  // the trailing space, then the overlay whole, then the base whole
  for want in ["hi Kappa frozen0", "hi Kappa ", "hi Kappa", "hi "] {
    app.key_insert(Key::Named(NamedKey::Backspace), None);
    assert_eq!(app.line.text, want);
  }
  // vi: esc, hh lands on the whole stack (drawn as one reversed block), x takes it whole
  app.set.vi = true;
  app.mode = Mode::Insert;
  app.line.insert("Kappa frozen0 yo");
  app.key_insert(Key::Named(NamedKey::Escape), None);
  assert_eq!(app.mode, Mode::Normal);
  for _ in 0..3 {
    app.key_normal(Key::Character("h"));
  }
  assert_eq!(app.line.cursor, 3, "on the stack, not inside it");
  app.key_normal(Key::Character("x"));
  assert_eq!(app.line.text, "hi  yo");
}

// the line menu like the ext's, and private notes end to end (own HOME: it writes the notes file)
//   cargo test -j2 --release headless_line_menu
#[test]
fn headless_line_menu() {
  use crate::app::pop::Act;
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(chat);
  let mut m = Message::system(now_ms(), Platform::Twitch, "x");
  m.kind = crate::model::message::Kind::Chat;
  m.id = "1".into();
  m.login = "bob".into();
  m.nick = "Bob".into();
  m.color = 0x00ff00;
  m.body = "hello\tthere".into();
  app.on_chat("fo_one", Chat::Msg(m));
  app.redraw();
  let labels = |app: &App| app.pop().map(|p| p.menu.items.iter().map(|r| r.1.clone()).collect::<Vec<_>>());
  let open = |app: &mut App| {
    app.tabs[app.active].view.select_start(&mut app.res, 300);
    app.open_line_menu((10, 10));
    labels(app).expect("a menu")
  };
  let rows = open(&mut app);
  for want in ["copy name", "copy message", "copy \u{2192} input", "hide in tab", "add note", "filter to Bob"] {
    assert!(rows.contains(&want.to_owned()), "{want} in {rows:?}");
  }
  // copy link sits right after copy message, and is the line's public log permalink
  let at = |l: &str| rows.iter().position(|r| r == l);
  assert_eq!(at("copy link"), at("copy message").map(|i| i + 1), "{rows:?}");
  let sel = app.tabs[app.active].view.selected().cloned().unwrap();
  let day = crate::model::logs::permalink(Platform::Twitch, "fo_one", "1", sel.ts).unwrap();
  assert_eq!(app.link_of(&sel).as_deref(), Some(day.as_str()));
  assert!(day.starts_with("https://heatsync.org/search/logs/twitch/fo_one/") && day.ends_with("?m=1"));
  // copy → input: the words, flat, a space after
  app.act(Act::Quote, None, None);
  assert_eq!(app.line.text, "hello there ");
  app.line.take();
  // /note: set, show, edit text comes back into the box, delete
  app.note_cmd(crate::model::notes::command("/note BOB likes cats").unwrap());
  assert_eq!(app.notes.text(Platform::Twitch, "bob"), "likes cats");
  assert!(open(&mut app).contains(&"edit note".to_owned()));
  app.act(Act::Note, app.pop().and_then(|p| p.subject.clone()), None);
  assert_eq!(app.line.text, "/note bob likes cats");
  app.line.take();
  app.note_cmd(crate::model::notes::command("/note bob").unwrap());
  assert_eq!(app.notes.text(Platform::Twitch, "bob"), "");
  // /delnote drops it too, and a second one finds nothing
  app.note_cmd(crate::model::notes::command("/note BOB again").unwrap());
  app.note_cmd(crate::model::notes::command("/delnote @bob").unwrap());
  assert_eq!(app.notes.text(Platform::Twitch, "bob"), "");
  // hide in tab flips the row
  let who = app.pop().and_then(|p| p.subject.clone());
  app.act(Act::HideInTab(true), who, None);
  assert!(app.tabs[app.active].view.hidden_user("bob"));
  // filter to opens the search on @bob, applied
  app.find_for("Bob");
  assert!(app.find.on && app.prompt.as_ref().is_some_and(|l| l.text == "@bob"));
}

// vi has two modes: normal edits the box, and once a line is picked r/m/c act on it; space leads chat
// commands:
//   cargo test -j2 --release headless_vi_normal
#[test]
fn headless_vi_normal() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  app.set.vi = true;
  app.mode = Mode::Normal;
  let mut m = Message::system(now_ms(), Platform::Twitch, "x");
  m.kind = crate::model::message::Kind::Chat;
  (m.id, m.login, m.nick, m.color, m.body) = ("1".into(), "alice".into(), "alice".into(), 0x00ff00, "yo".into());
  app.on_net(NetEvent::Chat(FLOOD_TAB.into(), Chat::Msg(m)));
  app.redraw();
  let k = |app: &mut App, c: &'static str| app.key_normal(Key::Character(c));
  // nothing picked: r is vim's replace
  app.line.insert("hey");
  Vi::settle(&mut app.line);
  k(&mut app, "r");
  k(&mut app, "a");
  assert_eq!(app.line.text, "hea");
  assert!(app.reply.is_none());
  // a picked line takes r: reply to it, typing
  k(&mut app, "v");
  assert!(app.selecting());
  assert_eq!(app.mode_line().0.first().map(|s| s.0), Some("-- select --"), "short: the box holds text");
  k(&mut app, "r");
  assert_eq!(app.reply.as_ref().map(|r| &*r.nick), Some("alice"));
  assert_eq!(app.mode, Mode::Insert);
  // esc: back to normal (never a third mode), again: let go of the line, again: the reply goes
  app.key_insert(Key::Named(NamedKey::Escape), None);
  assert_eq!(app.mode, Mode::Normal);
  app.key_normal(Key::Named(NamedKey::Escape));
  assert!(!app.selecting() && app.reply.is_some());
  app.key_normal(Key::Named(NamedKey::Escape));
  assert!(app.reply.is_none());
  assert_eq!(app.mode, Mode::Normal);
  // space then x hides the pin, not a char; the leader shows while armed
  app.key_normal(Key::Named(NamedKey::Space));
  assert_eq!(app.mode_line().1, "space");
  k(&mut app, "x");
  assert_eq!(app.line.text, "hea");
  assert_eq!(app.mode_line().1, "");
  k(&mut app, "x");
  assert_eq!(app.line.text.len(), 2, "without space, x deletes a char");
}

// `:ka` lists emotes, `@` people, a lone `/b` commands; arrows move, enter picks into the tab cycle,
// esc shuts the list until the text moves:
//   cargo test -j2 --release headless_suggest
#[test]
fn headless_suggest() {
  use crate::emotes::{Emote, Provider};
  use crate::model::suggest::Kind as S;
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.set.colon_list = crate::model::settings::ColonList::Emotes;
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  let e = |url: &str| Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  let set = [
    ("Kappa".into(), e("https://cdn.7tv.app/emote/a/1x.webp")),
    ("KappaPride".into(), e("https://cdn.7tv.app/emote/b/1x.webp")),
  ];
  app.res.emotes.set(None, Provider::SevenTv, set.into());
  let mut m = Message::system(now_ms(), Platform::Twitch, "x");
  m.kind = crate::model::message::Kind::Chat;
  (m.id, m.login, m.nick, m.color, m.body) = ("1".into(), "alice".into(), "alice".into(), 0x00ff00, "yo".into());
  app.on_net(NetEvent::Chat(FLOOD_TAB.into(), Chat::Msg(m)));
  let key = |app: &mut App, k: NamedKey| app.key_insert(Key::Named(k), None);
  let open = |app: &mut App| {
    app.input_dirty = true;
    app.redraw();
    app
      .sug
      .list
      .as_ref()
      .map(|s| (s.kind, s.items.iter().filter(|p| p.code.is_none()).map(|p| p.name.to_string()).collect::<Vec<_>>()))
  };
  app.line.insert("so :ka");
  assert_eq!(open(&mut app), Some((S::Emote, vec!["Kappa".into(), "KappaPride".into()])));
  assert!(app.over_input && !app.sug.rows.is_empty(), "the list is on screen");
  // the pointer over the second row reverses it (the first, picked by keys, goes back to plain)
  let white_in = |app: &App, r: Rect| {
    let c = &app.canvas;
    (r.y..r.bottom())
      .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
      .filter(|&(x, y)| c.px[(y * c.w + x) as usize] == 0xffffff)
      .count()
  };
  let (first, second) = (app.sug.rows[0].1, app.sug.rows[1].1);
  assert!(white_in(&app, first) > white_in(&app, second) + 100, "the keyboard's pick is the reversed row");
  app.pointer = (second.x + 40, second.y + second.h / 2);
  app.suggest_hover();
  open(&mut app);
  assert!(white_in(&app, second) > white_in(&app, first) + 100, "the row under the pointer takes the reverse");
  key(&mut app, NamedKey::ArrowDown);
  assert_eq!(app.sug.hot, None, "a key takes the pick back");
  key(&mut app, NamedKey::ArrowUp);
  key(&mut app, NamedKey::ArrowDown);
  key(&mut app, NamedKey::Enter);
  assert_eq!(app.line.text, "so KappaPride ");
  assert_eq!(app.line.chip_ranges(), vec![3..13]);
  // the list carries on as the tab cycle
  key(&mut app, NamedKey::Tab);
  assert!(app.line.chip_ranges().is_empty() && app.line.text.starts_with("so "), "next comes the emoji: text, no chip");
  app.tab_complete(true);
  app.tab_complete(true);
  assert_eq!(app.line.text, "so Kappa ");
  assert_eq!(app.line.chip_ranges(), vec![3..8]);
  app.line.take();
  app.complete = None;
  // shift-tab on the open list goes backwards: from the top it wraps to the last row
  app.line.insert("so :ka");
  let last = open(&mut app).and_then(|_| app.sug.list.as_ref()?.items.last().map(|p| p.name.to_string())).unwrap();
  app.mods = winit::keyboard::ModifiersState::SHIFT;
  key(&mut app, NamedKey::Tab);
  app.mods = winit::keyboard::ModifiersState::empty();
  assert!(app.line.text.starts_with("so ") && !app.line.text.starts_with("so Kappa "), "{}", app.line.text);
  assert_eq!(app.complete.as_ref().map(|c| c.at), app.complete.as_ref().map(|c| c.matches.len() - 1), "{last}");
  app.line.take();
  app.complete = None;
  app.line.insert("hi @al");
  assert_eq!(open(&mut app).map(|o| o.0), Some(S::People));
  key(&mut app, NamedKey::Tab);
  assert_eq!(app.line.text, "hi @alice ");
  app.line.take();
  app.complete = None;
  app.line.insert("/ba");
  let cmds = open(&mut app).expect("a lone /word lists commands");
  assert!(cmds.0 == S::Command && cmds.1.contains(&"/ban".to_string()));
  if let Some(path) = std::env::var_os("HSC_DUMP") {
    let c = &app.canvas;
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(path, out);
  }
  key(&mut app, NamedKey::Escape);
  assert_eq!(open(&mut app), None, "esc shuts it");
  assert_eq!(app.line.text, "/ba");
  app.line.insert("n");
  assert!(open(&mut app).is_some(), "typing opens it again");
}

// past 500 characters (twitch) the box draws the rest red, like the ext; at the limit nothing is red
#[test]
fn words_past_the_limit_draw_red() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let red = |app: &App| app.text_inked(crate::ui::theme::red());
  // as typed: the cursor at the end, so the end is in view
  let typed = |app: &mut App, t: String| {
    app.line.set_text(t);
    app.line.cursor = app.line.text.len();
    app.input_dirty = true;
    app.redraw();
  };
  typed(&mut app, "wörd ".repeat(100));
  assert_eq!(red(&app), 0, "500 fits");
  typed(&mut app, format!("{}{}", "wörd ".repeat(100), "wwwwwwwwww"));
  assert!(red(&app) > 20, "the 10 past it are red");
}

// near the cap the box shows n/limit at its right end, like the ext: quiet until the last tenth, yellow
// there, red past it; the line keeps clear of it; youtube's tighter cap counts on a tab that sends there
#[test]
fn the_counter_wakes_near_the_cap_yellow_then_red() {
  use crate::ui::theme::{red, yellow};
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "kick:x_q yt:@kr_exarrian".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let first = app.tabs.iter().position(|t| t.name.as_ref() == "fo_one").unwrap();
  app.active = first;
  let typed = |app: &mut App, t: String| {
    app.line.set_text(t);
    app.line.cursor = app.line.text.len();
    app.input_dirty = true;
    app.redraw();
  };
  // only the strip right of the text counts: the first row, left of the buttons
  let strip = |app: &App| {
    let r = app.input_area();
    let line = app.res.text.line_px as i32;
    Rect::new(r.right() - line * 3 - 70, r.y, 70, line)
  };
  let inked = |app: &App, ink: u32| {
    let s = strip(app);
    (s.y..s.bottom())
      .flat_map(|y| (s.x..s.right()).map(move |x| (x, y)))
      .filter(|&(x, y)| crate::ui::canvas::Canvas::shade(app.canvas.px[(y * app.canvas.w + x) as usize], ink))
      .count()
  };
  typed(&mut app, "a".repeat(100));
  assert_eq!((inked(&app, yellow()), inked(&app, red())), (0, 0), "far from the cap: nothing");
  typed(&mut app, "a ".repeat(225));
  assert_eq!((inked(&app, yellow()), inked(&app, red())), (0, 0), "nine tenths exactly is quiet");
  typed(&mut app, "a".repeat(460));
  assert!(inked(&app, yellow()) > 20 && inked(&app, red()) == 0, "close to the cap: yellow");
  crate::bench::dump(&app.canvas);
  typed(&mut app, "a".repeat(501));
  assert!(inked(&app, red()) > 20, "past the cap: red");
  // characters, not bytes: 300 euro signs are 900 bytes and nowhere near the cap. (not emoji: a colour-emoji
  // font draws its own yellow, which the counter's yellow would be mistaken for)
  typed(&mut app, "€".repeat(300));
  assert_eq!((inked(&app, yellow()), inked(&app, red())), (0, 0));
  // a merged tab that sends to youtube too counts against its 200
  let merged = app.tabs.iter().position(|t| t.name.as_ref() != "fo_one" && !t.sources.is_empty()).unwrap();
  app.active = merged;
  assert!(app.toggle_send(crate::model::message::Platform::Youtube), "youtube switched on beside kick");
  typed(&mut app, "a".repeat(190));
  assert!(inked(&app, yellow()) > 20, "190 of youtube's 200");
  // the path prompt and an empty box are no place for it
  typed(&mut app, String::new());
  assert_eq!(inked(&app, yellow()), 0);
}

// one word longer than the box wraps inside itself, so its end (and the red past the limit) is on screen
#[test]
fn one_long_word_wraps_and_its_end_shows() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.line.set_text("a".repeat(600));
  app.line.cursor = app.line.text.len();
  app.input_dirty = true;
  app.redraw();
  crate::bench::dump(&app.canvas);
  assert!(app.text_inked(crate::ui::theme::red()) > 0, "the tail past 500 is in view");
}

// an overlay typed after a lone emoji stacks on it in the box too (🏙 fog0), like a chat line:
//   HSC_DUMP=$d/x.ppm cargo test -j2 --release an_overlay_typed_after_an_emoji
#[test]
fn an_overlay_typed_after_an_emoji_stacks_on_it_in_the_box() {
  use crate::emotes::{Emote, Provider};
  use crate::images::decode::{Decoded, Frame};
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let fog = "https://cdn.7tv.app/emote/f/1x.webp";
  let e = Emote { url: fog.into(), w: 28, h: 28, zero_width: true, season: None, cw: 0 };
  app.res.emotes.set(None, Provider::SevenTv, [("fog0".into(), e)].into());
  for t in ["🏙 ", "fog0 "] {
    app.line.insert(t);
    app.chip_spaced();
  }
  assert!(app.line.chips.contains("fog0"), "the overlay turns into its emote");
  let chips = app.input_chips();
  assert_eq!(chips.len(), 1);
  assert_eq!(chips[0].range, 0.."🏙 fog0".len(), "one stack from the emoji");
  assert_eq!(chips[0].glyph.as_deref(), Some("🏙"));
  // a translucent band, so the emoji under it shows through
  for _ in 0..3 {
    app.input_dirty = true;
    app.redraw();
    while let Ok(c) = asked.try_recv() {
      let Cmd::Image(id, _, h) = c else { continue };
      let px: Vec<u8> = (0..28 * 28).flat_map(|i| if (i / 28) % 7 < 2 { [0, 255, 255, 160] } else { [0; 4] }).collect();
      let img = Decoded { w: 28, h: 28, frames: vec![Frame { rgba: px.into(), delay_ms: 0 }] };
      app.on_net(NetEvent::Image(id, h, Ok(img)));
    }
  }
  crate::bench::dump(&app.canvas);
  assert!(app.canvas.inked(0x00ffff) > 0, "the overlay is drawn");
  // plain words never stack on an emoji
  app.line.set_text("🏙 what ".into());
  app.line.cursor = app.line.text.len();
  app.chip_spaced();
  assert!(!app.line.chips.contains("what"));
}

// an emoji and a 0 typed after an emote or a lone emoji sits on it in the box (🔥 🌐0), and the line stays as typed
#[test]
fn an_emoji_with_a_0_typed_after_an_emoji_or_emote_stacks_in_the_box() {
  use crate::emotes::{Emote, Provider};
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let base =
    Emote { url: "https://cdn.7tv.app/emote/b/1x.webp".into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(None, Provider::SevenTv, [("Base".into(), base)].into());
  for t in ["🔥 ", "🌐0 "] {
    app.line.insert(t);
    app.chip_spaced();
  }
  let chips = app.input_chips();
  assert_eq!(chips.len(), 1);
  assert_eq!(chips[0].range, 0.."🔥 🌐0".len(), "one stack from the emoji");
  assert_eq!((chips[0].glyph.as_deref(), chips[0].layers.len()), (Some("🔥"), 0));
  assert_eq!(chips[0].over.iter().map(|o| o.1.as_ref()).collect::<Vec<_>>(), ["🌐"]);
  assert_eq!(chips[0].w, chips[0].h, "an emoji square");
  assert_eq!(app.line.text, "🔥 🌐0 ", "what is sent is what was typed");
  for _ in 0..2 {
    app.input_dirty = true;
    app.redraw();
  }
  // on an emote, with a word between: no stack
  app.line.set_text("Base ".into());
  app.line.cursor = app.line.text.len();
  app.line.chips.insert("Base".into());
  app.line.insert("🌐0 ");
  let chips = app.input_chips();
  assert_eq!((chips.len(), chips[0].layers.len(), chips[0].over.len()), (1, 1, 1));
  assert_eq!(chips[0].range, 0.."Base 🌐0".len());
  assert!(chips[0].w >= chips[0].h, "the slot holds the emoji");
  app.line.set_text("Base hi 🌐0 ".into());
  app.line.cursor = app.line.text.len();
  assert!(app.input_chips().iter().all(|c| c.over.is_empty()), "a word between: just the emoji");
  app.line.set_text("🌐0 ".into());
  app.line.cursor = app.line.text.len();
  let chips = app.input_chips();
  assert_eq!((chips.len(), chips[0].glyph.as_deref(), chips[0].over.len()), (1, Some("🌐"), 0), "alone: the emoji");
  // a 🌐0 with nothing under it is a base like any lone emoji: the next 🔥0 sits on it, with the 🌐 under
  app.line.set_text("🌐0 🔥0 ".into());
  app.line.cursor = app.line.text.len();
  let chips = app.input_chips();
  assert_eq!(chips.len(), 1);
  assert_eq!((chips[0].glyph.as_deref(), chips[0].range.clone()), (Some("🌐"), 0.."🌐0 🔥0".len()));
  assert_eq!(chips[0].over.iter().map(|o| o.1.as_ref()).collect::<Vec<_>>(), ["🔥"]);
  assert_eq!(app.line.text, "🌐0 🔥0 ", "what is sent is what was typed");
}

// "/lclear" typed in full runs on the first Enter; the open list does not take it as a pick first
#[test]
fn a_whole_command_that_needs_nothing_runs_on_the_first_enter() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.line.set_text("/lclear".into());
  app.line.cursor = app.line.text.len();
  app.sync_suggest();
  assert!(app.sug.list.is_some());
  app.key_insert(Key::Named(NamedKey::Enter), None);
  assert!(app.sug.list.is_none() && app.line.text.is_empty(), "ran: {:?}", app.line.text);
  // one that wants an argument still fills in on Enter and waits
  app.line.set_text("/op".into());
  app.line.cursor = app.line.text.len();
  app.sync_suggest();
  app.key_insert(Key::Named(NamedKey::Enter), None);
  assert_eq!(app.line.text, "/op ");
}

// "/vi" is a command and the start of "/vip": typed whole it leads the list, so the first Enter flips vi mode
// instead of filling in "/vip "
#[test]
fn a_command_that_starts_longer_ones_still_runs_on_enter() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let was = app.set.vi;
  app.line.set_text("/vi".into());
  app.line.cursor = app.line.text.len();
  app.sync_suggest();
  app.key_insert(Key::Named(NamedKey::Enter), None);
  assert!(app.line.text.is_empty(), "ran: {:?}", app.line.text);
  assert_ne!(app.set.vi, was);
}

// the thread, mentions and whispers hints are lists of keys: at a narrow window they drop a group and stay on
// one line, as the bar's own hint does, instead of wrapping onto a second, mostly empty one
#[test]
fn the_thread_mentions_and_whisper_hints_stay_on_one_line_at_420() {
  use crate::model::message::{Kind as MsgKind, Message};
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(420, 700);
  for t in &mut app.tabs {
    t.view.resize(420);
  }
  let height = |app: &mut App| {
    app.input_dirty = true;
    app.redraw();
    app.input_h
  };
  let one = height(&mut app);
  assert!(one > 0);
  for kind in [Kind::Mentions, Kind::Whispers] {
    let i = app.tab_of(kind).unwrap();
    app.select(i);
    assert_eq!(height(&mut app), one, "{kind:?}: {}", app.hint());
  }
  // a whisper to someone puts "type to dm …" in front of the keys
  let w = crate::model::whisper::parse_dm(
    &serde_json::json!({"id": 1, "from_user_id": 101, "from_display_name": "somebody", "content": "hi"}),
    None,
  )
  .unwrap();
  app.on_whispers(vec![w], false);
  assert_eq!(height(&mut app), one, "whispers to someone: {}", app.hint());
  // a thread
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(i);
  for (id, parent) in [("a", ""), ("b", "a")] {
    let mut m = Message::system(crate::util::time::now_ms(), Platform::Twitch, "words");
    (m.kind, m.id, m.login, m.nick) = (MsgKind::Chat, id.into(), "zed".into(), "zed".into());
    m.extra().parent = parent.into();
    app.on_chat("fo_one", Chat::Msg(m));
  }
  app.select_start();
  app.chain_key();
  assert!(app.chain_shown(), "the thread is open");
  assert_eq!(height(&mut app), one, "thread: {}", app.hint());
}

// the box grows as you type: a long line wraps onto more lines (up to four, then it scrolls inside), and goes back to
// one after it is sent or cleared. the idle box stays one line
#[test]
fn the_box_grows_to_four_lines_as_you_type_and_shrinks_back() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(420, 700);
  for t in &mut app.tabs {
    t.view.resize(420);
  }
  let height = |app: &mut App| {
    app.input_dirty = true;
    app.redraw();
    app.input_h
  };
  let line = app.res.text.line_px as i32;
  let one = height(&mut app);
  assert!(one >= line && one < 2 * line, "idle: one line ({one} for a {line}px line)");
  let words = |n: usize| "word ".repeat(n).trim_end().to_owned();
  app.line.set_text(words(40));
  let two_plus = height(&mut app);
  assert!(two_plus >= 2 * line, "a long line wraps and the box grows ({two_plus})");
  app.line.set_text(words(400));
  let capped = height(&mut app);
  assert!((4 * line..5 * line).contains(&capped), "four lines at most, then it scrolls ({capped} for {line}px lines)");
  app.line.set_text(String::new());
  assert_eq!(height(&mut app), one, "back to one line once it is sent or cleared");
}

// the tab form with focus on one of its buttons: text keys, paste and ime have no field to land in
fn on_button() -> App {
  let mut app = App::new(Net::tap().0, vec!["fo_one".into()], false);
  app.resized(700, 300);
  app.redraw();
  let mut f = crate::model::chan::Form::new(None, &crate::model::chan::Spec::default());
  use crate::model::chan::{Ctl, CtlItem, CtlRow, Stop};
  f.ctls =
    vec![CtlRow { label: "mute".into(), items: vec![CtlItem { ctl: Ctl::Mute, text: "off".into(), on: false }] }];
  f.go(Stop::Ctl(0));
  app.form = Some(f);
  app
}

#[test]
fn editing_keys_on_a_form_button_change_nothing_and_do_not_panic() {
  let mut app = on_button();
  for key in [
    Key::Named(NamedKey::Backspace),
    Key::Named(NamedKey::Delete),
    Key::Named(NamedKey::ArrowLeft),
    Key::Named(NamedKey::ArrowRight),
    Key::Named(NamedKey::Home),
    Key::Named(NamedKey::End),
  ] {
    app.on_key(key, None);
  }
  app.mods = winit::keyboard::ModifiersState::CONTROL;
  for c in ["a", "e", "u", "w", "k", "v"] {
    app.on_key(Key::Character(c), Some(c));
  }
  let f = app.form.as_ref().expect("form stays open");
  assert_eq!(f.at(), crate::model::chan::Stop::Ctl(0));
  assert!(f.fields.iter().all(|l| l.text.is_empty()));
}

#[test]
fn paste_and_ime_on_a_form_button_land_nowhere_and_do_not_panic() {
  let mut app = on_button();
  app.on_pasted(false, Ok(crate::util::clip::Paste::Text("fo_one".into())));
  app.on_ime(winit::event::Ime::Commit("fo_one".into()));
  let f = app.form.as_ref().expect("form stays open");
  assert!(f.fields.iter().all(|l| l.text.is_empty()));
}

// a box with the room the shared overlay table runs over (ui/text.rs): `pic`, `pic2` and a zero-width `lift0`
fn overlay_box() -> App {
  use crate::emotes::{Emote, Provider};
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  let e = |u: &str, zero_width| Emote { url: u.into(), w: 28, h: 28, zero_width, season: None, cw: 0 };
  let set = [
    ("pic", e("https://cdn.7tv.app/emote/pic/1x.webp", false)),
    ("pic2", e("https://cdn.7tv.app/emote/pic/1x.webp", false)),
    ("lift0", e("https://cdn.7tv.app/emote/lift/1x.webp", true)),
  ];
  app.res.emotes.set(None, Provider::SevenTv, set.into_iter().map(|(n, x)| (n.into(), x)).collect());
  app
}

// the stacks the box draws for what is typed, as the shared table words them (an emoji on its own is a box too, as
// tall as an emote, but it is no stack: the tests of an emote's box say that one)
fn box_shapes(app: &mut App) -> Vec<(Option<String>, usize, Vec<String>)> {
  let chips = app.input_chips();
  chips
    .iter()
    .filter(|c| c.glyph.as_deref() != app.line.text.get(c.range.clone()) || !c.over.is_empty() || !c.layers.is_empty())
    .map(|c| (c.glyph.as_deref().map(str::to_owned), c.layers.len(), c.over.iter().map(|o| o.1.to_string()).collect()))
    .collect()
}

// the box draws what the chat line will (the same table the row's test runs), once the word is finished
#[test]
fn the_box_draws_the_shared_overlay_table() {
  for (body, want) in crate::ui::text::overlay_cases::CASES {
    let mut app = overlay_box();
    // an emote is a picture in the box once it is one of yours or a pick (a typed room name stays a word)
    for w in body.split(' ').filter(|w| ["pic", "pic2", "pic20", "lift0"].contains(w)) {
      app.line.chips.insert(w.into());
    }
    app.line.set_text(format!("{body} "));
    app.line.cursor = app.line.text.len();
    assert_eq!(box_shapes(&mut app), shapes(want), "{body:?}");
    assert_eq!(app.line.text, format!("{body} "), "what is sent is what was typed");
  }
}

fn shapes(want: &[crate::ui::text::overlay_cases::Shape]) -> Vec<(Option<String>, usize, Vec<String>)> {
  want.iter().map(|(g, n, o)| (g.map(str::to_owned), *n, o.iter().map(|e| e.to_string()).collect())).collect()
}

// tab on an emote overlay word ends it as a space would: the same stack, the caret past it, one space added (the
// base before it is a picture of yours here, a chip; the word itself is only typed). an emoji with a 0 is drawn
// as soon as it is typed, so tab on it changes nothing
#[test]
fn tab_on_a_typed_overlay_stacks_it_as_a_space_would() {
  for (body, want) in crate::ui::text::overlay_cases::CASES {
    let (head, last) = body.rsplit_once(' ').unwrap_or(("", body));
    // the cases whose last word is an overlay on what comes before
    let overlay = last.ends_with('0') && !head.is_empty() && !want.is_empty() && !last.ends_with("00");
    if !overlay || body.contains("w!") {
      continue;
    }
    let mut app = overlay_box();
    for w in head.split(' ').filter(|w| ["pic", "pic2", "pic20", "lift0"].contains(w)) {
      app.line.chips.insert(w.into());
    }
    app.line.set_text((*body).into());
    app.line.cursor = app.line.text.len();
    let emoji = crate::ui::text::emoji_overlay(last).is_some();
    if emoji {
      assert_eq!(box_shapes(&mut app), shapes(want), "{body:?}: drawn as typed");
    } else {
      assert_ne!(box_shapes(&mut app), shapes(want), "{body:?}: held while typed");
    }
    app.on_key(Key::Named(NamedKey::Tab), None);
    assert_eq!(app.line.text, if emoji { (*body).to_owned() } else { format!("{body} ") }, "{body:?}");
    assert_eq!(app.line.cursor, app.line.text.len(), "{body:?}: the caret stays at the end");
    assert!(app.complete.is_none(), "{body:?}: no completion started");
    assert_eq!(box_shapes(&mut app), shapes(want), "{body:?}: the stack");
  }
}

// the caret on the end of a drawn `🔥 🌐0`: tab and shift+tab leave it exactly as it is, and the box keeps the keys
#[test]
fn tab_on_a_drawn_emoji_overlay_changes_nothing() {
  let mut app = overlay_box();
  app.line.set_text("🔥 🌐0".into());
  app.line.cursor = app.line.text.len();
  let before = box_shapes(&mut app);
  assert_eq!(before, [(Some("🔥".into()), 0, vec!["🌐".into()])]);
  for shift in [false, true] {
    app.mods = if shift { winit::keyboard::ModifiersState::SHIFT } else { winit::keyboard::ModifiersState::empty() };
    app.on_key(Key::Named(NamedKey::Tab), None);
    app.mods = winit::keyboard::ModifiersState::empty();
    assert_eq!(app.line.text, "🔥 🌐0", "shift {shift}: no tab character, no space");
    assert_eq!(app.line.cursor, app.line.text.len());
    assert!(app.complete.is_none() && app.wants_text(), "shift {shift}: no cycle, focus in the box");
    assert_eq!(box_shapes(&mut app), before, "shift {shift}: still drawn");
  }
}

// the whole name typed by hand, then tab, is the same stack as a prefix and tab
#[test]
fn a_whole_overlay_name_and_tab_is_what_a_prefix_and_tab_is() {
  let run = |typed: &str| {
    let mut app = overlay_box();
    app.line.chips.insert("pic".into());
    app.line.set_text(typed.into());
    app.line.cursor = app.line.text.len();
    app.on_key(Key::Named(NamedKey::Tab), None);
    (app.line.text.clone(), box_shapes(&mut app))
  };
  assert_eq!(run("pic lift0"), run("pic li"));
  assert_eq!(run("pic lift0").1, [(None, 2, vec![])]);
}

// a word that is not an overlay on something is left to the ordinary completion
#[test]
fn tab_on_a_name_that_is_no_overlay_still_completes() {
  let mut app = overlay_box();
  app.line.set_text("hi pic2".into());
  app.line.cursor = app.line.text.len();
  app.on_key(Key::Named(NamedKey::Tab), None);
  assert!(app.complete.is_some(), "a plain name: the completion");
  // an overlay with nothing before it
  let mut app = overlay_box();
  app.line.set_text("lif".into());
  app.line.cursor = 3;
  app.on_key(Key::Named(NamedKey::Tab), None);
  assert_eq!(app.line.text, "lift0 ", "the completion fills it");
}

// an emoji with a 0 that sits on nothing shows as the emoji alone, where the line draws it as the emoji
#[test]
fn a_lone_emoji_with_a_0_shows_as_the_emoji_without_the_0() {
  for (body, _) in crate::ui::text::overlay_cases::ALONE {
    let mut app = overlay_box();
    app.line.set_text(format!("{body} "));
    app.line.cursor = app.line.text.len();
    let emoji = body.split(' ').find_map(|w| w.strip_suffix('0')).unwrap();
    assert_eq!(box_shapes(&mut app), [(Some(emoji.to_owned()), 0, vec![])], "{body:?}");
  }
}

// `🔥 🌐0` typed key by key is the stack the moment its 0 lands (nothing more can be typed into it, unlike an
// emote name, which waits for a space); a longer word is words again; the caret inside it leaves it as typed
#[test]
fn a_typed_emoji_overlay_shows_when_its_0_lands() {
  let mut app = overlay_box();
  for c in ["🔥", " ", "🌐", "0"] {
    app.on_key(Key::Character(c), Some(c));
  }
  assert_eq!(box_shapes(&mut app), [(Some("🔥".into()), 0, vec!["🌐".into()])], "no space needed");
  app.on_key(Key::Character("x"), Some("x"));
  assert!(box_shapes(&mut app).is_empty(), "🌐0x is a word");
  app.on_key(Key::Named(NamedKey::Backspace), None);
  assert_eq!(box_shapes(&mut app).len(), 1, "and back");
  app.on_key(Key::Named(NamedKey::ArrowLeft), None);
  assert!(box_shapes(&mut app).is_empty(), "the caret between the 🌐 and its 0: being edited");
  app.on_key(Key::Named(NamedKey::ArrowRight), None);
  assert_eq!(box_shapes(&mut app).len(), 1, "the caret on the end is not inside it");
  app.on_key(Key::Named(NamedKey::Space), Some(" "));
  app.on_key(Key::Named(NamedKey::ArrowLeft), None);
  assert_eq!(box_shapes(&mut app).len(), 1, "a caret stepping back onto its end does not undo it");
}

// a real emote whose own name ends in 0 is picked by tab as itself, and the cycle goes on past it both ways
#[test]
fn the_tab_cycle_passes_an_emote_named_with_a_0() {
  use crate::emotes::{Emote, Provider};
  for names in [&["test", "test0", "test1", "testing"][..], &["test0", "test1", "testing"][..]] {
    let (net, _asked) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(520, 300);
    let url = |n: &str| format!("https://cdn.7tv.app/emote/{n}/1x.webp");
    let e = |n: &str| Emote { url: url(n).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(None, Provider::SevenTv, names.iter().map(|n| ((*n).into(), e(n))).collect());
    app.line.insert("test");
    let mut seen = Vec::new();
    for _ in 0..names.len() * 2 {
      app.on_key(Key::Named(NamedKey::Tab), None);
      let w = app.line.text.trim_end().to_owned();
      if w == "test0" {
        assert_eq!(
          app.box_url("test0").as_deref(),
          Some(url("test0").as_str()),
          "{names:?}: itself, not test + a marker"
        );
      }
      seen.push(w);
    }
    for n in names {
      assert!(seen.iter().any(|w| w == n), "{names:?}: the cycle reaches {n}: {seen:?}");
    }
    // shift+tab walks back through them, test0 drawn as itself each time it is the one shown
    let mut back = Vec::new();
    for _ in 0..names.len() {
      app.mods = winit::keyboard::ModifiersState::SHIFT;
      app.on_key(Key::Named(NamedKey::Tab), None);
      app.mods = winit::keyboard::ModifiersState::empty();
      let w = app.line.text.trim_end().to_owned();
      if w == "test0" {
        assert_eq!(app.box_url("test0").as_deref(), Some(url("test0").as_str()), "{names:?}: back too");
      }
      back.push(w);
    }
    for n in names {
      assert!(back.iter().any(|w| w == n), "{names:?}: shift+tab reaches {n}: {back:?}");
    }
  }
}

// tab landing on a name that ends in 0 is an overlay on the picture before it, in the box
#[test]
fn tab_completing_a_name_ending_in_0_stacks_it() {
  let mut app = overlay_box();
  app.line.chips.insert("pic".into());
  app.line.insert("pic lif");
  app.tab_complete(false);
  assert_eq!(app.line.text, "pic lift0 ");
  assert_eq!(box_shapes(&mut app), [(None, 2, vec![])], "the base and the overlay: one stack");
  let mut app = overlay_box();
  app.line.insert("🔥 lif");
  app.tab_complete(false);
  assert_eq!(box_shapes(&mut app), [(Some("🔥".into()), 1, vec![])], "on an emoji");
}

// the box as a picture: `🌐0` with the caret on its end is the stack a space leaves (tab changes nothing), and the
// caret inside it is the five glyphs of the words
#[test]
fn a_typed_emoji_overlay_is_drawn_as_the_stack_not_the_words() {
  let draw = |text: &str, cursor: usize, tab: bool| {
    let mut app = overlay_box();
    app.canvas.resize(520, 300);
    app.line.set_text(text.into());
    app.line.cursor = cursor;
    if tab {
      app.on_key(Key::Named(NamedKey::Tab), None);
    }
    for _ in 0..2 {
      app.input_dirty = true;
      app.redraw();
    }
    let r = app.input_area();
    let w = app.canvas.w as usize;
    (r.y..r.bottom())
      .flat_map(|y| (r.x..r.right()).map(move |x| (y as usize * w) + x as usize))
      .map(|i| app.canvas.px[i])
      .collect::<Vec<u32>>()
  };
  let apart = |a: &[u32], b: &[u32]| a.iter().zip(b).filter(|(x, y)| x != y).count();
  let end = "🔥 🌐0".len();
  let at_end = draw("🔥 🌐0", end, false);
  let tabbed = draw("🔥 🌐0", end, true);
  let spaced = draw("🔥 🌐0 ", end + 1, false);
  let words = draw("🔥 🌐0", "🔥 🌐".len(), false);
  // only the caret differs from the stack a space leaves; the words are another picture entirely
  // (the caret by the stack is a whole row tall, by a letter a text line: two carets of at most a row, 2px wide)
  let carets = 4 * 40;
  assert!(apart(&at_end, &spaced) <= carets, "the stack: {} px off", apart(&at_end, &spaced));
  assert_eq!(apart(&at_end, &tabbed), 0, "tab changes nothing");
  assert!(apart(&at_end, &words) > 300, "the words: {} px off", apart(&at_end, &words));
}
