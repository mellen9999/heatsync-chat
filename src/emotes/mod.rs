// third-party emote sets (7tv / bttv / ffz), global + per channel, plus twitch's own by id and a merged
// tab's kick channel (its own + kick's globals).
// this is the CATALOG of what a channel has enabled, the streamer's own heatsync emotes included (`owners`)
// — heatsync per-sender emotes live elsewhere.
// resolve.rs is the one place a chat word becomes an emote (the privacy chokepoint)
pub mod block;
pub mod draft;
pub mod entitle;
pub mod fav_lru;
pub mod favorites;
pub mod fold;
pub mod history;
pub mod list;
pub mod live;
pub mod mods;
pub mod motion;
pub mod only;
pub mod page;
pub mod peek;
pub mod personal;
pub mod providers;
pub mod resolve;
pub mod say;
pub mod source;
#[cfg(test)]
mod tests_cw;
#[cfg(test)]
mod tests_fav_lru;
#[cfg(test)]
mod tests_fold;
#[cfg(test)]
mod tests_hidden;
#[cfg(test)]
mod tests_history;
#[cfg(test)]
mod tests_list;
#[cfg(test)]
mod tests_source;
pub mod title;
pub mod yours;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::heatsync::content::UNREAD;
use crate::model::message::Platform;

// a channel on one platform: a twitch "ni_ex" and a kick "ni_ex" are different people
pub type Leg = (Platform, Box<str>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
  SevenTv,
  Bttv,
  Ffz,
  // twitch's own globals. always last in a walk: other people's lines get twitch emotes from the
  // irc `emotes` tag (only what they can actually use); this set is for our own echo + completion
  Twitch,
  // the tab's kick channel, its own emotes and kick's globals: after every twitch-side set, so a twitch
  // channel's own name always wins. kick lines carry their emotes as tokens; this is for the bare word
  // on any line in the tab, the picker, and the box's kick copy (`kickify`)
  Kick,
}

// the sets that close every walk, in order
const LAST: [Provider; 2] = [Provider::Twitch, Provider::Kick];
// a twitch line's walk of its room: the channel's three third-party sets, then twitch's own
const TWITCH_ROOM: [Provider; 4] = [Provider::Ffz, Provider::SevenTv, Provider::Bttv, Provider::Twitch];

#[derive(Clone, Debug)]
pub struct Emote {
  pub url: Box<str>,
  // native 1x size when the provider tells us; 0 = unknown until loaded
  pub w: u16,
  pub h: u16,
  pub zero_width: bool,
  // the season a 7tv uploader tagged it with (a season word in its tags), set at parse time; none = untagged
  pub season: Option<crate::law::Season>,
  // what it is flagged as (7tv's own flag, heatsync's scanner): drawn and offered only while the viewer shows
  // every category it has (`heatsync::content`). 0 = clean
  pub cw: crate::heatsync::content::Cw,
}

impl Emote {
  // the viewer's switches hide it: every read of a set skips it, so the word stays a word
  pub fn hidden(&self) -> bool {
    peek::hides(self.cw)
  }
}

pub type Set = HashMap<Box<str>, Emote>;

// a third-party set whose room has no flags from heatsync yet: every emote held (`content::UNREAD`)
fn hold(p: Provider, set: &mut Set) {
  if providers::third_party(p) {
    for e in set.values_mut() {
      e.cw |= UNREAD;
    }
  }
}

// what a read of a set may hand out: an emote the viewer's switches hide is not there
fn shows(e: &&Emote) -> bool {
  !e.hidden()
}

// `name0` read as the name it overlays (the emote law): only tried when nothing answers the word as written
pub fn overlay_base(word: &str) -> Option<&str> {
  word.strip_suffix('0').filter(|b| !b.is_empty())
}

pub(crate) const MAX_SET: usize = 5000;
const MAX_NAME: usize = 100;

