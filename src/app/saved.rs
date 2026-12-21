// the posts you saved (ext saved-view.js): a list screen from /saved or space b, newest first, fifty a page
// (the end of the list asks for the next). enter opens the post in the feed tab (its thread), x unsaves it at
// once and leaves the row struck so u can put it back, r asks again. a failed unsave puts the row back
use std::collections::HashSet;

use winit::keyboard::{Key, NamedKey};

use super::App;
use super::screen::{Page, Target};
use crate::i18n::t;
use crate::model::saved::{self, Row};
use crate::model::tabs::Kind;
use crate::net::{Cmd, social};
use crate::ui::sheet::L;
use crate::util::time::now_ms;

struct Item {
  row: Row,
  // struck: unsaved here, still on screen so u brings it back
  gone: bool,
  // a put-back the server refused
  failed: bool,
}

#[derive(Default)]
pub(super) struct Saved {
  items: Vec<Item>,
  // the cursor to ask the next page with (None: the end, or nothing read yet)
  next: Option<Box<str>>,
  busy: bool,
  loaded: bool,
  // the last ask's http status (0 = no answer)
  err: Option<u16>,
  // ids unsaved here: a page landing late never brings one back
  removed: HashSet<Box<str>>,
  // struck rows, the last one first to come back
  trail: Vec<Box<str>>,
}

impl Saved {
  fn find(&mut self, id: &str) -> Option<&mut Item> {
    self.items.iter_mut().find(|i| &*i.row.id == id)
  }

  // why there are no rows, or what went wrong with the last ask
  fn note(&self, me: bool) -> &'static str {
    match self.err {
      _ if !me => t("app.feed.login_first"),
      Some(401) => t("app.feed.login_first"),
      Some(429) => t("app.saved.err_busy"),
      Some(0) => t("app.saved.err_offline"),
      Some(_) => t("app.saved.err_load"),
      None if self.loaded && self.items.is_empty() => t("app.saved.empty"),
      None if !self.loaded => t("app.following.loading"),
      None => "",
    }
  }

  pub(super) fn lines(&self, me: bool, now: i64) -> (Vec<L>, Vec<Target>) {
    if self.items.is_empty() {
      return (vec![L::Row { a: self.note(me).into(), b: String::new(), pill: None }], vec![Target::None]);
    }
    let lines = self
      .items
      .iter()
      .map(|i| {
        let (a, b) = if i.gone {
          (i.row.author.to_string(), t(if i.failed { "app.saved.restore_failed" } else { "app.saved.removed" }).into())
        } else {
          (format!("{:>3} {}", saved::age(i.row.at, now), i.row.author), i.row.text.to_string())
        };
        L::Row { a, b, pill: None }
      })
      .collect();
    (lines, (0..self.items.len()).map(Target::Saved).collect())
  }

  pub(super) fn title(&self) -> String {
    let n = self.items.iter().filter(|i| !i.gone).count();
    if self.loaded && n > 0 {
      format!("{} {n}{}", t("app.saved.title"), if self.next.is_some() { "+" } else { "" })
    } else {
      t("app.saved.title").into()
    }
  }

  // the dim line under the list: why a load failed while rows are still shown
  pub(super) fn tip(&self, me: bool) -> &'static str {
    if self.items.is_empty() { "" } else { self.note(me) }
  }
}

impl App {
  // /saved, space b
  pub(super) fn toggle_saved(&mut self) {
    if self.screen_is(Page::Saved) {
      return self.close_screen();
    }
    self.saved = Saved::default();
    self.open_screen(Page::Saved);
    self.saved_more();
    self.saved_refresh();
  }

  // ask for the next page (the first when nothing is read), one ask at a time
  fn saved_more(&mut self) {
    let s = &mut self.saved;
    if s.busy || (s.loaded && s.next.is_none() && s.err.is_none()) {
      return;
    }
    if self.me.is_none() {
      s.err = Some(401);
      return;
    }
    s.busy = true;
    s.err = None;
    let cursor = s.next.clone();
    self.net.send(Cmd::Social(social::Cmd::Saved { cursor }));
  }

