// the message box's end of the emote law (src/law, the site's docs/emote-law.md): what a typed word will
// send, and the world tab offers from. the chip in the box, the vouch that leaves with the line and the row
// that comes back are this one answer. `resolve.rs` is its reading twin, and `law::tests` runs the site's
// send cases through `Draft::word`
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use super::block::{Blocked, picture_of};
use super::favorites::Fav;
use super::personal::Personal;
use super::yours::Yours;
use super::{Emote, Emotes, Provider};
use crate::heatsync::senders::Senders;
use crate::law;
use crate::model::catalog::{Rec, Registry};
use crate::model::message::{HsEmote, Platform};

// url, native size (0 = unknown), zero-width overlay
pub type Found = (Box<str>, (u16, u16), bool);

// which rule answered a word
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
  // twitch marks the word itself: its own emote, on twitch
  Native,
  Pick,
  Personal,
  Room,
  Own,
  Global,
}

// everything a draft is read against. nothing here is the open tab's by accident: `leg` and `chan` are the
// room the line goes to
pub struct Draft<'a> {
  pub emotes: &'a Emotes,
  pub senders: &'a Senders,
  pub personal: &'a Personal,
  // the emotes you kept on this device: yours after the account's own, with no sign-in needed
  pub yours: &'a Yours,
  // our twitch id: whose heatsync and 7tv personal emotes "yours" are
  pub me: Option<u64>,
  // the heatsync emotes switch (`renderInventoryEmotes`): off, yours never answer
  pub inventory: bool,
  // the platform the line resolves against: of the feeds it goes to, twitch, else kick, else youtube.
  // None = no room (a post, a reply, a whisper): pick, yours, globals
  pub leg: Option<Platform>,
  // every feed the line goes to, `leg`'s among them. a platform's own emote is drawn only on its platform:
  // away from all of its feeds a tile of it goes out as a picture. empty with no room
  pub legs: Vec<Platform>,
  // the room's key (the tab's)
  pub chan: &'a str,
  pub now: i64,
  // the case setting (caseInsensitiveEmotes): a word nothing matched exactly is read again, folded
  pub fold: bool,
  // the season's own pictures, and the season in force now: a pick of one of them is a pick only while its
  // season is on (a box left open over new year's midnight sends the plain word). None = every pick stands
  pub variants: Option<&'a crate::model::season_variants::Variants>,
  pub season: Option<law::Season>,
}

impl<'a> Draft<'a> {
  // the law's send order, first hit wins:
  //   1. on twitch, twitch's own emote of the name you can use: twitch marks it whatever else we attach
  //   2. the pick made in this draft
  //   3. your 7tv personal emote
  //   4. the room's: the streamer's own heatsync emotes, ffz, 7tv, bttv, and on kick the kick channel's own
  //      (with kick's globals: the one set the app holds for a kick channel, all of it free to send; a
  //      sub-only emote is never loaded). kick draws only what goes out in its format, so anything above
  //      can win a name there (`kickify`)
  //   5. yours
  //   6. a global
  // case is exact, and only with the case setting on is a word nothing matched exactly read again, folded (the
  // spelling that sorts first in each step). `picks` None = the word as hand-typed
  //
  // `name0`: the word as written goes through every step first; only when nothing answers it is it `name`
  // as an overlay (and twitch marks the exact word only, so `Kappa0` is never twitch's)
  pub fn word(&self, picks: Option<&Registry>, word: &str) -> Option<(Found, From)> {
    self.named(picks, word).map(|(_, found, from)| (found, from))
  }

  // the picks of a line worth telling anyone, by the law: the law keeps it a pick (a platform's emote you cannot use
  // is none: the platform sends its word as text), not a word twitch draws itself, not one you block, not the picture
  // the word would have sent anyway. what a send vouches, saves and draws on your own row, and what a ticket files
  pub fn told(&self, blocked: &Blocked, text: &str, picks: &Registry) -> Vec<(Box<str>, Rec)> {
    picks
      .sent(text)
      .into_iter()
      .filter(|(name, rec)| {
        let plain = self.word(None, name);
        let native = self.leg == Some(Platform::Twitch) && matches!(plain, Some((_, From::Native)));
        let kept = self.word(Some(picks), name).is_some_and(|(f, from)| from == From::Pick && f.0 == rec.url);
        kept && !(native || blocked.contains(name, &rec.url) || plain.as_ref().is_some_and(|(f, _)| f.0 == rec.url))
      })
      .collect()
  }

