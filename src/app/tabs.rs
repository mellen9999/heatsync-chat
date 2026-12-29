// adding, editing and removing tabs while running: the + button / ctrl-t form, /join, /part, the
// right-click menu on a tab. every change joins or leaves live and is saved at once
use crate::i18n::{f, t, tn};
use winit::keyboard::{Key, NamedKey};

use super::overlay::Overlay;
use super::screen::Page;
use super::temp::overlaps;
use super::{App, SCROLLBACK, Tab};
use crate::model::chan::{Act, Cmd as ChanCmd, Form, Spec, Stop};
use crate::model::layout_link;
use crate::model::message::{Kind as MsgKind, Platform};
use crate::model::settings::Side;
use crate::model::tab_legs;
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::hs_ws::Cmd as HsCmd;
use crate::ui::canvas::Rect;
use crate::ui::chat_view::ChatView;
use crate::ui::form::{self, Hit};
use crate::ui::menu::Menu;
use crate::ui::union;

// the buttons after the tabs, in the order they are drawn
#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
  Plus,
  Gear,
  Keys,
  Update,
}

// the right-click menu of a tab: edit, watch (one per channel), remove; keep for a temp tab, hide for a built-in one.
// everything else a tab can do is a button in its edit form (model::chan::Act) or a command
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabAct {
  Edit,
  // play the stream of the tab's nth channel
  Watch(usize),
  Remove,
  // the temp tab becomes a saved one
  Keep,
  // a built-in tab leaves the bar
  Hide,
}

impl TabMenu {
  #[cfg(test)]
  pub fn labels(&self) -> Vec<String> {
    self.menu.items.iter().map(|i| i.1.clone()).collect()
  }
}

#[cfg(test)]
impl App {
  // the edit panel's controls and buttons for tab `i`, as a user reads them: a show or send to letter is
  // `show:K`, the rest are their own words
  pub fn edit_labels(&mut self, i: usize) -> Vec<String> {
    use crate::model::chan::Ctl;
    self.open_form(Some(i));
    let Some(f) = self.form.as_ref() else { return Vec::new() };
    let ctls = f.ctls.iter().flat_map(|r| {
      r.items.iter().map(move |it| match it.ctl {
        Ctl::Show(_) | Ctl::Send(_) => format!("{}:{}", r.label, it.text),
        _ => it.text.clone(),
      })
    });
    ctls.chain(f.acts.iter().map(|a| a.1.clone())).collect()
  }

  // open tab `i`'s edit panel, walk to the control or button by its label and press enter, as the keys do
  pub fn edit_pick(&mut self, i: usize, label: &str) {
    let labels = self.edit_labels(i);
    let at = labels.iter().position(|l| l == label).unwrap_or_else(|| panic!("{label} in {labels:?}"));
    let f = self.form.as_mut().unwrap();
    let n = f.ctl_count();
    f.go(if at < n { Stop::Ctl(at) } else { Stop::Act(at - n) });
    self.form_key(Key::Named(NamedKey::Enter), None);
  }
}

pub struct TabMenu {
  pub(super) menu: Menu<TabAct>,
  tab: usize,
}

// start listening to one feed (what boot and the form both do)
pub(super) fn join(net: &crate::net::Net, p: Platform, key: &str) {
  let key: Box<str> = key.into();
  match p {
    Platform::Twitch => net.send(Cmd::Join(key)),
    Platform::Kick => {
      net.send(Cmd::Hs(HsCmd::Join(Platform::Kick, key.clone())));
      net.send(Cmd::Backfill(Platform::Kick, key.clone(), key));
    }
    Platform::Youtube => net.send(Cmd::Hs(HsCmd::YtSub(key))),
  }
}

// a tab you just made from a twitch name: ask once for the kick/youtube its owner linked, and on_links fills
// in what the tab lacks. only here: a restored, synced or edited tab is what you made it, so a leg you took
// off stays off
pub(super) fn ask_links(net: &crate::net::Net, spec: &Spec) {
  if !spec.twitch.is_empty() && (spec.kick.is_empty() || spec.youtube.is_empty()) {
    net.send(Cmd::Links(spec.twitch.as_str().into()));
  }
}

// a twitch channel's owner is someone you can name in it, spoken or not
pub(super) fn seat_hosts(c: &mut crate::model::chatters::Chatters, sources: &[(Platform, Box<str>)]) {
  for (p, key) in sources {
    c.host(*p, key);
  }
}

// the rooms a tab's emotes are routed by, each with the channels it is: the tab's chat key for its own channels,
// and one room of its own for every extra channel (what a row from that channel reads its emotes against)
pub(super) fn rooms(t: &Tab) -> impl Iterator<Item = (&str, &[(Platform, Box<str>)])> {
  let own = t.extras_from();
  let extras = (own..t.sources.len()).map(|i| (t.room_of(i), &t.sources[i..=i]));
  std::iter::once((&*t.view.channel, &t.sources[..own])).chain(extras)
}

// the tab's channels in its order: the primaries (twitch, kick, youtube), then the extras as the tab keeps them
pub(super) fn sources_of(s: &Spec) -> Vec<(Platform, Box<str>)> {
  s.legs().into_iter().map(|(p, v)| (p, v.into())).collect()
}

