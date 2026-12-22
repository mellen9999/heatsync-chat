//! runs src/law/emote-law.vectors.json against the law (src/law/mod.rs).
//!
//! the file is the site's contract, vendored byte for byte (see
//! scripts/sync-emote-vectors.sh). every case runs under several seeded
//! shuffles of every list in its world: an answer that depends on what loaded
//! first fails here. a kind or a field this runner does not know is a failure,
//! never a skip — a client that silently ignored a new rule would pass while
//! breaking it.

use super::{self as law, Index, OfferCtx, Own, Pic, Platform, Ref, Room, RoomLists, SendCtx, Token};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

mod drawing;
mod mark;
mod sending;

const FILE: &str = include_str!("emote-law.vectors.json");
const SHUFFLES: [u32; 5] = [1, 7, 1337, 90210, 424242];

fn sha256(data: &[u8]) -> String {
  ring::digest::digest(&ring::digest::SHA256, data).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

// ── seeded shuffles (mulberry32, as the site's runner) ──

struct Rng(u32);
impl Rng {
  fn next(&mut self) -> f64 {
    self.0 = self.0.wrapping_add(0x6d2b79f5);
    let mut t = self.0;
    t = (t ^ (t >> 15)).wrapping_mul(t | 1);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
    f64::from(t ^ (t >> 14)) / 4294967296.0
  }
  fn shuffled<T: Clone>(&mut self, list: &[T]) -> Vec<T> {
    let mut out = list.to_vec();
    for i in (1..out.len()).rev() {
      let j = (self.next() * (i + 1) as f64).floor() as usize;
      out.swap(i, j);
    }
    out
  }
}

// ── the world ──

#[derive(Clone, Debug)]
struct Em {
  p: String,
  id: String,
  name: String,
  zw: bool,
  pop: u64,
  pic: Option<String>,
  hash: Option<String>,
  season: Option<law::Season>,
  real: Option<String>,
}
impl Pic for Em {
  fn provider(&self) -> &str {
    &self.p
  }
  fn id(&self) -> &str {
    &self.id
  }
  fn name(&self) -> &str {
    &self.name
  }
  fn zero_width(&self) -> bool {
    self.zw
  }
  fn pop(&self) -> u64 {
    self.pop
  }
  fn pic(&self) -> Option<&str> {
    self.pic.as_deref()
  }
  fn hash(&self) -> Option<&str> {
    self.hash.as_deref()
  }
  fn season(&self) -> Option<law::Season> {
    self.season
  }
  fn real(&self) -> Option<&str> {
    self.real.as_deref()
  }
}

struct World {
  emotes: HashMap<String, Em>,
  alias_of: HashMap<String, String>,
  rooms: HashMap<String, Room<Em>>,
  people: HashMap<String, Own<Em>>,
  globals: Index<Em>,
}

type Res<T> = Result<T, String>;

fn known(obj: &Map<String, Value>, allowed: &[&str], at: &str) -> Res<()> {
  for k in obj.keys() {
    if !allowed.contains(&k.as_str()) {
      return Err(format!("{at}: field \"{k}\" is not one this runner understands"));
    }
  }
  Ok(())
}

fn obj<'a>(v: &'a Value, at: &str) -> Res<&'a Map<String, Value>> {
  v.as_object().ok_or_else(|| format!("{at}: expected an object"))
}

fn strs(v: Option<&Value>) -> Vec<String> {
  v.and_then(Value::as_array)
    .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
    .unwrap_or_default()
}

impl World {
  fn emote(&self, alias: &str) -> Res<&Em> {
    self.emotes.get(alias).ok_or_else(|| format!("unknown emote alias: {alias}"))
  }
  fn list(&self, rng: &mut Rng, v: Option<&Value>) -> Res<Vec<Em>> {
    rng.shuffled(&strs(v)).iter().map(|a| self.emote(a).cloned()).collect()
  }
  fn alias(&self, e: Option<&Em>) -> Value {
    match e {
      None => Value::Null,
      Some(e) => {
        Value::String(self.alias_of.get(&law::key_of(e)).cloned().unwrap_or_else(|| format!("?{}", law::key_of(e))))
      }
    }
  }
  fn room(&self, id: Option<&str>) -> Res<Option<&Room<Em>>> {
    match id {
      None => Ok(None),
      Some(id) => self.rooms.get(id).map(Some).ok_or_else(|| format!("unknown room: {id}")),
    }
  }
  fn person(&self, who: Option<&str>) -> Res<Option<&Own<Em>>> {
    match who {
      None => Ok(None),
      Some(w) => self.people.get(w).map(Some).ok_or_else(|| format!("unknown person: {w}")),
    }
  }
}

