// emote clicks: left inserts the name; right acts on the exact emote under the pointer (rule 10) as
// `right-click an emote` says: a menu, or at once (a blocked one unblocks, yours is removed, any other is
// blocked), or nothing; shift+right always opens the small menu with the rest
use crate::i18n::{f, t};
use winit::keyboard::{Key, NamedKey};

use super::App;
use super::overlay::Overlay;
use crate::emotes::block::{Click, Scope, emote_hash, picture_of, right_click, valid_hash};
use crate::emotes::page::{self, Site};
use crate::emotes::say::Say;
use crate::model::settings::RightClick;
use crate::net::Cmd;
use crate::net::emote_ops::EmoteCmd;
use crate::ui::canvas::Rect;
use crate::ui::chat_view::EmoteHit;
use crate::ui::menu::Menu;
use crate::util::time::now_ms;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
  Block,
  Unblock,
  Add,
  Remove,
  // a saved picture's word of your own: `/emotes name <word> ` in the box, to finish
  Rename,
  // your favorites: the account's list, leading the picker and tab
  Pin,
  Unpin,
  Copy,
  // the emote's page on heatsync, who uses it
  EmotePage,
  // the emote's page on its provider's site (7tv, bttv, ffz), the picture at its biggest, its address
  OpenOn(Site),
  ViewImage,
  CopyUrl,
}

pub struct Open {
  pub(super) menu: Menu<Act>,
  hit: EmoteHit,
  owned: bool,
}

fn label(a: Act) -> &'static str {
  match a {
    Act::Block => t("app.emote.block"),
    Act::Unblock => t("app.emote.unblock"),
    Act::Add => t("app.emote.add"),
    Act::Remove => t("app.emote.remove"),
    Act::Rename => t("app.emote.rename"),
    Act::Pin => t("app.emote.pin"),
    Act::Unpin => t("app.emote.unpin"),
    Act::Copy => t("app.emote.copy"),
    Act::EmotePage => t("app.emote.page"),
    Act::OpenOn(Site::SevenTv) => t("app.emote.open_7tv"),
    Act::OpenOn(Site::Bttv) => t("app.emote.open_bttv"),
    Act::OpenOn(Site::Ffz) => t("app.emote.open_ffz"),
    Act::ViewImage => t("app.emote.view_image"),
    Act::CopyUrl => t("app.emote.copy_url"),
  }
}

// the words of a clicked stack as they are typed: the base, then each overlay as it was drawn (`Kappa frozen0`)
pub(super) fn stack_words(hit: &EmoteHit) -> String {
  std::iter::once(&*hit.name).chain(hit.over.iter().map(|l| &*l.name)).collect::<Vec<_>>().join(" ")
}

// what a plain right-click does to this exact emote (rule 10)
fn primary(owned: bool, blocked: bool) -> Act {
  match right_click(owned, blocked) {
    Click::Remove => Act::Remove,
    Click::Block => Act::Block,
    Click::Unblock => Act::Unblock,
  }
}

// the menu rows for an emote, given what it is to you: what a right-click would do leads. `pinned` None =
// no favorites row for a blocked emote (it is not offered anywhere); signed out a pin is kept on this machine, and so
// is a save. `kept` = this picture is on this device's list, which can give it a word of your own
fn rows(owned: bool, blocked: bool, kept: bool, pinned: Option<bool>, url: &str) -> Vec<(Act, &'static str)> {
  let lead = primary(owned, blocked);
  let mut v = vec![(lead, label(lead))];
  let rest = [if blocked { Act::Unblock } else { Act::Block }, if owned { Act::Remove } else { Act::Add }];
  for a in rest {
    if a != lead {
      v.push((a, label(a)));
    }
  }
  if kept {
    v.push((Act::Rename, label(Act::Rename)));
  }
  if let Some(p) = pinned {
    let a = if p { Act::Unpin } else { Act::Pin };
    v.push((a, label(a)));
  }
  v.push((Act::Copy, label(Act::Copy)));
  // a picture heatsync serves a page for (never twitch's own, never one we do not draw)
  if crate::images::url::allowed(url) && page::heatsync(url).is_some() {
    v.push((Act::EmotePage, label(Act::EmotePage)));
  }
  // the picture's own address: its page on the provider, the biggest file, the link (only a picture we may draw)
  if crate::images::url::allowed(url) {
    v.extend(page::page(url).map(|(s, _)| (Act::OpenOn(s), label(Act::OpenOn(s)))));
    v.push((Act::ViewImage, label(Act::ViewImage)));
    v.push((Act::CopyUrl, label(Act::CopyUrl)));
  }
  v
}

