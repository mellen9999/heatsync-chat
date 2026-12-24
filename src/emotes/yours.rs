// your emotes, kept on this device (the site's device-list.js, docs/planning/device-emotes-2026-12-21.md): the list
// of saved pictures with a name of your own for each, held in one file on this machine and never sent anywhere.
// signed out it is the whole list; signed in the account's emotes lead and this holds what you chose to keep here.
// the file is the list's own plain-text code (`list.rs`), so one parser reads the file, a pasted code and a backup.
// a file that will not read is kept whole beside it and the list reads as empty: it is never overwritten unseen.
// every change is written first; a write the disk refuses leaves the list as it was
use std::collections::HashMap;

use super::history::{self, History, RestoreWhy, SetWhy};
use super::list::{
  CODE_MAX, DecodeOpts, Entry, LIST_MAX, Prov, State, UnionOpts, decode_code, encode_code, free_word, is_word,
  plan_union,
};
use crate::net::ticketmint::ref_of;
use crate::store;

pub const FILE: &str = "emotelist";
// a file that would not read, kept as it was
const BAD: &str = "emotelist.bad";
// what undo, redo, removed and the named sets keep (history.rs): a second file, so the list's own stays a plain code
pub const TRAIL: &str = "emotelist-history";
const TRAIL_BAD: &str = "emotelist-history.bad";

/// the address a picture draws from, at the rung the catalogs already give this app (so a saved copy and a pick of
/// the same picture are one picture). a heatsync picture is `/e/<id>`, the form the ticket gate files it under
pub fn picture_url(e: &Entry) -> String {
  match e.p {
    Prov::SevenTv => format!("https://cdn.7tv.app/emote/{}/1x.webp", e.id),
    Prov::Bttv => format!("https://cdn.betterttv.net/emote/{}/1x.webp", e.id),
    Prov::Ffz => format!("https://cdn.frankerfacez.com/emote/{}/1", e.id),
    Prov::Hs => format!("https://cdn.heatsync.org/e/{}.webp", e.id),
  }
}

