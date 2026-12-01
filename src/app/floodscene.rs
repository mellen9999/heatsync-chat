// the test window's fixed scene (fake::scene), drawn once at start: a reply thread, a run of timeouts, whispers
// both ways, mentions, a stack of overlay emotes. it is shown, never kept: every writer of a file (the mod log,
// the mentions file, the chat logs) asks `made_up` first, so none of it can reach the person's real files
use super::{App, FLOOD_TAB};
use crate::model::message::Message;
use crate::model::tabs::Kind;
use crate::net::irc::Chat;
use crate::util::time::now_ms;

impl App {
  pub(super) fn flood_scene(&mut self) {
    // the chat log writer is told too: it has no app to ask
    self.chatlog.never(FLOOD_TAB);
    let scene = crate::fake::scene(now_ms());
    // the names its lines @ are people who spoke: nothing is looked up
    for c in &scene.chat {
      if let Chat::Msg(m) = c {
        self.res.chatters.heard(m);
      }
    }
    for c in scene.chat {
      self.on_chat(FLOOD_TAB, c);
    }
    if let Some(i) = self.tab_of(Kind::Mentions) {
      for m in scene.mentions {
        self.tabs[i].chat().push(m);
      }
    }
    self.on_whispers(scene.whispers, false);
    // the cards of the chatters it names open at once, from what the server would say
    let now = now_ms();
    let json = crate::fake::card_json();
    for (p, login) in scene.people {
      self.learn_card(p, &login, Ok(crate::model::card::parse(&json, now)));
    }
  }

  // the flood's own channel is made up; a real channel opened beside it is not
  pub(super) fn made_up(&self, chan: &str) -> bool {
    self.flood.is_some() && chan == FLOOD_TAB
  }

  // a row that says which channel it came from (mentions, mod log) and it is the made-up one
  pub(super) fn made_up_row(&self, m: &Message) -> bool {
    self.made_up(m.x.as_ref().map_or("", |x| &x.chan))
  }
}