impl App {
  // your own twitch rows made before an emote set of yours landed take its pictures (`only` = one room's)
  pub(super) fn place_own_rows(&mut self, only: Option<&str>) {
    for v in self.tabs.iter_mut().flat_map(super::Tab::views) {
      v.place_own_all(&self.res.emotes, only);
    }
  }

  // is this exact emote (same name, same image) in your own heatsync inventory?
  fn account_owns(&mut self, hit: &EmoteHit) -> bool {
    let Some(id) = self.me.as_ref().and_then(|m| m.twitch_id) else { return false };
    // the picture, not its address: the room draws yours at its own size and format (`1x.webp`, `4x.avif`)
    self.res.senders.lookup(id, &hit.name, now_ms()).is_some_and(|x| picture_of(&x.url) == picture_of(&hit.url))
  }

  // is this picture on this device's list, under whatever word of yours
  pub(super) fn kept(&self, hit: &EmoteHit) -> bool {
    self.res.yours.at_url(&hit.url).is_some()
  }

  // yours: in your heatsync inventory, or kept on this device
  pub(super) fn owned(&mut self, hit: &EmoteHit) -> bool {
    self.account_owns(hit) || self.kept(hit)
  }

  // the emote menu for the picker's selected tile (alt-m, a right-click on a tile): the rows an emote in a line
  // has, the pin first (what a right-click on a tile did before it was a menu)
  pub(super) fn picker_menu(&mut self, at: (i32, i32)) {
    use crate::model::picker::{Sec, Tab};
    let Some(p) = self.picker.as_ref().filter(|p| p.tab == Tab::Emotes) else { return };
    let Some(it) = p.selected() else { return };
    let (name, url, sec) = (it.name.clone(), it.url.clone(), it.sec);
    let zero_width = p.selected_hit().map_or_else(|| self.pick_of(&name, &url).zero_width, |h| h.zero_width);
    let scope = if sec == Sec::Global { Scope::Global } else { Scope::Channel };
    let hit =
      EmoteHit { name, url, zero_width, scope, over: Vec::new(), mods: Vec::new(), fx: Vec::new(), hidden: None };
    let (blocked, owned) = (self.res.blocked.contains(&hit.name, &hit.url), self.owned(&hit));
    let pinned = self.res.favorites.has(&hit.name, &hit.url);
    let kept = self.kept(&hit);
    let mut rows = rows(owned, blocked, kept, (pinned || !blocked).then_some(pinned), &hit.url);
    if let Some(i) = rows.iter().position(|r| matches!(r.0, Act::Pin | Act::Unpin)) {
      let pin = rows.remove(i);
      rows.insert(0, pin);
    }
    self.overlay = Some(Overlay::Emote(Open { menu: Menu::new(rows, at), hit, owned }));
    self.wake();
  }

  pub(super) fn emote_under_pointer(&mut self) -> Option<EmoteHit> {
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    if !chat.contains(x, y) {
      // an emote in the message box is an emote too: the same tip, and a right-click acts on that picture
      return self.box_emote_under_pointer();
    }
    let res = &mut self.res;
    self.tabs.get_mut(self.active)?.view.emote_at(chat, x, y, res)
  }

