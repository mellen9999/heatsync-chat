// the emotes you pinned. the account carries the 32 most recently used: heatsync.org's synced setting `emoteFavorites`,
// the one the site and the extension keep (GET / PUT /api/settings), so a pin made anywhere is here and a pin made
// here is everywhere. this machine keeps up to 300, each with the time it was added or last used (never sent), in one
// file (`DEVICE`): a pin never says "full", past the limit the one used longest ago quietly goes (fav_lru.rs). whole
// records, in the order you pinned them. a favorite is the picture, not the name: the same picture at another size or
// format is the same favorite, another emote of its name is not.
// with no account a pin is kept on this machine (`local`) and goes to the account at the next login that takes it
use std::collections::VecDeque;

use serde_json::{Map, Value, json};

use super::block::{Scope, cdn_id, emote_hash, picture_of};
use super::draft::host;
use super::fav_lru::{self, Rec};

// how many the account carries
pub const MAX: usize = fav_lru::MAX;
const MAX_NAME: usize = 100;
const MAX_URL: usize = 400;
// emotes a platform draws itself: usable only where that platform hands them to you
const NATIVE: [&str; 3] = ["twitch", "kick", "youtube"];

#[derive(Clone, Debug, PartialEq)]
pub struct Fav {
  pub name: Box<str>,
  pub url: Box<str>,
  pub zero_width: bool,
  // our own upload's hash: the same upload met under another host is the same picture
  hash: Option<Box<str>>,
  // a platform's own emote: offered only where it is held
  pub native: bool,
  // this app can show it: a name the box takes, a picture from a host it loads from
  pub shown: bool,
  // the record as the account holds it. written back whole, so what another client keeps in it stays
  raw: Value,
  // when it was added or last used (ms): this machine's alone, never sent
  used: Option<u64>,
  // pinned with no account: kept on this machine, not in the account's list
  local: bool,
  // on its way to the account: it counts as the account's once a write that carried it is taken
  promoting: bool,
}

impl Rec for Fav {
  fn used(&self) -> Option<u64> {
    self.used
  }
  fn set_used(&mut self, at: Option<u64>) {
    self.used = at;
  }
  fn wire(&self) -> usize {
    self.raw.to_string().len()
  }
}

impl Fav {
  // one record of the account's list. never trusted: the site, another device or an old build wrote it
  fn parse(v: &Value) -> Option<Fav> {
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let (name, url) = (s("name")?, s("url")?);
    if name.is_empty() || name.encode_utf16().count() > MAX_NAME || url.len() > MAX_URL || !url.starts_with("https://")
    {
      return None;
    }
    let native = s("provider").is_some_and(|p| NATIVE.contains(&p)) || NATIVE.contains(&host(url));
    Some(Fav {
      name: name.into(),
      url: url.into(),
      zero_width: v.get("zeroWidth").and_then(Value::as_bool) == Some(true),
      hash: s("hash").filter(|h| !h.is_empty() && h.len() <= 128).map(Into::into),
      native,
      shown: crate::heatsync::valid_name(name) && crate::images::url::allowed(url),
      raw: v.clone(),
      used: None,
      local: false,
      promoting: false,
    })
  }

  // the server's hash of the upload this pin is, if it is one
  pub fn hash(&self) -> Option<&str> {
    self.hash.as_deref()
  }

  // is the picture at `url` this favorite's: the same image, or the same upload of ours
  pub fn same(&self, url: &str) -> bool {
    picture_of(&self.url) == picture_of(url)
      || self.hash.as_deref().is_some_and(|h| h.len() == 64 && h == emote_hash(url, Scope::Hs))
  }

  // is `other` this very favorite: its word and its picture
  fn is(&self, other: &Fav) -> bool {
    *self.name == *other.name && self.same(&other.url)
  }

  // what is kept of a picture pinned here: enough for any client to draw it, pick it and tell it from
  // another emote of its name
  fn pinned(name: &str, url: &str, zero_width: bool) -> Option<Fav> {
    let provider = match host(url) {
      "heatsync" => "hs",
      p => p,
    };
    // the site draws webp: a 7tv picture is kept at the one address every client can show
    let id = cdn_id(url).filter(|_| matches!(provider, "7tv" | "bttv" | "ffz"));
    let url = match id.filter(|_| provider == "7tv") {
      Some(id) => format!("https://cdn.7tv.app/emote/{id}/2x.webp"),
      None => url.to_owned(),
    };
    let mut rec = json!({ "name": name, "url": url, "provider": provider });
    if let Some(id) = id {
      rec["id"] = id.into();
    }
    if provider == "hs" {
      rec["hash"] = emote_hash(&url, Scope::Hs).into();
    }
    if zero_width {
      rec["zeroWidth"] = true.into();
    }
    Fav::parse(&rec)
  }

