// each chatter's own heatsync inventory. privacy invariant: a heatsync emote renders on a line
// iff THAT SENDER owned it when they sent it. nothing here ever comes from a catalog or search
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::content::{ALWAYS, Cw, cw_hidden, cw_mask, shown_mask};
use super::valid_name;
use crate::emotes::fold::Fold;
use crate::images::url::allowed;
use crate::model::hsorigin::bare;
use crate::model::message::{Message, Platform};
use crate::model::modrole::kick_is_me;
use crate::util::time::{now_ms, parse_iso};

#[derive(PartialEq)]
pub struct HsEmote {
  pub url: Box<str>,
  pub w: u16,
  pub h: u16,
  pub zero_width: bool,
  // ownership window in unix ms (the ext's addedAt / untilAt / removedAt): a line draws the emote only if
  // sent inside it. `until` is the server's (a past pairing's last use), `removed` is our own tombstone:
  // the moment we learned they dropped it. i64::MIN / i64::MAX = unbounded
  from: i64,
  until: i64,
  removed: i64,
  // the picture this name was before it became this one (a swap, or a remove then an add of another
  // emote): lines sent while it was theirs keep it (emote rule 8). newest first, a few deep
  prior: Option<Box<HsEmote>>,
  // what it is flagged as (`nsfw`, `cw_cats`): drawn only while the viewer shows all of it
  cw: Cw,
}

// how many earlier pictures of one name a sender keeps
const MAX_PRIOR: usize = 3;

pub type Set = HashMap<Box<str>, HsEmote>;

// clock skew between the sender, twitch and heatsync (the ext's EMOTE_ADDED_SKEW_MS): before added_at,
// and after a server `until`. a removal tombstone is our own clock: no slack
const SKEW_MS: i64 = 120_000;
// your own lines (EMOTE_OWN_SKEW_MS): tight, so a line sent just before you added the emote stays text,
// but not tighter than the send → add gap of an emote the very line auto-added
const OWN_SKEW_MS: i64 = 15_000;
const TTL_HIT: Duration = Duration::from_secs(15 * 60);
const TTL_MISS: Duration = Duration::from_secs(90);
// a request that never answered (network drop) may be retried after this
const INFLIGHT: Duration = Duration::from_secs(30);
const MAX_SENDERS: usize = 500;
// rows per sender, tombstones included (the oldest tombstones go first past it)
const MAX_ROWS: usize = 5000;
const MAX_URL: usize = 2048;

impl HsEmote {
  // the ext's _sGate: was it theirs at `ts`? `skew` pads the start only. a picture the viewer hides never was
  fn at(&self, ts: i64, skew: i64) -> bool {
    let when = ts >= self.from.saturating_sub(skew) && ts < self.removed && ts < self.until.saturating_add(SKEW_MS);
    when && !cw_hidden(self.cw)
  }

  // the emote this name was at `ts`: the current one, else the picture it replaced
  fn picture(&self, ts: i64, skew: i64) -> Option<&HsEmote> {
    if self.at(ts, skew) { Some(self) } else { self.prior.as_deref()?.picture(ts, skew) }
  }

  fn depth(&self) -> usize {
    1 + self.prior.as_ref().map_or(0, |p| p.depth())
  }

  // the chain with at most `n` pictures
  fn cut(&mut self, n: usize) {
    match (n, &mut self.prior) {
      (0 | 1, p) => *p = None,
      (_, Some(p)) => p.cut(n - 1),
      _ => {}
    }
  }

  // theirs right now (no slack past a bound: a past pairing or a removal is not theirs any more), and shown
  fn now(&self, now: i64) -> bool {
    self.removed == i64::MAX && now >= self.from.saturating_sub(SKEW_MS) && now < self.until && !cw_hidden(self.cw)
  }
}

