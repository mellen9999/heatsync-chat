//! the offer: tab, the `:` list, the picker search and the picker's browse view. one ranked list of emotes
//! (`offer`), its mid-cycle extension (`extend_offer`) and the empty-search sections (`browse`).

use super::{Index, Own, Pic, Platform, Room, Season, cmp_cp, key_of, mark, seasons, utf16_len};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
  Room,
  Own,
  Global,
  Catalog,
  Emoji,
}

impl Tier {
  /// the tiers a hand-typed word can send: an exact name leads the offer only from these
  pub fn local(self) -> bool {
    matches!(self, Tier::Room | Tier::Own | Tier::Global)
  }

  pub fn as_str(self) -> &'static str {
    match self {
      Tier::Room => "room",
      Tier::Own => "own",
      Tier::Global => "global",
      Tier::Catalog => "catalog",
      Tier::Emoji => "emoji",
    }
  }
  fn rank(self) -> u8 {
    self as u8
  }
}

pub const BUCKET_EXACT: u8 = 0;
pub const BUCKET_PREFIX: u8 = 1;
pub const BUCKET_BOUNDARY: u8 = 2;
pub const BUCKET_SUBSTRING: u8 = 3;
pub const BUCKET_NONE: u8 = 4;

/// 0 exact, 1 starts-with, 2 word-start, 3 inside, 4 none. `q` must already be lowercase.
/// a match is a word start where the char before it is not a letter, at a camel
/// hump (uppercase after lowercase), or where it runs to the end of the name.
pub fn match_bucket(name: &str, q: &str) -> u8 {
  let n = name.to_lowercase();
  if n == q {
    return BUCKET_EXACT;
  }
  if n.starts_with(q) {
    return BUCKET_PREFIX;
  }
  let nc: Vec<char> = n.chars().collect();
  let qc: Vec<char> = q.chars().collect();
  if qc.is_empty() || nc.len() < qc.len() {
    return BUCKET_NONE;
  }
  let oc: Vec<char> = name.chars().collect();
  // lowercasing can change a name's length (rare); the spelling is then read from the lowercase form
  let spelled = if oc.len() == nc.len() { &oc } else { &nc };
  let mut found = false;
  for pos in 0..=(nc.len() - qc.len()) {
    if nc[pos..pos + qc.len()] != qc[..] {
      continue;
    }
    found = true;
    let prev = if pos == 0 { None } else { Some(spelled[pos - 1]) };
    let alpha = prev.is_some_and(|c| c.is_ascii_alphabetic());
    let hump = spelled[pos].is_ascii_uppercase() && prev.is_some_and(|c| c.is_ascii_lowercase());
    if !alpha || hump || pos + qc.len() == nc.len() {
      return BUCKET_BOUNDARY;
    }
  }
  if found { BUCKET_SUBSTRING } else { BUCKET_NONE }
}

/// channels carrying a name, by lowercase name; None = unknown
pub type PopFn<'a> = dyn Fn(&str) -> Option<f64> + 'a;
/// the season's fetched picture of an exact name
pub type VariantFn<'a, E> = dyn Fn(&str) -> Option<&'a E> + 'a;

/// a copy of the season in force: by its 7tv tag or by its name
pub fn seasonal_copy<E: Pic>(e: &E, season: Option<Season>) -> bool {
  season.is_some_and(|s| e.season() == Some(s) || seasons::is_seasonal(e.name(), s, &[]))
}