  // a record of the file: `{ r: the record, u: its time, l: kept here only }`. never trusted
  fn of_file(v: &Value) -> Option<Fav> {
    let mut f = Fav::parse(v.get("r")?)?;
    f.used = v.get("u").and_then(Value::as_u64);
    f.local = v.get("l").and_then(Value::as_bool) == Some(true);
    Some(f)
  }

  fn to_file(&self) -> Value {
    let mut o = Map::new();
    o.insert("r".into(), self.raw.clone());
    if let Some(u) = self.used {
      o.insert("u".into(), u.into());
    }
    if self.local {
      o.insert("l".into(), true.into());
    }
    Value::Object(o)
  }

  // the account carries it, or a write that carries it is on its way
  fn carried(&self) -> bool {
    !self.local || self.promoting
  }
}

// the account's `emoteFavorites` as records, in its order. None = it is not a list at all
pub fn parse(v: &Value) -> Option<Vec<Fav>> {
  Some(v.as_array()?.iter().filter_map(Fav::parse).take(MAX).collect())
}

fn json_of(list: &[Fav]) -> Value {
  Value::Array(list.iter().map(|f| f.raw.clone()).collect())
}

// what a pin or an unpin did. `Added` and `Removed` carry the account's whole copy, to send
#[derive(Debug, PartialEq)]
pub enum Toggle {
  Added(Value),
  Removed(Value),
  // nothing to pin: not a name and an https picture
  Nope,
  // a change the account has nothing to hear of: a pin made with no account, one the copy does not carry. nothing to
  // send. true = pinned
  Here(bool),
}

#[derive(Default)]
pub struct Favorites {
  // this machine's list: up to 300, in the order pinned
  list: Vec<Fav>,
  // the account's records held for the login they belong to while nobody (or somebody else) is signed in
  held: Vec<Fav>,
  // the account's copy as this machine last saw it: a record gone from it was unpinned elsewhere, told from one that
  // only fell out of the copy (it stays here)
  base: Vec<Fav>,
  // whose `list` and `held` records are
  owner: Option<Box<str>>,
  signed: bool,
  // writes the account has not answered yet, and the copy each carried
  unsent: u32,
  inflight: VecDeque<Vec<Fav>>,
  // the machine's own list changed since it was last written down
  device_dirty: bool,
  // this login already offered the machine's pins to the account (once: a refusal must not be asked again forever)
  offered: bool,
}

// the file the list kept on this machine is in
pub const DEVICE: &str = "emotefavorites";

impl Favorites {
  pub fn list(&self) -> &[Fav] {
    &self.list
  }

  fn at(&self, name: &str, url: &str) -> Option<usize> {
    self.list.iter().position(|f| *f.name == *name && f.same(url))
  }

  // is this picture (the word and the image) pinned
  pub fn has(&self, name: &str, url: &str) -> bool {
    self.at(name, url).is_some()
  }

  // what this machine kept last time. a file that is not ours is ignored, never wiped: the next write replaces it. a list
  // from before there were times (an array of the pins kept here) comes back whole, every one of them its own
  pub fn kept() -> Favorites {
    crate::store::read(DEVICE)
      .and_then(|t| serde_json::from_str::<Value>(&t).ok())
      .map_or_else(Favorites::default, |v| Favorites::of_file(&v))
  }

  fn of_file(v: &Value) -> Favorites {
    let recs = |k: &str, cap: usize| -> Vec<Fav> {
      let rows = v.get(k).and_then(Value::as_array).into_iter().flatten();
      rows.filter_map(Fav::of_file).take(cap).collect()
    };
    if let Some(old) = v.as_array() {
      let list = old.iter().filter_map(Fav::parse).take(MAX).map(|f| Fav { local: true, ..f }).collect();
      return Favorites { list, ..Favorites::default() };
    }
    if v.get("list").and_then(Value::as_array).is_none() {
      return Favorites::default();
    }
    Favorites {
      list: recs("list", fav_lru::KEEP),
      held: recs("held", fav_lru::KEEP),
      base: recs("base", MAX).into_iter().map(|f| Fav { used: None, ..f }).collect(),
      owner: v.get("owner").and_then(Value::as_str).filter(|o| !o.is_empty() && o.len() <= 100).map(Into::into),
      ..Favorites::default()
    }
  }

