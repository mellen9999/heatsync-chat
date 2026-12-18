// locally blocked emotes (emote rule 9). identity matches the ext/server: a block is filed under the
// EXACT emote's key: the provider's own emote id for 7tv/bttv/ffz/twitch urls, else the server's hash
// of the url. it hides only that emote, wherever it shows up. never by name, never by cdn. logged
// out it lives only in the `blocked` store file (`name<tab>key` per line)
use std::collections::{HashMap, HashSet};

use crate::store;

const FILE: &str = "blocked";
// server column is varchar(255); the base64 shape is capped at 253 chars + padding
pub const MAX_HASH: usize = 255;
const MAX_BLOCKED: usize = 5000;

pub fn valid_hash(h: &str) -> bool {
  !h.is_empty() && h.len() <= MAX_HASH && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/_-=".contains(&b))
}

// where a rendered emote came from. the ext files a block under whatever hash its cache holds
// for that emote, and that depends on the source — so parity needs the source too
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
  // a heatsync inventory (yours, a sender's, a relayed hsEmote): the server's sha256
  Hs,
  // a channel's 7tv/bttv/ffz/twitch set: the provider's own id (ffz as `ffz-<id>`)
  Channel,
  // global sets come through heatsync's /api/emotes: sha256 — except twitch's own, by id
  Global,
  // twitch's own emote in a line: its id
  Native,
}

// the id after `<marker>` in a cdn url: `cdn.7tv.app/emote/<id>/1x.webp`
pub(super) fn id_after<'a>(url: &'a str, host: &str, marker: &str) -> Option<&'a str> {
  let rest = url.strip_prefix("https://")?;
  let (h, path) = rest.split_once('/')?;
  if h != host && !h.ends_with(&format!(".{host}")) {
    return None;
  }
  let id = path.strip_prefix(marker)?.split(['/', '?', '#']).next()?;
  valid_hash(id).then_some(id)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
  Plain,
  Ffz,
  Twitch,
}

fn provider_id(url: &str) -> Option<(Kind, &str)> {
  let p = |host, marker| id_after(url, host, marker);
  p("7tv.app", "emote/")
    .or_else(|| p("betterttv.net", "emote/"))
    .or_else(|| p("kick.com", "emotes/"))
    .map(|id| (Kind::Plain, id))
    .or_else(|| p("frankerfacez.com", "emote/").map(|id| (Kind::Ffz, id)))
    .or_else(|| p("jtvnw.net", "emoticons/v2/").map(|id| (Kind::Twitch, id)))
}

// the server's url normalisation before it hashes (shared/emote-url.ts + utils/server-utils.ts):
// a 7tv avif is its webp, and first-party origins drop to a path
fn normalized(url: &str) -> String {
  let mut u = url.to_owned();
  for pre in ["https://cdn.7tv.app/emote/", "http://cdn.7tv.app/emote/", "//cdn.7tv.app/emote/"] {
    if let Some(rest) = u.strip_prefix(pre)
      && let Some((id, file)) = rest.split_once('/')
      && !id.is_empty()
    {
      let (name, tail) = file.find(['?', '#']).map_or((file, ""), |i| file.split_at(i));
      let stem = name.strip_suffix(".avif");
      if let Some(stem) = stem
        && let Some(size) = stem.strip_suffix("_static").or(Some(stem))
        && matches!(size, "1x" | "2x" | "3x" | "4x")
      {
        u = format!("{pre}{id}/{stem}.webp{tail}");
      }
      break;
    }
  }
  for origin in [
    "https://cdn.heatsync.org",
    "https://heatsync.org",
    "http://heatsync.org",
    "https://www.heatsync.org",
    "http://www.heatsync.org",
    "http://localhost:3001",
    "http://localhost:5173",
  ] {
    if u == origin {
      return "/".into();
    }
    if let Some(rest) = u.strip_prefix(origin)
      && rest.starts_with('/')
    {
      return rest.to_owned();
    }
  }
  u
}

fn sha_hex<'a>(url: &str, out: &'a mut [u8; 64]) -> &'a str {
  const HEX: &[u8; 16] = b"0123456789abcdef";
  let d = ring::digest::digest(&ring::digest::SHA256, normalized(url).as_bytes());
  for (i, b) in d.as_ref().iter().enumerate() {
    out[2 * i] = HEX[(b >> 4) as usize];
    out[2 * i + 1] = HEX[(b & 15) as usize];
  }
  std::str::from_utf8(out).unwrap_or("")
}

