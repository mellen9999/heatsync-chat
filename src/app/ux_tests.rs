// headless looks at the first-minute ux: the ? button, the key map's vi marks, the log in button in the empty box,
// the first run's form and the /login /logout /account commands. offline; set HSC_DUMP=<dir> to write each frame
// as <dir>/<name>.ppm for a look
use tokio::sync::mpsc::UnboundedReceiver;

use super::screen::{Page, Target};
use super::*;
use crate::model::settings::Local;
use crate::net::Cmd;
use crate::net::auth::{Me, Provider};
use crate::ui::canvas::Rect;
use crate::ui::sheet::L;
use crate::ui::theme;
use winit::keyboard::Key;
use winit::keyboard::NamedKey;

fn boot(chans: &[&str], w: i32, h: i32) -> (App, UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, chans.iter().map(|c| (*c).into()).collect(), false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(w, h);
  app.redraw();
  // what starting up asked of the net is not under test
  while rx.try_recv().is_ok() {}
  (app, rx)
}

fn me(twitch: Option<&str>, kick: Option<&str>) -> Me {
  Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: twitch.map(Into::into),
    twitch_id: None,
    names: vec!["me_dev".into()],
    kick: kick.map(Into::into),
    youtube: None,
    packs: vec![],
  }
}

fn dump(app: &App, name: &str) {
  if let Some(dir) = std::env::var_os("HSC_DUMP") {
    let c = &app.canvas;
    let mut out = format!("P6\n{} {}\n255\n", c.w, c.h).into_bytes();
    c.px.iter().for_each(|p| out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), out);
  }
}

fn mid(r: Rect) -> (i32, i32) {
  (r.x + r.w / 2, r.y + r.h / 2)
}

fn px(app: &App, x: i32, y: i32) -> u32 {
  app.canvas.px[(y * app.canvas.w + x) as usize]
}

fn typed(app: &mut App, s: &str) {
  app.line.set_text(s.into());
  app.send();
}

fn said(app: &App) -> String {
  app.tabs[app.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
}

fn asked(rx: &mut UnboundedReceiver<Cmd>) -> Vec<Cmd> {
  std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

#[test]
fn the_question_mark_button_sits_by_the_gear_and_opens_the_key_map() {
  let (mut app, _rx) = boot(&["fo_one"], 420, 800);
  let n = app.bar_map.len();
  assert_eq!(app.bar_hits.len(), n + 3, "the tabs, then +, the gear and the ?");
  let (gear, keys) = (app.bar_hits[n + 1], app.bar_hits[n + 2]);
  assert_eq!(
    (keys.x, keys.y, keys.w, keys.h),
    (gear.right() + 1, gear.y, gear.w, gear.h),
    "the gear's twin, past its 1px box line"
  );
  assert_eq!(px(&app, keys.x, keys.y), theme::bg(), "quiet at rest");
  // the pointer on it lights it like the gear: white, with black ink
  app.pointer = mid(keys);
  app.bar_hover();
  app.redraw();
  assert!(app.hover.keys && !app.hover.gear);
  assert_eq!(px(&app, keys.x, keys.y), theme::fg(), "hover reverses it");
  dump(&app, "keys_button_hover");
  app.click();
  assert!(app.screen_is(Page::Keys), "a click opens the key map");
  app.redraw();
  assert_eq!(px(&app, keys.x, keys.y), theme::fg(), "lit while its screen is open");
  assert_eq!(px(&app, gear.x, gear.y), theme::bg(), "the gear is not");
  // the gear swaps to settings, the ? swaps back, and a second click on its own closes it
  app.pointer = mid(gear);
  app.click();
  assert!(app.screen_is(Page::Settings));
  app.pointer = mid(keys);
  app.click();
  assert!(app.screen_is(Page::Keys));
  app.click();
  assert!(app.screen.is_none(), "the same button again closes");
  // the keys: ? in vi normal mode and f1 anywhere
  app.on_key(Key::Named(NamedKey::F1), None);
  assert!(app.screen_is(Page::Keys));
}

#[test]
fn the_key_map_marks_the_vi_rows_and_dims_them_until_vi_is_on() {
  let (mut app, _rx) = boot(&["fo_one"], 420, 800);
  app.set.vi = false;
  app.local(Local::Keys);
  app.redraw();
  dump(&app, "keys_vi_off");
  let (lines, _) = app.screen.as_ref().expect("the key map").lines(&app.set);
  // the first row whose keys end so
  fn find<'a>(lines: &'a [L], keys: &str) -> Option<&'a L> {
    lines.iter().find(|l| matches!(l, L::Row { a, .. } | L::Tint { a, .. } if a.ends_with(keys)))
  }
  // vi off: the vi rows are dim tints and say vi; the plain ones do not
  assert!(
    matches!(find(&lines, "ctrl-w"), Some(L::Tint { a, ink, .. }) if a.starts_with("vi") && *ink == theme::dim())
  );
  assert!(lines.iter().any(|l| matches!(l, L::Head(h) if h == "a picked line · vi")), "a whole group says it once");
  assert!(lines.iter().any(|l| matches!(l, L::Head(h) if h == "chat")), "a mixed group keeps its name");
  assert!(
    matches!(find(&lines, "ctrl-f"), Some(L::Row { a, .. }) if a.starts_with(' ')),
    "plain rows line up under the vi tag"
  );
  // vi on: the same rows read like any other
  app.set.vi = true;
  app.redraw();
  dump(&app, "keys_vi_on");
  let (lines, _) = app.screen.as_ref().unwrap().lines(&app.set);
  assert!(matches!(find(&lines, "ctrl-w"), Some(L::Row { a, .. }) if a.starts_with("vi")));
  assert!(!lines.iter().any(|l| matches!(l, L::Tint { a, .. } if a.starts_with("vi "))), "no vi row is dim");
}

