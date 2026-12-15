// the ↑ button: a newer release was found; one click downloads it, checks its signature, swaps the
// binary and starts the app again. a copy owned by the package manager opens the release page instead
use crate::i18n::{f, t};
use std::time::{Duration, Instant};

use super::App;
use crate::net::Cmd;
use crate::net::update::{self, Release};

// a newer release, once found; installing it; when to look again
pub(super) struct Update {
  pub(super) release: Option<Release>,
  pub(super) installing: bool,
  pub(super) due: Option<Instant>,
}

// the first look waits for the window to settle; then every 6 hours
pub(super) const FIRST_CHECK: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(6 * 3600);

impl App {
  pub(super) fn update_check(&mut self) {
    self.upd.due = Some(Instant::now() + EVERY);
    if self.set.updates && self.upd.release.is_none() {
      self.net.send(Cmd::Update(update::Cmd::Check));
    }
  }

  pub(super) fn update_label(&self) -> Option<String> {
    let r = self.upd.release.as_ref()?;
    Some(if self.upd.installing {
      t("app.update.updating").into()
    } else {
      f("app.update.label", &[("version", r.version.as_ref())])
    })
  }

  pub(super) fn on_update(&mut self, r: Release) {
    if self.upd.release.as_ref() != Some(&r) {
      self.upd.release = Some(r);
      self.bar_dirty = true;
      self.wake();
    }
  }

  pub(super) fn update_press(&mut self) {
    let Some(r) = self.upd.release.clone() else { return };
    if self.upd.installing {
      return;
    }
    if !update::self_updates() {
      // a package manager's copy: its own update path, so just show what's new
      let opened = crate::util::open::open_url(update::PAGE);
      return self.say(package_manager_line(&opened));
    }
    self.upd.installing = true;
    self.bar_dirty = true;
    self.say(f("app.update.downloading", &[("version", r.version.as_ref())]));
    self.net.send(Cmd::Update(update::Cmd::Install(r)));
  }

  // the tabs and everything waiting to be written, on disk now: before a restart, or when the window is gone
  pub fn save_all(&mut self) {
    self.save_tabs();
    self.flush_to_disk();
  }

  pub(super) fn on_updated(&mut self, res: Result<(), String>) {
    self.upd.installing = false;
    self.bar_dirty = true;
    match res {
      Ok(()) => {
        // the new copy starts in this one's place: what waits to be written goes to disk first
        self.save_all();
        // restart only returns when the new copy couldn't start
        eprintln!("update restart: {}", update::restart(&[]));
        self.say(t("app.update.done"));
        self.upd.release = None;
      }
      Err(e) => self.say(&e),
    }
    self.wake();
  }
}

// what the update button says when a package manager owns this copy
fn package_manager_line(opened: &Result<(), String>) -> String {
  match opened {
    Ok(()) => t("app.update.package").into(),
    Err(e) => f("app.update.package_err", &[("why", e)]),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_release_page_that_would_not_open_is_not_called_open() {
    assert!(package_manager_line(&Ok(())).ends_with("(it is open)"));
    let said = package_manager_line(&Err("can't open links yet, install xdg-utils (paru -S xdg-utils)".into()));
    assert!(!said.contains("is open") && said.contains("xdg-utils"), "{said}");
  }

  // a .deb or .rpm from the release page has no repository: "update it there" alone leaves its owner nowhere to go
  #[test]
  fn a_package_file_copy_is_told_to_install_the_newest_file_from_the_page_that_opened() {
    let said = package_manager_line(&Ok(()));
    assert!(said.contains("package manager") && said.contains("update it there"), "{said}");
    assert!(said.contains("package file") && said.contains("release page"), "{said}");
  }
}