struct Entry {
  set: Set,
  fetched: Option<Instant>,
  asked: Option<Instant>,
  // heatsync said they use it (the batch's `present`, or a 200 ticket): kept for the session, never taken back
  present: bool,
  // the switches the set was cut for (the batch's `include_*`): one turned off since may have let a flagged row in
  // that says nothing of its flag, so the set is not read until it is cut again; one turned on asks again
  cut: Cw,
}

impl Entry {
  // cut for a switch that is off now: nothing in it is drawn
  fn spoilt(&self) -> bool {
    self.cut & !shown_mask() != 0
  }
}

#[derive(Default)]
pub struct Senders {
  map: HashMap<u64, Entry>,
  wanted: Vec<u64>,
  // the case setting's index of each sender's names; cleared whenever a set is rewritten
  folds: RefCell<HashMap<u64, Rc<Fold>>>,
  // the viewer's own twitch id: their own lines get the tight skew
  me: Option<u64>,
  // the viewer's linked names, for telling their own line on kick or youtube (lowercase, youtube bare)
  twitch: Box<str>,
  kick: Box<str>,
  youtube: Box<str>,
}

impl Senders {
  pub fn set_me(&mut self, me: Option<u64>) {
    self.me = me;
  }

  pub fn set_names(&mut self, twitch: Option<&str>, kick: Option<&str>, youtube: Option<&str>) {
    let low = |n: Option<&str>| n.map(|n| bare(n.trim()).to_ascii_lowercase()).unwrap_or_default().into();
    (self.twitch, self.kick, self.youtube) = (low(twitch), low(kick), low(youtube));
  }

  // your own line on kick or youtube: the twitch login and id it wears marks under (ext hsMarksSelfRowHtml),
  // never the row's own id. None for anyone else's line and for twitch rows, which wear their own
  pub fn own_twitch(&self, m: &Message) -> Option<(&str, u64)> {
    let mine = match m.platform {
      Platform::Kick => kick_is_me(&m.login, Some(&self.kick)),
      Platform::Youtube => !self.youtube.is_empty() && bare(&m.login).eq_ignore_ascii_case(&self.youtube),
      _ => false,
    };
    (mine && !self.twitch.is_empty()).then_some((&*self.twitch, self.me?))
  }

  // the emote `word` as `id` owned it at `ts`. queues a fetch when the set is unknown or stale
  pub fn lookup(&mut self, id: u64, word: &str, ts: i64) -> Option<&HsEmote> {
    self.lookup_as(id, word, ts, false)
  }

  // `fold` = the case setting: of the names that read as the word, the spelling that sorts first
  pub fn lookup_as(&mut self, id: u64, word: &str, ts: i64, fold: bool) -> Option<&HsEmote> {
    let now = Instant::now();
    if !self.map.contains_key(&id) && self.map.len() >= MAX_SENDERS {
      self.evict();
    }
    let e = self.map.entry(id).or_insert(Entry { set: Set::new(), fetched: None, asked: None, present: false, cut: 0 });
    let ttl = if e.set.is_empty() { TTL_MISS } else { TTL_HIT };
    let stale = e.fetched.is_none_or(|f| now - f > ttl) || e.cut != shown_mask();
    if stale && e.asked.is_none_or(|a| now - a > INFLIGHT) {
      e.asked = Some(now);
      self.wanted.push(id);
    }
    let skew = if self.me == Some(id) { OWN_SKEW_MS } else { SKEW_MS };
    if self.map.get(&id)?.spoilt() {
      return None;
    }
    if fold {
      let (set, names) = (&self.map.get(&id)?.set, self.fold_of(id)?);
      return names.get(&word.to_lowercase()).iter().find_map(|(n, _)| set.get(n)?.picture(ts, skew));
    }
    self.map.get(&id)?.set.get(word)?.picture(ts, skew)
  }

  // the case setting's index of `id`'s names, tombstones included (which one answers is settled by the time)
  fn fold_of(&self, id: u64) -> Option<Rc<Fold>> {
    let set = &self.map.get(&id)?.set;
    let mut f = self.folds.borrow_mut();
    Some(f.entry(id).or_insert_with(|| Rc::new(Fold::build(set.keys().map(|k| (&**k, 0))))).clone())
  }

