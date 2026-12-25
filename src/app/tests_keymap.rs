// the keyboard end to end: a key goes in through `on_key`, the box / mode / layer that answers is read back.
// the `?` screen's rows are tied to the handlers' source in model/keys.rs; these tests tie the handlers to behaviour
use super::*;
use crate::model::vi::Mode;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn boot() -> App {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into(), "x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let f = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(f);
  app.mode = Mode::Insert;
  app
}

fn vi_app() -> App {
  let mut app = boot();
  app.set.vi = true;
  app.mode = Mode::Normal;
  app
}

const NONE: ModifiersState = ModifiersState::empty();
const CTRL: ModifiersState = ModifiersState::CONTROL;
const ALT: ModifiersState = ModifiersState::ALT;

// a character key as winit hands it: the key and its text
fn ch(app: &mut App, mods: ModifiersState, c: &'static str) {
  app.mods = mods;
  app.on_key(Key::Character(c), Some(c));
  app.mods = NONE;
}

// a named key (no text)
fn nk(app: &mut App, mods: ModifiersState, k: NamedKey) {
  app.mods = mods;
  app.on_key(Key::Named(k), None);
  app.mods = NONE;
}

fn typed(app: &mut App, s: &'static str) {
  for i in 0..s.len() {
    if s.is_char_boundary(i) {
      let c = &s[i..i + s[i..].chars().next().unwrap().len_utf8()];
      app.on_key(Key::Character(c), Some(c));
    }
  }
}