// the hash the ext files a block under for an emote from `scope`
pub fn emote_hash(url: &str, scope: Scope) -> String {
  let sha = || sha_hex(url, &mut [0; 64]).to_owned();
  match (provider_id(url), scope) {
    (Some((Kind::Twitch, id)), _) => id.to_owned(),
    (Some((Kind::Plain, id)), Scope::Channel | Scope::Native) => id.to_owned(),
    (Some((Kind::Ffz, id)), Scope::Channel | Scope::Native) => format!("ffz-{id}"),
    _ => sha(),
  }
}

// the picture behind an address, whatever size or format it was met at: the provider's own id where its
// cdn names one, else the address as the server files it. what a favorite is told apart by
pub fn picture_of(url: &str) -> String {
  match provider_id(url) {
    Some((_, id)) => format!("{}:{id}", super::draft::host(url)),
    None => normalized(url),
  }
}

// a provider's own id for the picture at this address, when its cdn names one
pub fn cdn_id(url: &str) -> Option<&str> {
  provider_id(url).map(|(_, id)| id)
}

// every form a block of this emote might be filed under (any ext path), checked without allocating
fn any_form(url: &str, mut f: impl FnMut(&str) -> bool) -> bool {
  if let Some((k, id)) = provider_id(url) {
    if f(id) {
      return true;
    }
    if k == Kind::Ffz && f(&format!("ffz-{id}")) {
      return true;
    }
    if k == Kind::Twitch {
      return false;
    }
  }
  f(sha_hex(url, &mut [0; 64]))
}

// one block as the blocked emotes list holds it
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Entry {
  // ours: the emote's key
  Key(Box<str>),
  // from before keys were kept: the name
  Legacy(Box<str>),
  // only the account knows it: the key, no name
  Server(Box<str>),
}

#[derive(Default)]
pub struct Blocked {
  // our own blocks, one per EXACT emote (rule 9): its key -> the name it was blocked under. a key is
  // the emote's own id or hash, never a name and never a whole cdn, so blocking 7tv W hides neither
  // bttv W nor a friend's W
  keys: HashMap<Box<str>, Box<str>>,
  // blocks an older build filed by name alone (it never kept the key). the only name-wide blocks left:
  // unblocking that name clears them, and nothing new is ever added here
  legacy: HashSet<Box<str>>,
  // the logged-in account's server list (other devices): replaced on every fetch, dropped on logout
  server: HashSet<Box<str>>,
}

impl Blocked {
  pub fn load() -> Self {
    let mut b = Self::default();
    for l in store::read(FILE).unwrap_or_default().lines().take(MAX_BLOCKED) {
      let (name, key) = l.split_once('\t').unwrap_or((l, ""));
      if !crate::heatsync::valid_name(name) {
        continue;
      }
      if valid_hash(key) {
        b.keys.insert(key.into(), name.into());
      } else if key.is_empty() {
        b.legacy.insert(name.into());
      }
    }
    b
  }

  // is THIS emote blocked: its own key is on a list. the name alone never is (rule 9), bar a legacy
  // name-only block from before keys were kept
  pub fn contains(&self, name: &str, url: &str) -> bool {
    if self.legacy.contains(name) {
      return true;
    }
    if self.keys.is_empty() && self.server.is_empty() {
      return false;
    }
    any_form(url, |h| self.keys.contains_key(h) || self.server.contains(h))
  }

  // true when this changed anything. the key is what to file it under (see `emote_hash`)
  pub fn block(&mut self, name: &str, url: &str, scope: Scope) -> bool {
    if self.keys.len() >= MAX_BLOCKED || !crate::heatsync::valid_name(name) {
      return false;
    }
    self.keys.insert(emote_hash(url, scope).into(), name.into()).is_none()
  }

  // every key this exact emote was filed under, now forgotten (for the server to forget too)
  pub fn unblock(&mut self, name: &str, url: &str, scope: Scope) -> Vec<String> {
    let mut gone = Vec::new();
    self.legacy.remove(name);
    any_form(url, |h| {
      let a = self.keys.remove(h).is_some();
      let b = self.server.remove(h);
      if a || b {
        gone.push(h.to_owned());
      }
      false
    });
    if gone.is_empty() {
      gone.push(emote_hash(url, scope));
    }
    gone
  }