  // the case setting went off: the indexes go
  pub fn drop_fold(&mut self) {
    self.folds.get_mut().clear();
  }

  // we have seen heatsync content from `id` (a set with a row in it): a heatsync user. never asks, so a
  // silent chatter costs no request
  // (no mark reads it since the flame went; the detection stays by decision)
  #[allow(dead_code)]
  pub fn known(&self, id: u64) -> bool {
    self.map.get(&id).is_some_and(|e| e.present || !e.set.is_empty())
  }

  // heatsync says `id` uses it though no set came (a signed-out ext user: the batch's `present`, or a ticket that
  // answered 200). kept for the session. true when that is news
  pub fn vouch(&mut self, id: u64) -> bool {
    if !self.map.contains_key(&id) && self.map.len() >= MAX_SENDERS {
      self.evict();
    }
    let e = self.map.entry(id).or_insert(Entry { set: Set::new(), fetched: None, asked: None, present: false, cut: 0 });
    !std::mem::replace(&mut e.present, true)
  }

  // the viewer's own twitch id
  #[allow(dead_code)]
  pub fn is_me(&self, id: u64) -> bool {
    self.me == Some(id)
  }

  // `word` as `id` owns it right now, without asking for the set (our own is fetched at login)
  pub fn peek(&self, id: u64, word: &str, now: i64) -> Option<&HsEmote> {
    self.peek_as(id, word, now, false)
  }

  pub fn peek_as(&self, id: u64, word: &str, now: i64, fold: bool) -> Option<&HsEmote> {
    let set = &self.map.get(&id).filter(|e| !e.spoilt())?.set;
    if fold {
      return self.fold_of(id)?.get(&word.to_lowercase()).iter().find_map(|(n, _)| set.get(n).filter(|x| x.now(now)));
    }
    set.get(word).filter(|x| x.now(now))
  }

  // what `id` owns right now, with images (the picker's "my emotes")
  pub fn entries(&self, id: u64, now: i64) -> Vec<(&str, &HsEmote)> {
    let Some(e) = self.map.get(&id).filter(|e| !e.spoilt()) else { return Vec::new() };
    e.set.iter().filter(|(_, x)| x.now(now)).map(|(k, v)| (&**k, v)).collect()
  }

  pub fn take_wanted(&mut self) -> Vec<u64> {
    std::mem::take(&mut self.wanted)
  }

  // a fresh fetch of their set, merged like the ext's replaceSenderEmotes: a name it lacks is tombstoned
  // (lines sent while they had it keep it), not dropped; a name it has clears any tombstone and keeps the
  // earliest start we knew, so a re-add never takes the emote off lines it already drew on. true when
  // lines from this sender may now render differently
  #[cfg(test)]
  pub fn put(&mut self, id: u64, fresh: Set) -> bool {
    self.put_cut(id, fresh, shown_mask())
  }

  // the same, for an answer cut for the switches `cut` (the batch's `include_*`)
  pub fn put_cut(&mut self, id: u64, fresh: Set, cut: Cw) -> bool {
    self.folds.get_mut().remove(&id);
    let Some(e) = self.map.get_mut(&id) else { return false };
    e.fetched = Some(Instant::now());
    e.asked = None;
    let recut = std::mem::replace(&mut e.cut, cut) != cut;
    merge(&mut e.set, fresh, now_ms()) || recut
  }

  // the server said this sender's inventory changed. None = never seen them, nothing to do.
  // else the caller refetches now; Some(true) = a removal closed an emote's window on their lines
  pub fn stale(&mut self, id: u64, removed: Option<&str>) -> Option<bool> {
    let e = self.map.get_mut(&id)?;
    e.fetched = None;
    e.asked = Some(Instant::now());
    let x = removed.and_then(|w| e.set.get_mut(w)).filter(|x| x.removed == i64::MAX);
    Some(x.map(|x| x.removed = now_ms()).is_some())
  }

