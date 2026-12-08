// the picker reopens where it was left (tab, each tab's text, the pick, the scroll), in memory for this run only
use super::{MAX_QUERY, Picker, Sec, Tab};

// where the picker was left, kept in memory for the next time it opens (this run only, never written):
// the tab, each tab's text, tile and scroll, and the picked tile by what it is
#[derive(Clone)]
pub struct Kept {
  tab: Tab,
  slots: [(String, usize, i32); 3],
  pick: Option<(Sec, Box<str>, Box<str>)>,
}

impl Picker {
  // where the picker is, to hand back to a picker opened later
  pub fn keep(&self) -> Kept {
    let mut slots = self.away.clone();
    slots[self.tab.at()] = (self.query.clone(), self.sel, self.scroll);
    Kept { tab: self.tab, slots, pick: self.selected().map(|i| (i.sec, i.name.clone(), i.url.clone())) }
  }

  // a fresh picker goes back to where `k` left one: the tab, every tab's text, the box's text picked so typing
  // starts over, the pick and the scroll once the list is drawn (`settle`). what is not there any more is skipped
  pub fn resume(&mut self, k: &Kept) {
    let (query, sel, scroll) = k.slots[Tab::Emotes.at()].clone();
    self.query = query.chars().take(MAX_QUERY).collect();
    self.refilter();
    self.sel = sel.min(self.shown.len().saturating_sub(1));
    self.scroll = scroll;
    for t in [Tab::Gifs, Tab::Emoji] {
      self.away[t.at()] = k.slots[t.at()].clone();
    }
    self.switch(k.tab);
    self.sel_all = !self.query.is_empty();
    self.resume = Some((k.pick.clone(), k.slots[k.tab.at()].2));
    self.rev += 1;
  }

  // the list the picker was left on is here: the pick and the scroll go back. a gifs list can take a request,
  // so this waits for one. anything typed since has already let it go
  pub fn settle(&mut self) {
    if self.resume.is_none() || (self.tab == Tab::Gifs && self.shown.is_empty()) {
      return;
    }
    let Some((pick, scroll)) = self.resume.take() else { return };
    let at = pick.and_then(|(sec, name, url)| {
      (0..self.shown.len()).find(|&n| self.item(n).is_some_and(|i| i.sec == sec && i.name == name && i.url == url))
    });
    if let Some(at) = at {
      self.sel = at;
      self.scroll = scroll;
      self.rev += 1;
    }
  }
}