  pub(super) fn on_saved(&mut self, _later: bool, res: Result<saved::Page, u16>) {
    let s = &mut self.saved;
    s.busy = false;
    match res {
      Ok(p) => {
        s.loaded = true;
        s.err = None;
        s.next = p.next;
        let room = saved::MAX_ROWS.saturating_sub(s.items.len());
        let fresh: Vec<Item> = p
          .rows
          .into_iter()
          .filter(|r| !s.removed.contains(&r.id) && !s.items.iter().any(|i| i.row.id == r.id))
          .take(room)
          .map(|row| Item { row, gone: false, failed: false })
          .collect();
        s.items.extend(fresh);
        // the cap holds the list: no more asks
        if s.items.len() >= saved::MAX_ROWS {
          s.next = None;
        }
      }
      Err(status) => {
        s.err = Some(status);
        if status == 401 {
          self.lapsed();
        }
      }
    }
    self.saved_refresh();
    self.wake();
  }

  // the screen's rows, read fresh
  pub(super) fn saved_refresh(&mut self) {
    if !self.screen_is(Page::Saved) {
      return;
    }
    let (lines, marks) = self.saved.lines(self.me.is_some(), now_ms());
    if let Some(s) = &mut self.screen {
      (s.shown, s.marks) = (lines, marks);
      let (l, _) = s.lines(&self.set);
      s.st.settle(&l);
    }
  }

  // x unsaves the picked row, u puts the struck one back (the picked one, else the last struck), r asks again.
  // false = not mine (the screen's own keys, or one of them)
  pub(super) fn saved_key(&mut self, key: &Key<&str>) -> bool {
    if self.mods.control_key() {
      return false;
    }
    let at = self.screen.as_ref().and_then(|s| match s.target() {
      Some(Target::Saved(i)) => Some(i),
      _ => None,
    });
    // the cursor on the last row asks for the page after it
    if at.is_some_and(|i| i + 1 >= self.saved.items.len()) && self.saved.next.is_some() {
      self.saved_more();
    }
    match key {
      Key::Character("r") => {
        self.saved.err = None;
        self.saved_more();
      }
      Key::Character("x") => self.saved_unsave(at),
      Key::Character("u") => self.saved_undo(at),
      Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => match at.and_then(|i| self.saved.items.get(i)) {
        Some(i) if !i.gone => {
          let id = i.row.id.clone();
          self.saved_open(&id);
        }
        _ => {}
      },
      _ => return false,
    }
    self.saved_refresh();
    true
  }

  // enter or a click on a row
  pub(super) fn saved_pick(&mut self, i: usize) {
    if let Some(it) = self.saved.items.get(i).filter(|it| !it.gone) {
      let id = it.row.id.clone();
      self.saved_open(&id);
    }
  }

  // the post's thread in the feed tab, else its public page in the browser (the feed tab is off)
  pub(super) fn saved_open(&mut self, id: &str) {
    self.close_screen();
    match self.tab_of(Kind::Feed).filter(|&i| self.visible(i)) {
      Some(i) => {
        self.select(i);
        self.feed_open(id);
      }
      None => self.open_link(&format!("https://heatsync.org/share/{}", crate::util::path_seg(id))),
    }
  }

  fn saved_unsave(&mut self, at: Option<usize>) {
    let Some(i) = at else { return };
    let Some(it) = self.saved.items.get_mut(i).filter(|it| !it.gone) else { return };
    let id = it.row.id.clone();
    // the mark says "saved" first, so the press flips it off (a post never asked about reads as not saved)
    self.feed.marks.pushed(&id, true);
    if self.feed.marks.begin(&id).is_none() {
      return;
    }
    it.gone = true;
    it.failed = false;
    self.saved.removed.insert(id.clone());
    self.saved.trail.push(id.clone());
    self.net.send(Cmd::Social(social::Cmd::Bookmark { id, on: false }));
  }

