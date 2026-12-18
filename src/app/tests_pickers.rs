// the whole app headless, part 2: cards, chat logs, the emoji and gif pickers

use super::*;
use crate::model::message::Message;
use crate::model::picker::Focus;
use crate::net::Cmd;
use winit::keyboard::Key;
use winit::keyboard::NamedKey;

pub(super) fn dump_frame(app: &App) {
  if let Some(path) = std::env::var_os("HSC_DUMP") {
    let c = &app.canvas;
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(path, out);
  }
}

// `:smi` lists emotes first, then emoji (glyph and :shortcode:); picking puts the glyph in the box;
// a typed :shortcode: becomes the glyph on send. HSC_DUMP=$d/x.ppm (the list) ... cargo test -j2
// --release headless_picker_emoji
// a stream line made before the streamer is known gets their color and twitch id when a lookup or the
// followed colors land; the frame's own color is never overruled; followed colors beat chat's
#[test]
fn stream_lines_resolve_late() {
  use crate::model::card::Info;
  use crate::model::color;
  use crate::model::stream_events::{Line, Tone};
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  let line = |ch: &str, color| Line {
    platform: Platform::Twitch,
    channel: ch.into(),
    text: "x".into(),
    tone: Tone::Switch,
    name: ch.into(),
    color,
    user_id: None,
    verb: "◆ switched to ".into(),
    game: "Chess".into(),
  };
  let ft = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  let last = |app: &App| app.tabs[ft].view.last_msg().map(|m| (m.color, m.user_id.to_string())).unwrap();
  app.on_stream(line("knut", None));
  app.on_stream(line("framed", Some(0x00ff00)));
  let framed = last(&app);
  assert_eq!(framed.0, color::readable(0x00ff00));
  app.tabs[ft].view.restyle_late(|_, _| (1, None));
  assert_eq!(last(&app), framed, "a frame's own color is not late");
  // before: palette color, no id
  app.on_stream(line("knut", None));
  let before = last(&app);
  assert_eq!(before, (color::readable(color::default_for("knut")), String::new()));
  // a lookup lands: chat's color + the id for badges and paints
  let info = Info { color: Some(0xff0000), twitch_id: Some(4242), ..Info::default() };
  app.learn_card(Platform::Twitch, "knut", Ok(info));
  assert_eq!(last(&app), (color::readable(0xff0000), "4242".to_string()));
  // followed colors outrank it
  app.on_follow_colors(vec![("knut".into(), 0x00ffff)]);
  assert_eq!(last(&app), (color::readable(0x00ffff), "4242".to_string()));
  // and a brand-new line follows the same chain
  app.on_stream(line("knut", None));
  assert_eq!(last(&app), (color::readable(0x00ffff), "4242".to_string()));
}

#[test]
fn a_height_only_resize_paints_the_chat_again() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(420, 300);
  let chat = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(chat);
  for n in 0..40 {
    app.tabs[chat].chat().push(Message::system(now_ms(), Platform::Twitch, format!("line {n} with some words")));
  }
  app.redraw();
  let lit = |app: &App| {
    let a = app.chat_area();
    (a.y..a.bottom())
      .flat_map(|y| (a.x..a.right()).map(move |x| (x, y)))
      .filter(|&(x, y)| app.canvas.px[(y * app.canvas.w + x) as usize] != 0)
      .count()
  };
  let before = lit(&app);
  assert!(before > 500, "the chat drew ({before} px)");
  // a new window tiles beside this one: same width, shorter
  app.resized(420, 240);
  app.redraw();
  assert!(lit(&app) > 300, "the chat paints again after a height-only resize, not only its animations");
}

#[test]
fn the_card_asks_for_pronouns_once_and_shows_the_answer_beside_the_name() {
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.set.pronouns = true;
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let chat = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(chat);
  let person = |login: &str, uid: &str| {
    let mut m = Message::system(now_ms(), Platform::Twitch, "hi");
    m.kind = crate::model::message::Kind::Chat;
    (m.login, m.nick, m.user_id) = (login.into(), login.into(), uid.into());
    m
  };
  let alice = person("alice", "42");
  let who = app.subject_of(&alice).expect("a chatter");
  let drain = |asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
    std::iter::from_fn(|| asked.try_recv().ok())
      .filter_map(|c| if let Cmd::Pronouns(u) = c { Some(u) } else { None })
      .collect::<Vec<_>>()
  };
  app.open_card(who.clone());
  assert_eq!(drain(&mut asked), vec![42], "her line's twitch id is asked about, at once");
  assert_eq!(app.pronouns_of(app.card_twitch_id()), None, "nothing shows until it lands");
  app.on_net(NetEvent::Pronouns(42, Ok(Some("she/they".into()))));
  assert_eq!(app.pronouns_of(app.card_twitch_id()), Some("she/they"));
  app.redraw();
  // closed and opened again: the answer is kept, nothing is asked
  app.close_card();
  app.open_card(who);
  assert!(drain(&mut asked).is_empty());
  // switched off: nothing shows, nobody new is asked about
  app.set.pronouns = false;
  assert_eq!(app.pronouns_of(app.card_twitch_id()), None);
  app.open_card(app.subject_of(&person("bob", "43")).unwrap());
  assert!(drain(&mut asked).is_empty(), "bob is never asked about");
}