// their leg ids, parallel to `sources_of`
pub(super) fn ids_of(s: &Spec) -> Vec<Box<str>> {
  let primaries = s.legs().len() - s.more.len();
  s.legs()
    .into_iter()
    .enumerate()
    .map(|(i, (p, v))| if i < primaries { p.name().into() } else { tab_legs::leg_key(p, v).into() })
    .collect()
}

pub(super) fn spec_of(t: &Tab) -> Spec {
  let own = t.extras_from();
  let key = |p| t.sources[..own].iter().find(|s| s.0 == p).map_or("", |s| &*s.1);
  Spec::lenient(key(Platform::Twitch), key(Platform::Kick), key(Platform::Youtube))
    .with_more(t.sources[own..].iter().map(|s| (s.0, &*s.1)))
}

impl Tab {
  // where the tab's extra channels begin in `sources`: everything before is the tab's own (a primary has its
  // platform's name for an id, an extra a leg key with a `:` in it)
  pub(super) fn extras_from(&self) -> usize {
    self.ids.iter().position(|i| i.contains(':')).unwrap_or(self.sources.len()).min(self.sources.len())
  }

  // what the bar, the tab list and the screen reader call the tab: a chat tab is its name alone, however many channels
  // it reads (the first one's; the edit form lists them all), a built-in tab its kind's word
  pub(super) fn bar_name(&self) -> &str {
    if self.kind == Kind::Chat { &self.name } else { self.kind.label() }
  }

  // the emote room source `i`'s lines read against: the tab's own for a primary, else the extra channel's:
  // a twitch login (where its sets are kept), anything else its leg key
  pub(super) fn room_of(&self, i: usize) -> &str {
    if i < self.extras_from() {
      &self.view.channel
    } else if self.sources[i].0 == Platform::Twitch {
      &self.sources[i].1
    } else {
      &self.ids[i]
    }
  }

  // the source a line of `p` from `key` is: its place in `sources`
  pub(super) fn source_at(&self, p: Platform, key: &str) -> Option<usize> {
    self.sources.iter().position(|s| s.0 == p && &*s.1 == key)
  }

  // a line of `p` from `key` landing here: when the tab reads several channels of `p`, it is stamped with which
  // (its channel, its emote room if an extra, its number on the mark)
  pub(super) fn stamp(&self, p: Platform, key: &str, m: &mut crate::model::message::Message) {
    m.x = m.x.take().map(|mut x| {
      (x.src, x.leg, x.tile) = Default::default();
      x
    });
    if self.sources.iter().filter(|s| s.0 == p).count() < 2 {
      return;
    }
    let Some(i) = self.source_at(p, key) else { return };
    let n = self.sources[..=i].iter().filter(|s| s.0 == p).count();
    let leg = (i >= self.extras_from()).then(|| self.room_of(i));
    let x = m.extra();
    x.src = key.into();
    x.tile = n.min(u8::MAX as usize) as u8;
    x.leg = leg.unwrap_or("").into();
  }

  // a line already in the tab, numbered again after the tab's channels changed: from the channel it was stamped
  // with, else from the tab's own channel of its platform (a line from before the tab read several)
  pub(super) fn restamp(&self, mut m: crate::model::message::Message) -> crate::model::message::Message {
    if m.kind == MsgKind::System {
      return m;
    }
    let from = m.x.as_ref().map(|x| x.src.clone()).filter(|s| !s.is_empty());
    let own = self.sources[..self.extras_from()].iter().find(|s| s.0 == m.platform).map(|s| s.1.clone());
    if let Some(key) = from.or(own) {
      self.stamp(m.platform, &key, &mut m);
    }
    m
  }
}

pub(super) fn make_tab(net: &crate::net::Net, spec: &Spec) -> Tab {
  let sources = sources_of(spec);
  for (p, key) in &sources {
    join(net, *p, key);
  }
  let first = sources.first().map_or(Box::from(""), |s| s.1.clone());
  let mut view = ChatView::new(SCROLLBACK, first);
  view.tags = tags(&sources);
  view.filtered = true;
  let mut tab = Tab::new(spec.label().into(), Kind::Chat, view, sources);
  tab.ids = ids_of(spec);
  tab
}

impl Tab {
  // the one place a tab is made: a fresh uid, nothing unread, no thread over it
  pub(super) fn new(name: Box<str>, kind: Kind, view: ChatView, sources: Vec<(Platform, Box<str>)>) -> Tab {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    Tab {
      uid: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
      name,
      kind,
      view,
      unread: false,
      unread_at: 0,
      event: false,
      sources,
      ids: Vec::new(),
      target: 0,
      send: Default::default(),
      under: None,
      count: Default::default(),
      stats: Default::default(),
      temp: false,
    }
  }
}

// source tags show on merged tabs and on anything not plain twitch
fn tags(s: &[(Platform, Box<str>)]) -> bool {
  s.len() > 1 || s.first().is_some_and(|f| f.0 != Platform::Twitch)
}