  fn evict(&mut self) {
    let oldest = self.map.iter().min_by_key(|(_, e)| (e.present, e.fetched.or(e.asked))).map(|(&k, _)| k);
    if let Some(k) = oldest {
      self.map.remove(&k);
      self.folds.get_mut().remove(&k);
    }
  }
}

fn merge(set: &mut Set, mut fresh: Set, now: i64) -> bool {
  let mut changed = false;
  set.retain(|name, x| {
    if fresh.contains_key(name) || x.removed != i64::MAX {
      return true;
    }
    changed = true;
    // a row with no start was never confirmed owned: nothing to keep it for
    x.removed = now;
    x.from != i64::MIN
  });
  for (name, mut x) in fresh.drain() {
    if let Some(mut old) = set.remove(&name) {
      if old.url != x.url && old.from != i64::MIN {
        // another emote under the same name: the old picture stays on the lines it was drawn on, closed
        // the moment the new one started
        let end = if x.from == i64::MIN { now } else { x.from };
        old.removed = old.removed.min(end);
        x.prior = Some(Box::new(old));
        if x.depth() > MAX_PRIOR + 1 {
          x.cut(MAX_PRIOR + 1);
        }
      } else {
        if old.from != i64::MIN && x.from != i64::MIN {
          x.from = x.from.min(old.from);
        }
        let prior = old.prior.take();
        if old == x {
          old.prior = prior;
          set.insert(name, old);
          continue;
        }
        x.prior = prior;
      }
    }
    set.insert(name, x);
    changed = true;
  }
  if set.len() > MAX_ROWS {
    let mut dead: Vec<(i64, Box<str>)> =
      set.iter().filter(|(_, x)| x.removed != i64::MAX).map(|(k, x)| (x.removed, k.clone())).collect();
    dead.sort_unstable();
    for (_, k) in dead.into_iter().take(set.len() - MAX_ROWS) {
      set.remove(&k);
    }
  }
  changed
}

// one sender's rows from `/api/users/emotes/batch`
pub fn parse_set(v: &Value) -> Set {
  let Some(rows) = v.as_array() else { return Set::new() };
  let mut set = Set::new();
  for r in rows.iter().take(MAX_ROWS) {
    let s = |k: &str| r.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let Some(name) = s("custom_name").or_else(|| s("name")).or_else(|| s("code")).filter(|n| valid_name(n)) else {
      continue;
    };
    let Some(url) = s("url").or_else(|| s("src")).filter(|u| u.len() <= MAX_URL && allowed(u)) else { continue };
    let dim = |k: &str| r.get(k).and_then(Value::as_u64).map_or(0, |n| n.min(u16::MAX as u64) as u16);
    let (w, h) = (dim("width"), dim("height"));
    let cw = cw_mask(r);
    if h == 0 || cw_hidden(cw) {
      continue;
    }
    set.insert(
      name.into(),
      HsEmote {
        url: url.into(),
        w,
        h,
        zero_width: r.get("zero_width").and_then(Value::as_bool) == Some(true),
        from: s("added_at").and_then(parse_iso).unwrap_or(i64::MIN),
        until: s("until").and_then(parse_iso).unwrap_or(i64::MAX),
        removed: i64::MAX,
        prior: None,
        cw,
      },
    );
  }
  set
}

