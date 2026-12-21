// the app's half of model/sitecmd.rs: each command goes to the file that does it
use super::App;
use crate::model::sitecmd::Cmd;
use crate::net::browse::Ask;

impl App {
  pub(super) fn site_slash(&mut self, cmd: Cmd) {
    match cmd {
      Cmd::ReadAll => self.read_all(),
      Cmd::Trending => self.browse_open(Ask::Trending),
      Cmd::Top => self.browse_open(Ask::Top),
      Cmd::Cats => self.browse_open(Ask::Cats),
    }
  }
}
