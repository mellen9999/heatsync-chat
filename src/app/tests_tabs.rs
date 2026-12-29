// the whole app headless, part 3: streams, tabs, threads, line menus and chat logs

use super::tabs::spec_of;
use super::*;
use crate::model::chan::Spec;
use crate::model::message::Message;
use crate::net::Cmd;
use winit::keyboard::Key;
use winit::keyboard::NamedKey;

// a channel's went-live lands in every chat tab; only its own tab turns yellow:
//   cargo test -j2 --release headless_stream_everywhere
#[test]
fn headless_stream_everywhere() {
  use crate::model::stream_events::{Line, Tone};
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  let tab = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
  let (fo_one, x_q) = (tab(&app, "fo_one"), tab(&app, "x_q"));
  app.select(fo_one);
  let line = |ch: &str| Line {
    platform: Platform::Twitch,
    channel: ch.into(),
    text: format!("[{ch}] ◆ went live").into(),
    tone: Tone::Online,
    name: ch.into(),
    color: None,
    user_id: None,
    verb: "◆ went live".into(),
    game: "".into(),
    title: "".into(),
    train: None,
  };
  let n = |app: &App, i: usize| app.tabs[i].view.len();
  let before = (n(&app, fo_one), n(&app, x_q));
  // followed, no tab: both tabs get it, neither turns yellow
  app.on_stream(line("en_demo1"));
  assert_eq!((n(&app, fo_one), n(&app, x_q)), (before.0 + 1, before.1 + 1));
  assert!(!app.tabs[x_q].event && !app.tabs[x_q].unread, "someone else's news lights no tab");
  // a tabbed channel: everywhere too, and its own tab turns yellow
  app.on_stream(line("x_q"));
  assert_eq!(n(&app, fo_one), before.0 + 2);
  assert!(app.tabs[x_q].event && !app.tabs[fo_one].event);
  // the terminal's look: name in its color, `● switched to Chess`, cyan dot and words, on the olive row (the went-live rows above are green)
  app.on_stream(Line {
    color: Some(0xff00ff),
    tone: Tone::Switch,
    verb: "◆ switched to ".into(),
    game: "Chess".into(),
    ..line("fo_one")
  });
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 200);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  app.redraw();
  // text is drawn with soft edges: its brightest pixels sit a step under the ink, so look for the ink's neighbourhood
  let area = app.chat_area();
  let near = |rgb: u32| {
    let d = |p: u32, s: u32| ((p >> s) & 0xff).abs_diff((rgb >> s) & 0xff);
    let w = app.canvas.w as usize;
    let rows = (area.y.max(0) as usize..area.bottom().max(0) as usize).flat_map(|y| &app.canvas.px[y * w..(y + 1) * w]);
    rows.filter(|&&p| d(p, 16) < 0x30 && d(p, 8) < 0x30 && d(p, 0) < 0x30).count()
  };
  assert!(near(crate::ui::theme::green()) > 50, "the went-live rows are green");
  assert!(near(crate::ui::theme::cyan()) > 50, "the switch is cyan");
  assert_eq!(near(crate::ui::theme::red()), 0, "no red left on a stream row");
  crate::bench::dump(&app.canvas);
}

// a went-live row and a switched-to row are one look, each drawn alone: the olive row, the dot, the label and
// the game green for went live and cyan for a switch (never both), the title white (went live only), the name on
// a black cutout
//   cargo test -j2 --release a_went_live_row_and_a_switched_row_wear_one_look
#[test]
fn a_went_live_row_and_a_switched_row_wear_one_look() {
  use crate::model::stream_events::{Line, Tone};
  let rows = |l: Line| {
    let (net, _asked) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.canvas.resize(720, 200);
    app.relayout_body();
    app.on_stream(Line { color: Some(0xff00ff), ..l });
    app.tabs[0].view.resize(720);
    app.redraw();
    let (c, a) = (&app.canvas, app.chat_area());
    let probe = a.x + a.w * 3 / 4;
    let px: Vec<u32> = (a.y.max(0)..a.bottom())
      .filter(|&y| c.px[(y * c.w + probe) as usize] == crate::ui::theme::fill_olive())
      .flat_map(|y| (a.x..a.right()).map(move |x| c.px[(y * c.w + x) as usize]))
      .collect();
    px
  };
  let near = |px: &[u32], rgb: u32| {
    let d = |p: u32, s: u32| ((p >> s) & 0xff).abs_diff((rgb >> s) & 0xff);
    px.iter().filter(|&&p| d(p, 16) < 0x30 && d(p, 8) < 0x30 && d(p, 0) < 0x30).count()
  };
  let mut live = Line::went_live(Platform::Twitch, "fo_one", "Chess");
  live.title = "rated blitz".into();
  let sw = Line::switched(Platform::Twitch, "fo_one", "Go", "Chess");
  assert_eq!(sw.tone, Tone::Switch);
  let (a, b) = (rows(live), rows(sw));
  let (green, cyan) = (crate::ui::theme::green(), crate::ui::theme::cyan());
  for (name, px, on, off) in [("went live", &a, green, cyan), ("switched to", &b, cyan, green)] {
    assert!(!px.is_empty(), "{name}: the row is olive");
    assert_eq!(near(px, crate::ui::theme::red()), 0, "{name}: no red (it does not read on olive)");
    assert!(near(px, on) > 50, "{name}: the dot, the label and the game wear the row's colour");
    assert_eq!(near(px, off), 0, "{name}: none of the other row's colour");
    assert!(near(px, 0x000000) > 0, "{name}: the name sits on a black cutout");
  }
  assert!(near(&a, 0xffffff) > near(&b, 0xffffff), "only the went-live row carries a white title");
}

// an @mention while the window is away flashes the title with who it was, the latest name winning,
// until the window comes back; focused, nothing flashes:
//   cargo test -j2 --release headless_mention_flash
#[test]
fn headless_mention_flash() {
  use crate::model::message::Kind;
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  // silent: a test never plays the ping
  app.set.mention_volume = crate::model::settings::Volume::V0;
  app.set.title_flash = true;
  app.mentions.set(["me_dev"]);
  let line = |app: &mut App, who: &str| {
    let mut m = Message::system(1, Platform::Twitch, "x");
    (m.kind, m.login, m.nick, m.body) = (Kind::Chat, who.into(), who.into(), "hi @me_dev".into());
    app.scan_mention(Platform::Twitch, "fo_one", &mut m);
  };
  line(&mut app, "bob");
  assert!(app.flash.is_none(), "focused: you saw it");
  app.focused = false;
  line(&mut app, "bob");
  line(&mut app, "eve\u{7}");
  assert_eq!(app.flash.as_ref().map(|f| &*f.0), Some("eve"), "the latest, control bytes gone");
  app.flash_tick();
  assert!(app.flash.as_ref().is_some_and(|f| f.1) && app.flash_due.is_some(), "showing the name");
  app.flash_tick();
  assert!(app.flash.as_ref().is_some_and(|f| !f.1), "and back");
  app.focused = true;
  app.flash_stop();
  assert!(app.flash.is_none() && app.flash_due.is_none());
  // switched off mid-flash: the next turn stops it
  app.focused = false;
  line(&mut app, "bob");
  app.set.title_flash = false;
  app.flash_tick();
  assert!(app.flash.is_none() && app.flash_due.is_none());
}