#[test]
fn the_no_channels_hint_says_how_to_log_in_only_while_logged_out() {
  let (mut app, _rx) = boot(&[], 420, 800);
  app.me = None;
  assert!(app.hint().starts_with("no channels") && app.hint().ends_with("· ctrl-l log in"), "{}", app.hint());
  app.me = Some(me(Some("me_dev"), None));
  assert!(!app.hint().contains("log in"), "{}", app.hint());
}

#[test]
fn the_empty_box_offers_log_in_as_a_button_while_logged_out() {
  let (mut app, _rx) = boot(&["fo_one"], 420, 800);
  app.me = None;
  app.input_dirty = true;
  app.redraw();
  let r = app.login_link.expect("the hint has a button");
  assert!(app.input_area().contains(r.x, r.y) && app.hint().starts_with("ctrl-l log in"));
  dump(&app, "login_link");
  // the pointer on it reverses it; off it, it goes back
  app.pointer = mid(r);
  app.input_hover();
  app.redraw();
  assert!(app.hover.link);
  assert_eq!(px(&app, r.x + 1, r.y + 1), theme::fg(), "hover is white");
  dump(&app, "login_link_hover");
  app.pointer = (r.x, r.y - 40);
  app.input_hover();
  assert!(!app.hover.link);
  // a click asks which platform
  app.pointer = mid(r);
  app.click();
  assert!(app.pop().is_some(), "the log in chooser");
  // typing something takes the hint (and the button) away; so does being logged in
  app.close_pop();
  app.me = Some(me(Some("me_dev"), None));
  app.input_dirty = true;
  app.redraw();
  assert!(app.login_link.is_none(), "nothing to log in to");
}

#[test]
fn the_whispers_box_is_a_log_in_button_while_logged_out() {
  let (mut app, _rx) = boot(&["fo_one"], 420, 800);
  app.me = None;
  let w = app.tabs.iter().position(|t| t.kind == Kind::Whispers).expect("a whispers tab");
  app.activate(w);
  app.input_dirty = true;
  app.redraw();
  assert_eq!(app.hint(), "ctrl-l log in", "not /w usage nobody can use yet");
  let r = app.login_link.expect("a button to click, not only a key to know");
  dump(&app, "whispers_login");
  app.pointer = mid(r);
  app.click();
  assert!(app.pop().is_some(), "the log in chooser");
}