  fn saved_undo(&mut self, at: Option<usize>) {
    let picked = at.and_then(|i| self.saved.items.get(i)).filter(|it| it.gone).map(|it| it.row.id.clone());
    let Some(id) = picked.or_else(|| self.saved.trail.last().cloned()) else { return };
    if self.feed.marks.begin(&id).is_none() {
      return;
    }
    self.net.send(Cmd::Social(social::Cmd::Bookmark { id, on: true }));
  }

  // a bookmark press settled (the feed's own answer path calls this too)
  pub(super) fn saved_settled(&mut self, id: &str, on: bool, ok: bool) {
    let s = &mut self.saved;
    let Some(it) = s.find(id) else { return };
    match (on, ok) {
      // the unsave failed: the row is back
      (false, false) => {
        it.gone = false;
        s.removed.remove(id);
        s.trail.retain(|t| &**t != id);
      }
      // the put-back worked
      (true, true) => {
        it.gone = false;
        it.failed = false;
        s.removed.remove(id);
        s.trail.retain(|t| &**t != id);
      }
      (true, false) => it.failed = true,
      (false, true) => {}
    }
    self.saved_refresh();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::saved::Page as Got;

  fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(720, 400);
    app.me = Some(crate::net::auth::Me {
      username: "mellen".into(),
      platform: "twitch".into(),
      twitch: None,
      twitch_id: None,
      names: vec!["mellen".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    // what a start sends is not under test
    while rx.try_recv().is_ok() {}
    (app, rx)
  }

  fn row(id: &str, who: &str, text: &str) -> Row {
    Row { id: id.into(), author: who.into(), text: text.into(), at: now_ms() - 5 * 60_000 }
  }

  fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
  }

  fn press(app: &mut App, k: &'static str) {
    app.on_key(Key::Character(k), Some(k));
  }

  fn shown(app: &App) -> Vec<String> {
    let s = app.screen.as_ref().unwrap();
    let (lines, _) = s.lines(&app.set);
    lines
      .into_iter()
      .map(|l| match l {
        L::Row { a, b, .. } => format!("{a} | {b}"),
        _ => String::new(),
      })
      .collect()
  }

  #[test]
  fn the_screen_asks_once_and_lists_what_came_back_with_its_age() {
    let (mut app, mut rx) = boot();
    app.toggle_saved();
    assert!(app.screen_is(Page::Saved));
    assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Social(social::Cmd::Saved { cursor: None })]));
    app.toggle_saved();
    assert!(!app.screen_is(Page::Saved), "the same key closes it");
    app.toggle_saved();
    sent(&mut rx);
    app.on_saved(false, Ok(Got { rows: vec![row("a1", "ann", "first"), row("b2", "bob", "second")], next: None }));
    assert_eq!(shown(&app), [" 5m ann | first", " 5m bob | second"]);
    assert!(app.saved.title().ends_with(" 2"), "{}", app.saved.title());
  }

  #[test]
  fn an_empty_answer_and_a_failed_one_say_so_in_plain_words() {
    let (mut app, _rx) = boot();
    app.toggle_saved();
    app.on_saved(false, Ok(Got::default()));
    assert_eq!(shown(&app), [format!("{} | ", t("app.saved.empty"))]);
    let (mut app, _rx) = boot();
    app.toggle_saved();
    app.on_saved(false, Err(0));
    assert_eq!(shown(&app), [format!("{} | ", t("app.saved.err_offline"))]);
    app.on_saved(false, Err(429));
    assert!(shown(&app)[0].starts_with(t("app.saved.err_busy")));
    // signed out: no ask goes out at all
    let (mut app, mut rx) = boot();
    app.me = None;
    app.toggle_saved();
    assert!(sent(&mut rx).is_empty());
    assert!(shown(&app)[0].starts_with(t("app.feed.login_first")));
  }

  #[test]
  fn the_last_row_asks_for_the_next_page_with_its_cursor_and_a_late_page_never_repeats() {
    let (mut app, mut rx) = boot();
    app.toggle_saved();
    sent(&mut rx);
    app.on_saved(false, Ok(Got { rows: vec![row("a1", "ann", "one")], next: Some("CUR".into()) }));
    // the pick is on the last row: any key of the list asks
    press(&mut app, "j");
    let asked = sent(&mut rx);
    assert!(matches!(asked.as_slice(), [Cmd::Social(social::Cmd::Saved { cursor: Some(c) })] if &**c == "CUR"));
    // one ask at a time
    press(&mut app, "j");
    assert!(sent(&mut rx).is_empty());
    app.on_saved(true, Ok(Got { rows: vec![row("a1", "ann", "one"), row("c3", "cy", "three")], next: None }));
    assert_eq!(shown(&app).len(), 2, "a row twice is one row");
  }

  #[test]
  fn x_strikes_a_row_and_unsaves_it_u_brings_it_back_and_a_refusal_restores_it() {
    let (mut app, mut rx) = boot();
    app.toggle_saved();
    sent(&mut rx);
    app.on_saved(false, Ok(Got { rows: vec![row("a1", "ann", "one"), row("b2", "bob", "two")], next: None }));
    press(&mut app, "x");
    let out = sent(&mut rx);
    assert!(
      matches!(out.as_slice(), [Cmd::Social(social::Cmd::Bookmark { id, on: false })] if &**id == "a1"),
      "{}",
      out.len()
    );
    assert_eq!(shown(&app)[0], format!("ann | {}", t("app.saved.removed")));
    // a page landing late never brings it back
    app.on_saved(true, Ok(Got { rows: vec![row("a1", "ann", "one")], next: None }));
    assert_eq!(shown(&app).len(), 2);
    // the server refused: the row is back
    app.on_bookmarked("a1".into(), false, Err(500));
    assert!(shown(&app)[0].ends_with("| one"));
    // strike it again, settle it, then u puts it back
    app.on_bookmarked("a1".into(), false, Ok(()));
    press(&mut app, "x");
    sent(&mut rx);
    app.on_bookmarked("a1".into(), false, Ok(()));
    assert!(shown(&app)[0].contains(t("app.saved.removed")));
    press(&mut app, "u");
    assert!(matches!(sent(&mut rx).as_slice(), [Cmd::Social(social::Cmd::Bookmark { id, on: true })] if &**id == "a1"));
    app.on_bookmarked("a1".into(), true, Ok(()));
    assert!(shown(&app)[0].ends_with("| one"));
  }

  #[test]
  fn enter_opens_the_post_in_the_feed_tab_and_a_struck_row_opens_nothing() {
    let (mut app, mut rx) = boot();
    app.toggle_saved();
    sent(&mut rx);
    app.on_saved(false, Ok(Got { rows: vec![row("a1", "ann", "one")], next: None }));
    app.on_key(Key::Named(NamedKey::Enter), None);
    assert!(!app.screen_is(Page::Saved));
    let out = sent(&mut rx);
    assert!(
      out.iter().any(|c| matches!(c, Cmd::Social(social::Cmd::Thread { id }) if &**id == "a1")),
      "the thread of the post is asked for"
    );
  }

  // the screen drawn: rows, the struck one, and the hint line.
  // HSC_DUMP=$d/x.ppm ... cargo test -j2 --release the_saved_screen_is_drawn
  #[test]
  fn the_saved_screen_is_drawn() {
    let (mut app, mut rx) = boot();
    app.toggle_saved();
    sent(&mut rx);
    app.on_saved(
      false,
      Ok(Got {
        rows: vec![
          row("a1", "ann", "this is the first thing i saved"),
          row("b2", "bob", "and a second one"),
          row("c3", "cy", "third"),
        ],
        next: Some("CUR".into()),
      }),
    );
    press(&mut app, "j");
    press(&mut app, "x");
    app.redraw();
    crate::bench::dump(&app.canvas);
    assert_eq!(shown(&app).len(), 3);
  }
}
