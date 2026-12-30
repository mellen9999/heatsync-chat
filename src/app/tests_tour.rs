// the first-run tour: after the first channel of a new install, three cards, keyboard-driven, once per install,
// /tour brings it back. the first card is your look (stripes, text size) over the live chat, the last card's
// switches are the settings' own
use super::*;
use crate::model::message::{Kind as MsgKind, Message};
use crate::model::settings::Local;
use crate::model::tour::{CARDS, LAST, seen};
use crate::net::Cmd;
use crate::net::irc::Chat;
use tokio::sync::mpsc::UnboundedReceiver;
use winit::keyboard::{Key, NamedKey};

fn boot(chans: &[&str]) -> (App, UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, chans.iter().map(|c| (*c).into()).collect(), false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(420, 800);
  app.redraw();
  (app, rx)
}

fn named(app: &mut App, k: NamedKey) {
  app.on_key(Key::Named(k), None);
}

fn typed(app: &mut App, s: &'static str) {
  for (i, ch) in s.char_indices() {
    let c = &s[i..i + ch.len_utf8()];
    app.on_key(Key::Character(c), Some(c));
  }
}

// a new install: no channels, the form, a name, enter
fn first_channel(app: &mut App) {
  app.first_run();
  assert!(app.form.is_some());
  typed(app, "fo_one");
  named(app, NamedKey::Enter);
}

fn at(app: &App) -> Option<usize> {
  app.tour.as_ref().map(|t| t.at)
}

fn fresh() -> (App, UnboundedReceiver<Cmd>) {
  crate::store::remove("tour");
  boot(&[])
}

// an unbroken run of ink a whole line tall in one column of the box: the insert cursor (no letter is that tall)
fn box_cursor(app: &mut App) -> bool {
  app.redraw();
  let r = app.input_area();
  let (fg, tall) = (crate::ui::theme::fg(), app.res.text.line_px as i32 - 4);
  // not the buttons' own marks at the right end (the plus is a tall bar)
  let end = crate::ui::input_bar::upload_button(r, app.res.text.last_row()).x;
  (r.x..end).any(|x| {
    let mut run = 0;
    (r.y..r.bottom()).any(|y| {
      run = if app.canvas.px[(y * app.canvas.w + x) as usize] == fg { run + 1 } else { 0 };
      run >= tall
    })
  })
}

// the first screen of a new install drew two cursors, the form's and the box's under it: two places to type
#[test]
fn the_box_shows_no_cursor_while_a_form_or_a_screen_has_the_keys() {
  let (mut app, _rx) = fresh();
  // an empty box draws no caret (input_bar: an_empty_box_draws_no_caret...), so the box holds a letter here
  typed(&mut app, "a");
  assert!(box_cursor(&mut app), "a window with a letter in the box: the box has it");
  app.first_run();
  assert!(app.form.is_some());
  assert!(!box_cursor(&mut app), "the form's field has it now");
  named(&mut app, NamedKey::Escape);
  assert!(app.form.is_none());
  assert!(box_cursor(&mut app), "and back in the box");
  app.toggle_screen(screen::Page::Settings);
  assert!(app.screen.is_some());
  assert!(!box_cursor(&mut app), "a screen has the keys");
  app.toggle_screen(screen::Page::Settings);
  assert!(box_cursor(&mut app), "closed: the box again");
}

#[test]
fn the_first_channel_of_a_new_install_starts_the_tour_once() {
  let (mut app, _rx) = fresh();
  assert!(app.tour.is_none(), "the empty window shows no tour");
  first_channel(&mut app);
  assert_eq!(at(&app), Some(0));
  assert!(seen(), "remembered from the moment it shows");
  app.redraw();
  // a second install-less start (same config) never shows it again
  named(&mut app, NamedKey::Escape);
  let (mut again, _rx) = boot(&[]);
  first_channel(&mut again);
  assert!(again.tour.is_none(), "once per install");
  crate::store::remove("tour");
}

#[test]
fn an_account_with_channels_or_a_saved_tab_never_gets_it() {
  crate::store::remove("tour");
  let (mut app, _rx) = boot(&["fo_one"]);
  app.first_run();
  assert!(app.tour.is_none() && app.form.is_none());
  assert!(!seen());
}