#[test]
fn chat_logs_left_open_on_one_tab_keep_their_keys_to_that_tab() {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into(), "xqc".into()], false);
  (app.set.vi, app.mode) = (true, Mode::Normal);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let tab = |app: &App, n: &str| app.tabs.iter().position(|t| &*t.name == n).unwrap();
  let (a, b) = (tab(&app, "forsen"), tab(&app, "xqc"));
  let line = |id: &str| {
    let mut m = Message::system(now_ms(), Platform::Twitch, "hello");
    m.kind = crate::model::message::Kind::Chat;
    (m.id, m.login, m.nick) = (id.into(), "bob".into(), "bob".into());
    m
  };
  app.select(a);
  app.tabs[a].chat().push(line("1"));
  let who = app.subject_of(&line("1")).unwrap();
  app.logs_open(&who);
  assert!(app.logs_shown().is_some());
  // off to another tab without closing them: its lines answer r and m as always
  app.select(b);
  app.tabs[b].chat().push(line("2"));
  app.redraw();
  assert!(app.logs_shown().is_none());
  app.on_key(Key::Character("v"), Some("v"));
  app.on_key(Key::Character("r"), Some("r"));
  assert_eq!(app.reply.as_ref().map(|r| &*r.id), Some("2"), "r replies here, it doesn't refresh the hidden logs");
  app.mode = Mode::Normal;
  app.on_key(Key::Character("m"), Some("m"));
  assert!(app.pop().is_some(), "the line menu opens");
  app.close_pop();
  assert!(!app.hint().contains("y copy link"), "the box speaks for this tab");
  // back on their tab they are as left, and their keys work
  app.select(a);
  assert!(app.logs_shown().is_some());
  app.on_key(Key::Character("q"), Some("q"));
  assert!(app.logs.is_none() && app.tabs[a].under.is_none(), "q closes them");
}

#[test]
fn headless_picker_emoji() {
  use crate::emotes::{Emote, Provider};
  use crate::model::suggest::Kind as S;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  let e = |url: &str| Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(None, Provider::SevenTv, [("smirkCat".into(), e("https://cdn.7tv.app/emote/a/1x.webp"))].into());
  let chat = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(chat);
  app.enter_insert();
  let key = |app: &mut App, k: NamedKey| app.key_insert(Key::Named(k), None);
  app.line.insert("so :smi");
  app.input_dirty = true;
  app.redraw();
  let s = app.sug.list.as_ref().expect("the list opens");
  assert_eq!(s.kind, S::Emote);
  assert_eq!(&*s.items[0].name, "smirkCat", "emotes first, like the ext");
  let first_emoji = s.items.iter().position(|p| p.code.is_some()).expect("emoji follow");
  assert!(first_emoji >= 1);
  assert_eq!(s.items[first_emoji].code, Some("smile"), "shortest prefix first");
  assert!(app.over_input && !app.sug.rows.is_empty());
  dump_frame(&app);
  // the glyph is what goes in the box
  app.sug.list.as_mut().unwrap().sel = first_emoji;
  key(&mut app, NamedKey::Enter);
  assert_eq!(app.line.text, "so 😄 ");
  assert!(app.line.chips.is_empty(), "an emoji is text, not a picture chip");
  assert!(app.complete.as_ref().and_then(|c| c.tip()).unwrap().contains(":smile:"), "the tip names the code");
  // tab with a bare :word cycles emoji too
  app.line.take();
  app.complete = None;
  app.line.insert(":joy");
  app.tab_complete(false);
  assert!(app.line.text.starts_with('😂'), "{}", app.line.text);
  // send turns shortcodes into glyphs
  app.complete = None;
  app.line.take();
  app.line.insert("gg :fire: :100: :nope:");
  while asked.try_recv().is_ok() {}
  app.send();
  let sent = std::iter::from_fn(|| asked.try_recv().ok()).find_map(|c| match c {
    Cmd::Send { text, .. } => Some(text),
    _ => None,
  });
  assert_eq!(sent.as_deref(), Some("gg 🔥 💯 :nope:"));
}

