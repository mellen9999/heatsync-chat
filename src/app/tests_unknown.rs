// a `/word` nothing takes is never published: not as a feed post, not as a whisper, not as a line in a twitch,
// kick or youtube room. the box keeps it and one plain line says why. `//x` is the way to say `/x`
use super::tests_sendto::{boot, boot_all, me, type_and_send};
use super::*;
use crate::model::tabs::Kind;
use crate::net::Cmd;

type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

// everything that left for anyone else, as a short word
fn out(rx: &mut Rx) -> Vec<String> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Send { platform, text, .. } => Some(format!("{}:{text}", platform.name())),
      Cmd::Social(crate::net::social::Cmd::Post { text, .. }) => Some(format!("post:{text}")),
      Cmd::Social(crate::net::social::Cmd::WhisperSend { text, .. }) => Some(format!("whisper:{text}")),
      Cmd::Social(crate::net::social::Cmd::DmSend { text, .. }) => Some(format!("dm:{text}")),
      _ => None,
    })
    .collect()
}

fn said(app: &App) -> String {
  app.tabs[app.active].view.msgs().next_back().map(|m| m.body.to_string()).unwrap_or_default()
}

fn on(app: &mut App, k: Kind) {
  let i = app.tab_of(k).expect("a built-in tab");
  app.select(i);
}

// a twitch person who can whisper, and a whisper conversation open with bob
fn whisperer(app: &mut App) {
  let mut m = me();
  m.twitch_id = Some(1);
  app.on_net(NetEvent::Me(Some(m)));
  app.line.set_text("/w bob".into());
  app.send();
}

fn one(tab: &str) -> (App, Rx) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec![tab.into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  app.on_net(NetEvent::Me(Some(me())));
  app.redraw();
  while rx.try_recv().is_ok() {}
  (app, rx)
}

const WORD: &str = "unknown command — /help";

fn refused(app: &mut App, rx: &mut Rx, line: &str) {
  type_and_send(app, line);
  assert_eq!(out(rx), Vec::<String>::new(), "{line} left the machine");
  assert_eq!(app.line.text, line, "{line} stays in the box");
  assert_eq!(said(app), WORD, "{line}");
}

#[test]
fn a_word_nothing_takes_is_not_a_feed_post() {
  let (mut app, mut rx) = boot();
  on(&mut app, Kind::Feed);
  for line in ["/shurg", "/shurg x", "/nosuchword a b", "/r/foo"] {
    app.line.take();
    refused(&mut app, &mut rx, line);
  }
}

#[test]
fn a_word_nothing_takes_is_not_a_whisper() {
  let (mut app, mut rx) = boot();
  whisperer(&mut app);
  assert_eq!(app.kind(), Kind::Whispers);
  while rx.try_recv().is_ok() {}
  refused(&mut app, &mut rx, "/shurg x");
  // the way to say it is still the open door: plain words answer bob
  app.line.take();
  type_and_send(&mut app, "hello");
  assert_eq!(out(&mut rx), ["whisper:hello"]);
}

#[test]
fn a_word_nothing_takes_is_not_said_on_a_mentions_tab() {
  let (mut app, mut rx) = boot();
  on(&mut app, Kind::Mentions);
  refused(&mut app, &mut rx, "/shurg x");
}

#[test]
fn a_word_nothing_takes_is_not_said_in_any_room() {
  for tab in ["fo_one", "kick:x_q", "yt:@abc"] {
    let (mut app, mut rx) = one(tab);
    refused(&mut app, &mut rx, "/shurg x");
    app.line.take();
    refused(&mut app, &mut rx, "/r/foo");
  }
  let (mut app, mut rx) = boot_all();
  refused(&mut app, &mut rx, "/shurg x");
}

#[test]
fn a_command_that_is_ours_still_runs_and_plain_words_still_go() {
  let (mut app, mut rx) = boot();
  type_and_send(&mut app, "/zebra");
  type_and_send(&mut app, "/me waves");
  type_and_send(&mut app, "/ME waves");
  type_and_send(&mut app, "hello");
  type_and_send(&mut app, "/");
  type_and_send(&mut app, "/:) hi");
  type_and_send(&mut app, "/3");
  assert_eq!(
    out(&mut rx),
    ["twitch:/me waves", "twitch:/me waves", "twitch:hello", "twitch:/", "twitch:/:) hi", "twitch:/3"]
  );
}