#[test]
fn enter_and_right_walk_the_cards_and_the_last_one_finishes() {
  let (mut app, _rx) = fresh();
  first_channel(&mut app);
  named(&mut app, NamedKey::ArrowRight);
  assert_eq!(at(&app), Some(1));
  named(&mut app, NamedKey::Enter);
  assert_eq!(at(&app), Some(2));
  named(&mut app, NamedKey::ArrowLeft);
  assert_eq!(at(&app), Some(1));
  for _ in 1..LAST {
    named(&mut app, NamedKey::ArrowRight);
  }
  assert_eq!(at(&app), Some(LAST));
  app.redraw();
  named(&mut app, NamedKey::Enter);
  assert!(app.tour.is_none(), "enter on the last card is done");
  crate::store::remove("tour");
}

#[test]
fn esc_skips_from_any_card_and_the_keys_never_reach_the_box() {
  let (mut app, _rx) = fresh();
  first_channel(&mut app);
  typed(&mut app, "hello");
  assert!(app.line.text.is_empty(), "the card owns the keys");
  named(&mut app, NamedKey::ArrowRight);
  named(&mut app, NamedKey::ArrowRight);
  named(&mut app, NamedKey::Escape);
  assert!(app.tour.is_none());
  typed(&mut app, "x");
  assert_eq!(app.line.text, "x", "typing is the box's again");
  crate::store::remove("tour");
}

#[test]
fn the_last_card_is_the_how_to_send_card_and_has_no_switches() {
  let (mut app, _rx) = fresh();
  first_channel(&mut app);
  for _ in 0..LAST {
    named(&mut app, NamedKey::ArrowRight);
  }
  assert_eq!(at(&app), Some(2), "three cards: 1/3, 2/3, 3/3");
  assert!(CARDS[LAST].rows.is_empty());
  let before = (app.set.timestamps, app.set.vi, app.set.zebra);
  named(&mut app, NamedKey::Space);
  assert_eq!(before, (app.set.timestamps, app.set.vi, app.set.zebra), "space turns nothing here");
  app.redraw();
  named(&mut app, NamedKey::Enter);
  assert!(app.tour.is_none(), "enter on the last card is done");
  crate::store::remove("tour");
}

#[test]
fn space_on_a_card_without_switches_does_nothing() {
  let (mut app, _rx) = fresh();
  first_channel(&mut app);
  named(&mut app, NamedKey::ArrowRight);
  named(&mut app, NamedKey::Space);
  assert_eq!(at(&app), Some(1));
  assert!(!app.set.timestamps && !app.set.vi && !app.set.zebra && app.set.zoom == 100);
  crate::store::remove("tour");
}

#[test]
fn slash_tour_brings_it_back_from_the_first_card() {
  let (mut app, _rx) = boot(&["fo_one"]);
  crate::model::tour::mark_seen();
  app.local(Local::Tour);
  assert_eq!(at(&app), Some(0));
  named(&mut app, NamedKey::ArrowRight);
  named(&mut app, NamedKey::Escape);
  app.local(Local::Tour);
  assert_eq!(at(&app), Some(0), "from card 1 again");
  crate::store::remove("tour");
}

#[test]
fn the_slash_command_and_the_help_both_name_it() {
  assert_eq!(crate::model::settings::local_cmd("/tour"), Some(Local::Tour));
  assert!(crate::model::slash::all().iter().any(|c| c.name == "/tour"));
  let help = crate::model::keys::KEYS.iter().flat_map(|g| g.rows).any(|r| crate::i18n::t(r.does).contains("/tour"));
  assert!(help, "the help says where the tour is");
}

#[test]
fn the_buttons_work_with_the_mouse_too() {
  let (mut app, _rx) = boot(&["fo_one"]);
  app.local(Local::Tour);
  app.redraw();
  let g = app.tour_geo().unwrap();
  app.pointer = (g.next.x + 2, g.next.y + 2);
  app.click();
  assert_eq!(at(&app), Some(1));
  let g = app.tour_geo().unwrap();
  app.pointer = (g.back.x + 2, g.back.y + 2);
  app.click();
  assert_eq!(at(&app), Some(0));
  let g = app.tour_geo().unwrap();
  app.pointer = (g.skip.x + 2, g.skip.y + 2);
  app.click();
  assert!(app.tour.is_none());
  crate::store::remove("tour");
}

#[test]
fn every_card_draws_and_the_card_covers_the_chat() {
  let (mut app, _rx) = boot(&["fo_one"]);
  app.local(Local::Tour);
  for i in 0..CARDS.len() {
    app.redraw();
    let area = app.chat_area();
    // the panel's own border is white; the rest of the area is black behind it
    let g = app.tour_geo().unwrap();
    let px = |x: i32, y: i32| app.canvas.px[(y * app.canvas.w + x) as usize] & 0xffffff;
    assert_eq!(px(g.panel.x, g.panel.y), 0xffffff, "card {i} border");
    assert_eq!(px(area.x + 1, area.y + 1), 0, "card {i} backdrop");
    named(&mut app, NamedKey::ArrowRight);
  }
  crate::store::remove("tour");
}

