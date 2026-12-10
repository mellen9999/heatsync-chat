// the one-look sweep: the desktop's screens drawn headless, to compare with the site's chat tile.
// HSC_PNG=/tmp/claude-1000/onelook/desk cargo test -j2 --release onelook_shots writes <prefix>-main.png ...
use super::*;
use crate::model::message::{Kind, Message, Notice, flag};
use crate::ui::theme;

pub(super) fn png(c: &crate::ui::canvas::Canvas, path: &str) {
  let mut raw = Vec::with_capacity(c.px.len() * 3);
  c.px.iter().for_each(|p| raw.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
  let mut enc =
    png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).unwrap()), c.w as u32, c.h as u32);
  enc.set_color(png::ColorType::Rgb);
  enc.set_depth(png::BitDepth::Eight);
  enc.write_header().unwrap().write_image_data(&raw).unwrap();
}

fn said(plat: Platform, id: &str, nick: &str, color: u32, body: &str) -> Message {
  let mut m = Message::system(now_ms(), plat, body);
  m.kind = Kind::Chat;
  m.id = id.into();
  m.nick = nick.into();
  m.login = nick.to_lowercase().into();
  m.color = color;
  m
}

pub(super) fn scene() -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["xqc".into(), "kaicenat".into(), "forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(900, 640);
  app.relayout_body();
  let t = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
  let (xqc, kai) = (t(&app, "xqc"), t(&app, "kaicenat"));
  app.select(kai);
  let tw = Platform::Twitch;
  app.on_chat("kaicenat", Chat::Msg(said(tw, "1", "averycool", 0xffff00, "Kai")));
  app.on_chat("kaicenat", Chat::Msg(said(tw, "2", "idk_82o1", 0xff00ff, "!followage")));
  let mut r = said(tw, "3", "Fossabot", 0x8888ff, "@idk_82o1 has been following for 2 years");
  r.reply_to = Some("idk_82o1".into());
  r.reply_text = Some("!followage".into());
  app.on_chat("kaicenat", Chat::Msg(r));
  app.on_chat("kaicenat", Chat::Msg(said(tw, "4", "averycool", 0xffff00, "Meeeeee")));
  let mut sub = Message::system(now_ms(), tw, "★ tico_xo subscribed at Tier 1. They've subscribed for 19 months!");
  sub.extra().notice = Notice::Sub;
  app.on_chat("kaicenat", Chat::Msg(sub));
  let mut first = said(tw, "5", "newbie", 0x00ff00, "hi first time here");
  first.flags |= flag::FIRST;
  app.on_chat("kaicenat", Chat::Msg(first));
  let mut me = said(tw, "6", "bob", 0x00ffff, "@mellen look at this");
  me.flags |= flag::ALERT;
  app.on_chat("kaicenat", Chat::Msg(me));
  app.on_chat(
    "kaicenat",
    Chat::Msg(said(Platform::Kick, "7", "bmac2525", 0x00ff00, "prob a break. until a new contract")),
  );
  app.on_chat("kaicenat", Chat::Msg(said(tw, "8", "sun_tres", 0xff8700, "yo chat")));
  app.on_chat("xqc", Chat::Msg(said(tw, "9", "x", 0xff0000, "unread in xqc")));
  let _ = xqc;
  for t in &mut app.tabs {
    t.view.resize(900);
  }
  app.redraw();
  app
}

fn shot(app: &App, name: &str) {
  if let Some(p) = std::env::var_os("HSC_PNG") {
    png(&app.canvas, &format!("{}-{name}.png", p.to_string_lossy()));
  }
}

#[test]
fn onelook_shots() {
  let mut app = scene();
  shot(&app, "main");
  // the chat is bottom-anchored: a line near the bottom of the chat area
  let chat = app.chat_area();
  app.pointer = (chat.x + 100, chat.bottom() - 70);
  app.right_click();
  app.redraw();
  shot(&app, "rowmenu");
  app.close_menu();
  app.redraw();
  let r = app.bar();
  app.pointer = (r.x + 60, r.y + 5);
  app.right_click();
  app.redraw();
  shot(&app, "tabmenu");
  app.close_tab_menu();
  app.find_open();
  app.redraw();
  shot(&app, "find");
}

// the site's composer prompt ("log in to chat - your emotes in every chat, free") is white, not dim: past
// the link's own words ("ctrl-l log in"), the rest of the prompt reaches full white somewhere
#[test]
fn the_composer_prompt_is_white_like_the_sites() {
  let app = scene();
  let r = app.input_area();
  let c = &app.canvas;
  let tail = (r.y..r.bottom()).flat_map(|y| (r.x + 140..r.x + 250).map(move |x| c.px[(y * c.w + x) as usize]));
  let peak = tail.filter(|p| p >> 16 & 255 == (p & 255)).map(|p| p & 255).max().unwrap_or(0);
  assert!(peak >= 0xf0, "the prompt tops out at {peak:#x}: dim");
}

