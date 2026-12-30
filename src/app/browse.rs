// the site's public lists on one screen (model/browse.rs): the people with the most heat (/trending). j k move, enter
// opens the picked row (a person's card), r asks again, esc closes. read with no login: signed out they work the same.
// one ask at a time; an answer for a list already left is dropped by its number
use winit::keyboard::Key;

use super::App;
use super::pop::Subject;
use super::screen::{Page, Target};
use crate::i18n::{f, t};
use crate::model::browse::{Act, Row};
use crate::model::chan::Spec;
use crate::model::message::Platform;
use crate::net::browse::{Ask, Got};
use crate::net::{Cmd, social};
use crate::ui::sheet::L;

// the number the first-run form's live list asks under: no browse screen ever counts up to it
pub(super) const LIVE_ASK: u32 = u32::MAX;

#[derive(Default)]
pub(super) struct Browse {
  ask: Option<Ask>,
  // the number of the ask out now: an answer with another number is for a list already left
  id: u32,
  rows: Vec<Row>,
  busy: bool,
  // the status that said why not (0 = no answer, 1 = an answer with no list in it)
  err: Option<u16>,
}

fn title_of(ask: &Ask) -> String {
  match ask {
    Ask::Trending => t("app.browse.title.trending").into(),
    Ask::Top => t("app.browse.title.top").into(),
    Ask::Cats => t("app.browse.title.cats").into(),
    Ask::Cat { name, .. } => f("app.browse.title.cat", &[("name", name)]),
    Ask::Search(q) => f("app.browse.title.search", &[("q", q)]),
    Ask::Posts(q) => f("app.browse.title.posts", &[("q", q)]),
  }
}

impl Browse {
  // why there are no rows, or what went wrong with the last ask
  fn note(&self) -> &'static str {
    match self.err {
      Some(0) => t("app.saved.err_offline"),
      Some(429) => t("app.saved.err_busy"),
      Some(_) => t("app.saved.err_load"),
      None if self.busy => t("app.following.loading"),
      None => t("app.browse.empty"),
    }
  }

  fn lines(&self) -> (Vec<L>, Vec<Target>) {
    if self.rows.is_empty() {
      return (vec![L::Row { a: self.note().into(), b: String::new(), pill: None }], vec![Target::None]);
    }
    let lines = self.rows.iter().map(|r| L::Row { a: r.a.clone(), b: r.b.clone(), pill: None }).collect();
    (lines, (0..self.rows.len()).map(Target::Browse).collect())
  }

  pub(super) fn title(&self) -> String {
    let name = self.ask.as_ref().map(title_of).unwrap_or_default();
    if self.rows.is_empty() { name } else { format!("{name} {}", self.rows.len()) }
  }

  // the dim line under the list: why a load failed while rows are still shown
  pub(super) fn tip(&self) -> &'static str {
    if self.rows.is_empty() { "" } else { self.err.map_or("", |_| self.note()) }
  }
}

impl App {
  // open the screen on a list and ask for it
  pub(super) fn browse_open(&mut self, ask: Ask) {
    self.browse.id = self.browse.id.wrapping_add(1);
    self.browse.ask = Some(ask);
    self.browse_ask();
    if !self.screen_is(Page::Browse) {
      self.open_screen(Page::Browse);
    }
    self.browse_refresh();
  }

  fn browse_ask(&mut self) {
    let Some(ask) = self.browse.ask.clone() else { return };
    let b = &mut self.browse;
    (b.busy, b.err) = (true, None);
    b.rows.clear();
    self.net.send(Cmd::Social(social::Cmd::Browse { id: self.browse.id, ask }));
  }

  pub(super) fn on_browse(&mut self, id: u32, res: Result<Got, u16>) {
    // the first-run form's live-now list: it is its own ask, never the browse screen's
    if id == LIVE_ASK {
      if let (Ok(got), Some(f)) = (res, self.form.as_mut().filter(|f| f.welcome && f.edit.is_none())) {
        f.set_live(got.rows);
        self.wake();
      }
      return;
    }
    let b = &mut self.browse;
    if id != b.id {
      return;
    }
    b.busy = false;
    match res {
      Ok(got) => (b.rows, b.err) = (got.rows, None),
      Err(status) => b.err = Some(status),
    }
    self.browse_refresh();
    self.wake();
  }

  // the screen's rows, read fresh
  pub(super) fn browse_refresh(&mut self) {
    if !self.screen_is(Page::Browse) {
      return;
    }
    let (lines, marks) = self.browse.lines();
    if let Some(s) = &mut self.screen {
      (s.shown, s.marks) = (lines, marks);
      let (l, _) = s.lines(&self.set);
      s.st.settle(&l);
    }
  }

  // r asks again. false = not mine
  pub(super) fn browse_key(&mut self, key: &Key<&str>) -> bool {
    if self.mods.control_key() || *key != Key::Character("r") {
      return false;
    }
    if !self.browse.busy {
      self.browse.id = self.browse.id.wrapping_add(1);
      self.browse_ask();
    }
    self.browse_refresh();
    true
  }

  pub(super) fn browse_pick(&mut self, i: usize) {
    let Some(act) = self.browse.rows.get(i).map(|r| r.act.clone()) else { return };
    match act {
      Act::None => {}
      Act::Cat(slug, name) => self.browse_open(Ask::Cat { slug, name }),
      Act::Post(id) => {
        self.saved_open(&id);
      }
      Act::Room(platform, key) => {
        self.close_screen();
        let key = |p: Platform| if p == platform { &*key } else { "" };
        let spec = Spec::parse(key(Platform::Twitch), key(Platform::Kick), key(Platform::Youtube));
        match spec.and_then(|s| s.check(&self.other_specs(None)).map(|_| s)) {
          Ok(s) => self.open_look(&s),
          Err(e) => self.say(e.msg()),
        }
      }
      Act::Who(platform, chan, login) => {
        self.close_screen();
        let own = self.me.as_ref().is_some_and(|m| m.names.iter().any(|n| n.eq_ignore_ascii_case(&login)));
        self.open_card(Subject {
          platform,
          chan,
          nick: login.clone(),
          login,
          user_id: "".into(),
          msg_id: "".into(),
          color: 0,
          own,
          paint: None,
        });
      }
    }
  }
}