pub(crate) fn valid_name(n: &str) -> bool {
  !n.is_empty() && n.len() <= MAX_NAME && !n.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[derive(Default)]
struct Scope {
  sets: HashMap<Provider, Set>,
}

impl Scope {
  // the three third-party sets in `order`, then twitch's own, then kick's (the same walk as `provided`)
  fn get(&self, order: &[Provider; 3], word: &str) -> Option<&Emote> {
    order.iter().chain(&LAST).find_map(|p| self.sets.get(p)?.get(word).filter(shows))
  }

  // every name of every set, in the walk's order (the case setting's index is built from it)
  fn names(&self, order: &[Provider; 3]) -> impl Iterator<Item = (&str, u8)> {
    let sets = order.iter().chain(&LAST).filter_map(|p| self.sets.get(p));
    sets.flat_map(|s| s.iter().filter(|e| shows(&e.1)).map(|(k, _)| (&**k, 0)))
  }

  // every emote of every set: a name two sets hold comes twice (the law names the winner, emotes/draft.rs)
  fn all(&self) -> impl Iterator<Item = (&str, Provider, &Emote)> {
    self.sets.iter().flat_map(|(p, s)| s.iter().filter(|e| shows(&e.1)).map(move |(k, v)| (&**k, *p, v)))
  }

  // every emote once, the provider that wins a shared name first
  fn entries(&self, order: &[Provider; 3]) -> Vec<(&str, &Emote)> {
    self.provided(order).map(|(k, _, v)| (k, v)).collect()
  }

  fn provided(&self, order: &[Provider; 3]) -> impl Iterator<Item = (&str, Provider, &Emote)> {
    let mut seen = std::collections::HashSet::new();
    let order = order.iter().chain(&LAST);
    order
      .filter_map(|p| Some((*p, self.sets.get(p)?)))
      .flat_map(|(p, s)| s.iter().map(move |(k, v)| (&**k, p, v)))
      .filter(move |(k, _, v)| shows(v) && seen.insert(*k))
  }
}

// which provider wins a name two of them define (emote rule 3). a channel's sets: ffz, 7tv, bttv. the
// globals: 7tv, bttv, ffz. twitch's own set, then kick's, always last. only ever among these sets:
// heatsync inventory emotes never come through here
const CHANNEL_ORDER: [Provider; 3] = [Provider::Ffz, Provider::SevenTv, Provider::Bttv];
const GLOBAL_ORDER: [Provider; 3] = [Provider::SevenTv, Provider::Bttv, Provider::Ffz];

#[derive(Default)]
struct Names {
  global: Scope,
  channels: HashMap<Box<str>, Scope>,
  // each joined kick channel's set, by slug. a room draws on one through `route_kick`
  kick: HashMap<Box<str>, Set>,
  // each streamer's own heatsync emotes (the site's owner route), whatever provider a picture came from.
  // heatsync's, so the heatsync emotes switch gates them where they are read. a room draws on its
  // platforms' through `route_owner`
  owners: HashMap<Leg, Set>,
  // the channels each room (a tab's chat key) is
  legs: HashMap<Box<str>, Vec<Leg>>,
  // a kick or youtube channel's own 7tv and bttv emotes, by channel (heatsync's read of them). a line reads
  // its own platform's channel only: a kick line in a twitch + kick tab never draws the twitch channel's
  third: HashMap<Leg, Scope>,
  // heatsync's flags on each twitch channel's third-party emotes: put on its sets as they come, and kept for the
  // ones still to come (a provider that answers late, a live 7tv add)
  flags: HashMap<Box<str>, providers::Flags>,
  // the same for the global 7tv / bttv / ffz sets, off heatsync's catalog: None until it has answered
  global_flags: Option<providers::Flags>,
}

// every name the case setting's index is built from, and the index. the names are only reached through
// `DerefMut`, which drops the index: a set edited in place, replaced, routed or dropped can never leave a stale
// index behind, whatever function does it (the live 7tv patch included)
#[derive(Default)]
struct Held {
  data: Names,
  // built when a word first asks, dropped by any mutable reach into `data` and when the setting goes off
  folds: RefCell<Folds>,
}

impl std::ops::Deref for Held {
  type Target = Names;
  fn deref(&self) -> &Names {
    &self.data
  }
}

impl std::ops::DerefMut for Held {
  fn deref_mut(&mut self) -> &mut Names {
    *self.folds.get_mut() = Folds::default();
    &mut self.data
  }
}

#[derive(Default)]
pub struct Emotes {
  names: Held,
  // twitch emotes you may send anywhere (your subs'), as heatsync reads them off your twitch account.
  // yours only: tab, the picker, the box and your own lines, never someone else's line
  subs: Set,
  // the two lists `subs` is made of: heatsync's answer for your account, and twitch's own for the twitch login
  // chat runs on (its emote sets, read with no account at all). heatsync's copy of a name wins
  subs_heatsync: Set,
  subs_twitch: Set,
  // twitch FOLLOWER emotes: yours to use in one room (the streamer's) and only there. one set per room, by the
  // tab's channel; never in `subs`, so no other room offers, draws or ships them. `asked` = when each room was
  // last asked for and whether an answer came
  followers: HashMap<Box<str>, Set>,
  follower_asked: HashMap<Box<str>, (i64, bool)>,
  // the rooms of the streamers a went-live row's title reads when no tab is theirs (title.rs)
  pub titles: title::Rooms,
}

// a held answer is as fresh as the server keeps it; a room that has not answered is asked again after a pause
const FOLLOWER_FRESH_MS: i64 = 5 * 60 * 1000;
const FOLLOWER_RETRY_MS: i64 = 60 * 1000;
const FOLLOWER_ROOMS_MAX: usize = 200;

#[derive(Default)]
struct Folds {
  global: Option<Rc<fold::Fold>>,
  rooms: HashMap<(Box<str>, Platform, bool), Rc<fold::Fold>>,
}

impl Emotes {
  pub fn set(&mut self, channel: Option<&str>, p: Provider, mut set: Set) {
    let n = &mut *self.names;
    let scope = match channel {
      Some(c) => {
        if let Some(f) = n.flags.get(c) {
          providers::stamp(p, &mut set, f);
        }
        n.channels.entry(c.into()).or_default()
      }
      None => {
        if let Some(f) = &n.global_flags {
          providers::stamp(p, &mut set, f);
        }
        &mut n.global
      }
    };
    scope.sets.insert(p, set);
  }

  // heatsync's flags on a twitch channel's third-party emotes: on the sets it has, and on the ones to come. it
  // is also what releases them: a set held for want of it (`hold`) is drawn from here, minus what it flags
  pub fn stamp(&mut self, channel: &str, flags: providers::Flags) {
    let n = &mut *self.names;
    if let Some(scope) = n.channels.get_mut(channel) {
      for (p, set) in &mut scope.sets {
        for e in set.values_mut() {
          e.cw &= !UNREAD;
        }
        providers::stamp(*p, set, &flags);
      }
    }
    n.flags.insert(channel.into(), flags);
  }

  // the same for the global sets (`stamp`'s twin, off heatsync's catalog): a global a provider sent before this
  // is held until it, and released by it
  pub fn stamp_global(&mut self, flags: providers::Flags) {
    let n = &mut *self.names;
    for (p, set) in &mut n.global.sets {
      for e in set.values_mut() {
        e.cw &= !UNREAD;
      }
      providers::stamp(*p, set, &flags);
    }
    n.global_flags = Some(flags);
  }

  // a provider's answer for a room (or, with no room, for everyone) as the net hands it over: `set`, except that
  // until heatsync has said what is flagged there (`stamp`, `stamp_global`) its emotes are words, not pictures.
  // the provider's own answer says nothing of the scan, and nothing drawn beats unfiltered
  pub fn arrived(&mut self, channel: Option<&str>, p: Provider, mut set: Set) {
    let known = match channel {
      Some(c) => self.names.flags.contains_key(c),
      None => self.names.global_flags.is_some(),
    };
    if !known {
      hold(p, &mut set);
    }
    self.set(channel, p, set);
  }

  pub fn drop_channel(&mut self, channel: &str) {
    self.names.channels.remove(channel);
    self.names.flags.remove(channel);
  }

  pub fn set_kick(&mut self, slug: &str, set: Set) {
    self.names.kick.insert(slug.into(), set);
  }

  pub fn drop_kick(&mut self, slug: &str) {
    self.names.kick.remove(slug);
  }

  // which kick channel each room (a tab's chat key) draws on, rebuilt whole from the tabs, so a closed or
  // edited tab can't leave a stale set behind. a room two tabs share takes the kick channel either names
  pub fn route_kick<'a>(&mut self, rooms: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let n = &mut *self.names;
    for s in n.channels.values_mut() {
      s.sets.remove(&Provider::Kick);
    }
    for (room, slug) in rooms {
      if let Some(set) = n.kick.get(slug) {
        n.channels.entry(room.into()).or_default().sets.entry(Provider::Kick).or_insert_with(|| set.clone());
      }
    }
    n.channels.retain(|_, s| !s.sets.is_empty());
  }

  // which channels each room is, rebuilt whole from the tabs like `route_kick`: a closed tab's sets go with
  // it. answers (the channels new to the route, the ones that left it): what to ask for, what to stop
  pub fn route_owner<'a>(&mut self, rooms: impl IntoIterator<Item = (&'a str, &'a [Leg])>) -> (Vec<Leg>, Vec<Leg>) {
    let old: Vec<Leg> = std::mem::take(&mut self.names.legs).into_values().flatten().collect();
    for (room, legs) in rooms {
      let seat = self.names.legs.entry(room.into()).or_default();
      for l in legs {
        if !seat.contains(l) {
          seat.push(l.clone());
        }
      }
    }
    let mut new: Vec<Leg> = Vec::new();
    for l in self.names.legs.values().flatten() {
      if !old.contains(l) && !new.contains(l) {
        new.push(l.clone());
      }
    }
    let mut gone: Vec<Leg> = Vec::new();
    for l in old {
      if !self.routed(&l) && !gone.contains(&l) {
        gone.push(l);
      }
    }
    let n = &mut *self.names;
    let legs = &n.legs;
    n.owners.retain(|l, _| legs.values().flatten().any(|x| x == l));
    n.third.retain(|l, _| legs.values().flatten().any(|x| x == l));
    (new, gone)
  }

  // the room (a tab's chat key) a channel is, if any tab is it: a went-live row of that streamer reads its title there
  pub fn room_of(&self, leg: &Leg) -> Option<&str> {
    self.names.legs.iter().find(|(_, legs)| legs.contains(leg)).map(|(room, _)| &**room)
  }

  fn routed(&self, leg: &Leg) -> bool {
    self.names.legs.values().flatten().any(|l| l == leg)
  }

  // the channels in some tab that a heatsync account's key names (`kick:<name>`, `yt:<handle>`, `ytc:<id>`
  // as the server spells them: lowercase, no `@`). an older kick account `some_name` lives at the address
  // `some-name`, and a tab holds the address: a match only re-reads, and the server says whose it is
  pub fn legs_named(&self, p: Platform, name: &str) -> Vec<Leg> {
    let at = |l: &str| p == Platform::Kick && l.contains('-') && l.replace('-', "_").eq_ignore_ascii_case(name);
    let is = |l: &&Leg| l.0 == p && (l.1.trim_start_matches('@').eq_ignore_ascii_case(name) || at(&l.1));
    let mut out: Vec<Leg> = Vec::new();
    for l in self.names.legs.values().flatten().filter(is) {
      if !out.contains(l) {
        out.push(l.clone());
      }
    }
    out
  }

  // false = no tab is this channel any more: the answer is nobody's
  pub fn set_owner(&mut self, leg: Leg, set: Set) -> bool {
    let on = self.routed(&leg);
    if on {
      self.names.owners.insert(leg, set);
    }
    on
  }

  // a kick or youtube channel's third-party sets: each provider given replaces that provider's last answer
  // whole, an empty one included (an emote the channel dropped goes); one not given keeps what it had.
  // false = no tab is this channel any more
  pub fn set_leg(&mut self, leg: Leg, sets: Vec<(Provider, Set)>) -> bool {
    let on = leg.0 != Platform::Twitch && self.routed(&leg);
    if on {
      self.names.third.entry(leg).or_default().sets.extend(sets);
    }
    on
  }

  // the kick and youtube channels whose third-party sets have been read: nothing pushes a change to those,
  // so a reconnect reads them again
  pub fn legs_read(&self) -> Vec<Leg> {
    self.names.third.keys().cloned().collect()
  }

  // the channels whose streamer's set has been read: what a reconnect reads again (one still being asked
  // for the first time is already in flight)
  pub fn owners_read(&self) -> Vec<Leg> {
    self.names.owners.keys().cloned().collect()
  }

  // the streamer's own emote of a name on one platform's lines: the room's first answer (the law's read
  // and send order), and only that platform's streamer's
  pub fn owner_on(&self, room: &str, p: Platform, word: &str) -> Option<&Emote> {
    let mut legs = self.names.legs.get(room)?.iter().filter(|l| l.0 == p);
    legs.find_map(|l| self.names.owners.get(l)?.get(word).filter(shows))
  }

  // the room's emote read with the case setting (the law's fold: the spelling that sorts first, the streamer's
  // own heatsync emote of a spelling before the channel's). true = it is the streamer's own
  pub fn room_fold(&self, room: &str, p: Platform, word: &str, owners: bool) -> Option<(&Emote, bool)> {
    let idx = {
      let mut f = self.names.folds.borrow_mut();
      let key = (Box::<str>::from(room), p, owners);
      f.rooms
        .entry(key)
        .or_insert_with(|| {
          let legs = self.names.legs.get(room).into_iter().flatten().filter(|l| l.0 == p && owners);
          let own = legs.filter_map(|l| self.names.owners.get(l)).flat_map(|s| s.iter().filter(|e| shows(&e.1)));
          let rest = self.sets_on(room, p).flat_map(|(_, s)| s.iter().filter(|e| shows(&e.1)));
          let (own, rest) = (own.map(|(k, _)| (&**k, 1)), rest.map(|(k, _)| (&**k, 0)));
          Rc::new(fold::Fold::build(own.chain(rest)))
        })
        .clone()
    };
    let (name, own) = idx.get(&word.to_lowercase()).first()?;
    if *own == 1 {
      self.owner_on(room, p, name).map(|e| (e, true))
    } else {
      self.channel_on(room, p, name).map(|e| (e, false))
    }
  }

  // the case setting went off: the indexes go, and are built again only if it comes back
  pub fn drop_fold(&mut self) {
    *self.names.folds.get_mut() = Folds::default();
  }

  // every emote of a room's streamer on one platform
  pub fn owner_all(&self, room: &str, p: Platform) -> Vec<(&str, &Emote)> {
    let legs = self.names.legs.get(room).into_iter().flatten().filter(|l| l.0 == p);
    let sets = legs.filter_map(|l| self.names.owners.get(l));
    sets.flat_map(|s| s.iter().filter(|e| shows(&e.1)).map(|(k, v)| (&**k, v))).collect()
  }

  // `text` as kick's wire wants it: a word that is one of `slug`'s kick emotes becomes its
  // `[emote:<id>:<name>]` token, or kick shows the bare word to everyone. a word the line already answered
  // as another emote (`other`) stays bare, so it keeps its one meaning. a message the tokens push past
  // kick's limit goes as words: delivered without images beats rejected
  pub fn kickify(&self, slug: &str, text: &str, other: impl Fn(&str) -> bool) -> String {
    const KICK_MAX: usize = 500;
    let Some(set) = self.names.kick.get(slug) else { return text.to_owned() };
    let out: Vec<String> = text
      .split(' ')
      .map(|w| match set.get(w).filter(|_| !other(w)).and_then(|e| kick_id(&e.url)) {
        Some(id) => format!("[emote:{id}:{w}]"),
        None => w.to_owned(),
      })
      .collect();
    let out = out.join(" ");
    if out.chars().count() > KICK_MAX && text.chars().count() <= KICK_MAX { text.to_owned() } else { out }
  }

  // within a scope, the provider order decides. callers check the channel before globals
  #[cfg(test)]
  pub fn channel(&self, channel: &str, word: &str) -> Option<&Emote> {
    self.names.channels.get(channel)?.get(&CHANNEL_ORDER, word)
  }

  // a room's sets as one platform's lines walk them (the law's "a line has a room", one room per platform):
  // a twitch line its channel's ffz, 7tv, bttv, then twitch's own; a kick or youtube line that channel's own
  // third-party sets, a kick line then kick's. never another platform's channel in the same tab
  fn sets_on<'a>(&'a self, room: &str, p: Platform) -> impl Iterator<Item = (Provider, &'a Set)> + 'a {
    let own = self.names.channels.get(room).map(|s| &s.sets);
    let twitch = own.filter(|_| p == Platform::Twitch).into_iter();
    let twitch = twitch.flat_map(|s| TWITCH_ROOM.iter().filter_map(move |q| Some((*q, s.get(q)?))));
    let legs = self.names.legs.get(room).into_iter().flatten().filter(move |l| l.0 == p);
    let third = legs.filter_map(|l| self.names.third.get(l));
    let third = third.flat_map(|s| CHANNEL_ORDER.iter().filter_map(move |q| Some((*q, s.sets.get(q)?))));
    let kick = own.filter(|_| p == Platform::Kick).and_then(|s| Some((Provider::Kick, s.get(&Provider::Kick)?)));
    twitch.chain(third).chain(kick)
  }

  // the room's emote of a name on one platform's lines
  pub fn channel_on(&self, room: &str, p: Platform, word: &str) -> Option<&Emote> {
    self.sets_on(room, p).find_map(|(_, s)| s.get(word).filter(shows))
  }

  // every emote a room holds for one platform's lines, each provider's copy of a shared name included
  pub fn channel_all(&self, room: &str, p: Platform) -> Vec<(&str, Provider, &Emote)> {
    let all = self.sets_on(room, p).flat_map(|(q, s)| s.iter().map(move |(k, v)| (&**k, q, v)));
    all.filter(|e| shows(&e.2)).collect()
  }

  pub fn global_all(&self) -> Vec<(&str, Provider, &Emote)> {
    self.names.global.all().collect()
  }

  // what heatsync flags the emote at `url` as in this room or the globals (0 = nothing known): a pick is a url alone
  pub fn url_cw(&self, room: &str, url: &str) -> crate::heatsync::content::Cw {
    let Some(id) = providers::emote_id(url) else { return 0 };
    let n = &*self.names;
    let known = n.flags.get(room).into_iter().chain(n.global_flags.as_ref());
    known.flat_map(HashMap::values).filter_map(|m| m.get(id)).fold(0, |a, b| a | b)
  }

  pub fn global(&self, word: &str) -> Option<&Emote> {
    self.names.global.get(&GLOBAL_ORDER, word)
  }

  pub fn global_fold(&self, word: &str) -> Option<&Emote> {
    let idx = self
      .names
      .folds
      .borrow_mut()
      .global
      .get_or_insert_with(|| Rc::new(fold::Fold::build(self.names.global.names(&GLOBAL_ORDER))))
      .clone();
    let (name, _) = idx.get(&word.to_lowercase()).first()?;
    self.global(name)
  }

  pub fn set_subs(&mut self, subs: Set) {
    self.subs_heatsync = subs;
    self.merge_subs();
  }

  // twitch's own list for the login chat runs on (empty: signed out of twitch)
  pub fn set_twitch_subs(&mut self, subs: Set) {
    self.subs_twitch = subs;
    self.merge_subs();
  }

  fn merge_subs(&mut self) {
    let mut all = self.subs_twitch.clone();
    all.extend(self.subs_heatsync.iter().map(|(k, e)| (k.clone(), e.clone())));
    self.subs = all;
  }

  // your twitch emote of a word in this room: your subs' anywhere, then this room's follower emotes
  pub fn sub(&self, room: &str, word: &str) -> Option<&Emote> {
    self.subs.get(word).or_else(|| self.followers.get(room)?.get(word))
  }

  // this word is a follower emote here: held for the room and not one of your subs'
  pub fn is_follower(&self, room: &str, word: &str) -> bool {
    !self.subs.contains_key(word) && self.followers.get(room).is_some_and(|f| f.contains_key(word))
  }

  pub fn sub_entries(&self, room: &str) -> Vec<(&str, &Emote)> {
    let mut v: Vec<_> = self.subs.iter().map(|(k, e)| (&**k, e)).collect();
    if let Some(f) = self.followers.get(room) {
      v.extend(f.iter().filter(|(k, _)| !self.subs.contains_key(*k)).map(|(k, e)| (&**k, e)));
    }
    v.sort_by_cached_key(|e| e.0.to_lowercase());
    v
  }

  // a room's follower emotes arrived (empty: it holds none)
  pub fn set_followers(&mut self, room: &str, set: Set) {
    if set.is_empty() {
      self.followers.remove(room);
    } else {
      self.followers.insert(room.into(), set);
    }
    if let Some(a) = self.follower_asked.get_mut(room) {
      a.1 = true;
    }
  }

  // whether this room should be asked now, and if so it is marked asked: one ask per room per freshness window
  pub fn follower_due(&mut self, room: &str, now: i64) -> bool {
    let due = match self.follower_asked.get(room) {
      None => true,
      Some(&(at, answered)) => now - at >= if answered { FOLLOWER_FRESH_MS } else { FOLLOWER_RETRY_MS },
    };
    if due {
      if self.follower_asked.len() >= FOLLOWER_ROOMS_MAX && !self.follower_asked.contains_key(room) {
        self.follower_asked.clear();
        self.followers.clear();
      }
      self.follower_asked.insert(room.into(), (now, false));
    }
    due
  }

  // another account, or none: nothing of the last one's follower emotes stays
  pub fn forget_followers(&mut self) {
    self.followers.clear();
    self.follower_asked.clear();
  }

  pub fn twitch_global(&self, word: &str) -> Option<&Emote> {
    self.names.global.sets.get(&Provider::Twitch)?.get(word)
  }

  // every emote of a room on one platform's lines, once: the set that wins a shared name first
  pub fn channel_entries(&self, room: &str, p: Platform) -> Vec<(&str, &Emote)> {
    let mut seen = std::collections::HashSet::new();
    let all = self.sets_on(room, p).flat_map(|(_, s)| s.iter().map(|(k, v)| (&**k, v)));
    all.filter(|(k, v)| shows(v) && seen.insert(*k)).collect()
  }

  pub fn global_entries(&self) -> Vec<(&str, &Emote)> {
    self.names.global.entries(&GLOBAL_ORDER)
  }
}