  // what a line with no room (a dm, a post) carries as its emote refs, by the law's send order: every word of it the
  // law answers with a picture, once, under the name that gave it (`name0` ships as `name`). typed and never picked,
  // a room's own emote is text there; a platform's emote you cannot use is no pick. a picture you block is not sent.
  // a word of yours is filed under the picture's own name, the one its line ships
  pub fn refs(&self, blocked: &Blocked, text: &str, picks: &Registry) -> Vec<HsEmote> {
    let mut out: Vec<HsEmote> = Vec::new();
    for word in text.split(law::is_space).filter(|w| !w.is_empty()) {
      let Some((name, ((url, _, zw), _))) = self.named(Some(picks), word).map(|(n, f, from)| (n, (f, from))) else {
        continue;
      };
      // a word of yours goes as the picture's own name
      let shown = self.yours.real_of(&url, name).unwrap_or(name);
      if !url.is_empty() && !blocked.contains(name, &url) && !out.iter().any(|(n, _, _)| **n == *shown) {
        out.push((shown.into(), url, zw));
      }
    }
    out
  }

  // the same answer with the name that gave it: the word itself, or its base when it is read as `name0`
  pub fn named<'w>(&self, picks: Option<&Registry>, word: &'w str) -> Option<(&'w str, Found, From)> {
    let base = super::overlay_base(word);
    for fold in [false, true].into_iter().take(1 + usize::from(self.fold)) {
      if let Some((found, from)) = self.exact(picks, word, false, fold) {
        return Some((word, found, from));
      }
      if let Some(b) = base
        && let Some(((url, size, _), from)) = self.exact(picks, b, true, fold)
      {
        return Some((b, (url, size, true), from));
      }
    }
    None
  }

  // a picture the season fetched as its own, while no such season is in force: no longer a pick
  fn out_of_season(&self, url: &str) -> bool {
    self.variants.is_some_and(|v| v.holds_url(url) && !self.season.is_some_and(|s| v.holds_url_in(s, url)))
  }

  fn exact(&self, picks: Option<&Registry>, word: &str, stripped: bool, fold: bool) -> Option<(Found, From)> {
    let e = |e: &Emote, from| Some(((e.url.clone(), (e.w, e.h), e.zero_width), from));
    let em = self.emotes;
    if !stripped
      && !fold
      && self.leg == Some(Platform::Twitch)
      && let Some(x) = em.twitch_global(word).or_else(|| em.sub(self.chan, word))
    {
      return e(x, From::Native);
    }
    // a platform's emote you cannot use is no pick, whatever put it in the draft (a click on someone else's twitch
    // emote): the platform sends that word as text, and so does your own line. the one you can use answered above
    let held = picks
      .and_then(|p| if fold { p.get_fold(word) } else { p.get(word) })
      .filter(|r| !is_platform(r.provider) && !self.out_of_season(&r.url));
    if let Some(r) = held {
      return Some(((r.url.clone(), (0, 0), r.zero_width), From::Pick));
    }
    if let Some(x) = self.me.and_then(|id| self.personal.peek_as(id, word, fold)) {
      return e(x, From::Personal);
    }
    let owner = |p| em.owner_on(self.chan, p, word).filter(|_| self.inventory);
    let room = |p| {
      if fold {
        em.room_fold(self.chan, p, word, self.inventory).map(|r| r.0)
      } else {
        owner(p).or_else(|| em.channel_on(self.chan, p, word))
      }
    };
    if let Some(x) = self.leg.and_then(room) {
      return e(x, From::Room);
    }
    if let Some(x) = self.me.filter(|_| self.inventory).and_then(|id| self.senders.peek_as(id, word, self.now, fold)) {
      return Some(((x.url.clone(), (x.w, x.h), x.zero_width), From::Own));
    }
    // then what you kept on this device, signed in or not: the account's word always stays
    if self.inventory
      && let Some((i, e)) = self.yours.word(word, fold)
    {
      return Some(((self.yours.url(i).into(), (0, 0), e.z), From::Own));
    }
    (if fold { em.global_fold(word) } else { em.global(word) }).and_then(|x| e(x, From::Global))
  }

  // what a line ships, by the law's own send (docs/emote-law.md): the typed text with every name of your own put
  // back to the name its picture really has, the names it used, and the pictures it carries that only you
  // kept on this device. only that one answer goes out: the account's inventory, the room and the globals are
  // read as ever, and a line with nothing of yours in it ships as typed
  pub fn ship(&self, blocked: &Blocked, text: &str, picks: &Registry) -> Sent {
    let w = self.world(blocked, &[]);
    let pics: Vec<Pic> = picks
      .iter()
      .map(|(n, r)| {
        let mut p = Pic::new(n, &r.url, host(&r.url), r.zero_width, Src::Pick);
        p.real = self.yours.real_of(&r.url, n);
        p
      })
      .collect();
    let picked = law::build_index(&pics, None);
    let legs: Vec<&law::Room<Pic>> = w.legs.iter().collect();
    let ctx = law::SendCtx {
      room: w.room.as_ref(),
      legs: &legs,
      own: &w.own,
      globals: &w.globals,
      picks: Some(&picked),
      fold: w.fold,
      season: None,
    };
    let s = law::send_line(text, &ctx);
    let mut yours: Carried = s
      .refs
      .iter()
      .filter_map(|(name, r)| match r {
        law::Ref::Pic(e) if e.src == Src::Device && !blocked.contains(name, e.url) => {
          Some((name.as_str().into(), e.url.into(), e.zw))
        }
        _ => None,
      })
      .collect();
    yours.sort();
    // the picture each used name went out as: the typed word and the word that shipped stand in the same place
    let ref_of = |w: &str| match s.refs.get(w).or_else(|| s.refs.get(w.strip_suffix('0')?)) {
      Some(law::Ref::Pic(e)) => Some(e.url.to_owned()),
      _ => None,
    };
    let pics = (text.split_whitespace().zip(s.sent.split_whitespace()))
      .filter_map(|(typed, shipped)| {
        let used = s.used.iter().find(|u| *u == typed || typed.strip_suffix('0') == Some(u.as_str()))?;
        Some((used.clone(), ref_of(shipped)?))
      })
      .collect();
    Sent { text: s.sent, used: s.used, yours, pics }
  }

  // the same stores as the law's own types, for `law::offer`: built when tab is pressed, never per frame
  // `favs` are the emotes you pinned: each is the copy held here when this room, your own set or the globals
  // hold its picture (at any size), so the law sees one emote and not a look-alike; one nothing here holds
  // is offered from its record, like a search answer. a platform's own emote goes nowhere its platform does
  // not hand it to you: away from a copy held here it could only be sent as text, so it is not offered
  pub fn world(&self, blocked: &Blocked, favs: &'a [Fav]) -> World<'a> {
    let em = self.emotes;
    let mut hidden = HashSet::new();
    let mut pic = |name: &'a str, url: &'a str, zw: bool, p: &'static str, src: Src| {
      let pic = Pic::new(name, url, p, zw, src);
      if blocked.contains(name, url) {
        hidden.insert(law::key_of(&pic));
      }
      pic
    };
    let room = self.leg.map(|leg| {
      // this platform's channel only: its third-party sets, and on kick the channel's own
      let all = em.channel_all(self.chan, leg);
      let third: Vec<Pic> = all
        .iter()
        .filter(|(_, p, _)| *p != Provider::Kick)
        .map(|(n, p, e)| seas(pic(n, &e.url, e.zero_width, tag(*p), Src::Channel(*p)), e.season))
        .collect();
      let kick = all.iter().filter(|(_, p, _)| *p == Provider::Kick);
      let native: Vec<Pic> = kick.map(|(n, p, e)| pic(n, &e.url, e.zero_width, tag(*p), Src::Channel(*p))).collect();
      // the streamer's own: one list whatever provider each picture came from
      let owner = if self.inventory { em.owner_all(self.chan, leg) } else { Vec::new() };
      let owner: Vec<Pic> =
        owner.into_iter().map(|(n, e)| pic(n, &e.url, e.zero_width, host(&e.url), Src::Owner)).collect();
      law::build_room(platform(leg), self.chan, law::RoomLists { owner: &owner, third: &third, native: &native }, true)
    });
    let all = em.global_all().into_iter();
    let globals: Vec<Pic> =
      all.map(|(n, p, e)| seas(pic(n, &e.url, e.zero_width, tag(p), Src::Global(p)), e.season)).collect();
    // what twitch marks by itself for you: its globals and your sub emotes
    let mut twitch: Vec<Pic> = globals.iter().filter(|g| g.src == Src::Global(Provider::Twitch)).cloned().collect();
    twitch.extend(em.sub_entries(self.chan).into_iter().map(|(n, e)| {
      let src = if em.is_follower(self.chan, n) { Src::Follower } else { Src::Sub };
      pic(n, &e.url, e.zero_width, "twitch", src)
    }));
    let personal = self.me.map_or_else(Vec::new, |id| self.personal.entries(id));
    let personal: Vec<Pic> =
      personal.into_iter().map(|(n, e)| seas(pic(n, &e.url, e.zero_width, "7tv", Src::Personal), e.season)).collect();
    // your own copy of a picture the room or the globals hold is that same picture: its provider is its
    // address's, so it is offered once
    let mine = self.me.filter(|_| self.inventory).map_or_else(Vec::new, |id| self.senders.entries(id, self.now));
    let mut inventory: Vec<Pic> =
      mine.into_iter().map(|(n, x)| pic(n, &x.url, x.zero_width, host(&x.url), Src::Inventory)).collect();
    // what you kept on this device, a word the account holds left to the account. an entry with a name of your own
    // carries the picture's own name: that is the word a line ships (law v9)
    if self.inventory {
      let held: HashSet<&str> = inventory.iter().map(|p| p.name).collect();
      let kept: Vec<Pic> = self
        .yours
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, e)| !held.contains(e.word()))
        .map(|(i, e)| {
          let mut p = pic(e.word(), self.yours.url(i), e.z, host(self.yours.url(i)), Src::Device);
          p.real = e.a.as_ref().map(|_| e.n.as_str());
          p
        })
        .collect();
      inventory.extend(kept);
    }
    let own = law::build_own(&inventory, &personal, &[(law::Platform::Twitch, twitch)]);
    let globals = law::build_globals(&globals);
    let native = room.as_ref().and_then(|r| own.native.get(&r.platform));
    let held = [room.as_ref().map(|r| &r.names), Some(&own.inventory), native, Some(&globals)];
    let mut favorites = Vec::new();
    for f in favs.iter().filter(|f| f.shown) {
      let here = held.iter().flatten().find_map(|idx| idx.get(&*f.name).filter(|e| f.same(e.url)));
      match here {
        Some(e) => favorites.push(e.clone()),
        None if !f.native => {
          let mut p = pic(&f.name, &f.url, f.zero_width, host(&f.url), Src::Favorite);
          p.hash = f.hash();
          favorites.push(p);
        }
        None => {}
      }
    }
    // only the platform of a leg is read: the room's own names are the first leg's, above
    let legs = self
      .legs
      .iter()
      .map(|&p| law::build_room(platform(p), self.chan, law::RoomLists { owner: &[], third: &[], native: &[] }, true))
      .collect();
    World { room, legs, own, globals, favorites, hidden, fold: self.fold, season: None }
  }
}