// pull the last key out of a line editor: the keys every text box shares
pub(super) fn edit_line(l: &mut crate::model::line::Line, key: &Key<&str>, ctrl: bool) -> bool {
  match key {
    Key::Named(NamedKey::Backspace) if ctrl => l.delete_word_back(),
    Key::Named(NamedKey::Backspace) => l.backspace(),
    Key::Named(NamedKey::Delete) => l.delete(),
    Key::Named(NamedKey::ArrowLeft) => l.left(),
    Key::Named(NamedKey::ArrowRight) => l.right(),
    Key::Named(NamedKey::Home) => l.home(),
    Key::Named(NamedKey::End) => l.end(),
    // ctrl-a picks it all, as in the message box (home is the key for the start of the line)
    Key::Character("a") if ctrl => l.select_all(),
    Key::Character("e") if ctrl => l.end(),
    Key::Character("w") if ctrl => l.delete_word_back(),
    Key::Character("u") if ctrl => l.clear_to_start(),
    Key::Character("k") if ctrl => l.clear_to_end(),
    _ => return false,
  }
  true
}

impl App {
  // every other real tab's feeds (the tab being edited, if any, is left out)
  pub(super) fn other_specs(&self, skip: Option<usize>) -> Vec<Spec> {
    (0..self.tabs.len())
      .filter(|&i| Some(i) != skip && !self.tabs[i].sources.is_empty() && !self.tabs[i].temp)
      .map(|i| spec_of(&self.tabs[i]))
      .collect()
  }

  // a change you made: saved, and sent to your account
  pub(super) fn save_tabs(&mut self) {
    self.store_tabs();
    self.sync_plats();
    self.tab_sync_push();
  }

  pub(super) fn store_tabs(&self) {
    let lines: Vec<Box<str>> = self
      .tabs
      .iter()
      .filter(|t| !t.temp)
      .map(|t| spec_of(t).full_line())
      .filter(|l| !l.is_empty())
      .map(Into::into)
      .collect();
    super::persist(&lines);
  }

  // the tab on screen is being left: its last-read line goes under what was read (setting read_line)
  pub(super) fn mark_read(&mut self) {
    if self.set.read_line
      && let Some(t) = self.tabs.get_mut(self.active)
    {
      t.view.mark_read();
      self.wake();
    }
  }

  // the channels of the tab on screen join first on heatsync's socket, which takes a frame every 80ms
  fn front_rooms(&self) {
    if let Some(t) = self.tabs.get(self.active).filter(|t| !t.sources.is_empty()) {
      self.net.send(Cmd::Hs(HsCmd::Front(t.sources.clone())));
    }
  }

  pub(super) fn activate(&mut self, i: usize) {
    // a popped-out window keeps its one tab; a tab opened from it shows in the main window
    if self.in_pop() {
      return;
    }
    self.find_clear();
    self.active = i;
    self.front_rooms();
    if self.kind() != Kind::Whispers {
      self.line.leave_whispers();
    }
    // the "add your first channel" box has done its job once any channel is open, by whatever route
    if self.form.as_ref().is_some_and(|f| f.welcome) {
      self.close_form();
      self.tour_first();
    }
    if let Some(t) = self.tabs.get_mut(i) {
      t.unread = false;
      t.event = false;
      t.view.invalidate();
    }
    self.tab_read(i);
    self.warm_variants();
    self.bar_dirty = true;
    self.input_dirty = true;
    self.wake();
  }

  // stop listening to a feed, unless another tab still merges it
  pub(super) fn leave(&mut self, p: Platform, key: Box<str>) {
    if self.tabs.iter().any(|o| o.sources.iter().any(|s| s.0 == p && s.1 == key)) {
      return;
    }
    self.pin_bar.pins.forget(p, &key);
    self.pacer.flush(&key);
    match p {
      Platform::Twitch => {
        self.res.emotes.drop_channel(&key);
        self.res.badges.drop_channel(&key);
        self.rooms.retain(|r| r.0 != key);
        self.sync_personal();
        self.mod_in.remove(&key);
        self.net.send(Cmd::Part(key));
      }
      Platform::Kick => {
        self.kick_mod.remove(&key);
        self.res.emotes.drop_kick(&key);
        self.res.badges.drop_kick(&key);
        self.net.send(Cmd::Hs(HsCmd::Leave(Platform::Kick, key)))
      }
      Platform::Youtube => self.net.send(Cmd::Hs(HsCmd::YtUnsub(key))),
    }
  }

  pub(super) fn remove_tab(&mut self, i: usize) {
    if i >= self.tabs.len() {
      return;
    }
    if self.tabs[i].under.is_some() {
      self.logs = None;
      self.chain = None;
      self.replay = None;
      self.logs_room_sync();
    }
    let t = self.tabs.remove(i);
    // an edit form open on this tab goes with it (one open on another follows by uid)
    if self.form.as_ref().is_some_and(|f| f.edit == Some(t.uid)) {
      self.close_form();
    }
    let saved = !t.temp;
    for (p, key) in t.sources {
      self.leave(p, key);
    }
    self.route();
    if i < self.active {
      self.active -= 1;
    }
    self.active = self.active.min(self.tabs.len().saturating_sub(1));
    // a temp tab was never saved: dropping it changes nothing on disk or on the account
    if saved {
      self.save_tabs();
      // a removed tab's filter goes with it: the file stays as small as the tabs
      let keep: Vec<String> = self.tabs.iter().map(|t| spec_of(t).line()).collect();
      if self.plats.keep_only(keep.iter().map(String::as_str)) {
        self.plats.save();
      }
    }
    self.fix_active();
    self.activate(self.active);
  }