// the picker's gifs tab: ctrl-tab / [ ] switch, typing asks heatsync after a rest (old answers drop),
// an answer fills a grid of stills, the rested pick plays, enter inserts the link and keeps recents.
// HSC_DUMP=$d/x.ppm (the grid) ... cargo test -j2 --release headless_picker_gifs
#[test]
fn headless_picker_gifs() {
  use crate::images::decode::{Decoded, Frame};
  use crate::model::gifs;
  use crate::model::picker::Tab;
  use crate::net::social;
  use serde_json::json;
  crate::store::remove("recent-gifs");
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 400);
  let chat = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(chat);
  app.enter_insert();
  let gif_asks = |asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
    std::iter::from_fn(|| asked.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::Gifs { q, epoch }) => Some((q, epoch)),
        _ => None,
      })
      .collect::<Vec<_>>()
  };
  let page = |tag: &str, n: u32| {
    let rows: Vec<_> = (0..n)
      .map(|i| {
        json!({"id": i, "provider": "giphy", "label": format!("{tag} {i}"),
        "url": format!("https://media.giphy.com/media/{tag}{i}/giphy.gif"),
        "preview": format!("https://media.giphy.com/media/{tag}{i}/200_s.gif"),
        "animated": format!("https://media.giphy.com/media/{tag}{i}/200.gif")})
      })
      .collect();
    gifs::parse(&json!({"gifs": rows, "library": {"state": "ready", "indexed": 9}}))
  };
  // every picture asked for lands as a flat tile, one color per url
  let land = |app: &mut App, asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| -> Vec<String> {
    let mut urls = Vec::new();
    for _ in 0..3 {
      app.redraw();
      let wanted: Vec<_> = std::iter::from_fn(|| asked.try_recv().ok())
        .filter_map(|c| if let Cmd::Image(id, url, target) = c { Some((id, url, target)) } else { None })
        .collect();
      if wanted.is_empty() {
        break;
      }
      for (id, url, target) in wanted {
        let tone = url.bytes().fold(60u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
        let px = [(tone & 0xff) as u8 | 0x40, (tone >> 8 & 0xff) as u8 | 0x40, (tone >> 16 & 0xff) as u8 | 0x40, 255];
        let d = Decoded { w: 80, h: 45, frames: vec![Frame { rgba: px.repeat(80 * 45).into(), delay_ms: 0 }] };
        urls.push(url.to_string());
        app.res.images.loaded(id, target, Ok(d));
      }
    }
    urls
  };
  app.toggle_picker();
  assert_eq!(app.picker.as_ref().unwrap().tab, Tab::Emotes);
  // grid focus: ] goes to gifs; a cold box with no recents asks for the top list at once
  app.picker.as_mut().unwrap().focus = Focus::Grid;
  app.picker_key(Key::Character("]"), Some("]"));
  assert_eq!(app.picker.as_ref().unwrap().tab, Tab::Gifs);
  let top = gif_asks(&mut asked);
  assert_eq!(top.len(), 1, "{top:?}");
  assert_eq!(&*top[0].0, "");
  app.redraw();
  assert_eq!(app.picker.as_ref().unwrap().note, "searching…");
  // a stale answer (older epoch) is dropped; the right one fills the grid
  app.on_net(NetEvent::Gifs { epoch: top[0].1 + 7, q: "".into(), res: Ok(page("old", 3)) });
  assert!(app.picker.as_ref().unwrap().selected_gif().is_none());
  app.on_net(NetEvent::Gifs { epoch: top[0].1, q: "".into(), res: Ok(page("top", 24)) });
  assert_eq!(app.picker.as_ref().unwrap().selected_gif().map(|g| &*g.label), Some("top 0"));
  assert!(app.picker.as_ref().unwrap().note.is_empty());
  // typing asks once after a rest, not per key; a bad answer says why
  app.picker.as_mut().unwrap().focus = Focus::Search;
  for c in ["c", "a", "t"] {
    app.picker_key(Key::Character(c), Some(c));
  }
  assert!(gif_asks(&mut asked).is_empty(), "nothing before the rest is over");
  app.gifs_tick(Instant::now() + Duration::from_secs(1));
  let ask = gif_asks(&mut asked);
  assert_eq!(ask.len(), 1);
  assert_eq!(&*ask[0].0, "cat");
  app.on_net(NetEvent::Gifs {
    epoch: ask[0].1,
    q: "cat".into(),
    res: Err(gifs::Fail::of(429, &json!({"resetAt": now_ms() + 7_500}), now_ms())),
  });
  assert!(app.picker.as_ref().unwrap().note.contains("wait 8s"), "{}", app.picker.as_ref().unwrap().note);
  // the same text tries again on the next change
  app.picker_key(Key::Named(NamedKey::Backspace), None);
  app.picker_key(Key::Character("t"), Some("t"));
  app.gifs_tick(Instant::now() + Duration::from_secs(1));
  let ask = gif_asks(&mut asked);
  assert_eq!(ask.len(), 1);
  app.on_net(NetEvent::Gifs { epoch: ask[0].1, q: "cat".into(), res: Ok(page("cat", 24)) });
  // the grid paints stills for what is in view; the selected one has not started to play
  let urls = land(&mut app, &mut asked);
  assert!(!urls.is_empty() && urls.len() <= 24, "{}", urls.len());
  assert!(
    urls.iter().all(|u| u.starts_with("https://heatsync.org/api/img?url=") && u.contains("200_s.gif")),
    "{urls:?}"
  );
  dump_frame(&app);
  // a rested pick asks for its moving picture, once
  app.picker_key(Key::Named(NamedKey::ArrowRight), None);
  app.gifs_tick(Instant::now() + Duration::from_secs(1));
  assert!(app.picker.as_ref().unwrap().hot);
  let moving = land(&mut app, &mut asked);
  assert_eq!(moving.len(), 1, "{moving:?}");
  assert!(moving[0].contains("%2F200.gif"), "{moving:?}");
  // the same search again comes from the cache, no request
  app.picker.as_mut().unwrap().clear_query();
  app.picker_changed();
  app.gifs_tick(Instant::now() + Duration::from_secs(1));
  assert_eq!(app.picker.as_ref().unwrap().selected_gif().map(|g| &*g.label), Some("top 0"), "the top list, cached");
  app.picker.as_mut().unwrap().type_str("cat");
  app.picker_changed();
  app.gifs_tick(Instant::now() + Duration::from_secs(1));
  assert!(gif_asks(&mut asked).is_empty());
  assert_eq!(app.picker.as_ref().unwrap().selected_gif().map(|g| &*g.label), Some("cat 0"));
  // enter puts the link in the box, closes, and remembers it
  app.picker_key(Key::Named(NamedKey::ArrowRight), None);
  app.picker_key(Key::Named(NamedKey::Enter), None);
  assert!(app.picker.is_none());
  assert_eq!(app.line.text, "https://media.giphy.com/media/cat1/giphy.gif ");
  assert_eq!(app.gifs.recent.as_ref().map(|r| r.len()), Some(1));
  // reopening: the box is on the gifs you sent, no request; ctrl-tab goes back to emotes
  app.line.take();
  app.toggle_picker();
  app.picker_tab(Some(Tab::Gifs));
  assert!(gif_asks(&mut asked).is_empty());
  let g = app.picker.as_ref().unwrap().selected_gif().cloned().unwrap();
  assert_eq!(&*g.url, "https://media.giphy.com/media/cat1/giphy.gif");
  app.redraw();
  app.picker_tab(Some(Tab::Emotes));
  assert_eq!(app.picker.as_ref().unwrap().tab, Tab::Emotes);
  app.close_picker();
  assert!(app.gifs.due().is_none());
}

// ---- the picker's catalog search ----

mod catalog_search {
  use super::*;
  use crate::emotes::{Emote, Provider};
  use crate::model::catalog::{Hit, Page, Source};
  use crate::model::picker::Sec;
  use crate::model::picker_search::Prefs;
  use crate::net::NetEvent;
  use crate::net::emote_ops::EmoteCmd;
  use winit::keyboard::ModifiersState;