pub struct OfferCtx<'a, E> {
  pub room: Option<&'a Room<E>>,
  pub own: &'a Own<E>,
  pub globals: &'a Index<E>,
  /// emotes not loaded anywhere yet (server search hits)
  pub catalog: &'a [E],
  pub emoji: &'a [E],
  /// the person's own decayed usage of a name; a snapshot taken when the cycle starts
  pub usage: Option<&'a dyn Fn(&str) -> f64>,
  /// channels carrying a name, by lowercase name
  pub pop: Option<&'a PopFn<'a>>,
  pub blocked: Option<&'a dyn Fn(&str) -> bool>,
  /// false = the "suggest my emotes" setting is off
  pub suggest_own: bool,
  /// pictures the person pinned, in their order. whole records: a favorite goes where they go, loaded here or not
  pub favorites: &'a [E],
  /// the `:` list's own setting, "emoji first": every emoji ahead of every emote. Tab and the picker never set it
  pub emoji_first: bool,
  /// the `:` list's own setting, "emoji only": the emoji and no emotes, in the order emoji first gives them. wins over `emoji_first`. Tab and the picker never set it
  pub emoji_only: bool,
  /// the `:` list only: an emoji named exactly what was typed stands with the exact name, after nothing. Tab and the picker never set it
  pub emoji_exact: bool,
  /// the season in force (the client reads its local month, the law never reads a clock): its emotes lead their bucket. none = no change
  pub season: Option<Season>,
  /// with `season` set: the season's own picture of a name, fetched (a 7tv emote of that exact name its uploader tagged with a
  /// season word), or none. a client answers from what it has fetched; the law never waits for one. it stands in the offer
  /// right before the plain copy of its name (behind a seasonal copy this room, yours or the globals hold), and never
  /// changes what typing the word sends
  pub variants: Option<&'a VariantFn<'a, E>>,
}
impl<E> Clone for OfferCtx<'_, E> {
  fn clone(&self) -> Self {
    OfferCtx {
      room: self.room,
      own: self.own,
      globals: self.globals,
      catalog: self.catalog,
      emoji: self.emoji,
      usage: self.usage,
      pop: self.pop,
      blocked: self.blocked,
      suggest_own: self.suggest_own,
      favorites: self.favorites,
      emoji_first: self.emoji_first,
      emoji_only: self.emoji_only,
      emoji_exact: self.emoji_exact,
      season: self.season,
      variants: self.variants,
    }
  }
}

pub struct Candidate<'a, E> {
  pub emote: &'a E,
  pub tier: Tier,
  /// 0 exact, 1 starts-with, 2 word-start, 3 inside, 4 no name match (catalog tag hit)
  pub matched: u8,
  /// a same-name copy that will not show where this is going, because the platform's own emote of that name wins there
  pub shadowed: bool,
}
impl<E> Clone for Candidate<'_, E> {
  fn clone(&self) -> Self {
    *self
  }
}
impl<E> Copy for Candidate<'_, E> {}

struct Cand<'a, E> {
  emote: &'a E,
  key: String,
  tier: Tier,
  matched: u8,
  copy: u8,
  used: f64,
  pop: u64,
  len16: usize,
  /// place in the person's favorites
  pin: Option<usize>,
  /// 0 = belongs to the season in force, 1 = anything else (always 1 with no season)
  sea: u8,
  /// the season's twin of the typed word (`pepeXmas` for `pepe`): stands in group 0 ahead of the exact name
  twin: bool,
  /// a copy of the season in force: a name's seasonal copies keep the slots they earned
  alt: bool,
  /// the tier rank the copy sorts by: a fetched picture takes the best rank among the copies of its name
  rank: u8,
  /// a fetched picture of the season: it stands right before the plain copies of its name
  variant: bool,
}

fn sorted_values<E: Pic>(idx: &Index<E>) -> Vec<&E> {
  let mut v: Vec<&E> = idx.values().collect();
  v.sort_by(|a, b| cmp_cp(a.name(), b.name()).then_with(|| cmp_cp(a.id(), b.id())));
  v
}

