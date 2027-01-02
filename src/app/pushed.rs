// what heatsync pushes when something changed elsewhere (another device, another person, a moderator): the
// app takes it in live, with no restart. posts hidden / edited / renumbered / moderated, a colour, a
// bookmark, the unread count, plus, and the lists that are read again (follows, blocked emotes, blocks) -
// those through model::livegate so a burst of frames is one request. frames are read by net/pushed.rs
use std::time::{Duration, Instant};

// how long a reconnect waits for `emotes:ver` before it reads once anyway
const VER_WAIT: Duration = Duration::from_secs(4);

use super::App;
use crate::cosmetics::id::PaintId;
use crate::model::livegate::Ask;
use crate::model::tabs::Kind;
use crate::net::emote_ops::EmoteCmd;
use crate::net::pushed::{Edit, Meta, Mod, ProfileColor};
use crate::net::{Cmd, NetEvent};

impl App {
  pub(super) fn on_pushed(&mut self, ev: NetEvent) {
    match ev {
      NetEvent::ProfileColor(c) => self.on_profile_color(c),
      NetEvent::PostHidden(id) => self.post_gone(&id, false),
      NetEvent::PostUnhidden(id) => self.post_back(&id),
      NetEvent::PostDeleted(id) => self.post_gone(&id, true),
      NetEvent::PostEdited(e) => self.on_post_edited(e),
      NetEvent::PostMeta(m) => self.on_post_meta(m),
      NetEvent::PostModerated(id, m) => self.on_post_moderated(&id, &m),
      NetEvent::Bookmark(id, on) => {
        if self.me.is_some() {
          self.feed.marks.pushed(&id, on);
        }
      }
      NetEvent::TabSeen(id, at) => self.on_tab_seen(&id, at),
      NetEvent::PinMoved(id, on) => self.pin_moved(&id, on),
      NetEvent::VoteMine(id, on) => {
        // a press here that is still out settles itself; your own press's echo comes back as the same state
        if self.me.is_some() && self.feed.voted_elsewhere(&id, on) {
          self.post_changed(&id);
        }
      }
      NetEvent::Unread(n) => {
        // read on another device: nothing here is left to tell the account about
        if n == 0 {
          self.notif_unread = false;
        }
      }
      NetEvent::PlusMoved => self.on_plus_moved(),
      NetEvent::ContentPrefs(p) => self.on_content_prefs(&p),
      NetEvent::Refetch(ask) => self.on_refetch(ask),
      NetEvent::EmoteVer(ver) => self.emote_ver(ver),
      // a read of your own set came back with its counter: that is the version held (a frame only stands in until then)
      NetEvent::SetVers(vers) => {
        let me = self.me.as_ref().and_then(|m| m.twitch_id);
        if let Some((_, ver)) = vers.into_iter().find(|(id, _)| Some(*id) == me) {
          self.own_ver = Some(ver);
        }
      }
      _ => {}
    }
  }

  // a name's heatsync colour: their feed posts (list, open thread, inline lines) and dm rows wear it now
  fn on_profile_color(&mut self, c: ProfileColor) {
    self.card_names_changed(&c.names);
    let ids = self.feed.recolor(&c.names, c.color);
    for id in &ids {
      self.refresh_inline(id);
    }
    if !ids.is_empty() {
      self.feed_show();
    }
    for key in self.whisper.timeline.recolor(&c.names, c.color) {
      if let Some(w) = self.whisper.timeline.get(key).cloned() {
        self.put_row(&w);
      }
    }
    self.wake();
  }

  // someone else's edit: the new words in the list, the thread and the chat line
  fn on_post_edited(&mut self, e: Edit) {
    if self.feed.edited_live(&e.id, &e.text, e.refs.as_deref()) {
      self.post_changed(&e.id);
    }
  }

  fn on_post_meta(&mut self, m: Meta) {
    if self.feed.meta(&m.id, m.replies, m.heat) {
      self.post_changed(&m.id);
    }
  }

  fn on_post_moderated(&mut self, id: &str, m: &Mod) {
    let done = self.feed.moderated(id, m);
    // the live frame left the picture out while the scan ran: it is fetched once, in the background
    if done.ask {
      self.net.send(Cmd::Social(crate::net::social::Cmd::MediaScanned { id: id.into() }));
    }
    if done.hit {
      self.post_changed(id);
    }
  }

  // a post's copy changed: redrawn wherever it shows
  fn post_changed(&mut self, id: &str) {
    self.refresh_inline(id);
    self.feed_show();
  }

  // the account's flagged-content switches: each category on only when both its halves are (`content::Halves`),
  // applied the way flipping them here would be. your own flips here stay on this device (the site is where the
  // age check lives), so the next word from the site wins
  fn on_content_prefs(&mut self, said: &[(crate::heatsync::content::Cat, crate::heatsync::content::Half, bool)]) {
    if self.me.is_none() {
      return;
    }
    let prefs = self.acct.halves.hear(said);
    let moved = prefs.iter().fold(false, |m, (c, on)| self.set.set_content(*c, *on) | m);
    // an account that says on without the 18+ yes (the site never lets it) is not taken over this device's no
    let moved = crate::model::adult::hold(&mut self.set) | moved;
    if moved {
      self.applied(crate::model::schema::Fx::Content);
      self.set.save();
    }
  }