fn build_world(file: &Map<String, Value>, raw: &Map<String, Value>, rng: &mut Rng) -> Res<World> {
  known(raw, &["rooms", "globals", "people"], "world")?;
  let mut emotes = HashMap::new();
  let mut alias_of: HashMap<String, String> = HashMap::new();
  for (alias, r) in obj(&file["emotes"], "emotes")? {
    let r = obj(r, alias)?;
    known(r, &["p", "id", "name", "zw", "pop", "pic", "hash", "season", "real"], alias)?;
    let e = Em {
      p: r["p"].as_str().ok_or("emote without p")?.to_string(),
      id: r["id"].as_str().ok_or("emote without id")?.to_string(),
      name: r["name"].as_str().ok_or("emote without name")?.to_string(),
      zw: r.get("zw").and_then(Value::as_bool).unwrap_or(false),
      pop: r.get("pop").and_then(Value::as_u64).unwrap_or(0),
      pic: r.get("pic").and_then(Value::as_str).map(String::from),
      hash: r.get("hash").and_then(Value::as_str).map(String::from),
      real: r.get("real").and_then(Value::as_str).map(String::from),
      season: match r.get("season").and_then(Value::as_str) {
        None => None,
        Some(x) => Some(law::Season::parse(x).ok_or_else(|| format!("{alias}: unknown season {x}"))?),
      },
    };
    if let Some(other) = alias_of.insert(law::key_of(&e), alias.clone()) {
      return Err(format!("two aliases for one picture: {other} and {alias}"));
    }
    emotes.insert(alias.clone(), e);
  }
  let mut w = World { emotes, alias_of, rooms: HashMap::new(), people: HashMap::new(), globals: HashMap::new() };
  let rooms = obj(&raw["rooms"], "rooms")?;
  let ids: Vec<String> = rooms.keys().cloned().collect();
  for id in rng.shuffled(&ids) {
    let r = obj(&rooms[&id], &id)?;
    known(r, &["owner", "third", "native", "loaded"], &id)?;
    let cut = id.find(':').ok_or("room id without a colon")?;
    let platform = Platform::parse(&id[..cut]).ok_or_else(|| format!("unknown platform in room {id}"))?;
    let (owner, third, native) =
      (w.list(rng, r.get("owner"))?, w.list(rng, r.get("third"))?, w.list(rng, r.get("native"))?);
    let loaded = r.get("loaded").and_then(Value::as_bool).unwrap_or(true);
    w.rooms.insert(
      id.clone(),
      law::build_room(platform, &id[cut + 1..], RoomLists { owner: &owner, third: &third, native: &native }, loaded),
    );
  }
  let people = obj(&raw["people"], "people")?;
  let whos: Vec<String> = people.keys().cloned().collect();
  for who in rng.shuffled(&whos) {
    let p = obj(&people[&who], &who)?;
    known(p, &["inventory", "personal", "native"], &who)?;
    let mut native = Vec::new();
    if let Some(n) = p.get("native") {
      let n = obj(n, "native")?;
      let plats: Vec<String> = n.keys().cloned().collect();
      for plat in rng.shuffled(&plats) {
        native.push((
          Platform::parse(&plat).ok_or_else(|| format!("unknown platform {plat}"))?,
          w.list(rng, n.get(&plat))?,
        ));
      }
    }
    let own = law::build_own(&w.list(rng, p.get("inventory"))?, &w.list(rng, p.get("personal"))?, &native);
    w.people.insert(who, own);
  }
  w.globals = law::build_globals(&w.list(rng, Some(&raw["globals"]))?);
  Ok(w)
}

// ── shapes ──