// a stream line turns an unwatched tab yellow, and right-click clears a red, cyan or yellow tab
// without opening it or its menu, offline:
//   cargo test -j2 --release headless_tab_ack
#[test]
fn headless_tab_ack() {
  use crate::model::stream_events::Tone;
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.canvas.resize(720, 360);
  let at = |app: &App, k: Kind| app.tabs.iter().position(|t| t.kind == k).unwrap();
  let (feed, flood) = (at(&app, Kind::Feed), app.tabs.iter().position(|t| &*t.name == FLOOD_TAB).unwrap());
  let (mentions, whispers) = (at(&app, Kind::Mentions), at(&app, Kind::Whispers));
  app.select(feed);
  app.say_line(flood, Message::system(0, Platform::Twitch, "switched to chess"), Tone::Switch);
  assert!(app.tabs[flood].event && app.tabs[flood].unread, "the news turns the tab yellow");
  // a mention lights the tab; looking on another client before it changes nothing, after it puts it out
  use crate::model::unseen::Surface;
  app.unseen_note(Surface::Mentions);
  assert!(app.tabs[mentions].unread);
  app.on_net(NetEvent::Seen { surface: Surface::Mentions, at: now_ms() - 60_000 });
  assert!(app.tabs[mentions].unread, "an older look elsewhere leaves it lit");
  app.on_net(NetEvent::Seen { surface: Surface::Mentions, at: now_ms() + 1 });
  assert!(!app.tabs[mentions].unread, "a look on another client puts it out");
  app.say_line(flood, Message::system(0, Platform::Twitch, "[🔥] chat is popping"), Tone::Moment);
  app.tabs[mentions].unread = true;
  app.tabs[whispers].unread = true;
  let right_click = |app: &mut App, i: usize| {
    app.bar_dirty = true;
    app.redraw();
    let p = app.bar_map.iter().position(|&t| t == i).expect("the tab is in the bar");
    let r = app.bar_hits[p];
    app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
    app.right_click();
  };
  right_click(&mut app, flood);
  assert!(!app.tabs[flood].event && app.tabs[flood].unread, "yellow clears, the plain unread stays");
  for i in [mentions, whispers] {
    right_click(&mut app, i);
    assert!(!app.tabs[i].unread && app.tab_menu().is_none(), "cleared, no menu");
  }
  assert_eq!(app.active, feed, "nothing was opened");
  right_click(&mut app, mentions);
  assert!(app.tab_menu().is_some(), "a quiet tab still gets its menu");
  // opening a yellow tab clears it too
  app.close_tab_menu();
  app.say_line(flood, Message::system(0, Platform::Twitch, "went offline"), Tone::Offline);
  app.select(flood);
  assert!(!app.tabs[flood].event);
}

// a click on a reply's >>id opens its parent's thread with the reply picked out, and a click on
// the open thread's own >>id goes back to the list, offline:
//   cargo test -j2 --release headless_feed_thread
#[test]
fn headless_feed_thread_click() {
  use crate::model::post::parse;
  use crate::net::social;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, Vec::new(), true);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let post = |id: &str, reply_to: Option<&str>| {
    let mut v = serde_json::json!({"base36_id": id, "username": "alice", "content": "hi"});
    if let Some(r) = reply_to {
      v["reply_to"] = r.into();
    }
    parse(&v).unwrap()
  };
  let (op, re) = (post("00004c", None), post("00004d", Some("00004c")));
  app.feed.posts = vec![re.clone(), op.clone()];
  app.feed.loaded = true;
  let feed = app.tabs.iter().position(|t| t.kind == Kind::Feed).expect("a feed tab");
  app.select(feed);
  app.feed_show();
  app.redraw();
  while asked.try_recv().is_ok() {}
  // the >>id of the line holding `id`
  let id_spot = |app: &mut App, id: &str| {
    let area = app.chat_area();
    (area.x..area.right()).find_map(|x| {
      (area.y..area.bottom()).find_map(|y| {
        let res = &mut app.res;
        (app.tabs[feed].view.thread_at(area, x, y, res)?.as_ref() == id).then_some((x, y))
      })
    })
  };
  app.pointer = id_spot(&mut app, "00004d").expect("the reply's >>4d is on screen");
  app.click();
  let t = app.feed.thread.as_ref().expect("the click opens a thread");
  assert_eq!(&*t.id, "00004c", "a reply opens its parent's thread");
  let fetched = std::iter::from_fn(|| asked.try_recv().ok())
    .any(|c| matches!(c, Cmd::Social(social::Cmd::Thread { ref id }) if &**id == "00004c"));
  assert!(fetched, "the thread is fetched");
  app.on_net(NetEvent::Thread { id: "00004c".into(), res: Ok((op, vec![re])) });
  app.redraw();
  let picked = app.tabs[feed].view.selected().map(|m| m.id.clone());
  assert_eq!(picked.as_deref(), Some("00004d"), "the clicked reply is picked out");
  app.pointer = id_spot(&mut app, "00004c").expect("the op's >>4c heads the thread");
  app.click();
  assert!(app.feed.thread.is_none(), "the open thread's own >>id goes back");
  assert!(app.tabs[feed].under.is_none(), "and the list is back in its tab");
}

// right-click on a chat line opens its menu; r on a picked line starts a reply
#[test]
fn headless_line_menu_and_r() {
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
  let mut m = Message::system(now_ms(), Platform::Twitch, "hello there");
  m.kind = crate::model::message::Kind::Chat;
  m.id = "abc".into();
  m.nick = "bob".into();
  m.login = "bob".into();
  app.on_chat("fo_one", Chat::Msg(m));
  app.redraw();
  let area = app.chat_area();
  // the newest line sits at the bottom of the chat
  app.pointer = (area.x + 200, area.bottom() - 6);
  app.right_click();
  assert!(app.pop().is_some(), "right-click opens the line menu");
  app.close_pop();
  app.mode = Mode::Normal;
  app.key_normal(Key::Character("r"));
  assert!(app.reply.is_some(), "r on the picked line starts a reply");
}

// 🏙 fog0: the overlay stacks on the emoji, drawn over it (HSC_DUMP to look)
#[test]
fn headless_overlay_on_emoji() {
  use crate::emotes::{Emote, Provider};
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(420, 200);
  for t in &mut app.tabs {
    t.view.resize(420);
  }
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(chat);
  let url = "https://cdn.7tv.app/emote/fog/1x.webp";
  let fog = Emote { url: url.into(), w: 28, h: 28, zero_width: true, season: None, cw: 0 };
  app.res.emotes.set(Some("fo_one"), Provider::SevenTv, [("fog0".into(), fog)].into());
  let mut m = Message::system(now_ms(), Platform::Twitch, "🏙  fog0 and 🏙 alone");
  (m.kind, m.id, m.nick, m.login) = (crate::model::message::Kind::Chat, "e1".into(), "bob".into(), "bob".into());
  app.on_chat("fo_one", Chat::Msg(m));
  app.redraw();
  // the fog: a see-through gray band over the lower half
  let lh = app.res.look.emote_px();
  let id = app.res.images.id(url, lh);
  let px = app.res.images.px(lh);
  let rgba: Vec<u8> =
    (0..px * px).flat_map(|i| if i / px > px / 2 { [200, 200, 200, 160] } else { [0, 0, 0, 0] }).collect();
  let frame = crate::images::decode::Frame { rgba: rgba.into(), delay_ms: 0 };
  app.res.images.loaded(id, px, Ok(crate::images::decode::Decoded { w: px, h: px, frames: vec![frame] }));
  app.tabs[chat].view.relayout();
  app.redraw();
  if let Some(path) = std::env::var_os("HSC_DUMP") {
    let c = &app.canvas;
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(path, out);
  }
  // the fog's gray lands on the canvas somewhere in the chat
  let area = app.chat_area();
  let gray = (area.y..area.bottom())
    .flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
    .filter(|&(x, y)| {
      let p = app.canvas.px[(y * app.canvas.w + x) as usize];
      let (r, g, b) = ((p >> 16) & 255, (p >> 8) & 255, p & 255);
      r == g && g == b && (100..=150).contains(&r)
    })
    .count();
  assert!(gray > 20, "the overlay was drawn ({gray} px)");
}