  // a new last tab for `spec`, joined (not yet saved or shown)
  pub(super) fn push_tab(&mut self, spec: &Spec) {
    // saving a channel the temp tab holds replaces it
    self.drop_temp_if(|t| overlaps(t, spec));
    let mut tab = make_tab(&self.net, spec);
    tab.view.resize(self.body().w);
    seat_hosts(&mut self.res.chatters, &tab.sources);
    self.tabs.push(tab);
    self.route();
    self.live_soon();
  }

  pub(super) fn add_tab(&mut self, spec: &Spec) {
    // the temp tab already is this channel: keep it, with its lines
    if let Some(i) = self.temp_at().filter(|&i| spec_of(&self.tabs[i]) == *spec) {
      return self.keep_tab(i);
    }
    self.push_tab(spec);
    ask_links(&self.net, spec);
    self.save_tabs();
    self.activate(self.tabs.len() - 1);
  }

  pub(super) fn edit_tab(&mut self, i: usize, spec: &Spec) {
    let new = sources_of(spec);
    for (p, key) in &new {
      if !self.tabs[i].sources.iter().any(|s| s.0 == *p && s.1 == *key) {
        join(&self.net, *p, key);
      }
    }
    seat_hosts(&mut self.res.chatters, &new);
    self.live_soon();
    let was = spec_of(&self.tabs[i]).line();
    let old = std::mem::replace(&mut self.tabs[i].sources, new.clone());
    self.tabs[i].ids = ids_of(spec);
    self.plats.rename(&was, &spec_of(&self.tabs[i]).line(), crate::model::platfilter::linked(&new));
    self.book.rename(&was, &spec_of(&self.tabs[i]).line());
    self.plats.save();
    let w = self.body().w;
    let t = &mut self.tabs[i];
    let first = new.first().map_or(Box::from(""), |s| s.1.clone());
    t.name = spec.label().into();
    t.target = 0;
    // a choice made on an extra channel the tab no longer has goes with it
    let ids = t.ids.clone();
    t.send.retain(|k| !k.contains(':') || ids.iter().any(|l| **l == *k));
    // a feed the tab no longer has takes its lines with it (the view stays when the first feed's key does:
    // `x_q kick:x_q` edited to `kick:x_q` keeps the kick lines, not the twitch ones). an extra channel taken off a
    // platform the tab still reads takes only its own lines. every kept line is numbered again for the new legs
    let gone: Vec<&(Platform, Box<str>)> = old.iter().filter(|o| !new.contains(o)).collect();
    let t = &self.tabs[i];
    let rows: Option<Vec<crate::model::message::Message>> = (t.view.channel == first && old != new).then(|| {
      let cv = t.under.as_ref().unwrap_or(&t.view);
      let drops = |m: &crate::model::message::Message| {
        m.kind != MsgKind::System
          && gone.iter().any(|(p, key)| {
            *p == m.platform && (!t.sources.iter().any(|s| s.0 == *p) || m.x.as_ref().is_some_and(|x| *x.src == **key))
          })
      };
      cv.msgs().filter(|m| !drops(m)).cloned().map(|m| t.restamp(m)).collect()
    });
    let v = self.tabs[i].chat();
    match rows {
      Some(rows) => v.reload(rows),
      None if v.channel != first => {
        *v = ChatView::new(SCROLLBACK, first);
        v.filtered = true;
        v.resize(w);
      }
      None => {}
    }
    v.tags = tags(&new);
    v.relayout();
    v.invalidate();
    for (p, key) in old {
      if !new.iter().any(|s| s.0 == p && s.1 == key) {
        self.leave(p, key);
      }
    }
    self.route();
    self.save_tabs();
    self.bar_dirty = true;
    self.input_dirty = true;
    self.wake();
  }

  // /join and /part typed in the box
  pub(super) fn chan_cmd(&mut self, cmd: ChanCmd) {
    match cmd {
      ChanCmd::Join(None) => self.open_form(None),
      // a pasted /m/ link where a channel goes opens its lineup
      ChanCmd::Join(Some(words)) if layout_link::extract(&words).is_some_and(|_| words.contains("/m/")) => {
        self.open_layout(&words)
      }
      ChanCmd::Join(Some(words)) => {
        match Spec::from_line(&words).and_then(|s| s.check(&self.other_specs(None)).map(|_| s)) {
          Ok(s) => self.add_tab(&s),
          Err(e) => self.say(e.msg()),
        }
      }
      ChanCmd::Keep => match self.temp_at().filter(|&i| i == self.active) {
        Some(i) => self.keep_tab(i),
        None => self.say(t("app.tabs.nothing_to_keep")),
      },
      ChanCmd::Share => self.share_lineup(),
      ChanCmd::Open(Some(link)) => self.open_layout(&link),
      ChanCmd::Open(None) => self.say(t("app.tabs.paste_layout")),
      ChanCmd::Part(None) if self.tabs.get(self.active).is_some_and(|t| !t.sources.is_empty()) => {
        self.remove_tab(self.active)
      }
      ChanCmd::Part(None) => self.say(t("app.tabs.no_channel_to_leave")),
      // a named channel: its tab goes, wherever you are
      ChanCmd::Part(Some(name)) => {
        let q = name.trim().trim_start_matches('#').to_ascii_lowercase();
        match self.tab_named(&q).filter(|&i| !self.tabs[i].sources.is_empty()) {
          Some(i) => self.remove_tab(i),
          None => self.say(f("app.quick.no_tab", &[("name", &q)])),
        }
      }
      ChanCmd::Watch => match self.tabs.get(self.active).filter(|t| !t.sources.is_empty()) {
        Some(t) => self.watch(self.active, t.watch_leg(&self.live)),
        None => self.say(t("app.no_channel_to_watch")),
      },
    }
  }