  fn render(&self) -> String {
    if self.list.is_empty() && self.held.is_empty() && self.owner.is_none() {
      return String::new();
    }
    let rows = |l: &[Fav]| Value::Array(l.iter().map(Fav::to_file).collect());
    let mut o = json!({ "v": 1, "list": rows(&self.list), "held": rows(&self.held), "base": rows(&self.base) });
    if let Some(who) = &self.owner {
      o["owner"] = json!(who);
    }
    o.to_string()
  }

  // who is signed in now (None = nobody). a login that is not the one the account's records here belong to starts
  // with a list of its own; logged out, they are put by for the login they belong to and not shown to the next one.
  // what was pinned with no account stays whoever comes. true = the list changed
  pub fn sign(&mut self, who: Option<&str>) -> bool {
    if self.signed && who.is_some() && self.owner.as_deref() == who {
      return false;
    }
    self.unsent = 0;
    self.inflight.clear();
    self.offered = false;
    self.signed = who.is_some();
    self.list.iter_mut().for_each(|f| f.promoting = false);
    let (account, here): (Vec<Fav>, Vec<Fav>) = std::mem::take(&mut self.list).into_iter().partition(|f| !f.local);
    let mut changed = !account.is_empty();
    match who {
      Some(u) if self.owner.as_deref() == Some(u) => {
        // back: the account's records first, then what was pinned with no account, one per picture
        let mut next = std::mem::take(&mut self.held);
        changed |= !next.is_empty();
        next.extend(account);
        for f in here {
          if !next.iter().any(|n| n.is(&f)) {
            next.push(f);
          }
        }
        self.list = next;
      }
      _ => {
        // another account's records are not this one's; with nobody, they wait for theirs
        self.list = here;
        if who.is_none() {
          self.held.extend(account);
          self.held.truncate(fav_lru::KEEP);
        } else {
          self.held.clear();
          self.base.clear();
          self.owner = who.map(Into::into);
        }
      }
    }
    self.device_dirty = true;
    changed
  }

  // /logout: the account's records leave this machine with the login
  pub fn forget_account(&mut self) {
    self.list.retain(|f| f.local);
    self.held.clear();
    self.base.clear();
    self.owner = None;
    self.device_dirty = true;
  }

  // the account's list: at login, or changed on another of your clients. each of its records keeps the time this machine
  // had for it, one that is new counts as used now; one the account no longer holds (it carried it when we last looked)
  // is gone here; what only this machine keeps stays after them. false = nothing changed here
  pub fn adopt(&mut self, remote: Vec<Fav>, now: u64) -> bool {
    if self.unsent > 0 {
      return false;
    }
    let next = fav_lru::reconcile(&self.list, &remote, &self.base, |a: &Fav, b: &Fav| a.is(b), now);
    let seen = |l: &[Fav]| l.iter().map(|f| f.raw.to_string()).collect::<Vec<_>>();
    let changed = seen(&next) != seen(&self.list);
    self.device_dirty |= changed || seen(&remote) != seen(&self.base);
    self.list = next;
    self.base = remote;
    changed
  }

  // the list kept on this machine, as the file's text, when it changed since it was last written ("" = nothing is left
  // to keep: the file goes)
  pub fn take_device(&mut self) -> Option<String> {
    std::mem::take(&mut self.device_dirty).then(|| self.render())
  }

  // the account's copy of the list as it stands: its 32 most recently used that fit, and only what the account carries
  fn copy(&self) -> Vec<Fav> {
    let carried: Vec<Fav> = self.list.iter().filter(|f| f.carried()).cloned().collect();
    fav_lru::sync_copy(&carried)
  }

  // the copy to send, when it is not what the account holds. it is the account's once it answers
  fn outgoing(&mut self) -> Option<Value> {
    let copy = self.copy();
    if json_of(&copy) == json_of(&self.base) {
      return None;
    }
    let json = json_of(&copy);
    self.unsent += 1;
    self.inflight.push_back(copy);
    Some(json)
  }