/// every reachable emote with its tier and send-order copy. `q` (lowercase) drops the ones that cannot match before they cost anything.
fn gather<'a, E: Pic>(ctx: &OfferCtx<'a, E>, q: Option<&str>) -> Vec<Cand<'a, E>> {
  let seen: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
  let names: RefCell<HashSet<&str>> = RefCell::new(HashSet::new());
  let mut out: Vec<Cand<E>> = Vec::new();
  let blocked = |k: &str| ctx.blocked.is_some_and(|f| f(k));
  let mut pins: HashMap<String, usize> = HashMap::new();
  for (i, e) in ctx.favorites.iter().enumerate() {
    if !e.name().is_empty() {
      pins.entry(key_of(e)).or_insert(i);
    }
  }
  // names a search answered with: its copy may match by tag, so it needs no name match
  let hits: RefCell<HashSet<&str>> = RefCell::new(HashSet::new());
  let add = |list: Vec<&'a E>, tier: Tier, copy: u8, local: bool, out: &mut Vec<Cand<'a, E>>| {
    for e in list {
      if e.name().is_empty() {
        continue;
      }
      let key = key_of(e);
      if !seen.borrow_mut().insert(key.clone()) {
        continue;
      }
      // a name you can reach here is held even when its emote is blocked: blocking hides, it never lets a search look-alike in
      if local {
        names.borrow_mut().insert(e.name());
      }
      if blocked(&key) {
        continue;
      }
      let matched = match q {
        Some(q) => match_bucket(e.name(), q),
        None => BUCKET_NONE,
      };
      // a favorite no search asked for needs its name to match, like anything loaded
      let hit = tier == Tier::Catalog && hits.borrow().contains(e.name());
      if q.is_some() && matched == BUCKET_NONE && !hit {
        continue;
      }
      let pin = pins.get(&key).copied();
      let alt = seasonal_copy(e, ctx.season);
      let len16 = utf16_len(e.name());
      // the season's twin of the typed word: `pepeXmas` for `pepe`, or the season's own copy of that very name
      let twin = tier != Tier::Emoji
        && matched != BUCKET_NONE
        && ctx.season.is_some_and(|s| {
          seasons::is_season_twin(e.name(), q.unwrap_or(""), s, &[])
            || (alt && q.is_some_and(|q| e.name().to_lowercase() == q))
        });
      let (rank, variant) = (tier.rank(), false);
      out.push(Cand {
        emote: e,
        key,
        tier,
        matched,
        copy,
        used: 0.0,
        pop: 0,
        len16,
        pin,
        sea: u8::from(!alt),
        twin,
        alt,
        rank,
        variant,
      });
    }
  };
  // copy order = send order, so the copy a hand-typed word would ship is the one a name keeps first
  if let Some(idx) = ctx.room.and_then(|r| ctx.own.native.get(&r.platform)) {
    add(sorted_values(idx), Tier::Own, 0, true, &mut out);
  }
  add(sorted_values(&ctx.own.personal), Tier::Own, 1, true, &mut out);
  if let Some(r) = ctx.room {
    add(sorted_values(&r.names), Tier::Room, 2, true, &mut out);
  }
  if ctx.suggest_own {
    add(sorted_values(&ctx.own.inventory), Tier::Own, 3, true, &mut out);
  } else {
    // not suggested is not gone: typing the name still sends yours, so no search look-alike may take it
    for e in ctx.own.inventory.values() {
      if !e.name().is_empty() {
        names.borrow_mut().insert(e.name());
      }
    }
  }
  add(sorted_values(ctx.globals), Tier::Global, 4, true, &mut out);
  // one catalog copy per name (the most carried); a name already held locally keeps its local copy
  let mut best: HashMap<&str, &E> = HashMap::new();
  for e in ctx.catalog {
    if e.name().is_empty() || names.borrow().contains(e.name()) || blocked(&key_of(e)) {
      continue;
    }
    hits.borrow_mut().insert(e.name());
    match best.get(e.name()) {
      Some(p) if !(e.pop() > p.pop() || (e.pop() == p.pop() && cmp_cp(e.id(), p.id()) == Ordering::Less)) => {}
      _ => {
        best.insert(e.name(), e);
      }
    }
  }
  // a favorite nothing here holds is offered like a search answer, and is the copy its name gets
  // (the first pinned, when two share a name). a name held here keeps its own: no look-alike
  let mut pinned_name: HashSet<&str> = HashSet::new();
  for e in ctx.favorites {
    let key = key_of(e);
    if e.name().is_empty()
      || seen.borrow().contains(&key)
      || names.borrow().contains(e.name())
      || pinned_name.contains(e.name())
      || blocked(&key)
    {
      continue;
    }
    pinned_name.insert(e.name());
    best.insert(e.name(), e);
  }
  let mut list: Vec<&E> = best.into_values().collect();
  list.sort_by(|a, b| cmp_cp(a.name(), b.name()));
  add(list, Tier::Catalog, 5, false, &mut out);
  if let (Some(_), Some(variants)) = (ctx.season, ctx.variants) {
    add_variants(ctx, variants, q, &seen, &mut out);
  }
  add(ctx.emoji.iter().collect(), Tier::Emoji, 6, false, &mut out);
  out
}

