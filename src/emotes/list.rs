//! your emotes: the list that lives on a device, and the three things done to it that every client must do the
//! same way. a port of the site's `shared/emote-list.ts`; `emote-list.vectors.json` is the contract, vendored
//! byte for byte (scripts/sync-emote-vectors.sh) and run by `tests_list.rs`.
//!
//!   clean   what a record may hold                         `clean_entry` / `clean_list`
//!   union   a list meets another (sign-in, a pasted code)  `plan_union`
//!   code    the list as one line of plain text             `encode_code` / `decode_code`, `crc32`
//!
//! one record per saved picture: `p` provider, `id` (the provider's id, or the heatsync hash), `n` the picture's
//! own name, `a` your private alias (only when it differs), `z` zero-width. no url (the address is built from
//! `p` + `id`, so a hostile list can never point the app at another host), no clock, no user id. the word you
//! type for an entry is `a ?? n`.
//!
//! pure: no io, no clock, no network. the rules the site's code counts in are kept exactly: a word is at most 50
//! UTF-16 code units, a case fold is Unicode lowercase, the checksum is the zlib crc over utf-8, keys sort as ASCII

use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const LIST_MAX: usize = 5000;
pub const FAV_MAX: usize = 32;
/// the longest a name or alias may be: the ticket gate drops a longer one
pub const NAME_MAX: usize = 50;
pub const CODE_MAX: usize = 200_000;
pub const CODE_PREFIX: &str = "hsl1";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Prov {
  SevenTv,
  Bttv,
  Ffz,
  Hs,
}

impl Prov {
  pub fn name(self) -> &'static str {
    match self {
      Prov::SevenTv => "7tv",
      Prov::Bttv => "bttv",
      Prov::Ffz => "ffz",
      Prov::Hs => "hs",
    }
  }

  fn letter(self) -> char {
    match self {
      Prov::SevenTv => '7',
      Prov::Bttv => 'b',
      Prov::Ffz => 'f',
      Prov::Hs => 'h',
    }
  }

  pub fn parse(s: &str) -> Option<Prov> {
    match s {
      "7tv" => Some(Prov::SevenTv),
      "bttv" => Some(Prov::Bttv),
      "ffz" => Some(Prov::Ffz),
      "hs" => Some(Prov::Hs),
      _ => None,
    }
  }

  fn of_letter(s: &str) -> Option<Prov> {
    match s {
      "7" => Some(Prov::SevenTv),
      "b" => Some(Prov::Bttv),
      "f" => Some(Prov::Ffz),
      "h" => Some(Prov::Hs),
      _ => None,
    }
  }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
  pub p: Prov,
  pub id: String,
  /// the picture's own name
  pub n: String,
  /// your alias; only present when it differs from `n`
  pub a: Option<String>,
  /// a zero-width (overlay) emote
  pub z: bool,
}

impl Entry {
  /// the picture: `provider:id`
  pub fn key(&self) -> String {
    format!("{}:{}", self.p.name(), self.id)
  }

  /// the word you type for it
  pub fn word(&self) -> &str {
    self.a.as_deref().unwrap_or(&self.n)
  }

  /// the same picture under another word of yours (its own name when that is the word)
  pub fn named(&self, word: &str) -> Entry {
    Entry { a: (word != self.n).then(|| word.to_owned()), ..self.clone() }
  }
}

/// the whole list: the saved pictures, then the favorites as picture keys (`p:id`) in pinned order
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct State {
  pub entries: Vec<Entry>,
  pub favs: Vec<String>,
}

// ── words ────────────────────────────────────────────────────────────────────

/// javascript's `\s`: the site's code splits and strips on it, so the port must too
pub fn is_space(c: char) -> bool {
  crate::law::is_space(c)
}

pub fn utf16(s: &str) -> usize {
  s.encode_utf16().count()
}