#[test]
fn the_cards_point_at_the_real_line_and_box_and_the_look_card_at_nothing() {
  let (mut app, _rx) = boot(&["fo_one"]);
  app.local(Local::Tour);
  let yellow = |app: &App| {
    let a = app.chat_area();
    (a.y..a.bottom())
      .any(|y| (a.x..a.right()).any(|x| app.canvas.px[(y * app.canvas.w + x) as usize] & 0xffffff == 0xffff00))
  };
  for i in 0..CARDS.len() {
    app.tour.as_mut().unwrap().at = i;
    app.redraw();
    let t = app.tour_target();
    match i {
      2 => assert_eq!(t, Some(app.input_area()), "the box"),
      0 => assert!(t.is_none() && !yellow(&app), "no arrow on the switches"),
      // the newest line: an empty tab has none, so no arrow and the card still draws
      _ => {}
    }
    if t.is_some() {
      assert!(
        yellow(&app),
        "card {i} draws its arrow {t:?} {:?} {:?}",
        app.chat_area(),
        app.tour_geo().map(|g| g.panel)
      );
    }
  }
  app.tour_close();
  app.redraw();
  assert!(!yellow(&app), "gone with the tour");
  crate::store::remove("tour");
}

// some chat behind the card: a few plain lines in #fo_one
fn feed(app: &mut App, n: usize) {
  for i in 0..n {
    let mut m =
      Message::system(crate::app::now_ms(), crate::model::message::Platform::Twitch, format!("line {i}").as_str());
    m.kind = MsgKind::Chat;
    m.login = "bob".into();
    m.nick = "bob".into();
    m.id = format!("m{i}").into();
    app.on_chat("fo_one", Chat::Msg(m));
  }
  app.redraw();
}

// the chat area outside the card has `rgb` somewhere in it
// a stripe is a band of the colour, not a stray pixel: antialiased text can land on #444444 by chance, and which
// pixels do depends on the machine's fonts
fn chat_has_band(app: &mut App, rgb: u32) -> bool {
  let (a, g) = (app.chat_area(), app.tour_geo().unwrap());
  (a.y..a.bottom()).any(|y| {
    let mut run = 0;
    (a.x..a.right()).any(|x| {
      let hit = !g.panel.contains(x, y) && app.canvas.px[(y * app.canvas.w + x) as usize] & 0xffffff == rgb;
      run = if hit { run + 1 } else { 0 };
      run >= 24
    })
  })
}

fn chat_has(app: &mut App, rgb: u32) -> bool {
  let (a, g) = (app.chat_area(), app.tour_geo().unwrap());
  (a.y..a.bottom()).any(|y| {
    (a.x..a.right())
      .any(|x| !g.panel.contains(x, y) && app.canvas.px[(y * app.canvas.w + x) as usize] & 0xffffff == rgb)
  })
}

#[test]
fn the_look_card_comes_first_and_the_chat_stays_on_screen_behind_it() {
  let (mut app, _rx) = boot(&["fo_one"]);
  feed(&mut app, 8);
  app.local(Local::Tour);
  app.redraw();
  assert_eq!(at(&app), Some(0));
  assert!(chat_has(&mut app, 0xffffff), "the lines show around the card");
  // the next card covers it again
  named(&mut app, NamedKey::ArrowRight);
  app.redraw();
  assert!(!chat_has(&mut app, 0xffffff), "only the look card is see-through");
  named(&mut app, NamedKey::ArrowLeft);
  app.redraw();
  assert!(chat_has(&mut app, 0xffffff), "and back");
  crate::store::remove("tour");
}

