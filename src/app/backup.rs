// the settings backup rows and commands: one file in the config folder, written and read whole
// (model::sync::backup holds the format and the rules). nothing goes in it but settings rows: no login,
// token, path, list or note
use super::App;
use super::screen::Page;
use crate::i18n::{f, t};
use crate::model::sync::backup::{self, FILE, Refused};
use crate::store;
use crate::util::time::{now_ms, utc_iso};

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
    let (set, took) = match self.read_backup() {
      Ok(ok) => ok,
      Err(why) => return self.refuse_import(why),
    };
    let (changed, synced) = backup::changes(&self.set, &set);
    if changed == 0 {
      return self.say(t("settings.screen.import_same").to_owned());
    }
    // what really happens to a synced row: the next wake sends it to the account (ui_state_tick) once this app
    // is signed in to heatsync, and the account pushes it to every other device. not signed in, nothing is sent
    let signed_in = self.me.is_some() && self.hs_authed;
    let n = [
      ("n", took.took.to_string()),
      ("c", changed.to_string()),
      ("s", synced.to_string()),
      ("u", took.left.to_string()),
    ];
    let n: Vec<(&str, &str)> = n.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let ask = f(
      match (synced > 0, signed_in) {
        (false, _) => "settings.screen.import_ask",
        (true, true) => "settings.screen.import_ask_synced",
        (true, false) => "settings.screen.import_ask_signedout",
      },
      &n,
    );
    let done = f("settings.screen.import_done", &n);
    if !self.screen_is(Page::Settings) {
      self.open_screen(Page::Settings);
    }
    if let Some(s) = self.screen.as_mut() {
      s.ask_import = Some(super::screen::Pending { set, ask, done });
    }
  }

  // y on the question: the settings that were checked, in place of these
  pub(super) fn take_import(&mut self, p: super::screen::Pending) {
    self.adopt(p.set);
    self.say(p.done);
  }

  fn refuse_import(&mut self, why: Option<Refused>) {
    let why = match why {
      Some(Refused::Value(key)) => f("settings.screen.why_value", &[("key", &key)]),
      Some(Refused::NotBackup) => t("settings.screen.why_not").to_owned(),
      None => f("settings.screen.why_missing", &[("path", &store::shown(FILE))]),
    };
    self.say(f("settings.screen.import_refused", &[("why", &why)]));
  }

  // None = there is no file; Some(why) = there is one and it was refused
  fn read_backup(&self) -> Result<(crate::model::settings::Settings, backup::Took), Option<Refused>> {
    let path = store::path_of(FILE).ok_or(None)?;
    let meta = std::fs::metadata(&path).map_err(|_| None)?;
    if meta.len() > backup::MAX_BYTES {
      return Err(Some(Refused::NotBackup));
    }
    let text = std::fs::read_to_string(&path).map_err(|_| Some(Refused::NotBackup))?;
    backup::import(&text, &self.set).map_err(Some)
  }
}
