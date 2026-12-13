// someone you talk to is typing a dm (`dm:typing`): a trailing "name …" row on the whispers tab for 6s, like the
// ext's. the frame names only a user id, so a person not in the list yet (no name to show) is ignored. the next
// whisper or dm that lands, any sender's, takes every such row away (the ext's next render does the same)
use std::time::{Duration, Instant};

use super::App;
use crate::model::message::{Message, Platform};
use crate::model::tabs::Kind;
use crate::model::whisper::{self, Via};
use crate::ui::theme;

const TYPING: Duration = Duration::from_secs(6);

// one person typing: their id, the name the row says, and when the row goes
pub(super) struct Typing {
  id: Box<str>,
  name: Box<str>,
  until: Instant,
}

pub(super) fn row_id(id: &str) -> Box<str> {
  format!("typing:{id}").into()
}

impl App {
  pub(super) fn on_dm_typing(&mut self, id: &str, now: Instant) {
    if self.kind() != Kind::Whispers || self.hs_uid.as_deref() == Some(id) {
      return;
    }
    let found = self.whisper.timeline.iter().find(|w| w.who.via == Via::Heatsync && *w.who.id == *id);
    let Some(name) = found.map(|w| w.who.name.clone()).filter(|n| !n.is_empty()) else { return };
    let ws = &mut self.whisper;
    ws.typing.retain(|t| *t.id != *id);
    ws.typing.push(Typing { id: id.into(), name, until: now + TYPING });
    self.typing_redraw();
  }

  // every row of the tab again, the typing rows last. the scroll and the pick stay
  pub(super) fn typing_redraw(&mut self) {
    let Some(i) = self.tab_of(Kind::Whispers) else { return };
    let hide = self.hides_whispers();
    let me = self.own_id().unwrap_or(0);
    let mut rows: Vec<_> = self.whisper.timeline.iter().map(|w| whisper::message(w, hide, me)).collect();
    for t in &self.whisper.typing {
      let mut m = Message::system(crate::util::time::now_ms(), Platform::Twitch, format!("{} …", t.name));
      m.color = theme::dim();
      m.id = row_id(&t.id);
      rows.push(m);
    }
    self.tabs[i].chat().reload(rows);
    self.wake();
  }

  pub(super) fn typing_due(&self) -> Option<Instant> {
    self.whisper.typing.iter().map(|t| t.until).min()
  }

  pub(super) fn typing_tick(&mut self, now: Instant) {
    let before = self.whisper.typing.len();
    self.whisper.typing.retain(|t| t.until > now);
    if self.whisper.typing.len() != before {
      self.typing_redraw();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::whisper::{Status, Whisper, Who};
  use crate::net::{Net, NetEvent};

  fn who(id: &str, name: &str) -> Who {
    Who { via: Via::Heatsync, id: id.into(), login: name.to_lowercase().into(), name: name.into(), color: 0xffffff }
  }

  fn dm(id: &str, name: &str, text: &str) -> Whisper {
    Whisper {
      key: 0,
      ext: "".into(),
      ts: 1_000,
      out: false,
      who: who(id, name),
      text: text.into(),
      status: Status::Sent,
      refs: Box::default(),
    }
  }

  // signed in, the whispers tab up, a dm from amy (77) in the list
  fn boot() -> App {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.canvas.resize(720, 360);
    for t in &mut app.tabs {
      t.view.resize(720);
    }
    let i = app.tab_of(Kind::Whispers).expect("a whispers tab");
    app.select(i);
    app.on_whispers(vec![dm("77", "amy", "hi")], false);
    app
  }

  fn last(app: &App) -> String {
    let i = app.tab_of(Kind::Whispers).unwrap();
    app.tabs[i].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
  }

  #[test]
  fn someone_typing_is_a_name_row_at_the_foot_for_six_seconds() {
    let mut app = boot();
    let now = Instant::now();
    app.on_dm_typing("77", now);
    assert_eq!(last(&app), "amy …");
    app.on_dm_typing("77", now + Duration::from_secs(2));
    assert_eq!(app.whisper.typing.len(), 1, "typing again moves the one row's clock, not a second row");
    assert_eq!(app.typing_due(), Some(now + Duration::from_secs(8)));
    app.typing_tick(now + Duration::from_secs(7));
    assert_eq!(last(&app), "amy …", "still inside its time");
    app.typing_tick(now + Duration::from_secs(8));
    assert_eq!(last(&app), "hi", "the row is gone");
    assert!(app.typing_due().is_none());
  }

  #[test]
  fn a_stranger_yourself_and_another_tab_are_ignored() {
    let mut app = boot();
    let now = Instant::now();
    app.on_dm_typing("99", now);
    assert_eq!(last(&app), "hi", "no name to show");
    app.hs_uid = Some("77".into());
    app.on_dm_typing("77", now);
    assert_eq!(last(&app), "hi", "your own id");
    app.hs_uid = None;
    app.select(0);
    app.on_dm_typing("77", now);
    assert!(app.whisper.typing.is_empty(), "only while the whispers tab is up, like the ext");
  }

  #[test]
  fn a_line_that_lands_takes_the_row_away_and_goes_below_nothing() {
    let mut app = boot();
    app.on_dm_typing("77", Instant::now());
    app.on_whispers(vec![dm("77", "amy", "there")], true);
    assert!(app.whisper.typing.is_empty());
    assert_eq!(last(&app), "there", "the new line is last, no typing row left above it");
    // someone else's line ends it too, as the ext's next render does
    app.on_dm_typing("77", Instant::now());
    app.on_whispers(vec![dm("5", "bob", "yo")], true);
    assert!(app.whisper.typing.is_empty());
    assert_eq!(last(&app), "yo");
  }

  #[test]
  fn a_new_login_leaves_no_typing_row() {
    let mut app = boot();
    app.on_dm_typing("77", Instant::now());
    app.whispers_reset();
    assert!(app.whisper.typing.is_empty() && app.typing_due().is_none());
  }

  // the frame: a thread and a user id, as the server pushes it
  #[test]
  fn the_typing_frame_reads_a_user_id_and_nothing_else() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec![], false);
    let i = app.tab_of(Kind::Whispers).unwrap();
    app.select(i);
    app.on_whispers(vec![dm("77", "amy", "hi")], false);
    app.on_net(NetEvent::DmTyping("77".into()));
    assert_eq!(last(&app), "amy …");
  }
}
