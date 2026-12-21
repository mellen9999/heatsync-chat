// opening a thread counts one heat click for its post (model/heatclick.rs says when). signed in only, and never
// your own post: the server refuses it, so it is not asked
use super::App;
use crate::model::heatclick;
use crate::net::{Cmd, social};
use crate::util::time::now_ms;

impl App {
  pub(super) fn heat_click(&mut self, post: &str) {
    if self.me.is_none() || !heatclick::id(post) {
      return;
    }
    let own = self.feed.find(post).is_some_and(|p| self.my_name().is_some_and(|n| n.eq_ignore_ascii_case(&p.user)));
    if own || !self.heat_sent.due(post, now_ms()) {
      return;
    }
    self.net.send(Cmd::Social(social::Cmd::HeatClick { id: post.into() }));
  }
}