  fn sign_in(app: &mut App) {
    app.me = Some(crate::net::auth::Me {
      username: "mellen".into(),
      platform: "twitch".into(),
      twitch: Some("mellen".into()),
      twitch_id: Some(1),
      names: vec!["mellen".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
  }

  fn hit(name: &str, id: &str, source: Source) -> Hit {
    let url = match source {
      Source::Heatsync => format!("https://cdn.heatsync.org/e/{id}.webp"),
      _ => format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
    };
    Hit { name: name.into(), url: url.into(), source, zero_width: false }
  }

  fn page(hits: Vec<Hit>, more: bool) -> Page {
    Page { hits, more }
  }

  fn asks(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter(|c| matches!(c, Cmd::PickerSearch { .. } | Cmd::Emote(_) | Cmd::Send { .. }))
      .collect()
  }

  fn type_word(app: &mut App, w: &str) {
    for c in w.chars() {
      let s = c.to_string();
      app.picker_key(Key::Character(&s), Some(&s));
    }
  }

  fn shown(app: &App) -> Vec<(Sec, String)> {
    let p = app.picker.as_ref().unwrap();
    (0..p.len()).map(|i| p.item(i).map(|it| (it.sec, it.name.to_string())).unwrap()).collect()
  }

  fn epoch_of(c: &[Cmd]) -> u32 {
    match c {
      [Cmd::PickerSearch { epoch, .. }] => *epoch,
      other => panic!("one picker search, got {}", other.len()),
    }
  }

  fn answer(app: &mut App, epoch: u32, pages: [Option<Page>; 4]) {
    app.on_net(NetEvent::PickerSearch { epoch, pages });
  }

  // a word typed in the picker lists your local emotes in the order tab steps through them (the emote
  // law's offer), so the first tile is the emote typing the word sends. the sections' order (yours a-z,
  // the channel a-z, the globals a-z) put a longer name that merely holds the word first
  #[test]
  fn a_typed_word_lists_local_emotes_in_tabs_order() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    sign_in(&mut app);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.canvas.resize(720, 360);
    let e = |id: &str| Emote {
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    };
    let room = [("azqKEKb".into(), e("LONG")), ("zqkek".into(), e("TWIN")), ("zqKEK".into(), e("ROOM"))];
    app.res.emotes.set(Some("forsen"), Provider::SevenTv, room.into());
    app.res.emotes.set(None, Provider::SevenTv, [("zqKEKW".into(), e("GLOB"))].into());
    let tab: Vec<String> =
      app.candidates("zqKEK", false).into_iter().filter(|c| c.emote).map(|c| c.name.into()).collect();
    assert_eq!(tab.len(), 4, "setup: tab offers all four");
    assert_eq!(tab[..2], ["zqKEK", "zqkek"], "setup: the name typed, then its case twin");
    app.toggle_picker();
    type_word(&mut app, "zqKEK");
    let names: Vec<String> = shown(&app).into_iter().map(|(_, n)| n).collect();
    assert_eq!(names, tab, "the picker's order is tab's");
    let what = app.picker.as_ref().unwrap().selected_what();
    assert_eq!(what, Some("channel · 7tv users"), "the footer says where it sits and who sees it");
    // HSC_DUMP=$d/x.ppm cargo test -j2 --release a_typed_word_lists: one "emotes 4" list, the footer line
    app.redraw();
    dump_frame(&app);
    // typed the other way round, the twin leads
    app.picker_key(Key::Named(NamedKey::Escape), None);
    type_word(&mut app, "zqkek");
    assert_eq!(shown(&app)[0].1, "zqkek");
  }

  // typing rests 200ms and asks once; local matches stay first; the answer is ranked under them; a stale
  // answer is dropped; picking a catalog tile puts the name in the box and sending it adds it, once
  #[test]
  fn typing_searches_the_catalogs_and_a_pick_is_added_on_send() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    sign_in(&mut app);
    let e = Emote {
      url: "https://cdn.7tv.app/emote/LOCAL/1x.webp".into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    };
    app.res.emotes.set(None, Provider::SevenTv, [("zzkekLocal".into(), e)].into());
    app.toggle_picker();
    type_word(&mut app, "zzk");
    assert!(app.pick_due.is_some(), "a rest is running");
    assert!(asks(&mut rx).is_empty(), "nothing is asked before the rest is over");
    app.picker_search_tick();
    let sent = asks(&mut rx);
    let epoch = epoch_of(&sent);
    assert!(matches!(&sent[0], Cmd::PickerSearch { q, page: 1, ask: [true, true, true, true], .. } if &**q == "zzk"));
    assert_eq!(app.picker.as_ref().unwrap().note, "searching…");
    // a stale answer changes nothing
    answer(
      &mut app,
      epoch.wrapping_add(5),
      [Some(page(vec![hit("zzkOld", "o", Source::SevenTv)], false)), None, None, None],
    );
    assert_eq!(shown(&app), [(Sec::Global, "zzkekLocal".into())]);
    let stv = page(
      vec![
        hit("zzkekLocal", "OTHER", Source::SevenTv),
        hit("zzkWide", "w", Source::SevenTv),
        hit("zzk", "x", Source::SevenTv),
      ],
      false,
    );
    let hs = page(vec![hit("zzkHs", "h", Source::Heatsync)], false);
    answer(&mut app, epoch, [Some(stv), None, Some(page(vec![], false)), Some(hs)]);
    assert_eq!(
      shown(&app),
      [
        (Sec::Global, "zzkekLocal".into()),
        (Sec::Remote, "zzk".into()),
        (Sec::Remote, "zzkWide".into()),
        (Sec::Remote, "zzkHs".into())
      ],
      "local first; a remote tile under a name you already have is not offered"
    );
    assert!(app.picker.as_ref().unwrap().note.is_empty());
    // everything fit and no provider has more: nothing else is asked
    assert!(asks(&mut rx).is_empty());
    // typing on hides the remote tiles at once
    type_word(&mut app, "e");
    assert!(shown(&app).iter().all(|t| t.0 == Sec::Global));
    // back to the word: it is asked again, and pick zzkWide
    app.picker_key(Key::Named(NamedKey::Backspace), None);
    app.picker_search_tick();
    let epoch = epoch_of(&asks(&mut rx));
    answer(&mut app, epoch, [Some(page(vec![hit("zzkWide", "w", Source::SevenTv)], false)), None, None, None]);
    let at = shown(&app).iter().position(|t| t.1 == "zzkWide").expect("the tile is back");
    app.picker.as_mut().unwrap().sel = at;
    app.picker_key(Key::Named(NamedKey::Enter), None);
    assert!(app.picker.is_none());
    assert!(app.line.text.starts_with("zzkWide"));
    assert!(app.line.chips.contains("zzkWide"));
    assert_eq!(app.box_url("zzkWide").as_deref(), Some("https://cdn.7tv.app/emote/w/1x.webp"));
    app.line.insert("hello zzkWide zzkWide");
    app.send();
    let sent = asks(&mut rx);
    let adds: Vec<_> = sent
      .iter()
      .filter_map(|c| if let Cmd::Emote(EmoteCmd::Add { name, url, .. }) = c { Some((&**name, &**url)) } else { None })
      .collect();
    assert_eq!(adds, [("zzkWide", "https://cdn.7tv.app/emote/w/1x.webp")]);
  }

  // PRIVACY INVARIANT: a word that is only in a catalog search result (and even one you picked, before it
  // is sent) never becomes an emote in a chat line: the sender's own inventory is the only source
  #[test]
  fn a_catalog_only_word_never_renders_as_an_emote_in_chat() {
    use crate::emotes::resolve::find_word;
    use crate::model::message::{Kind, Message, Platform};
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    sign_in(&mut app);
    app.toggle_picker();
    type_word(&mut app, "zzonly");
    app.picker_search_tick();
    let epoch = epoch_of(&asks(&mut rx));
    let stv = page(vec![hit("zzonlyKek", "RK", Source::SevenTv)], false);
    let hs = page(vec![hit("zzonlyHs", "RH", Source::Heatsync)], false);
    answer(&mut app, epoch, [Some(stv), None, None, Some(hs)]);
    assert_eq!(shown(&app).iter().filter(|t| t.0 == Sec::Remote).count(), 2, "the search found them");
    let line = |who: &str, body: &str| {
      let mut m = Message::system(now_ms(), Platform::Twitch, "x");
      m.kind = Kind::Chat;
      m.nick = "bob".into();
      m.user_id = who.into();
      m.body = body.into();
      m
    };
    let resolves = |app: &mut App, who: &str, word: &str| {
      let m = line(who, word);
      find_word(&mut app.res.sources(), "forsen", &m, 0, word.len(), word).is_some()
    };
    // in the picker: other people's lines and your own
    for who in ["7", "1"] {
      assert!(!resolves(&mut app, who, "zzonlyKek") && !resolves(&mut app, who, "zzonlyHs"), "sender {who}");
    }
    // picked (so it is in the box and remembered for auto-add) but not sent: still plain text in chat
    let at = shown(&app).iter().position(|t| t.1 == "zzonlyKek").unwrap();
    app.picker.as_mut().unwrap().sel = at;
    app.picker_key(Key::Named(NamedKey::Enter), None);
    assert!(app.line.picks.get("zzonlyKek").is_some());
    for who in ["7", "1"] {
      assert!(!resolves(&mut app, who, "zzonlyKek"), "sender {who}, picked");
    }
    // and with the picker closed, its results are gone
    assert!(app.picker.is_none() && app.pick_due.is_none());
    // control: the sender's OWN inventory does make it one
    let row = serde_json::json!({"custom_name": "zzonlyKek", "url": "https://cdn.7tv.app/emote/RK/1x.webp",
      "width": 32, "height": 32, "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(7, "zzonlyKek", 0);
    app.res.senders.put(7, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    let mut m = line("7", "zzonlyKek");
    m.ts = now_ms();
    assert!(find_word(&mut app.res.sources(), "forsen", &m, 0, 9, "zzonlyKek").is_some());
    assert!(!resolves(&mut app, "8", "zzonlyKek"), "someone else's line");
  }

  // a grid that is not full asks for the next page until it is or the catalogs run out; only providers that
  // have more are asked; words the routes would refuse are never sent
  #[test]
  fn more_pages_follow_a_short_grid_and_bad_words_are_not_sent() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(420, 300);
    app.toggle_picker();
    type_word(&mut app, "k");
    assert!(app.pick_due.is_none(), "one letter is nothing to search");
    app.picker_key(Key::Named(NamedKey::Space), Some(" "));
    type_word(&mut app, "k");
    assert!(app.pick_due.is_none(), "a space in the word: not sent");
    app.picker.as_mut().unwrap().clear_query();
    type_word(&mut app, "zzm");
    app.picker_search_tick();
    let epoch = epoch_of(&asks(&mut rx));
    let stv = page(vec![hit("zzmA", "a", Source::SevenTv)], true);
    let ffz = page(vec![hit("zzmB", "b", Source::Ffz)], false);
    answer(&mut app, epoch, [Some(stv), None, Some(ffz), Some(page(vec![], false))]);
    let sent = asks(&mut rx);
    assert!(
      matches!(sent.as_slice(), [Cmd::PickerSearch { page: 2, ask: [true, false, false, false], .. }]),
      "page 2 from the one that has more"
    );
    let epoch = epoch_of(&sent);
    answer(&mut app, epoch, [Some(page(vec![hit("zzmC", "c", Source::SevenTv)], false)), None, None, None]);
    assert_eq!(shown(&app).len(), 3);
    assert!(asks(&mut rx).is_empty(), "done");
    // all of them down: said plainly
    app.picker.as_mut().unwrap().clear_query();
    type_word(&mut app, "zzq");
    app.picker_search_tick();
    let epoch = epoch_of(&asks(&mut rx));
    answer(&mut app, epoch, [None, None, None, None]);
    assert_eq!(app.picker.as_ref().unwrap().note, "can't reach the catalogs");
  }

  // part of a name finds it, from the middle too: the local tiles at once, the catalogs' by the same rule
  // (only the exact chip narrows to the whole name)
  #[test]
  fn part_of_a_name_finds_the_emote_exact_is_opt_in() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    let e = Emote {
      url: "https://cdn.7tv.app/emote/LOCAL/1x.webp".into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    };
    app.res.emotes.set(None, Provider::SevenTv, [("zzcLocalWide".into(), e)].into());
    app.toggle_picker();
    assert!(!Prefs::load().exact, "whole names only when asked");
    type_word(&mut app, "ocalw");
    let local: Vec<String> = shown(&app).into_iter().map(|(_, n)| n).collect();
    assert_eq!(local, ["zzcLocalWide"], "the local tile answers at once");
    app.picker_search_tick();
    let epoch = epoch_of(&asks(&mut rx));
    let stv = page(vec![hit("zzcLocalWide", "a", Source::SevenTv), hit("xxlocalwave", "b", Source::SevenTv)], false);
    answer(&mut app, epoch, [Some(stv), None, None, Some(page(vec![], false))]);
    let names: Vec<String> = shown(&app).into_iter().map(|(_, n)| n).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&"xxlocalwave".to_string()), "a catalog tile that holds the part is kept");
  }