// a went-live line in every tab is news, not chat: never picked, menued or replied to
#[test]
fn headless_stream_line_is_not_a_chat_line() {
  use crate::model::stream_events::{Line, Tone};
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
  let say = |app: &mut App, id: &str| {
    let mut m = Message::system(now_ms(), Platform::Twitch, "hello there");
    m.kind = crate::model::message::Kind::Chat;
    m.id = id.into();
    m.nick = "bob".into();
    m.login = "bob".into();
    app.on_chat("fo_one", Chat::Msg(m));
  };
  say(&mut app, "a1");
  app.on_stream(Line {
    platform: Platform::Twitch,
    channel: "x_q".into(),
    text: "[x_q] ◆ went live — Chess".into(),
    tone: Tone::Online,
    name: "x_q".into(),
    color: Some(0xff0000),
    user_id: None,
    verb: "◆ went live — ".into(),
    game: "Chess".into(),
    title: "".into(),
    train: None,
  });
  say(&mut app, "a2");
  app.redraw();
  let area = app.chat_area();
  // every row: a right-click picks a real line or nothing, never the stream line
  let mut picked = Vec::new();
  for y in (area.y..area.bottom()).step_by(2) {
    app.tabs[chat].view.deselect();
    (app.overlay, app.pointer) = (None, (area.x + 200, y));
    app.right_click();
    let id = app.tabs[chat].view.selected().map(|m| m.id.clone());
    assert!(id.as_deref() != Some(""), "the stream line was picked at y {y}");
    // a picked line has its menu; the stream line has only the one that hides its channel's events (kept on this
    // device when signed out); the rest of the pane has none
    match app.pop() {
      Some(p) if id.is_none() => {
        let labels: Vec<&str> = p.menu.items.iter().map(|i| i.1.as_str()).collect();
        assert_eq!(labels, ["hide events from x_q"], "y {y}");
      }
      p => assert_eq!(p.is_some(), id.is_some(), "a menu only for a picked line (y {y})"),
    }
    picked.extend(id);
  }
  assert!(picked.iter().any(|i| &**i == "a1") && picked.iter().any(|i| &**i == "a2"), "{picked:?}");
  // k from the newest steps over it, and r replies to a real line
  app.tabs[chat].view.deselect();
  (app.overlay, app.mode) = (None, Mode::Normal);
  app.select_move(-1);
  app.select_move(-1);
  assert_eq!(app.tabs[chat].view.selected().map(|m| m.id.clone()).as_deref(), Some("a1"));
  app.key_normal(Key::Character("r"));
  assert!(app.reply.is_some(), "r replies");
}

// a feed post lands as a line in a chat tab; its >>id opens the thread right there, the tab reads
// `← back`, chat keeps landing underneath, and back puts the chat where it was:
//   ... cargo test -j2 --release headless_thread_takeover
#[test]
fn headless_thread_takeover() {
  use crate::model::post::parse;
  use crate::net::social;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(chat);
  let line = |t: &str| {
    let mut m = Message::system(now_ms(), Platform::Twitch, t);
    m.kind = crate::model::message::Kind::Chat;
    m.nick = "bob".into();
    m.login = "bob".into();
    m
  };
  app.on_chat("fo_one", Chat::Msg(line("before")));
  let op =
    parse(&serde_json::json!({"base36_id": "00003t", "username": "alice", "user_id": "5", "content": "a thread"}))
      .unwrap();
  app.feed.set_follows(vec!["alice".into()]);
  app.on_feed_live(op.clone());
  app.on_feed_live(op.clone());
  let rows = app.tabs[chat].view.len();
  assert_eq!(rows, 2, "the post is one line in the chat tab, heard once");
  app.on_chat("fo_one", Chat::Msg(line("see >>3t")));
  app.redraw();
  while asked.try_recv().is_ok() {}
  let area = app.chat_area();
  let spot = |app: &mut App, want: &str| {
    (area.y..area.bottom()).find_map(|y| {
      (area.x..area.right()).find_map(|x| {
        let res = &mut app.res;
        (app.tabs[chat].view.thread_at(area, x, y, res)?.as_ref() == want).then_some((x, y))
      })
    })
  };
  // both the post's own >>3t and the one written in chat name it; click the written one
  let hits: Vec<_> = (area.y..area.bottom())
    .filter_map(|y| {
      let res = &mut app.res;
      (area.x..area.right()).find(|&x| app.tabs[chat].view.thread_at(area, x, y, res).is_some()).map(|x| (x, y))
    })
    .collect();
  assert!(hits.len() >= 2, "a post's >>id and one typed in chat are both clickable");
  app.pointer = *hits.last().unwrap();
  app.click();
  assert!(app.tabs[chat].under.is_some(), "the thread took the chat tab over");
  assert!(app.feedish(), "keys and typing go to the thread");
  let fetched = std::iter::from_fn(|| asked.try_recv().ok())
    .any(|c| matches!(c, Cmd::Social(social::Cmd::Thread { ref id }) if &**id == "00003t"));
  assert!(fetched);
  app.on_net(NetEvent::Thread { id: "00003t".into(), res: Ok((op, vec![])) });
  app.on_chat("fo_one", Chat::Msg(line("during")));
  assert_eq!(app.tabs[chat].view.len(), 2, "the thread view: the op and 'no replies yet'");
  app.redraw();
  assert!(spot(&mut app, "00003t").is_some());
  crate::bench::dump(&app.canvas);
  // the tab reads `← back`; a click on it goes back
  let p = app.bar_map.iter().position(|&i| i == chat).unwrap();
  let r = app.bar_hits[p];
  app.pointer = (r.x + 2, r.y + 2);
  app.bar_click();
  assert!(app.tabs[chat].under.is_none() && app.feed.thread.is_none());
  assert_eq!(app.tabs[chat].view.len(), rows + 2, "chat that landed meanwhile is there");
}

