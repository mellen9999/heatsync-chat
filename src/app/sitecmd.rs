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
      Cmd::Tag(w) => self.tag_follow(&w, true),
      Cmd::Untag(w) => self.tag_follow(&w, false),
      Cmd::Tags => self.tag_list(),
      Cmd::Vod(rest) => self.vod_command(&rest),
      Cmd::Feedback => self.open_link(crate::model::sitecmd::FEEDBACK),
      Cmd::Cats => self.browse_open(Ask::Cats),
      Cmd::Search(q) if q.is_empty() => self.usage_of("/search"),
      Cmd::Search(q) => self.browse_open(Ask::Search(q)),
      Cmd::Posts(q) if q.is_empty() => self.usage_of("/searchposts"),
      Cmd::Posts(q) => self.browse_open(Ask::Posts(q)),
    }
  }
}
