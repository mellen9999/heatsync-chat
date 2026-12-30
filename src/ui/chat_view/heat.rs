// the heatsync mark on rows already here: a line heatsync names by its send id joins that send, one send on two
// feeds is one row, and that row (only that one) wears [H]
use super::*;

// how far back a standing row is looked for (the ext's LEG_SCAN_ROWS)
pub(super) const LEG_ROWS: usize = 600;

impl ChatView {
  // a line born with a send id that another feed's row here already carries is that send's second copy
  pub(super) fn fold_of(&mut self, m: &Message) -> bool {
    // a row of a platform this tab hides stands for nothing: it claims no send, so the visible copy still shows
    m.x
      .as_ref()
      .is_some_and(|x| !x.send.is_empty() && !self.hides_platform(m.platform) && !self.sends.claim(&x.send, m.platform))
  }

  // every send another feed's copy folded into since the last call: the row that stands for it stands for two legs,
  // and wears [H]. `back` rows are looked through, newest first. nothing joined (almost always) costs nothing
  pub(super) fn settle_joined(&mut self, back: usize) -> bool {
    let mut changed = false;
    for (sid, joiner) in self.sends.take_joined() {
      let standing =
        |r: &&mut Row| !r.folded && r.msg.kind.said() && r.msg.x.as_deref().is_some_and(|x| *x.send == *sid);
      let mut any = false;
      for r in self.rows.iter_mut().rev().take(back).filter(standing) {
        let own = r.msg.platform;
        let x = r.msg.extra();
        let grew = x.stand_for(own, joiner);
        if !x.multi || grew {
          x.multi = true;
          Self::touch(r);
          any = true;
        }
      }
      self.stale |= any;
      changed |= any;
    }
    changed
  }

  // a row that stands for a send (shown, not a twitch row, no twitch leg lent yet): it can take the twitch room
  fn wants_leg(r: &Row) -> bool {
    r.msg.platform != Platform::Twitch
      && r.msg.kind.said()
      && !r.folded
      && !r.msg.x.as_deref().is_some_and(|x| x.twitch_leg)
  }

  // the twitch copy of the row's send folded into it: it stands for both legs, so it reads its words in the twitch
  // room (emotes::resolve room_platform) and is laid out again. per view: the line another view holds is its own
  fn lend(r: &mut Row) {
    r.msg.extra().twitch_leg = true;
    Self::touch(r);
  }

  // every send whose twitch copy folded away since the last frame: the row that stands for it takes the twitch room
  // (a full repaint: it may be anywhere on screen). settled in `take_paint`, so a burst of rows pays once and a tab
  // nobody is looking at pays nothing; nothing owed (almost always) costs nothing
  pub(super) fn lend_owed(&mut self) {
    for sid in self.sends.take_owed() {
      let standing = |r: &&mut Row| Self::wants_leg(r) && r.msg.x.as_deref().is_some_and(|x| *x.send == *sid);
      if let Some(r) = self.rows.iter_mut().rev().take(LEG_ROWS).find(standing) {
        Self::lend(r);
        self.stale = true;
      }
    }
  }

  // the twitch copy of your own send folded away (app::sentfold drops it before any view sees it): the rows `f` picks
  // among the newest, of another platform, take the twitch room. true = a row changed
  pub fn lend_twitch(&mut self, f: impl Fn(&Message) -> bool) -> bool {
    let mut any = false;
    for r in self.rows.iter_mut().rev().take(LEG_ROWS).filter(|r| Self::wants_leg(r) && f(&r.msg)) {
      Self::lend(r);
      any = true;
    }
    self.stale |= any;
    any
  }

  // heatsync says these lines (message id → send id) are copies of a send: the rows here for them join it, and a
  // second feed's copy of a send folds away into the first. a row wears [H] only once a second leg folded into it
  // (the seed after the rows came: the folded ones flip, a line seen on one leg stays its platform's)
  // a line the server says went to two or more chats (`legs`) is [H] whatever this tab reads, and stays so: a later
  // re-announce only ever raises the count
  pub fn flip_origin(&mut self, p: Platform, ids: &std::collections::HashMap<Box<str>, (Box<str>, u8, u8)>) -> bool {
    let mut any = false;
    let hidden = self.hides_platform(p);
    for r in self.rows.iter_mut().filter(|r| r.msg.platform == p && r.msg.kind.said() && !r.msg.id.is_empty()) {
      let Some((sid, legs, chats)) = ids.get(&r.msg.id) else { continue };
      let named = crate::model::hsorigin::chats_in(*chats);
      if (*legs >= 2 || named.len() >= 2) && !r.msg.x.as_ref().is_some_and(|x| x.multi) {
        r.msg.extra().multi = true;
        Self::touch(r);
        any = true;
      }
      // the platforms the server names are chats the row is in: its logos are drawn from them
      if r.msg.x.as_ref().is_some_and(|x| x.multi) && !named.is_empty() {
        let x = r.msg.extra();
        let joined = crate::model::message::union_legs(&x.legs, &named);
        if joined != x.legs {
          x.legs = joined;
          Self::touch(r);
          any = true;
        }
      }
      // already in its send (from its own frame, or a push said it before)
      if sid.is_empty() || r.msg.x.as_ref().is_some_and(|x| !x.send.is_empty()) {
        continue;
      }
      r.msg.extra().send = sid.clone();
      if !hidden && !self.sends.claim(sid, p) {
        r.folded = true;
        Self::touch(r);
        any = true;
      }
    }
    any |= self.settle_joined(usize::MAX);
    self.stale |= any;
    any
  }

  // your twitch look in a room changed: your kick and youtube lines are laid out again (model::own_look)
  pub fn touch_own(&mut self) {
    for r in self.rows.iter_mut().filter(|r| r.msg.platform != Platform::Twitch && r.msg.kind.said()) {
      Self::touch(r);
      self.stale = true;
    }
  }
}