#[test]
fn a_whisper_word_is_a_whisper_on_every_tab_not_a_public_post() {
  let (mut app, mut rx) = boot();
  whisperer(&mut app);
  on(&mut app, Kind::Feed);
  while rx.try_recv().is_ok() {}
  type_and_send(&mut app, "/w bob hi there");
  assert_eq!(out(&mut rx), ["whisper:hi there"]);
  type_and_send(&mut app, "/r back");
  assert_eq!(out(&mut rx), ["whisper:back"]);
}

#[test]
fn me_is_for_a_room() {
  let (mut app, mut rx) = boot();
  on(&mut app, Kind::Feed);
  type_and_send(&mut app, "/me waves");
  assert!(out(&mut rx).is_empty() && app.line.text == "/me waves");
  assert_eq!(said(&app), t("app.input.me_in_room"));
  on(&mut app, Kind::Mentions);
  type_and_send(&mut app, "/me waves");
  assert!(out(&mut rx).is_empty());
  whisperer(&mut app);
  while rx.try_recv().is_ok() {}
  app.line.take();
  type_and_send(&mut app, "/me waves");
  assert!(out(&mut rx).is_empty() && app.line.text == "/me waves");
}

fn follows(rx: &mut Rx) -> Vec<(Platform, String)> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Social(crate::net::social::Cmd::Follow { platform, login, .. }) => Some((platform, login.to_string())),
      _ => None,
    })
    .collect()
}

#[test]
fn a_name_after_follow_follows_the_rule_of_the_tabs_platform() {
  let (mut app, mut rx) = one("kick:x_q");
  type_and_send(&mut app, "/follow some-name");
  assert_eq!(follows(&mut rx), [(Platform::Kick, "some-name".into())]);
  type_and_send(&mut app, "/follow a.b");
  assert!(follows(&mut rx).is_empty(), "a kick name has no dot");
  let (mut app, mut rx) = one("yt:@abc");
  type_and_send(&mut app, "/follow @Some.Name-x");
  assert_eq!(follows(&mut rx), [(Platform::Youtube, "some.name-x".into())]);
  let (mut app, mut rx) = one("fo_one");
  type_and_send(&mut app, "/follow some-name");
  assert!(follows(&mut rx).is_empty() && said(&app) == t("app.follow.usage_follow"), "twitch has no dash");
  type_and_send(&mut app, "/follow fo_one_2");
  assert_eq!(follows(&mut rx), [(Platform::Twitch, "fo_one_2".into())]);
}

#[test]
fn a_dm_name_follows_the_rule_of_the_tabs_platform_too() {
  let (mut app, mut rx) = one("kick:x_q");
  type_and_send(&mut app, "/dm some-name");
  assert_eq!(said(&app), t("app.whispers.type_dm").replace("{name}", "some-name"));
  let (mut app, mut rx2) = one("fo_one");
  type_and_send(&mut app, "/dm some-name");
  assert_eq!(said(&app), t("app.whispers.usage"), "twitch has no dash");
  assert!(out(&mut rx).is_empty() && out(&mut rx2).is_empty());
}

#[test]
fn a_bare_me_is_no_line_in_any_room() {
  for tab in ["fo_one", "kick:x_q", "yt:@abc"] {
    let (mut app, mut rx) = one(tab);
    refused_with(&mut app, &mut rx, "/me", "usage: /me <text>");
    app.line.take();
    refused_with(&mut app, &mut rx, "/ME  ", "usage: /me <text>");
    app.line.take();
    type_and_send(&mut app, "/me waves");
    assert_eq!(out(&mut rx).len(), 1, "{tab}");
  }
}

#[test]
fn a_user_command_that_expands_to_nothing_known_is_refused_and_keeps_what_was_typed() {
  let (mut app, mut rx) = boot();
  app.ucmd_add("gg /shurg {input}").unwrap();
  type_and_send(&mut app, "/gg x");
  assert!(out(&mut rx).is_empty());
  assert_eq!(app.line.text, "/gg x");
  assert_eq!(said(&app), WORD);
}