// ctrl-a in a field of the add form picks it all (as in the message box), shows it reversed, and typing over it
// replaces it: the way to clear a wrong paste without 45 backspaces
#[test]
fn ctrl_a_picks_a_whole_form_field_and_typing_replaces_it() {
  let (mut app, _rx) = boot(&[], 420, 800);
  app.first_run();
  for c in "https://wrong.example/link".chars() {
    let s = c.to_string();
    app.form_key(Key::Character(&s), Some(&s));
  }
  app.redraw();
  let before = app.canvas.px.clone();
  app.mods = winit::keyboard::ModifiersState::CONTROL;
  app.form_key(Key::Character("a"), Some("a"));
  app.mods = winit::keyboard::ModifiersState::empty();
  let f = app.form.as_ref().unwrap();
  assert_eq!(f.fields[0].selection(), Some(0..f.fields[0].text.len()), "all of it is picked");
  app.redraw();
  dump(&app, "form_ctrl_a");
  assert!(app.canvas.px != before, "the pick is drawn");
  app.form_key(Key::Character("x"), Some("x"));
  assert_eq!(app.form.as_ref().unwrap().fields[0].text, "x", "typing over the pick replaces it");
  // backspace clears a pick too
  app.mods = winit::keyboard::ModifiersState::CONTROL;
  app.form_key(Key::Character("a"), Some("a"));
  app.mods = winit::keyboard::ModifiersState::empty();
  app.form_key(Key::Named(winit::keyboard::NamedKey::Backspace), None);
  assert_eq!(app.form.as_ref().unwrap().fields[0].text, "");
}

#[test]
fn a_first_run_opens_the_add_channel_form_once() {
  let (mut app, _rx) = boot(&[], 420, 800);
  assert!(app.form.is_none(), "the window itself opens nothing");
  app.first_run();
  let f = app.form.as_ref().expect("the form is up");
  assert!(f.welcome && f.edit.is_none());
  app.redraw();
  dump(&app, "first_run");
  // esc leaves the plain empty window, which still says what to do; the form does not come back
  app.on_key(Key::Named(NamedKey::Escape), None);
  assert!(app.form.is_none());
  app.first_run();
  assert!(app.form.is_none(), "once per run");
  assert!(app.hint().contains("ctrl-t"));
  // any channel at all, and the window opens as it always did
  let (mut app, _rx) = boot(&["fo_one"], 420, 800);
  app.first_run();
  assert!(app.form.is_none());
}

#[test]
fn opening_a_channel_by_any_route_closes_the_first_run_box() {
  use crate::model::chan::Spec;
  // a second launch with a channel (the raise), a click on a live dot, a typed command: all end in a tab
  for how in 0..2 {
    let (mut app, _rx) = boot(&[], 420, 800);
    app.first_run();
    assert!(app.form.is_some());
    let spec = Spec::from_line("x_q").unwrap();
    if how == 0 {
      app.open_look(&spec);
    } else {
      app.add_tab(&spec);
    }
    assert!(app.form.is_none(), "route {how}: the box is gone");
    assert_eq!(&*app.tabs[app.active].name, "x_q");
  }
  // a form someone opened on purpose (add channel, edit tab) stays while a tab is picked behind it
  let (mut app, _rx) = boot(&["fo_one", "x_q"], 420, 800);
  app.open_form(None);
  app.activate(0);
  assert!(app.form.is_some());
}

#[test]
fn login_logout_and_account_by_name() {
  let (mut app, mut rx) = boot(&["fo_one"], 420, 800);
  let tab = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(tab);
  // out: /logout has nothing to do, /login kick goes straight to the browser, /login alone asks
  typed(&mut app, "/logout");
  assert!(said(&app).contains("not logged in") && asked(&mut rx).is_empty());
  typed(&mut app, "/login kick");
  assert!(matches!(asked(&mut rx)[..], [Cmd::Login(Provider::Kick)]));
  typed(&mut app, "/login nope");
  assert!(said(&app).starts_with("usage: /login") && asked(&mut rx).is_empty());
  typed(&mut app, "/login");
  assert!(app.pop().is_some(), "the chooser");
  app.close_pop();
  // /account out: three ways in; the first picked row starts that login and the screen steps aside
  typed(&mut app, "/account");
  assert!(app.screen_is(Page::Account));
  app.redraw();
  dump(&app, "account_out");
  app.screen_key(Key::Character("j"), None);
  app.screen_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen.is_none());
  assert!(matches!(asked(&mut rx)[..], [Cmd::Login(Provider::Kick)]), "the second row is kick");
  // in: the account shows who you are; a platform you lack links, one you have says so, /logout goes
  app.me = Some(me(Some("me_dev_tv"), None));
  typed(&mut app, "/login twitch");
  assert!(said(&app).contains("already linked as me_dev_tv") && asked(&mut rx).is_empty());
  typed(&mut app, "/login kick");
  assert!(matches!(asked(&mut rx)[..], [Cmd::Link(Provider::Kick)]));
  typed(&mut app, "/account");
  app.redraw();
  dump(&app, "account_in");
  // opening it signed in reads the account's privacy switches
  assert!(matches!(asked(&mut rx)[..], [Cmd::Social(crate::net::social::Cmd::Privacy(crate::net::privacy::Op::Load))]));
  let s = app.screen.as_ref().unwrap();
  let (lines, marks) = s.lines(&app.set);
  assert!(lines.iter().any(|l| matches!(l, L::Row { a, b, .. } if a == "twitch" && b == "me_dev_tv")));
  let link =
    marks.iter().position(|t| matches!(t, Target::Account(super::account::Step::Link(Provider::Kick)))).unwrap();
  assert!(matches!(lines[link], L::Row { .. }));
  // the last row is the way out
  app.screen_key(Key::Character("G"), None);
  app.screen_key(Key::Named(NamedKey::Enter), None);
  assert!(app.screen.is_none() && matches!(asked(&mut rx)[..], [Cmd::Logout]));
  typed(&mut app, "/logout");
  assert!(matches!(asked(&mut rx)[..], [Cmd::Logout]));
}