  // every block there is to show, A to Z by name: ours with the name they were made under, the old
  // name-only ones, then the account's own that carry no name (its list is hashes only). a key held
  // both here and on the account is one row
  pub fn entries(&self) -> Vec<(Entry, Option<Box<str>>)> {
    let mut named: Vec<(Entry, Option<Box<str>>)> =
      self.keys.iter().map(|(k, n)| (Entry::Key(k.clone()), Some(n.clone()))).collect();
    named.extend(self.legacy.iter().map(|n| (Entry::Legacy(n.clone()), Some(n.clone()))));
    named.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let mut bare: Vec<Box<str>> = self.server.iter().filter(|h| !self.keys.contains_key(*h)).cloned().collect();
    bare.sort();
    named.extend(bare.into_iter().map(|h| (Entry::Server(h), None)));
    named
  }

  // one listed block let go. the keys the account should forget too (none for a name-only one)
  pub fn forget(&mut self, e: &Entry) -> Vec<String> {
    match e {
      Entry::Key(k) => {
        self.keys.remove(k);
        self.server.remove(k);
        vec![k.to_string()]
      }
      Entry::Legacy(n) => {
        self.legacy.remove(n);
        Vec::new()
      }
      Entry::Server(h) => {
        self.server.remove(h);
        vec![h.to_string()]
      }
    }
  }

  // the account refused a block made here: take it back. true when it was there
  pub fn unfile(&mut self, key: &str) -> bool {
    self.keys.remove(key).is_some()
  }

  // the account refused an unblock made here: the block is back, under the name it was made with
  pub fn refile(&mut self, key: &str, name: &str) {
    if self.keys.len() < MAX_BLOCKED && valid_hash(key) && crate::heatsync::valid_name(name) {
      self.keys.insert(key.into(), name.into());
    }
  }

  // the server's list replaces what an earlier fetch said; local blocks stay
  pub fn set_server(&mut self, hashes: Vec<Box<str>>) {
    self.server = hashes.into_iter().filter(|h| valid_hash(h)).take(MAX_BLOCKED).collect();
  }

  // logged out or switched account: the old account's list must not keep hiding emotes
  pub fn clear_server(&mut self) {
    self.server.clear();
  }

  pub fn save(&self) {
    let mut s = String::new();
    for (key, name) in &self.keys {
      s.push_str(&format!("{name}\t{key}\n"));
    }
    for n in &self.legacy {
      s.push_str(n);
      s.push('\n');
    }
    if let Err(e) = store::write(FILE, &s) {
      eprintln!("save blocked: {e}");
    }
  }
}

// what a right-click does, given what the emote is to you (rule 10, the site's and the ext's order):
// blocked unblocks, else yours is removed from your heatsync emotes, else it is blocked
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
  Remove,
  Block,
  Unblock,
}

