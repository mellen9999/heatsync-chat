// your emotes, kept on this device: the app's side of it (emotes/yours.rs holds the list, net/bring.rs moves it into
// an account). save, remove and rename say the contract's lines (emotes::say); the list is a file on this machine and
// no account is needed for any of it. sign in with a list and the one question is asked once per account:
// nothing is posted before "bring them"
mod trail;

use super::App;
use super::overlay::Overlay;
use super::pop::{Act, Pop};
use crate::emotes::draft::Carried;
use crate::emotes::list::{
  DecodeOpts, Entry, LIST_MAX, State, UnionOpts, decode_code, dedupe, encode_code, plan_union,
};
use crate::emotes::say::Say;
use crate::emotes::yours::{Renamed, Saved, entry_of};
use crate::i18n::{f, t};
use crate::model::catalog::Registry;
use crate::model::emotescmd::Sub;
use crate::net::Cmd;
use crate::net::bring::Brought;
use crate::net::emote_ops::EmoteCmd;
use crate::store;
use crate::util::time::now_ms;

// the accounts that were asked (and answered "keep on this device"), one name a line
const ASKED: &str = "emotelistasked";

impl App {
  // `/emotes`: signed out, the pictures saved on this device (rename, remove, copy as a code); signed in, your account's
  // inventory
  pub(super) fn emotes_open(&mut self) {
    if self.me.is_some() {
      return self.inv_open();
    }
    if self.ls().is_some_and(|l| l.kind == super::lists::Kind::Yours) {
      return self.close_screen();
    }
    self.list_open(super::lists::Kind::Yours);
  }

  // `/emotes code | load | name | bring`
  pub(super) fn emotes_do(&mut self, sub: Sub) {
    match sub {
      Sub::Code => self.yours_code(),
      Sub::Load => self.yours_load(),
      Sub::Name(old, new) if old.is_empty() || new.is_empty() => {
        self.say(f("app.input.usage", &[("cmd", "/emotes name"), ("args", "<word> <new word>")]))
      }
      Sub::Name(old, new) => self.yours_rename(&old, &new),
      Sub::Bring if self.me.is_none() => self.say(Say::ManageLogin.line("", None)),
      Sub::Bring => self.yours_bring(),
      Sub::Undo => self.yours_step(false),
      Sub::Redo => self.yours_step(true),
      Sub::Removed => self.yours_removed(),
      Sub::Sets => self.yours_sets(),
      Sub::Restore(w) | Sub::SetSave(w) | Sub::SetUse(w) | Sub::SetRm(w) if w.is_empty() => {
        self.say(f("app.input.usage", &[("cmd", "/emotes"), ("args", "restore <word> · set save|use|rm <name>")]))
      }
      Sub::Restore(w) => self.yours_restore(&w),
      Sub::SetSave(n) => self.yours_set_save(&n),
      Sub::SetUse(n) => self.yours_set_use(&n),
      Sub::SetRm(n) => self.yours_set_rm(&n),
    }
  }

  // the list changed (a save, a remove, a rename, a code, a sign-in): the box draws its words by the same list, an open
  // list shows it, and the next picker opens with it
  pub(super) fn yours_changed(&mut self) {
    let entries = self.res.yours.entries().to_vec();
    if let Some(l) = self.ls() {
      l.yours = entries;
    }
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    self.input_dirty = true;
    self.bar_dirty = true;
    self.wake();
  }

  // save a picture to this device. a platform's own emote can never be a reference, and says so
  pub(super) fn yours_save(&mut self, name: &str, url: &str, zero_width: bool) {
    let (res, word) = self.res.yours.save(name, url, zero_width, false);
    let shown = word.as_deref().unwrap_or(name);
    self.say(match res {
      Saved::Kept => Say::AddOk.line(shown, None),
      Saved::Have => Say::AddDupe.line(shown, None),
      Saved::Full => Say::AddFull.line(name, None),
      Saved::Platform => f("app.yours.platform", &[("name", name)]),
      Saved::Failed => Say::AddFailed.line(name, None),
    });
    self.yours_changed();
  }

  // take the picture at this address off this device's list
  pub(super) fn yours_remove(&mut self, url: &str) {
    let Some((key, word)) = self.res.yours.at_url(url).map(|(_, e)| (e.key(), e.word().to_owned())) else { return };
    let said = if self.res.yours.remove(&key) { Say::RemoveOk } else { Say::RemoveFailed };
    self.say(said.line(&word, None));
    self.yours_changed();
  }