#[test]
fn stripes_switch_the_real_setting_and_the_chat_behind_changes_at_once() {
  let (mut app, _rx) = boot(&["fo_one"]);
  feed(&mut app, 8);
  app.local(Local::Tour);
  app.redraw();
  assert!(!app.set.zebra, "zebra default off");
  assert!(!chat_has_band(&mut app, 0x444444), "no stripes");
  named(&mut app, NamedKey::Space);
  app.redraw();
  assert!(app.set.zebra, "the settings window's own switch");
  assert!(crate::model::schema::def("zebra").unwrap().on(&app.set) == Some(true));
  assert!(chat_has_band(&mut app, 0x444444), "the stripes are on the lines behind the card");
  // enter turns it too, and a click on the row
  named(&mut app, NamedKey::Enter);
  app.redraw();
  assert!(!app.set.zebra && !chat_has_band(&mut app, 0x444444));
  assert_eq!(at(&app), Some(0), "enter on the look card switches, it does not move on");
  let g = app.tour_geo().unwrap();
  app.pointer = (g.rows[0].x + 2, g.rows[0].y + 2);
  app.click();
  assert!(app.set.zebra);
  crate::store::remove("tour");
}

#[test]
fn text_size_is_a_two_way_switch_on_the_zoom_and_any_other_size_reads_off() {
  let (mut app, _rx) = boot(&["fo_one"]);
  feed(&mut app, 4);
  app.local(Local::Tour);
  typed(&mut app, "j");
  assert_eq!(app.tour.as_ref().unwrap().row, 1);
  let big = app.res.text.font_px;
  named(&mut app, NamedKey::Space);
  assert_eq!(app.set.zoom, 90, "the smallest the zoom allows");
  assert_eq!(app.res.text.font_px, 14.0, "one size down: the zoom's floor is 90%, 13.5px");
  assert!(app.res.text.font_px < big, "the chat re-laid itself");
  named(&mut app, NamedKey::Space);
  assert_eq!((app.set.zoom, app.res.text.font_px), (100, 15.0), "off is ours, the default");
  // a size set elsewhere reads as off: one tap lands on 13
  app.zoom_to(150);
  app.redraw();
  assert!(!crate::model::tour::Row::Small.on(&app.set));
  named(&mut app, NamedKey::Space);
  assert_eq!(app.set.zoom, 90);
  crate::store::remove("tour");
}

#[test]
fn the_look_card_keys_move_and_skip_and_nothing_else_changes() {
  let (mut app, _rx) = fresh();
  first_channel(&mut app);
  assert_eq!(at(&app), Some(0));
  let before = app.set;
  typed(&mut app, "k");
  assert_eq!(app.tour.as_ref().unwrap().row, 0, "stops at the top");
  typed(&mut app, "jjj");
  assert_eq!(app.tour.as_ref().unwrap().row, 1, "stops at the bottom");
  assert!(app.set == before, "moving changes nothing");
  assert!(seen(), "shown once: remembered from the moment it shows");
  named(&mut app, NamedKey::Escape);
  assert!(app.tour.is_none() && app.set == before, "esc skips, nothing was switched");
  let (mut again, _rx) = boot(&[]);
  first_channel(&mut again);
  assert!(again.tour.is_none(), "and it stays skipped");
  crate::store::remove("tour");
}

#[test]
fn done_keeps_the_look_that_was_picked() {
  let (mut app, _rx) = boot(&["fo_one"]);
  feed(&mut app, 4);
  app.local(Local::Tour);
  named(&mut app, NamedKey::Space);
  typed(&mut app, "j");
  named(&mut app, NamedKey::Space);
  named(&mut app, NamedKey::Escape);
  assert!(app.tour.is_none() && app.set.zebra && app.set.zoom == 90);
  app.redraw();
  assert_eq!(app.res.text.font_px, 14.0, "the chat stays as it was set");
  crate::store::remove("tour");
}

// the first-run form: tab goes row to row, not to the + at the end of each
#[test]
fn tab_in_the_first_run_form_goes_to_the_next_rows_field_and_not_the_plus() {
  use crate::model::chan::Stop;
  let (mut app, _rx) = fresh();
  app.first_run();
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Field(0));
  named(&mut app, NamedKey::Tab);
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Field(1), "kick's field, not twitch's +");
  named(&mut app, NamedKey::Tab);
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Field(2));
  app.mods = winit::keyboard::ModifiersState::SHIFT;
  named(&mut app, NamedKey::Tab);
  app.mods = winit::keyboard::ModifiersState::empty();
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Field(1), "shift-tab goes back the same way");
  // the + is still reachable (the arrow keys visit every stop) and tab on it goes on as before
  named(&mut app, NamedKey::ArrowUp);
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Plus(0));
  named(&mut app, NamedKey::Tab);
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Field(1));
  crate::store::remove("tour");
}

