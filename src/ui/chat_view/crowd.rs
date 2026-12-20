// community mutes in a tab (model::crowd): the people enough others muted in this channel stay out of it, a view
// choice like a hidden platform: nothing is deleted, and your own lines are never hidden
use std::collections::HashSet;

use super::ChatView;
use crate::model::crowd;
use crate::model::message::{Message, flag};

// does the crowd's list hide this line? notices and stream lines are never filtered
pub(super) fn hides(list: &HashSet<Box<str>>, m: &Message) -> bool {
  m.kind.said() && !m.has(flag::OWN) && crowd::has(list, m.platform, &m.login)
}

impl ChatView {
  // the tab's list is now this one (every channel of the tab, joined): lines are judged again when it moved
  pub fn set_crowd(&mut self, list: HashSet<Box<str>>) -> bool {
    if self.crowd == list {
      return false;
    }
    self.crowd = list;
    self.refilter();
    true
  }
}
