// mention rules, headless: read at login, kept in step by the server's push, listed / added / switched /
// removed from the settings list screen, and a server hit is a row of the mentions tab like any ping
use super::lists::Kind as ListKind;
use super::screen::{Page, Target};
use super::*;
use crate::model::message::{Message, flag};
use crate::model::mrules::{Rule, Ty};
use crate::net::mrules::{Fail, Got, Op};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use serde_json::json;
use winit::keyboard::{Key, NamedKey};

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn me() -> crate::net::auth::Me {
  crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: None,
    twitch_id: Some(77),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

fn boot() -> (App, Asked) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  // a test never pings or notifies
  app.focused = true;
  (app, asked)
}

fn sent(asked: &mut Asked) -> Vec<Cmd> {
  std::iter::from_fn(|| asked.try_recv().ok()).collect()
}

// the mention-rule ops among what was sent
fn ops(asked: &mut Asked) -> Vec<Op> {
  sent(asked)
    .into_iter()
    .filter_map(|c| if let Cmd::Social(social::Cmd::MentionRules(op)) = c { Some(op) } else { None })
    .collect()
}

fn rule(id: u64, pattern: &str) -> Rule {
  Rule { id, ty: Ty::Word, pattern: pattern.into(), channels: vec![], platforms: vec![], on: true, dormant: false }
}

fn login(app: &mut App) {
  app.on_net(NetEvent::Me(Some(me())));
}

fn press(app: &mut App, k: &'static str) {
  app.on_key(Key::Character(k), Some(k));
}

fn type_in(app: &mut App, s: &str) {
  for c in s.chars() {
    let t = c.to_string();
    app.on_key(Key::Character(&t), Some(&t));
  }
}

fn tip(app: &App) -> String {
  app.screen.as_ref().and_then(|s| s.ls.as_deref()).map(|l| l.tip().to_owned()).unwrap_or_default()
}

fn rows(app: &App) -> Vec<String> {
  let s = app.screen.as_ref().unwrap();
  let (lines, _) = s.lines(&app.set);
  lines.into_iter().filter_map(|l| if let L::Row { a, b, .. } = l { Some(format!("{a}|{b}")) } else { None }).collect()
}

// settings → the row → enter, the way a person gets there
fn via_settings(app: &mut App) {
  app.open_screen(Page::Settings);
  let s = app.screen.as_mut().unwrap();
  let (lines, targets) = s.lines(&app.set);
  let at = targets
    .iter()
    .position(|t| matches!(t, Target::Def(d) if d.id == "mention_rules"))
    .expect("a mention rules row in settings");
  s.st.at = at;
  s.st.settle(&lines);
  app.on_key(Key::Named(NamedKey::Enter), None);
}

fn frame(app: &mut App, v: serde_json::Value) {
  let (tx, rx) = std::sync::mpsc::channel();
  crate::net::hs_ws::feed_frame(&v, &crate::net::Out::Pipe(tx));
  for ev in rx.try_iter() {
    app.on_net(ev);
  }
}

fn mention_rows(app: &App) -> Vec<(String, String, u16, String)> {
  let t = app.tabs.iter().find(|t| t.kind == Kind::Mentions).unwrap();
  t.view
    .msgs()
    .map(|m| {
      (m.login.to_string(), m.body.to_string(), m.flags, m.x.as_ref().map_or(String::new(), |x| x.chan.to_string()))
    })
    .collect()
}

fn hit(user: &str, snippet: &str) -> serde_json::Value {
  json!({"type": "mention:rule-match", "data": {"ruleId": 1, "pattern": "gg", "channel": "fo_one",
    "platform": "twitch", "username": user, "snippet": snippet}})
}

#[test]
fn rules_are_read_at_login_and_dropped_at_logout() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::List]), "asked once at login");
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![rule(1, "gg"), rule(2, "hype")]))));
  assert_eq!(app.mrules.len(), 2);
  // another device edited them: the push asks again, once however loud
  for _ in 0..50 {
    frame(&mut app, json!({"type": "mention-rules:changed"}));
  }
  assert_eq!(ops(&mut asked).len(), 1, "one ask at once, the rest wait for the gap");
  assert!(app.pushed_due().is_some());
  // an answer that outlived its login seeds nothing
  app.on_net(NetEvent::Me(None));
  assert!(app.mrules.is_empty());
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![rule(3, "late")]))));
  assert!(app.mrules.is_empty());
  // logged out, a push asks nothing
  frame(&mut app, json!({"type": "mention-rules:changed"}));
  assert!(ops(&mut asked).is_empty());
}