/// a word you can type as one token: not empty, no whitespace or control character, at most NAME_MAX UTF-16 units
pub fn is_word(s: &str) -> bool {
  let n = utf16(s);
  n > 0 && n <= NAME_MAX && !s.chars().any(|c| is_space(c) || c <= '\u{1f}' || c == '\u{7f}')
}

fn fold(s: &str) -> String {
  s.to_lowercase()
}

fn id_ok(p: Prov, id: &str) -> bool {
  let hex = |lo, hi| (lo..=hi).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit());
  match p {
    // a 7tv ULID (crockford: no I L O U), or a 24-hex id
    Prov::SevenTv => {
      hex(24, 24)
        || (id.len() == 26
          && id.bytes().all(|b| {
            b.is_ascii_digit()
              || matches!(b.to_ascii_uppercase(), b'A'..=b'H' | b'J' | b'K' | b'M' | b'N' | b'P'..=b'T' | b'V'..=b'Z')
          }))
    }
    Prov::Bttv => hex(24, 24),
    Prov::Ffz => (1..=9).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()),
    Prov::Hs => hex(8, 64),
  }
}

/// one spelling per id: hex ids lowercase, a 7tv ULID uppercase, so one picture is one key
fn norm_id(p: Prov, id: &str) -> String {
  match p {
    Prov::Ffz => id.to_owned(),
    Prov::SevenTv if id.len() == 26 => id.to_ascii_uppercase(),
    _ => id.to_ascii_lowercase(),
  }
}

/// the key's spelling of an id, for a provider named as text (`7tv`, `bttv`...): what `Entry::key` holds
pub fn norm_id_of(provider: &str, id: &str) -> String {
  Prov::parse(provider).map_or_else(|| id.to_owned(), |p| norm_id(p, id))
}

// ── clean ────────────────────────────────────────────────────────────────────

/// one record, or None when it is not a saved picture. names are any one word; a bad alias is dropped and the
/// picture kept (a picture is never lost for a spare name; the bool says one was); a platform provider is no entry;
/// an alias equal to the name is no alias
pub fn clean_entry(raw: &Value) -> Option<(Entry, bool)> {
  let r = raw.as_object()?;
  let p = r.get("p")?.as_str().and_then(Prov::parse)?;
  let id = r.get("id")?.as_str().filter(|id| id_ok(p, id))?;
  let n = r.get("n")?.as_str().filter(|n| is_word(n))?;
  let mut entry = Entry { p, id: norm_id(p, id), n: n.to_owned(), a: None, z: false };
  let mut dropped = false;
  match r.get("a") {
    None | Some(Value::Null) => {}
    Some(Value::String(s)) if s.is_empty() => {}
    Some(Value::String(s)) if is_word(s) => entry.a = (s != n).then(|| s.clone()),
    Some(_) => dropped = true,
  }
  entry.z = r.get("z") == Some(&Value::Bool(true));
  Some((entry, dropped))
}

#[cfg(test)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Dropped {
  /// not a saved picture
  pub invalid: usize,
  /// a second record of a picture the list already holds (the first stays)
  pub duplicate: usize,
  /// an alias that was no word: the picture stays without it
  pub aliases: usize,
  /// past the guard: the list is full
  pub over: usize,
}

/// a list as stored, cleaned. the guard stops the list at `max`; what is past it is counted, never evicting
#[cfg(test)]
pub fn clean_list(raw: &Value, max: usize) -> (Vec<Entry>, Dropped) {
  let mut dropped = Dropped::default();
  let mut entries = Vec::new();
  let mut seen = HashSet::new();
  for item in raw.as_array().map_or(&[][..], Vec::as_slice) {
    let Some((e, alias)) = clean_entry(item) else {
      dropped.invalid += 1;
      continue;
    };
    let k = e.key();
    if seen.contains(&k) {
      dropped.duplicate += 1;
      continue;
    }
    if entries.len() >= max {
      dropped.over += 1;
      continue;
    }
    seen.insert(k);
    if alias {
      dropped.aliases += 1;
    }
    entries.push(e);
  }
  (entries, dropped)
}