  // every chip against the tiles on screen: your emote, the room's, and each catalog's hits. an off chip hides its
  // provider's tiles whatever section they are in (hs off still showed an H emote you hold); twitch's own has no chip
  #[test]
  fn each_chip_hides_its_providers_tiles_local_and_remote() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    let e = |url: &str| Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(
      None,
      Provider::SevenTv,
      [
        ("zzkLocal7".into(), e("https://cdn.7tv.app/emote/L7/1x.webp")),
        ("zzkLocalHs".into(), e("https://cdn.heatsync.org/uploads/l.webp")),
      ]
      .into(),
    );
    app.res.emotes.set(
      None,
      Provider::Ffz,
      [("zzkLocalFfz".into(), e("https://cdn.frankerfacez.com/emote/9/1"))].into(),
    );
    app.res.emotes.set(
      None,
      Provider::Bttv,
      [("zzkLocalBttv".into(), e("https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x.webp"))].into(),
    );
    app.res.emotes.set(
      None,
      Provider::Twitch,
      [("zzkNative".into(), e("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0"))].into(),
    );
    app.toggle_picker();
    type_word(&mut app, "zzk");
    // each catalog answers a word with one hit, only when it was asked (a flipped chip asks afresh)
    let settle = |app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>| {
      app.picker_search_tick();
      let c = asks(rx);
      let [Cmd::PickerSearch { epoch, ask, .. }] = &c[..] else { return };
      let ffz = Hit {
        name: "zzkRemFfz".into(),
        url: "https://cdn.frankerfacez.com/emote/8/1".into(),
        source: Source::Ffz,
        zero_width: false,
      };
      let bttv = Hit {
        name: "zzkRemBttv".into(),
        url: "https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2971/1x.webp".into(),
        source: Source::Bttv,
        zero_width: false,
      };
      let pages = [
        ask[0].then(|| page(vec![hit("zzkRem7", "r7", Source::SevenTv)], false)),
        ask[1].then(|| page(vec![bttv], false)),
        ask[2].then(|| page(vec![ffz], false)),
        ask[3].then(|| page(vec![hit("zzkRemHs", "rh", Source::Heatsync)], false)),
      ];
      app.on_net(NetEvent::PickerSearch { epoch: *epoch, pages });
    };
    settle(&mut app, &mut rx);
    let names = |app: &App| {
      let mut n: Vec<String> = shown(app).into_iter().map(|(_, n)| n).collect();
      n.sort();
      n
    };
    let all = [
      "zzkLocal7",
      "zzkLocalBttv",
      "zzkLocalFfz",
      "zzkLocalHs",
      "zzkNative",
      "zzkRem7",
      "zzkRemBttv",
      "zzkRemFfz",
      "zzkRemHs",
    ];
    assert_eq!(names(&app), all);
    // chip 0 = 7tv, 1 = bttv, 2 = ffz, 3 = hs: one off at a time, then back on; each hides exactly its own
    for (chip, gone) in [
      (0, ["zzkLocal7", "zzkRem7"]),
      (1, ["zzkLocalBttv", "zzkRemBttv"]),
      (2, ["zzkLocalFfz", "zzkRemFfz"]),
      (3, ["zzkLocalHs", "zzkRemHs"]),
    ] {
      app.picker_chip(chip);
      settle(&mut app, &mut rx);
      let want: Vec<&str> = all.iter().copied().filter(|n| !gone.contains(n)).collect();
      assert_eq!(names(&app), want, "chip {chip} off");
      app.picker_chip(chip);
      settle(&mut app, &mut rx);
      assert_eq!(names(&app), all, "chip {chip} back on");
    }
    // all four off: only the tile that has no chip
    for i in 0..4 {
      app.picker_chip(i);
    }
    settle(&mut app, &mut rx);
    assert_eq!(names(&app), ["zzkNative"]);
    // exact is the whole name only, and it still honours the chips
    app.picker_chip(4);
    assert!(names(&app).is_empty(), "exact: no tile is named zzk");
    app.picker_chip(4);
    for i in 0..4 {
      app.picker_chip(i);
    }
  }

  // the chips: 7tv bttv ffz hs exact. flipping one is kept on this machine, asks only the providers left on, and
  // exact narrows what is shown (local too) without a new request
  #[test]
  fn chips_choose_providers_are_kept_and_exact_narrows() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    let e = Emote {
      url: "https://cdn.7tv.app/emote/LOCAL/1x.webp".into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    };
    app.res.emotes.set(None, Provider::SevenTv, [("zzcLocal".into(), e)].into());
    app.toggle_picker();
    // alt-3 = ffz off
    app.mods = ModifiersState::ALT;
    app.picker_key(Key::Character("3"), Some("3"));
    app.mods = ModifiersState::empty();
    assert_eq!(Prefs::load().on, [true, true, false, true]);
    type_word(&mut app, "zzc");
    app.picker_search_tick();
    let sent = asks(&mut rx);
    let epoch = epoch_of(&sent);
    assert!(matches!(&sent[0], Cmd::PickerSearch { ask: [true, true, false, true], .. }));
    let stv = page(vec![hit("zzc", "a", Source::SevenTv), hit("zzcWide", "b", Source::SevenTv)], false);
    answer(&mut app, epoch, [Some(stv), None, None, Some(page(vec![], false))]);
    assert_eq!(shown(&app).len(), 3);
    // exact: only the name typed in full, nothing asked again
    app.picker_chip(4);
    assert!(Prefs::load().exact);
    assert_eq!(shown(&app), [(Sec::Remote, "zzc".into())]);
    assert!(asks(&mut rx).is_empty());
    app.picker_chip(4);
    assert_eq!(shown(&app).len(), 3);
    // a provider flipped back on asks afresh after the rest
    app.picker_chip(2);
    assert!(app.pick_due.is_some());
    app.picker_search_tick();
    assert!(matches!(&asks(&mut rx)[..], [Cmd::PickerSearch { page: 1, ask: [true, true, true, true], .. }]));
    // all off: the word is never sent
    for i in 0..4 {
      app.picker_chip(i);
    }
    assert!(app.pick_due.is_none() && asks(&mut rx).is_empty());
    assert_eq!(Prefs::load().on, [false; 4]);
  }

  // the here chip (alt-h, chip 5): the synced setting pickerRoomOnly. on, nothing is asked of the catalogs, the
  // answers already in are not drawn, the room's, the globals and yours stay and typing still filters them; the
  // provider chips do nothing. off again asks afresh. the setting changed from elsewhere (the account) moves
  // an open picker the same way
  #[test]
  fn the_here_chip_is_the_setting_and_asks_no_catalog() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    let e = Emote {
      url: "https://cdn.7tv.app/emote/LOCAL/1x.webp".into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    };
    app.res.emotes.set(None, Provider::SevenTv, [("zzhLocal".into(), e)].into());
    app.toggle_picker();
    type_word(&mut app, "zzh");
    app.picker_search_tick();
    let epoch = epoch_of(&asks(&mut rx));
    answer(&mut app, epoch, [Some(page(vec![hit("zzhRem", "r", Source::SevenTv)], false)), None, None, None]);
    assert_eq!(shown(&app).len(), 2, "the local tile and the catalog's");
    // alt-h: on. the setting is saved, the answer is gone, nothing is asked
    app.mods = ModifiersState::ALT;
    app.picker_key(Key::Character("h"), Some("h"));
    app.mods = ModifiersState::empty();
    assert!(app.set.picker_room_only && app.picker.as_ref().unwrap().prefs.here);
    assert_eq!(shown(&app), [(Sec::Global, "zzhLocal".into())]);
    assert!(app.pick_due.is_none() && asks(&mut rx).is_empty());
    // typing still filters the local tiles, and still asks nobody
    type_word(&mut app, "x");
    assert!(shown(&app).is_empty() && app.pick_due.is_none());
    app.picker_key(Key::Named(NamedKey::Backspace), None);
    assert_eq!(shown(&app).len(), 1);
    // the provider chips are not drawn: their keys leave them as they were
    app.picker_chip(0);
    assert_eq!(Prefs::load().on, [true; 4]);
    // chip 5 again: off, and the word is asked afresh
    app.picker_chip(5);
    assert!(!app.set.picker_room_only && !app.picker.as_ref().unwrap().prefs.here);
    assert!(app.pick_due.is_some());
    app.picker_search_tick();
    assert!(matches!(&asks(&mut rx)[..], [Cmd::PickerSearch { page: 1, ask: [true, true, true, true], .. }]));
    // the account turns it on while the picker is open
    app.set.picker_room_only = true;
    app.applied(crate::model::schema::Fx::Picker);
    assert!(app.picker.as_ref().unwrap().prefs.here);
    assert_eq!(shown(&app), [(Sec::Global, "zzhLocal".into())]);
    // the file the chips keep never holds it, and the next picker opens with the setting
    assert!(!Prefs::load().here);
    app.toggle_picker();
    app.toggle_picker();
    assert!(app.picker.as_ref().unwrap().prefs.here);
  }
}