  // you gained or lost plus: how you look (the `+` after your name) is asked for again
  fn on_plus_moved(&mut self) {
    let mut ids: Vec<PaintId> = Vec::new();
    if let Some(n) = self.me.as_ref().and_then(|m| m.twitch_id) {
      ids.extend([PaintId::Twitch(n), PaintId::Native(n.to_string().into())]);
    }
    if let Some(u) = self.hs_uid.clone() {
      ids.push(PaintId::Native(u));
    }
    ids.iter().for_each(|id| self.res.cosmetics.stale(id));
    self.wake();
  }

  // the account says a list changed: ask now, or (inside the gap of the last ask) once when the gap ends
  pub(super) fn on_refetch(&mut self, ask: Ask) {
    if self.me.is_some() && self.pushed.hit(ask, Instant::now()) {
      self.refetch(ask);
    }
  }

  fn refetch(&mut self, ask: Ask) {
    match ask {
      Ask::Follows => {
        self.following_ask_now();
        self.net.send(Cmd::Social(crate::net::social::Cmd::FollowedUsers));
        self.card_follows_changed();
      }
      Ask::EmoteBlocks => self.net.send(Cmd::Emote(EmoteCmd::Blocked)),
      Ask::Blocks => self.net.send(Cmd::Lists),
      Ask::MentionRules => self.mrules_ask(),
      Ask::OwnName => self.ownname_ask(),
      Ask::EventLists => self.fe_read_lists(),
    }
  }

  // your own emotes changed (on the site, or another device of yours): the set is read again, and a removed word
  // that the frame names stops drawing before the read lands
  pub(super) fn inventory_stale(&mut self, removed: Option<&str>) {
    self.inventory_read(removed, None);
  }

  // the same, with the cache-bust token to ask under (default: now)
  fn inventory_read(&mut self, removed: Option<&str>, v: Option<Box<str>>) {
    if let Some(id) = self.me.as_ref().and_then(|m| m.twitch_id) {
      let scrubbed = self.res.senders.stale(id, removed);
      self.net.send(Cmd::Sender(id, Some(v.unwrap_or_else(|| crate::util::time::now_ms().to_string().into()))));
      if scrubbed == Some(true) {
        self.touch_sender(id);
      }
    }
    self.bar_dirty = true;
    self.wake();
  }

  // the heatsync socket came back after a drop: what the account pushed while it was down went to nobody, so
  // everything this app holds of the account is read again: the lists (through the push gate, so a burst of
  // comebacks is one ask each), the read marks, your own emotes, and the whispers history (at once when its tab
  // is up, else when it is next looked at). the synced settings and tabs read again on the sign-in that follows
  pub(super) fn account_catch_up(&mut self) {
    if self.me.is_none() {
      return;
    }
    for ask in [Ask::Follows, Ask::EmoteBlocks, Ask::Blocks, Ask::MentionRules, Ask::OwnName, Ask::EventLists] {
      self.on_refetch(ask);
    }
    self.net.send(Cmd::Social(crate::net::social::Cmd::SeenGet));
    // your own emotes: `emotes:ver` says whether the set moved while the socket was down; a server that does not say
    // it gets one read after `VER_WAIT`
    self.ver_wait = Some(Instant::now() + VER_WAIT);
    self.whisper.loaded = false;
    if self.kind() == Kind::Whispers {
      self.whispers_load();
    }
  }

  // `emotes:ver` (after every connect): the set as of the last read made on a frame's word = nothing, no request; any
  // other version, a frame with none, or a counter not held yet = one read, and that version is held from then (the
  // read comes after the frame, so it is at least that new; only a frame sets it, never a push of a single change)
  pub(super) fn emote_ver(&mut self, ver: Option<u64>) {
    self.ver_wait = None;
    if self.me.is_none() || (ver.is_some() && ver == self.own_ver) {
      return;
    }
    self.own_ver = ver;
    // the read goes with `&v=<ver>`, which steps round the edge's copy of the batch answer
    self.inventory_read(None, ver.map(|v| v.to_string().into()));
  }

  pub(super) fn pushed_due(&self) -> Option<Instant> {
    [self.pushed.due(), self.ver_wait].into_iter().flatten().min()
  }

  pub(super) fn pushed_tick(&mut self, now: Instant) {
    // a reconnect that heard no `emotes:ver` in time (an older server): one read
    if self.ver_wait.is_some_and(|t| t <= now) {
      self.ver_wait = None;
      self.inventory_stale(None);
    }
    for ask in self.pushed.take(now) {
      if self.me.is_some() {
        self.refetch(ask);
      }
    }
  }

  // a post is gone for everyone: out of every list and thread. one its author deleted empties its chat line to
  // "message deleted"; one moderation hid is greyed like any delete, its words still readable
  // an admin restored a hidden post: the rows that dropped it are gone, so the list is read again
  fn post_back(&mut self, _id: &str) {
    self.feed_reread();
  }

  pub(super) fn post_gone(&mut self, id: &str, deleted: bool) {
    for t in self.tabs.iter_mut().filter(|t| t.kind == Kind::Chat) {
      if deleted {
        t.chat().empty_post(id, crate::i18n::t("app.net.removed_line"));
      } else {
        t.chat().clear_msg(id);
      }
    }
    self.feed.remove(id);
    if self.edit.as_ref().is_some_and(|e| &*e.id == id) {
      self.edit_end();
    }
    self.feed_show();
  }
}