  // /share: every channel tab as one heatsync.org/m/ link, on the clipboard
  fn share_lineup(&mut self) {
    let specs = self.other_specs(None);
    let Some(l) = layout_link::link(&specs) else { return self.say(t("app.tabs.nothing_to_share")) };
    // the copy runs off the ui thread and reports itself; the line says how much of the lineup fit
    let n = layout_link::parse(l.rsplit('/').next().unwrap_or("")).len();
    let all = specs.len().to_string();
    let said = if n < specs.len() {
      tn("app.tabs.copied_cut", n as u64, &[("all", &all)])
    } else {
      tn("app.tabs.copied", n as u64, &[])
    };
    self.copy(&l, said);
  }

  // /open <link>: add the lineup's tabs, minus whatever is already open
  pub(super) fn open_layout(&mut self, input: &str) {
    let Some(layout) = layout_link::extract(input) else {
      return self.say(t("app.tabs.not_a_link"));
    };
    let (specs, skipped) = layout_link::to_specs(&layout_link::parse(&layout));
    let mut have = self.other_specs(None);
    let mut names: Vec<String> = Vec::new();
    for spec in &specs {
      if let Some(s) = layout_link::fresh(spec, &have) {
        names.push(s.label());
        have.push(s.clone());
        self.push_tab(&s);
      }
    }
    if names.is_empty() {
      return self.say(if specs.is_empty() {
        if skipped > 0 {
          f("app.tabs.nothing_skipped", &[("skipped", &skipped.to_string())])
        } else {
          t("app.tabs.nothing_to_open").into()
        }
      } else {
        t("app.tabs.already_open").into()
      });
    }
    self.save_tabs();
    self.activate(self.tabs.len() - names.len());
    let n = names.len();
    let list = names.join(", ");
    self.say(if skipped > 0 {
      tn("app.tabs.added_skipped", n as u64, &[("names", &list), ("skipped", &skipped.to_string())])
    } else {
      tn("app.tabs.added", n as u64, &[("names", &list)])
    });
  }

  // ---- the form ----

  pub(super) fn open_form(&mut self, edit: Option<usize>) {
    let spec = match edit {
      Some(i) => match self.tabs.get(i) {
        Some(t) if !t.sources.is_empty() => spec_of(t),
        _ => return,
      },
      None => Spec::default(),
    };
    if self.picker.is_some() {
      self.close_picker();
    }
    self.close_prompt();
    self.close_menu();
    self.close_tab_menu();
    let mut form = Form::new(edit.and_then(|i| self.tabs.get(i)).map(|t| t.uid), &spec);
    if let Some(i) = edit.filter(|&i| i < self.tabs.len()) {
      form.ctls = self.form_ctls(i);
      form.acts = self.form_acts(i);
    }
    self.form = Some(form);
    self.form_hover = None;
    self.bar_dirty = true;
    self.input_dirty = true;
    self.wake();
  }

  // the first window of a run with no channels asks for one right away, instead of an empty window
  pub(super) fn first_run(&mut self) {
    if !std::mem::take(&mut self.welcome) {
      return;
    }
    self.open_form(None);
    if let Some(f) = &mut self.form {
      f.welcome = true;
    }
  }

  pub(super) fn close_form(&mut self) {
    self.form = None;
    self.ime.clear();
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    self.input_dirty = true;
    self.wake();
  }

  // where the tab an open edit form holds sits now; None for an add form, or when its tab is gone
  pub(super) fn form_tab(&self) -> Option<usize> {
    let uid = self.form.as_ref()?.edit?;
    self.tabs.iter().position(|t| t.uid == uid)
  }

  fn submit_form(&mut self) {
    let Some(f) = &self.form else { return };
    let (editing, welcome, at) = (f.edit.is_some(), f.welcome, self.form_tab());
    // an edit whose tab is gone has nothing to save into: it closes, and never turns into an add
    if editing && at.is_none() {
      return self.close_form();
    }
    let res = f.submit(&self.other_specs(at));
    match res {
      Ok(spec) => {
        self.close_form();
        match at {
          // the extras stay in the order they were in; one added goes last
          Some(i) => {
            let spec = spec.ordered_like(&spec_of(&self.tabs[i]));
            self.edit_tab(i, &spec)
          }
          None => self.add_tab(&spec),
        }
        // the first channel of a new install: the tour comes next
        if welcome && !editing {
          self.tour_first();
        }
      }
      Err(e) => {
        if let Some(f) = &mut self.form {
          f.err = Some(e.msg());
        }
        self.wake();
      }
    }
  }