  // the word of yours `old` is now `new` (or the picture's own name again): `/emotes name old new`, the list's `r`
  pub(super) fn yours_rename(&mut self, old: &str, new: &str) {
    let Some(key) = self.res.yours.word(old, false).map(|(_, e)| e.key()) else {
      return self.say(f("app.yours.missing", &[("name", old)]));
    };
    let new = new.trim();
    let line = match self.res.yours.rename(&key, new) {
      Renamed::Ok => f("app.yours.renamed", &[("name", new)]),
      Renamed::Same => return,
      Renamed::Taken => Say::AddDupe.line(new, None),
      Renamed::Bad => t("app.yours.name_bad").to_owned(),
      Renamed::Missing | Renamed::Failed => Say::RenameFailed.line(new, None),
    };
    self.say(line);
    self.yours_changed();
  }

  // a line is leaving: the text it ships (a word of yours goes as its picture's own name), the device pictures it
  // carries (a ticket files these for a person with no account), and the names it used count for tab's ranking.
  // with nothing saved on this device the line ships as typed
  pub(super) fn ship_text(&mut self, text: String, picks: &Registry) -> (String, Carried) {
    let sent = self.draft().ship(&self.res.blocked, &text, picks);
    let now = now_ms();
    for name in &sent.used {
      self.frecency.record(name, now);
    }
    self.fav_used = sent.pics;
    if self.res.yours.is_empty() { (text, Vec::new()) } else { (sent.text, sent.yours) }
  }

  // no account: a catalog pick that went out in a line is kept on this device (the account's own add is the same step
  // signed in). a platform's emote, a word you only typed and a recent are never saved
  pub(super) fn save_sent(&mut self, told: Vec<(Box<str>, crate::model::catalog::Rec, bool)>) {
    for (name, rec, plain) in told {
      // the plain copy a season copy stood beside joins only a name nothing here answers yet
      if plain && self.draft().word(None, &name).is_some() {
        continue;
      }
      if let (Saved::Kept, Some(word)) = self.res.yours.save(&name, &rec.url, rec.zero_width, true) {
        self.say(Say::AddOk.line(&word, None));
        self.yours_changed();
      }
    }
  }

  // what the account holds, as list entries (signed in; the account's words always lead)
  fn yours_account(&self) -> Vec<Entry> {
    let Some(id) = self.own_id() else { return Vec::new() };
    let raw: Vec<Entry> = (self.res.senders.entries(id, now_ms()).into_iter())
      .filter_map(|(n, x)| entry_of(n, &x.url, x.zero_width))
      .collect();
    dedupe(&raw, LIST_MAX)
  }

  // everything yours here: the account's emotes and this device's, one entry a picture
  fn yours_whole(&self) -> Vec<Entry> {
    let (acct, device) = (self.yours_account(), self.res.yours.entries().to_vec());
    let (a, d) = (State { entries: acct, favs: vec![] }, State { entries: device, favs: vec![] });
    plan_union(&a, &d, &UnionOpts::default()).entries
  }

  // the pictures you pinned, as list keys, in the order you pinned them
  fn yours_pins(&self) -> Vec<String> {
    let all = self.res.favorites.list().iter().filter_map(|f| entry_of(&f.name, &f.url, f.zero_width));
    all.map(|e| e.key()).collect()
  }

  // `/emotes code`: the whole list and the pinned pictures as one line of text, on the clipboard. no server is asked
  pub(super) fn yours_code(&mut self) {
    let entries = self.yours_whole();
    let favs = self.yours_pins();
    if entries.is_empty() && favs.is_empty() {
      return self.say(t("settings.lists.none.yours"));
    }
    let n = entries.len().to_string();
    let code = encode_code(&State { entries, favs });
    self.copy(&code, f("app.yours.copied", &[("n", &n)]));
  }

  // `/emotes load`: the clipboard, read as a code
  pub(super) fn yours_load(&mut self) {
    self.net.send(Cmd::PasteCode);
  }