#[test]
fn two_slashes_say_one_on_every_kind_of_tab() {
  let (mut app, mut rx) = boot();
  // a real command's name too: said, not run
  type_and_send(&mut app, "//zebra");
  type_and_send(&mut app, "//shurg x");
  assert_eq!(out(&mut rx), ["twitch:/zebra", "twitch:/shurg x"]);
  assert!(!app.set.zebra, "//zebra is a line, not the switch");
  on(&mut app, Kind::Feed);
  type_and_send(&mut app, "//shurg x");
  assert_eq!(out(&mut rx), ["post:/shurg x"]);
  whisperer(&mut app);
  while rx.try_recv().is_ok() {}
  type_and_send(&mut app, "//shurg x");
  assert_eq!(out(&mut rx), ["whisper:/shurg x"]);
  for (tab, who) in [("kick:x_q", "kick"), ("yt:@abc", "youtube")] {
    let (mut app, mut rx) = one(tab);
    type_and_send(&mut app, "//shurg x");
    // kick and youtube take the bare words: the leg strips nothing of a slash
    assert_eq!(out(&mut rx), [format!("{who}:/shurg x")], "{tab}");
  }
  let (mut app, mut rx) = boot_all();
  type_and_send(&mut app, "//shurg x");
  assert_eq!(out(&mut rx).len(), 3);
}

#[test]
fn a_refused_two_slash_line_stays_as_typed() {
  let (mut app, mut rx) = boot();
  on(&mut app, Kind::Mentions);
  type_and_send(&mut app, "//shurg x");
  assert!(out(&mut rx).is_empty());
  assert_eq!(app.line.text, "//shurg x");
}

// a stray word after a command never sends it as chat: the command takes its natural word, or its usage line is said
#[test]
fn a_switch_takes_on_and_off_and_nothing_else() {
  let (mut app, mut rx) = boot();
  assert!(!app.set.zebra);
  type_and_send(&mut app, "/zebra on");
  assert!(app.set.zebra && app.line.text.is_empty());
  type_and_send(&mut app, "/zebra on");
  assert!(app.set.zebra, "on twice is still on, never a flip");
  type_and_send(&mut app, "/zebra OFF");
  assert!(!app.set.zebra);
  assert_eq!(said(&app), "zebra striping off");
  type_and_send(&mut app, "/zebra");
  assert!(app.set.zebra, "bare still flips");
  type_and_send(&mut app, "/vi on");
  assert!(app.set.vi);
  type_and_send(&mut app, "/hidebots off");
  assert!(!app.set.hide_bots);
  assert!(out(&mut rx).is_empty());
  app.line.take();
  refused_with(&mut app, &mut rx, "/zebra now", "usage: /zebra [on|off]");
}

fn refused_with(app: &mut App, rx: &mut Rx, line: &str, said_is: &str) {
  type_and_send(app, line);
  assert_eq!(out(rx), Vec::<String>::new(), "{line} left the machine");
  assert_eq!(app.line.text, line, "{line} stays in the box");
  assert_eq!(said(app), said_is, "{line}");
}

#[test]
fn a_command_that_takes_no_word_answers_its_usage_line() {
  let (mut app, mut rx) = boot();
  refused_with(&mut app, &mut rx, "/live x", "usage: /live");
  app.line.take();
  refused_with(&mut app, &mut rx, "/emotes refresh", "usage: /emotes [code | load | name | bring]");
  app.line.take();
  refused_with(&mut app, &mut rx, "/keep now", "usage: /keep");
}

#[test]
fn status_part_and_help_take_their_word() {
  use super::screen::Page;
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.resized(520, 300);
  app.on_net(NetEvent::Me(Some(me())));
  while rx.try_recv().is_ok() {}
  type_and_send(&mut app, "/status somechannel");
  assert_eq!(app.screen.as_ref().map(|s| s.page()), Some(Page::Status));
  assert_eq!(app.screen.as_ref().map(|s| &*s.of), Some("somechannel"));
  assert!(app.line.text.is_empty());
  app.screen = None;
  app.line.take();
  refused_with(&mut app, &mut rx, "/status not a channel", "usage: /status [channel]");
  app.line.take();
  type_and_send(&mut app, "/help ban");
  assert!(said(&app).starts_with("/ban <user> [reason] — "), "{}", said(&app));
  assert!(app.line.text.is_empty());
  refused_with(&mut app, &mut rx, "/help nosuchthing", "usage: /help [command]");
  app.line.take();
  let n = app.tabs.len();
  type_and_send(&mut app, "/part x_q");
  assert_eq!(app.tabs.len(), n - 1);
  assert!(app.tabs.iter().all(|t| &*t.name != "x_q"));
  // a channel nobody has open is said, as /tab says it
  type_and_send(&mut app, "/part nosuchtab");
  assert_eq!(said(&app), "no tab called nosuchtab");
  assert_eq!(app.tabs.len(), n - 1);
}