fn refs_in<'a>(w: &'a World, raw: Option<&Value>) -> Res<Option<HashMap<String, Ref<'a, Em>>>> {
  let Some(raw) = raw.filter(|v| !v.is_null()) else {
    return Ok(None);
  };
  let mut out = HashMap::new();
  for (k, v) in obj(raw, "refs")? {
    let a = v.as_str().ok_or("a ref is an alias or \"gone\"")?;
    out.insert(k.clone(), if a == "gone" { Ref::Gone } else { Ref::Pic(w.emote(a)?) });
  }
  Ok(Some(out))
}

fn refs_out(w: &World, refs: &HashMap<String, Ref<Em>>) -> Value {
  Value::Object(
    refs
      .iter()
      .map(|(k, v)| {
        (
          k.clone(),
          match v {
            Ref::Gone => json!("gone"),
            Ref::Pic(e) => w.alias(Some(e)),
          },
        )
      })
      .collect(),
  )
}

fn tokens_in<'a>(w: &'a World, raw: Option<&Value>) -> Res<Vec<Token<'a, Em>>> {
  let mut out = Vec::new();
  for t in raw.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
    let cp = t["cp"].as_array().ok_or("token without cp")?;
    let at = |i: usize| cp.get(i).and_then(Value::as_u64).map(|n| n as usize).ok_or("token cp is two numbers");
    out.push(Token { start: at(0)?, end: at(1)?, emote: w.emote(t["emote"].as_str().ok_or("token without emote")?)? });
  }
  Ok(out)
}

fn tokens_out(w: &World, tokens: &[Token<Em>]) -> Value {
  Value::Array(tokens.iter().map(|t| json!({ "cp": [t.start, t.end], "emote": w.alias(Some(t.emote)) })).collect())
}

fn chips_out(w: &World, drawn: &[law::Drawn<Em>], with_from: bool) -> Value {
  Value::Array(
    drawn
      .iter()
      .map(|d| {
        let mut m = Map::new();
        m.insert("word".into(), json!(d.word));
        m.insert("emote".into(), w.alias(d.emote));
        if with_from {
          m.insert("from".into(), json!(d.from.as_str()));
        }
        m.insert("overlay".into(), json!(d.overlay));
        Value::Object(m)
      })
      .collect(),
  )
}

/// everything an offer, extend or browse case can say about its surroundings
struct Surroundings {
  catalog: Vec<Em>,
  emoji: Vec<Em>,
  usage: HashMap<String, f64>,
  pop: Option<HashMap<String, f64>>,
  blocked: HashSet<String>,
  suggest_own: bool,
  favorites: Vec<Em>,
  emoji_first: bool,
  emoji_only: bool,
  emoji_exact: bool,
  season: Option<law::Season>,
  variants: HashMap<String, Em>,
}

const OFFER_PART: [&str; 13] = [
  "room",
  "catalog",
  "emoji",
  "usage",
  "pop",
  "blocked",
  "suggestOwn",
  "favorites",
  "emojiFirst",
  "emojiOnly",
  "emojiExact",
  "season",
  "variants",
];

impl Surroundings {
  fn of(w: &World, part: &Map<String, Value>) -> Res<Surroundings> {
    let list = |k: &str| -> Res<Vec<Em>> { strs(part.get(k)).iter().map(|a| w.emote(a).cloned()).collect() };
    let nums = |k: &str| -> Option<HashMap<String, f64>> {
      part
        .get(k)
        .and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n))).collect())
    };
    let blocked = strs(part.get("blocked")).iter().map(|a| w.emote(a).map(law::key_of)).collect::<Res<HashSet<_>>>()?;
    Ok(Surroundings {
      catalog: list("catalog")?,
      emoji: list("emoji")?,
      usage: nums("usage").unwrap_or_default(),
      pop: nums("pop"),
      blocked,
      suggest_own: part.get("suggestOwn").and_then(Value::as_bool).unwrap_or(true),
      favorites: list("favorites")?,
      emoji_first: part.get("emojiFirst").and_then(Value::as_bool).unwrap_or(false),
      emoji_only: part.get("emojiOnly").and_then(Value::as_bool).unwrap_or(false),
      emoji_exact: part.get("emojiExact").and_then(Value::as_bool).unwrap_or(false),
      season: match part.get("season").and_then(Value::as_str) {
        None => None,
        Some(x) => Some(law::Season::parse(x).ok_or_else(|| format!("unknown season {x}"))?),
      },
      variants: match part.get("variants").and_then(Value::as_object) {
        None => HashMap::new(),
        Some(m) => m
          .iter()
          .map(|(name, a)| Ok((name.clone(), w.emote(a.as_str().unwrap_or(""))?.clone())))
          .collect::<Res<_>>()?,
      },
    })
  }
}