  // a code came off the clipboard: its new pictures join this device's list (signed in too: a code is another
  // device's list, and bringing it into the account is a second, separate step), what it pinned is pinned
  pub(super) fn on_code_pasted(&mut self, got: Result<String, String>) {
    let text = match got {
      Ok(t) => t,
      Err(e) => return self.say(e),
    };
    let list = match decode_code(&text, &DecodeOpts::default()) {
      Ok(l) => l,
      Err(e) => return self.say(t(e.key())),
    };
    let held = State { entries: self.yours_whole(), favs: self.yours_pins() };
    let plan = plan_union(&held, &list, &UnionOpts::default());
    let mut next = self.res.yours.entries().to_vec();
    next.extend(plan.post.iter().cloned());
    if !self.res.yours.replace(dedupe(&next, LIST_MAX)) {
      return self.say(Say::AddFailed.line("", None));
    }
    // pinned pictures: a pin needs a word and a picture, so only those the merged list holds can be pinned
    let mut pinned = 0;
    for key in &list.favs {
      let held = self.res.yours.picture(key).map(|(i, e)| (e.word().to_owned(), self.res.yours.url(i).to_owned(), e.z));
      let Some((name, url, zw)) = held else { continue };
      if self.res.favorites.has(&name, &url) {
        continue;
      }
      pinned += self.pin_quiet(&name, &url, zw);
    }
    if pinned > 0 {
      self.favorites_changed();
    }
    let c = plan.counts;
    self.say(f(
      "app.yours.took",
      &[("add", &c.add.to_string()), ("have", &c.have.to_string()), ("renamed", &c.renamed.to_string())],
    ));
    if c.left > 0 {
      self.say(Say::AddFull.line("", None));
    }
    self.yours_changed();
  }

  // a pin with no line of its own (a code can pin thirty); 1 when it took
  fn pin_quiet(&mut self, name: &str, url: &str, zero_width: bool) -> usize {
    use crate::emotes::favorites::Toggle;
    let now = now_ms() as u64;
    let res = if self.me.is_none() {
      self.res.favorites.toggle_here(name, url, zero_width, now)
    } else {
      self.res.favorites.toggle(name, url, zero_width, now)
    };
    match res {
      Toggle::Here(true) => 1,
      Toggle::Added(list) => {
        self.net.send(Cmd::Emote(EmoteCmd::Favorites(list)));
        1
      }
      _ => 0,
    }
  }

  // ── signing in with a list ────────────────────────────────────────────────

  fn yours_asked(&self) -> bool {
    let Some(me) = &self.me else { return true };
    store::read(ASKED).is_some_and(|t| t.lines().any(|l| l == &*me.username))
  }

  // a login: one plain question, once per account. nothing is sent before "bring them to my account"; escape or a
  // click away is no answer, and it is asked again at the next sign-in
  pub(super) fn yours_offer(&mut self) {
    let n = self.res.yours.len();
    if n == 0 || self.yours_asked() || self.overlay.is_some() {
      return;
    }
    let chat = self.chat_area();
    let rows = vec![
      (Act::YoursBring, t("app.yours.bring_yes").to_owned()),
      (Act::YoursKeep, t("app.yours.bring_no").to_owned()),
    ];
    let head = f("app.yours.bring_title", &[("n", &n.to_string())]);
    self.overlay = Some(Overlay::Pop(Pop::ask(head, (chat.x + 24, chat.y + chat.h / 4), rows)));
    self.say(t("app.yours.bring_body"));
    self.pop_changed();
  }

  // "keep on this device": remembered for this account, never asked again (`/emotes` still offers the list)
  pub(super) fn yours_keep(&mut self) {
    let Some(me) = &self.me else { return };
    let mut text = store::read(ASKED).unwrap_or_default();
    text.push_str(&me.username);
    text.push('\n');
    let _ = store::write(ASKED, &text);
  }

  // "bring them to my account": the net task reads the account, plans the union and posts what the account has not
  pub(super) fn yours_bring(&mut self) {
    if self.me.is_none() || self.res.yours.is_empty() {
      return;
    }
    self.net.send(Cmd::Bring(self.res.yours.entries().to_vec()));
  }

  // what the bring did: an entry the account is seen to hold leaves the device, one that failed stays
  pub(super) fn on_brought(&mut self, done: Brought) {
    if let Some(rest) = done.rest
      && !self.res.yours.leave(rest)
    {
      self.say(Say::AddFailed.line("", None));
    }
    if done.failed && done.brought == 0 {
      self.say(t("app.yours.bring_failed"));
    } else {
      if done.brought > 0 {
        self.say(f("app.yours.brought", &[("n", &done.brought.to_string())]));
      }
      if !done.notes.is_empty() {
        self.say(f("app.yours.names", &[("n", &done.notes.len().to_string())]));
      }
      let left = self.res.yours.len();
      if left > 0 {
        self.say(f("app.yours.left", &[("n", &left.to_string())]));
      }
    }
    // a brought entry is the account's now: it leaves the device, so the account's own list is the one that answers
    self.yours_changed();
  }
}