// the picker's emoji tab (ext heatsync-button.js): the whole table, a fuzzy search, enter puts the glyph in
// the box. HSC_DUMP=$d/x.ppm to see the grid ... cargo test --release headless_picker_emoji_tab
#[test]
fn headless_picker_emoji_tab() {
  use crate::model::picker::Tab;
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 400);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  let chat = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
  app.select(chat);
  app.enter_insert();
  app.toggle_picker();
  // ] twice: emotes -> gifs -> emoji; [ walks back
  app.picker_key(Key::Named(NamedKey::Tab), None);
  app.picker_key(Key::Character("]"), Some("]"));
  app.picker_key(Key::Character("]"), Some("]"));
  assert_eq!(app.picker.as_ref().unwrap().tab, Tab::Emoji);
  assert!(app.picker.as_ref().unwrap().len() > 1900, "the whole table");
  app.redraw();
  dump_frame(&app);
  assert!(app.canvas.px.iter().filter(|&&p| p != crate::ui::theme::bg()).count() > 2000, "glyphs are drawn");
  // search: best match first, the footer names it as :shortcode:
  app.picker_key(Key::Character("/"), Some("/"));
  for c in ["s", "m", "i", "l", "e"] {
    app.picker_key(Key::Character(c), Some(c));
  }
  let first = app.picker.as_ref().unwrap().selected().map(|i| (i.name.to_string(), i.url.to_string())).unwrap();
  assert_eq!(first.0, "smile");
  assert!(app.picker.as_ref().unwrap().len() < 100);
  // each tab keeps its own text: emotes has no filter
  app.picker_key(Key::Named(NamedKey::Tab), None);
  app.picker_key(Key::Character("["), Some("["));
  app.picker_key(Key::Character("["), Some("["));
  assert_eq!(app.picker.as_ref().unwrap().tab, Tab::Emotes);
  assert!(app.picker.as_ref().unwrap().query.is_empty());
  app.picker_tab(Some(Tab::Emoji));
  assert_eq!(app.picker.as_ref().unwrap().query, "smile");
  // enter inserts the glyph and closes; the box holds it
  app.picker_key(Key::Named(NamedKey::Enter), None);
  assert!(app.picker.is_none());
  assert_eq!(app.line.text, format!("{} ", first.1));
  // nothing matching draws the empty note and picks nothing
  app.toggle_picker();
  app.picker_tab(Some(Tab::Emoji));
  for c in ["q", "q", "q", "q", "q"] {
    app.picker_key(Key::Character(c), Some(c));
  }
  assert_eq!(app.picker.as_ref().unwrap().len(), 0);
  app.picker_key(Key::Named(NamedKey::Enter), None);
  assert!(app.picker.is_some());
}