// the pictures a line carries that are only on this device: (word, address, overlay)
pub type Carried = Vec<(Box<str>, Box<str>, bool)>;

// what a line ships (`Draft::ship`)
pub struct Sent {
  // the text that goes out: every name of your own is the picture's own name
  pub text: String,
  // the distinct names you typed, of the emotes the line shipped as a picture
  pub used: Vec<String>,
  // the pictures those names went out as: (word, address). a favorite among them is used
  pub pics: Vec<(String, String)>,
  // the pictures the line carries that are only on this device: (word, address, overlay). a person with no account
  // files these for a ticket, so everyone else draws them
  pub yours: Carried,
}

// one emote as the law sees it: an offer is a name on a picture, so one picture under two names is two
#[derive(Clone, Debug)]
pub struct Pic<'a> {
  pub name: &'a str,
  pub url: &'a str,
  pub p: &'static str,
  pub zw: bool,
  pub src: Src,
  // the name and the address
  key: Box<str>,
  // the picture behind the address, whatever size or format it was met at (`block::picture_of`): asked for
  // when two are compared, never for the thousands that are not
  pic: OnceCell<Box<str>>,
  // the server's hash of an upload of ours, where a pin holds one: the same upload met under another host
  pub hash: Option<&'a str>,
  // a 7tv tag's season (`Emote::season`)
  pub season: Option<law::Season>,
  // a device entry with a name of your own: the picture's own name, the word its line ships
  pub real: Option<&'a str>,
}

