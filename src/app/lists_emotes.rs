// the blocked emotes list (settings > blocked emotes): every emote you stopped drawing, by name, and x
// lets one draw again. a block can outlive its emote (taken off the room, renamed, never seen again),
// and then nothing on screen offers the unblock: the list is the way back
use super::App;
use super::lists::Kind;
use crate::emotes::block::{Entry, valid_hash};
use crate::emotes::say::Say;
use crate::i18n::t;
use crate::net::Cmd;
use crate::net::emote_ops::EmoteCmd;

// a block with no name (the account's list is hashes only) shows the start of its key
const SHORT: usize = 8;

// (what the row says, what it adds, the entry x frees)
pub(super) fn rows(entries: &[(Entry, Option<Box<str>>)]) -> Vec<(String, String, Entry)> {
  entries
    .iter()
    .map(|(e, name)| match name {
      Some(n) => (n.to_string(), String::new(), e.clone()),
      None => {
        let key = match e {
          Entry::Key(k) | Entry::Legacy(k) | Entry::Server(k) => k,
        };
        (key.chars().take(SHORT).collect(), t("settings.lists.from_account").to_owned(), e.clone())
      }
    })
    .collect()
}

impl App {
  // the account may hold blocks made on other devices: ask for its list again when the screen opens
  pub(super) fn blocked_emotes_look(&mut self) {
    if self.me.is_some() {
      self.net.send(Cmd::Emote(EmoteCmd::Blocked));
    }
  }

  // the blocks changed (the account's list came in): the open list shows them
  pub(super) fn blocked_emotes_sync(&mut self) {
    let entries = self.res.blocked.entries();
    if let Some(l) = self.ls().filter(|l| l.kind == Kind::Emotes) {
      l.emotes = entries;
    }
  }

  // x on a row: the emote draws again. logged in, the account is told first and a refusal puts the
  // block back (the same way the menu's unblock goes); logged out it is only ever on this machine
  pub(super) fn blocked_emote_free(&mut self, e: &Entry, shown: &str) {
    let hashes = self.res.blocked.forget(e);
    self.res.blocked.save();
    if self.me.is_some() && !hashes.is_empty() && hashes.iter().all(|h| valid_hash(h)) {
      self.net.send(Cmd::Emote(EmoteCmd::Unblock { name: shown.into(), hashes }));
      self.list_note(String::new());
    } else {
      self.list_note(Say::UnblockOk.line(shown, None));
    }
    self.blocked_emotes_sync();
    self.relayout_where(None);
  }
}