/// the list's record for an emote the app holds (its word and its picture), or None when no reference could carry it:
/// a platform's own emote, an emoji, a picture from anywhere but 7tv, bttv, ffz or heatsync
pub fn entry_of(name: &str, url: &str, zero_width: bool) -> Option<Entry> {
  let (provider, id) = ref_of(url)?;
  let raw = serde_json::json!({ "p": provider, "id": id, "n": name, "z": zero_width });
  super::list::clean_entry(&raw).map(|c| c.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Saved {
  /// kept, under this word
  Kept,
  /// the picture was already kept
  Have,
  /// the list is full: nothing was dropped to make room
  Full,
  /// no reference can carry it (a platform's own emote)
  Platform,
  /// the disk refused
  Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Renamed {
  Ok,
  Same,
  Taken,
  Bad,
  Missing,
  Failed,
}

#[derive(Default)]
pub struct Yours {
  entries: Vec<Entry>,
  // each entry's picture address, built once
  urls: Vec<Box<str>>,
  // word -> place, exact and lowercased (a list holds one word a picture whatever the case)
  exact: HashMap<Box<str>, usize>,
  folded: HashMap<String, usize>,
  // the trail of changes and the named sets
  trail: History,
}

/// what an undo or a redo did
#[derive(Debug, PartialEq, Eq)]
pub enum Moved {
  Done,
  Nothing,
  Failed,
}

/// what a restore did: the word the picture is back under, and whether that is not the word it had
#[derive(Debug, PartialEq, Eq)]
pub enum Restored {
  Back(String, bool),
  Gone,
  Have,
  Full,
  Failed,
}

/// what applying a set did
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
  Done { added: usize, have: usize, left: usize },
  Missing,
  Failed,
}

impl Yours {
  /// the file, read. the account's emotes and the usage ranking are never in it
  pub fn load() -> Self {
    let mut me = Self::load_list();
    me.trail = Self::load_trail();
    me
  }

  // the trail file, read. never trusted: what does not read is dropped, and text that is no state at all is kept
  // whole beside it, once, before anything can write over it
  fn load_trail() -> History {
    let Some(text) = store::read(TRAIL) else { return History::default() };
    let (h, bad) = history::decode_history(&text);
    if bad && store::read(TRAIL_BAD).is_none() {
      let _ = store::write(TRAIL_BAD, &text);
    }
    h
  }

  fn load_list() -> Self {
    let Some(text) = store::read(FILE) else { return Self::default() };
    let all = DecodeOpts { max_chars: CODE_MAX * 8, ..DecodeOpts::default() };
    match decode_code(&text, &all) {
      // one word a picture, whatever the file says: the same union a code goes through
      Ok(s) => Self::of(
        plan_union(&State::default(), &State { entries: s.entries, favs: vec![] }, &UnionOpts::default()).entries,
      ),
      Err(_) => {
        // never overwritten unseen: the text stays whole beside it, once
        if store::read(BAD).is_none() {
          let _ = store::write(BAD, &text);
        }
        Self::default()
      }
    }
  }

  fn of(entries: Vec<Entry>) -> Self {
    let urls = entries.iter().map(|e| picture_url(e).into()).collect();
    let exact = entries.iter().enumerate().map(|(i, e)| (e.word().into(), i)).collect();
    let folded = entries.iter().enumerate().map(|(i, e)| (e.word().to_lowercase(), i)).collect();
    Yours { entries, urls, exact, folded, trail: History::default() }
  }

  pub fn entries(&self) -> &[Entry] {
    &self.entries
  }

  pub fn len(&self) -> usize {
    self.entries.len()
  }

  pub fn is_empty(&self) -> bool {
    self.entries.is_empty()
  }

  /// the picture address of the nth entry
  pub fn url(&self, i: usize) -> &str {
    &self.urls[i]
  }

  /// the entry a typed word means: exact, or with the case setting the one whose lowercase is the word's
  pub fn word(&self, word: &str, fold: bool) -> Option<(usize, &Entry)> {
    let i = if fold { *self.folded.get(&word.to_lowercase())? } else { *self.exact.get(word)? };
    Some((i, &self.entries[i]))
  }

  /// the entry that holds this exact picture
  pub fn picture(&self, key: &str) -> Option<(usize, &Entry)> {
    self.entries.iter().enumerate().find(|(_, e)| e.key() == key)
  }

  /// the picture's own name behind the word `word` of yours, for a picture at this address (a pick of a saved word)
  pub fn real_of(&self, url: &str, word: &str) -> Option<&str> {
    let i = self.urls.iter().position(|u| &**u == url).or_else(|| self.at_url(url).map(|x| x.0))?;
    let e = &self.entries[i];
    (e.a.is_some() && e.word() == word).then_some(e.n.as_str())
  }

  /// the entry that holds the picture at this address, whatever size it was met at
  pub fn at_url(&self, url: &str) -> Option<(usize, &Entry)> {
    let (p, id) = ref_of(url)?;
    self.picture(&format!("{p}:{}", super::list::norm_id_of(p, &id)))
  }

  fn taken(&self, except: Option<usize>) -> std::collections::HashSet<String> {
    self.entries.iter().enumerate().filter(|(i, _)| Some(*i) != except).map(|(_, e)| e.word().to_lowercase()).collect()
  }

  // write `next`; the list changes only when the disk took it
  fn set(&mut self, next: Vec<Entry>) -> bool {
    let trail = history::record(&self.trail, &self.entries, &next);
    self.put(next, trail)
  }

  // the list and its trail, the list first: a trail the disk refused is only a missed undo, never a lost picture
  fn put(&mut self, next: Vec<Entry>, trail: History) -> bool {
    let text = encode_code(&State { entries: next.clone(), favs: vec![] });
    if store::write(FILE, &text).is_err() {
      return false;
    }
    *self = Self { trail, ..Self::of(next) };
    let _ = store::write(TRAIL, &history::encode_history(&self.trail));
    true
  }

  // the trail alone (a set made or dropped)
  fn put_trail(&mut self, trail: History) -> bool {
    if store::write(TRAIL, &history::encode_history(&trail)).is_err() {
      return false;
    }
    self.trail = trail;
    true
  }

  /// keep a picture. a word another saved picture holds is not taken from it: the new one comes in as `name2` (a
  /// loss of nothing, the rule a sign-in union holds). `take_word` is a pick you sent, the latest choice: it takes
  /// the word and the picture that held it keeps its place under `name2`
  pub fn save(&mut self, name: &str, url: &str, zero_width: bool, take_word: bool) -> (Saved, Option<String>) {
    let Some(entry) = entry_of(name, url, zero_width) else { return (Saved::Platform, None) };
    if let Some((_, have)) = self.picture(&entry.key()) {
      return (Saved::Have, Some(have.word().to_owned()));
    }
    if self.entries.len() >= LIST_MAX {
      return (Saved::Full, None);
    }
    let taken = self.taken(None);
    let mut list = self.entries.clone();
    let mut out = entry;
    if taken.contains(&out.n.to_lowercase()) {
      if take_word {
        if let Some(h) = list.iter().position(|x| x.word().to_lowercase() == out.n.to_lowercase()) {
          let spare = free_word(&taken, list[h].word());
          list[h] = list[h].named(&spare);
        }
      } else {
        let got = free_word(&taken, &out.n);
        out = out.named(&got);
      }
    }
    let word = out.word().to_owned();
    list.push(out);
    if self.set(list) { (Saved::Kept, Some(word)) } else { (Saved::Failed, None) }
  }

  /// take a picture off the list; true when it was there and is gone
  pub fn remove(&mut self, key: &str) -> bool {
    let next: Vec<Entry> = self.entries.iter().filter(|e| e.key() != key).cloned().collect();
    next.len() != self.entries.len() && self.set(next)
  }

  /// give a saved picture a word of your own (naming it what the picture is called clears it)
  pub fn rename(&mut self, key: &str, word: &str) -> Renamed {
    let Some(at) = self.entries.iter().position(|e| e.key() == key) else { return Renamed::Missing };
    let w = word.trim();
    if !is_word(w) {
      return Renamed::Bad;
    }
    if w == self.entries[at].word() {
      return Renamed::Same;
    }
    if self.taken(Some(at)).contains(&w.to_lowercase()) {
      return Renamed::Taken;
    }
    let mut list = self.entries.clone();
    list[at] = list[at].named(w);
    if self.set(list) { Renamed::Ok } else { Renamed::Failed }
  }

  /// replace the whole list (a sign-in's remainder, a pasted code's result); false = the disk refused
  pub fn replace(&mut self, entries: Vec<Entry>) -> bool {
    self.set(entries)
  }

  /// entries left for the account (a sign-in's remainder): they are not this device's to bring back, so what the
  /// trail kept of them goes too. sets stay
  pub fn leave(&mut self, rest: Vec<Entry>) -> bool {
    let left = rest.len() != self.entries.len();
    let trail = if left { history::forget_trail(&self.trail) } else { self.trail.clone() };
    self.put(rest, trail)
  }

  /// put the last change back (`again` = redo: do again what an undo put back)
  pub fn step(&mut self, again: bool) -> Moved {
    let got = if again { history::redo(&self.trail, &self.entries) } else { history::undo(&self.trail, &self.entries) };
    let Some(s) = got else { return Moved::Nothing };
    if self.put(s.entries, s.h) { Moved::Done } else { Moved::Failed }
  }

  /// the pictures that left the list lately, newest first
  pub fn removed(&self) -> &[Entry] {
    &self.trail.removed
  }

  /// a removed picture back on the list, by the word it had (any case)
  pub fn restore(&mut self, word: &str) -> Restored {
    let want = word.to_lowercase();
    let Some(key) = self.trail.removed.iter().find(|e| e.word().to_lowercase() == want).map(Entry::key) else {
      return Restored::Gone;
    };
    match history::restore(&self.trail, &self.entries, &key, Some(LIST_MAX)) {
      Ok(r) => {
        let (word, renamed) = (r.word, r.renamed);
        if self.put(r.step.entries, r.step.h) { Restored::Back(word, renamed) } else { Restored::Failed }
      }
      Err(RestoreWhy::Gone) => Restored::Gone,
      Err(RestoreWhy::Have) => Restored::Have,
      Err(RestoreWhy::Full) => Restored::Full,
    }
  }

  /// the named sets, in the order they were made
  pub fn sets(&self) -> Vec<&str> {
    self.trail.sets.iter().map(|s| s.name.as_str()).collect()
  }

  /// keep the list as a named set
  pub fn save_set(&mut self, name: &str) -> Result<String, Option<SetWhy>> {
    let next = history::save_set(&self.trail, &self.entries, name).map_err(Some)?;
    let kept = next.sets.last().map(|s| s.name.clone()).unwrap_or_default();
    if self.put_trail(next) { Ok(kept) } else { Err(None) }
  }

  /// add a set's pictures to the list (a union: nothing is replaced)
  pub fn apply_set(&mut self, name: &str) -> Applied {
    let Some(a) = history::apply_set(&self.trail, &self.entries, name, Some(LIST_MAX)) else { return Applied::Missing };
    let (added, have, left) = (a.added, a.have, a.left);
    if self.put(a.step.entries, a.step.h) { Applied::Done { added, have, left } } else { Applied::Failed }
  }

  /// forget a set; the pictures it named stay where they are
  pub fn delete_set(&mut self, name: &str) -> Option<bool> {
    let (found, next) = history::delete_set(&self.trail, name);
    if !found {
      return None;
    }
    Some(self.put_trail(next))
  }
}

#[cfg(test)]
impl Yours {
  // a list whose pictures sit at the addresses a test names (the law's vectors use ids no cdn holds)
  pub fn staged(rows: Vec<(Entry, String)>) -> Self {
    let (entries, urls): (Vec<Entry>, Vec<String>) = rows.into_iter().unzip();
    let mut y = Self::of(entries);
    y.urls = urls.into_iter().map(Into::into).collect();
    y
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const CAT: &str = "https://cdn.7tv.app/emote/60ae958e229664e8667aea38/1x.webp";
  const DOG: &str = "https://cdn.7tv.app/emote/60ae958e229664e8667aea39/1x.webp";

  fn words(y: &Yours) -> Vec<String> {
    y.entries().iter().map(|e| e.word().to_owned()).collect()
  }

  // a save keeps the picture under its name, the file reads back the same, a second save of the picture is no second entry
  #[test]
  fn a_save_survives_a_restart_and_a_second_save_is_the_same_picture() {
    let mut y = Yours::load();
    assert_eq!(y.save("zzcatLol", CAT, false, false), (Saved::Kept, Some("zzcatLol".into())));
    assert_eq!(y.save("other", CAT, false, false), (Saved::Have, Some("zzcatLol".into())));
    assert_eq!(words(&Yours::load()), ["zzcatLol"]);
    assert_eq!(y.url(0), CAT);
    assert_eq!(y.word("zzcatLol", false).map(|x| x.0), Some(0));
    assert!(y.word("zzcatlol", false).is_none() && y.word("zzcatlol", true).is_some());
  }

  // a name taken by another picture: a typed save gets the first free word; a sent pick takes the word and the
  // picture that held it keeps its place under a spare one
  #[test]
  fn a_taken_name_gets_a_free_word_or_is_taken_over() {
    let mut y = Yours::load();
    y.save("zzcatLol", CAT, false, false);
    assert_eq!(y.save("zzcatLol", DOG, false, false).1.as_deref(), Some("zzcatLol2"));
    let mut z = Yours::load();
    z.replace(vec![]);
    z.save("zzcatLol", CAT, false, false);
    assert_eq!(z.save("zzcatLol", DOG, false, true).1.as_deref(), Some("zzcatLol"));
    assert_eq!(words(&z), ["zzcatLol2", "zzcatLol"]);
  }

  // a word of your own: set, read back as the typed word, cleared by naming it what the picture is called
  #[test]
  fn a_rename_is_a_word_of_your_own_and_the_picture_keeps_its_name() {
    let mut y = Yours::load();
    y.save("zzcatLol", CAT, false, false);
    y.save("zzdogLol", DOG, false, false);
    let key = y.entries()[0].key();
    assert_eq!(y.rename(&key, "kek"), Renamed::Ok);
    assert_eq!((y.entries()[0].word(), y.entries()[0].n.as_str()), ("kek", "zzcatLol"));
    assert_eq!(y.rename(&key, "zzdogLol"), Renamed::Taken);
    assert_eq!(y.rename(&key, "two words"), Renamed::Bad);
    assert_eq!(y.rename(&key, "kek"), Renamed::Same);
    assert_eq!(y.rename(&key, "zzcatLol"), Renamed::Ok);
    assert!(y.entries()[0].a.is_none());
    assert_eq!(y.rename("7tv:nope", "x"), Renamed::Missing);
  }

  #[test]
  fn a_remove_takes_the_picture_off_the_list_and_the_file() {
    let mut y = Yours::load();
    y.save("zzcatLol", CAT, false, false);
    let key = y.entries()[0].key();
    assert!(y.remove(&key) && !y.remove(&key));
    assert!(Yours::load().is_empty());
  }

  // a platform's own emote has no reference that can carry it
  #[test]
  fn a_platform_emote_is_not_saved() {
    let mut y = Yours::load();
    let twitch = "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0";
    assert_eq!(y.save("KappaRare", twitch, false, false).0, Saved::Platform);
    assert!(y.is_empty());
  }

  // the list is full: nothing is dropped to make room
  #[test]
  fn a_full_list_refuses_a_save_and_drops_nothing() {
    let mut y = Yours::load();
    let all: Vec<Entry> = (0..LIST_MAX)
      .map(|i| entry_of(&format!("e{i}"), &format!("https://cdn.7tv.app/emote/{i:024x}/1x.webp"), false).unwrap())
      .collect();
    assert!(y.replace(all));
    assert_eq!(y.save("zzcatLol", CAT, false, false).0, Saved::Full);
    assert_eq!(y.len(), LIST_MAX);
  }

  // a file that will not read is kept whole beside the list and never overwritten unseen
  #[test]
  fn a_file_that_will_not_read_is_kept_and_the_list_starts_empty() {
    store::write(FILE, "this is not a list").unwrap();
    let y = Yours::load();
    assert!(y.is_empty());
    assert_eq!(store::read(BAD).as_deref(), Some("this is not a list"));
  }
}
