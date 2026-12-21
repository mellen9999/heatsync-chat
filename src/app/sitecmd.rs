// the app's half of model/sitecmd.rs: each command goes to the file that does it
use super::App;
use crate::model::sitecmd::Cmd;

impl App {
  pub(super) fn site_slash(&mut self, cmd: Cmd) {
    match cmd {
      Cmd::ReadAll => self.read_all(),
    }
  }
}