// right-click a line → chat logs: one person's archive over the tab, drawn as chat, older pages at
// the top, a to swap scope, / to search, esc back:
//   HSC_DUMP=$d/x.ppm ... cargo test -j2 --release headless_chat_logs
#[test]
fn headless_chat_logs() {
  use crate::model::logs::{self, Who};
  use crate::net::social;
  use serde_json::json;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  app.res.look.timestamps = false;
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(chat);
  let line = |who: &str, t: &str| {
    let mut m = Message::system(now_ms(), Platform::Twitch, t);
    m.kind = crate::model::message::Kind::Chat;
    m.nick = who.into();
    m.login = who.into();
    m.id = format!("live-{t}").into();
    m
  };
  app.on_chat("fo_one", Chat::Msg(line("bob", "hello chat")));
  let before = app.tabs[chat].view.len();
  // the line menu has the row; picking it opens the view
  app.tabs[chat].view.select_start(&mut app.res, 300);
  app.open_line_menu((20, 20));
  let rows = app.pop().map(|p| p.menu.items.iter().map(|r| r.1.clone()).collect::<Vec<_>>()).unwrap();
  // the shared order (docs/MENUS.md): user card, chat logs, filter to, then the viewer card and the note
  let at = |s: &str| rows.iter().position(|r| r.starts_with(s));
  assert!(at("chat logs") > at("user card") && at("chat logs") < at("filter to"), "{rows:?}");
  assert_eq!(rows.last().map(String::as_str), Some("add note"), "{rows:?}");
  app.pop_key(Key::Named(NamedKey::Escape));
  let m = app.tabs[chat].view.selected().cloned().unwrap();
  let who = app.subject_of(&m).unwrap();
  app.act(pop::Act::Logs, Some(who), None);
  assert!(app.logs.is_some() && app.tabs[chat].under.is_some(), "the chat tab is taken over");
  assert!(!app.feedish(), "not a feed thread: no votes, no posting");
  let asks = |asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
    std::iter::from_fn(|| asked.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::Logs(r)) => Some(r),
        _ => None,
      })
      .collect::<Vec<_>>()
  };
  let first = asks(&mut asked);
  assert_eq!(first.len(), 1);
  assert_eq!(first[0].path(), "/api/archive/user/twitch/bob/messages?limit=100&channel=fo_one");
  let w = Who { platform: Platform::Twitch, login: "bob".into(), nick: "bob".into(), user_id: "".into() };
  let row = |n: i64, ch: &str, html: &str| {
    json!({"message": format!("archived {n}"), "message_id": format!("m{n}"), "channel": ch,
      "timestamp": format!("2026-10-3{}T23:59:5{}.000Z", n % 2, n % 10), "color": "#00FF00", "display_name": "Bob",
      "message_html": html})
  };
  let page = |from: i64, n: i64, cursor: Option<&str>| {
    let rows: Vec<_> = (from..from + n).rev().map(|i| row(i, "fo_one", "")).collect();
    logs::parse_page(&json!({"results": rows, "next_cursor": cursor}), &w)
  };
  // a stale answer (from before something else) is ignored
  app.on_net(NetEvent::Logs { epoch: first[0].epoch + 1000, res: Ok(page(0, 3, None)) });
  assert!(app.tabs[chat].view.len() == 0, "nothing from a stale answer");
  app.on_net(NetEvent::Logs { epoch: first[0].epoch, res: Ok(page(10, 40, Some("2026-10-30|1"))) });
  assert_eq!(app.tabs[chat].view.len(), 41, "forty lines and the dim line at the top");
  app.redraw();
  crate::bench::dump(&app.canvas);
  // keys: j picks the newest, y finds its public link, g goes to the top and asks for older
  assert!(app.logs_key(Key::Character("j")));
  let picked = app.tabs[chat].view.selected().cloned().unwrap();
  assert_eq!(&*picked.id, "m49");
  assert_eq!(
    app.logs.as_ref().unwrap().link_of(&picked).as_deref(),
    Some("https://heatsync.org/search/logs/twitch/fo_one/2026-10-31?m=m49")
  );
  assert!(app.logs_key(Key::Character("g")));
  let older = asks(&mut asked);
  assert_eq!(older.len(), 1, "the top asks for the next page");
  assert_eq!(older[0].cursor.as_deref(), Some("2026-10-30|1"));
  app.on_net(NetEvent::Logs { epoch: older[0].epoch, res: Ok(page(0, 10, None)) });
  assert_eq!(app.tabs[chat].view.len(), 51, "ten older lines in front");
  assert!(app.logs.as_ref().unwrap().done, "no cursor left");
  // a: every channel. the old answer is dropped, a fresh ask has no channel filter
  assert!(app.logs_key(Key::Character("a")));
  let all = asks(&mut asked);
  assert_eq!(all.len(), 1);
  assert!(all[0].channel.is_none());
  let html = "hi <img class=\"hs-archive-emote\" src=\"/e/7tv/01ABC\" alt=\"LUL\">";
  let mut rows: Vec<_> = (0..6).rev().map(|i| row(i, if i % 2 == 0 { "fo_one" } else { "x_q" }, "")).collect();
  rows.push(json!({"message": "hi LUL", "message_html": html, "channel": "x_q", "message_id": "e1",
    "timestamp": "2026-10-31T00:00:00Z"}));
  rows.rotate_right(1);
  let p = logs::parse_page(&json!({"results": rows}), &w);
  app.on_net(NetEvent::Logs { epoch: all[0].epoch, res: Ok(p) });
  assert_eq!(app.tabs[chat].view.len(), 7 + 1);
  // live: bob in another room joins the bottom of the every-channel view, alice never does
  app.on_chat("fo_one", Chat::Msg(line("alice", "not bob")));
  app.on_chat("fo_one", Chat::Msg(line("bob", "live line")));
  assert_eq!(app.tabs[chat].view.len(), 9);
  assert_eq!(app.tabs[chat].under.as_ref().unwrap().len(), before + 2, "chat keeps landing underneath");
  app.redraw();
  crate::bench::dump(&app.canvas);
  // / searches the archive on enter; esc clears it, then esc leaves
  assert!(app.logs_key(Key::Character("/")));
  assert!(app.find.on && app.prompt.is_some());
  for c in "lul".chars() {
    let t = c.to_string();
    app.find_key(Key::Character(&t), Some(&t));
  }
  app.find_key(Key::Named(NamedKey::Enter), None);
  let s = asks(&mut asked);
  assert_eq!(s.len(), 1);
  assert_eq!(s[0].query.as_deref(), Some("lul"));
  app.on_net(NetEvent::Logs { epoch: s[0].epoch, res: Ok(logs::parse_page(&json!({"results": []}), &w)) });
  assert_eq!(app.tabs[chat].view.len(), 0, "an empty search says so");
  assert!(app.logs_key(Key::Named(NamedKey::Escape)));
  assert!(app.logs.as_ref().unwrap().query.is_none(), "esc clears the search first");
  assert_eq!(asks(&mut asked).len(), 1, "and the timeline is asked for again");
  assert!(app.logs_key(Key::Named(NamedKey::Escape)));
  assert!(app.logs.is_none() && app.tabs[chat].under.is_none(), "esc leaves");
  assert_eq!(app.tabs[chat].view.len(), before + 2, "the chat is back with what landed meanwhile");
  // a failure never crashes and a late answer for a closed view is dropped
  app.on_net(NetEvent::Logs { epoch: s[0].epoch, res: Err(503) });
  // the ← back tab closes it too
  let who = app.subject_of(&m).unwrap();
  app.act(pop::Act::Logs, Some(who), None);
  assert!(app.logs.is_some());
  let first = asks(&mut asked).pop().unwrap();
  app.on_net(NetEvent::Logs { epoch: first.epoch, res: Err(503) });
  assert!(app.logs.as_ref().unwrap().failed && !app.logs.as_ref().unwrap().done);
  app.redraw();
  let p = app.bar_map.iter().position(|&i| i == chat).unwrap();
  let r = app.bar_hits[p];
  app.pointer = (r.x + 2, r.y + 2);
  app.bar_click();
  assert!(app.logs.is_none() && app.tabs[chat].under.is_none());
}

// heatsync's refs for a twitch line land on our own copy of it, by id, whichever comes first; additive,
// a name the line already has keeps its ref
#[test]
fn headless_late_refs_land_on_their_line() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  let f = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let line = |id: &str| {
    let mut m = Message::system(now_ms(), Platform::Twitch, "kek pog");
    m.kind = crate::model::message::Kind::Chat;
    (m.id, m.nick, m.login) = (id.into(), "bob".into(), "bob".into());
    m
  };
  let url = |n: &str| format!("https://cdn.7tv.app/emote/{n}/1x.webp");
  let refs = |pairs: &[(&str, &str)]| -> Box<[crate::model::message::HsEmote]> {
    pairs.iter().map(|(w, u)| ((*w).into(), url(u).into(), false)).collect()
  };
  let hs = |app: &App| {
    app.tabs[f].view.last_msg().map(|m| m.hs.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect::<Vec<_>>())
  };
  let before = app.tabs[f].view.len();
  // the line first, then its refs
  let mut first = line("a");
  first.hs = refs(&[("kek", "MINE")]);
  app.on_chat("fo_one", Chat::Msg(first));
  app.on_net(NetEvent::HsRefs { chan: "fo_one".into(), id: "a".into(), refs: refs(&[("kek", "OTHER"), ("pog", "P")]) });
  assert_eq!(hs(&app), Some(vec![("kek".into(), url("MINE")), ("pog".into(), url("P"))]));
  // the refs first: they wait for the line
  app.on_net(NetEvent::HsRefs { chan: "fo_one".into(), id: "b".into(), refs: refs(&[("pog", "P")]) });
  app.on_chat("fo_one", Chat::Msg(line("b")));
  assert_eq!(hs(&app), Some(vec![("pog".into(), url("P"))]));
  assert_eq!(app.tabs[f].view.len(), before + 2, "never a second copy of the line");
}