// tabs that don't fit wrap, and the chat starts under the second line of them
#[test]
fn the_chat_starts_under_the_second_line_of_tabs() {
  let (net, _asked) = Net::tap();
  let names: Vec<Box<str>> = (0..14).map(|i| format!("channel{i}").into()).collect();
  let mut app = App::new(net, names, false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(420, 300);
  app.relayout_body();
  app.bar_dirty = true;
  app.redraw();
  let line = app.res.text.line_px as i32;
  assert!(app.bar_rows >= 2, "{} lines", app.bar_rows);
  assert_eq!(app.bar().h, crate::ui::tab_bar::height(line, app.bar_rows));
  assert_eq!(app.body().y, app.bar().h);
  assert!(app.chat_area().y >= app.bar().bottom(), "the chat is below every line of tabs");
  assert!(app.bar_hits.iter().all(|r| app.bar().intersect(*r) == *r), "every hit in the bar");
}

// a live 7tv edit is the room's own news: an olive row (the site's event-emote), its label yellow, the emote
// words white, the editor's name on a black cutout, and no cutout at all when the event names no editor. it
// comes from the room's 7tv set, not from a platform, so it wears no [T] in a kick tab
fn edit_room(spec: &str, key: &str, body: serde_json::Value) -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec![spec.into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(900, 300);
  app.relayout_body();
  let i = app.tabs.iter().position(|t| t.sources.iter().any(|s| &*s.1 == key)).unwrap();
  app.select(i);
  let (_, d) = crate::emotes::live::parse(&body).unwrap();
  app.on_net(NetEvent::EmoteDelta(key.into(), d));
  app.tabs[i].view.resize(900);
  app.redraw();
  shot(&app, "7tv");
  app
}

// every pixel of the olive rows in the chat area
fn olive_rows(app: &App) -> Vec<u32> {
  let (c, r) = (&app.canvas, app.chat_area());
  let probe = r.x + r.w * 3 / 4;
  (r.y..r.bottom())
    .filter(|&y| c.px[(y * c.w + probe) as usize] == theme::fill_olive())
    .flat_map(|y| (r.x..r.right()).map(move |x| c.px[(y * c.w + x) as usize]))
    .collect()
}

// text is antialiased on the fill, so a colour is counted by what it is, not by exact pixels
fn count(px: &[u32], is: impl Fn(i32, i32, i32) -> bool) -> usize {
  px.iter().filter(|&&p| is((p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32)).count()
}

type Is = fn(i32, i32, i32) -> bool;

fn yellow(r: i32, g: i32, b: i32) -> bool {
  r >= 0xc0 && g >= 0xc0 && b < 0x40
}

fn white(r: i32, g: i32, b: i32) -> bool {
  r >= 0xc0 && g >= 0xc0 && b >= 0xc0
}

fn black(r: i32, g: i32, b: i32) -> bool {
  r + g + b == 0
}

fn add(actor: Option<&str>) -> serde_json::Value {
  let mut b = serde_json::json!({"id": "SET1", "pushed": [{"key": "emotes", "value": {"id": "A1", "name": "cat"}}]});
  if let Some(a) = actor {
    b["actor"] = serde_json::json!({"display_name": a});
  }
  b
}

#[test]
fn a_7tv_row_reads_white_words_on_a_yellow_label_and_no_empty_name_head() {
  let app = edit_room("kick:xqc", "xqc", add(None));
  let px = olive_rows(&app);
  assert!(!px.is_empty(), "the row is olive");
  assert!(count(&px, yellow) > 0, "the label is yellow");
  assert!(count(&px, white) > 0, "the emote's name is white");
  assert_eq!(count(&px, black), 0, "no editor named: no cutout");
  // and no blank where the name would be: the first word starts at the row's own padding
  let (c, r) = (&app.canvas, app.chat_area());
  let left = (r.y..r.bottom())
    .filter(|&y| c.px[(y * c.w + r.x + r.w * 3 / 4) as usize] == theme::fill_olive())
    .flat_map(|y| (r.x + 4..r.right()).map(move |x| (x, y)))
    .filter(|&(x, y)| c.px[(y * c.w + x) as usize] != theme::fill_olive())
    .map(|(x, _)| x - r.x)
    .min()
    .unwrap();
  assert!(left <= 2 + theme::PAD_X as i32 + 3, "the words start {left}px in: a blank head is in front");
}

#[test]
fn a_7tv_row_names_its_editor_on_a_black_cutout() {
  let app = edit_room("kick:xqc", "xqc", add(Some("Ed")));
  let px = olive_rows(&app);
  assert!(count(&px, black) > 0, "the editor's name sits on a cutout");
  assert!(count(&px, yellow) > 0, "the label is yellow");
  let bare = olive_rows(&edit_room("kick:xqc", "xqc", add(None)));
  assert!(count(&px, white) > count(&bare, white), "the editor's name is drawn, white, on top of the emote's");
}

#[test]
fn a_7tv_row_wears_no_platform_mark_in_any_tab() {
  for (spec, key) in [("kick:xqc", "xqc"), ("forsen", "forsen")] {
    let px = olive_rows(&edit_room(spec, key, add(None)));
    let marks: [(&str, Is); 3] =
      [("T", |r, _, b| b > r + 0x10), ("K", |r, g, _| g > r + 0x30), ("Y", |r, g, _| r > g + 0x30)];
    for (name, is) in marks {
      assert_eq!(count(&px, is), 0, "[{name}] on a 7tv row in {spec}");
    }
  }
}