  // true when the press landed on an emote and was handled
  pub fn emote_press(&mut self, right: bool) -> bool {
    let Some(hit) = self.emote_under_pointer() else { return false };
    // a hidden emote is inert: no picture to copy, block or put in the box
    if hit.hidden.is_some() {
      return false;
    }
    let blocked = self.res.blocked.contains(&hit.name, &hit.url);
    let owned = self.owned(&hit);
    if !right {
      // a blocked emote unblocks on click (as in the ext); anything else goes into the box
      if blocked {
        self.run_act(Act::Unblock, &hit, owned);
      } else {
        // the emote clicked is the picture meant: this draft's pick for its name
        self.insert_stack(&hit);
        self.complete = None;
        self.enter_insert();
        self.input_dirty = true;
      }
    } else {
      let mode = self.set.right_click;
      // off leaves the emote alone, and the press falls through to the line under it
      if mode == RightClick::Off {
        return false;
      }
      // a right-click opens the menu and does nothing else: what it used to do at once (the old instant
      // mode, a saved "instant" now reads as menu) is the menu's first row
      let pinned = self.res.favorites.has(&hit.name, &hit.url);
      let rows = rows(owned, blocked, self.kept(&hit), (pinned || !blocked).then_some(pinned), &hit.url);
      self.overlay = Some(Overlay::Emote(Open { menu: Menu::new(rows, self.pointer), hit, owned }));
    }
    self.wake();
    true
  }

  fn run_act(&mut self, act: Act, hit: &EmoteHit, owned: bool) {
    // an emote in your inventory is filed the way the ext files inventory rows
    let scope = if owned { Scope::Hs } else { hit.scope };
    let hash = emote_hash(&hit.url, scope);
    let name = &hit.name;
    match act {
      Act::Copy => {
        let words = stack_words(hit);
        self.copy(&words, f("app.emote.copied", &[("name", &words)]))
      }
      Act::EmotePage => {
        if let Some(page) = page::heatsync(&hit.url) {
          self.open_link(&page);
        }
      }
      Act::OpenOn(_) => {
        if let Some((_, page)) = page::page(&hit.url) {
          self.open_link(&page);
        }
      }
      Act::ViewImage => {
        let big = crate::images::url::hires(&hit.url).unwrap_or_else(|| hit.url.to_string());
        self.open_link(&big);
      }
      Act::CopyUrl => {
        let big = crate::images::url::hires(&hit.url).unwrap_or_else(|| hit.url.to_string());
        self.copy(&big, t("app.clip.link_copied"));
      }
      Act::Pin | Act::Unpin => self.fav_toggle(name, &hit.url, hit.zero_width),
      Act::Block | Act::Unblock => {
        let block = act == Act::Block;
        let hashes = if block {
          self.res.blocked.block(name, &hit.url, scope);
          vec![hash]
        } else {
          self.res.blocked.unblock(name, &hit.url, scope)
        };
        self.res.blocked.save();
        // logged in, the account takes it first and says so when it has: a refusal takes the change back.
        // logged out it is only ever local, so the line is now
        if self.me.is_some() && hashes.iter().all(|h| valid_hash(h)) {
          let name = name.clone();
          self.net.send(Cmd::Emote(match block {
            true => EmoteCmd::Block { name, hash: hashes.into_iter().next().unwrap_or_default() },
            false => EmoteCmd::Unblock { name, hashes },
          }));
        } else {
          self.say(if block { Say::BlockOk } else { Say::UnblockOk }.line(name, None));
        }
        self.relayout_where(None);
      }
      // no account: your list is this device's
      Act::Add if self.me.is_none() => self.yours_save(name, &hit.url, hit.zero_width),
      Act::Remove if self.me.is_none() || (self.kept(hit) && !self.account_owns(hit)) => self.yours_remove(&hit.url),
      Act::Rename => {
        let word =
          self.res.yours.at_url(&hit.url).map(|(_, e)| e.word().to_owned()).unwrap_or_else(|| name.to_string());
        self.type_into_line(&format!("/emotes name {word} "));
      }
      Act::Add => {
        self.say(f("app.emote.adding", &[("name", name)]));
        self.net.send(Cmd::Emote(EmoteCmd::Add {
          name: name.clone(),
          url: hit.url.clone(),
          hash: Some(hash),
          zero_width: hit.zero_width,
        }));
      }
      Act::Remove => {
        // the copy being removed is no longer this draft's pick: its word is read again (the room's
        // emote, a global, or text) instead of shipping the picture you just took out of your set
        if self.line.picks.get(name).is_some_and(|r| *r.url == *hit.url) {
          self.line.picks.put(name, None);
        }
        self.say(f("app.emote.removing", &[("name", name)]));
        self.net.send(Cmd::Emote(EmoteCmd::Remove { name: name.clone() }));
      }
    }
    self.bar_dirty = true;
    // the box draws its emotes by the same answers: a block or a removal shows there at once
    self.input_dirty = true;
  }