// a sender's pick (their app's vouch to the room) lands on their own line whichever comes first, on the one
// line it was sent with: the word typed by hand on their next line is not picked, and nobody else's is
#[test]
fn headless_a_senders_pick_lands_on_its_line() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  let f = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let line = |id: &str, who: &str, body: &str| {
    let mut m = Message::system(now_ms(), Platform::Twitch, body);
    m.kind = crate::model::message::Kind::Chat;
    (m.id, m.nick, m.login) = (id.into(), who.into(), who.into());
    m
  };
  let url = |n: &str| format!("https://cdn.7tv.app/emote/{n}/1x.webp");
  let pick = |w: &str, u: &str| -> crate::model::message::HsEmote { (w.into(), url(u).into(), false) };
  let picks = |app: &App, id: &str| -> Vec<(String, String)> {
    let m = app.tabs[f].view.msgs().find(|m| &*m.id == id).expect("the line is in the tab");
    m.x.iter().flat_map(|x| x.picks.iter()).map(|h| (h.0.to_string(), h.1.to_string())).collect()
  };
  let used = |app: &mut App, who: &str, p| app.on_net(NetEvent::SenderUsed(who.into(), Some(p)));
  // the line first, then its vouch
  app.on_chat("fo_one", Chat::Msg(line("a", "bob", "so KEKW")));
  app.on_chat("fo_one", Chat::Msg(line("c", "carol", "KEKW")));
  used(&mut app, "bob", pick("KEKW", "BOBS"));
  assert_eq!(picks(&app, "a"), [("KEKW".into(), url("BOBS"))]);
  assert!(picks(&app, "c").is_empty(), "carol typed hers");
  // it was that send's: bob's next KEKW is typed by hand
  app.on_chat("fo_one", Chat::Msg(line("a2", "bob", "KEKW")));
  assert!(picks(&app, "a2").is_empty());
  // the vouch first: it waits for the line that names its word
  used(&mut app, "bob", pick("Pog", "P"));
  app.on_chat("fo_one", Chat::Msg(line("b0", "bob", "no emote here")));
  app.on_chat("fo_one", Chat::Msg(line("b", "bob", "Pog")));
  assert!(picks(&app, "b0").is_empty());
  assert_eq!(picks(&app, "b"), [("Pog".into(), url("P"))]);
  app.on_chat("fo_one", Chat::Msg(line("b2", "bob", "Pog")));
  assert!(picks(&app, "b2").is_empty(), "taken once");
  // a second vouch for a word that line already has a pick for is some other line's: it waits
  used(&mut app, "bob", pick("Pog", "LATER"));
  assert_eq!(picks(&app, "b"), [("Pog".into(), url("P"))], "the first pick stays");
  assert_eq!(picks(&app, "b2"), [("Pog".into(), url("LATER"))], "it goes to the newest line without one");
  // a line too old to be the vouch's send is left alone: the vouch waits for the next one
  let mut old = line("o", "dan", "KEKW");
  old.ts = now_ms() - 60_000;
  app.on_chat("fo_one", Chat::Msg(old));
  used(&mut app, "dan", pick("KEKW", "DANS"));
  assert!(picks(&app, "o").is_empty());
  app.on_chat("fo_one", Chat::Msg(line("o2", "dan", "KEKW")));
  assert_eq!(picks(&app, "o2"), [("KEKW".into(), url("DANS"))]);
}

// a channel tab's right-click menu is edit, watch, remove, and every other action lives in the edit form
//   cargo test -j2 --release headless_tab_menu
#[test]
fn headless_tab_menu_is_edit_watch_remove() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.canvas.resize(720, 360);
  let flood = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let menu_of = |app: &mut App, i: usize| {
    app.close_tab_menu();
    app.bar_dirty = true;
    app.redraw();
    let p = app.bar_map.iter().position(|&t| t == i).expect("in the bar");
    let r = app.bar_hits[p];
    app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
    app.right_click();
    app.tab_menu().map(|m| m.labels())
  };
  app.tabs[flood].event = false;
  app.tabs[flood].unread = false;
  assert_eq!(
    menu_of(&mut app, flood),
    Some(["edit", "watch", "remove"].map(str::to_owned).to_vec()),
    "the right-click menu is edit, watch and remove, nothing else"
  );
  // j then enter picks remove's neighbour: edit is first, so enter opens the form
  app.tab_menu_key(Key::Named(NamedKey::Enter));
  let f = app.form.as_ref().expect("edit opens the form");
  let names: Vec<_> = f.acts.iter().map(|a| a.1.as_str()).collect();
  assert!(names.contains(&"summary") && !names.contains(&"watch"), "watch left the form: {names:?}");
  assert!(names.contains(&"bell: default"), "per-tab actions live here: {names:?}");
  // tab walks past the three fields and their +, then the control rows, onto the buttons; hjkl move there, enter runs
  let ctls = app.form.as_ref().unwrap().ctl_count();
  for _ in 0..6 + ctls {
    app.form_key(Key::Named(NamedKey::Tab), None);
  }
  let at = |app: &App| app.form.as_ref().map(|f| f.at());
  assert_eq!(at(&app), Some(crate::model::chan::Stop::Act(0)));
  app.form_key(Key::Character("j"), Some("j"));
  assert_eq!(at(&app), Some(crate::model::chan::Stop::Act(1)));
  app.form_key(Key::Character("k"), Some("k"));
  assert_eq!(at(&app), Some(crate::model::chan::Stop::Act(0)));
  let sum = app.form.as_ref().unwrap().acts.iter().position(|a| a.0 == crate::model::chan::Act::Summary).unwrap();
  app.form.as_mut().unwrap().go(crate::model::chan::Stop::Act(sum));
  app.redraw();
  crate::bench::dump(&app.canvas);
  app.form_key(Key::Named(NamedKey::Enter), None);
  assert!(app.form.is_none(), "running a button closes the form");
  assert_eq!(app.screen.as_ref().map(|s| s.page()), Some(crate::app::screen::Page::Summary));
}

// a merged tab's menu has one watch per channel, named for its platform, and picking one plays that stream
#[test]
fn headless_tab_menu_watches_each_channel() {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one kick:x_q".into()], false);
  app.canvas.resize(720, 360);
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let open = |app: &mut App| {
    app.close_tab_menu();
    app.bar_dirty = true;
    app.redraw();
    let p = app.bar_map.iter().position(|&t| t == i).expect("in the bar");
    let r = app.bar_hits[p];
    app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
    app.right_click();
  };
  open(&mut app);
  let labels = app.tab_menu().map(|m| m.labels()).unwrap();
  assert_eq!(labels, ["edit", "watch twitch", "watch kick", "remove"]);
  assert!(!app.edit_labels(i).iter().any(|l| l.starts_with("watch")), "the form holds no watch");
  app.close_form();
  open(&mut app);
  while asked.try_recv().is_ok() {}
  // edit, then watch twitch, then watch kick
  for _ in 0..2 {
    app.tab_menu_key(Key::Character("j"));
  }
  app.tab_menu_key(Key::Named(NamedKey::Enter));
  let played: Vec<_> = std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| if let Cmd::Play(u) = c { Some(u) } else { None })
    .collect();
  assert_eq!(played, vec![crate::model::video::stream(crate::model::message::Platform::Kick, "x_q").unwrap().into()]);
}