#[test]
fn the_other_apps_words_do_what_they_do_there() {
  use super::screen::Page;
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.resized(520, 300);
  app.on_net(NetEvent::Me(Some(me())));
  while rx.try_recv().is_ok() {}
  // the built-in tabs by their word
  type_and_send(&mut app, "/mentions");
  assert_eq!(app.kind(), Kind::Mentions);
  type_and_send(&mut app, "/feed");
  assert_eq!(app.kind(), Kind::Feed);
  type_and_send(&mut app, "/whispers");
  assert_eq!(app.kind(), Kind::Whispers);
  // /j opens a channel; /leave and /close close one (this tab, or the named one)
  type_and_send(&mut app, "/j kick:abc");
  assert!(app.tabs.iter().any(|t| t.sources.iter().any(|s| &*s.1 == "abc")));
  let n = app.tabs.len();
  type_and_send(&mut app, "/leave x_q");
  assert_eq!(app.tabs.len(), n - 1);
  type_and_send(&mut app, "/close fo_one");
  assert_eq!(app.tabs.len(), n - 2);
  assert!(out(&mut rx).is_empty());
  let _ = Page::Keys;
}

#[test]
fn nopings_and_pings_name_a_person_and_list_them() {
  let (mut app, mut rx) = one("fo_one");
  type_and_send(&mut app, "/nopings");
  assert_eq!(said(&app), t("mod.filter.nobody_noping"));
  type_and_send(&mut app, "/nopings @Bob");
  assert!(said(&app).contains("bob"), "{}", said(&app));
  type_and_send(&mut app, "/nopings");
  assert!(said(&app).starts_with("no pings from: ") && said(&app).contains("twitch:bob"), "{}", said(&app));
  type_and_send(&mut app, "/pings bob");
  type_and_send(&mut app, "/nopings");
  assert_eq!(said(&app), t("mod.filter.nobody_noping"));
  type_and_send(&mut app, "/pings");
  assert_eq!(said(&app), "usage: /pings <user>");
  assert!(out(&mut rx).is_empty());
}

#[test]
fn set_takes_the_extensions_own_key_names() {
  let (mut app, mut rx) = one("fo_one");
  assert!(!app.set.vi);
  type_and_send(&mut app, "/set viMode on");
  assert!(app.set.vi, "{}", said(&app));
  assert!(out(&mut rx).is_empty());
}

#[test]
fn animate_emotes_has_the_extensions_hover_and_plays_it_as_always() {
  use crate::model::settings::Animate;
  let (mut app, mut rx) = one("fo_one");
  type_and_send(&mut app, "/animateemotes hover");
  assert_eq!(app.set.animate_emotes, Animate::Hover);
  assert!(app.res.look.animate_emotes, "hover plays here");
  type_and_send(&mut app, "/animateemotes never");
  assert!(!app.res.look.animate_emotes);
  type_and_send(&mut app, "/animateemotes always");
  assert!(app.res.look.animate_emotes && app.set.animate_emotes == Animate::Always);
  assert!(out(&mut rx).is_empty());
}

#[test]
fn name_paints_have_their_own_switch_and_hold_with_the_emotes() {
  use crate::model::settings::{Animate, Motion, Settings};
  use crate::ui::res::Look;
  let mut s = Settings::default();
  assert!(Look::of(&s).paints_move);
  s.animate_paints = Motion::Never;
  let look = Look::of(&s);
  assert!(!look.paints_move && look.animate_emotes, "paints held, emotes still play");
  s.animate_paints = Motion::Always;
  s.animate_emotes = Animate::Never;
  assert!(!Look::of(&s).paints_move, "the emote switch holds both");
  let (mut app, _rx) = one("fo_one");
  type_and_send(&mut app, "/animatepaints never");
  assert_eq!(app.set.animate_paints, Motion::Never);
  assert!(!app.res.look.paints_move);
}