#[allow(clippy::too_many_arguments)] // the law's own lookups, each one a closure over the case
fn offer_ctx<'a>(
  w: &'a World,
  who: Option<&str>,
  room: Option<&str>,
  s: &'a Surroundings,
  usage: &'a dyn Fn(&str) -> f64,
  pop: &'a dyn Fn(&str) -> Option<f64>,
  blocked: &'a dyn Fn(&str) -> bool,
  variants: &'a law::VariantFn<'a, Em>,
) -> Res<OfferCtx<'a, Em>> {
  let own = w.person(who)?.ok_or("an offer needs a person")?;
  Ok(OfferCtx {
    room: w.room(room)?,
    own,
    globals: &w.globals,
    catalog: &s.catalog,
    emoji: &s.emoji,
    usage: Some(usage),
    pop: s.pop.as_ref().map(|_| pop),
    blocked: Some(blocked),
    suggest_own: s.suggest_own,
    favorites: &s.favorites,
    emoji_first: s.emoji_first,
    emoji_only: s.emoji_only,
    emoji_exact: s.emoji_exact,
    season: s.season,
    variants: Some(variants),
  })
}

fn offered(w: &World, list: &[law::Candidate<Em>]) -> Value {
  Value::Array(
    list
      .iter()
      .map(|c| {
        let mut m = Map::new();
        m.insert("emote".into(), w.alias(Some(c.emote)));
        m.insert("tier".into(), json!(c.tier.as_str()));
        m.insert("match".into(), json!(c.matched));
        if c.shadowed {
          m.insert("shadowed".into(), json!(true));
        }
        Value::Object(m)
      })
      .collect(),
  )
}

const KNOWN_KIND: [(&str, &[&str]); 5] = [
  ("read", &["kind", "name", "world", "room", "sender", "text", "tokens", "refs", "fold", "expect"]),
  ("session", &["kind", "name", "world", "who", "steps"]),
  (
    "offer",
    &[
      "kind",
      "name",
      "world",
      "room",
      "who",
      "typed",
      "catalog",
      "emoji",
      "usage",
      "pop",
      "blocked",
      "suggestOwn",
      "favorites",
      "emojiFirst",
      "emojiOnly",
      "emojiExact",
      "season",
      "variants",
      "limit",
      "expect",
    ],
  ),
  ("extend", &["kind", "name", "world", "who", "typed", "cursor", "prev", "next", "limit", "expect"]),
  (
    "browse",
    &[
      "kind",
      "name",
      "world",
      "room",
      "who",
      "recents",
      "usage",
      "blocked",
      "suggestOwn",
      "favorites",
      "season",
      "variants",
      "expect",
    ],
  ),
];
const STEP: [&str; 8] = ["room", "legs", "picks", "stored", "fold", "text", "textRepeat", "expect"];
const STEP_EXPECT: [&str; 10] =
  ["from", "refs", "tokens", "wire", "legWire", "wireIsText", "chips", "chipCp", "sent", "used"];

fn str_of<'a>(c: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
  c.get(k).and_then(Value::as_str)
}