// the edit panel moves a channel one place along the channels, as tab mode's JK does: a button only where
// there is room to go, and the same swap
#[test]
fn headless_edit_panel_moves_a_channel() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into(), "po_demo1".into()], false);
  app.canvas.resize(720, 360);
  let at = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
  let acts_of = |app: &mut App, n: &str| {
    let i = at(app, n);
    app.edit_labels(i)
  };
  let moves = |l: &[String]| l.iter().filter(|x| x.starts_with("move")).cloned().collect::<Vec<_>>();
  assert_eq!(moves(&acts_of(&mut app, "fo_one")), ["move right"], "the first has nowhere to go left");
  assert_eq!(moves(&acts_of(&mut app, "x_q")), ["move left", "move right"]);
  assert_eq!(moves(&acts_of(&mut app, "po_demo1")), ["move left"], "nor the last right");
  // a column strip says up and down
  app.set.tab_side = crate::model::settings::Side::Left;
  assert_eq!(moves(&acts_of(&mut app, "x_q")), ["move up", "move down"]);
  // press move up on the middle one: it swaps with the one before, the active tab follows what it was
  app.select(at(&app, "x_q"));
  let order =
    |app: &App| app.tabs.iter().filter(|t| t.kind == Kind::Chat).map(|t| t.name.to_string()).collect::<Vec<_>>();
  assert_eq!(order(&app), ["fo_one", "x_q", "po_demo1"]);
  let i = at(&app, "x_q");
  app.edit_pick(i, "move up");
  assert_eq!(order(&app), ["x_q", "fo_one", "po_demo1"]);
  assert_eq!(&*app.tabs[app.active].name, "x_q", "the open tab stays the open tab");
  // a built-in tab has no move rows
  let mentions = app.tabs.iter().position(|t| t.kind == Kind::Mentions).unwrap();
  app.close_tab_menu();
  assert!(app.carry_tab(mentions, true).is_none());
}

// your account's tab list, saved by another client, changes the tabs here: an open tab keeps its lines, a new
// one joins, a gone one leaves, and none of it is sent back. a stale list changes nothing; a change made here
// goes up with what the other client stored; logged out, nothing comes in:
//   cargo test -j2 --release headless_tab_sync
#[test]
fn headless_tab_sync() {
  use crate::model::tabsync::frame;
  use crate::net::hs_ws::Cmd as HsCmd;
  use serde_json::json;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.me = Some(crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.hs_authed = true;
  let x_q = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
  app.tabs[x_q].view.push(Message::system(0, Platform::Twitch, "kept"));
  let kept = app.tabs[x_q].view.len();
  while asked.try_recv().is_ok() {}
  let names = |app: &App| app.channel_specs().iter().map(|s| s.label()).collect::<Vec<_>>();
  let push = |app: &mut App, v: serde_json::Value| app.on_net(NetEvent::TabSync(frame(&v).unwrap()));
  push(
    &mut app,
    json!({"type": "multichat:config", "rev": 5, "channels": [
      {"id": "x_q", "twitch": "x_q", "sendTargets": {"twitch": true}},
      {"id": "tr_examplestv", "kick": "tr_examplestv"},
      {"id": "yt-1", "youtube": "https://www.youtube.com/c/someone"},
      {"id": "yt-2", "youtube": "lofigirl"},
    ]}),
  );
  assert_eq!(names(&app), ["x_q", "tr_examplestv", "lofigirl"]);
  let x_q = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
  assert_eq!(app.tabs[x_q].view.len(), kept, "an open tab keeps its lines");
  let cmds: Vec<Cmd> = std::iter::from_fn(|| asked.try_recv().ok()).collect();
  assert!(cmds.iter().any(|c| matches!(c, Cmd::Part(k) if &**k == "fo_one")), "fo_one left");
  assert!(cmds.iter().any(|c| matches!(c, Cmd::Hs(HsCmd::Join(Platform::Kick, k)) if &**k == "tr_examplestv")));
  assert!(!cmds.iter().any(|c| matches!(c, Cmd::Hs(HsCmd::TabSync(_)))), "the account's own list is not sent back");
  assert_eq!(
    crate::store::load_tabs(),
    ["x_q".into(), "kick:tr_examplestv".into(), "yt:@lofigirl".into()] as [Box<str>; 3]
  );
  // a list read before that one, landing after it, is dropped
  push(&mut app, json!({"type": "multichat:config", "rev": 4, "channels": [{"id": "fo_one", "twitch": "fo_one"}]}));
  assert_eq!(names(&app), ["x_q", "tr_examplestv", "lofigirl"]);
  // a tab closed here goes up, with what the other client stored riding along
  let lofi = app.tabs.iter().position(|t| &*t.name == "lofigirl").unwrap();
  app.remove_tab(lofi);
  let sent: Vec<_> = std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| if let Cmd::Hs(HsCmd::TabSync(l)) = c { Some(l) } else { None })
    .collect();
  assert_eq!(
    sent,
    [vec![
      json!({"id": "x_q", "twitch": "x_q", "sendTargets": {"twitch": true}, "legsOff": []}),
      json!({"id": "tr_examplestv", "kick": "tr_examplestv", "legsOff": []}),
      json!({"id": "yt-1", "youtube": "https://www.youtube.com/c/someone", "legsOff": []}),
    ]]
  );
  // logged out: the account's lists no longer reach the tabs
  app.on_net(NetEvent::Me(None));
  push(&mut app, json!({"type": "multichat:config", "rev": 9, "channels": []}));
  assert_eq!(names(&app), ["x_q", "tr_examplestv"]);
}

// a live channel's tab carries a red dot (ext data-live): the poll asks for the open twitch and kick
// channels, its answer and the socket's go-live / sign-off move the dot, a failed answer keeps it.
// HSC_DUMP=x.ppm writes the frame
#[test]
fn headless_live_tab_has_a_red_dot() {
  use crate::model::stream_events::{Line, Tone};
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q kick:x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 300);
  let tab = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
  let (fo_one, x_q) = (tab(&app, "fo_one"), tab(&app, "x_q"));
  app.live_tick(Instant::now());
  let ask = std::iter::from_fn(|| asked.try_recv().ok()).find_map(|c| match c {
    Cmd::LiveDots(t, k, _) => Some((t, k)),
    _ => None,
  });
  let (tw, kk) = ask.expect("asked");
  assert_eq!(tw, vec![Box::<str>::from("fo_one"), "x_q".into()]);
  assert_eq!(kk, vec![Box::<str>::from("x_q")]);
  // red pixels inside a tab's rect, in the tab bar
  let red = |app: &mut App, i: usize| {
    app.bar_dirty = true;
    app.redraw();
    let at = (0..app.tabs.len()).filter(|&j| app.visible(j)).position(|j| j == i).unwrap();
    let r = app.bar_hits[at];
    (r.y..r.bottom())
      .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
      .filter(|&(x, y)| app.canvas.px[(y * app.canvas.w + x) as usize] & 0xffffff == crate::ui::theme::red())
      .count()
  };
  assert_eq!((red(&mut app, fo_one), red(&mut app, x_q)), (0, 0));
  // live on kick only: the merged tab lights
  app.on_net(NetEvent::LiveDots {
    twitch: (tw.clone(), Some(vec![])),
    kick: (kk.clone(), Some(vec!["x_q".into()])),
    youtube: (vec![], None),
    facts: Default::default(),
  });
  assert!(red(&mut app, x_q) > 4 && red(&mut app, fo_one) == 0);
  // centered on the tab's line, like the ext: as many red rows above the middle as below
  let at = (0..app.tabs.len()).filter(|&j| app.visible(j)).position(|j| j == x_q).unwrap();
  let r = app.bar_hits[at];
  let rows: Vec<i32> = (r.y..r.bottom())
    .filter(|&y| {
      (r.x..r.right()).any(|x| app.canvas.px[(y * app.canvas.w + x) as usize] & 0xffffff == crate::ui::theme::red())
    })
    .collect();
  let (top, bot) = (rows[0] - r.y, r.bottom() - 1 - rows[rows.len() - 1]);
  assert!((top - bot).abs() <= 1, "dot off center: {top} above, {bot} below");
  crate::bench::dump(&app.canvas);
  // no answer: the dot stays
  app.on_net(NetEvent::LiveDots {
    twitch: (tw.clone(), None),
    kick: (kk.clone(), None),
    youtube: (vec![], None),
    facts: Default::default(),
  });
  assert!(red(&mut app, x_q) > 4);
  // fo_one goes live on the socket: now, not at the next poll; then signs off
  let line = |tone| Line {
    platform: Platform::Twitch,
    channel: "fo_one".into(),
    text: "".into(),
    tone,
    name: "fo_one".into(),
    color: None,
    user_id: None,
    verb: "◆ went live".into(),
    game: "".into(),
    title: "".into(),
    train: None,
  };
  app.on_stream(line(Tone::Online));
  assert!(red(&mut app, fo_one) > 4);
  app.on_stream(line(Tone::Offline));
  assert_eq!(red(&mut app, fo_one), 0);
}