  // signed in with pins kept here: they join the account's list and the copy goes up, once per login. what is sent
  // counts as the account's once a write that carried it is taken (`answered`)
  pub fn promote(&mut self) -> Option<Value> {
    if self.unsent > 0 || std::mem::replace(&mut self.offered, true) {
      return None;
    }
    let mut any = false;
    for f in self.list.iter_mut().filter(|f| f.local && !f.promoting) {
      f.promoting = true;
      any = true;
    }
    if !any {
      return None;
    }
    let out = self.outgoing();
    if out.is_none() {
      // the copy already says so: nothing to ask, they are the account's now
      self.list.iter_mut().filter(|f| f.promoting).for_each(|f| (f.promoting, f.local) = (false, false));
      self.device_dirty = true;
    }
    out
  }

  // pin or unpin a picture for the account. a new favorite goes last and counts as used now: the order is the order you
  // pinned in, and past the limit the one used longest ago quietly goes
  pub fn toggle(&mut self, name: &str, url: &str, zero_width: bool, now: u64) -> Toggle {
    self.toggle_as(name, url, zero_width, false, now)
  }

  // the same with no account: the pin is kept on this machine, and goes to the account at a login
  pub fn toggle_here(&mut self, name: &str, url: &str, zero_width: bool, now: u64) -> Toggle {
    self.toggle_as(name, url, zero_width, true, now)
  }

  fn toggle_as(&mut self, name: &str, url: &str, zero_width: bool, local: bool, now: u64) -> Toggle {
    let added = self.at(name, url).is_none();
    let here = match self.at(name, url) {
      Some(i) => {
        let was = self.list.remove(i);
        was.local
      }
      None => {
        let Some(f) = Fav::pinned(name, url, zero_width) else { return Toggle::Nope };
        self.list = fav_lru::add(&self.list, Fav { local, ..f }, now);
        local
      }
    };
    self.device_dirty = true;
    if here {
      return Toggle::Here(added);
    }
    match self.outgoing() {
      Some(json) if added => Toggle::Added(json),
      Some(json) => Toggle::Removed(json),
      None => Toggle::Here(added),
    }
  }

  // pictures a line just went out with: each favorite among them counts as used now, so it is the last to go. nothing at
  // all when no favorite was in the line. Some = an older favorite came back into the account's copy: the copy to send
  pub fn note_used(&mut self, pics: &[(String, String)], now: u64) -> Option<Value> {
    let mut changed = false;
    for (name, url) in pics {
      let Some(at) = self.at(name, url) else { continue };
      if let Some(next) = fav_lru::used(&self.list, at, now) {
        self.list = next;
        changed = true;
      }
    }
    if !changed {
      return None;
    }
    self.device_dirty = true;
    if self.signed { self.outgoing() } else { None }
  }

  // the account answered one of our writes (took it, or refused it and its own list follows). what a taken write
  // carried from this machine is the account's now: how many pins that moved
  pub fn answered(&mut self, taken: bool) -> usize {
    self.unsent = self.unsent.saturating_sub(1);
    let sent = self.inflight.pop_front();
    let mut moved = 0;
    for f in self.list.iter_mut().filter(|f| f.promoting) {
      f.promoting = false;
      if taken {
        f.local = false;
        if sent.as_ref().is_some_and(|s| s.iter().any(|c| c.is(f))) {
          moved += 1;
        }
      }
    }
    if taken && let Some(s) = sent {
      self.base = s;
      self.device_dirty = true;
    }
    self.device_dirty |= moved > 0;
    moved
  }

  // has this login already offered the machine's pins to the account
  pub fn offered(&self) -> bool {
    self.offered
  }

