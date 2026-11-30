// the settings backup rows and commands: one file in the config folder, written and read whole
// (model::sync::backup holds the format and the rules). nothing goes in it but settings rows: no login,
// token, path, list or note
use super::App;
use super::screen::Page;
use crate::i18n::{f, t};
use crate::model::sync::backup::{self, FILE, Refused};
use crate::store;
use crate::util::time::{now_ms, utc_iso};
use std::io::Read;

impl App {
  // /exportsettings and the settings row
  pub(super) fn export_settings(&mut self) {
    let text = backup::export(&self.set, &utc_iso(now_ms()));
    // a save that fails says why itself (store::take_notes)
    if store::write(FILE, &text).is_ok() {
      self.say(f("settings.screen.export_done", &[("path", &store::shown(FILE))]));
    }
  }

  // /importsettings and the settings row: the file is read and checked first, and only a file that fits is asked
  // about, in numbers: what is in it, what would change, whether the account is told, what is skipped. a missing or
  // bad file says so at once and asks nothing
  pub(super) fn ask_import(&mut self) {
    // a new ask replaces the old one whatever it finds: a refusal never leaves an older read waiting for y
    if let Some(s) = self.screen.as_mut() {
      s.ask_import = None;
    }
    let plan = match self.read_backup() {
      Ok(plan) => plan,
      Err(why) => return self.refuse_import(why),
    };
    let (set, took) = match plan.apply(&self.set) {
      Ok(ok) => ok,
      Err(why) => return self.refuse_import(Some(why)),
    };
    let (changed, synced) = backup::changes(&self.set, &set);
    if changed == 0 {
      return self.say(t("settings.screen.import_same").to_owned());
    }
    // what really happens to a synced row: the next wake sends it to the account (ui_state_tick) once this app
    // is signed in to heatsync, and the account pushes it to every other device. not signed in, nothing is sent
    let signed_in = self.me.is_some() && self.hs_authed;
    let (n, c, s, u) = (took.took.to_string(), changed.to_string(), synced.to_string(), took.left.to_string());
    let (n, c, s, u) = (n.as_str(), c.as_str(), s.as_str(), u.as_str());
    let ask = match (synced > 0, signed_in) {
      (false, _) => f("settings.screen.import_ask", &[("n", n), ("c", c), ("u", u)]),
      (true, true) => f("settings.screen.import_ask_synced", &[("n", n), ("c", c), ("s", s), ("u", u)]),
      (true, false) => f("settings.screen.import_ask_signedout", &[("n", n), ("c", c), ("s", s), ("u", u)]),
    };
    if !self.screen_is(Page::Settings) {
      self.open_screen(Page::Settings);
    }
    if let Some(s) = self.screen.as_mut() {
      s.ask_import = Some(super::screen::Pending { plan, ask });
    }
  }

  // y on the question: the file's values onto the settings as they are now. a change that landed while the
  // question was open (the account pushed one) stays unless the file names that row
  pub(super) fn take_import(&mut self, p: super::screen::Pending) {
    let (set, took) = match p.plan.apply(&self.set) {
      Ok(ok) => ok,
      Err(why) => return self.refuse_import(Some(why)),
    };
    let (changed, _) = backup::changes(&self.set, &set);
    let (n, c, u) = (took.took.to_string(), changed.to_string(), took.left.to_string());
    self.adopt(set);
    self.say(f("settings.screen.import_done", &[("n", &n), ("c", &c), ("u", &u)]));
  }

  fn refuse_import(&mut self, why: Option<Refused>) {
    let why = match why {
      Some(Refused::Value(key)) => f("settings.screen.why_value", &[("key", &key)]),
      Some(Refused::NotBackup) => t("settings.screen.why_not").to_owned(),
      None => f("settings.screen.why_missing", &[("path", &store::shown(FILE))]),
    };
    self.say(f("settings.screen.import_refused", &[("why", &why)]));
  }

  // None = there is no file (or nothing to read there); Some(why) = there is one and it was refused. only a plain
  // file is opened: a link, a pipe, a device or a folder is refused before it is read, so nothing can hang or
  // fill memory, and at most the cap and one byte are read
  fn read_backup(&self) -> Result<backup::Plan, Option<Refused>> {
    let path = store::path_of(FILE).ok_or(None)?;
    let meta = std::fs::symlink_metadata(&path).map_err(|_| None)?;
    if !meta.is_file() || meta.len() > backup::MAX_BYTES {
      return Err(Some(Refused::NotBackup));
    }
    let mut text = String::new();
    let file = std::fs::File::open(&path).map_err(|_| Some(Refused::NotBackup))?;
    file.take(backup::MAX_BYTES + 1).read_to_string(&mut text).map_err(|_| Some(Refused::NotBackup))?;
    backup::parse(&text).map_err(Some)
  }
}