pub fn kick_url(id: u64) -> String {
  format!("https://files.kick.com/emotes/{id}/fullsize")
}

fn kick_id(url: &str) -> Option<u64> {
  url.strip_prefix("https://files.kick.com/emotes/")?.strip_suffix("/fullsize")?.parse().ok()
}

pub fn twitch_url(id: &str) -> String {
  format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/1.0")
}

#[cfg(test)]
mod tests {
  use super::*;

  fn e(url: &str) -> Emote {
    Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 }
  }

  // twitch's own list for the chat login and heatsync's for the account are both yours; the account's copy of a
  // name wins, and signing out of the account keeps what twitch said
  #[test]
  fn your_sub_emotes_are_the_accounts_and_twitchs_together() {
    let mut em = Emotes::default();
    em.set_twitch_subs([("kr_exBird".into(), e("tw")), ("Both".into(), e("tw2"))].into());
    em.set_subs([("Both".into(), e("hs")), ("HsOnly".into(), e("hs2"))].into());
    assert!(em.sub("r", "kr_exBird").is_some() && em.sub("r", "HsOnly").is_some());
    assert_eq!(em.sub("r", "Both").map(|x| x.url.clone()), Some(e("hs").url));
    em.set_subs(Default::default());
    assert!(em.sub("r", "kr_exBird").is_some() && em.sub("r", "HsOnly").is_none());
    em.set_twitch_subs(Default::default());
    assert!(em.sub("r", "kr_exBird").is_none());
  }

  // a follower emote is yours in its own room only: never another room's, never your subs'
  #[test]
  fn follower_emotes_are_one_rooms() {
    let mut em = Emotes::default();
    em.set_subs([("SubHey".into(), e("sub"))].into());
    em.set_followers("a", [("ChanHey".into(), e("fol")), ("SubHey".into(), e("fol-sub"))].into());
    assert_eq!(&*em.sub("a", "ChanHey").unwrap().url, "fol");
    assert!(em.sub("b", "ChanHey").is_none(), "another room draws, offers and ships it as text");
    assert_eq!(&*em.sub("a", "SubHey").unwrap().url, "sub", "your sub emote keeps its name");
    assert_eq!(em.sub_entries("a").len(), 2);
    assert_eq!(em.sub_entries("b").len(), 1);
    em.forget_followers();
    assert!(em.sub("a", "ChanHey").is_none());
  }

  #[test]
  fn a_room_is_asked_once_per_window_and_again_after_a_silence() {
    let mut em = Emotes::default();
    assert!(em.follower_due("a", 0));
    assert!(!em.follower_due("a", 1_000), "asked and waiting");
    assert!(em.follower_due("a", 61_000), "no answer: asked again after a pause");
    em.set_followers("a", Set::new());
    assert!(!em.follower_due("a", 120_000), "answered: held fresh");
    assert!(em.follower_due("a", 61_000 + 5 * 60 * 1000));
  }

  #[test]
  fn channel_beats_global_and_priority_holds() {
    let mut em = Emotes::default();
    em.set(None, Provider::Bttv, [("LUL".into(), e("g-bttv"))].into());
    em.set(Some("c"), Provider::SevenTv, [("LUL".into(), e("c-7tv"))].into());
    em.set(Some("c"), Provider::Ffz, [("LUL".into(), e("c-ffz"))].into());
    let find = |c, w| em.channel(c, w).or_else(|| em.global(w));
    assert_eq!(&*find("c", "LUL").unwrap().url, "c-ffz");
    assert_eq!(&*find("other", "LUL").unwrap().url, "g-bttv");
    assert!(find("c", "lul").is_none());
  }

  // rule 3: a channel walks ffz, 7tv, bttv; the globals walk 7tv, bttv, ffz, twitch. the two orders differ
  // on purpose, so the same three-way collision gives a different picture in each scope
  #[test]
  fn channel_walks_ffz_7tv_bttv_and_globals_walk_7tv_bttv_ffz_twitch() {
    let mut em = Emotes::default();
    for (p, tag) in [(Provider::SevenTv, "7tv"), (Provider::Bttv, "bttv"), (Provider::Ffz, "ffz")] {
      em.set(Some("c"), p, [("Same".into(), e(&format!("c-{tag}")))].into());
      em.set(None, p, [("Same".into(), e(&format!("g-{tag}")))].into());
    }
    em.set(None, Provider::Twitch, [("Same".into(), e("g-twitch")), ("Only".into(), e("g-twitch-only"))].into());
    assert_eq!(&*em.channel("c", "Same").unwrap().url, "c-ffz");
    assert_eq!(&*em.global("Same").unwrap().url, "g-7tv");
    assert_eq!(&*em.global("Only").unwrap().url, "g-twitch-only", "twitch last, but reached");
    let mut em = Emotes::default();
    em.set(None, Provider::Ffz, [("G".into(), e("g-ffz"))].into());
    em.set(None, Provider::Bttv, [("G".into(), e("g-bttv"))].into());
    assert_eq!(&*em.global("G").unwrap().url, "g-bttv", "bttv before ffz");
    assert_eq!(&*em.global_entries()[0].1.url, "g-bttv");
    em.set(None, Provider::SevenTv, [("G".into(), e("g-7tv"))].into());
    assert_eq!(&*em.global_entries()[0].1.url, "g-7tv");
    assert_eq!(em.global_all().len(), 3, "every provider's copy is kept: the law names the winner for tab");
  }

  #[test]
  fn kick_comes_after_every_twitch_side_set_and_follows_the_tabs() {
    let mut em = Emotes::default();
    em.set(Some("c"), Provider::SevenTv, [("Clap".into(), e("c-7tv"))].into());
    em.set_kick("k", [("Clap".into(), e(&kick_url(1))), ("peepoDJ".into(), e(&kick_url(37245)))].into());
    assert!(em.channel("c", "peepoDJ").is_none(), "not routed yet");
    em.route_kick([("c", "k")]);
    assert_eq!(&*em.channel("c", "Clap").unwrap().url, "c-7tv", "the twitch channel's own name wins");
    assert_eq!(&*em.channel("c", "peepoDJ").unwrap().url, &kick_url(37245));
    assert!(
      em.channel_on("c", Platform::Twitch, "peepoDJ").is_none(),
      "a twitch line never reads the tab's kick channel"
    );
    assert_eq!(&*em.channel_on("c", Platform::Kick, "peepoDJ").unwrap().url, &kick_url(37245), "a kick line does");
    assert_eq!(
      &*em.channel_on("c", Platform::Kick, "Clap").unwrap().url,
      &kick_url(1),
      "and never the twitch channel's 7tv"
    );
    assert_eq!(&*em.channel_on("c", Platform::Twitch, "Clap").unwrap().url, "c-7tv");
    // a kick-only room has no twitch sets of its own
    em.route_kick([("c", "k"), ("kickonly", "k")]);
    assert!(em.channel("kickonly", "peepoDJ").is_some());
    // the tab closed or lost its kick leg: rerouted without it, nothing stays behind
    em.route_kick([]);
    assert!(em.channel("c", "peepoDJ").is_none());
    assert!(em.channel("c", "Clap").is_some(), "the twitch sets stay");
    assert!(!em.names.channels.contains_key("kickonly"));
    em.drop_kick("k");
    em.route_kick([("c", "k")]);
    assert!(em.channel("c", "peepoDJ").is_none(), "a left kick channel routes nothing");
  }

  // one room per platform (the emote law): a tab on twitch + kick + youtube holds three channels, and a
  // line reads its own. a kick or youtube channel's 7tv and bttv emotes are its own, read through heatsync
  #[test]
  fn a_line_reads_its_own_platforms_channel_and_never_the_tabs_other_ones() {
    let leg = |p, k: &str| -> Leg { (p, k.into()) };
    let (kick, yt) = (leg(Platform::Kick, "k"), leg(Platform::Youtube, "UCaaaaaaaaaaaaaaaaaaaaaa"));
    let mut em = Emotes::default();
    em.set(Some("c"), Provider::SevenTv, [("Clap".into(), e("tw-7tv")), ("TwOnly".into(), e("tw-only"))].into());
    assert!(!em.set_leg(kick.clone(), vec![(Provider::SevenTv, Set::new())]), "no tab is that channel yet");
    let legs = [leg(Platform::Twitch, "c"), kick.clone(), yt.clone()];
    em.route_owner([("c", &legs[..])]);
    assert!(!em.set_leg(leg(Platform::Twitch, "c"), vec![]), "a twitch channel's sets come from the providers");
    em.set_kick("k", [("Clap".into(), e(&kick_url(1))), ("peepoDJ".into(), e(&kick_url(2)))].into());
    em.route_kick([("c", "k")]);
    // before the kick channel's own answer: kick's emotes only, never the twitch channel's 7tv
    assert_eq!(&*em.channel_on("c", Platform::Kick, "Clap").unwrap().url, &kick_url(1));
    assert!(em.channel_on("c", Platform::Kick, "TwOnly").is_none());
    assert!(em.channel_on("c", Platform::Youtube, "Clap").is_none(), "a youtube line reads no other channel's");
    let seven = |id: &str| (Provider::SevenTv, Set::from([("Clap".into(), e(id)), ("KickOnly".into(), e("k-only"))]));
    assert!(em.set_leg(kick.clone(), vec![seven("k-7tv")]));
    assert!(em.set_leg(yt.clone(), vec![seven("y-7tv"), (Provider::Bttv, [("Clap".into(), e("y-bttv"))].into())]));
    assert_eq!(&*em.channel_on("c", Platform::Kick, "Clap").unwrap().url, "k-7tv", "its 7tv leads kick's own");
    assert_eq!(&*em.channel_on("c", Platform::Kick, "peepoDJ").unwrap().url, &kick_url(2), "kick's own still answer");
    assert_eq!(&*em.channel_on("c", Platform::Youtube, "Clap").unwrap().url, "y-7tv", "7tv before bttv");
    assert_eq!(&*em.channel_on("c", Platform::Twitch, "Clap").unwrap().url, "tw-7tv");
    assert!(em.channel_on("c", Platform::Twitch, "KickOnly").is_none(), "a twitch line never reads the kick channel's");
    // tab, the picker and the chips ask the same room: one platform's names, a shared name once
    let names = |p| -> Vec<&str> {
      let mut v: Vec<&str> = em.channel_entries("c", p).into_iter().map(|x| x.0).collect();
      v.sort_unstable();
      v
    };
    assert_eq!(names(Platform::Twitch), ["Clap", "TwOnly"]);
    assert_eq!(names(Platform::Kick), ["Clap", "KickOnly", "peepoDJ"]);
    assert_eq!(names(Platform::Youtube), ["Clap", "KickOnly"]);
    assert_eq!(em.channel_all("c", Platform::Youtube).len(), 3, "every provider's copy of a name is kept");
    let mut read = em.legs_read();
    read.sort_by_key(|l| l.0.name());
    assert_eq!(read, [kick.clone(), yt.clone()]);
    // a provider's answer replaces its last one whole (an emote the channel dropped goes); one not in the
    // answer keeps what it had (heatsync could not reach it: a copy, or nothing, came instead)
    assert!(em.set_leg(yt.clone(), vec![(Provider::Bttv, Set::new())]));
    assert_eq!(&*em.channel_on("c", Platform::Youtube, "Clap").unwrap().url, "y-7tv");
    assert_eq!(em.channel_all("c", Platform::Youtube).len(), 2, "bttv's copy of the name went");
    assert!(em.set_leg(kick.clone(), vec![(Provider::SevenTv, Set::new())]));
    assert_eq!(&*em.channel_on("c", Platform::Kick, "Clap").unwrap().url, &kick_url(1));
    // the tab lost its youtube leg: its sets go with it
    em.route_owner([("c", &legs[..2])]);
    assert!(em.channel_on("c", Platform::Youtube, "Clap").is_none() && em.legs_read() == [kick]);
  }

  // the streamer's own heatsync emotes: asked for once per channel, read by its own platform's lines only,
  // kick: an older account some_name lives at the address some-name, and a tab holds the address
  #[test]
  fn a_kick_account_named_with_an_underscore_names_its_dashed_address() {
    let leg = |p, k: &str| -> Leg { (p, k.into()) };
    let (dash, plain, tw) =
      (leg(Platform::Kick, "Some-Name"), leg(Platform::Kick, "somename"), leg(Platform::Twitch, "some-name"));
    let mut em = Emotes::default();
    let all = [dash.clone(), plain.clone(), tw.clone()];
    em.route_owner([("t", &all[..])]);
    assert_eq!(em.legs_named(Platform::Kick, "some_name"), vec![dash.clone()]);
    assert_eq!(em.legs_named(Platform::Kick, "some-name"), vec![dash], "the address itself still names it");
    assert_eq!(em.legs_named(Platform::Kick, "somename"), vec![plain]);
    assert!(em.legs_named(Platform::Twitch, "some_name").is_empty(), "only kick writes an address this way");
    assert!(em.legs_named(Platform::Youtube, "some_name").is_empty());
  }

  // and gone with the last tab that is the channel
  #[test]
  fn a_streamers_set_is_its_platforms_and_follows_the_tabs() {
    let leg = |p, k: &str| -> Leg { (p, k.into()) };
    let (tw, kick) = (leg(Platform::Twitch, "ni_ex"), leg(Platform::Kick, "ni_ex"));
    let mut em = Emotes::default();
    assert!(!em.set_owner(tw.clone(), [("Hi".into(), e("early"))].into()), "no tab is the channel: nobody's");
    let both = [tw.clone(), kick.clone()];
    assert_eq!(em.route_owner([("ni_ex", &both[..])]), (both.to_vec(), vec![]));
    assert_eq!(em.route_owner([("ni_ex", &both[..]), ("other", &both[..1])]), (vec![], vec![]), "asked once");
    assert!(em.set_owner(tw.clone(), [("Hi".into(), e("tw"))].into()));
    assert!(em.set_owner(kick.clone(), [("Hi".into(), e("kick")), ("Yo".into(), e("yo"))].into()));
    assert_eq!(&*em.owner_on("ni_ex", Platform::Twitch, "Hi").unwrap().url, "tw");
    assert_eq!(&*em.owner_on("ni_ex", Platform::Kick, "Hi").unwrap().url, "kick");
    assert!(em.owner_on("ni_ex", Platform::Twitch, "Yo").is_none(), "the kick streamer's emote, a twitch line");
    assert!(em.owner_on("ni_ex", Platform::Youtube, "Hi").is_none());
    assert!(em.owner_on("ni_ex", Platform::Twitch, "hi").is_none(), "case is exact");
    assert_eq!(&*em.owner_on("other", Platform::Twitch, "Hi").unwrap().url, "tw", "two tabs, one channel");
    assert_eq!(em.owner_all("ni_ex", Platform::Kick).len(), 2);
    assert_eq!(em.legs_named(Platform::Kick, "Ni_ex"), vec![kick.clone()], "once, whatever tabs hold it");
    assert_eq!(em.legs_named(Platform::Twitch, "ni_ex"), vec![tw.clone()]);
    assert!(em.legs_named(Platform::Youtube, "ni_ex").is_empty());
    // the kick leg came off the tab: its set goes, the twitch one stays
    assert_eq!(em.route_owner([("ni_ex", &both[..1])]), (vec![], vec![kick.clone()]));
    assert!(em.owner_on("ni_ex", Platform::Kick, "Hi").is_none() && !em.names.owners.contains_key(&kick));
    assert_eq!(&*em.owner_on("ni_ex", Platform::Twitch, "Hi").unwrap().url, "tw");
    assert_eq!(em.route_owner([]), (vec![], vec![tw.clone()]));
    assert!(em.names.owners.is_empty());
  }

  #[test]
  fn kickify_tokens_kick_emotes_only_and_never_overflows() {
    let mut em = Emotes::default();
    em.set_kick("k", [("peepoDJ".into(), e(&kick_url(37245))), ("odd".into(), e("https://cdn.7tv.app/x"))].into());
    let no = |_: &str| false;
    assert_eq!(em.kickify("k", "peepoDJ turn  it up odd", no), "[emote:37245:peepoDJ] turn  it up odd");
    assert_eq!(em.kickify("other", "peepoDJ", no), "peepoDJ", "another channel's emotes stay words");
    assert_eq!(em.kickify("k", "peepodj [emote:1:x]", no), "peepodj [emote:1:x]");
    assert_eq!(em.kickify("k", "peepoDJ hi", |w| w == "peepoDJ"), "peepoDJ hi", "a word that means another emote");
    let long = "peepoDJ ".repeat(60);
    assert_eq!(em.kickify("k", &long, no), long, "500 chars of words beat a rejected send");
  }

  #[test]
  fn ffz_wins_a_shared_name_in_a_channel_then_7tv_then_bttv_in_every_view() {
    let mut em = Emotes::default();
    em.set(Some("c"), Provider::SevenTv, [("Same".into(), e("c-7tv"))].into());
    em.set(Some("c"), Provider::Bttv, [("Same".into(), e("c-bttv"))].into());
    assert_eq!(&*em.channel("c", "Same").unwrap().url, "c-7tv", "7tv before bttv");
    em.set(Some("c"), Provider::Ffz, [("Same".into(), e("c-ffz"))].into());
    assert_eq!(&*em.channel("c", "Same").unwrap().url, "c-ffz", "ffz before 7tv");
    assert_eq!(em.channel_entries("c", Platform::Twitch).len(), 1);
    assert_eq!(em.channel_all("c", Platform::Twitch).len(), 3);
  }
}