  // a favorite's own overlay flag, for a pick of one nothing here holds
  pub fn zero_width(&self, name: &str, url: &str) -> Option<bool> {
    self.at(name, url).map(|i| self.list[i].zero_width)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const A: &str = "https://cdn.7tv.app/emote/01ARZ3NDEKTSV4RRFFQ69G5FAV/2x.webp";

  fn account() -> Value {
    json!([
      { "name": "Pog", "url": A, "provider": "7tv", "id": "01ARZ3NDEKTSV4RRFFQ69G5FAV", "animated": true, "later": 1 },
      { "name": "Kappa", "url": "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0", "provider": "twitch" },
      { "name": "mine", "url": "https://cdn.heatsync.org/uploads/a.webp", "provider": "hs", "zeroWidth": true },
    ])
  }

  #[test]
  fn the_accounts_list_is_read_whole_and_hostile_records_are_dropped() {
    let l = parse(&account()).unwrap();
    assert_eq!(l.iter().map(|f| &*f.name).collect::<Vec<_>>(), ["Pog", "Kappa", "mine"]);
    assert_eq!(l.iter().map(|f| f.native).collect::<Vec<_>>(), [false, true, false]);
    assert!(l[2].zero_width && !l[0].zero_width);
    let bad = json!([
      null,
      7,
      { "name": "", "url": A },
      { "name": "x", "url": "http://cdn.7tv.app/emote/a/1x.webp" },
      { "name": "x".repeat(101), "url": A },
      { "name": "x", "url": format!("https://cdn.7tv.app/{}", "a".repeat(400)) },
      { "name": "ok", "url": A },
    ]);
    assert_eq!(parse(&bad).unwrap().iter().map(|f| &*f.name).collect::<Vec<_>>(), ["ok"]);
    assert!(parse(&json!({ "name": "x" })).is_none(), "not a list at all");
    let many: Vec<Value> = (0..40).map(|i| json!({ "name": format!("e{i}"), "url": A })).collect();
    assert_eq!(parse(&Value::Array(many)).unwrap().len(), MAX);
  }

  // drawn nowhere here, kept all the same: a write must not drop what another client pinned
  #[test]
  fn a_record_this_app_cannot_show_stays_in_the_list() {
    let v = json!([{ "name": "far", "url": "https://example.org/a.png" }, { "name": "two words", "url": A }]);
    let l = parse(&v).unwrap();
    assert_eq!(l.iter().map(|f| f.shown).collect::<Vec<_>>(), [false, false]);
    let mut f = Favorites::default();
    assert!(f.adopt(l, 1));
    let Toggle::Added(sent) = f.toggle("Pog", A, false, 2) else { panic!("pinned") };
    assert_eq!(sent.as_array().unwrap().len(), 3);
    assert_eq!(sent[0], v[0]);
    assert_eq!(sent[1], v[1]);
  }

  #[test]
  fn a_favorite_is_its_picture_at_any_size_or_format() {
    let mut f = Favorites::default();
    f.adopt(parse(&account()).unwrap(), 1);
    assert!(f.has("Pog", "https://cdn.7tv.app/emote/01ARZ3NDEKTSV4RRFFQ69G5FAV/1x.avif"));
    assert!(f.has("Pog", "https://cdn.7tv.app/emote/01ARZ3NDEKTSV4RRFFQ69G5FAV/4x_static.webp"));
    assert!(!f.has("Pog", "https://cdn.7tv.app/emote/01ARZ3NDEKTSV4RRFFQ69G5ZZZ/2x.webp"), "another Pog");
    assert!(!f.has("pog", A), "another name on the same picture");
    assert!(f.has("mine", "https://heatsync.org/uploads/a.webp"), "our upload under another host");
  }

  #[test]
  fn a_pin_goes_last_and_an_unpin_keeps_every_other_record_as_the_account_wrote_it() {
    let mut f = Favorites::default();
    f.adopt(parse(&account()).unwrap(), 1);
    let ffz = "https://cdn.frankerfacez.com/emote/381875/1";
    let Toggle::Added(sent) = f.toggle("ZW", ffz, true, 2) else { panic!("pinned") };
    let rows = sent.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3], json!({ "name": "ZW", "url": ffz, "provider": "ffz", "id": "381875", "zeroWidth": true }));
    assert_eq!(rows[0]["later"], 1, "a field this app does not know stays");
    assert_eq!(f.zero_width("ZW", ffz), Some(true));
    let Toggle::Removed(sent) =
      f.toggle("Kappa", "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0", false, 2)
    else {
      panic!("unpinned")
    };
    let names: Vec<&str> = sent.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Pog", "mine", "ZW"]);
  }

  #[test]
  fn a_7tv_pin_is_kept_at_the_address_every_client_draws_and_an_upload_with_its_hash() {
    let mut f = Favorites::default();
    let Toggle::Added(sent) = f.toggle("Pog", "https://cdn.7tv.app/emote/01ARZ3NDEKTSV4RRFFQ69G5FAV/1x.avif", false, 2)
    else {
      panic!("pinned")
    };
    assert_eq!(sent[0]["url"], A);
    assert_eq!(sent[0]["id"], "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    let up = "https://cdn.heatsync.org/uploads/a.webp";
    let Toggle::Added(sent) = f.toggle("mine", up, false, 2) else { panic!("pinned") };
    assert_eq!(sent[1]["provider"], "hs");
    assert_eq!(sent[1]["hash"].as_str().unwrap(), emote_hash(up, Scope::Hs));
    assert!(sent[1].get("id").is_none());
  }

  #[test]
  fn a_pin_is_never_refused_past_the_limit_the_one_used_longest_ago_goes_and_the_account_gets_32() {
    let mut f = Favorites::default();
    let url = |i: usize| format!("https://cdn.betterttv.net/emote/{i:024x}/1x.webp");
    for i in 0..MAX {
      assert!(matches!(f.toggle(&format!("e{i}"), &url(i), false, 100 + i as u64), Toggle::Added(_)), "{i}");
    }
    let Toggle::Added(sent) = f.toggle("over", &url(99), false, 500) else { panic!("never full") };
    assert_eq!(f.list().len(), MAX + 1, "this machine keeps it all");
    let names: Vec<&str> = sent.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), MAX);
    assert!(!names.contains(&"e0"), "the one used longest ago is not in the copy");
    assert_eq!(names[MAX - 1], "over");
    assert!(sent.as_array().unwrap().iter().all(|r| r.get("u").is_none()), "no times to the account");
    // the account took every copy sent
    for _ in 0..=MAX {
      f.answered(true);
    }
    // an unpin of one the copy does not carry sends nothing: the account already says so
    assert_eq!(f.toggle("e0", &url(0), false, 600), Toggle::Here(false));
    assert!(matches!(f.toggle("e1", &url(1), false, 700), Toggle::Removed(_)));
    assert_eq!(f.toggle("x", "http://cdn.7tv.app/emote/a/1x.webp", false, 800), Toggle::Nope);
    assert_eq!(f.toggle("", A, false, 800), Toggle::Nope);
  }

  #[test]
  fn the_device_keeps_300_and_a_sent_line_is_a_use() {
    let mut f = Favorites::default();
    let url = |i: usize| format!("https://cdn.betterttv.net/emote/{i:024x}/1x.webp");
    for i in 0..305 {
      f.toggle_here(&format!("e{i}"), &url(i), false, 1000 + i as u64);
    }
    assert_eq!(f.list().len(), fav_lru::KEEP);
    assert_eq!(&*f.list()[0].name, "e5");
    // signed out nothing goes to the account, a use only moves a clock
    assert!(f.note_used(&[("e5".into(), url(5))], 9000).is_none());
    f.toggle_here("new", &url(999), false, 9500);
    assert!(f.has("e5", &url(5)) && !f.has("e6", &url(6)), "the one used last survives the add");
    // a line with no favorite in it changes nothing
    let _ = f.take_device();
    assert!(f.note_used(&[("nope".into(), url(998))], 9600).is_none() && f.take_device().is_none());
  }

  // a favorite used again moves a clock, never the account: unless it is an older one that comes back into the copy
  #[test]
  fn a_use_reaches_the_account_only_when_the_copy_changes() {
    let mut f = Favorites::default();
    f.sign(Some("me"));
    let url = |i: usize| format!("https://cdn.betterttv.net/emote/{i:024x}/1x.webp");
    for i in 0..40 {
      let r = f.toggle(&format!("e{i}"), &url(i), false, 100 + i as u64);
      assert!(matches!(r, Toggle::Added(_)));
      f.answered(true);
    }
    assert!(f.note_used(&[("e30".into(), url(30))], 5000).is_none(), "already in the copy");
    let Some(sent) = f.note_used(&[("e2".into(), url(2))], 5001) else { panic!("an older favorite came back") };
    let names: Vec<&str> = sent.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), MAX);
    assert!(names.contains(&"e2") && !names.contains(&"e8"));
  }

  #[test]
  fn the_account_write_never_exceeds_32_records_or_9000_bytes() {
    let mut f = Favorites::default();
    f.sign(Some("me"));
    for i in 0..40 {
      let url = format!("https://cdn.heatsync.org/uploads/{}{i:02}.webp", "a".repeat(60));
      let Toggle::Added(sent) = f.toggle(&format!("{i:x<100}"), &url, true, 10 + i as u64) else { panic!("pinned") };
      f.answered(true);
      assert!(sent.as_array().unwrap().len() <= MAX && sent.to_string().len() <= fav_lru::BYTES, "{i}");
    }
  }

  // the file: the whole list with its times, and an old file (an array of the pins kept here) comes back whole
  #[test]
  fn the_file_round_trips_and_an_old_one_stays_exactly_as_it_was() {
    let mut f = Favorites::default();
    f.sign(Some("me"));
    f.adopt(parse(&account()).unwrap(), 5);
    f.toggle_here("zz", "https://cdn.7tv.app/emote/ZZ/1x.webp", false, 7);
    let text = f.take_device().unwrap();
    let back = Favorites::of_file(&serde_json::from_str(&text).unwrap());
    assert_eq!(back.list, f.list);
    assert_eq!(back.base, f.base);
    assert_eq!(back.owner.as_deref(), Some("me"));
    // before there were times: an array of records, every one kept here only, none lost
    let old: Vec<Value> = (0..32).map(|i| json!({ "name": format!("old{i}"), "url": A, "provider": "7tv" })).collect();
    let g = Favorites::of_file(&Value::Array(old.clone()));
    assert_eq!(g.list.len(), 32);
    assert!(g.list.iter().all(|f| f.local && f.used.is_none()));
    assert_eq!(g.list.iter().map(|f| f.raw.clone()).collect::<Vec<_>>(), old);
    // junk is no list: ignored, nothing made of it
    for junk in [json!("x"), json!(5), json!({ "list": "x" }), json!({}), json!(null)] {
      assert!(Favorites::of_file(&junk).list.is_empty(), "{junk}");
    }
  }

  // logged out, the account's records wait for their login and are not the next one's; back, they return
  #[test]
  fn the_accounts_records_wait_for_their_login_and_are_not_the_next_ones() {
    let names = |f: &Favorites| f.list().iter().map(|f| f.name.to_string()).collect::<Vec<_>>();
    let mut f = Favorites::default();
    f.sign(Some("me"));
    f.adopt(parse(&account()).unwrap(), 5);
    f.toggle_here("zz", "https://cdn.7tv.app/emote/ZZ/1x.webp", false, 7);
    assert_eq!(names(&f), ["Pog", "Kappa", "mine", "zz"]);
    assert!(f.sign(None));
    assert_eq!(names(&f), ["zz"], "only what was pinned with no account");
    assert!(f.sign(Some("me")));
    assert_eq!(names(&f), ["Pog", "Kappa", "mine", "zz"], "back, the account's own return first");
    assert!(f.sign(None));
    // nothing of the account's is on show while nobody is in: no change to the list, but its records are let go
    assert!(!f.sign(Some("other")));
    assert_eq!(names(&f), ["zz"], "another account: not the first one's");
    f.sign(None);
    f.sign(Some("me"));
    assert_eq!(names(&f), ["zz"], "and they do not come back once someone else was in");
  }

  #[test]
  fn forgetting_the_account_takes_its_records_and_leaves_what_was_pinned_here() {
    let mut f = Favorites::default();
    f.sign(Some("me"));
    f.adopt(parse(&account()).unwrap(), 5);
    f.toggle_here("zz", "https://cdn.7tv.app/emote/ZZ/1x.webp", false, 7);
    f.forget_account();
    f.sign(None);
    f.sign(Some("me"));
    assert_eq!(f.list().iter().map(|f| &*f.name).collect::<Vec<_>>(), ["zz"]);
  }

  // a login check, or another device's pin, answering while our own write is on its way is older than it
  #[test]
  fn the_accounts_list_never_undoes_a_pin_it_has_not_answered() {
    let mut f = Favorites::default();
    assert!(matches!(f.toggle("Pog", A, false, 2), Toggle::Added(_)));
    assert!(!f.adopt(Vec::new(), 9), "the answer to an older ask");
    assert!(f.has("Pog", A));
    f.answered(true);
    assert!(!f.adopt(f.list().to_vec(), 9), "the same list is no change");
    assert!(f.adopt(Vec::new(), 9), "now the account's list is the list");
    assert!(!f.has("Pog", A));
  }
}