  // the tool buttons of the edit form: status and predictions for a twitch channel, summary, popout, bell, and the
  // broadcaster's tools. the ext's rows (show, send to, move, mute, sub links) are `form_ctls`
  pub(super) fn form_acts(&self, i: usize) -> Vec<(Act, String)> {
    let src = &self.tabs[i].sources;
    let mut v: Vec<(Act, String)> = Vec::new();
    let twitch = src.iter().find(|s| s.0 == Platform::Twitch).map(|s| s.1.clone());
    if twitch.is_some() {
      v.push((Act::Status, t("app.tabs.status").into()));
      v.push((Act::Pred, t("app.tabs.predictions").into()));
    }
    v.push((Act::Summary, t("app.tabs.summary").into()));
    if !self.in_pop() {
      v.push((Act::Popout, t("app.tabs.popout").into()));
    }
    v.push((Act::Bell, f("app.tabs.bell", &[("state", self.tab_bell(i).label())])));
    if let Some(c) = twitch.filter(|_| self.me.is_some()) {
      let caster = self.is_caster(&c);
      if caster || self.can_mod(Platform::Twitch, &c) {
        v.push((Act::Announce, t("app.tabs.announce").into()));
      }
      if caster {
        v.push((Act::Poll, t("app.tabs.poll").into()));
        v.push((Act::Predict, t("app.tabs.prediction").into()));
      }
    }
    v
  }

  // run the focused button on the tab being edited; the form closes first, nothing is saved
  pub(super) fn form_act(&mut self) {
    let Some(f) = &self.form else { return };
    let (Some(act), Some(tab)) = (f.act(), self.form_tab()) else { return };
    let chan = self.tabs.get(tab).and_then(|t| t.sources.iter().find(|s| s.0 == Platform::Twitch)).map(|s| s.1.clone());
    self.close_form();
    match act {
      Act::Summary => {
        self.summary_open(tab);
      }
      Act::Popout => self.pop_ask = self.tabs.get(tab).map(|t| t.uid),
      Act::Pred => chan.into_iter().for_each(|c| self.pred_open(c)),
      Act::Status => chan.into_iter().for_each(|c| self.status_open(c)),
      Act::Bell => self.cycle_tab_bell(tab),
      Act::Announce => self.type_in_tab(tab, "/announce ", t("app.tabs.hint_announce")),
      Act::Poll => self.type_in_tab(tab, "/poll ", t("app.tabs.hint_poll")),
      Act::Predict => self.type_in_tab(tab, "/prediction ", t("app.tabs.hint_predict")),
    }
  }

  pub(super) fn form_key(&mut self, key: Key<&str>, text: Option<&str>) {
    let (ctrl, shift, alt) = (self.mods.control_key(), self.mods.shift_key(), self.mods.alt_key());
    let Some(f) = self.form.as_mut() else { return };
    // on a + or a button the letters are keys, not text: j l next, k h back, enter or space runs it
    if let (true, Key::Character(c)) = (f.on_button(), &key)
      && !ctrl
      && !alt
    {
      match *c {
        "j" | "l" => f.cycle(false),
        "k" | "h" => f.cycle(true),
        _ => return,
      }
      self.wake();
      return;
    }
    match key {
      Key::Named(NamedKey::Escape) => return self.close_form(),
      Key::Named(NamedKey::Space | NamedKey::Enter) if matches!(f.at(), Stop::Plus(_)) => {
        if let Stop::Plus(p) = f.at() {
          f.add_extra(p);
        }
      }
      Key::Named(NamedKey::Space | NamedKey::Enter) if matches!(f.at(), Stop::Ctl(_)) => {
        if let Stop::Ctl(n) = f.at() {
          return self.form_ctl(n);
        }
      }
      Key::Named(NamedKey::Space) if f.act().is_some() => return self.form_act(),
      Key::Named(NamedKey::Enter) if f.act().is_some() => return self.form_act(),
      Key::Named(NamedKey::Enter) => return self.submit_form(),
      // backspace in an empty extra row takes the row away
      Key::Named(NamedKey::Backspace) if matches!(f.at(), Stop::Extra(k) if f.extras[k].1.text.is_empty()) => {
        if let Stop::Extra(k) = f.at() {
          f.drop_extra(k);
        }
      }
      Key::Named(NamedKey::Tab) => f.cycle(shift),
      Key::Named(NamedKey::ArrowDown) => f.cycle(false),
      Key::Named(NamedKey::ArrowUp) => f.cycle(true),
      _ if f.field_mut().is_some_and(|l| edit_line(l, &key, ctrl)) => {}
      Key::Character(_) | Key::Named(NamedKey::Space) if !ctrl && !alt => {
        if let (Some(t), Some(l)) = (text.filter(|_| self.ime.accepts_key_text()), f.field_mut()) {
          l.insert(t);
        }
      }
      _ => return,
    }
    f.err = None;
    self.wake();
  }

  pub(super) fn form_geo(&mut self) -> form::Geo {
    let em = self.res.text.em();
    let line = self.res.text.line_px as i32;
    let Some(f) = self.form.as_ref() else { return form::geo(self.chat_area(), line, em, 0, &[], &[]) };
    let (n, extras) = (f.acts.len(), f.extras.iter().map(|e| e.0).collect::<Vec<_>>());
    let shapes = form::ctl_shapes(&mut self.res.text, f, line);
    form::geo(self.chat_area(), line, em, n, &extras, &shapes)
  }

  pub(super) fn form_at(&mut self) -> Option<Hit> {
    let g = self.form_geo();
    form::hit(&g, self.pointer.0, self.pointer.1)
  }

  pub(super) fn form_hover_move(&mut self) {
    if self.form.is_none() {
      return;
    }
    let h = self.form_at();
    if h != self.form_hover {
      self.form_hover = h;
      self.wake();
    }
  }