/// entries already clean, each picture once and at most `max`
pub fn dedupe(entries: &[Entry], max: usize) -> Vec<Entry> {
  let mut seen = HashSet::new();
  let mut out = Vec::new();
  for e in entries {
    if out.len() >= max {
      break;
    }
    if seen.insert(e.key()) {
      out.push(e.clone());
    }
  }
  out
}

/// favorites as picture keys: refable pictures only, each once, in order, at most `max`
pub fn clean_favs(raw: &[String], max: usize) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  for k in raw {
    let Some((p, id)) = k.split_once(':') else { continue };
    let Some(p) = Prov::parse(p) else { continue };
    if !id_ok(p, id) {
      continue;
    }
    let key = format!("{}:{}", p.name(), norm_id(p, id));
    if !out.contains(&key) {
      out.push(key);
    }
  }
  out.truncate(max);
  out
}

#[cfg(test)]
impl State {
  /// a state as the vector file and a stored file give it: `{entries, favs}`, neither trusted
  pub fn from_json(v: &Value, max: usize, max_favs: usize) -> State {
    let favs: Vec<String> = v
      .get("favs")
      .and_then(Value::as_array)
      .map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_owned)).collect())
      .unwrap_or_default();
    let entries = clean_list(v.get("entries").unwrap_or(&Value::Null), max).0;
    State { entries, favs: clean_favs(&favs, max_favs) }
  }
}

// ── union ────────────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Note {
  /// the same picture on both sides, called two things: the held list's word stays, this alias is spare
  AliasDropped { key: String, kept: String, dropped: String },
  /// another picture already holds the word: this entry took the first free `word2`, `word3`... as its alias
  Renamed { key: String, wanted: String, got: String },
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Counts {
  pub found: usize,
  pub have: usize,
  pub add: usize,
  pub renamed: usize,
  pub alias_dropped: usize,
  pub left: usize,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Plan {
  /// the list after the union: the held list as it was, then what was new, in the other list's order
  pub entries: Vec<Entry>,
  /// what is new to the held list, with the alias it ends up under: what a sign-in posts
  pub post: Vec<Entry>,
  /// what did not fit under the guard: it stays where it came from
  pub left: Vec<Entry>,
  pub favs: Vec<String>,
  /// favorites that did not fit (32, or the byte budget): they stay where they came from
  pub favs_left: Vec<String>,
  pub notes: Vec<Note>,
  pub counts: Counts,
}

pub struct UnionOpts<'a> {
  /// the guard on the list
  pub max: usize,
  /// favorites kept
  pub max_favs: usize,
  /// the favorites' byte budget, with `size` saying what one costs; None = no byte rule
  pub max_bytes: Option<usize>,
  pub size: Option<&'a dyn Fn(&str) -> usize>,
}

impl Default for UnionOpts<'_> {
  fn default() -> Self {
    UnionOpts { max: LIST_MAX, max_favs: FAV_MAX, max_bytes: None, size: None }
  }
}

/// `word2`, `word3`... the first not taken, cut so it still fits NAME_MAX
pub fn free_word(taken: &HashSet<String>, word: &str) -> String {
  let chars: Vec<char> = word.chars().collect();
  for i in 2.. {
    let suffix = i.to_string();
    let mut base = chars.clone();
    while base.iter().collect::<String>().encode_utf16().count() + suffix.len() > NAME_MAX {
      base.pop();
    }
    let cand = format!("{}{suffix}", base.iter().collect::<String>());
    if !taken.contains(&fold(&cand)) {
      return cand;
    }
  }
  unreachable!()
}