impl<'a> Pic<'a> {
  fn new(name: &'a str, url: &'a str, p: &'static str, zw: bool, src: Src) -> Self {
    Pic {
      name,
      url,
      p,
      zw,
      src,
      key: format!("{name}\n{url}").into(),
      pic: OnceCell::new(),
      hash: None,
      season: None,
      real: None,
    }
  }
}

impl<'a> Pic<'a> {
  // the season's own picture of a name, as heatsync's route answered it: a 7tv emote its uploader tagged with the season
  pub fn variant(name: &'a str, url: &'a str, zw: bool, season: law::Season) -> Self {
    seas(Pic::new(name, url, "7tv", zw, Src::Season), Some(season))
  }
}

fn seas(mut p: Pic<'_>, season: Option<law::Season>) -> Pic<'_> {
  p.season = season;
  p
}

// where a picture was found: what tab's tooltip says about it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
  // the streamer's own heatsync emote
  Owner,
  Channel(Provider),
  Global(Provider),
  Inventory,
  Personal,
  Sub,
  // a twitch follower emote: yours in this room only
  Follower,
  // one you pinned that nothing here holds
  Favorite,
  // the season's own picture of a name, fetched (holiday emotes first)
  Season,
  // one you kept on this device
  Device,
  // one picked in the draft being sent
  Pick,
}