// the edit form keeps walking every field and button (the + included)
#[test]
fn tab_in_an_edit_form_still_walks_every_stop() {
  use crate::model::chan::Stop;
  let (mut app, _rx) = boot(&["fo_one"]);
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.open_form(Some(i));
  named(&mut app, NamedKey::Tab);
  assert_eq!(app.form.as_ref().unwrap().at(), Stop::Plus(0));
}

fn live_rows() -> Vec<crate::model::browse::Row> {
  let v = serde_json::json!({"streams": [
    {"platform": "twitch", "username": "fo_big", "displayName": "fo_big", "viewerCount": 4200, "category": "just chatting", "title": "hello"},
    {"platform": "kick", "username": "x_kick", "displayName": "x_kick", "viewerCount": 900, "category": "slots", "title": "spin"},
    {"platform": "youtube", "username": "ignored", "displayName": "yt one", "channelId": "UCabcdefghijklmnopqrstuv", "viewerCount": 5},
    {"platform": "twitch", "username": "fo_b", "viewerCount": 4}, {"platform": "twitch", "username": "fo_c", "viewerCount": 3},
    {"platform": "twitch", "username": "fo_d", "viewerCount": 2}]});
  crate::model::browse::top(&v).unwrap()
}

#[test]
fn the_first_run_form_asks_for_whos_live_and_lists_them_with_no_login() {
  use crate::net::browse::Ask;
  let (mut app, mut rx) = fresh();
  assert!(app.me.is_none(), "no login anywhere in this test");
  app.first_run();
  let asked: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
  assert!(
    asked.iter().any(|c| matches!(c, Cmd::Social(crate::net::social::Cmd::Browse { ask: Ask::Top, .. }))),
    "the public live list is asked for"
  );
  assert!(app.form.as_ref().unwrap().live.is_empty(), "nothing shows until it answers");
  app.on_browse(super::browse::LIVE_ASK, Ok(crate::net::browse::Got { rows: live_rows() }));
  let f = app.form.as_ref().unwrap();
  assert_eq!(f.live.len(), crate::model::chan::LIVE_MAX, "at most {} rows", crate::model::chan::LIVE_MAX);
  app.redraw();
  let g = app.form_geo();
  assert_eq!(g.live.len(), crate::model::chan::LIVE_MAX);
  assert!(g.live_head.is_some() && g.live.iter().all(|r| g.panel.contains(r.x, r.y) && r.right() <= g.panel.right()));
  assert!(g.live[0].y >= g.rows.last().unwrap().field.bottom(), "under the fields");
  assert!(g.live.last().unwrap().bottom() <= g.ok.y, "over the buttons");
  assert!(g.panel.bottom() <= app.chat_area().bottom(), "the whole form is in the window at 420 wide");
  // a click on the second row opens its channel and the tour follows, with nothing typed
  let r = g.live[1];
  app.pointer = (r.x + 4, r.y + 4);
  app.click();
  assert!(app.form.is_none(), "added");
  assert!(app.tabs.iter().any(|t| t.sources.iter().any(|s| &*s.1 == "x_kick")), "kick's channel is a tab");
  assert_eq!(at(&app), Some(0), "and the tour comes next, as after a typed name");
  crate::store::remove("tour");
}

#[test]
fn enter_on_a_live_row_picks_it_and_a_failed_list_shows_nothing() {
  use crate::model::chan::Stop;
  let (mut app, _rx) = fresh();
  app.first_run();
  // offline: no list, no noise, the form works as before
  app.on_browse(super::browse::LIVE_ASK, Err(0));
  assert!(app.form.as_ref().unwrap().live.is_empty());
  app.on_browse(super::browse::LIVE_ASK, Ok(crate::net::browse::Got { rows: live_rows() }));
  app.form.as_mut().unwrap().go(Stop::Live(0));
  named(&mut app, NamedKey::Enter);
  assert!(app.form.is_none());
  assert!(app.tabs.iter().any(|t| t.sources.iter().any(|s| &*s.1 == "fo_big")));
  crate::store::remove("tour");
}

// a late answer for a form that is gone, or an edit form, is dropped
#[test]
fn a_live_answer_never_lands_in_an_edit_form_or_a_closed_one() {
  let (mut app, _rx) = boot(&["fo_one"]);
  app.on_browse(super::browse::LIVE_ASK, Ok(crate::net::browse::Got { rows: live_rows() }));
  assert!(app.form.is_none());
  let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.open_form(Some(i));
  app.on_browse(super::browse::LIVE_ASK, Ok(crate::net::browse::Got { rows: live_rows() }));
  assert!(app.form.as_ref().unwrap().live.is_empty(), "only the first-run form lists who is live");
}