/// the season's picture of a name sits beside the name's other copies, never in place of one: a name already
/// showing that picture (the room's own 7tv copy) needs none
fn add_variants<'a, E: Pic>(
  ctx: &OfferCtx<'a, E>,
  variants: &VariantFn<'a, E>,
  q: Option<&str>,
  seen: &RefCell<HashSet<String>>,
  out: &mut Vec<Cand<'a, E>>,
) {
  let mut by_name: Vec<(&'a str, u8, Vec<&'a E>)> = Vec::new();
  let mut at: HashMap<&str, usize> = HashMap::new();
  for c in out.iter() {
    let i = *at.entry(c.emote.name()).or_insert_with(|| {
      by_name.push((c.emote.name(), u8::MAX, Vec::new()));
      by_name.len() - 1
    });
    by_name[i].1 = by_name[i].1.min(c.rank);
    by_name[i].2.push(c.emote);
  }
  let mut fresh = Vec::new();
  for (name, rank, copies) in by_name {
    let Some(v) = variants(name) else { continue };
    let key = key_of(v);
    if v.name().is_empty()
      || v.name() != name
      || seen.borrow().contains(&key)
      || ctx.blocked.is_some_and(|f| f(&key))
      || copies.iter().any(|c| mark::same_picture(*c, v))
    {
      continue;
    }
    let matched = q.map_or(BUCKET_NONE, |q| match_bucket(name, q));
    if q.is_some() && matched == BUCKET_NONE {
      continue;
    }
    seen.borrow_mut().insert(key.clone());
    let twin = matched != BUCKET_NONE && q.is_some_and(|q| name.to_lowercase() == q);
    fresh.push(Cand {
      emote: v,
      key,
      tier: Tier::Catalog,
      matched,
      copy: 5,
      used: 0.0,
      pop: 0,
      len16: utf16_len(name),
      pin: None,
      sea: 0,
      twin,
      alt: true,
      rank,
      variant: true,
    });
  }
  out.extend(fresh);
}

fn total(a: f64, b: f64) -> Ordering {
  a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

/// tab, completion and picker search: one ranked list.
///   the season's twin of the typed word, when `ctx.season` is set (`pepeXmas` for `pepe`): room, yours, globals, then search answers
///   the exact name (the spelling typed leads its case twin)
///   your favorites, in your order, then names you use — only when the name starts with what you typed
///   the room · yours · globals · not loaded yet · emoji
/// inside a tier: starts-with, word-start, inside; then the season's emotes (when `ctx.season` is set); then ones you use, more carried, shorter, a-z.
/// copies of one name always sit in send order wherever they land.
pub fn offer<'a, E: Pic>(typed: &str, ctx: &OfferCtx<'a, E>, limit: Option<usize>) -> Vec<Candidate<'a, E>> {
  offer_seams(typed, ctx, limit).list
}

/// the offer, and the two places a client may set something that is not an emote (the room's people)
/// into it: the first `exact` are the exact name; the first `room` are those, the names you use and
/// the room's. the law ranks emotes only, but it alone knows where its groups end
pub struct Offered<'a, E> {
  pub list: Vec<Candidate<'a, E>>,
  pub exact: usize,
  pub room: usize,
}

