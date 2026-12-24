// `/emotes undo | redo | removed | restore | sets | set`: what the list on this device keeps beside itself — the last
// changes, the pictures that left it, and named copies (emotes/history.rs, the site's shared/emote-history.ts). no
// account is needed for any of it; every line says what happened in plain words
use crate::app::App;
use crate::emotes::history::SetWhy;
use crate::emotes::say::Say;
use crate::emotes::yours::{Applied, Moved, Restored};
use crate::i18n::{f, t};

impl App {
  // undo (`again` false) or redo
  pub(in crate::app) fn yours_step(&mut self, again: bool) {
    let line = match self.res.yours.step(again) {
      Moved::Done => t(if again { "app.yours.redone" } else { "app.yours.undone" }).to_owned(),
      Moved::Nothing => t("app.yours.nothing").to_owned(),
      Moved::Failed => Say::AddFailed.line("", None),
    };
    self.say(line);
    self.yours_changed();
  }

  // the words of the pictures that left the list lately, newest first
  pub(in crate::app) fn yours_removed(&mut self) {
    let words: Vec<&str> = self.res.yours.removed().iter().take(12).map(|e| e.word()).collect();
    let line = if words.is_empty() {
      t("app.yours.removed_none").to_owned()
    } else {
      f("app.yours.removed", &[("words", &words.join(" "))])
    };
    self.say(line);
  }

  pub(in crate::app) fn yours_restore(&mut self, word: &str) {
    let line = match self.res.yours.restore(word) {
      Restored::Back(w, false) => f("app.yours.restored", &[("name", &w)]),
      Restored::Back(w, true) => f("app.yours.restored_as", &[("name", word), ("word", &w)]),
      Restored::Gone => f("app.yours.restore_gone", &[("name", word)]),
      Restored::Have => Say::AddDupe.line(word, None),
      Restored::Full => Say::AddFull.line(word, None),
      Restored::Failed => Say::AddFailed.line(word, None),
    };
    self.say(line);
    self.yours_changed();
  }

  pub(in crate::app) fn yours_sets(&mut self) {
    let names = self.res.yours.sets().join(" · ");
    let line = if names.is_empty() {
      t("app.yours.sets_none").to_owned()
    } else {
      f("app.yours.sets_list", &[("names", &names)])
    };
    self.say(line);
  }

  pub(in crate::app) fn yours_set_save(&mut self, name: &str) {
    let line = match self.res.yours.save_set(name) {
      Ok(kept) => f("app.yours.set_saved", &[("name", &kept), ("n", &self.res.yours.len().to_string())]),
      Err(Some(SetWhy::Exists)) => f("app.yours.set_exists", &[("name", name)]),
      Err(Some(SetWhy::Full)) => t("app.yours.set_full").to_owned(),
      Err(Some(SetWhy::Empty | SetWhy::Name)) => t("app.yours.set_bad").to_owned(),
      Err(None) => Say::AddFailed.line(name, None),
    };
    self.say(line);
  }

  pub(in crate::app) fn yours_set_use(&mut self, name: &str) {
    let line = match self.res.yours.apply_set(name) {
      Applied::Done { added, have, left } => {
        let said =
          f("app.yours.set_applied", &[("name", name), ("added", &added.to_string()), ("have", &have.to_string())]);
        if left > 0 { format!("{said} · {}", Say::AddFull.line(name, None)) } else { said }
      }
      Applied::Missing => f("app.yours.set_missing", &[("name", name)]),
      Applied::Failed => Say::AddFailed.line(name, None),
    };
    self.say(line);
    self.yours_changed();
  }

  pub(in crate::app) fn yours_set_rm(&mut self, name: &str) {
    let line = match self.res.yours.delete_set(name) {
      Some(true) => f("app.yours.set_deleted", &[("name", name)]),
      Some(false) => Say::AddFailed.line(name, None),
      None => f("app.yours.set_missing", &[("name", name)]),
    };
    self.say(line);
  }
}