  // pin a picture to your favorites, or unpin it. the list is the account's: it changes here at once, the
  // account is told, and a refusal brings its own list back (net/emote_ops.rs)
  pub(super) fn fav_toggle(&mut self, name: &str, url: &str, zero_width: bool) {
    use crate::emotes::favorites::Toggle;
    {
      // no account: the pin is kept on this machine, and goes to the account at a login
      let now = crate::util::time::now_ms() as u64;
      let res = if self.me.is_none() {
        self.res.favorites.toggle_here(name, url, zero_width, now)
      } else {
        self.res.favorites.toggle(name, url, zero_width, now)
      };
      match res {
        Toggle::Nope => return,
        Toggle::Here(pinned) => {
          self.say(f(if pinned { "app.emote.pinned" } else { "app.emote.unpinned" }, &[("name", name)]));
          self.favorites_changed();
        }
        Toggle::Added(list) => {
          self.say(f("app.emote.pinned", &[("name", name)]));
          self.net.send(Cmd::Emote(EmoteCmd::Favorites(list)));
          self.favorites_changed();
        }
        Toggle::Removed(list) => {
          self.say(f("app.emote.unpinned", &[("name", name)]));
          self.net.send(Cmd::Emote(EmoteCmd::Favorites(list)));
          self.favorites_changed();
        }
      }
    }
    self.bar_dirty = true;
    self.wake();
  }

  // the list changed (a pin here, the account's list at login, a pin on another client): the open picker
  // leads with it, and tab's next cycle reads it
  pub(super) fn favorites_changed(&mut self) {
    if let Some(p) = &mut self.picker {
      p.set_favs(self.res.favorites.list());
      self.picker_changed();
    }
    self.favorites_persist();
    self.wake();
  }

  // the list kept on this machine is written down when it changes (and the file goes when nothing is left). later, on
  // the store's own thread: the ui never waits on a disk
  pub(super) fn favorites_persist(&mut self) {
    let Some(kept) = self.res.favorites.take_device() else { return };
    if kept.is_empty() {
      crate::store::remove(crate::emotes::favorites::DEVICE);
    } else {
      crate::store::write_later(crate::emotes::favorites::DEVICE, &kept);
    }
  }

  // a line has left with these pictures: each favorite among them is used now. after the send, never on a keystroke;
  // the account hears of it only when an older favorite came back into its copy of 32
  pub(super) fn favorites_used(&mut self) {
    let pics = std::mem::take(&mut self.fav_used);
    if pics.is_empty() {
      return;
    }
    if let Some(list) = self.res.favorites.note_used(&pics, crate::util::time::now_ms() as u64) {
      self.net.send(Cmd::Emote(EmoteCmd::Favorites(list)));
    }
    self.favorites_persist();
  }

  // the account's list is here: the pins kept on this machine join it and go up, once per login
  pub(super) fn favorites_offer(&mut self) {
    if self.res.favorites.offered() {
      return;
    }
    if let Some(list) = self.res.favorites.promote() {
      self.net.send(Cmd::Emote(EmoteCmd::Favorites(list)));
    }
  }

  // the account answered a write: pins it took from this machine are its own now
  pub(super) fn favorites_answered(&mut self, taken: bool) {
    let moved = self.res.favorites.answered(taken);
    if moved > 0 {
      self.say(f("app.emote.favs_moved", &[("n", &moved.to_string())]));
    }
    self.favorites_persist();
  }