pub fn right_click(owned: bool, blocked: bool) -> Click {
  match (blocked, owned) {
    (true, _) => Click::Unblock,
    (false, true) => Click::Remove,
    (false, false) => Click::Block,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // the list shows every kind of block once, by name, and letting one go leaves the others
  #[test]
  fn every_block_is_listed_once_and_one_can_be_let_go() {
    let mut b = Blocked::default();
    b.block("Zed", "https://cdn.7tv.app/emote/ZED/1x.webp", Scope::Channel);
    b.legacy.insert("Old".into());
    b.set_server(vec!["ZED".into(), "ACCOUNTONLY".into()]);
    let e = b.entries();
    let names: Vec<_> = e.iter().map(|(_, n)| n.as_deref()).collect();
    assert_eq!(names, [Some("Old"), Some("Zed"), None], "A to Z, the nameless last, ZED held twice is one row");
    assert_eq!(b.forget(&e[1].0), ["ZED"]);
    assert!(!b.contains("Zed", "https://cdn.7tv.app/emote/ZED/1x.webp"), "gone here and on the account's copy");
    assert!(b.forget(&e[0].0).is_empty(), "a name-only block has no key for the account");
    assert_eq!(b.entries().len(), 1);
    assert_eq!(b.forget(&Entry::Server("ACCOUNTONLY".into())), ["ACCOUNTONLY"]);
    assert!(b.entries().is_empty());
  }

  #[test]
  fn right_click_precedence() {
    assert_eq!(right_click(true, false), Click::Remove);
    // blocked wins even when owned: the site and the ext unblock first
    assert_eq!(right_click(true, true), Click::Unblock);
    assert_eq!(right_click(false, false), Click::Block);
    assert_eq!(right_click(false, true), Click::Unblock);
  }

  // expected values computed the ext/server way: sha256 (python hashlib) of the normalised url
  const SEVENTV: &str = "https://cdn.7tv.app/emote/01ABC/1x.webp";
  const SEVENTV_SHA: &str = "b77bff3d9068dbd6ac26734d183ecb9480e63250de106a79ab1c317d0360dc65";

  // a refused block is taken back, a refused unblock puts it back: both only for the key they are about
  #[test]
  fn a_refused_block_or_unblock_is_taken_back() {
    let mut b = Blocked::default();
    assert!(b.block("W", SEVENTV, Scope::Channel));
    assert!(b.contains("W", SEVENTV));
    assert!(b.unfile("01ABC"));
    assert!(!b.contains("W", SEVENTV));
    assert!(!b.unfile("01ABC"), "nothing there the second time");
    b.refile("01ABC", "W");
    assert!(b.contains("W", SEVENTV));
    b.refile("not a hash!", "W");
    b.refile("01ABD", "has space");
    assert!(!b.contains("W", "https://cdn.7tv.app/emote/01ABD/1x.webp"), "a bad key or name files nothing");
  }

  #[test]
  fn hash_parity_per_source() {
    // channel sets: the provider id (ffz prefixed), twitch by id wherever it shows up
    assert_eq!(emote_hash(SEVENTV, Scope::Channel), "01ABC");
    assert_eq!(emote_hash("https://cdn.betterttv.net/emote/5f1b/1x.webp", Scope::Channel), "5f1b");
    assert_eq!(emote_hash("https://cdn.frankerfacez.com/emote/381875/1", Scope::Channel), "ffz-381875");
    assert_eq!(emote_hash("https://files.kick.com/emotes/777/fullsize", Scope::Channel), "777");
    let tw = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
    for sc in [Scope::Hs, Scope::Channel, Scope::Global, Scope::Native] {
      assert_eq!(emote_hash(tw, sc), "25");
    }
    assert_eq!(emote_hash(tw, Scope::Native), "25");
    // inventories and /api/emotes globals: the server's sha256, even for a provider url
    assert_eq!(emote_hash(SEVENTV, Scope::Hs), SEVENTV_SHA);
    assert_eq!(emote_hash(SEVENTV, Scope::Global), SEVENTV_SHA);
    assert_eq!(
      emote_hash("https://cdn.betterttv.net/emote/5f1b/1x.webp", Scope::Hs),
      "710451d50450b9b8da58fb1f07c244b16ef0b0c4c66c24ba632fb1dd77725fb1"
    );
    assert_eq!(
      emote_hash("https://cdn.frankerfacez.com/emote/381875/1", Scope::Global),
      "83c8be4f483c6ac93edbac7f132bdec8685e0a4c670c79b7d8d18cd0ffa97b2e"
    );
  }

  #[test]
  fn sha_normalises_like_the_server() {
    // first-party origins hash as their path
    let want = "4cd6546ec9fb7e1ac16b8d09c7ebfd662df89c94ec09e723dff5c5abc516d91f";
    for u in ["https://cdn.heatsync.org/uploads/a.webp", "https://heatsync.org/uploads/a.webp", "/uploads/a.webp"] {
      assert_eq!(emote_hash(u, Scope::Hs), want, "{u}");
    }
    // a lookalike host is not first-party
    assert_ne!(emote_hash("https://cdn.heatsync.org.evil.com/uploads/a.webp", Scope::Hs), want);
    // a 7tv avif is its webp
    assert_eq!(emote_hash("https://cdn.7tv.app/emote/01ABC/1x.avif", Scope::Hs), SEVENTV_SHA);
    assert_eq!(
      normalized("https://cdn.7tv.app/emote/01ABC/2x_static.avif?v=1"),
      "https://cdn.7tv.app/emote/01ABC/2x_static.webp?v=1"
    );
    assert_eq!(normalized("https://cdn.7tv.app/emote/01ABC/1x.gif"), "https://cdn.7tv.app/emote/01ABC/1x.gif");
    assert_eq!(emote_hash("https://x.example/a", Scope::Hs).len(), 64);
  }

  #[test]
  fn a_block_applies_whichever_way_the_ext_filed_it() {
    let mut b = Blocked::default();
    // the ext filed it by id (channel); we see the same emote as an inventory/global url
    b.set_server(vec!["01ABC".into()]);
    assert!(b.contains("x", SEVENTV));
    let mut b = Blocked::default();
    b.set_server(vec![SEVENTV_SHA.into()]);
    assert!(b.contains("x", SEVENTV));
    let mut b = Blocked::default();
    b.set_server(vec!["ffz-381875".into()]);
    assert!(b.contains("x", "https://cdn.frankerfacez.com/emote/381875/1"));
    assert!(!b.contains("x", "https://cdn.frankerfacez.com/emote/1/1"));
  }

  #[test]
  fn server_list_is_replaced_and_dropped_on_logout() {
    let mut b = Blocked::default();
    b.set_server(vec!["01ABC".into()]);
    assert!(b.contains("x", SEVENTV));
    b.set_server(vec!["other".into()]);
    assert!(!b.contains("x", SEVENTV));
    b.set_server(vec!["01ABC".into()]);
    b.clear_server();
    assert!(!b.contains("x", SEVENTV));
    b.block("Mine", "https://cdn.7tv.app/emote/ZZZ/1x.webp", Scope::Channel);
    b.clear_server();
    assert!(b.contains("Mine", "https://cdn.7tv.app/emote/ZZZ/1x.webp"));
  }

  // rule 9: a block is that exact emote. 7tv W blocked leaves bttv W, another 7tv W, a friend's W (an
  // inventory copy of another picture) and the same name everywhere else showing; the same picture is
  // hidden under any name and from any source that carries it
  #[test]
  fn a_block_hits_the_exact_emote_never_the_name_or_the_cdn() {
    let mut b = Blocked::default();
    let bttv = "https://cdn.betterttv.net/emote/zz/1x.webp";
    let other7tv = "https://cdn.7tv.app/emote/OTHER/1x.webp";
    let friends = "https://heatsync.org/uploads/friends-w.webp";
    assert!(!b.contains("W", SEVENTV));
    assert!(b.block("W", SEVENTV, Scope::Channel));
    assert!(!b.block("W", SEVENTV, Scope::Channel), "already blocked");
    assert!(b.contains("W", SEVENTV));
    for (what, url) in [("bttv W", bttv), ("another 7tv W: same cdn", other7tv), ("a friend's W", friends)] {
      assert!(!b.contains("W", url), "{what}");
    }
    // the very picture, under another name or at another size
    assert!(b.contains("Renamed", SEVENTV));
    assert!(b.contains("W", "https://cdn.7tv.app/emote/01ABC/2x.webp"));
    // blocked as an inventory/global copy (sha key), only that picture is hidden
    let mut c = Blocked::default();
    c.block("W", SEVENTV, Scope::Hs);
    assert!(c.contains("W", SEVENTV) && !c.contains("W", other7tv));
    // unblocking forgets every form held, for the server to forget too, and frees only that emote
    b.block("W", bttv, Scope::Channel);
    b.set_server(vec![SEVENTV_SHA.into()]);
    let gone = b.unblock("W", SEVENTV, Scope::Channel);
    assert_eq!(gone, vec!["01ABC".to_owned(), SEVENTV_SHA.to_owned()]);
    assert!(!b.contains("W", SEVENTV) && b.contains("W", bttv), "bttv W stays blocked");
    // nothing held: still names the scope's key so a stale server entry can go
    assert_eq!(b.unblock("W", SEVENTV, Scope::Hs), vec![SEVENTV_SHA.to_owned()]);
  }

  // blocks an older build wrote by name alone stay name-wide until that name is unblocked; every new
  // block carries its key
  #[test]
  fn a_name_only_block_from_an_older_build_is_the_only_name_wide_one() {
    let mut b = Blocked::default();
    b.legacy.insert("Old".into());
    assert!(b.contains("Old", SEVENTV) && b.contains("Old", "") && !b.contains("New", SEVENTV));
    b.unblock("Old", SEVENTV, Scope::Channel);
    assert!(!b.contains("Old", SEVENTV));
    b.block("New", SEVENTV, Scope::Channel);
    assert!(b.legacy.is_empty() && b.keys.len() == 1);
  }

  #[test]
  fn server_list_is_validated() {
    let mut b = Blocked::default();
    b.set_server(vec!["01ABC".into(), "bad hash!".into(), "".into()]);
    assert!(b.contains("x", SEVENTV));
    assert_eq!(b.server.len(), 1);
  }
}