fn run(file: &Map<String, Value>, c: &Value, seed: u32) -> Res<Value> {
  let c = obj(c, "case")?;
  let name = str_of(c, "name").unwrap_or("?");
  let kind = str_of(c, "kind").ok_or("a case without a kind")?;
  let allowed = KNOWN_KIND
    .iter()
    .find(|(k, _)| *k == kind)
    .map(|(_, f)| *f)
    .ok_or_else(|| format!("case kind \"{kind}\" is not one this runner understands"))?;
  known(c, allowed, name)?;
  let world = str_of(c, "world").ok_or("a case without a world")?;
  let raw = obj(file["worlds"].get(world).ok_or_else(|| format!("unknown world: {world}"))?, world)?;
  let mut rng = Rng(seed);
  let w = build_world(file, raw, &mut rng)?;

  match kind {
    "read" => {
      let text = str_of(c, "text").ok_or("read without text")?;
      let refs = refs_in(&w, c.get("refs"))?;
      let ctx = law::ReadCtx {
        room: w.room(str_of(c, "room"))?,
        refs: refs.as_ref(),
        sender: w.person(str_of(c, "sender"))?,
        globals: &w.globals,
        fold: c.get("fold").and_then(Value::as_bool).unwrap_or(false),
      };
      Ok(chips_out(&w, &law::read_line(text, &tokens_in(&w, c.get("tokens"))?, &ctx), true))
    }
    "session" => {
      let own = w.person(str_of(c, "who"))?.ok_or("a session needs a person")?;
      let mut out = Vec::new();
      for (i, s) in c["steps"].as_array().ok_or("session without steps")?.iter().enumerate() {
        let s = obj(s, "step")?;
        known(s, &STEP, &format!("{name} step {i}"))?;
        let expect = obj(&s["expect"], "expect")?;
        known(expect, &STEP_EXPECT, &format!("{name} step {i} expect"))?;
        let text = match s.get("textRepeat") {
          Some(r) => {
            vec![r[0].as_str().ok_or("textRepeat word")?; r[1].as_u64().ok_or("textRepeat count")? as usize].join(" ")
          }
          None => str_of(s, "text").ok_or("step without text")?.to_string(),
        };
        let picks: Option<Index<Em>> = match s.get("picks") {
          Some(p) => Some(
            obj(p, "picks")?
              .iter()
              .map(|(k, v)| w.emote(v.as_str().unwrap_or("")).map(|e| (k.clone(), e.clone())))
              .collect::<Res<_>>()?,
          ),
          None => None,
        };
        let legs: Vec<&Room<Em>> = strs(s.get("legs"))
          .iter()
          .map(|id| w.room(Some(id)).map(|r| r.expect("a leg is a room")))
          .collect::<Res<_>>()?;
        let ctx = SendCtx {
          room: w.room(str_of(s, "room"))?,
          legs: &legs,
          own,
          globals: &w.globals,
          picks: picks.as_ref(),
          fold: s.get("fold").and_then(Value::as_bool).unwrap_or(false),
          season: None,
        };
        let stored = refs_in(&w, s.get("stored"))?;
        let shipped = if s.get("stored").is_some_and(|v| !v.is_null()) {
          law::edit_line(stored.as_ref(), &text, &ctx)
        } else {
          law::send_line(&text, &ctx)
        };
        let mut got = Map::new();
        if let Some(from) = expect.get("from") {
          got.insert(
            "from".into(),
            Value::Object(
              obj(from, "from")?
                .keys()
                .map(|word| (word.clone(), law::send_word(word, &ctx).map_or(Value::Null, |h| json!(h.from.as_str()))))
                .collect(),
            ),
          );
        }
        got.insert("refs".into(), refs_out(&w, &shipped.refs));
        got.insert("tokens".into(), tokens_out(&w, &shipped.tokens));
        if expect.contains_key("wire") {
          got.insert(
            "wire".into(),
            Value::Object(shipped.wire.iter().map(|(p, t)| (p.as_str().to_string(), json!(t))).collect()),
          );
        }
        if expect.contains_key("legWire") {
          got.insert(
            "legWire".into(),
            Value::Object(shipped.leg_wire.iter().map(|(id, t)| (id.clone(), json!(t))).collect()),
          );
        }
        if expect.contains_key("wireIsText") {
          let hit: Vec<&str> = strs(expect.get("wireIsText"))
            .iter()
            .filter_map(|p| Platform::parse(p))
            .filter(|p| shipped.wire.get(p).is_some_and(|t| *t == text))
            .map(Platform::as_str)
            .collect();
          got.insert("wireIsText".into(), json!(hit));
        }
        got.insert("chips".into(), chips_out(&w, &shipped.chips, false));
        // where each chip stands in the TYPED text: the box keeps what was typed, whatever ships
        if expect.contains_key("chipCp") {
          got.insert("chipCp".into(), Value::Array(shipped.chips.iter().map(|d| json!([d.start, d.end])).collect()));
        }
        if expect.contains_key("sent") {
          got.insert("sent".into(), json!(shipped.sent));
        }
        if expect.contains_key("used") {
          got.insert("used".into(), json!(shipped.used));
        }
        out.push(Value::Object(got));
      }
      Ok(Value::Array(out))
    }
    "offer" => {
      let s = Surroundings::of(&w, c)?;
      let (usage, pop, blocked) = (
        |n: &str| s.usage.get(n).copied().unwrap_or(0.0),
        |l: &str| s.pop.as_ref().and_then(|p| p.get(l).copied()),
        |k: &str| s.blocked.contains(k),
      );
      let variants = |n: &str| s.variants.get(n);
      let ctx = offer_ctx(&w, str_of(c, "who"), str_of(c, "room"), &s, &usage, &pop, &blocked, &variants)?;
      let limit = c.get("limit").and_then(Value::as_u64).map(|n| n as usize);
      Ok(offered(&w, &law::offer(str_of(c, "typed").ok_or("offer without typed")?, &ctx, limit)))
    }
    "extend" => {
      let who = str_of(c, "who");
      let typed = str_of(c, "typed").ok_or("extend without typed")?;
      let (prev_part, next_part) = (obj(&c["prev"], "prev")?, obj(&c["next"], "next")?);
      known(prev_part, &OFFER_PART, &format!("{name} prev"))?;
      known(next_part, &OFFER_PART, &format!("{name} next"))?;
      let (ps, ns) = (Surroundings::of(&w, prev_part)?, Surroundings::of(&w, next_part)?);
      let (pu, pp, pb, pv) = (
        |n: &str| ps.usage.get(n).copied().unwrap_or(0.0),
        |l: &str| ps.pop.as_ref().and_then(|p| p.get(l).copied()),
        |k: &str| ps.blocked.contains(k),
        |n: &str| ps.variants.get(n),
      );
      let (nu, np, nb, nv) = (
        |n: &str| ns.usage.get(n).copied().unwrap_or(0.0),
        |l: &str| ns.pop.as_ref().and_then(|p| p.get(l).copied()),
        |k: &str| ns.blocked.contains(k),
        |n: &str| ns.variants.get(n),
      );
      let prev = law::offer(typed, &offer_ctx(&w, who, str_of(prev_part, "room"), &ps, &pu, &pp, &pb, &pv)?, None);
      let next = offer_ctx(&w, who, str_of(next_part, "room"), &ns, &nu, &np, &nb, &nv)?;
      let limit = c.get("limit").and_then(Value::as_u64).map(|n| n as usize);
      Ok(offered(
        &w,
        &law::extend_offer(&prev, c["cursor"].as_i64().ok_or("extend without cursor")?, typed, &next, limit),
      ))
    }
    _ => {
      let s = Surroundings::of(&w, c)?;
      let (usage, pop, blocked) = (
        |n: &str| s.usage.get(n).copied().unwrap_or(0.0),
        |l: &str| s.pop.as_ref().and_then(|p| p.get(l).copied()),
        |k: &str| s.blocked.contains(k),
      );
      let variants = |n: &str| s.variants.get(n);
      let ctx = offer_ctx(&w, str_of(c, "who"), str_of(c, "room"), &s, &usage, &pop, &blocked, &variants)?;
      let recents: Vec<String> =
        strs(c.get("recents")).iter().map(|a| w.emote(a).map(law::key_of)).collect::<Res<_>>()?;
      let b = law::browse(&ctx, &recents);
      let names = |l: &[law::Candidate<Em>]| Value::Array(l.iter().map(|x| w.alias(Some(x.emote))).collect());
      // a favorite says its tier: the same picture is the room's here and a pick somewhere else
      let pinned: Vec<Value> =
        b.favorite.iter().map(|x| json!({ "emote": w.alias(Some(x.emote)), "tier": x.tier.as_str() })).collect();
      Ok(
        json!({ "favorite": pinned, "recent": names(&b.recent), "room": names(&b.room), "own": names(&b.own), "global": names(&b.global) }),
      )
    }
  }
}