  pub fn menu_key(&mut self, key: Key<&str>) {
    let Some(Overlay::Emote(o)) = &mut self.overlay else { return };
    match key {
      Key::Character("j") | Key::Named(NamedKey::ArrowDown) => o.menu.step(1),
      Key::Character("k") | Key::Named(NamedKey::ArrowUp) => o.menu.step(-1),
      Key::Named(NamedKey::Enter) => return self.menu_pick(),
      Key::Named(NamedKey::Escape) => self.close_menu(),
      _ => {}
    }
    self.menu_changed();
  }

  fn menu_pick(&mut self) {
    if let Some(o) = self.take_menu()
      && let Some(act) = o.menu.chosen()
    {
      self.run_act(act, &o.hit, o.owned);
    }
    self.menu_changed();
  }

  // a click while the menu is up: on a row picks it, anywhere else closes it
  pub fn menu_click(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    let row = self.menu().and_then(|o| o.menu.row_at(x, y, line));
    match (row, &mut self.overlay) {
      (Some(i), Some(Overlay::Emote(o))) => {
        o.menu.at = i;
        self.menu_pick();
      }
      _ => {
        self.close_menu();
        self.menu_changed();
      }
    }
  }

  // hover moves the highlight
  pub fn menu_hover(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    if let Some(Overlay::Emote(o)) = &mut self.overlay
      && let Some(i) = o.menu.row_at(x, y, line)
      && i != o.menu.at
    {
      o.menu.at = i;
      self.wake();
    }
  }

  pub fn menu_changed(&mut self) {
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    // over the picker: it repaints under the menu's old place
    self.input_dirty = true;
    self.wake();
  }