/// the held list meets another (the account's meets this device's at sign-in; a pasted code is another device).
/// in order: the same picture on both sides is one entry; its name is the held list's (the other's spare alias is
/// dropped and listed); a different picture with the same word (any case) takes the first free `word2`, `word3`...
/// keeping its own name; a picture on one side only is kept (a union, never a replace); favorites: the held list's
/// order first, then the other's new ones, up to the count and byte budget; usage and recents never merge; and a
/// retry answers the same entries and posts nothing. both sides are cleaned first: neither is trusted
pub fn plan_union(held: &State, other: &State, opts: &UnionOpts) -> Plan {
  let side = opts.max.max(LIST_MAX);
  let a = dedupe(&held.entries, side);
  let d = dedupe(&other.entries, side);
  let mut by_key: HashMap<String, usize> = HashMap::new();
  let mut taken: HashSet<String> = HashSet::new();
  for (i, e) in a.iter().enumerate() {
    by_key.insert(e.key(), i);
    taken.insert(fold(e.word()));
  }
  let mut entries = a.clone();
  let (mut post, mut left, mut notes) = (Vec::new(), Vec::new(), Vec::new());
  let (mut have, mut renamed, mut alias_dropped) = (0, 0, 0);
  for e in &d {
    let k = e.key();
    if let Some(&i) = by_key.get(&k) {
      have += 1;
      let mine = &entries[i];
      if mine.word() != e.word() {
        alias_dropped += 1;
        notes.push(Note::AliasDropped { key: k, kept: mine.word().to_owned(), dropped: e.word().to_owned() });
      }
      continue;
    }
    if entries.len() >= opts.max {
      left.push(e.clone());
      continue;
    }
    let mut out = e.clone();
    if taken.contains(&fold(e.word())) {
      let got = free_word(&taken, e.word());
      out = Entry { p: e.p, id: e.id.clone(), n: e.n.clone(), a: (got != e.n).then(|| got.clone()), z: e.z };
      renamed += 1;
      notes.push(Note::Renamed { key: k.clone(), wanted: e.word().to_owned(), got });
    }
    taken.insert(fold(out.word()));
    by_key.insert(k, entries.len());
    entries.push(out.clone());
    post.push(out);
  }
  let (mut favs, mut favs_left) = (Vec::new(), Vec::new());
  let mut seen = HashSet::new();
  let mut bytes = 0usize;
  let all = clean_favs(&held.favs, usize::MAX).into_iter().chain(clean_favs(&other.favs, usize::MAX));
  for k in all {
    if !seen.insert(k.clone()) {
      continue;
    }
    let cost = opts.size.map_or(0, |f| f(&k));
    if favs.len() < opts.max_favs && opts.max_bytes.is_none_or(|m| bytes + cost <= m) {
      bytes += cost;
      favs.push(k);
    } else {
      favs_left.push(k);
    }
  }
  let counts = Counts { found: d.len(), have, add: post.len(), renamed, alias_dropped, left: left.len() };
  Plan { entries, post, left, favs, favs_left, notes, counts }
}

// ── code ─────────────────────────────────────────────────────────────────────

/// CRC-32 (IEEE 802.3, the zlib one) of a string's utf-8 bytes, as 8 lowercase hex digits
pub fn crc32(text: &str) -> String {
  let mut crc = 0xffff_ffffu32;
  for &b in text.as_bytes() {
    crc ^= u32::from(b);
    for _ in 0..8 {
      crc = if crc & 1 == 1 { 0xedb8_8320 ^ (crc >> 1) } else { crc >> 1 };
    }
  }
  format!("{:08x}", crc ^ 0xffff_ffff)
}

/// percent-encode every utf-8 byte except [A-Za-z0-9_-], so ":" ";" "|" "=" "%" and a space can never break the code
fn esc(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  for &b in s.as_bytes() {
    if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
      out.push(b as char);
    } else {
      out.push_str(&format!("%{b:02X}"));
    }
  }
  out
}