// every editing key of the plain (non-vi) box, from the same start: "hello world", caret at `at`
#[test]
fn the_plain_box_keys_each_do_their_one_documented_thing() {
  use NamedKey as N;
  enum K {
    C(&'static str),
    N(NamedKey),
  }
  // (key, mods, caret before, text after, caret after)
  let table: &[(K, ModifiersState, usize, &str, usize)] = &[
    // ctrl+a picks the whole line (the caret ends at its end); ctrl+e still jumps there
    (K::C("a"), CTRL, 0, "hello world", 11),
    (K::C("e"), CTRL, 0, "hello world", 11),
    (K::N(N::Home), NONE, 6, "hello world", 0),
    (K::N(N::End), NONE, 2, "hello world", 11),
    (K::N(N::ArrowLeft), NONE, 11, "hello world", 10),
    (K::N(N::ArrowRight), NONE, 0, "hello world", 1),
    (K::N(N::ArrowLeft), NONE, 0, "hello world", 0),
    (K::N(N::ArrowRight), NONE, 11, "hello world", 11),
    (K::N(N::ArrowLeft), CTRL, 11, "hello world", 6),
    (K::N(N::Backspace), NONE, 11, "hello worl", 10),
    (K::N(N::Backspace), NONE, 0, "hello world", 0),
    (K::N(N::Backspace), CTRL, 11, "hello ", 6),
    (K::C("w"), CTRL, 11, "hello ", 6),
    (K::N(N::Delete), NONE, 0, "ello world", 0),
    (K::N(N::Delete), NONE, 11, "hello world", 11),
    (K::C("u"), CTRL, 5, " world", 0),
    (K::C("k"), CTRL, 5, "hello", 5),
  ];
  for (i, (key, mods, at, text, caret)) in table.iter().enumerate() {
    let mut app = boot();
    app.line.set_text("hello world".to_owned());
    app.line.cursor = *at;
    match key {
      K::C(c) => ch(&mut app, *mods, c),
      K::N(k) => nk(&mut app, *mods, *k),
    }
    assert_eq!((app.line.text.as_str(), app.line.cursor), (*text, *caret), "row {i}");
    assert_eq!(app.mode, Mode::Insert, "row {i}: a box key never changes the mode");
  }
}

#[test]
fn undo_and_redo_walk_a_typed_run_as_one_step() {
  let mut app = boot();
  typed(&mut app, "hello");
  ch(&mut app, CTRL, "z");
  assert_eq!(app.line.text, "", "a run of letters is one step");
  ch(&mut app, CTRL, "y");
  assert_eq!(app.line.text, "hello");
}

#[test]
fn typing_inserts_at_the_caret_and_the_caret_walks_whole_graphemes() {
  let mut app = boot();
  app.line.set_text("ab".to_owned());
  app.line.cursor = 1;
  ch(&mut app, NONE, "é");
  assert_eq!(app.line.text, "aéb");
  // a family is one grapheme of several scalars: left steps over all of it, backspace removes all of it
  let mut app = boot();
  let fam = "👨\u{200d}👩\u{200d}👧";
  app.line.set_text(format!("a{fam}b"));
  app.line.cursor = app.line.text.len();
  nk(&mut app, NONE, NamedKey::ArrowLeft);
  nk(&mut app, NONE, NamedKey::ArrowLeft);
  assert_eq!(app.line.cursor, 1, "two steps left of `b` land before the family, not inside it");
  nk(&mut app, NONE, NamedKey::ArrowRight);
  nk(&mut app, NONE, NamedKey::Backspace);
  assert_eq!(app.line.text, "ab");
  // a combining mark stays with its letter
  let mut app = boot();
  app.line.set_text("e\u{301}x".to_owned());
  app.line.cursor = app.line.text.len();
  nk(&mut app, NONE, NamedKey::ArrowLeft);
  nk(&mut app, NONE, NamedKey::Backspace);
  assert_eq!(app.line.text, "x");
}

// the one rule of a keyboard-first box: a key that fires an action never also types its letter.
// with the box empty, any letter that landed in it shows
#[test]
fn no_ctrl_or_alt_key_types_a_character() {
  // these open a dialog, a form, the clipboard or the network: their effects are other tests' business
  let leaves = ["o", "l", "t", "p", "f", "b", "v", ",", ";"];
  for mode_vi in [false, true] {
    for c in ('a'..='z').chain('0'..='9') {
      let s: &'static str = Box::leak(c.to_string().into_boxed_str());
      for mods in [CTRL, ALT] {
        if mods == CTRL && leaves.contains(&s) {
          continue;
        }
        let mut app = if mode_vi { vi_app() } else { boot() };
        if mode_vi {
          app.enter_insert();
        }
        ch(&mut app, mods, s);
        assert_eq!(app.line.text, "", "{mods:?}-{s} typed into the box (vi {mode_vi})");
      }
    }
  }
}

#[test]
fn vi_normal_letters_never_type_and_the_modes_swap_on_i_and_esc() {
  let mut app = vi_app();
  app.line.set_text("hello".to_owned());
  for c in ["z", "q", "Z", "9", "?"] {
    ch(&mut app, NONE, c);
    assert_eq!(app.line.text, "hello", "{c} typed in normal mode");
    assert_eq!(app.mode, Mode::Normal);
  }
  ch(&mut app, NONE, "i");
  assert_eq!(app.mode, Mode::Insert);
  ch(&mut app, NONE, "X");
  assert!(app.line.text.contains('X'), "insert types");
  nk(&mut app, NONE, NamedKey::Escape);
  assert_eq!(app.mode, Mode::Normal);
  // `A` appends at the end, `I` inserts at the start
  app.line.set_text("hello".to_owned());
  ch(&mut app, NONE, "A");
  assert_eq!((app.mode, app.line.cursor), (Mode::Insert, 5));
  nk(&mut app, NONE, NamedKey::Escape);
  ch(&mut app, NONE, "I");
  assert_eq!((app.mode, app.line.cursor), (Mode::Insert, 0));
}

#[test]
fn vi_normal_motions_and_edits_move_the_box_like_vim() {
  let mut app = vi_app();
  app.line.set_text("hello world".to_owned());
  ch(&mut app, NONE, "0");
  assert_eq!(app.line.cursor, 0);
  ch(&mut app, NONE, "$");
  assert_eq!(app.line.cursor, 10, "the end settles onto the last char");
  ch(&mut app, NONE, "0");
  ch(&mut app, NONE, "x");
  assert_eq!(app.line.text, "ello world");
  ch(&mut app, NONE, "d");
  ch(&mut app, NONE, "d");
  assert_eq!(app.line.text, "");
  assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn vi_ctrl_chords_that_are_not_bound_do_nothing_in_normal_mode() {
  let mut app = vi_app();
  app.line.set_text("hello".to_owned());
  for c in ["x", "i", "a", "h", "j", "q", "y", "s"] {
    ch(&mut app, CTRL, c);
    assert_eq!((app.line.text.as_str(), app.mode), ("hello", Mode::Normal), "ctrl-{c}");
  }
}

#[test]
fn space_is_the_leader_and_gt_steps_a_tab_only_in_vi() {
  let mut app = vi_app();
  let first = app.active;
  nk(&mut app, NONE, NamedKey::Space);
  ch(&mut app, NONE, "]");
  assert_ne!(app.active, first, "space ] steps to the next tab");
  nk(&mut app, NONE, NamedKey::Space);
  ch(&mut app, NONE, "[");
  assert_eq!(app.active, first);
  ch(&mut app, NONE, "g");
  ch(&mut app, NONE, "t");
  assert_ne!(app.active, first, "gt");
  ch(&mut app, NONE, "g");
  ch(&mut app, SHIFT_ONLY, "T");
  assert_eq!(app.active, first, "gT");
  // the leader leaves the box alone
  assert_eq!(app.line.text, "");
  // without vi the same letters are text
  let mut plain = boot();
  let at = plain.active;
  typed(&mut plain, "gt");
  assert_eq!((plain.active, plain.line.text.as_str()), (at, "gt"));
}

const SHIFT_ONLY: ModifiersState = ModifiersState::SHIFT;

// the global keys answer in both modes and from the box
#[test]
fn global_keys_work_the_same_in_insert_normal_and_vi() {
  for vi in [false, true] {
    for normal in [false, true] {
      if normal && !vi {
        continue;
      }
      let mk = || {
        let mut a = if vi { vi_app() } else { boot() };
        a.mode = if normal { Mode::Normal } else { Mode::Insert };
        a
      };
      let tag = format!("vi {vi} normal {normal}");
      // alt-1 / alt-2 pick the tab by place
      let mut a = mk();
      let want = a.nth_visible(1).unwrap();
      ch(&mut a, ALT, "2");
      assert_eq!(a.active, want, "alt-2 ({tag})");
      ch(&mut a, ALT, "1");
      assert_eq!(a.active, a.nth_visible(0).unwrap(), "alt-1 ({tag})");
      // ctrl-tab steps, shift reverses
      let mut a = mk();
      let start = a.active;
      nk(&mut a, CTRL, NamedKey::Tab);
      assert_ne!(a.active, start, "ctrl-tab ({tag})");
      nk(&mut a, CTRL | SHIFT_ONLY, NamedKey::Tab);
      assert_eq!(a.active, start, "ctrl-shift-tab ({tag})");
      // f1 opens the key screen and closes it again; ctrl-, the settings
      let mut a = mk();
      nk(&mut a, NONE, NamedKey::F1);
      assert!(a.screen.is_some(), "f1 ({tag})");
      nk(&mut a, NONE, NamedKey::F1);
      assert!(a.screen.is_none(), "f1 again ({tag})");
      ch(&mut a, CTRL, ",");
      assert!(a.screen.is_some(), "ctrl-, ({tag})");
      ch(&mut a, CTRL, ",");
      assert!(a.screen.is_none(), "ctrl-, again ({tag})");
      // ctrl-t opens the add-a-tab form, esc closes it, and nothing leaked into the box
      let mut a = mk();
      ch(&mut a, CTRL, "t");
      assert!(a.form.is_some(), "ctrl-t ({tag})");
      nk(&mut a, NONE, NamedKey::Escape);
      assert!(a.form.is_none(), "esc closes the form ({tag})");
      assert_eq!(a.line.text, "", "({tag})");
    }
  }
}

#[test]
fn an_enter_while_an_input_method_composes_is_not_a_send() {
  let mut app = boot();
  app.line.set_text("half typed".to_owned());
  app.ime.set("かな", None);
  nk(&mut app, NONE, NamedKey::Enter);
  assert_eq!(app.line.text, "half typed", "the candidate commit keeps the line in the box");
}

// the picker: ctrl-; opens, typing filters, tab hands the keys to the grid (hjkl move, q closes), esc backs out in steps
fn emotes(app: &mut App, names: &[&str]) {
  use crate::emotes::{Emote, Provider};
  let e = |n: &str| Emote {
    url: format!("https://cdn.7tv.app/emote/{n}/1x.webp").into(),
    w: 28,
    h: 28,
    zero_width: false,
    season: None,
    cw: 0,
  };
  app.res.emotes.set(None, Provider::SevenTv, names.iter().map(|n| ((*n).into(), e(n))).collect());
}

fn picked(app: &App) -> Option<String> {
  app.picker.as_ref().and_then(|p| p.selected()).map(|i| i.name.to_string())
}

#[test]
fn the_picker_filters_as_you_type_and_keys_in_the_grid_are_not_text() {
  let mut app = boot();
  emotes(&mut app, &["Alpha", "Beta", "Gamma", "Delta"]);
  ch(&mut app, CTRL, ";");
  assert!(app.picker.is_some(), "ctrl-; opens it");
  // the search has the keys: letters filter, case does not matter, hjkl/q/g are letters here
  for c in ["q", "g", "a"] {
    ch(&mut app, NONE, c);
  }
  assert!(app.picker.is_some(), "q in the search is a letter, not close");
  assert_eq!(app.picker.as_ref().unwrap().query, "qga");
  assert_eq!(app.line.text, "", "nothing leaks into the message box");
  nk(&mut app, NONE, NamedKey::Backspace);
  nk(&mut app, NONE, NamedKey::Backspace);
  nk(&mut app, NONE, NamedKey::Backspace);
  assert_eq!(app.picker.as_ref().unwrap().query, "");
  for c in ["G", "A"] {
    ch(&mut app, SHIFT_ONLY, c);
  }
  assert_eq!(picked(&app).as_deref(), Some("Gamma"), "a filter is case-blind");
  // esc clears the query first, then closes
  nk(&mut app, NONE, NamedKey::Escape);
  assert!(app.picker.is_some());
  assert_eq!(app.picker.as_ref().unwrap().query, "");
  nk(&mut app, NONE, NamedKey::Escape);
  assert!(app.picker.is_none());
}

#[test]
fn the_picker_selection_stops_at_both_ends_and_g_capital_g_jump() {
  let mut app = boot();
  emotes(&mut app, &["Alpha", "Beta", "Gamma"]);
  ch(&mut app, CTRL, ";");
  nk(&mut app, NONE, NamedKey::Tab);
  let first = picked(&app).expect("a selection");
  // left from the first stays (no wrap: a held key must not fall off the other end)
  nk(&mut app, NONE, NamedKey::ArrowLeft);
  assert_eq!(picked(&app).as_deref(), Some(first.as_str()));
  ch(&mut app, SHIFT_ONLY, "G");
  let last = picked(&app).unwrap();
  assert_ne!(last, first);
  nk(&mut app, NONE, NamedKey::ArrowRight);
  assert_eq!(picked(&app).as_deref(), Some(last.as_str()), "right from the last stays");
  ch(&mut app, NONE, "g");
  assert_eq!(picked(&app).as_deref(), Some(first.as_str()));
  ch(&mut app, NONE, "l");
  assert_ne!(picked(&app).as_deref(), Some(first.as_str()), "l steps right");
  ch(&mut app, NONE, "h");
  assert_eq!(picked(&app).as_deref(), Some(first.as_str()), "h steps back");
  // q closes from the grid
  ch(&mut app, NONE, "q");
  assert!(app.picker.is_none());
}

#[test]
fn enter_in_the_picker_puts_the_pick_in_the_box_and_closes() {
  let mut app = boot();
  emotes(&mut app, &["Alpha"]);
  ch(&mut app, CTRL, ";");
  nk(&mut app, NONE, NamedKey::Enter);
  assert!(app.picker.is_none());
  assert!(app.line.text.contains("Alpha"), "{}", app.line.text);
}

// enter, esc, alt-enter and the vi mode swaps, one row per key: (vi on, mode, box text, key, mods) → (mode, box text)
#[test]
fn enter_esc_and_the_vi_swaps_leave_the_mode_and_the_box_as_documented() {
  use NamedKey as N;
  let table: &[(bool, Mode, &str, NamedKey, ModifiersState, Mode, &str)] = &[
    // plain box: esc never leaves insert and keeps the words
    (false, Mode::Insert, "keep me", N::Escape, NONE, Mode::Insert, "keep me"),
    // vi box: esc leaves insert whether or not there are words
    (true, Mode::Insert, "keep me", N::Escape, NONE, Mode::Normal, "keep me"),
    (true, Mode::Insert, "", N::Escape, NONE, Mode::Normal, ""),
    // vi normal: esc stays put
    (true, Mode::Normal, "keep me", N::Escape, NONE, Mode::Normal, "keep me"),
    // tab on an empty box types nothing; alt-enter with nothing waiting on a retry changes nothing
    (false, Mode::Insert, "", N::Tab, NONE, Mode::Insert, ""),
    (false, Mode::Insert, "words", N::Enter, ALT, Mode::Insert, "words"),
    (true, Mode::Normal, "words", N::Enter, ALT, Mode::Normal, "words"),
  ];
  for (i, (vi, mode, text, key, mods, want_mode, want_text)) in table.iter().enumerate() {
    let mut app = boot();
    app.set.vi = *vi;
    app.mode = *mode;
    app.line.set_text((*text).to_owned());
    nk(&mut app, *mods, *key);
    assert_eq!((app.mode, app.line.text.as_str()), (*want_mode, *want_text), "row {i}");
  }
}

#[test]
fn i_a_and_enter_in_vi_normal_go_back_to_typing() {
  for k in ["i", "a", "I", "A"] {
    let mut app = vi_app();
    ch(&mut app, NONE, k);
    assert_eq!(app.mode, Mode::Insert, "{k}");
    assert_eq!(app.line.text, "", "{k} does not type itself");
  }
}

#[test]
fn up_and_down_walk_the_lines_you_sent_in_both_boxes() {
  for vi in [false, true] {
    let mut app = boot();
    app.set.vi = vi;
    for l in ["one", "two"] {
      app.line.set_text(l.to_owned());
      app.line.take();
    }
    app.mode = if vi { Mode::Normal } else { Mode::Insert };
    let (up, down) = (NamedKey::ArrowUp, NamedKey::ArrowDown);
    nk(&mut app, NONE, up);
    assert_eq!(app.line.text, "two", "vi {vi}");
    nk(&mut app, NONE, up);
    assert_eq!(app.line.text, "one", "vi {vi}");
    nk(&mut app, NONE, down);
    assert_eq!(app.line.text, "two", "vi {vi}");
  }
}

// a real keyboard sends shift as a key of its own before the tab. it ended the tab cycle as "any other key", so
// shift-tab started over on the space after the pick and did nothing (the ext and the site skip a bare modifier)
#[test]
fn shift_tab_steps_back_through_the_cycle_when_shift_comes_as_its_own_key() {
  use crate::emotes::{Emote, Provider};
  let mut app = boot();
  let e = |url: &str| Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  let set = [
    ("Kappa".into(), e("https://cdn.7tv.app/emote/a/1x.webp")),
    ("KappaPride".into(), e("https://cdn.7tv.app/emote/b/1x.webp")),
    ("KappaRoss".into(), e("https://cdn.7tv.app/emote/c/1x.webp")),
  ];
  app.res.emotes.set(None, Provider::SevenTv, set.into());
  app.line.insert("so Kap");
  nk(&mut app, NONE, NamedKey::Tab);
  let first = app.line.text.clone();
  nk(&mut app, NONE, NamedKey::Tab);
  let second = app.line.text.clone();
  nk(&mut app, NONE, NamedKey::Tab);
  assert_ne!(app.line.text, second);
  for (back_to, held) in [(&second, true), (&first, false)] {
    // the shift key itself, then tab with shift held, as winit hands them over
    nk(&mut app, SHIFT_ONLY, NamedKey::Shift);
    nk(&mut app, SHIFT_ONLY, NamedKey::Tab);
    assert_eq!(&app.line.text, back_to, "shift held: {held}");
  }
  // ctrl, alt and super on their own end nothing either
  for k in [NamedKey::Control, NamedKey::Alt, NamedKey::Super] {
    nk(&mut app, NONE, k);
  }
  assert!(app.complete.is_some(), "the cycle is still on");
}

// vi, typing, with one emote a half-typed word finds
fn vi_typing(typed: &[&'static str]) -> App {
  use crate::emotes::{Emote, Provider};
  let mut app = vi_app();
  let e =
    Emote { url: "https://cdn.7tv.app/emote/z/1x.webp".into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(None, Provider::SevenTv, [("zzKappa".into(), e)].into_iter().collect());
  ch(&mut app, NONE, "i");
  for c in typed {
    ch(&mut app, NONE, c);
  }
  app
}

// the finished tab cycle (and its tooltip) does not eat the esc: one press is normal mode, the pick stays
#[test]
fn vi_esc_after_a_tab_completion_goes_to_normal_at_once() {
  let mut app = vi_typing(&["z", "z"]);
  nk(&mut app, NONE, NamedKey::Tab);
  assert!(app.complete.is_some(), "the cycle is open");
  let done = app.line.text.clone();
  assert_eq!(done.trim_end(), "zzKappa");
  nk(&mut app, NONE, NamedKey::Escape);
  assert_eq!((app.mode, app.line.text.as_str()), (Mode::Normal, done.as_str()));
  assert!(app.complete.is_none(), "the tooltip is gone too");
}

#[test]
fn vi_esc_on_an_open_suggest_list_closes_it_and_goes_to_normal() {
  let mut app = vi_typing(&[":", "z", "z"]);
  app.sync_suggest();
  assert!(app.sug.list.is_some(), "the list is open");
  nk(&mut app, NONE, NamedKey::Escape);
  assert!(app.sug.list.is_none());
  assert_eq!((app.mode, app.line.text.as_str()), (Mode::Normal, ":zz"));
}