  // drawn last so it sits over everything; returns its rect for damage
  pub fn draw_menu(&mut self) -> Option<Rect> {
    let bounds = self.chat_area();
    let Some(Overlay::Emote(o)) = &mut self.overlay else { return None };
    Some(o.menu.draw(&mut self.canvas, &mut self.res.text, bounds))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn menu_rows_lead_with_what_a_right_click_does() {
    let copy = (Act::Copy, "copy name");
    assert_eq!(rows(false, false, false, None, ""), vec![(Act::Block, "block"), (Act::Add, "save"), copy]);
    // a picture on this device's list can be given a word of your own
    assert!(rows(true, false, true, None, "").contains(&(Act::Rename, "rename")));
    assert_eq!(rows(false, true, false, None, ""), vec![(Act::Unblock, "unblock"), (Act::Add, "save"), copy]);
    assert_eq!(rows(true, false, false, None, ""), vec![(Act::Remove, "remove"), (Act::Block, "block"), copy]);
    assert_eq!(rows(true, true, false, None, "")[0], (Act::Unblock, "unblock"));
    // the explicit add stays on a platform's picture too: a deliberate act, not the send's automatic save
    let twitch = "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0";
    assert!(rows(false, false, false, None, twitch).iter().any(|r| r.0 == Act::Add));
    // favorites: one row, above copy, saying what it would do
    let pin = (Act::Pin, "add to favorites");
    assert_eq!(rows(false, false, false, Some(false), ""), vec![(Act::Block, "block"), (Act::Add, "save"), pin, copy]);
    assert_eq!(rows(false, false, false, Some(true), "")[2], (Act::Unpin, "remove from favorites"));
    // signed out a pin is kept on this machine, so the row is there
    assert_eq!(rows(false, false, false, Some(false), ""), vec![(Act::Block, "block"), (Act::Add, "save"), pin, copy]);
  }

  // no account: the menu's save and remove are this device's list, and what is saved there is yours
  #[test]
  fn the_menu_saves_and_removes_on_this_device_signed_out() {
    let (net, _rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let mut h = hit("https://cdn.7tv.app/emote/60ae958e229664e8667aea38/1x.webp");
    h.name = "zzcatLol".into();
    assert!(!app.owned(&h));
    app.run_act(Act::Add, &h, false);
    assert!(app.owned(&h) && app.kept(&h));
    app.run_act(Act::Remove, &h, true);
    assert!(app.res.yours.is_empty());
  }

  fn hit(url: &str) -> EmoteHit {
    EmoteHit {
      name: "W".into(),
      url: url.into(),
      zero_width: false,
      scope: Scope::Channel,
      over: Vec::new(),
      mods: Vec::new(),
      fx: Vec::new(),
      hidden: None,
    }
  }

  // rules 8 + 10: yours means the exact emote you own under that name. the room's W, a friend's W and a
  // bttv W are all someone else's, so a right-click on them blocks and never removes yours
  #[test]
  fn only_the_exact_emote_you_own_is_yours() {
    let (net, _rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let mine = "https://cdn.7tv.app/emote/MINE/1x.webp";
    let row = serde_json::json!({"custom_name": "W", "url": mine, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    app.me = Some(crate::net::auth::Me {
      username: "m".into(),
      platform: "twitch".into(),
      twitch: Some("m".into()),
      twitch_id: Some(1),
      names: vec!["m".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.res.senders.lookup(1, "W", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    let yours = hit(mine);
    let room = hit("https://cdn.7tv.app/emote/ROOM/1x.webp");
    let bttv = hit("https://cdn.betterttv.net/emote/zz/1x.webp");
    assert!(app.owned(&yours));
    assert!(!app.owned(&room) && !app.owned(&bttv));
    assert_eq!(primary(app.owned(&yours), false), Act::Remove);
    assert_eq!(primary(app.owned(&room), false), Act::Block);
    // blocking the room's W leaves mine and the bttv one showing
    app.res.blocked.block("W", &room.url, Scope::Channel);
    let blocked = |app: &App, h: &EmoteHit| app.res.blocked.contains(&h.name, &h.url);
    assert_eq!([blocked(&app, &room), blocked(&app, &yours), blocked(&app, &bttv)], [true, false, false]);
    assert_eq!(primary(app.owned(&room), blocked(&app, &room)), Act::Unblock);
    // removing mine is a live change: from then on it is no longer yours, in every tab
    assert_eq!(app.res.senders.stale(1, Some("W")), Some(true));
    assert!(!app.owned(&yours));
  }

  // the room draws the picture you saved at its own size and format: a right-click on it is still yours to remove
  // (mellen, 01-01: a saved 7tv `cards`, drawn as the room's copy, had block and save and no remove)
  #[test]
  fn your_picture_is_yours_at_any_size_the_room_draws_it() {
    let (mut app, _rx) = signed_in();
    let mine = "https://cdn.7tv.app/emote/MINE/1x.webp";
    let row = serde_json::json!({"custom_name": "W", "url": mine, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(1, "W", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    for drawn in [
      "https://cdn.7tv.app/emote/MINE/1x.webp",
      "https://cdn.7tv.app/emote/MINE/4x.webp",
      "https://cdn.7tv.app/emote/MINE/2x.avif",
    ] {
      let h = hit(drawn);
      assert!(app.owned(&h), "{drawn}");
      assert!(rows(app.owned(&h), false, false, None, &h.url).iter().any(|r| r.0 == Act::Remove), "{drawn}");
    }
    // another picture under the word, or the same id at another cdn, is not yours (rule 10)
    assert!(!app.owned(&hit("https://cdn.7tv.app/emote/ROOM/1x.webp")));
    assert!(!app.owned(&hit("https://cdn.betterttv.net/emote/MINE/1x.webp")));
  }

  fn signed_in() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.me = Some(crate::net::auth::Me {
      username: "m".into(),
      platform: "twitch".into(),
      twitch: Some("m".into()),
      twitch_id: Some(1),
      names: vec!["m".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    (app, rx)
  }

  // the menu's "save" on a twitch picture is a deliberate act and saves it. after it the emote is yours
  // like any heatsync emote: sending it (typed or clicked) goes out as the word, nothing vouched, added or swapped
  // again, and the box keeps drawing your copy. the automatic save at send time never does this for a picture you
  // do not own (tests_sendto)
  #[test]
  fn the_menu_add_saves_a_platform_picture_and_a_send_of_it_then_is_an_owned_emote() {
    let twitch = "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0";
    let (mut app, mut rx) = signed_in();
    let mut h = hit(twitch);
    (h.name, h.scope) = ("KappaRare".into(), Scope::Native);
    app.run_act(Act::Add, &h, false);
    let adds = sent(&mut rx);
    assert!(
      matches!(&adds[..], [EmoteCmd::Add { name, url, hash: Some(_), .. }] if &**name == "KappaRare" && &**url == twitch),
      "one add, filed by its hash"
    );
    // the account now holds it
    let row = serde_json::json!({"custom_name": "KappaRare", "url": twitch, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(1, "KappaRare", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    assert!(app.owned(&h));
    for clicked in [false, true] {
      if clicked {
        let rec = app.pick_of("KappaRare", twitch);
        app.insert_pick("KappaRare", rec);
      } else {
        app.line.insert("KappaRare");
      }
      assert_eq!(app.box_url("KappaRare").as_deref(), Some(twitch), "the box draws your copy");
      app.send();
      let out: Vec<Cmd> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
      let hs = out.iter().filter(|c| matches!(c, Cmd::Hs(crate::net::hs_ws::Cmd::Used(..)))).count();
      assert!(out.iter().all(|c| !matches!(c, Cmd::Emote(_))) && hs == 0, "clicked {clicked}: no add, swap or vouch");
      assert!(out.iter().any(|c| matches!(c, Cmd::Send { text, .. } if text == "KappaRare")), "the word goes out");
    }
  }

  fn said(app: &App) -> String {
    app.tabs[app.active].view.last_msg().map(|m| m.body.to_string()).unwrap_or_default()
  }

  fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<EmoteCmd> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::Emote(e) = c { Some(e) } else { None })
      .collect()
  }

  // signed in, a block is the account's to confirm: it holds here at once, says nothing yet, and the account's
  // refusal (a line of its own, from the net layer) takes it back
  #[test]
  fn a_block_while_signed_in_waits_for_the_account_and_a_refusal_takes_it_back() {
    let (mut app, mut rx) = signed_in();
    let room = hit("https://cdn.7tv.app/emote/ROOM/1x.webp");
    app.run_act(Act::Block, &room, false);
    assert!(app.res.blocked.contains("W", &room.url), "held here at once");
    assert_eq!(said(&app), "", "no line until the account answers");
    assert!(matches!(&sent(&mut rx)[..], [EmoteCmd::Block { name, hash }] if &**name == "W" && hash == "ROOM"));
    app.on_net(crate::net::NetEvent::EmoteUndone { block: true, name: "W".into(), hashes: vec!["ROOM".into()] });
    assert!(!app.res.blocked.contains("W", &room.url), "refused: not blocked");
    // another emote's block is never touched by a refusal about this one
    let other = hit("https://cdn.7tv.app/emote/OTHER/1x.webp");
    app.run_act(Act::Block, &other, false);
    app.on_net(crate::net::NetEvent::EmoteUndone { block: true, name: "W".into(), hashes: vec!["ROOM".into()] });
    assert!(app.res.blocked.contains("W", &other.url));
  }

  // an unblock the account refuses puts the block back, under its name, for the keys it refused
  #[test]
  fn an_unblock_the_account_refuses_puts_the_block_back() {
    let (mut app, mut rx) = signed_in();
    let room = hit("https://cdn.7tv.app/emote/ROOM/1x.webp");
    app.res.blocked.block("W", &room.url, Scope::Channel);
    app.run_act(Act::Unblock, &room, false);
    assert!(!app.res.blocked.contains("W", &room.url));
    assert_eq!(said(&app), "", "no line until the account answers");
    assert!(
      matches!(&sent(&mut rx)[..], [EmoteCmd::Unblock { name, hashes }] if &**name == "W" && hashes == &["ROOM"])
    );
    app.on_net(crate::net::NetEvent::EmoteUndone { block: false, name: "W".into(), hashes: vec!["ROOM".into()] });
    assert!(app.res.blocked.contains("W", &room.url), "refused: blocked again");
  }

  // signed out nothing leaves this machine, so the line is now and there is nothing to confirm
  #[test]
  fn signed_out_a_block_and_an_unblock_say_so_at_once() {
    let (net, mut rx) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let room = hit("https://cdn.7tv.app/emote/ROOM/1x.webp");
    app.run_act(Act::Block, &room, false);
    assert_eq!(said(&app), "blocked W");
    app.run_act(Act::Unblock, &room, false);
    assert_eq!(said(&app), "unblocked W");
    assert!(sent(&mut rx).is_empty(), "nothing asked of the account");
  }

  // rule 10: honoured on every surface: menu is the default, instant and off are the other two answers,
  // and the setting answers to the site's own key name
  #[test]
  fn right_click_mode_is_a_setting_with_three_answers() {
    use crate::model::settings::{RightClick, Settings};
    assert_eq!(Settings::default().right_click, RightClick::Menu);
    assert_eq!(RightClick::CHOICE.usage, "<menu|off>");
    assert_eq!(Settings::parse("right_click=off\n").right_click, RightClick::Off);
    assert_eq!(Settings::parse("right_click=bogus\n").right_click, RightClick::Menu);
    // the retired instant mode reads as the menu: a saved choice is kept, and it opens the menu
    assert_eq!(Settings::parse("right_click=instant\n").right_click, RightClick::Menu);
    assert!(crate::model::schema::def("right_click").unwrap().matches("rightClickBlockMode"));
  }

  #[test]
  fn a_provider_picture_adds_its_page_the_biggest_file_and_its_address() {
    let tv = "https://cdn.7tv.app/emote/01F6MQ33FG000FFJ97ZB8MWDBY/1x.webp";
    let r = rows(false, false, false, None, tv);
    let acts: Vec<Act> = r.iter().map(|x| x.0).collect();
    assert_eq!(&acts[acts.len() - 3..], [Act::OpenOn(Site::SevenTv), Act::ViewImage, Act::CopyUrl]);
    assert_eq!(r[r.len() - 3].1, "open on 7tv");
    // a heatsync picture has no provider page; one off the allowlist has no address rows at all
    let hs = rows(false, false, false, None, "https://cdn.heatsync.org/e/abc.webp");
    assert!(!hs.iter().any(|x| matches!(x.0, Act::OpenOn(_))) && hs.iter().any(|x| x.0 == Act::ViewImage));
    assert!(!rows(false, false, false, None, "https://evil.example/x.png").iter().any(|x| x.0 == Act::ViewImage));
  }

  // the site's emote menu has an "emote page" row (who uses it), led right after copy: one for a picture whose
  // hash heatsync serves, none for twitch's own or one off the allowlist
  #[test]
  fn the_menu_offers_the_emote_page_for_a_picture_heatsync_holds() {
    let page = (Act::EmotePage, "emote page");
    let tv = "https://cdn.7tv.app/emote/01ABC/1x.webp";
    let r = rows(false, false, false, None, tv);
    let at = r.iter().position(|x| *x == page).expect("an emote page row");
    assert_eq!(r[at - 1].0, Act::Copy, "right after copy name");
    assert_eq!(r[at + 1].0, Act::OpenOn(Site::SevenTv), "ahead of the provider's own page");
    // signed out it is just as much there: reading a page needs no account
    assert!(rows(false, false, false, None, tv).contains(&page));
    // a blocked one too: its page says who uses it
    assert!(rows(false, true, false, None, tv).contains(&page));
    let twitch = "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0";
    assert!(!rows(false, false, false, None, twitch).contains(&page));
    assert!(!rows(false, false, false, None, "https://evil.example/x.png").contains(&page));
    assert!(!rows(false, false, false, None, "").contains(&page));
  }
}