/// the text back, or None when it is not percent-encoded utf-8. a leading byte order mark goes, as a decoder drops it
fn unesc(s: &str) -> Option<String> {
  let raw = s.as_bytes();
  let mut bytes = Vec::with_capacity(raw.len());
  let mut i = 0;
  while i < raw.len() {
    if raw[i] == b'%' {
      let hex = raw.get(i + 1..i + 3).filter(|h| h.iter().all(u8::is_ascii_hexdigit))?;
      bytes.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
      i += 3;
    } else {
      bytes.push(raw[i]);
      i += 1;
    }
  }
  let text = String::from_utf8(bytes).ok()?;
  Some(match text.strip_prefix('\u{feff}') {
    Some(rest) => rest.to_owned(),
    None => text,
  })
}

/// the list as one line of text: `hsl1.<crc>.<body>`, body `s=<entries>|f=<keys>`. entries sorted by key in code
/// point order (one list is one code), favorites in pinned order. names and aliases are percent-encoded; trailing
/// empty fields are dropped (`7:id:KEKW:kek:z`, `7:id:KEKW::z`, `b:id:Pog`). the input is cleaned first
pub fn encode_code(state: &State) -> String {
  let entries = dedupe(&state.entries, usize::MAX);
  let mut rows: Vec<(String, String)> = entries
    .iter()
    .map(|e| {
      let mut f = vec![
        e.p.letter().to_string(),
        e.id.clone(),
        esc(&e.n),
        e.a.as_deref().map(esc).unwrap_or_default(),
        if e.z { "z".into() } else { String::new() },
      ];
      while f.last().is_some_and(String::is_empty) {
        f.pop();
      }
      (format!("{}:{}", e.p.letter(), e.id), f.join(":"))
    })
    .collect();
  rows.sort_by(|x, y| x.0.cmp(&y.0));
  let keys: Vec<String> = clean_favs(&state.favs, FAV_MAX)
    .iter()
    .filter_map(|k| {
      let (p, id) = k.split_once(':')?;
      Some(format!("{}:{id}", Prov::parse(p)?.letter()))
    })
    .collect();
  let body = format!("s={}|f={}", rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>().join(";"), keys.join(";"));
  format!("{CODE_PREFIX}.{}.{body}", crc32(&body))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CodeError {
  NotCode,
  Cut,
  Newer,
  Big,
}

impl CodeError {
  /// the locale key of the plain sentence for it
  pub fn key(self) -> &'static str {
    match self {
      CodeError::NotCode => "emotes.yours.code_not",
      CodeError::Cut => "emotes.yours.code_cut",
      CodeError::Newer => "emotes.yours.code_newer",
      CodeError::Big => "emotes.yours.code_big",
    }
  }
}

#[derive(Clone, Copy, Debug)]
pub struct DecodeOpts {
  pub max_chars: usize,
  pub max_entries: usize,
  pub max_favs: usize,
}

impl Default for DecodeOpts {
  fn default() -> Self {
    DecodeOpts { max_chars: CODE_MAX, max_entries: LIST_MAX, max_favs: FAV_MAX }
  }
}

// names a javascript object answers to, so the site's lookup of a provider letter reads them as "something"
const OBJECT_NAMES: [&str; 12] = [
  "constructor",
  "__proto__",
  "toString",
  "valueOf",
  "hasOwnProperty",
  "isPrototypeOf",
  "propertyIsEnumerable",
  "toLocaleString",
  "__defineGetter__",
  "__defineSetter__",
  "__lookupGetter__",
  "__lookupSetter__",
];

/// a provider letter: Ok(Some) a provider, Ok(None) a letter this version does not know
fn letter(s: &str) -> Result<Prov, CodeError> {
  match Prov::of_letter(s) {
    Some(p) => Ok(p),
    None if OBJECT_NAMES.contains(&s) => Err(CodeError::NotCode),
    None => Err(CodeError::Newer),
  }
}