#[test]
fn open_adds_a_links_tabs_and_skips_what_is_open() {
  let (mut app, _rx) = boot(&["fo_one"], 420, 800);
  let names = |a: &App| a.tabs.iter().filter(|t| !t.sources.is_empty()).map(|t| t.name.to_string()).collect::<Vec<_>>();
  typed(&mut app, "/layout");
  assert!(said(&app).contains("paste a heatsync.org/m/ link"));
  typed(&mut app, "/layout https://evil.example/m/t:x_q");
  assert!(said(&app).contains("isn't a heatsync.org/m/ link") && names(&app) == ["fo_one"]);
  // fo_one is open: only its kick leg is new; as_ex and the youtube channel id are added
  typed(&mut app, "/layout https://heatsync.org/m/t:fo_one,k:fo_one+t:as_ex+y:UCexample000000000000002");
  assert!(said(&app).starts_with("added 3 tabs: fo_one, as_ex, UCexample000000000000002"), "{}", said(&app));
  assert!(!said(&app).contains("skipped"));
  assert_eq!(names(&app), ["fo_one", "fo_one", "as_ex", "UCexample000000000000002"]);
  // the first new tab is the one you land on
  assert_eq!(&*app.tabs[app.active].name, "fo_one");
  // again: nothing new
  typed(&mut app, "/open t:fo_one+t:as_ex");
  assert_eq!(said(&app), "already open");
  assert_eq!(names(&app).len(), 4);
  // a pasted link after /join works too, and share has something to build
  typed(&mut app, "/join https://heatsync.org/m/t:x_q");
  assert_eq!(names(&app).len(), 5);
  typed(&mut app, "/sl");
  assert!(!said(&app).contains("no channel tabs"), "{}", said(&app));
}

// the box's lines: the first is at least an emote row tall, the rest are a text line each
fn lines_of(app: &mut App, line: i32) -> i32 {
  let first = app.res.text.row(app.res.images.px(crate::ui::res::EMOTE_PX));
  1 + (app.input_h - first + line - 1).max(0) / line
}

// the empty window's hint at the default 420 wide, in every language: a few things to try, never a wall of text that
// takes the window. its middle group gives way before it wraps past two lines, and the log in at its end stays
#[test]
fn the_no_channels_hint_stays_within_three_lines_at_420_wide_in_every_language() {
  let (mut app, _rx) = boot(&[], 420, 800);
  let line = app.res.text.line_px as i32;
  for i in 0..crate::i18n::lang::CODES.len() {
    crate::i18n::set(i);
    for (signed_out, name) in [(true, "signed out"), (false, "signed in")] {
      app.me = if signed_out { None } else { Some(me(Some("me_dev"), None)) };
      app.input_dirty = true;
      app.redraw();
      let lines = lines_of(&mut app, line);
      assert!(
        lines <= 3,
        "{} {name}: the hint takes {lines} lines ({} px): {}",
        crate::i18n::lang::CODES[i],
        app.input_h,
        app.hint()
      );
    }
  }
  crate::i18n::set(crate::i18n::lang::EN);
  // english, signed out: two lines, and the way in is still the last words
  app.me = None;
  app.input_dirty = true;
  app.redraw();
  assert!(lines_of(&mut app, line) <= 2, "english is two lines: {} px", app.input_h);
  assert!(app.hint().ends_with("· ctrl-l log in"));
}