#[test]
fn the_list_screen_shows_the_rules_and_says_when_it_cannot() {
  let (mut app, mut asked) = boot();
  via_settings(&mut app);
  assert_eq!(app.screen.as_ref().unwrap().page(), Page::List);
  assert_eq!(rows(&app), ["log in to keep mention rules|", "add…|a"]);
  assert!(ops(&mut asked).is_empty(), "signed out: nothing is asked");
  app.close_screen();
  login(&mut app);
  ops(&mut asked);
  via_settings(&mut app);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::List]), "opening it reads the list fresh");
  assert_eq!(rows(&app), ["reading your rules…|", "add…|a"]);
  let mut fo_one = rule(2, "big news");
  (fo_one.ty, fo_one.channels) = (Ty::Phrase, vec!["fo_one".into()]);
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![rule(1, "gg"), fo_one]))));
  assert_eq!(rows(&app), ["gg|word · everywhere", "big news|phrase · #fo_one", "add…|a"]);
  // a failure is said; the list stays
  app.on_net(NetEvent::MentionRules(Err(Fail::Other)));
  assert_eq!(rows(&app).len(), 3);
}

#[test]
fn a_adds_enter_switches_x_removes() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![rule(1, "gg"), rule(2, "hype")]))));
  via_settings(&mut app);
  ops(&mut asked);
  // add: what is typed becomes the server's body
  press(&mut app, "a");
  type_in(&mut app, "phrase big news #Fo_one");
  app.on_key(Key::Named(NamedKey::Enter), None);
  let got = ops(&mut asked);
  assert!(
    matches!(got.as_slice(), [Op::Add(b)] if b.ty == Ty::Phrase && b.pattern == "big news" && b.channels == ["fo_one"]),
    "{}",
    got.len()
  );
  app.on_key(Key::Named(NamedKey::Escape), None);
  // enter on a row switches it: the row shows at once, the server is told
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Toggle { id: 1, on: false }]));
  assert_eq!(rows(&app)[0], "gg|word · everywhere · off");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Toggle { id: 1, on: true }]));
  // x removes the picked one
  press(&mut app, "x");
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Remove(1)]));
  assert_eq!(rows(&app), ["hype|word · everywhere", "add…|a"]);
}

#[test]
fn a_typed_rule_the_server_would_refuse_never_leaves_and_a_signed_out_add_says_why() {
  let (mut app, mut asked) = boot();
  app.list_open(ListKind::Alerts);
  press(&mut app, "a");
  type_in(&mut app, "gg");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(ops(&mut asked).is_empty(), "signed out: nothing is sent");
  assert!(tip(&app).contains("log in"), "{}", tip(&app));
  login(&mut app);
  ops(&mut asked);
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![]))));
  let long = "x".repeat(300);
  type_in(&mut app, &long);
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(ops(&mut asked).is_empty(), "too long: said, not sent");
  assert!(tip(&app).contains("too long"));
}

#[test]
fn a_change_settles_with_a_fresh_read_and_a_refusal_is_said() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  ops(&mut asked);
  app.on_net(NetEvent::MentionRules(Ok(Got::Changed)));
  assert!(matches!(ops(&mut asked).as_slice(), [Op::List]));
  app.list_open(ListKind::Alerts);
  ops(&mut asked);
  app.on_net(NetEvent::MentionRules(Err(Fail::Said("free accounts run 5 alerts; plus runs 50".into()))));
  assert!(tip(&app).contains("free accounts run 5"));
}

