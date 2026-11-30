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

  // /importsettings and the settings row: open the settings and ask first
  pub(super) fn ask_import(&mut self) {
    if !self.screen_is(Page::Settings) {
      self.open_screen(Page::Settings);
    }
    if let Some(s) = self.screen.as_mut() {
      s.ask_import = true;
    }
  }

  // the file's settings in place of these, all of them or none
  pub(super) fn import_settings(&mut self) {
    let at = store::shown(FILE);
    let why = match self.read_backup() {
      Ok((set, took)) => {
        self.adopt(set);
        let (n, left) = (took.took.to_string(), took.left.to_string());
        return self.say(f("settings.screen.import_done", &[("n", &n), ("left", &left)]));
      }
      Err(Some(Refused::Value(key))) => f("settings.screen.why_value", &[("key", &key)]),
      Err(Some(Refused::NotBackup)) => t("settings.screen.why_not").to_owned(),
      Err(None) => f("settings.screen.why_missing", &[("path", &at)]),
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

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::settings::Settings;
  use crate::net::Net;
  use winit::keyboard::Key;

  fn app() -> App {
    let (net, _rx) = Net::tap();
    App::new(net, vec!["forsen".into()], false)
  }

  fn answer(app: &mut App, key: &'static str) {
    app.screen_key(Key::Character(key), None);
  }

  #[test]
  fn export_wipe_import_gives_the_settings_back_and_asks_first() {
    let mut a = app();
    a.set = Settings { vi: true, zoom: 150, fold_emotes: true, zebra: false, ..Settings::default() };
    a.export_settings();
    let path = store::path_of(FILE).unwrap();
    assert!(path.exists());
    assert_eq!(crate::util::owner::mode(&path), 0o600, "the file is yours alone");
    // a fresh install: nothing set
    a.set = Settings::default();
    a.ask_import();
    assert!(a.screen.as_ref().unwrap().ask_import);
    // anything but y keeps what you have
    answer(&mut a, "n");
    assert!(!a.set.vi && !a.screen.as_ref().unwrap().ask_import);
    a.ask_import();
    answer(&mut a, "y");
    assert!(a.set.vi && a.set.fold_emotes && !a.set.zebra && a.set.zoom == 150);
    // and the file of settings on disk is the new ones, so a restart keeps them
    store::flush();
    assert!(Settings::load().fold_emotes);
  }

  #[test]
  fn a_damaged_file_changes_nothing_and_says_why() {
    let mut a = app();
    a.set = Settings { vi: true, ..Settings::default() };
    let mine = a.set;
    // no file yet
    a.import_settings();
    assert_eq!(a.set, mine);
    store::write(FILE, "{\"kind\":\"heatsync-settings\",\"version\":1,\"sync\":{\"ui_settings\":{\"zebra\":\"x\"}}}")
      .unwrap();
    a.import_settings();
    assert_eq!(a.set, mine, "one bad value takes nothing");
    store::write(FILE, "vi=false").unwrap();
    a.import_settings();
    assert_eq!(a.set, mine);
    // a file past the size a backup can be is not even read
    store::write(FILE, &" ".repeat(backup::MAX_BYTES as usize + 1)).unwrap();
    a.import_settings();
    assert_eq!(a.set, mine);
  }

  #[test]
  fn the_settings_screen_has_the_two_rows_and_both_commands_reach_them() {
    use crate::app::screen::Target;
    let mut a = app();
    a.open_screen(Page::Settings);
    let (lines, targets) = a.screen.as_ref().unwrap().lines(&a.set);
    assert!(targets.iter().any(|t| matches!(t, Target::Export)) && targets.iter().any(|t| matches!(t, Target::Import)));
    // each row says where the file is
    assert!(lines.len() == targets.len());
    assert!(matches!(
      crate::model::settings::local_cmd("/exportsettings"),
      Some(crate::model::settings::Local::SettingsOut)
    ));
    assert!(matches!(
      crate::model::settings::local_cmd("/importsettings"),
      Some(crate::model::settings::Local::SettingsIn)
    ));
  }
}