// a streamer's own emotes from `/api/emotes/user/<channel>?platform=`: `{emotes: [{name, url, width, height,
// zeroWidth, nsfw, cw_cats}]}`, the same gates as a sender's rows. a flagged one is kept with its flags (`Emote::cw`):
// every read skips it while the viewer hides them, so a switch flipped on shows it without a reread; one nobody
// opts in to is never kept. the rows come in slot order and the first of a
// name is the name's. an upload's address can be root-relative: it is ours, so it is anchored on `origin`.
// a size the server does not know yet is 0 (read off the picture when it loads), never a guess
pub fn parse_owner(v: &Value, origin: &str) -> crate::emotes::Set {
  let mut set = crate::emotes::Set::new();
  let rows = v.get("emotes").and_then(Value::as_array).into_iter().flatten();
  for r in rows.take(MAX_ROWS) {
    let s = |k: &str| r.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let Some(name) = s("name").filter(|n| valid_name(n)) else { continue };
    let Some(url) = s("url") else { continue };
    let url = if url.starts_with('/') && !url.starts_with("//") { format!("{origin}{url}") } else { url.to_owned() };
    let cw = cw_mask(r);
    if url.len() > MAX_URL || !allowed(&url) || cw & ALWAYS != 0 {
      continue;
    }
    let dim = |k: &str| r.get(k).and_then(Value::as_u64).map_or(0, |n| n.min(u16::MAX as u64) as u16);
    let zero_width = r.get("zeroWidth").and_then(Value::as_bool) == Some(true);
    set.entry(name.into()).or_insert(crate::emotes::Emote {
      url: url.into(),
      w: dim("width"),
      h: dim("height"),
      zero_width,
      season: None,
      cw,
    });
  }
  set
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  const T: i64 = 1_793_399_211_099;

  fn row(name: &str) -> Value {
    json!({"custom_name": name, "url": "https://cdn.7tv.app/emote/x/1x.webp", "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"})
  }

  #[test]
  fn a_streamers_rows_pass_the_same_gates_and_the_first_of_a_name_wins() {
    crate::heatsync::content::set_shown([]);
    let rows = json!({"emotes": [
      {"name": "Hi", "url": "https://cdn.7tv.app/emote/a/1x.webp", "width": 32, "height": 28, "provider": "7tv"},
      {"name": "Hi", "url": "https://cdn.7tv.app/emote/b/1x.webp", "width": 32, "height": 32},
      {"name": "Up", "url": "/uploads/emotes/u.webp", "width": null, "height": null, "zeroWidth": true},
      {"name": "nsfw", "url": "https://cdn.7tv.app/a", "nsfw": true},
      {"name": "never", "url": "https://cdn.7tv.app/a", "cw_cats": ["self_harm"]},
      {"name": "evil", "url": "https://evil.example/a"},
      {"name": "sly", "url": "//evil.example/a"},
      {"name": "two words", "url": "https://cdn.7tv.app/a"},
      {"url": "https://cdn.7tv.app/a"},
      {"name": "nourl"},
    ]});
    let set = parse_owner(&rows, "https://heatsync.org");
    let mut names: Vec<&str> = set.keys().map(|k| &**k).collect();
    names.sort();
    assert_eq!(names, ["Hi", "Up", "nsfw"]);
    assert!(set["nsfw"].hidden() && !set["Hi"].hidden(), "a flagged one is kept with its flag, and hidden");
    assert_eq!((&*set["Hi"].url, set["Hi"].w, set["Hi"].h), ("https://cdn.7tv.app/emote/a/1x.webp", 32, 28));
    let up = &set["Up"];
    assert_eq!((&*up.url, up.w, up.h, up.zero_width), ("https://heatsync.org/uploads/emotes/u.webp", 0, 0, true));
    assert!(parse_owner(&Value::Null, "https://heatsync.org").is_empty(), "a channel that is not on heatsync");
    assert!(parse_owner(&json!({"emotes": []}), "https://heatsync.org").is_empty());
  }

  #[test]
  fn parse_gates() {
    crate::heatsync::content::set_shown([]);
    let rows = json!([
      row("ok"),
      {"name": "nsfw", "url": "https://cdn.7tv.app/a", "height": 1, "nsfw": true},
      {"name": "drug", "url": "https://cdn.7tv.app/a", "height": 1, "cw_cats": ["drugs"]},
      {"name": "stub", "cw": "sexual", "height": 1},
      {"name": "evil", "url": "https://evil.example/a", "height": 1},
      {"name": "flat", "url": "https://cdn.7tv.app/a", "height": 0},
      {"name": "two words", "url": "https://cdn.7tv.app/a", "height": 1},
    ]);
    let set = parse_set(&rows);
    assert_eq!(set.len(), 1);
    assert!(set.contains_key("ok"));
  }

  // gap 10: the batch is cut for the viewer's switches (`include_*`). a set cut for a switch turned off since may hold
  // a flagged row that says nothing of its flag: none of it draws until it is cut again. a switch turned on asks again,
  // and a row that names its flag is held to the switch at every read
  #[test]
  fn a_set_cut_for_other_switches_is_asked_again_and_never_drawn_past_one_turned_off() {
    use crate::heatsync::content::{Cat, set_shown};
    let now = crate::util::time::now_ms();
    let mut s = Senders::default();
    set_shown([(Cat::Drugs, true)]);
    s.lookup(1, "ok", now);
    s.take_wanted();
    let mut flagged = row("Joint");
    flagged["cw_cats"] = json!(["drugs"]);
    assert!(s.put_cut(1, parse_set(&json!([row("ok"), row("quiet"), flagged])), Cat::Drugs.bit()));
    assert!(s.lookup(1, "ok", now).is_some() && s.lookup(1, "Joint", now).is_some());
    set_shown([]);
    assert!(s.lookup(1, "ok", now).is_none(), "cut for drugs, now off: nothing of it draws");
    assert!(s.peek(1, "quiet", now).is_none() && s.entries(1, now).is_empty());
    assert_eq!(s.take_wanted(), vec![1], "and it is asked again");
    assert!(s.put_cut(1, parse_set(&json!([row("ok"), row("quiet")])), 0), "a new cut is a change");
    assert!(s.lookup(1, "ok", now).is_some() && s.lookup(1, "Joint", now).is_none());
    // a row that names its flag is held to the switch at every read, whatever the cut
    set_shown([(Cat::Drugs, true)]);
    let mut again = row("Joint");
    again["cw_cats"] = json!(["drugs"]);
    s.put_cut(1, parse_set(&json!([row("ok"), again])), Cat::Drugs.bit());
    set_shown([(Cat::Drugs, true), (Cat::Hate, true)]);
    assert!(s.lookup(1, "Joint", now).is_some(), "cut for less than is shown: drawn, and asked again for the rest");
    assert_eq!(s.take_wanted(), vec![1]);
    set_shown([]);
  }

  #[test]
  fn known_means_a_set_with_a_row_and_never_asks() {
    let mut s = Senders::default();
    assert!(!s.known(1));
    assert!(s.take_wanted().is_empty(), "looking does not ask");
    s.lookup(1, "ok", T);
    s.take_wanted();
    assert!(!s.known(1), "asked, nothing back yet");
    s.put(1, parse_set(&json!([])));
    assert!(!s.known(1), "an empty set is not a heatsync user");
    s.put(1, parse_set(&json!([row("ok")])));
    assert!(s.known(1));
    s.set_me(Some(1));
    assert!(s.is_me(1) && !s.is_me(2));
  }

  #[test]
  fn a_vouch_makes_them_known_and_no_later_answer_takes_it_back() {
    let mut s = Senders::default();
    assert!(s.vouch(7), "first word is news");
    assert!(!s.vouch(7), "the second is not");
    assert!(s.known(7) && !s.known(8));
    assert!(s.take_wanted().is_empty(), "vouching does not ask");
    s.lookup(7, "ok", T);
    s.put(7, parse_set(&json!([])));
    assert!(s.known(7), "a later answer with no set and no present does not un-know them");
    s.put(7, parse_set(&json!([row("ok")])));
    s.put(7, parse_set(&json!([])));
    assert!(s.known(7));
  }

  #[test]
  fn ownership_window() {
    let mut s = Senders::default();
    assert!(s.lookup(1, "ok", T).is_none());
    assert_eq!(s.take_wanted(), vec![1]);
    // in flight: no duplicate request
    s.lookup(1, "ok", T);
    assert!(s.take_wanted().is_empty());
    assert!(s.put(1, parse_set(&json!([row("ok")]))));
    assert!(s.lookup(1, "ok", T).is_some());
    assert!(s.lookup(1, "ok", T - SKEW_MS + 1).is_some());
    // sent before they owned it: plain text
    assert!(s.lookup(1, "ok", T - SKEW_MS - 1).is_none());
    // someone else's line never borrows this set
    assert!(s.lookup(2, "ok", T).is_none());
    assert_eq!(s.stale(1, Some("ok")), Some(true));
    assert_eq!(s.stale(99, None), None);
    // already tombstoned: not a second change
    assert_eq!(s.stale(1, Some("ok")), Some(false));
    assert!(s.lookup(1, "ok", T).is_some(), "a line from before the removal keeps it");
    // the stale refetch is already in flight
    assert_eq!(s.take_wanted(), vec![2]);
  }

  #[test]
  fn empty_answer_is_not_a_change() {
    let mut s = Senders::default();
    s.lookup(7, "x", T);
    assert!(!s.put(7, Set::new()));
  }

  // a live removal closes the window instead of deleting: what they said before still draws it, what they
  // say after (no slack) is the plain word
  #[test]
  fn a_removal_keeps_the_emote_on_lines_sent_before_it() {
    let now = crate::util::time::now_ms();
    let mut s = Senders::default();
    s.lookup(1, "ok", now);
    s.put(1, parse_set(&json!([row("ok")])));
    assert_eq!(s.stale(1, Some("ok")), Some(true));
    assert!(s.lookup(1, "ok", now - 1000).is_some(), "said before the removal");
    assert!(s.lookup(1, "ok", now + 1000).is_none(), "said after it");
    assert!(s.peek(1, "ok", now + 1000).is_none(), "not theirs any more");
  }

  // a refetch without a name they had tombstones it; a fresh live row of that name clears the tombstone
  #[test]
  fn a_refetch_missing_a_name_tombstones_it_and_a_fresh_row_clears_it() {
    let now = crate::util::time::now_ms();
    let mut s = Senders::default();
    s.lookup(1, "ok", now);
    s.put(1, parse_set(&json!([row("ok"), row("kept")])));
    assert!(s.put(1, parse_set(&json!([row("kept")]))), "a dropped name is a change");
    assert!(s.lookup(1, "ok", now - 1000).is_some(), "said while they had it");
    assert!(s.lookup(1, "ok", now + 1000).is_none(), "said after the refetch");
    s.put(1, parse_set(&json!([row("ok"), row("kept")])));
    assert!(s.lookup(1, "ok", now + 1000).is_some(), "theirs again");
  }

  // a row never stamped with added_at was never confirmed owned: a refetch without it drops it
  #[test]
  fn an_unstamped_row_is_dropped_not_tombstoned() {
    let now = crate::util::time::now_ms();
    let mut s = Senders::default();
    s.lookup(1, "x", now);
    let bare = json!({"custom_name": "x", "url": "https://cdn.7tv.app/emote/x/1x.webp", "height": 32});
    s.put(1, parse_set(&json!([bare])));
    assert!(s.lookup(1, "x", now - 1000).is_some());
    s.put(1, Set::new());
    assert!(s.lookup(1, "x", now - 1000).is_none());
  }

  // a re-add keeps the earliest start we knew, so the lines it drew on keep it
  #[test]
  fn a_re_add_keeps_the_earliest_start() {
    let mut s = Senders::default();
    s.lookup(1, "ok", T);
    s.put(1, parse_set(&json!([row("ok")])));
    let mut later = row("ok");
    later["added_at"] = json!("2026-11-01T00:00:00.000Z");
    s.put(1, parse_set(&json!([later])));
    assert!(s.lookup(1, "ok", T).is_some());
  }

  // tombstones never grow a set past its cap: the oldest go first
  #[test]
  fn tombstones_stay_bounded() {
    let mut set = Set::new();
    let one = |n: usize| parse_set(&json!([row(&format!("e{n}"))]));
    for n in 0..MAX_ROWS + 10 {
      merge(&mut set, one(n), n as i64);
    }
    assert_eq!(set.len(), MAX_ROWS);
    assert!(set.contains_key(format!("e{}", MAX_ROWS + 9).as_str()), "the live row stays");
    assert!(!set.contains_key("e0"), "the oldest tombstone went");
  }

  // the ext's _sGate: 120s before added_at for anyone, 15s for the viewer's own lines; a server `until`
  // gets the 120s after it too, a removal tombstone none
  #[test]
  fn own_lines_get_the_tight_skew() {
    let mut s = Senders::default();
    s.set_me(Some(1));
    for id in [1, 2] {
      s.lookup(id, "ok", T);
      let mut r = row("ok");
      r["until"] = json!("2026-10-31T00:00:00.000Z");
      s.put(id, parse_set(&json!([r])));
    }
    let until = parse_iso("2026-10-31T00:00:00.000Z").unwrap();
    assert!(s.lookup(1, "ok", T - OWN_SKEW_MS).is_some());
    assert!(s.lookup(1, "ok", T - OWN_SKEW_MS - 1).is_none(), "your line from before you added it");
    assert!(s.lookup(2, "ok", T - SKEW_MS).is_some(), "someone else's: the wide pad");
    assert!(s.lookup(2, "ok", T - SKEW_MS - 1).is_none());
    assert!(s.lookup(2, "ok", until + SKEW_MS - 1).is_some(), "a past pairing's until gets the pad");
    assert!(s.lookup(2, "ok", until + SKEW_MS).is_none());
  }

  // rule 8: swapping W for another emote leaves the lines sent before the swap with the picture they drew
  #[test]
  fn a_swap_keeps_the_old_picture_on_lines_sent_before_it() {
    let at = |d: u32, h: u32| parse_iso(&format!("2026-11-{d:02}T{h:02}:00:00.000Z")).unwrap();
    let mut s = Senders::default();
    s.lookup(1, "W", at(1, 0));
    let mut old = row("W");
    old["added_at"] = json!("2026-11-01T00:00:00.000Z");
    s.put(1, parse_set(&json!([old])));
    let mut new = row("W");
    new["url"] = json!("https://cdn.7tv.app/emote/NEW/1x.webp");
    new["added_at"] = json!("2026-11-02T00:00:00.000Z");
    s.put(1, parse_set(&json!([new])));
    let url = |s: &mut Senders, ts| s.lookup(1, "W", ts).map(|e| e.url.to_string());
    assert_eq!(url(&mut s, at(1, 12)).as_deref(), Some("https://cdn.7tv.app/emote/x/1x.webp"), "before the swap");
    assert_eq!(url(&mut s, at(2, 1)).as_deref(), Some("https://cdn.7tv.app/emote/NEW/1x.webp"), "after it");
    // more swaps still give every line its own picture, and the chain stays bounded
    for d in 3..10 {
      let mut r = row("W");
      r["url"] = json!(format!("https://cdn.7tv.app/emote/S{d}/1x.webp"));
      r["added_at"] = json!(format!("2026-11-{d:02}T00:00:00.000Z"));
      s.put(1, parse_set(&json!([r])));
    }
    assert!(s.map[&1].set["W"].depth() <= MAX_PRIOR + 1);
    assert_eq!(url(&mut s, at(9, 1)).as_deref(), Some("https://cdn.7tv.app/emote/S9/1x.webp"));
    assert_eq!(url(&mut s, at(7, 1)).as_deref(), Some("https://cdn.7tv.app/emote/S7/1x.webp"));
  }
}