/// a pasted code, read. whitespace and line breaks go first (chat apps wrap), then the checksum must match: a
/// mangled paste is caught, never guessed. an unknown prefix, section, provider letter or flag fails, it never
/// skips. a code over `max_chars` characters, 5,000 entries or 32 favorites is refused. nothing here asks a network
pub fn decode_code(text: &str, opts: &DecodeOpts) -> Result<State, CodeError> {
  if utf16(text) > opts.max_chars.saturating_mul(2) {
    return Err(CodeError::Big);
  }
  let t: String = text.chars().filter(|c| !is_space(*c)).collect();
  if utf16(&t) > opts.max_chars {
    return Err(CodeError::Big);
  }
  let digits = t.strip_prefix("hsl").map_or("", |r| &r[..r.bytes().take_while(u8::is_ascii_digit).count()]);
  let after = t.strip_prefix("hsl").map_or("", |r| &r[digits.len()..]);
  if digits.is_empty() || !after.starts_with('.') {
    return Err(CodeError::NotCode);
  }
  if digits != "1" {
    // a later version when the number is past one; "0" and "01" are no code at all
    let n = digits.trim_start_matches('0');
    return Err(if n.is_empty() || n == "1" { CodeError::NotCode } else { CodeError::Newer });
  }
  let rest = &after[1..];
  let (sum, body) = match rest.split_once('.') {
    Some((s, b)) if s.len() == 8 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => (s, b),
    _ => return Err(CodeError::Cut),
  };
  if crc32(body) != sum {
    return Err(CodeError::Cut);
  }
  if !body.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-%:;|=".contains(&b)) {
    return Err(CodeError::NotCode);
  }
  let (mut rows, mut keys): (Option<Vec<&str>>, Option<Vec<&str>>) = (None, None);
  for section in body.split('|') {
    if section.as_bytes().get(1) != Some(&b'=') || section.as_bytes()[0] == b'=' {
      return Err(CodeError::NotCode);
    }
    let list: Vec<&str> = if section.len() == 2 { Vec::new() } else { section[2..].split(';').collect() };
    match section.as_bytes()[0] {
      b's' if rows.is_none() => rows = Some(list),
      b'f' if keys.is_none() => keys = Some(list),
      b's' | b'f' => return Err(CodeError::NotCode),
      _ => return Err(CodeError::Newer),
    }
  }
  if rows.as_ref().map_or(0, Vec::len) > opts.max_entries || keys.as_ref().map_or(0, Vec::len) > opts.max_favs {
    return Err(CodeError::Big);
  }
  let mut entries: Vec<Entry> = Vec::new();
  let mut seen = HashSet::new();
  for row in rows.unwrap_or_default() {
    let f: Vec<&str> = row.split(':').collect();
    if !(3..=5).contains(&f.len()) {
      return Err(CodeError::NotCode);
    }
    let p = letter(f[0])?;
    if f.get(4).is_some_and(|x| !x.is_empty() && *x != "z") {
      return Err(CodeError::Newer);
    }
    let n = unesc(f[2]).ok_or(CodeError::NotCode)?;
    let a = match f.get(3) {
      None | Some(&"") => None,
      Some(s) => Some(unesc(s).ok_or(CodeError::NotCode)?),
    };
    let mut raw = serde_json::json!({ "p": p.name(), "id": f[1], "n": n, "z": f.get(4) == Some(&"z") });
    if let Some(a) = a {
      raw["a"] = Value::String(a);
    }
    // a code the encoder made holds only clean records: one that does not was made by something else
    let Some((e, false)) = clean_entry(&raw) else { return Err(CodeError::NotCode) };
    if !seen.insert(e.key()) {
      return Err(CodeError::NotCode);
    }
    entries.push(e);
  }
  let mut favs: Vec<String> = Vec::new();
  for k in keys.unwrap_or_default() {
    let f: Vec<&str> = k.split(':').collect();
    if f.len() != 2 {
      return Err(CodeError::NotCode);
    }
    let p = letter(f[0])?;
    if !id_ok(p, f[1]) {
      return Err(CodeError::NotCode);
    }
    let key = format!("{}:{}", p.name(), norm_id(p, f[1]));
    if favs.contains(&key) {
      return Err(CodeError::NotCode);
    }
    favs.push(key);
  }
  Ok(State { entries, favs })
}