  fn form_go(&mut self, to: Stop) {
    if let Some(f) = &mut self.form {
      f.go(to);
    }
    self.wake();
  }

  pub(super) fn form_click(&mut self) {
    match self.form_at() {
      Some(Hit::Field(i)) => self.form_go(Stop::Field(i)),
      Some(Hit::Extra(k)) => self.form_go(Stop::Extra(k)),
      Some(Hit::Plus(p)) => {
        if let Some(f) = &mut self.form {
          f.add_extra(p);
        }
        self.wake();
      }
      Some(Hit::Drop(k)) => {
        if let Some(f) = &mut self.form {
          f.drop_extra(k);
        }
        self.wake();
      }
      Some(Hit::Ctl(n)) => {
        self.form_go(Stop::Ctl(n));
        self.form_ctl(n);
      }
      Some(Hit::Act(i)) => {
        self.form_go(Stop::Act(i));
        self.form_act();
      }
      Some(Hit::Ok) => self.submit_form(),
      Some(Hit::Cancel) => self.close_form(),
      None => {}
    }
  }

  pub(super) fn draw_form(&mut self) -> Option<Rect> {
    let area = self.chat_area();
    let f = self.form.as_ref()?;
    let title = match self.form_tab().and_then(|i| self.tabs.get(i)) {
      Some(t) => crate::i18n::f("app.tabs.edit_title", &[("name", &t.name)]),
      None if f.welcome => t("app.tabs.add_first").to_owned(),
      None => t("app.tabs.add_channel").to_owned(),
    };
    let (caret, _) = form::draw(&mut self.canvas, &mut self.res.text, area, f, &title, self.form_hover);
    self.ime_win.area = Some(caret);
    Some(area)
  }

  // ---- the tab bar ----

  // where a menu opens off a bar cell: under it on top, beside it in a column, above it at the bottom
  // (menus clamp into menu_room, which lifts or shifts them clear of the bar)
  fn off_bar(&self, r: Rect) -> (i32, i32) {
    match self.set.tab_side {
      Side::Top => (r.x, r.bottom()),
      Side::Left => (r.right(), r.y),
      Side::Bottom | Side::Right => (r.x, r.y),
    }
  }

  // menus float over the chat: the space under the tabs, above the input bar
  pub(super) fn menu_room(&self) -> Rect {
    let b = self.body();
    Rect { h: (b.h - self.input_h).max(0), ..b }
  }

  // position in the drawn bar: shown tabs in order, then the + button, the gear, the ? and the update label
  fn tab_at(&self, x: i32, y: i32) -> Option<usize> {
    self.bar_hits.iter().position(|r| r.contains(x, y))
  }

  // the button under the pointer
  fn bar_button(&self) -> Option<Button> {
    let p = self.tab_at(self.pointer.0, self.pointer.1)?.checked_sub(self.bar_map.len())?;
    [Button::Plus, Button::Gear, Button::Keys, Button::Update].get(p).copied()
  }

  // a click on the gear or the ? with a screen open: its own screen closes, the other one takes its place.
  // false = not a click on either
  pub(super) fn bar_screen_click(&mut self) -> bool {
    let page = match self.bar_button() {
      Some(Button::Gear) => Page::Settings,
      Some(Button::Keys) => Page::Keys,
      _ => return false,
    };
    self.toggle_screen(page);
    true
  }

  pub(super) fn bar_hover(&mut self) {
    let tab = self.tab_at(self.pointer.0, self.pointer.1).filter(|&p| p < self.bar_map.len());
    if tab != self.hover.tab {
      // a merged tab's card goes up and comes down over the chat: that part of the view draws again
      if self.bar_tab_is_merged(tab) || self.bar_tab_is_merged(self.hover.tab) {
        self.tip_repaint();
      }
      self.hover.tab = tab;
      self.bar_dirty = true;
      self.wake();
    }
    let b = self.bar_button();
    let hover = (b == Some(Button::Plus), b == Some(Button::Gear), b == Some(Button::Keys), b == Some(Button::Update));
    if hover != (self.hover.plus, self.hover.gear, self.hover.keys, self.hover.update) {
      (self.hover.plus, self.hover.gear, self.hover.keys, self.hover.update) = hover;
      self.bar_dirty = true;
      self.wake();
    }
  }

  pub(super) fn bar_click(&mut self) {
    match (self.bar_button(), self.tab_at(self.pointer.0, self.pointer.1)) {
      (Some(Button::Plus), _) => self.open_form(None),
      (Some(Button::Gear), _) => self.open_screen(Page::Settings),
      (Some(Button::Keys), _) => self.open_screen(Page::Keys),
      (Some(Button::Update), _) => self.update_press(),
      // the `← back` tab: a click goes back (the picture first, then a thread)
      (_, Some(p)) if self.bar_map[p] == self.active && self.img_view.is_some() => self.img_close(),
      (_, Some(p)) if self.bar_map[p] == self.active && self.tabs[self.active].under.is_some() => {
        self.takeover_close();
      }
      (_, Some(p)) => self.select(self.bar_map[p]),
      (_, None) => {}
    }
  }

  pub(super) fn bar_right_click(&mut self) {
    let (x, y) = self.pointer;
    let Some(p) = self.tab_at(x, y).filter(|&p| p < self.bar_map.len()) else { return };
    let i = self.bar_map[p];
    if self.acknowledge(i) {
      return;
    }
    let at = self.off_bar(self.bar_hits[p]);
    self.open_tab_menu(i, at);
  }