// a recent is the emote you used, not whichever emote has its name here (the emote law: recents remember
// the picture). the picker resolved a recent by name, yours first: pick the channel's zqW while you own a
// zqW of your own, and the recent tile was YOUR zqW, so picking the recent put a different picture in the box.
// the room answers the name zqW with its own picture, so yours is no tile there; where the room has none it is
#[test]
fn a_recent_is_the_picture_you_used() {
  use crate::emotes::{Emote, Provider};
  use crate::model::picker::Sec;
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  let url = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
  app.me = Some(crate::net::auth::Me {
    username: "m".into(),
    platform: "twitch".into(),
    twitch: Some("m".into()),
    twitch_id: Some(1),
    names: vec!["m".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  let mine = serde_json::json!({"custom_name": "zqW", "url": url("MINE"), "width": 28, "height": 28,
    "added_at": "2026-10-30T22:26:51.099Z"});
  app.res.senders.set_me(Some(1));
  app.res.senders.lookup(1, "zqW", 0);
  app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([mine])));
  let room = Emote { url: url("ROOM").into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(Some("forsen"), Provider::SevenTv, [("zqW".into(), room)].into());
  let tiles = |app: &App| -> Vec<(Sec, String, String)> {
    let p = app.picker.as_ref().unwrap();
    (0..p.len()).filter_map(|i| p.item(i)).map(|i| (i.sec, i.name.to_string(), i.url.to_string())).collect()
  };
  app.toggle_picker();
  let all = tiles(&app);
  assert!(!all.contains(&(Sec::Mine, "zqW".into(), url("MINE"))), "the room's zqW answers the name: yours is no tile");
  let at = all.iter().position(|t| *t == (Sec::Channel, "zqW".into(), url("ROOM"))).expect("setup: the room's zqW");
  app.picker.as_mut().unwrap().sel = at;
  app.picker_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(&*app.line.picks.get("zqW").unwrap().url, &*url("ROOM"));
  app.toggle_picker();
  let recent: Vec<_> = tiles(&app).into_iter().filter(|t| t.0 == Sec::Recent).collect();
  assert_eq!(recent, [(Sec::Recent, "zqW".into(), url("ROOM"))], "the recent is the room's zqW, the one picked");
  // in a room that does not hold it, the room's zqW is simply absent: never another zqW in its place. yours
  // is a tile there, and used, it is a recent of its own
  app.close_picker();
  app.res.emotes.set(Some("forsen"), Provider::SevenTv, Default::default());
  app.toggle_picker();
  let all = tiles(&app);
  assert!(all.iter().all(|t| t.0 != Sec::Recent), "the room's zqW is not here, and yours was not what was used");
  let at = all.iter().position(|t| *t == (Sec::Mine, "zqW".into(), url("MINE"))).expect("yours is a tile now");
  app.picker.as_mut().unwrap().sel = at;
  app.picker_key(Key::Named(NamedKey::Enter), None);
  app.toggle_picker();
  let recent: Vec<String> = tiles(&app).into_iter().filter(|t| t.0 == Sec::Recent).map(|t| t.2).collect();
  assert_eq!(recent, [url("MINE")]);
}

// colonListOrder "emoji_only": the `:` list is the emoji and no emote at all, the exact shortcode first; Tab keeps its emotes
#[test]
fn emoji_only_drops_every_emote_from_the_colon_list_and_never_tab() {
  use crate::emotes::{Emote, Provider};
  use crate::model::settings::ColonList;
  use crate::model::suggest::Kind;
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  let e = |id: &str| Emote {
    url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
    w: 28,
    h: 28,
    zero_width: false,
    season: None,
    cw: 0,
  };
  app.res.emotes.set(Some("forsen"), Provider::Ffz, [("catJAM".into(), e("CATJAM")), ("cat".into(), e("CAT"))].into());
  let list = |app: &App, colon: Option<ColonList>, w: &str| -> Vec<String> {
    app.candidates_in(w, false, colon).iter().map(|p| p.name.to_string()).collect()
  };
  let only = list(&app, Some(ColonList::EmojiOnly), ":cat");
  assert_eq!(only[0], "🐱", "the exact emoji leads");
  assert!(only.len() > 1 && only.iter().all(|n| n != "catJAM" && n != "cat"), "no emote in it: {only:?}");
  let first = list(&app, Some(ColonList::Emoji), ":cat");
  let emoji: Vec<_> = first.iter().filter(|n| n.chars().next().is_some_and(|c| !c.is_ascii())).cloned().collect();
  let (mut a, mut b) = (only.clone(), emoji);
  a.sort();
  b.sort();
  assert_eq!(a, b, "the emoji part of emoji first, and nothing else");
  assert_eq!(list(&app, None, ":cat")[0], "cat", "tab keeps its emotes");
  // a bare word is not a `:` word: even under emoji_only it lists the emotes
  assert_eq!(list(&app, Some(ColonList::EmojiOnly), "cat")[0], "cat");
  // the list reads the setting; Tab's candidates never do
  app.set.colon_list = ColonList::EmojiOnly;
  app.line.insert(":cat");
  app.sync_suggest();
  let s = app.sug.list.as_ref().expect("the `:` list is open");
  assert_eq!((s.kind, &*s.items[0].name), (Kind::Emote, "🐱"));
  assert!(s.items.iter().all(|p| &*p.name != "catJAM" && &*p.name != "cat"));
  assert_eq!(&*app.candidates(":cat", false)[0].name, "cat", "tab keeps the law's order");
}