pub fn offer_seams<'a, E: Pic>(typed: &str, ctx: &OfferCtx<'a, E>, limit: Option<usize>) -> Offered<'a, E> {
  let q = typed.to_lowercase();
  if q.is_empty() {
    return Offered { list: Vec::new(), exact: 0, room: 0 };
  }
  let mut pool = gather(ctx, Some(&q));
  for c in &mut pool {
    c.used = ctx.usage.map_or(0.0, |f| f(c.emote.name())).max(0.0);
    let lower = c.emote.name().to_lowercase();
    c.pop = ctx.pop.and_then(|f| f(&lower)).unwrap_or(c.emote.pop() as f64).max(0.0).floor() as u64;
  }
  let mut best_copy: HashMap<&str, u8> = HashMap::new();
  for c in &pool {
    let e = best_copy.entry(c.emote.name()).or_insert(99);
    *e = (*e).min(c.copy);
  }
  let best_copy: HashMap<String, u8> = best_copy.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
  // the exact name leads only where typing it sends it: a copy held here (the room, yours, a global).
  // a search answer or an emoji of that exact name leads its own tier, and a favorite or a name you
  // use counts its exact name as starting with what you typed. the `:` list asks for the exact emoji
  // too (`emoji_exact`: chatterino's order)
  let group = |c: &Cand<E>| -> u8 {
    if c.twin || (c.matched == BUCKET_EXACT && (c.tier.local() || (ctx.emoji_exact && c.tier == Tier::Emoji))) {
      0
    } else if c.matched == BUCKET_NONE {
      9
    } else if (c.used > 0.0 || c.pin.is_some()) && c.matched <= BUCKET_PREFIX {
      1
    } else {
      2 + c.rank
    }
  };
  let tail = |a: &Cand<E>, b: &Cand<E>| {
    a.len16
      .cmp(&b.len16)
      .then_with(|| cmp_cp(a.emote.name(), b.emote.name()))
      .then_with(|| (!a.variant).cmp(&!b.variant))
      .then_with(|| a.copy.cmp(&b.copy))
      .then_with(|| cmp_cp(&a.key, &b.key))
  };
  pool.sort_by(|a, b| {
    let (ga, gb) = (group(a), group(b));
    if ga != gb {
      return ga.cmp(&gb);
    }
    match ga {
      0 => (!a.twin)
        .cmp(&!b.twin)
        .then_with(|| if a.twin { (!a.tier.local()).cmp(&!b.tier.local()) } else { Ordering::Equal })
        .then_with(|| (a.emote.name() != typed).cmp(&(b.emote.name() != typed)))
        .then_with(|| best_copy[a.emote.name()].cmp(&best_copy[b.emote.name()]))
        .then_with(|| cmp_cp(a.emote.name(), b.emote.name()))
        .then_with(|| a.copy.cmp(&b.copy))
        .then_with(|| cmp_cp(&a.key, &b.key)),
      1 => a
        .pin
        .unwrap_or(usize::MAX)
        .cmp(&b.pin.unwrap_or(usize::MAX))
        .then_with(|| total(b.used, a.used))
        .then_with(|| a.rank.cmp(&b.rank))
        .then_with(|| b.pop.cmp(&a.pop))
        .then_with(|| tail(a, b)),
      9 => b.pop.cmp(&a.pop).then_with(|| tail(a, b)),
      // the spelling typed leads its case twin in every tier, the way it does as the exact name
      _ => a
        .matched
        .cmp(&b.matched)
        .then_with(|| a.sea.cmp(&b.sea))
        .then_with(|| (a.emote.name() != typed).cmp(&(b.emote.name() != typed)))
        .then_with(|| total(b.used, a.used))
        .then_with(|| b.pop.cmp(&a.pop))
        .then_with(|| tail(a, b)),
    }
  });
  // counted by slot, before copies trade places inside the slots their name earned
  let mut exact = pool.iter().filter(|c| group(c) == 0).count();
  let mut room = pool.iter().filter(|c| group(c) <= 2).count();
  // copies of one name keep the slots they earned, but stand in send order within them
  let mut slots: HashMap<&str, Vec<usize>> = HashMap::new();
  for (i, c) in pool.iter().enumerate() {
    slots.entry(c.emote.name()).or_default().push(i);
  }
  let mut moves: Vec<(usize, usize, bool)> = Vec::new(); // (slot, from index, shadowed)
  // one name, one picture, one candidate: a copy that shows the picture an earlier copy of its name does (your
  // saved copy of the room's emote, kept at another address) is no second offer. the copy that stays is the one
  // a typed word ships, in the first slot its name earned
  let mut twin: HashSet<usize> = HashSet::new();
  for idx in slots.values() {
    if idx.len() < 2 {
      continue;
    }
    // the season's copies of a name keep the slots they earned: they lead the plain copies, whatever their send order
    let free: Vec<usize> = idx.iter().copied().filter(|&i| !pool[i].alt).collect();
    let mut copies: Vec<usize> = free.clone();
    copies.sort_by(|&a, &b| pool[a].copy.cmp(&pool[b].copy).then_with(|| cmp_cp(&pool[a].key, &pool[b].key)));
    let native =
      copies.first().is_some_and(|&c| pool[c].copy == 0) && ctx.room.is_none_or(|r| r.platform != Platform::Kick);
    for (n, &slot) in free.iter().enumerate() {
      moves.push((slot, copies[n], native && n > 0));
    }
    // the copy that stands in each slot
    let mut next_free = copies.iter();
    let standing: Vec<usize> = idx
      .iter()
      .map(|&i| if pool[i].alt { i } else { *next_free.next().expect("one plain copy per plain slot") })
      .collect();
    for (n, &slot) in idx.iter().enumerate() {
      if standing[..n].iter().any(|&m| mark::same_picture(pool[m].emote, pool[standing[n]].emote)) {
        twin.insert(slot);
      }
    }
  }
  // the groups end where their slots do: a slot taken out shortens whatever it stood in
  exact -= twin.iter().filter(|&&i| i < exact).count();
  room -= twin.iter().filter(|&&i| i < room).count();
  // each candidate with the group of the copy that stands in its slot
  let list: Vec<(u8, Candidate<E>)> = {
    let mut by_slot: Vec<(usize, u8, Candidate<E>)> = moves
      .iter()
      .map(|&(slot, from, shadowed)| {
        let c = &pool[from];
        (slot, group(c), Candidate { emote: c.emote, tier: c.tier, matched: c.matched, shadowed })
      })
      .collect();
    let moved: HashSet<usize> = moves.iter().map(|m| m.0).collect();
    for (i, c) in pool.iter().enumerate() {
      if !moved.contains(&i) {
        by_slot.push((i, group(c), Candidate { emote: c.emote, tier: c.tier, matched: c.matched, shadowed: false }));
      }
    }
    by_slot.sort_by_key(|(i, ..)| *i);
    by_slot.into_iter().filter(|(i, ..)| !twin.contains(i)).map(|(_, g, c)| (g, c)).collect()
  };
  // "emoji first" (the `:` list only): every emoji leads, then the emotes, each part in the order above.
  // an emoji is not the room's, and the exact name only under `emoji_exact`; the seams count the emoji ahead and the rest as they stand
  let (mut exact, mut room) = (exact, room);
  // "emoji only" is the same list with no emotes after the emoji
  let list: Vec<Candidate<E>> = if ctx.emoji_first || ctx.emoji_only {
    let (emoji, mut rest): (Vec<_>, Vec<_>) = list.into_iter().partition(|(_, c)| c.tier == Tier::Emoji);
    if ctx.emoji_only {
      rest.clear();
    }
    exact = emoji.len();
    room = emoji.len();
    for (g, _) in &rest {
      exact += usize::from(*g == 0);
      room += usize::from(*g <= 2);
    }
    emoji.into_iter().chain(rest).map(|(_, c)| c).collect()
  } else {
    list.into_iter().map(|(_, c)| c).collect()
  };
  let list: Vec<Candidate<E>> = match limit {
    Some(n) if n > 0 => list.into_iter().take(n).collect(),
    _ => list,
  };
  Offered { exact: exact.min(list.len()), room: room.min(list.len()), list }
}

