// t on an alert: a line typed in the add box is tried on that rule, and the server says whether it would alert
// (POST /api/mention-rules/test: the site's own "try it" box). nothing is saved; the box keeps the line so it can
// be changed and tried again
use super::App;
use crate::i18n::t;
use crate::model::mrules;
use crate::net::mrules::{Fail, Op, words};

impl App {
  // t on a rule: the add box opens for the line
  pub(super) fn alert_try_start(&mut self, id: u64) {
    if self.me.is_none() {
      return self.list_note(words(&Fail::Auth));
    }
    if !self.mrules.iter().any(|r| r.id == id) {
      return;
    }
    if let Some(s) = self.screen.as_mut()
      && let Some(l) = s.ls.as_deref_mut()
    {
      (l.adding, s.typing, l.trying) = (true, true, Some(id));
      l.add.set_text(String::new());
      l.add.home();
      l.msg.clear();
    }
    self.wake();
  }

  // enter on the typed line
  pub(super) fn alert_try_send(&mut self, line: &str) {
    let Some(id) = self.ls().and_then(|l| l.trying) else { return };
    let Some(rule) = self.mrules.iter().find(|r| r.id == id).map(|r| mrules::Body {
      ty: r.ty,
      pattern: r.pattern.to_string(),
      channels: Vec::new(),
    }) else {
      return self.list_note(words(&Fail::Gone));
    };
    self.mrules_send(Op::Try { rule, line: line.to_owned() });
  }

  pub(super) fn on_tried(&mut self, res: Result<bool, Fail>) {
    match res {
      Ok(true) => self.list_note(t("settings.lists.try.alert_yes").to_owned()),
      Ok(false) => self.list_note(t("settings.lists.try.alert_no").to_owned()),
      Err(Fail::Auth) => {
        self.list_note(words(&Fail::Auth));
        self.lapsed();
      }
      Err(f) => self.list_note(words(&f)),
    }
  }
}
