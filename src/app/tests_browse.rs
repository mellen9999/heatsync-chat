// the site's lists on one screen, headless: /trending asks with no login, the rows list, enter opens a card, r asks
// again, a slow answer for a list already left is dropped, a failure says why
use super::overlay::Overlay;
use super::screen::Page;
use super::*;
use crate::model::message::Platform;
use crate::net::browse::{Ask, Got};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use crate::util::time::now_ms;
use serde_json::json;
use winit::keyboard::{Key, NamedKey};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn boot() -> (App, Asked) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.focused = true;
  (app, asked)
}

fn run(app: &mut App, text: &str) {
  app.line.set_text(text.into());
  app.send();
}

// the browse asks among what was sent: (number, ask)
fn asks(asked: &mut Asked) -> Vec<(u32, Ask)> {
  std::iter::from_fn(|| asked.try_recv().ok())
    .filter_map(|c| if let Cmd::Social(social::Cmd::Browse { id, ask }) = c { Some((id, ask)) } else { None })
    .collect()
}

fn rows(app: &App) -> Vec<String> {
  let s = app.screen.as_ref().expect("a screen is open");
  s.lines(&app.set)
    .0
    .iter()
    .filter_map(|l| if let L::Row { a, b, .. } = l { Some(format!("{a}|{b}")) } else { None })
    .collect()
}

fn people() -> Got {
  let v = json!({"profiles": [
    {"displayName": "Amy", "twitch_username": "amy", "stats": {"total_heat": 120}, "twitch_is_live": true},
    {"displayName": "Bob", "stats": {"total_heat": 4}},
  ]});
  Got { rows: crate::model::browse::trending(&v).unwrap() }
}

#[test]
fn trending_opens_the_screen_asks_with_no_login_and_lists_the_answer() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/trending");
  assert!(app.screen_is(Page::Browse));
  let sent = asks(&mut asked);
  assert_eq!(sent.len(), 1);
  assert_eq!(sent[0].1, Ask::Trending);
  assert!(rows(&app)[0].contains("loading"), "{:?}", rows(&app));
  app.on_net(NetEvent::Browse { id: sent[0].0, res: Ok(people()) });
  assert_eq!(rows(&app), [" 1 Amy|120°  ●twitch", " 2 Bob|4"].map(String::from));
}

#[test]
fn enter_on_a_person_opens_their_card_and_a_row_with_no_name_opens_nothing() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/trending");
  let id = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Browse { id, res: Ok(people()) });
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen.is_none(), "the screen closes");
  assert!(matches!(&app.overlay, Some(Overlay::Card(c)) if &*c.who.login == "amy"));
  run(&mut app, "/trending");
  let id = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Browse { id, res: Ok(people()) });
  app.on_key(Key::Character("j"), Some("j"));
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen_is(Page::Browse), "bob has no platform name: enter does nothing");
}

#[test]
fn a_failure_says_why_r_asks_again_and_a_stale_answer_is_dropped() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/trending");
  let first = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Browse { id: first, res: Err(0) });
  assert!(rows(&app)[0].contains("offline"), "{:?}", rows(&app));
  app.on_net(NetEvent::Browse { id: first, res: Err(429) });
  assert!(rows(&app)[0].contains("too many"), "{:?}", rows(&app));
  app.on_key(Key::Character("r"), Some("r"));
  let again = asks(&mut asked);
  assert_eq!(again.len(), 1);
  assert_ne!(again[0].0, first, "a new number for the new ask");
  // the answer to the first one lands late
  app.on_net(NetEvent::Browse { id: first, res: Ok(people()) });
  assert!(rows(&app)[0].contains("loading"), "the old answer is nothing now");
  app.on_net(NetEvent::Browse { id: again[0].0, res: Ok(people()) });
  assert_eq!(rows(&app).len(), 2);
  // an answer with no list in it is a failure, not an empty list
  app.on_key(Key::Character("r"), Some("r"));
  let last = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Browse { id: last, res: Err(1) });
  assert!(rows(&app)[0].contains("couldn't"), "{:?}", rows(&app));
}

fn streams() -> Got {
  let v = json!({"streams": [
    {"platform": "twitch", "username": "stintik", "displayName": "Stintik", "viewerCount": 7780, "heat": 537,
     "category": "Just Chatting", "title": "hi"},
    {"platform": "youtube", "username": "ucx", "displayName": "Yt", "viewerCount": 5, "channelId": "UCstEtN0pgOmCf02EdXsGChw"},
    {"platform": "kick", "username": "a/b", "displayName": "Odd", "viewerCount": 1},
  ]});
  Got { rows: crate::model::browse::top(&v).unwrap() }
}