  // alt-m (the tui's `m`, manage): the menu of the tab you are on, under its place in the bar. keys drive it
  // from there: j k move, enter picks (edit opens the panel), esc closes
  pub(super) fn tab_menu_key_open(&mut self) {
    let at = self
      .bar_map
      .iter()
      .position(|&t| t == self.active)
      .and_then(|p| self.bar_hits.get(p))
      .map_or((0, 0), |r| self.off_bar(*r));
    self.open_tab_menu(self.active, at);
  }

  // the tab's menu: edit, watch (one per channel when merged), remove (a temporary tab: keep + remove; a
  // built-in: hide). none for a tab with no feed
  fn open_tab_menu(&mut self, i: usize, at: (i32, i32)) {
    let items: Vec<(TabAct, String)> = match self.tabs[i].kind {
      Kind::Chat if self.tabs[i].sources.is_empty() => return,
      Kind::Chat if self.tabs[i].temp => {
        vec![(TabAct::Keep, t("app.tabs.keep").into()), (TabAct::Remove, t("app.tabs.remove").into())]
      }
      Kind::Chat => {
        let src = &self.tabs[i].sources;
        let mut v = vec![(TabAct::Edit, t("app.tabs.edit").into())];
        match src.len() {
          1 => v.push((TabAct::Watch(0), t("app.tabs.watch").into())),
          _ => v.extend(
            src
              .iter()
              .enumerate()
              .map(|(n, _)| (TabAct::Watch(n), f("app.tabs.watch_on", &[("platform", &self.tabs[i].leg_name(n))]))),
          ),
        }
        v.push((TabAct::Remove, t("app.tabs.remove").into()));
        v
      }
      _ => vec![(TabAct::Hide, t("app.tabs.hide").into())],
    };
    self.overlay = Some(Overlay::Tab(TabMenu { menu: Menu::new(items, at), tab: i }));
    self.tab_menu_changed();
  }

  // right-click on a tab calling for you (mentions red, whispers cyan, a stream line yellow) clears
  // the call without opening it; a plain unread chat tab keeps its menu (ext tab contextmenu)
  fn acknowledge(&mut self, i: usize) -> bool {
    let t = &mut self.tabs[i];
    match t.kind {
      // red and cyan go out everywhere you are logged in
      Kind::Mentions | Kind::Whispers if t.unread => {
        let s = super::unseen::surface(t.kind).expect("mentions and whispers are surfaces");
        self.unseen_clear(s);
      }
      Kind::Chat if std::mem::take(&mut t.event) => {
        self.bar_dirty = true;
        self.wake();
      }
      _ => return false,
    }
    true
  }

  pub(super) fn tab_menu_changed(&mut self) {
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    self.bar_dirty = true;
    self.wake();
  }

  fn tab_menu_pick(&mut self) {
    let Some(m) = self.take_tab_menu() else { return };
    self.tab_menu_changed();
    match m.menu.chosen() {
      Some(TabAct::Edit) => self.open_form(Some(m.tab)),
      Some(TabAct::Watch(n)) => self.watch(m.tab, n),
      Some(TabAct::Remove) => self.remove_tab(m.tab),
      Some(TabAct::Keep) => self.keep_tab(m.tab),
      Some(TabAct::Hide) => {
        if let Some(k) = self.tabs.get(m.tab).map(|t| t.kind) {
          self.set_shown(k, false);
        }
      }
      None => {}
    }
  }

  // go to a tab and put a command in its box with a line saying what to type
  pub(super) fn type_in_tab(&mut self, tab: usize, cmd: &str, hint: &str) {
    self.select(tab);
    self.type_into_line(cmd);
    self.say(hint);
  }

  pub(super) fn tab_menu_key(&mut self, key: Key<&str>) {
    let Some(Overlay::Tab(m)) = &mut self.overlay else { return };
    match key {
      Key::Character("j") | Key::Named(NamedKey::ArrowDown) => m.menu.step(1),
      Key::Character("k") | Key::Named(NamedKey::ArrowUp) => m.menu.step(-1),
      Key::Named(NamedKey::Enter) => return self.tab_menu_pick(),
      Key::Named(NamedKey::Escape) => self.close_tab_menu(),
      _ => return,
    }
    self.tab_menu_changed();
  }

  pub(super) fn tab_menu_click(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    let row = self.tab_menu().and_then(|m| m.menu.row_at(x, y, line));
    match (row, &mut self.overlay) {
      (Some(i), Some(Overlay::Tab(m))) => {
        m.menu.at = i;
        self.tab_menu_pick();
      }
      _ => {
        self.close_tab_menu();
        self.tab_menu_changed();
      }
    }
  }

  pub(super) fn tab_menu_hover(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    if let Some(Overlay::Tab(m)) = &mut self.overlay
      && let Some(i) = m.menu.row_at(x, y, line)
      && i != m.menu.at
    {
      m.menu.at = i;
      self.wake();
    }
  }

  pub(super) fn draw_tab_menu(&mut self) -> Option<Rect> {
    let bounds = self.menu_room();
    let Some(Overlay::Tab(m)) = &mut self.overlay else { return None };
    let r = m.menu.draw(&mut self.canvas, &mut self.res.text, bounds);
    Some(union(r, r))
  }
}
