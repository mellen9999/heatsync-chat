// where an emote really comes from: the words on its hover card ("twitch global", "7tv channel"). the same
// decision as the site's shared/emote-source-label.ts (the ext and the site read that one table), ported as a pure
// function; the words around it ("global", "channel", "sub") are the app's own translations (`ui.tip.src_*`).
//
// provider: what the emote's own pool says it is (the set it was built into), else what the picture's address says.
// a saved copy of a 7tv emote lives in a heatsync inventory and is a 7tv emote there: its address is the truth, and
// so is the address of heatsync's mirror of it (`heatsync.org/e/7tv/<id>` is 7tv's emote, kept on our disk).
// "heatsync" is only for what really is heatsync's: a picture literally hosted on heatsync's own servers that no
// provider owns. a claim of "heatsync" (a ticket, a saved copy, a device list) is never enough: the address must
// say so too. an emote nothing names has no provider: never a guess, never heatsync by default.
// scope: only when the pool the emote sits in says it (`Emotes::origin`, read where the sets are built). never
// guessed from a name: unknown scope is the provider alone
use super::block::{Scope, cdn_id};
use super::draft::host;
use super::{Emotes, Provider, Set};
use crate::images::url;
use crate::model::message::Platform;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prov {
  Heatsync,
  SevenTv,
  Bttv,
  Ffz,
  Twitch,
  Kick,
  Youtube,
  Emoji,
}

impl Prov {
  // the provider word on the card
  pub fn word(self) -> &'static str {
    match self {
      Prov::Heatsync => "heatsync",
      Prov::SevenTv => "7tv",
      Prov::Bttv => "bttv",
      Prov::Ffz => "ffz",
      Prov::Twitch => "twitch",
      Prov::Kick => "kick",
      Prov::Youtube => "youtube",
      Prov::Emoji => "emoji",
    }
  }

  // only these have a global / channel set to say
  fn scoped(self) -> bool {
    matches!(self, Prov::SevenTv | Prov::Bttv | Prov::Ffz | Prov::Twitch | Prov::Kick)
  }
}