// the tab under the pointer is reversed like the active one, and lets go when the pointer leaves
#[test]
fn headless_tab_hover_reverses_the_tab() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 200);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  app.redraw();
  let other = (0..app.bar_map.len()).find(|&p| app.bar_map[p] != app.active).expect("a second tab");
  let r = app.bar_hits[other];
  let white = |app: &App| {
    let c = &app.canvas;
    let ys = r.y..r.bottom();
    ys.flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
      .filter(|&(x, y)| c.px[(y * c.w + x) as usize] == 0xffffff)
      .count()
  };
  let before = white(&app);
  app.pointer = (r.x + r.w / 2, r.y + r.h / 2);
  app.bar_hover();
  app.redraw();
  assert!(white(&app) > before + (r.w * r.h / 2) as usize, "the hovered tab is a white block");
  app.pointer = (r.x + r.w / 2, app.canvas.h - 1);
  app.bar_hover();
  app.redraw();
  assert_eq!(white(&app), before, "the pointer left");
}

// leaving a tab (or the window) at the bottom marks where you stopped; the switch turns it off:
//   cargo test -j2 --release headless_last_read_line
#[test]
fn headless_last_read_line() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  let tab = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
  let (fo_one, x_q) = (tab(&app, "fo_one"), tab(&app, "x_q"));
  app.select(fo_one);
  let say = |app: &mut App, i: usize| {
    let mut m = Message::system(1, Platform::Twitch, "x");
    (m.kind, m.login, m.nick, m.body) = (crate::model::message::Kind::Chat, "bob".into(), "bob".into(), "hi".into());
    app.tabs[i].view.push(m);
  };
  say(&mut app, fo_one);
  app.select(x_q);
  say(&mut app, fo_one);
  assert!(app.tabs[fo_one].view.has_read_line(), "left at the bottom: a line under what was read");
  app.select(fo_one);
  // the window going away marks the tab on screen
  app.tabs[fo_one].view.clear_read();
  app.mark_read();
  say(&mut app, fo_one);
  assert!(app.tabs[fo_one].view.has_read_line());
  // off: no new marks, and a mark already there is dropped
  app.set.read_line = false;
  app.applied(crate::model::schema::Fx::ReadLine);
  assert!(!app.tabs[fo_one].view.has_read_line());
  app.mark_read();
  say(&mut app, fo_one);
  assert!(!app.tabs[fo_one].view.has_read_line());
}

// with vi off, a picked line still has a way out: esc, or a click on empty chat
#[test]
fn headless_esc_and_empty_click_let_a_picked_line_go_without_vi() {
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
  app.set.vi = false;
  let mut m = Message::system(now_ms(), Platform::Twitch, "hello there");
  m.kind = crate::model::message::Kind::Chat;
  m.id = "a1".into();
  m.nick = "bob".into();
  m.login = "bob".into();
  app.on_chat("fo_one", Chat::Msg(m));
  app.redraw();
  let area = app.chat_area();
  // click the newest line: picked, still typing
  (app.overlay, app.pointer) = (None, (area.x + 200, area.bottom() - 5));
  app.click();
  assert!(app.tabs[chat].view.selected().is_some(), "the click picks it");
  assert_eq!(app.mode, Mode::Insert, "vi off: no mode change");
  app.key_insert(Key::Named(NamedKey::Escape), None);
  assert!(app.tabs[chat].view.selected().is_none(), "esc lets it go");
  // pick again, then click the empty chat above the lines
  app.click();
  assert!(app.tabs[chat].view.selected().is_some());
  app.pointer = (area.x + 200, area.y + 2);
  app.click();
  assert!(app.tabs[chat].view.selected().is_none(), "a click on nothing lets it go");
}

// `x_q kick:x_q` edited to `kick:x_q`: the view stays (its key is still `x_q`) but the twitch lines go
#[test]
fn a_feed_edited_out_of_a_tab_takes_its_lines() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["x_q kick:x_q".into()], false);
  let said = |p: Platform, body: &str| {
    let mut m = Message::system(1, p, body);
    m.kind = crate::model::message::Kind::Chat;
    m.login = "bob".into();
    m
  };
  let i = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
  let v = app.tabs[i].chat();
  v.push(said(Platform::Twitch, "from twitch"));
  v.push(said(Platform::Kick, "from kick"));
  let spec = crate::model::chan::Spec::parse("", "x_q", "").unwrap();
  app.edit_tab(i, &spec);
  let bodies = app.tabs[i].view.bodies();
  assert!(bodies.iter().any(|b| b == "from kick"), "{bodies:?}");
  assert!(!bodies.iter().any(|b| b == "from twitch"), "{bodies:?}");
}

// a kick-only tab is named `kick:x_q` but lays its lines out under `x_q`: its sub art has to reach them
#[test]
fn a_kick_only_tab_wears_its_channels_sub_art() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["kick:x_q".into()], false);
  app.on_net(NetEvent::KickBadges("x_q".into(), vec![(1, "https://files.kick.com/a/1".into())]));
  let i = app.tabs.iter().position(|t| &*t.name == "x_q").unwrap();
  let room = app.tabs[i].view.channel.clone();
  assert_eq!(app.res.badges.kick_sub(&room, 3), Some("https://files.kick.com/a/1"));
  app.remove_tab(i);
  assert_eq!(app.res.badges.kick_sub(&room, 3), None, "the art goes with the tab");
}

// the edit form holds its tab, not a place in the list: another tab leaving while it is open
// must not move the save onto a different tab, or add a new one
//   cargo test -j2 --release headless_edit_form_follows_its_tab
#[test]
fn headless_edit_form_follows_its_tab() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["x_q".into(), "fo_one".into(), "sh_one".into()], false);
  app.canvas.resize(720, 360);
  let at = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n);
  let legs = |app: &App, n: &str| at(app, n).map(|i| app.tabs[i].sources.len());
  // fo_one open in the form, then the tab before it is closed: fo_one moved down one place
  app.open_form(Some(at(&app, "fo_one").unwrap()));
  app.remove_tab(at(&app, "x_q").unwrap());
  app.form.as_mut().unwrap().fields[1].set_text("fo_one".into());
  app.form_key(Key::Named(NamedKey::Enter), None);
  assert!(app.form.is_none(), "saving closes the form");
  assert_eq!(legs(&app, "fo_one"), Some(2), "fo_one is the tab that took the kick leg");
  assert_eq!(legs(&app, "sh_one"), Some(1), "no other tab was touched");
  assert_eq!(app.tabs.iter().filter(|t| &*t.name == "fo_one").count(), 1, "nothing was added");
  // the tab being edited is closed while the form is open: the form goes with it
  app.open_form(Some(at(&app, "sh_one").unwrap()));
  app.remove_tab(at(&app, "sh_one").unwrap());
  assert!(app.form.is_none(), "a form for a gone tab closes");
}