#[test]
fn top_lists_the_hottest_live_and_enter_opens_the_stream_as_a_tab() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/top");
  assert!(app.screen_is(Page::Browse));
  let sent = asks(&mut asked);
  assert_eq!(sent[0].1, Ask::Top);
  app.on_net(NetEvent::Browse { id: sent[0].0, res: Ok(streams()) });
  assert_eq!(rows(&app)[0], "   7780 Stintik|537° · twitch · Just Chatting · hi");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen.is_none(), "the screen closes");
  let open = app.tabs[app.active].sources.clone();
  assert_eq!(open, vec![(Platform::Twitch, "stintik".into())], "the stream is the tab you are on");
  // a youtube stream opens by its channel; one with no name to open does nothing
  run(&mut app, "/top");
  let id = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Browse { id, res: Ok(streams()) });
  app.on_key(Key::Character("j"), Some("j"));
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert_eq!(app.tabs[app.active].sources, vec![(Platform::Youtube, "UCstEtN0pgOmCf02EdXsGChw".into())]);
  run(&mut app, "/top");
  let id = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Browse { id, res: Ok(streams()) });
  app.on_key(Key::Character("G"), Some("G"));
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen_is(Page::Browse), "no name to open: enter does nothing");
}

#[test]
fn categories_list_and_enter_on_one_lists_the_streams_in_it() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/cats");
  let sent = asks(&mut asked);
  assert_eq!(sent[0].1, Ask::Cats);
  let v =
    json!({"categories": [{"name": "Just Chatting", "slug": "just-chatting", "viewers": 265555, "streams": 223}]});
  app.on_net(NetEvent::Browse { id: sent[0].0, res: Ok(Got { rows: crate::model::browse::cats(&v).unwrap() }) });
  assert_eq!(rows(&app), ["Just Chatting|265555 watching · 223 live"].map(String::from));
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen_is(Page::Browse), "the same screen, a new list");
  let next = asks(&mut asked);
  assert_eq!(next[0].1, Ask::Cat { slug: "just-chatting".into(), name: "Just Chatting".into() });
  assert!(rows(&app)[0].contains("loading"));
  let title = app.browse.title();
  assert_eq!(title, "live · Just Chatting");
  app.on_net(NetEvent::Browse { id: next[0].0, res: Ok(streams()) });
  assert_eq!(app.browse.title(), "live · Just Chatting 3");
  // the old categories answer, late, is nothing
  app.on_net(NetEvent::Browse { id: sent[0].0, res: Ok(Got::default()) });
  assert_eq!(rows(&app).len(), 3);
}

#[test]
fn search_asks_the_archive_with_the_words_and_enter_opens_the_speaker() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/search  hello   world ");
  let sent = asks(&mut asked);
  assert_eq!(sent[0].1, Ask::Search("hello world".into()));
  assert_eq!(app.browse.title(), "archive · hello world");
  let v = json!({"results": [{"platform": "twitch", "channel": "syncro", "username": "xxipwnage", "display_name": "xXiPwnage",
    "message": "hello there", "timestamp": crate::util::time::utc_iso(now_ms() - 3_600_000)}]});
  let got = Got { rows: crate::model::browse::archive(&v, now_ms()).unwrap() };
  app.on_net(NetEvent::Browse { id: sent[0].0, res: Ok(got) });
  assert_eq!(rows(&app), [" 1h syncro xXiPwnage|hello there"].map(String::from));
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(&app.overlay, Some(Overlay::Card(c)) if &*c.who.login == "xxipwnage" && &*c.who.chan == "syncro"));
}

#[test]
fn search_posts_lists_posts_and_enter_opens_the_thread() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/searchposts the app");
  let sent = asks(&mut asked);
  assert_eq!(sent[0].1, Ask::Posts("the app".into()));
  let v = json!({"results": [{"base36_id": "00007c", "display_name": "wollip", "content": "posting from the app.",
    "created_at": crate::util::time::utc_iso(now_ms() - 86_400_000)}]});
  app.on_net(NetEvent::Browse {
    id: sent[0].0,
    res: Ok(Got { rows: crate::model::browse::posts(&v, now_ms()).unwrap() }),
  });
  assert_eq!(rows(&app), [" 1d wollip|posting from the app."].map(String::from));
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen.is_none());
  let opened = std::iter::from_fn(|| asked.try_recv().ok())
    .any(|c| matches!(c, Cmd::Social(social::Cmd::Thread { id }) if &*id == "00007c"));
  assert!(opened, "its thread was asked for");
}

#[test]
fn a_search_with_no_words_says_how_it_is_used_and_opens_nothing() {
  let (mut app, mut asked) = boot();
  for line in ["/search", "/search   ", "/searchposts"] {
    run(&mut app, line);
    assert!(app.screen.is_none() && asks(&mut asked).is_empty(), "{line:?}");
  }
  let said: Vec<String> = app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect();
  assert!(said.iter().any(|s| s.contains("/searchposts")) && said.iter().any(|s| s.contains("/search ")), "{said:?}");
}

#[test]
fn an_empty_list_says_so_and_esc_closes() {
  let (mut app, mut asked) = boot();
  run(&mut app, "/trending");
  let id = asks(&mut asked)[0].0;
  app.on_net(NetEvent::Browse { id, res: Ok(Got::default()) });
  assert!(rows(&app)[0].contains("nothing"), "{:?}", rows(&app));
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.screen.is_none());
}