#[test]
fn a_server_hit_is_a_mention_row() {
  let (mut app, _asked) = boot();
  // signed out: nothing
  frame(&mut app, hit("bob", "gg wp"));
  assert!(mention_rows(&app).is_empty());
  login(&mut app);
  frame(&mut app, hit("Bob", "gg wp"));
  let got = mention_rows(&app);
  assert_eq!(got.len(), 1);
  assert_eq!((got[0].0.as_str(), got[0].1.as_str(), got[0].3.as_str()), ("bob", "gg wp", "fo_one"));
  assert!(got[0].2 & flag::ALERT != 0, "it wears the mention look");
  let m = app.tabs.iter().position(|t| t.kind == Kind::Mentions).unwrap();
  assert!(app.tabs[m].unread, "it lights the tab");
  // the same line again within moments (the server re-evaluating) is one row
  frame(&mut app, hit("bob", "gg wp"));
  assert_eq!(mention_rows(&app).len(), 1);
  // a different line is another
  frame(&mut app, hit("bob", "gg again"));
  assert_eq!(mention_rows(&app).len(), 2);
  // a blocked person never pings you, rules or not
  app.block("troll");
  frame(&mut app, hit("troll", "gg"));
  assert_eq!(mention_rows(&app).len(), 2);
  // junk frames add nothing
  frame(&mut app, json!({"type": "mention:rule-match", "data": {"channel": "a b"}}));
  frame(&mut app, json!({"type": "mention:rule-match", "data": null}));
  assert_eq!(mention_rows(&app).len(), 2);
}

#[test]
fn a_line_that_already_pinged_you_is_not_a_second_row_for_its_rule() {
  let (mut app, _asked) = boot();
  login(&mut app);
  let mut m = Message::system(now_ms(), Platform::Twitch, "");
  (m.kind, m.id, m.login, m.nick) = (crate::model::message::Kind::Chat, "1".into(), "bob".into(), "bob".into());
  m.body = "gg @me_dev wp".into();
  app.scan_mention(Platform::Twitch, "fo_one", &mut m);
  assert_eq!(mention_rows(&app).len(), 1);
  // the server's snippet may be cut short or stripped: the same line all the same
  frame(&mut app, hit("bob", "gg @me_dev"));
  assert_eq!(mention_rows(&app).len(), 1, "one line, one row");
  // the other way round: the rule's row first, then the irc line
  let mut n = Message::system(now_ms(), Platform::Twitch, "");
  (n.kind, n.id, n.login, n.nick) = (crate::model::message::Kind::Chat, "2".into(), "al".into(), "al".into());
  n.body = "@me_dev gg".into();
  frame(&mut app, hit("al", "@me_dev gg"));
  assert_eq!(mention_rows(&app).len(), 2);
  app.scan_mention(Platform::Twitch, "fo_one", &mut n);
  assert_eq!(mention_rows(&app).len(), 2, "still one row for it");
  assert!(n.flags & flag::ALERT != 0, "the line itself is still tinted in its tab");
}

// ─── the 24h preview under the add box (site settings › alerts › preview) ───────────────────────────────

use crate::model::mrules::{Body, Peek, Sample};
use std::time::{Duration, Instant};

fn peek_of(hits: u64, exact: bool, said: &[(&str, &str, &str)]) -> Peek {
  let samples = said
    .iter()
    .map(|(room, who, said)| {
      let (platform, channel) = room.split_once('/').unwrap();
      Sample { platform: platform.into(), channel: channel.into(), who: (*who).into(), said: (*said).into() }
    })
    .collect();
  Peek { hits, samples, hours: 24, exact }
}

fn body(text: &str) -> Body {
  crate::model::mrules::parse_add(text).unwrap()
}

// the answer to the ask for `text`, as the server's endpoint would give it
fn answer(app: &mut App, text: &str, res: Result<Peek, Fail>) {
  app.on_net(NetEvent::MentionRules(Ok(Got::Peek { body: body(text), res })));
}

// the alerts list, signed in with no rules, the add box open
fn adding() -> (App, Asked) {
  let (mut app, mut asked) = boot();
  login(&mut app);
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![]))));
  app.list_open(ListKind::Alerts);
  ops(&mut asked);
  press(&mut app, "a");
  (app, asked)
}

// what the preview put under the add row: one line per sample, dim
fn samples(app: &App) -> Vec<String> {
  let (lines, _) = app.screen.as_ref().unwrap().lines(&app.set);
  lines.into_iter().filter_map(|l| if let L::Tint { a, b, .. } = l { Some(format!("{a}|{b}")) } else { None }).collect()
}