// the bar, the edit title and /tab read a tab by its bare name, never the saved `kick:` / `yt:` form; two tabs that
// read the same stay two tabs (the summary follows the tab, not its name)
//   cargo test --release headless_tab_labels
#[test]
fn headless_tab_labels() {
  const UC: &str = "UCexample000000000000002";
  let (net, _asked) = Net::tap();
  let lines = ["fo_one", "kick:slug", "yt:@dr_example_1", &format!("yt:{UC}"), "mix kick:other yt:@mixyt"];
  let mut app = App::new(net, lines.iter().map(|l| (*l).into()).collect(), false);
  let names: Vec<_> = app.tabs.iter().filter(|t| !t.sources.is_empty()).map(|t| t.name.to_string()).collect();
  assert_eq!(names, ["fo_one", "slug", "dr_example_1", UC, "mix"]);
  let saved: Vec<_> = app.tabs.iter().filter(|t| !t.sources.is_empty()).map(|t| spec_of(t).line()).collect();
  assert_eq!(saved, lines, "what is saved keeps its prefixes");
  // /tab takes the bare name and every prefixed form
  for q in ["slug", "kick:slug", "dr_example_1", "yt:@dr_example_1", "@dr_example_1", "other", "yt:@mixyt"] {
    let want = app.tabs.iter().position(|t| spec_of(t).answers_to(q)).unwrap();
    app.select(0);
    app.goto_tab(q);
    assert_eq!(app.active, want, "{q}");
  }
  // a twitch and a kick tab of one name: the summary opens the tab asked for
  app.add_tab(&Spec::from_line("kick:fo_one").unwrap());
  let (tw, ki) = (app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap(), app.tabs.len() - 1);
  assert_ne!(tw, ki);
  assert_eq!((&*app.tabs[tw].name, &*app.tabs[ki].name), ("fo_one", "fo_one"));
  app.tabs[ki].stats.ended = true;
  app.summary_open(ki);
  assert_eq!(app.screen.as_ref().unwrap().of_tab, app.tabs[ki].uid);
  app.summary_refresh();
  assert_eq!(app.screen.as_ref().unwrap().title, "fo_one stream ended", "the kick tab's count, not the twitch tab's");
}

// a youtube feed's dot is heatsync's live lookup, asked on the poll's cycle: its relay saying connected lights nothing,
// the lookup's yes lights the tab (twitch off), its no or the tab closing takes it away, a failed lookup keeps it
#[test]
fn headless_a_youtube_feed_lights_its_tab_on_heatsyncs_yes_only() {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one yt:@abc".into()], false);
  app.live_tick(Instant::now());
  let yt = std::iter::from_fn(|| asked.try_recv().ok())
    .find_map(|c| match c {
      Cmd::LiveDots(_, _, y) => Some(y),
      _ => None,
    })
    .expect("asked");
  assert_eq!(yt, vec![Box::<str>::from("@abc")]);
  let lit = |app: &App| app.tabs.iter().filter(|t| !t.sources.is_empty()).any(|t| app.live.tab(&t.sources));
  app.on_net(NetEvent::YtStatus { key: "@abc".into(), status: "connected".into() });
  assert!(!lit(&app), "chat joined is no proof of a stream");
  let ans = |live: Option<Vec<Box<str>>>| NetEvent::LiveDots {
    twitch: (vec![], None),
    kick: (vec![], None),
    youtube: (vec!["@abc".into()], live),
    facts: Default::default(),
  };
  app.on_net(ans(Some(vec!["@abc".into()])));
  assert!(lit(&app));
  app.on_net(ans(None));
  assert!(lit(&app), "no answer keeps the dot");
  app.on_net(ans(Some(vec![])));
  assert!(!lit(&app));
}

// a tab reading several channels is its name alone on the bar (mellen 12-28: `name+2` was bloat); the form lists the rest
#[test]
fn headless_a_tab_of_several_channels_is_its_name_alone() {
  use crate::model::chan::Spec;
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec![], false);
  for (t, k, y, name) in [
    ("nl_kripp", "", "", "nl_kripp"),
    ("nl_kripp", "", "@kripp", "nl_kripp"),
    ("nl_kripp", "kripp", "@kripp", "nl_kripp"),
    ("nl_kripp other", "", "@kripp", "nl_kripp"),
    ("", "kripp", "@kripp", "kripp"),
  ] {
    app.push_tab(&Spec::parse(t, k, y).unwrap());
    assert_eq!(app.tabs.last().unwrap().bar_name(), name, "{t} {k} {y}");
  }
  let whispers = app.tabs.iter().find(|t| t.kind == Kind::Whispers).unwrap();
  assert_eq!(whispers.bar_name(), Kind::Whispers.label(), "a built-in tab is its kind's word");
}

// the edit panel: + under a platform adds a row for one more channel, enter on it (or a click) does the same, saving
// keeps the old legs and gains the new one; the panel never says "tab next" or "hjkl"
#[test]
fn the_edit_panel_adds_a_channel_with_the_plus_and_has_no_key_hints() {
  use crate::model::chan::Stop;
  let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
  app.resized(900, 600);
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let before = app.tabs[i].sources.clone();
  app.open_form(Some(i));
  // tab: twitch field, then its +
  app.form_key(Key::Named(NamedKey::Tab), None);
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Plus(0));
  // letters are keys on a +, not text
  app.form_key(Key::Character("x"), Some("x"));
  assert!(app.form.as_ref().unwrap().extras.is_empty() && app.form.as_ref().unwrap().fields[0].text == "fo_one");
  app.form_key(Key::Named(NamedKey::Enter), None);
  let f = app.form.as_ref().unwrap();
  assert_eq!(f.extras.len(), 1, "enter on the + adds a row");
  assert_eq!(f.at(), Stop::Extra(0), "and stands in it");
  for c in "new_leg".chars() {
    let s = c.to_string();
    app.form_key(Key::Character(&s), Some(&s));
  }
  app.redraw();
  app.form_key(Key::Named(NamedKey::Enter), None);
  assert!(app.form.is_none(), "enter saves");
  let now = &app.tabs.iter().find(|t| &*t.name == "fo_one").unwrap().sources;
  for s in &before {
    assert!(now.contains(s), "the old leg {s:?} is kept");
  }
  assert!(now.iter().any(|s| &*s.1 == "new_leg"), "the new one is added: {now:?}");
}

#[test]
fn backspace_in_an_empty_extra_row_takes_it_away() {
  let mut app = App::new(Net::tap().0, vec!["fo_one".into(), "x_q".into()], false);
  app.resized(900, 600);
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.open_form(Some(i));
  app.form.as_mut().unwrap().add_extra(0);
  app.form_key(Key::Named(NamedKey::Backspace), None);
  let f = app.form.as_ref().unwrap();
  assert!(f.extras.is_empty());
  assert_eq!(f.at(), crate::model::chan::Stop::Field(0));
}

#[test]
fn the_edit_panel_prints_no_key_hint_line() {
  for i in 0..crate::i18n::lang::CODES.len() {
    for k in ["ui.form.hint_buttons", "ui.form.hint_fields", "ui.form.hint_more"] {
      assert!(crate::i18n::raw(i, k).is_none(), "{} still has {k}", crate::i18n::lang::CODES[i]);
    }
  }
}