/// something arrived mid-cycle (a room set, a catalog answer). everything up to
/// the cursor stays exactly where it is; the rest is the fresh ranking minus it.
/// cursor -1 = nothing chosen yet.
pub fn extend_offer<'a, E: Pic>(
  prev: &[Candidate<'a, E>],
  cursor: i64,
  typed: &str,
  ctx: &OfferCtx<'a, E>,
  limit: Option<usize>,
) -> Vec<Candidate<'a, E>> {
  let n = (cursor + 1).max(0) as usize;
  let mut out: Vec<Candidate<E>> = prev.iter().take(n).copied().collect();
  let have: HashSet<String> = out.iter().map(|c| key_of(c.emote)).collect();
  // a picture the cursor already passed is not offered again when its other copy arrives (your saved copy
  // under the cursor, then the room's set lands)
  let mut passed: HashMap<&str, Vec<&E>> = HashMap::new();
  for c in &out {
    passed.entry(c.emote.name()).or_default().push(c.emote);
  }
  let fresh: Vec<Candidate<E>> = offer(typed, ctx, None)
    .into_iter()
    .filter(|c| {
      !have.contains(&key_of(c.emote))
        && !passed.get(c.emote.name()).is_some_and(|l| l.iter().any(|e| mark::same_picture(*e, c.emote)))
    })
    .collect();
  out.extend(fresh);
  match limit {
    Some(n) if n > 0 => out.truncate(n),
    _ => {}
  }
  out
}

