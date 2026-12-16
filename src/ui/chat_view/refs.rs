// emote refs that reach a line after it is on screen: heatsync's name-matches for a twitch line (by line id)
// and a sender's pick (their app's vouch, by who said it). only the line they land on lays out again
use super::*;

impl ChatView {
  // heatsync's refs for a twitch line landed after it: added to that line, which alone lays out again.
  // false = no such line here
  pub fn merge_hs(&mut self, id: &str, refs: &[crate::model::message::HsEmote]) -> bool {
    let mut hit = false;
    for r in self.rows.iter_mut().filter(|r| r.msg.platform == Platform::Twitch && &*r.msg.id == id) {
      hit = true;
      if crate::net::relay::merge_hs(&mut r.msg.hs, refs) {
        Self::touch(r);
        self.stale = true;
      }
    }
    hit
  }

  // the twitch ids that sent the lines carrying ticket `n`
  pub fn ticket_senders(&self, n: u32) -> Vec<u64> {
    let mut ids: Vec<u64> = self
      .rows
      .iter()
      .filter(|r| r.msg.platform == Platform::Twitch && r.msg.x.as_ref().is_some_and(|x| x.ticket == Some(n)))
      .filter_map(|r| r.msg.user_id.parse().ok())
      .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
  }

  // a ticket's pictures landed after the lines that carry it were drawn: each such line takes them for the words it
  // holds (a word that already has a pick keeps it), and alone lays out again. false = no such line here
  pub fn late_ticket(&mut self, n: u32, picks: &[crate::model::message::HsEmote]) -> bool {
    let mut hit = false;
    for r in self.rows.iter_mut().filter(|r| r.msg.x.as_ref().is_some_and(|x| x.ticket == Some(n))) {
      let add: Vec<_> = picks.iter().filter(|p| crate::heatsync::vouches::names(&r.msg.body, &p.0)).cloned().collect();
      if crate::heatsync::vouches::merge(&mut r.msg.extra().picks, add) {
        Self::touch(r);
        self.stale = true;
        hit = true;
      }
    }
    hit
  }

  // heatsync told the room what this line was sent with (`chat:refs`, by platform and message id, never by words):
  // the line takes the picks for the words it holds (a word that already has a pick keeps it), and alone lays out
  // again. false = no such line here, or nothing new
  pub fn late_live_pick(&mut self, p: Platform, id: &str, picks: &[crate::model::message::HsEmote]) -> bool {
    let Some(r) = self.rows.iter_mut().rev().take(500).find(|r| r.msg.platform == p && &*r.msg.id == id) else {
      return false;
    };
    let add: Vec<_> = picks.iter().filter(|h| crate::heatsync::vouches::names(&r.msg.body, &h.0)).cloned().collect();
    if !crate::heatsync::vouches::merge(&mut r.msg.extra().picks, add) {
      return false;
    }
    Self::touch(r);
    self.stale = true;
    true
  }

  // a sender's pick landed after their line: it goes on the newest line of theirs (no older than `since`)
  // that names the word and has no pick for it yet, which alone lays out again. false = no such line here
  pub fn late_pick(&mut self, login: &str, pick: &crate::model::message::HsEmote, since: i64) -> bool {
    let wants = |m: &Message| {
      m.kind.said()
        && *m.login == *login
        && crate::heatsync::vouches::names(&m.body, &pick.0)
        && m.x.as_ref().is_none_or(|x| x.picks.iter().all(|p| p.0 != pick.0))
    };
    let Some(r) = self.rows.iter_mut().rev().take_while(|r| r.msg.ts >= since).find(|r| wants(&r.msg)) else {
      return false;
    };
    crate::heatsync::vouches::merge(&mut r.msg.extra().picks, vec![pick.clone()]);
    Self::touch(r);
    self.stale = true;
    true
  }

  // the sets of your own twitch emotes (your subs', a room's follower emotes) landed: your own rows made before
  // them take the pictures (`resolve::place_own`). `only` = one room's rows (a follower set is its room's); none =
  // every row (the subs are yours anywhere). a changed row alone lays out again
  pub fn place_own_all(&mut self, emotes: &crate::emotes::Emotes, only: Option<&str>) {
    for r in self.rows.iter_mut().filter(|r| r.msg.has(flag::OWN)) {
      // your own rows are few: the room is copied out so the row can be written
      let chan: Box<str> = room(&r.msg, &self.channel).into();
      if only.is_none_or(|o| o == &*chan) && crate::emotes::resolve::place_own(emotes, &chan, &mut r.msg) {
        Self::touch(r);
        self.stale = true;
      }
    }
  }
}