fn peeks(asked: &mut Asked) -> Vec<Body> {
  ops(asked).into_iter().filter_map(|o| if let Op::Peek(b) = o { Some(b) } else { None }).collect()
}

#[test]
fn a_rule_being_typed_is_tried_on_the_last_day_after_a_rest_never_per_key() {
  let (mut app, mut asked) = adding();
  type_in(&mut app, "pog");
  assert!(peeks(&mut asked).is_empty(), "a keystroke asks nothing");
  assert!(app.peek_due().is_some(), "a rest is running");
  assert!(!tip(&app).contains("searching"), "nothing is said before the ask");
  app.peek_tick();
  let got = peeks(&mut asked);
  assert!(matches!(got.as_slice(), [b] if b.ty == Ty::Word && b.pattern == "pog" && b.channels.is_empty()));
  assert_eq!(tip(&app), "searching the archive…");
  assert!(app.peek_due().is_none(), "one ask per rest");
  // the same typing that sets it aside also reads the way the add does: channels narrow it
  answer(&mut app, "pog", Ok(peek_of(0, true, &[])));
  type_in(&mut app, " #x_q");
  app.peek_tick();
  assert!(matches!(peeks(&mut asked).as_slice(), [b] if b.channels == ["x_q"]));
}

#[test]
fn what_it_would_have_caught_is_said_in_the_sites_words_with_the_samples_under_the_add_row() {
  let (mut app, mut asked) = adding();
  type_in(&mut app, "pog");
  app.peek_tick();
  peeks(&mut asked);
  let said = [("twitch/x_q", "Bob", "pog that was insane"), ("kick/fo_one", "al", "pog")];
  answer(&mut app, "pog", Ok(peek_of(3, true, &said)));
  assert_eq!(tip(&app), "3 hits in the last 24h");
  assert_eq!(samples(&app), ["Bob  pog that was insane|twitch/x_q", "al  pog|kick/fo_one"]);
  // the add row is still the add row: the preview is under it, the rules above it
  assert_eq!(rows(&app).last().map(String::as_str), Some("add…|a"));
  // typing again takes the old answer away, so it never sits beside words it was not asked for
  type_in(&mut app, "g");
  assert!(samples(&app).is_empty() && !tip(&app).contains("hits"), "{}", tip(&app));
}

#[test]
fn the_count_reads_exactly_as_the_site_says_it() {
  use crate::app::alert_peek::head;
  assert_eq!(head(&peek_of(0, true, &[])), "nothing said that in the last 24h — arming it still watches from now on");
  assert_eq!(head(&peek_of(0, false, &[])), "nothing said that in the last 24h — arming it still watches from now on");
  assert_eq!(head(&peek_of(1, true, &[])), "1 hit in the last 24h");
  assert_eq!(head(&peek_of(42, true, &[])), "42 hits in the last 24h");
  assert_eq!(head(&peek_of(1, false, &[])), "at least 1 hit in the last 24h");
  assert_eq!(head(&peek_of(2000, false, &[])), "at least 2000 hits in the last 24h");
}

#[test]
fn every_language_says_the_preview_and_keeps_its_numbers() {
  use crate::i18n::{lang, lookup_in};
  let mut p = peek_of(7, false, &[]);
  p.hours = 24;
  let key = |k: &str, i: usize| lookup_in(i, k).unwrap_or_else(|| panic!("{} lacks {k}", lang::CODES[i]));
  for i in 0..lang::CODES.len() {
    for k in ["hits_one", "hits_many", "atleast_one", "atleast_many"] {
      let s = crate::i18n::fill(key(&format!("mod.mrules.peek_{k}"), i), &[("hits", "7"), ("hours", "24")]);
      assert!(s.contains('7') && s.contains("24") && !s.contains('{'), "{} {k}: {s}", lang::CODES[i]);
    }
    let none = crate::i18n::fill(key("mod.mrules.peek_none", i), &[("hours", "24")]);
    assert!(none.contains("24") && !none.contains('{'), "{}: {none}", lang::CODES[i]);
    for k in ["searching", "failed", "login"] {
      assert!(!key(&format!("mod.mrules.peek_{k}"), i).is_empty());
    }
  }
}