impl From<Provider> for Prov {
  fn from(p: Provider) -> Self {
    match p {
      Provider::SevenTv => Prov::SevenTv,
      Provider::Bttv => Prov::Bttv,
      Provider::Ffz => Prov::Ffz,
      Provider::Twitch => Prov::Twitch,
      Provider::Kick => Prov::Kick,
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pool {
  Global,
  Channel,
  // a twitch subscriber emote: the broadcaster's own tier
  Sub,
}

// what is known of an emote; every field may be empty
#[derive(Clone, Copy, Default, Debug)]
pub struct Input<'a> {
  // the emote's provider, or a twitch set type filed under it ("subscription", "follower"...)
  pub provider: &'a str,
  // "global" | "channel": the pool it came out of
  pub scope: &'a str,
  // twitch's own set type: subscriptions, follower, bitstier, globals...
  pub kind: &'a str,
  // the picture's address, read only for a copy that names no provider of its own
  pub url: &'a str,
}

pub type Label = (Option<Prov>, Option<Pool>);

// our own: an upload, a saved copy, an imported one. the address decides whose it was before
fn ours(raw: &str) -> bool {
  matches!(raw, "inventory" | "upload" | "imported" | "hs" | "custom")
}

fn direct(raw: &str) -> Option<Prov> {
  Some(match raw {
    "7tv" => Prov::SevenTv,
    "bttv" => Prov::Bttv,
    "ffz" => Prov::Ffz,
    "twitch" => Prov::Twitch,
    "kick" => Prov::Kick,
    "youtube" | "yt" => Prov::Youtube,
    "emoji" => Prov::Emoji,
    "heatsync" => Prov::Heatsync,
    _ => return None,
  })
}

// twitch's set types by where they are offered: a sub emote is the broadcaster's tier, the rest are channel-wide.
// Some(None) = a set type with no one scope (a hype train, a prime drop); None = not a twitch set type
fn twitch_kind(raw: &str) -> Option<Option<Pool>> {
  Some(match raw {
    "globals" | "global" => Some(Pool::Global),
    "subscription" | "subscriptions" => Some(Pool::Sub),
    "follower" | "bitstier" => Some(Pool::Channel),
    "limitedtime" | "hypetrain" | "prime" | "rewards" => None,
    _ => return None,
  })
}

// heatsync's own hosts: the app origin and its cdn. whole hosts only
fn ours_host(h: &str) -> bool {
  h == "heatsync.org" || h.ends_with(".heatsync.org")
}

// the provider and id of a copy heatsync keeps of another provider's emote (`/e/<provider>/<id>`, the site's
// emote mirror): the picture is the provider's, only the disk is ours. an `/e/hs/..` path, or any other path on
// our hosts, is none of these
pub fn mirror(u: &str) -> Option<(&'static str, &str)> {
  let path = match u.strip_prefix("https://") {
    Some(rest) => {
      let host = url::host(u)?;
      if !ours_host(&host.to_ascii_lowercase()) {
        return None;
      }
      &rest[host.len()..]
    }
    None if u.starts_with('/') && !u.starts_with("//") => u,
    None => return None,
  };
  let (provider, rest) = path.strip_prefix("/e/")?.split_once('/')?;
  let id = rest.split(['/', '?', '#', '.']).next().filter(|i| !i.is_empty())?;
  let tag = match provider {
    "7tv" => "7tv",
    "bttv" => "bttv",
    "ffz" => "ffz",
    "twitch" => "twitch",
    "kick" => "kick",
    "yt" => "youtube",
    _ => return None,
  };
  Some((tag, id))
}

// the provider a picture's address names. whole hosts only: `cdn.7tv.app.evil.example` is nobody's. a copy on
// heatsync's own hosts is its provider's when it is a mirror of one, else heatsync's: it was uploaded here
pub fn of_url(u: &str) -> Option<Prov> {
  if let Some((tag, _)) = mirror(u) {
    return direct(tag);
  }
  if u.starts_with('/') && !u.starts_with("//") {
    return Some(Prov::Heatsync);
  }
  let h = url::host(u)?.to_ascii_lowercase();
  let by = |d: &str| h == d || h.ends_with(&format!(".{d}"));
  if by("7tv.app") {
    Some(Prov::SevenTv)
  } else if by("betterttv.net") {
    Some(Prov::Bttv)
  } else if by("frankerfacez.com") {
    Some(Prov::Ffz)
  } else if by("jtvnw.net") {
    Some(Prov::Twitch)
  } else if by("kick.com") {
    Some(Prov::Kick)
  } else if by("ggpht.com") || by("googleusercontent.com") {
    Some(Prov::Youtube)
  } else if ours_host(&h) {
    Some(Prov::Heatsync)
  } else {
    None
  }
}

pub fn label(i: &Input) -> Label {
  let raw = i.provider.to_ascii_lowercase();
  let mut prov = direct(&raw);
  let mut pool = None;
  if prov.is_none()
    && let Some(p) = twitch_kind(&raw)
  {
    (prov, pool) = (Some(Prov::Twitch), p);
  }
  // a claim of heatsync (or of one of its inventory kinds) is only a claim: the address names whose it is, and
  // an address that names nobody leaves the emote with no provider
  if (prov.is_none() && (ours(&raw) || raw.is_empty())) || prov == Some(Prov::Heatsync) {
    prov = of_url(i.url);
  }
  let Some(p) = prov.filter(|p| p.scoped()) else { return (prov, None) };
  if pool.is_none()
    && p == Prov::Twitch
    && let Some(k) = twitch_kind(&i.kind.to_ascii_lowercase())
  {
    pool = k;
  }
  let given = i.scope.to_ascii_lowercase();
  // a twitch set type is more exact than the pool it sat in (a sub emote is the broadcaster's own tier)
  if pool.is_none() {
    pool = match given.as_str() {
      "global" => Some(Pool::Global),
      "channel" => Some(Pool::Channel),
      "sub" if p == Prov::Twitch => Some(Pool::Sub),
      _ => None,
    };
  }
  (prov, pool)
}

// what a hover knows of where it was found, before the pools are asked
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hint {
  // the line's own stamp (`resolve`): a heatsync inventory, a channel's set, the globals, a platform's tag
  Found(Scope),
  // the emoji picker's glyphs
  Emoji,
  // a picker section that says nothing (recent, favorites, search)
  Unsaid,
}

fn pool_word(p: Pool) -> &'static str {
  match p {
    Pool::Global => "global",
    Pool::Channel => "channel",
    Pool::Sub => "sub",
  }
}

// a picture's provider and its own id, from its provider's cdn or from heatsync's mirror of it
fn pic(u: &str) -> Option<(&'static str, &str)> {
  mirror(u).or_else(|| cdn_id(u).map(|id| (host(u), id)))
}

// the same picture at another size, at heatsync's mirror, or the very same address
fn same(a: &str, b: &str) -> bool {
  a == b || pic(a).is_some_and(|p| pic(b) == Some(p))
}

impl Emotes {
  // the pool an emote's picture sits in: the room's sets, your twitch sub and follower emotes, the globals,
  // the one the line's own stamp points at first. read off the sets as they were built (the provider a set holds
  // and the scope it was filed under), never off the name
  pub fn origin(&self, room: &str, url: &str, hint: Hint) -> Option<(Provider, Pool)> {
    let has = |s: &Set| s.values().any(|e| same(&e.url, url));
    let room_hit = || {
      let mut sets =
        [Platform::Twitch, Platform::Kick, Platform::Youtube].into_iter().flat_map(|p| self.sets_on(room, p));
      sets.find(|(_, s)| has(s)).map(|(q, _)| (q, Pool::Channel))
    };
    let mine = || {
      if has(&self.subs) {
        Some((Provider::Twitch, Pool::Sub))
      } else if self.followers.get(room).is_some_and(has) {
        Some((Provider::Twitch, Pool::Channel))
      } else {
        None
      }
    };
    let global_hit = || self.names.global.sets.iter().find(|(_, s)| has(s)).map(|(q, _)| (*q, Pool::Global));
    match hint {
      Hint::Found(Scope::Global) => global_hit().or_else(mine).or_else(room_hit),
      _ => room_hit().or_else(mine).or_else(global_hit),
    }
  }

  // what the hover card says of an emote: its provider and, when a pool says it, its scope. an emote that came
  // out of a heatsync inventory (yours, a sender's, a streamer's) is heatsync's only when nothing else owns its
  // picture: a saved copy of a 7tv emote is read for what it is
  pub fn source(&self, room: &str, url: &str, hint: Hint) -> Label {
    if hint == Hint::Emoji {
      return (Some(Prov::Emoji), None);
    }
    let kept = matches!(hint, Hint::Found(Scope::Hs));
    let found = self.origin(room, url, hint);
    let (provider, scope) = match found {
      Some((p, pool)) => (super::draft::tag(p), pool_word(pool)),
      None if kept => ("inventory", ""),
      None => ("", ""),
    };
    label(&Input { provider, scope, kind: "", url })
  }
}