impl law::Pic for Pic<'_> {
  fn provider(&self) -> &str {
    self.p
  }
  fn id(&self) -> &str {
    &self.key
  }
  fn name(&self) -> &str {
    self.name
  }
  fn zero_width(&self) -> bool {
    self.zw
  }
  // `p` is its address's host, so your saved copy of a twitch or 7tv emote has the host's `p`: the
  // picture is how a copy and the emote it was saved from are told to be one
  fn pic(&self) -> Option<&str> {
    Some(self.pic.get_or_init(|| picture_of(self.url).into()))
  }
  fn hash(&self) -> Option<&str> {
    self.hash
  }
  fn season(&self) -> Option<law::Season> {
    self.season
  }
  fn real(&self) -> Option<&str> {
    self.real
  }
}

pub struct World<'a> {
  pub room: Option<law::Room<Pic<'a>>>,
  // a room for each feed the line goes to, for the platforms it reaches: nothing in it is read
  pub legs: Vec<law::Room<Pic<'a>>>,
  pub own: law::Own<Pic<'a>>,
  pub globals: law::Index<Pic<'a>>,
  // the emotes you pinned, in your order
  pub favorites: Vec<Pic<'a>>,
  // the law keys of the pictures you blocked: never offered, and no look-alike takes their name
  pub hidden: HashSet<String>,
  // the case setting: a tile is judged by the word it sends, read the way the box reads it
  pub fold: bool,
  // the season in force: read by the tile mark alone
  pub season: Option<law::Season>,
}

impl<'a> World<'a> {
  // a held copy of the very picture the season fetched for its name is that season's copy, tag or no tag: a santa
  // copy saved to your inventory (a pick you sent) carries no 7tv tag, and without this the plain copy of its name
  // led it, or the law shadowed it as another picture of a name the room answers
  pub fn tag_season(&mut self, season: law::Season, fetched: &HashMap<&str, Pic<'_>>) {
    let mut tag = |idx: &mut law::Index<Pic<'a>>| {
      for e in idx.values_mut().filter(|e| e.season.is_none()) {
        if fetched.get(e.name).is_some_and(|v| law::mark::same_picture(&*e, v)) {
          e.season = Some(season);
        }
      }
    };
    if let Some(r) = self.room.as_mut() {
      tag(&mut r.names);
    }
    tag(&mut self.own.inventory);
    tag(&mut self.own.personal);
    self.own.native.values_mut().for_each(&mut tag);
    tag(&mut self.globals);
  }
}

// what a tile says (law::mark): the room offers it, and the one corner letter for who sees it if it is sent
// from here (none = everyone, as it is)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Says {
  pub offered: bool,
  pub mark: Option<char>,
}

// the law's send context for the box, asked about tiles one after another
pub struct Judge<'w, 'a> {
  world: &'w World<'a>,
  legs: Vec<&'w law::Room<Pic<'a>>>,
}