#[test]
fn an_answer_for_words_no_longer_in_the_box_is_dropped() {
  let (mut app, mut asked) = adding();
  type_in(&mut app, "pog");
  app.peek_tick();
  peeks(&mut asked);
  type_in(&mut app, "gers");
  answer(&mut app, "pog", Ok(peek_of(3, true, &[("twitch/x_q", "Bob", "pog")])));
  assert!(samples(&app).is_empty() && !tip(&app).contains("hits"));
  assert!(app.peek_due().is_some(), "the new words get their own rest");
  // the box emptied or the add closed: a late answer lands nowhere
  press_esc(&mut app);
  press_esc(&mut app);
  answer(&mut app, "pogg", Ok(peek_of(3, true, &[("twitch/x_q", "Bob", "pog")])));
  assert!(samples(&app).is_empty());
  assert!(app.peek_due().is_none());
}

fn press_esc(app: &mut App) {
  app.on_key(Key::Named(NamedKey::Escape), None);
}

#[test]
fn asks_keep_the_servers_pace_and_a_refusal_backs_off() {
  let (mut app, mut asked) = adding();
  type_in(&mut app, "pog");
  app.peek_tick();
  peeks(&mut asked);
  answer(&mut app, "pog", Ok(peek_of(1, true, &[])));
  // the server refills one ask per 3 s: the next one waits for that, not just for the rest
  type_in(&mut app, "g");
  let due = app.peek_due().expect("armed");
  assert!(due >= Instant::now() + Duration::from_millis(2500), "{:?}", due.saturating_duration_since(Instant::now()));
  app.peek_tick();
  peeks(&mut asked);
  // told to slow down: the line is plain, and the next ask waits much longer
  answer(&mut app, "pogg", Err(Fail::Limited));
  assert_eq!(tip(&app), "preview failed — try again shortly");
  type_in(&mut app, "e");
  let due = app.peek_due().expect("armed");
  assert!(due >= Instant::now() + Duration::from_secs(8), "{:?}", due.saturating_duration_since(Instant::now()));
}

#[test]
fn a_failed_preview_is_a_plain_line_and_never_stops_the_word_being_saved() {
  let (mut app, mut asked) = adding();
  type_in(&mut app, "regex ^(");
  app.peek_tick();
  peeks(&mut asked);
  // the server's own reason for a rule it will not take
  answer(&mut app, "regex ^(", Err(Fail::Said("invalid regex: unterminated group".into())));
  assert_eq!(tip(&app), "invalid regex: unterminated group");
  // nothing but its status: the site's own line
  answer(&mut app, "regex ^(", Err(Fail::Other));
  assert_eq!(tip(&app), "preview failed — try again shortly");
  // enter still sends the rule
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Add(b)] if b.ty == Ty::Regex && b.pattern == "^("));
  // and what enter said stays: "adding…", not the preview it replaced
  assert_eq!(tip(&app), "adding…");
  assert!(app.peek_due().is_none() && samples(&app).is_empty());
}

#[test]
fn enter_and_esc_take_the_preview_away() {
  let (mut app, mut asked) = adding();
  type_in(&mut app, "pog");
  app.peek_tick();
  peeks(&mut asked);
  answer(&mut app, "pog", Ok(peek_of(3, true, &[("twitch/x_q", "Bob", "pog")])));
  assert_eq!(samples(&app).len(), 1);
  press_esc(&mut app);
  assert!(samples(&app).is_empty() && tip(&app) != "3 hits in the last 24h", "{}", tip(&app));
  assert!(app.peek_due().is_none());
}

#[test]
fn signed_out_it_says_what_the_site_says_and_asks_nothing() {
  let (mut app, mut asked) = boot();
  app.list_open(ListKind::Alerts);
  press(&mut app, "a");
  type_in(&mut app, "pog");
  assert_eq!(tip(&app), "log in to set up alerts.");
  assert!(app.peek_due().is_none());
  assert!(peeks(&mut asked).is_empty());
  // the box emptied: the line goes with it
  for _ in 0..3 {
    app.on_key(Key::Named(NamedKey::Backspace), None);
  }
  assert!(!tip(&app).contains("log in to set up"), "{}", tip(&app));
}