/// what a case must produce: its `expect`, in the shape `run` returns
fn expected(c: &Value) -> Value {
  if c["kind"] != "session" {
    return c["expect"].clone();
  }
  Value::Array(
    c["steps"]
      .as_array()
      .map(|v| v.as_slice())
      .unwrap_or_default()
      .iter()
      .map(|s| {
        Value::Object(
          STEP_EXPECT.iter().filter_map(|k| s["expect"].get(*k).map(|v| ((*k).to_string(), v.clone()))).collect(),
        )
      })
      .collect(),
  )
}

fn file() -> Map<String, Value> {
  match serde_json::from_str::<Value>(FILE).expect("the vector file is json") {
    Value::Object(m) => m,
    _ => panic!("the vector file is an object"),
  }
}

#[test]
fn the_vendored_file_has_a_known_hash() {
  // print it, so it can be compared with the site's `sha256sum shared/emote-law.vectors.json`
  let got = sha256(FILE.as_bytes());
  println!("emote-law.vectors.json sha256 {got}");
  // the pinned hash is written by scripts/sync-emote-vectors.sh from the site's
  // file: a hand-edited copy of the vectors no longer matches it
  assert_eq!(
    got,
    include_str!("emote-law.vectors.sha256").trim(),
    "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
  );
  assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn is_the_version_this_code_implements() {
  assert_eq!(file()["version"], json!(law::LAW_VERSION));
}

#[test]
fn names_every_case_once_and_covers_every_job() {
  let f = file();
  let cases = f["cases"].as_array().unwrap();
  let names: HashSet<&str> = cases.iter().filter_map(|c| c["name"].as_str()).collect();
  assert_eq!(names.len(), cases.len(), "two cases share a name");
  let kinds: HashSet<&str> = cases.iter().filter_map(|c| c["kind"].as_str()).collect();
  assert_eq!(kinds, KNOWN_KIND.iter().map(|(k, _)| *k).collect::<HashSet<_>>());
}

#[test]
fn every_case_passes_under_every_shuffle() {
  let f = file();
  known(&f, &["version", "about", "emotes", "worlds", "cases"], "the vector file").unwrap();
  let cases = f["cases"].as_array().unwrap();
  let mut failed = Vec::new();
  for c in cases {
    let want = expected(c);
    for seed in SHUFFLES {
      match run(&f, c, seed) {
        Ok(got) if got == want => {}
        Ok(got) => {
          failed.push(format!("{} (shuffle {seed})\n  want {want}\n  got  {got}", c["name"]));
          break;
        }
        Err(e) => {
          failed.push(format!("{} (shuffle {seed}): {e}", c["name"]));
          break;
        }
      }
    }
  }
  println!(
    "emote law: {}/{} cases pass under {} shuffles each",
    cases.len() - failed.len(),
    cases.len(),
    SHUFFLES.len()
  );
  assert!(failed.is_empty(), "{} case(s) failed:\n{}", failed.len(), failed.join("\n"));
}

#[test]
fn refuses_a_case_it_does_not_understand_instead_of_skipping_it() {
  let f = file();
  let err = |c: Value| run(&f, &c, 1).unwrap_err();
  assert!(err(json!({ "kind": "rank", "name": "x", "world": "main" })).contains("not one this runner understands"));
  assert!(err(json!({ "kind": "read", "name": "x", "world": "main", "room": null, "sender": null, "text": "a", "viewer": "me", "expect": [] })).contains("field \"viewer\""));
  assert!(err(json!({ "kind": "session", "name": "x", "world": "main", "who": "me", "steps": [{ "text": "a", "extra": 1, "expect": {} }] })).contains("field \"extra\""));
  assert!(err(json!({ "kind": "session", "name": "x", "world": "main", "who": "me", "steps": [{ "text": "a", "expect": { "colour": 1 } }] })).contains("field \"colour\""));
}