impl<'a> World<'a> {
  pub fn judge(&self) -> Judge<'_, 'a> {
    Judge { world: self, legs: self.legs.iter().collect() }
  }

  // the copy of this picture the sets hold, with the provider and place they know it by
  fn held(&self, name: &str, url: &str) -> Option<&Pic<'a>> {
    let native = self.own.native.values();
    let sets = self.room.iter().map(|r| &r.names).chain([&self.own.inventory, &self.own.personal]).chain(native);
    sets.chain([&self.globals]).find_map(|idx| idx.get(name).filter(|e| e.url == url))
  }
}

impl<'w, 'a> Judge<'w, 'a> {
  // an emote the law offered or a set holds. `tier` is where the offer found it
  pub fn says<T: law::Pic>(&self, e: &T, tier: &str) -> Says {
    let w = self.world;
    // nothing is picked: a tile is judged by what its word sends
    let ctx = law::SendCtx {
      room: w.room.as_ref(),
      legs: &self.legs,
      own: &w.own,
      globals: &w.globals,
      picks: None,
      fold: w.fold,
      season: w.season,
    };
    let s = law::mark::tile_says(&ctx, e, tier);
    Says { offered: s.offered, mark: s.mark }
  }

  // a picker tile, met by its name and address: the copy the sets hold, or else a picture nothing here holds
  // (a search answer, a pin from another room), whose provider is its address's
  pub fn tile(&self, name: &str, url: &str, tier: &str) -> Says {
    match self.world.held(name, url) {
      Some(e) => self.says(e, tier),
      None => self.says(&Pic::new(name, url, host(url), false, Src::Favorite), tier),
    }
  }
}

fn platform(p: Platform) -> law::Platform {
  match p {
    Platform::Twitch => law::Platform::Twitch,
    Platform::Kick => law::Platform::Kick,
    Platform::Youtube => law::Platform::Youtube,
  }
}

// a set's provider, as the law orders them
pub fn tag(p: Provider) -> &'static str {
  match p {
    Provider::SevenTv => "7tv",
    Provider::Bttv => "bttv",
    Provider::Ffz => "ffz",
    Provider::Twitch => "twitch",
    Provider::Kick => "kick",
  }
}

// a platform's own provider: its emote is never a heatsync emote, a pick, or a thing to save to an inventory
pub fn is_platform(provider: &str) -> bool {
  matches!(provider, "twitch" | "kick" | "youtube")
}

// the provider a picture's address is on (heatsync's mirror of a provider's emote is the provider's). anything
// else is sent as heatsync's, the wire's word for a picture we host: it is never read back as a label (the
// card reads the address, emotes::source). youtube's emoji sit on google's image hosts
pub fn host(url: &str) -> &'static str {
  if let Some((provider, _)) = super::source::mirror(url) {
    return provider;
  }
  const HOSTS: [(&str, &str); 5] = [
    ("https://cdn.7tv.app/", "7tv"),
    ("https://cdn.betterttv.net/", "bttv"),
    ("https://cdn.frankerfacez.com/", "ffz"),
    ("https://static-cdn.jtvnw.net/", "twitch"),
    ("https://files.kick.com/", "kick"),
  ];
  let google = crate::images::url::host(url).is_some_and(|h| {
    ["ggpht.com", "googleusercontent.com"]
      .iter()
      .any(|d| h == *d || h.strip_suffix(d).is_some_and(|p| p.ends_with('.')))
  });
  match google {
    true => "youtube",
    false => HOSTS.iter().find(|(h, _)| url.starts_with(h)).map_or("heatsync", |(_, p)| p),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_picture_is_on_the_provider_whose_host_serves_it() {
    for (url, p) in [
      ("https://cdn.7tv.app/emote/A/1x.webp", "7tv"),
      ("https://static-cdn.jtvnw.net/emoticons/v2/1/default/dark/1.0", "twitch"),
      ("https://files.kick.com/emotes/4/fullsize", "kick"),
      ("https://yt3.ggpht.com/abc=w24-h24", "youtube"),
      ("https://yt4.googleusercontent.com/abc", "youtube"),
      ("https://cdn.heatsync.org/e/x.webp", "heatsync"),
      ("https://evilggpht.com/x", "heatsync"),
    ] {
      assert_eq!(host(url), p, "{url}");
    }
    assert!(is_platform("youtube") && !is_platform("heatsync") && !is_platform("7tv"));
  }
}