#[test]
fn a_lapsed_login_is_told_to_the_session_and_said_as_the_site_says_it() {
  let (mut app, mut asked) = adding();
  type_in(&mut app, "pog");
  app.peek_tick();
  peeks(&mut asked);
  answer(&mut app, "pog", Err(Fail::Auth));
  assert!(sent(&mut asked).iter().any(|c| matches!(c, Cmd::Unauthorized)));
  assert_eq!(tip(&app), "log in to set up alerts.");
}

#[test]
fn only_a_rule_the_server_would_take_is_ever_asked_about_and_other_lists_never_are() {
  let (mut app, mut asked) = adding();
  // nothing typed, only a channel, too long: no rest at all
  assert!(app.peek_due().is_none());
  type_in(&mut app, "#fo_one");
  assert!(app.peek_due().is_none());
  press_esc(&mut app);
  type_in(&mut app, &"x".repeat(300));
  assert!(app.peek_due().is_none());
  app.close_screen();
  // the filter rules list has its own local count and never asks the server
  app.list_open(ListKind::Rules);
  press(&mut app, "a");
  type_in(&mut app, "hide spoilers");
  assert!(app.peek_due().is_none());
  assert!(peeks(&mut asked).is_empty());
}

#[test]
fn a_closed_screen_has_nothing_to_wake_for() {
  let (mut app, _asked) = adding();
  type_in(&mut app, "pog");
  assert!(app.peek_due().is_some());
  app.close_screen();
  assert!(app.peek_due().is_none());
  app.peek_tick();
}

#[test]
fn a_word_committed_by_an_input_method_starts_the_rest_too() {
  let (mut app, mut asked) = adding();
  app.on_ime(winit::event::Ime::Commit("ポグ".into()));
  assert!(app.peek_due().is_some(), "a commit is typing");
  app.peek_tick();
  assert!(matches!(peeks(&mut asked).as_slice(), [b] if b.pattern == "ポグ"));
}

#[test]
fn t_on_an_alert_tries_a_typed_line_on_it_and_says_what_the_server_said() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![rule(1, "gg"), rule(2, "hype")]))));
  via_settings(&mut app);
  ops(&mut asked);
  press(&mut app, "t");
  type_in(&mut app, "gg wp");
  app.on_key(Key::Named(NamedKey::Enter), None);
  let got = ops(&mut asked);
  assert!(
    matches!(got.as_slice(), [Op::Try { rule, line }] if rule.ty == Ty::Word && rule.pattern == "gg" && line == "gg wp"),
    "{}",
    got.len()
  );
  app.on_net(NetEvent::MentionRules(Ok(Got::Tried(Ok(true)))));
  assert_eq!(tip(&app), "that line would alert you");
  app.on_net(NetEvent::MentionRules(Ok(Got::Tried(Ok(false)))));
  assert_eq!(tip(&app), "that line would not alert you");
  app.on_net(NetEvent::MentionRules(Ok(Got::Tried(Err(Fail::Said("that regex is too long".into()))))));
  assert_eq!(tip(&app), "that regex is too long");
  assert!(ops(&mut asked).is_empty(), "a refusal of a try changes nothing and reads nothing");
  // esc clears the line, esc again leaves; the next add is an add, not a try
  app.on_key(Key::Named(NamedKey::Escape), None);
  app.on_key(Key::Named(NamedKey::Escape), None);
  press(&mut app, "a");
  type_in(&mut app, "hello");
  app.on_key(Key::Named(NamedKey::Enter), None);
  assert!(matches!(ops(&mut asked).as_slice(), [Op::Add(_)]));
}

#[test]
fn a_line_being_tried_is_never_taken_for_a_rule_to_preview() {
  let (mut app, mut asked) = boot();
  login(&mut app);
  app.on_net(NetEvent::MentionRules(Ok(Got::List(vec![rule(1, "gg")]))));
  via_settings(&mut app);
  ops(&mut asked);
  press(&mut app, "t");
  type_in(&mut app, "some long line of chat");
  assert!(app.peek_due().is_none(), "no rest runs for a preview");
  app.peek_tick();
  assert!(peeks(&mut asked).is_empty(), "the line is not a rule to preview");
}