pub struct Browse<'a, E> {
  pub favorite: Vec<Candidate<'a, E>>,
  pub recent: Vec<Candidate<'a, E>>,
  pub room: Vec<Candidate<'a, E>>,
  pub own: Vec<Candidate<'a, E>>,
  pub global: Vec<Candidate<'a, E>>,
}

/// the picker with nothing typed. recents are pictures, not names: one you can no longer reach here is simply absent.
pub fn browse<'a, E: Pic>(ctx: &OfferCtx<'a, E>, recents: &[String]) -> Browse<'a, E> {
  let favorites: &'a [E] = ctx.favorites;
  let mut ctx = ctx.clone();
  ctx.catalog = &[];
  ctx.emoji = &[];
  ctx.favorites = &[];
  let all = gather(&ctx, None);
  let used = |c: &Cand<E>| ctx.usage.map_or(0.0, |f| f(c.emote.name()));
  let order = |a: &Cand<E>, b: &Cand<E>| {
    a.sea
      .cmp(&b.sea)
      .then_with(|| total(used(b), used(a)))
      .then_with(|| cmp_cp(&a.emote.name().to_lowercase(), &b.emote.name().to_lowercase()))
      .then_with(|| cmp_cp(a.emote.name(), b.emote.name()))
      .then_with(|| cmp_cp(&a.key, &b.key))
  };
  let plain = |c: &Cand<'a, E>| Candidate { emote: c.emote, tier: c.tier, matched: BUCKET_NONE, shadowed: false };
  let of = |t: Tier| {
    let mut l: Vec<&Cand<E>> = all.iter().filter(|c| c.tier == t).collect();
    l.sort_by(|a, b| order(a, b));
    l.into_iter().map(&plain).collect::<Vec<_>>()
  };
  let (mut room, mut own, mut global) = (of(Tier::Room), of(Tier::Own), of(Tier::Global));
  // the season's picture of a name (the only catalog copies in here) stands right before the first plain copy of its name
  for v in of(Tier::Catalog) {
    for section in [&mut room, &mut own, &mut global] {
      if let Some(at) = section.iter().position(|c| c.emote.name() == v.emote.name()) {
        section.insert(at, v);
        break;
      }
    }
  }
  let mut seen: HashSet<&str> = HashSet::new();
  let mut recent = Vec::new();
  for k in recents {
    if let Some(c) = all.iter().find(|c| c.key == *k)
      && seen.insert(k.as_str())
    {
      recent.push(plain(c));
    }
  }
  // a favorite is never absent: one nothing here holds is a `catalog` copy, picked like a search answer. a blocked one is hidden
  let mut favorite = Vec::new();
  let mut pinned: HashSet<String> = HashSet::new();
  for e in favorites {
    let key = key_of(e);
    if e.name().is_empty() || ctx.blocked.is_some_and(|f| f(&key)) || !pinned.insert(key.clone()) {
      continue;
    }
    favorite.push(match all.iter().find(|c| c.key == key) {
      Some(c) => plain(c),
      None => Candidate { emote: e, tier: Tier::Catalog, matched: BUCKET_NONE, shadowed: false },
    });
  }
  Browse { favorite, recent, room, own, global }
}
