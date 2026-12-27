// your channel tabs follow your heatsync account, like the ext's multichat config: ws `multichat:config
// {channels, rev}` in (right after sign-in, on `multichat:pull`, and whenever any of your clients saves),
// `multichat:sync {channels}` out. the account's list is the ext's channel objects `{id, twitch, kick,
// youtube, …}`; this file maps them onto tabs and back, and holds the rules:
// - every frame is hostile: one whose list isn't a list is dropped whole; an entry the ext's own check
//   (isValidSyncedChannel) refuses is dropped, as it is there; counts and sizes are bounded
// - a frame older than the newest already applied for the same account is dropped (the ext's isStaleConfigRev)
// - the account's list wins: on sign-in it replaces the tabs you had, like the ext's (never merged)
// - entries go back as they came: fields this app has no use for, and feeds it can't open, ride along
//   untouched; an entry with nothing this app can open keeps its place in the list without a tab
// - `legsOff` (model/legs_off.rs): the chats a person took out of a tab stay out. an edit that takes a chat out
//   adds it, one that names it again clears it, an entry sent always carries the key, and a frame entry
//   without it keeps ours
use std::collections::VecDeque;

use serde_json::{Map, Value, json};

use crate::model::chan::{self, Spec};
use crate::model::kick_leg;
use crate::model::legs_off;
use crate::model::message::Platform;
use crate::model::sendto::Targets;
use crate::model::tab_legs;

// the server refuses a longer list (handleMultichatSync)
pub const MAX_CHANNELS: usize = 50;
// an id is a channel name or `yt-<ms>`; the whole entry a few dozen bytes plus whatever another client adds
const MAX_ID: usize = 64;
const MAX_ENTRY: usize = 2048;
// lists sent and not echoed yet
const MAX_PENDING: usize = 8;

pub type Raw = Map<String, Value>;

// the newest rev applied, and for which account (the ext's mcConfigRevSeen)
#[derive(Debug, PartialEq)]
pub struct Seen {
  user: Option<Box<str>>,
  rev: f64,
}

impl Default for Seen {
  fn default() -> Self {
    Seen { user: None, rev: -1.0 }
  }
}

// the ext's isStaleConfigRev: a server read races the write of a push, so a frame read before a write can land
// after its echo and lay the old list back. older than the newest applied for this account = stale. no stamp
// (an older server) always applies and leaves the mark alone. marks the rev seen when it isn't stale
pub fn is_stale(seen: &mut Seen, user: &str, rev: Option<f64>) -> bool {
  let Some(rev) = rev.filter(|r| r.is_finite()) else { return false };
  if seen.user.as_deref() != Some(user) {
    seen.user = Some(user.into());
    seen.rev = -1.0;
  }
  if rev < seen.rev {
    return true;
  }
  seen.rev = rev;
  false
}

// what a `multichat:config` frame carries once checked
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
  pub list: Vec<Raw>,
  pub rev: Option<f64>,
}

// None = no list in it: dropped whole, nothing changes
pub fn frame(v: &Value) -> Option<Frame> {
  let list = v.get("channels")?.as_array()?;
  let list = list.iter().filter(|c| valid(c)).filter_map(Value::as_object).take(MAX_CHANNELS).cloned().collect();
  Some(Frame { list, rev: v.get("rev").and_then(Value::as_f64) })
}

// js truthiness, which the ext's checks lean on: a leg that is null, false, 0 or "" is just absent
fn truthy(v: Option<&Value>) -> bool {
  match v {
    None | Some(Value::Null) => false,
    Some(Value::Bool(b)) => *b,
    Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
    Some(Value::String(s)) => !s.is_empty(),
    Some(_) => true,
  }
}

fn word(s: &str, max: usize, extra: &[u8]) -> bool {
  (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || extra.contains(&b))
}

// the ext's isValidSyncedChannel (twitch is sent to irc: login-shaped; kick adds `-`; youtube a bare handle
// or UC id, or a full https youtube url; no line breaks), plus the server's rule that every entry has a
// string id, and our size bounds
pub fn valid(ch: &Value) -> bool {
  let Some(o) = ch.as_object() else { return false };
  let id_ok = o
    .get("id")
    .and_then(Value::as_str)
    .is_some_and(|i| (1..=MAX_ID).contains(&i.len()) && !i.contains(char::is_control));
  if !id_ok || serde_json::to_string(o).map_or(true, |s| s.len() > MAX_ENTRY) {
    return false;
  }
  let leg = |k: &str, ok: &dyn Fn(&str) -> bool| !truthy(o.get(k)) || o.get(k).and_then(Value::as_str).is_some_and(ok);
  leg("twitch", &|s| word(s, 25, b""))
    && leg("kick", &|s| word(s, 25, b"-"))
    && leg("youtube", &|s| {
      let bare = word(s.strip_prefix('@').unwrap_or(s), 100, b".-");
      let lower = s.get(..24).unwrap_or(s).to_ascii_lowercase();
      let url = lower.starts_with("https://youtube.com/") || lower.starts_with("https://www.youtube.com/");
      !s.contains(['\r', '\n']) && (bare || url)
    })
}

fn text<'a>(o: &'a Raw, k: &str) -> &'a str {
  o.get(k).and_then(Value::as_str).unwrap_or("")
}

// the feeds of an entry this app can open (a leg it can't, a youtube /c/ link say, is left out here and kept in the entry),
// its extra channels (`more`) included
pub fn spec(o: &Raw) -> Spec {
  let extras = tab_legs::extras_of_map(o);
  Spec::lenient(text(o, "twitch"), text(o, "kick"), text(o, "youtube"))
    .with_more(extras.iter().map(|l| (l.platform, l.value.as_str())))
}

fn has_feed(s: &Spec) -> bool {
  !s.label().is_empty()
}

// one entry of the account's list. `tab`: it has a tab here (false: nothing this app can open, or a feed an
// earlier entry already has; it rides along in place)
#[derive(Debug, Clone, PartialEq)]
struct Entry {
  raw: Raw,
  tab: bool,
}

// the account's tab list as this window last agreed with it, and the sends not echoed yet
#[derive(Default)]
pub struct TabSync {
  seen: Seen,
  list: Vec<Entry>,
  pending: VecDeque<Vec<Value>>,
  // a change made while the socket was down: it goes up when the socket signs in again
  pub owed: bool,
  // chats the next send takes out of a tab without marking them cleared: a check took them off, not a person
  quiet: Vec<&'static str>,
}

impl TabSync {
  fn set_list(&mut self, list: Vec<Raw>) {
    let mut taken: Vec<Spec> = Vec::with_capacity(list.len());
    self.list = list
      .into_iter()
      .map(|raw| {
        let mut raw = raw;
        legs_off::normalize(&mut raw);
        let s = spec(&raw);
        let tab = has_feed(&s) && s.check(&taken).is_ok();
        if tab {
          taken.push(s);
        }
        Entry { raw, tab }
      })
      .collect();
  }

  // the chats the account says were taken out of this tab on purpose (empty when it has no entry)
  pub fn legs_off(&self, s: &Spec) -> Vec<String> {
    self.list.iter().find(|e| e.tab && spec(&e.raw) == *s).map(|e| legs_off::of(&e.raw)).unwrap_or_default()
  }

  // the next send takes `leg` off a tab without marking it cleared: a check dropped it, not a person
  pub fn drop_unmarked(&mut self, leg: &'static str) {
    self.quiet.push(leg);
  }

  fn values(&self) -> Vec<Value> {
    self.list.iter().map(|e| Value::Object(e.raw.clone())).collect()
  }

  // the channel tabs the account's list makes, in its order
  pub fn tabs(&self) -> Vec<Spec> {
    self.list.iter().filter(|e| e.tab).map(|e| spec(&e.raw)).collect()
  }

  // the account's id for a tab (the name its read time is kept under), when the list has an entry for it
  pub fn id_of(&self, t: &Spec) -> Option<Box<str>> {
    let e = self.list.iter().find(|e| e.tab && spec(&e.raw) == *t)?;
    Some(text(&e.raw, "id")).filter(|i| !i.is_empty()).map(Into::into)
  }

  // the tab an id names, when the list has an entry for it that is a tab here
  pub fn spec_of(&self, id: &str) -> Option<Spec> {
    self.list.iter().find(|e| e.tab && text(&e.raw, "id") == id).map(|e| spec(&e.raw))
  }

  // a frame from the account: Some(the tabs to show) when it changes them, None when it is stale or our own
  // echo. `user` is who the socket is signed in as
  pub fn inbound(&mut self, user: &str, f: Frame) -> Option<Vec<Spec>> {
    if is_stale(&mut self.seen, user, f.rev) {
      return None;
    }
    let vals: Vec<Value> = f.list.iter().cloned().map(Value::Object).collect();
    // the echo of a send of ours: the newest one is already what we show; an older one would undo the
    // sends after it, which are on their way
    if let Some(i) = self.pending.iter().position(|p| *p == vals) {
      self.pending.drain(..=i);
      return None;
    }
    self.pending.clear();
    // an entry without the key is an older app's: "did not look", not "none", so it keeps ours
    let mut list = f.list;
    for r in list.iter_mut().filter(|r| !r.contains_key("legsOff")) {
      if let Some(e) = self.list.iter().find(|e| text(&e.raw, "id") == text(r, "id")) {
        legs_off::put(r, legs_off::of(&e.raw));
      }
    }
    self.set_list(list);
    Some(self.tabs())
  }

  // the kick channels the account's tabs hold that nobody typed (the twitch name, no `kickExplicit`): each one
  // is asked of heatsync, and a conclusive no takes it off (model/kick_leg.rs)
  pub fn guessed_kicks(&self) -> Vec<Box<str>> {
    let on = |r: &Raw, k| truthy(r.get(k));
    self
      .list
      .iter()
      .filter(|e| e.tab)
      .filter(|e| {
        let (twitch, kick) = (text(&e.raw, "twitch"), text(&e.raw, "kick"));
        kick_leg::guessed(&kick_leg::Entry { twitch, kick, explicit: on(&e.raw, "kickExplicit") })
      })
      .map(|e| text(&e.raw, "kick").to_ascii_lowercase().into())
      .collect()
  }

  // what the account says a tab sends to (the ext's `sendTargets` in its entry); untouched when it has none
  pub fn targets_of(&self, s: &Spec) -> Targets {
    let e = self.list.iter().find(|e| e.tab && spec(&e.raw) == *s);
    Targets::from_value(e.and_then(|e| e.raw.get("sendTargets")))
  }

  // the tabs' choices written into their entries, in the ext's shape (other keys stay). Some(the list to
  // send) when an entry changed, None when the account has them already or a tab has no entry yet
  pub fn apply_targets(&mut self, want: &[(Spec, Targets)]) -> Option<Vec<Value>> {
    let mut changed = false;
    for (s, t) in want {
      if let Some(e) = self.list.iter_mut().find(|e| e.tab && spec(&e.raw) == *s) {
        let before = e.raw.clone();
        t.write(&mut e.raw);
        changed |= e.raw != before;
      }
    }
    if !changed {
      return None;
    }
    let vals = self.values();
    if self.pending.len() == MAX_PENDING {
      self.pending.pop_front();
    }
    self.pending.push_back(vals.clone());
    Some(vals)
  }

  // the list to send for your channel tabs (in order), or None when the account has it already
  pub fn outbound(&mut self, tabs: &[Spec], now_ms: i64) -> Option<Vec<Value>> {
    let quiet = std::mem::take(&mut self.quiet);
    let next = self.build(tabs, now_ms, &quiet);
    let vals: Vec<Value> = next.iter().cloned().map(Value::Object).collect();
    if vals == self.values() {
      return None;
    }
    self.set_list(next);
    if self.pending.len() == MAX_PENDING {
      self.pending.pop_front();
    }
    self.pending.push_back(vals.clone());
    Some(vals)
  }

  fn build(&self, tabs: &[Spec], now_ms: i64, quiet: &[&str]) -> Vec<Raw> {
    let mut used = vec![false; self.list.len()];
    let mut out: Vec<Option<Raw>> = vec![None; tabs.len()];
    // the same feeds: the entry as it is
    for (t, slot) in tabs.iter().zip(out.iter_mut()) {
      if let Some(i) = (0..self.list.len()).find(|&i| !used[i] && self.list[i].tab && spec(&self.list[i].raw) == *t) {
        used[i] = true;
        *slot = Some(self.list[i].raw.clone());
      }
    }
    // an edited tab: the entry it shares a feed with keeps its other fields
    for (t, slot) in tabs.iter().zip(out.iter_mut()).filter(|(_, s)| s.is_none()) {
      if let Some(i) =
        (0..self.list.len()).find(|&i| !used[i] && self.list[i].tab && shares(&spec(&self.list[i].raw), t))
      {
        used[i] = true;
        let others: Vec<&str> =
          self.list.iter().enumerate().filter(|e| e.0 != i).map(|e| text(&e.1.raw, "id")).collect();
        *slot = Some(retarget(&self.list[i].raw, t, &others, quiet));
      }
    }
    // as many tabs as entries with one: nothing was added or removed, so a tab still unpaired was edited out of
    // every feed it had, and takes the unpaired entry in its place
    if tabs.len() == self.list.iter().filter(|e| e.tab).count() {
      let mut free = (0..self.list.len()).filter(|&i| !used[i] && self.list[i].tab).collect::<Vec<_>>().into_iter();
      for (t, slot) in tabs.iter().zip(out.iter_mut()).filter(|(_, s)| s.is_none()) {
        let Some(i) = free.next() else { break };
        let others: Vec<&str> =
          self.list.iter().enumerate().filter(|e| e.0 != i).map(|e| text(&e.1.raw, "id")).collect();
        *slot = Some(retarget(&self.list[i].raw, t, &others, quiet));
      }
    }
    let mut res: Vec<Raw> = Vec::with_capacity(self.list.len().max(tabs.len()));
    for (t, slot) in tabs.iter().zip(out) {
      let raw = match slot {
        Some(r) => r,
        None => {
          let ids: Vec<&str> =
            self.list.iter().map(|e| text(&e.raw, "id")).chain(res.iter().map(|r| text(r, "id"))).collect();
          fresh(t, &ids, now_ms)
        }
      };
      res.push(raw);
    }
    // the riders, back at their places
    for (i, e) in self.list.iter().enumerate().filter(|e| !e.1.tab) {
      res.insert(i.min(res.len()), e.raw.clone());
    }
    res.truncate(MAX_CHANNELS);
    res
  }

  // the list worth keeping between runs, so what other clients store survives a change made before the
  // account answers (store `tabsync`)
  pub fn saved(&self, user: &str) -> String {
    json!({"user": user, "channels": self.values()}).to_string()
  }

  // a saved list, for this account only, checked like a frame
  pub fn load(&mut self, user: &str, text: &str) {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return };
    if v.get("user").and_then(Value::as_str) != Some(user) {
      return;
    }
    if let Some(f) = frame(&v) {
      self.set_list(f.list);
    }
  }
}

// two specs hold a channel in common
fn shares(a: &Spec, b: &Spec) -> bool {
  let keys = |s: &Spec| s.legs().into_iter().map(|(p, v)| tab_legs::leg_key(p, v)).collect::<Vec<_>>();
  let mine = keys(a);
  keys(b).iter().any(|k| mine.contains(k))
}

// an entry's `more` for the tab `t`: the extras it holds that this app can't read ride along as they are, one it
// can read stays only while `t` still has it, and what `t` added comes last; then cleaned like a writer's (capped,
// no repeats). None = the entry has none and the tab wants none (an entry without the key is an older client's)
fn more_for(raw: &Raw, t: &Spec, always: bool) -> Option<Value> {
  let mine: Vec<String> = t.more.iter().map(|(p, v)| tab_legs::leg_key(*p, v)).collect();
  let mut items: Vec<Value> = Vec::new();
  let mut have: Vec<String> = Vec::new();
  for item in raw.get("more").and_then(Value::as_array).into_iter().flatten() {
    let read = item.as_object().filter(|o| o.len() == 1).and_then(|o| {
      let (k, v) = o.iter().next()?;
      let p = Platform::from_name(k).filter(|_| k != "yt")?;
      let v = v.as_str()?;
      chan::leg_ok(p, v).then(|| tab_legs::leg_key(p, v))
    });
    match read {
      Some(key) if !mine.contains(&key) => continue,
      Some(key) => have.push(key),
      None => {}
    }
    items.push(item.clone());
  }
  for (p, v) in &t.more {
    if !have.contains(&tab_legs::leg_key(*p, v)) {
      let wire = if *p == Platform::Youtube { yt_wire(v) } else { v.clone() };
      items.push(json!({ p.name(): wire }));
    }
  }
  if items.is_empty() && !always && !raw.contains_key("more") {
    return None;
  }
  let mut e = raw.clone();
  e.insert("more".into(), Value::Array(items));
  Some(Value::Array(tab_legs::clean_more(&Value::Object(e))))
}

// the legs a send can name now: sendTargets keys that name an extra the tab no longer has are dropped
fn prune_targets(r: &mut Raw) {
  let keys: Vec<String> = tab_legs::legs_of_map(r).into_iter().map(|l| l.key).collect();
  let Some(o) = r.get_mut("sendTargets").and_then(Value::as_object_mut) else { return };
  let before = o.len();
  o.retain(|k, _| !k.contains(':') || keys.contains(k));
  if o.len() != before && o.is_empty() {
    r.remove("sendTargets");
  }
}

// youtube as the website and the ext's import store it: the bare handle
fn yt_wire(key: &str) -> String {
  key.trim_start_matches('@').to_owned()
}

// an entry's feeds changed to `t`. a leg this app can't read is left as it is; one it can is rewritten only
// when it now means something else (so `Fo_one` and a youtube url stay as written). the id follows the ext's
// edit: the twitch name, else the kick slug, else the old id (kept when another entry has it)
fn retarget(raw: &Raw, t: &Spec, others: &[&str], quiet: &[&str]) -> Raw {
  let mut r = raw.clone();
  let old = spec(raw);
  let (mut gone, mut back) = (Vec::new(), Vec::new());
  for (k, now, was, wire) in [
    ("twitch", &t.twitch, &old.twitch, t.twitch.clone()),
    ("kick", &t.kick, &old.kick, t.kick.clone()),
    ("youtube", &t.youtube, &old.youtube, yt_wire(&t.youtube)),
  ] {
    let unreadable = truthy(raw.get(k)) && was.is_empty();
    // a chat the tab had and no longer has is taken out on purpose; one it has is not
    if !now.is_empty() {
      back.push(k);
    } else if truthy(raw.get(k)) && !unreadable {
      gone.push(k);
    }
    if unreadable || now == was {
      continue;
    }
    if !now.is_empty() || raw.contains_key(k) {
      r.insert(k.into(), Value::String(wire));
    }
    // a kick leg put on here was asked for; one taken off takes its explicit mark and send choice with it
    if k == "kick" {
      if now.is_empty() {
        r.remove("kickExplicit");
        if let Some(o) = r.get_mut("sendTargets").and_then(Value::as_object_mut) {
          o.remove("kick");
        }
      } else {
        r.insert("kickExplicit".into(), Value::Bool(true));
      }
    }
  }
  if let Some(m) = more_for(raw, t, false) {
    r.insert("more".into(), m);
  }
  legs_off::put(&mut r, legs_off::edited(raw, &gone, &back, quiet));
  prune_targets(&mut r);
  let id = if t.twitch.is_empty() { &t.kick } else { &t.twitch };
  if !id.is_empty() && !others.contains(&id.as_str()) {
    r.insert("id".into(), Value::String(id.clone()));
  }
  r
}

// a new tab's entry, the ext's add-form shape. the id is its first feed's name (`yt-<ms>` for youtube alone),
// made unique when another entry has it
fn fresh(t: &Spec, ids: &[&str], now_ms: i64) -> Raw {
  let base = match (t.twitch.as_str(), t.kick.as_str()) {
    ("", "") => format!("yt-{now_ms}"),
    ("", k) => k.to_owned(),
    (tw, _) => tw.to_owned(),
  };
  let reserved = |s: &str| ids.contains(&s) || chan::RESERVED.contains(&s);
  let id =
    (0..).map(|n| if n == 0 { base.clone() } else { format!("{base}-{n}") }).find(|s| !reserved(s)).unwrap_or(base);
  let mut r = Raw::new();
  r.insert("id".into(), id.into());
  r.insert("twitch".into(), t.twitch.clone().into());
  r.insert("kick".into(), t.kick.clone().into());
  if !t.kick.is_empty() {
    r.insert("kickExplicit".into(), true.into());
  }
  r.insert("youtube".into(), yt_wire(&t.youtube).into());
  if let Some(m) = more_for(&r, t, true) {
    r.insert("more".into(), m);
  }
  legs_off::put(&mut r, Vec::new());
  r
}

#[cfg(test)]
mod tests {
  use super::*;

  fn sp(t: &str, k: &str, y: &str) -> Spec {
    Spec::parse(t, k, y).unwrap()
  }

  // an entry as this app sends it: the one thing it adds to what came is the key it always writes
  fn sent(mut v: Value) -> Value {
    if v.get("legsOff").is_none() {
      v["legsOff"] = json!([]);
    }
    v
  }

  fn fr(list: Value, rev: Option<f64>) -> Frame {
    let mut v = json!({"type": "multichat:config", "channels": list});
    if let Some(r) = rev {
      v["rev"] = json!(r);
    }
    frame(&v).unwrap()
  }

  // the ext's own tests for isStaleConfigRev, line for line
  #[test]
  fn an_older_rev_is_dropped_equal_or_newer_applies() {
    let mut seen = Seen::default();
    assert!(!is_stale(&mut seen, "a", Some(5.0)));
    assert!(is_stale(&mut seen, "a", Some(4.0)));
    assert!(!is_stale(&mut seen, "a", Some(5.0)));
    assert!(!is_stale(&mut seen, "a", Some(6.0)));
    assert!(is_stale(&mut seen, "a", Some(5.0)));
    // no stamp always applies and leaves the mark alone
    let mut seen = Seen { user: Some("a".into()), rev: 9.0 };
    assert!(!is_stale(&mut seen, "a", None));
    assert_eq!(seen.rev, 9.0);
    // another account starts fresh
    assert!(!is_stale(&mut seen, "b", Some(1.0)));
    assert_eq!(seen, Seen { user: Some("b".into()), rev: 1.0 });
  }

  #[test]
  fn a_stale_frame_never_lays_old_tabs_back() {
    let mut s = TabSync::default();
    let new = fr(json!([{"id": "fo_one", "twitch": "fo_one"}, {"id": "x_q", "kick": "x_q"}]), Some(7.0));
    assert_eq!(s.inbound("me", new), Some(vec![sp("fo_one", "", ""), sp("", "x_q", "")]));
    let old = fr(json!([{"id": "fo_one", "twitch": "fo_one"}]), Some(6.0));
    assert_eq!(s.inbound("me", old), None);
    assert_eq!(s.tabs(), [sp("fo_one", "", ""), sp("", "x_q", "")]);
    // equal applies
    let same_rev = fr(json!([{"id": "a", "twitch": "a"}]), Some(7.0));
    assert_eq!(s.inbound("me", same_rev), Some(vec![sp("a", "", "")]));
  }

  // the ext's isValidSyncedChannel cases, plus our bounds
  #[test]
  fn entries_are_checked_like_the_ext_does() {
    for ok in [
      json!({"id": "a", "twitch": "Fo_one_1"}),
      json!({"id": "a", "kick": "some-one"}),
      json!({"id": "a", "youtube": "lofigirl"}),
      json!({"id": "a", "youtube": "@lofi.girl"}),
      json!({"id": "a", "youtube": "https://www.youtube.com/c/someone"}),
      json!({"id": "a", "youtube": "https://www.youtube.com/@x/live"}),
      json!({"id": "a", "twitch": "", "kick": null, "youtube": 0}),
    ] {
      assert!(valid(&ok), "{ok}");
    }
    for bad in [
      json!("fo_one"),
      json!(null),
      json!({"twitch": "fo_one"}),
      json!({"id": 5, "twitch": "fo_one"}),
      json!({"id": "a".repeat(65)}),
      json!({"id": "a", "twitch": "bad name"}),
      json!({"id": "a", "twitch": "x\r\nJOIN #y"}),
      json!({"id": "a", "twitch": "a".repeat(26)}),
      json!({"id": "a", "twitch": 5}),
      json!({"id": "a", "kick": "a.b"}),
      json!({"id": "a", "youtube": "http://youtube.com/@x"}),
      json!({"id": "a", "youtube": "https://evil.example/x"}),
      json!({"id": "a", "youtube": "https://youtube.com/@x\n"}),
      json!({"id": "a", "twitch": "a", "extra": "x".repeat(MAX_ENTRY)}),
    ] {
      assert!(!valid(&bad), "{bad}");
    }
    // a frame without a list is dropped whole; the bad entries of one with a list are dropped, the rest kept
    assert_eq!(frame(&json!({"type": "multichat:config", "channels": {"a": 1}})), None);
    assert_eq!(frame(&json!({"type": "multichat:config"})), None);
    let f = fr(json!([{"id": "a", "twitch": "a"}, {"id": "b", "twitch": "b c"}, 7]), Some(1.0));
    assert_eq!(f.list.len(), 1);
    let many: Vec<Value> = (0..80).map(|i| json!({"id": format!("c{i}"), "twitch": format!("c{i}")})).collect();
    assert_eq!(fr(json!(many), None).list.len(), MAX_CHANNELS);
  }

  #[test]
  fn what_the_ext_stores_goes_back_untouched() {
    let mut s = TabSync::default();
    let list = json!([
      {"id": "fo_one", "twitch": "Fo_one", "kick": "", "youtube": "https://www.youtube.com/@fo_one/live",
        "sendTargets": {"twitch": true, "kick": false}, "youtubeExplicit": true, "future": [1, {"x": 2}]},
      {"id": "yt-1", "youtube": "https://www.youtube.com/c/someone"},
      {"id": "linked_5", "twitch": "x_q", "kick": "x_q", "preview": true},
    ]);
    let tabs = s.inbound("me", fr(list.clone(), Some(1.0))).unwrap();
    // the UC-only entry has nothing this app can open: no tab, still in the list
    assert_eq!(tabs, [sp("fo_one", "", "@fo_one"), sp("x_q", "x_q", "")]);
    // the same tabs send nothing
    assert_eq!(s.outbound(&tabs, 0), None);
    // reordered: the entries move whole, the rider keeps its place
    let out = s.outbound(&[tabs[1].clone(), tabs[0].clone()], 0).unwrap();
    assert_eq!(out, [sent(list[2].clone()), sent(list[1].clone()), sent(list[0].clone())]);
    // a new tab is the ext's add-form shape
    let out = s.outbound(&[tabs[1].clone(), tabs[0].clone(), sp("", "", "@lofi")], 9).unwrap();
    assert_eq!(out[3], json!({"id": "yt-9", "twitch": "", "kick": "", "youtube": "lofi", "more": [], "legsOff": []}));
    // removed: gone, everything else as it was
    let out = s.outbound(&[tabs[0].clone()], 9).unwrap();
    assert_eq!(out, [sent(list[0].clone()), sent(list[1].clone())]);
  }

  #[test]
  fn a_tabs_send_choice_is_read_and_written_in_the_exts_shape() {
    let mut s = TabSync::default();
    let list = json!([
      {"id": "fo_one", "twitch": "fo_one", "kick": "fo_one", "sendTargets": {"kick": false}, "preview": true},
      {"id": "x_q", "twitch": "x_q"},
    ]);
    s.inbound("me", fr(list, None));
    let (f, x) = (sp("fo_one", "fo_one", ""), sp("x_q", "", ""));
    let both = ["twitch", "kick"];
    assert_eq!(s.targets_of(&f).resolve(&both, &[], &[], None), ["twitch"], "false is not chosen");
    assert_eq!(s.targets_of(&x), Targets::default());
    // flipping it here writes the ext's keys, keeps the rest, and goes up once
    let t = s.targets_of(&f).toggled(&both, &[], &[], "kick", true).unwrap();
    let out = s.apply_targets(&[(f.clone(), t.clone()), (x.clone(), Targets::default())]).unwrap();
    assert_eq!(out[0]["sendTargets"], json!({"twitch": true, "kick": true}), "every joined leg written out");
    assert_eq!(out[0]["preview"], json!(true));
    assert_eq!(
      out[1],
      json!({"id": "x_q", "twitch": "x_q", "legsOff": []}),
      "an untouched tab changes nothing but the key"
    );
    assert_eq!(s.apply_targets(&[(f.clone(), t.clone())]), None, "nothing new, nothing sent");
    // our own echo of it changes nothing; reordering carries the choice with its entry
    assert!(s.inbound("me", fr(Value::Array(out), None)).is_none());
    let out = s.outbound(&[x, f], 0).unwrap();
    assert_eq!(out[1]["sendTargets"], json!({"twitch": true, "kick": true}));
  }

  #[test]
  fn an_edited_tab_keeps_its_other_fields() {
    let mut s = TabSync::default();
    let list = json!([
      {"id": "fo_one", "twitch": "fo_one", "kick": "", "youtube": "", "sendTargets": {"kick": false}},
      {"id": "ch", "twitch": "ch", "youtube": "https://www.youtube.com/c/someone"},
    ]);
    s.inbound("me", fr(list, None));
    // kick added to fo_one: typed here, so marked as asked for (no client judges it a guess)
    let out = s.outbound(&[sp("fo_one", "fo_one", ""), sp("ch", "", "")], 0).unwrap();
    assert_eq!(
      out[0],
      json!({"id": "fo_one", "twitch": "fo_one", "kick": "fo_one", "kickExplicit": true, "youtube": "", "sendTargets": {"kick": false}, "legsOff": []})
    );
    // twitch renamed on the entry with a feed we can't read: the id follows twitch, the UC leg stays
    let out = s.outbound(&[sp("fo_one", "fo_one", ""), sp("ch2", "", "")], 0).unwrap();
    assert_eq!(out[1], sent(json!({"id": "ch2", "twitch": "ch2", "youtube": "https://www.youtube.com/c/someone"})));
  }

  // the ext's rule on sign-in: the account's list replaces the tabs you had, it is not merged
  #[test]
  fn on_sign_in_the_accounts_list_wins() {
    let mut s = TabSync::default();
    // before the account has said anything, a local change builds fresh entries
    let out = s.outbound(&[sp("a", "", ""), sp("b", "", "")], 0).unwrap();
    assert_eq!(out.len(), 2);
    s = TabSync::default();
    let got = s.inbound("me", fr(json!([{"id": "c", "twitch": "c"}]), Some(3.0)));
    assert_eq!(got, Some(vec![sp("c", "", "")]));
    // duplicates and reserved names in the account's list ride along without a second tab
    let got = s.inbound(
      "me",
      fr(json!([{"id": "c", "twitch": "c"}, {"id": "c2", "twitch": "c"}, {"id": "live", "twitch": "live"}]), None),
    );
    assert_eq!(got, Some(vec![sp("c", "", "")]));
    assert_eq!(s.outbound(&[sp("c", "", "")], 0), None);
  }

  #[test]
  fn our_own_echoes_change_nothing() {
    let mut s = TabSync::default();
    s.inbound("me", fr(json!([]), Some(1.0)));
    let a = s.outbound(&[sp("a", "", "")], 0).unwrap();
    let b = s.outbound(&[sp("a", "", ""), sp("b", "", "")], 0).unwrap();
    // the echo of the first send lands after the second went out: it must not undo it
    assert_eq!(
      s.inbound("me", Frame { list: a.iter().filter_map(|v| v.as_object().cloned()).collect(), rev: Some(2.0) }),
      None
    );
    assert_eq!(
      s.inbound("me", Frame { list: b.iter().filter_map(|v| v.as_object().cloned()).collect(), rev: Some(3.0) }),
      None
    );
    assert_eq!(s.tabs(), [sp("a", "", ""), sp("b", "", "")]);
    // another client's change applies
    let got = s.inbound("me", fr(json!([{"id": "b", "twitch": "b"}]), Some(4.0)));
    assert_eq!(got, Some(vec![sp("b", "", "")]));
  }

  #[test]
  fn the_saved_list_is_for_its_account_only() {
    let mut s = TabSync::default();
    s.inbound("me", fr(json!([{"id": "a", "twitch": "a", "x": 1}]), Some(1.0)));
    let saved = s.saved("me");
    let mut t = TabSync::default();
    t.load("someone", &saved);
    assert!(t.tabs().is_empty());
    t.load("me", &saved);
    assert_eq!(t.tabs(), [sp("a", "", "")]);
    assert_eq!(t.outbound(&[sp("a", "", "")], 0), None, "the extras are known: nothing to send");
    t.load("me", "{not json");
    assert_eq!(t.tabs(), [sp("a", "", "")]);
  }

  #[test]
  fn extra_channels_round_trip_and_never_lose_what_this_app_cannot_read() {
    let mut s = TabSync::default();
    let list = json!([
      {"id": "fo_one", "twitch": "fo_one", "kick": "", "youtube": "",
        "more": [{"twitch": "X_q"}, {"youtube": "https://www.youtube.com/c/oldname"}, {"kick": "sxb"}, {"bogus": 1}],
        "sendTargets": {"twitch": true, "twitch:x_q": true, "kick:sxb": false}},
      {"id": "lone", "twitch": "lone"},
    ]);
    let tabs = s.inbound("me", fr(list.clone(), Some(1.0))).unwrap();
    // the readable extras ride on the tab, in order; the /c/ link and the junk item do not
    let held = |more: &[(Platform, &str)]| Spec {
      twitch: "fo_one".into(),
      more: more.iter().map(|(p, v)| (*p, v.to_string())).collect(),
      ..Spec::default()
    };
    assert_eq!(tabs[0], held(&[(Platform::Twitch, "x_q"), (Platform::Kick, "sxb")]));
    assert_eq!(tabs[0].full_line(), "fo_one +x_q +kick:sxb");
    // nothing changed: nothing sent, and the entry is exactly what came
    assert_eq!(s.outbound(&tabs, 0), None);
    // the tab drops x_q and adds a third twitch channel: the unreadable items stay, the dropped one goes, its
    // send choice goes with it, and the new one is appended
    let want = [held(&[(Platform::Twitch, "other"), (Platform::Kick, "sxb")]), tabs[1].clone()];
    let out = s.outbound(&want, 0).unwrap();
    assert_eq!(
      out[0]["more"],
      json!([{"youtube": "https://www.youtube.com/c/oldname"}, {"kick": "sxb"}, {"twitch": "other"}])
    );
    assert_eq!(out[0]["sendTargets"], json!({"twitch": true, "kick:sxb": false}), "the dropped leg's choice is pruned");
    assert_eq!(out[1], sent(list[1].clone()));
    // an entry an older client wrote (no `more`) stays without it until an extra is added
    let out = s.outbound(&[want[0].clone(), sp("lone", "", "")], 0);
    assert_eq!(out, None);
    let out = s.outbound(&[want[0].clone(), sp("lone third", "", "")], 0).unwrap();
    assert_eq!(out[1], json!({"id": "lone", "twitch": "lone", "more": [{"twitch": "third"}], "legsOff": []}));
  }

  #[test]
  fn editing_only_the_extras_edits_the_same_entry() {
    let mut s = TabSync::default();
    let list = json!([{"id": "a", "twitch": "a", "more": [], "preview": true}]);
    s.inbound("me", fr(list, None));
    let out = s.outbound(&[sp("a b", "", "")], 0).unwrap();
    assert_eq!(out, [json!({"id": "a", "twitch": "a", "more": [{"twitch": "b"}], "preview": true, "legsOff": []})]);
    let out = s.outbound(&[sp("a", "", "")], 0).unwrap();
    assert_eq!(out, [json!({"id": "a", "twitch": "a", "more": [], "preview": true, "legsOff": []})]);
  }

  // legsOff: the chats a person took out of a tab stay out (model/legs_off.rs)
  #[test]
  fn a_chat_taken_out_is_marked_and_stays_out_through_the_account() {
    let mut s = TabSync::default();
    let list =
      json!([{"id": "fo_one", "twitch": "fo_one", "kick": "fo_one", "kickExplicit": true, "youtube": "fo_one"}]);
    let tabs = s.inbound("me", fr(list, Some(1.0))).unwrap();
    assert_eq!(tabs, [sp("fo_one", "fo_one", "@fo_one")]);
    // the list had no key: it is written now, `[]`, with the first change
    let out = s.outbound(&[sp("fo_one", "", "@fo_one")], 0).unwrap();
    assert_eq!(out[0]["legsOff"], json!(["kick"]), "the kick leg taken out is marked");
    // the echo is ours; the account's copy carries the mark back to every app
    assert!(s.inbound("me", fr(Value::Array(out.clone()), Some(2.0))).is_none());
    assert_eq!(s.legs_off(&sp("fo_one", "", "@fo_one")), ["kick"]);
    // a later change of the tab keeps it
    let out = s.outbound(&[sp("fo_one", "", "")], 0).unwrap();
    assert_eq!(out[0]["legsOff"], json!(["kick", "youtube"]));
    // naming a chat again clears only it
    let out = s.outbound(&[sp("fo_one", "fo_one", "")], 0).unwrap();
    assert_eq!(out[0]["legsOff"], json!(["youtube"]));
    assert_eq!(out[0]["kick"], json!("fo_one"));
    let out = s.outbound(&[sp("fo_one", "fo_one", "@fo_one")], 0).unwrap();
    assert_eq!(out[0]["legsOff"], json!([]), "adding it back clears it, and the key is still written");
  }

  #[test]
  fn legs_off_round_trips_with_words_this_app_does_not_know() {
    let mut s = TabSync::default();
    let list = json!([
      {"id": "a", "twitch": "a", "legsOff": ["youtube", "tiktok", "kick", 7, "kick"]},
      {"id": "b", "twitch": "b", "legsOff": "kick"},
      {"id": "c", "twitch": "c"},
    ]);
    let tabs = s.inbound("me", fr(list, None)).unwrap();
    // read in the writers' order, the unknown word behind, a malformed value as none
    assert_eq!(s.legs_off(&tabs[0]), ["kick", "youtube", "tiktok"]);
    assert!(s.legs_off(&tabs[1]).is_empty());
    // a reorder sends every entry whole, the key on each of them, the unknown word kept
    let out = s.outbound(&[tabs[2].clone(), tabs[1].clone(), tabs[0].clone()], 0).unwrap();
    assert_eq!(out[0]["legsOff"], json!([]));
    assert_eq!(out[1]["legsOff"], json!([]));
    assert_eq!(out[2]["legsOff"], json!(["kick", "youtube", "tiktok"]));
    // the saved list keeps it between runs
    let saved = s.saved("me");
    let mut t = TabSync::default();
    t.load("me", &saved);
    assert_eq!(t.legs_off(&tabs[0]), ["kick", "youtube", "tiktok"]);
  }

  #[test]
  fn an_incoming_tab_without_the_key_keeps_ours() {
    let mut s = TabSync::default();
    s.inbound(
      "me",
      fr(json!([{"id": "a", "twitch": "a", "legsOff": ["kick"]}, {"id": "b", "twitch": "b"}]), Some(1.0)),
    );
    // an older app's save: no key on either tab, and a changed rev
    let got =
      s.inbound("me", fr(json!([{"id": "a", "twitch": "a"}, {"id": "b", "twitch": "b", "youtube": "bbb"}]), Some(2.0)));
    assert_eq!(got, Some(vec![sp("a", "", ""), sp("b", "", "@bbb")]));
    assert_eq!(s.legs_off(&sp("a", "", "")), ["kick"]);
    // a frame that has the key is taken as written, `[]` included
    s.inbound("me", fr(json!([{"id": "a", "twitch": "a", "legsOff": []}]), Some(3.0)));
    assert!(s.legs_off(&sp("a", "", "")).is_empty());
  }

  #[test]
  fn a_chat_a_check_dropped_is_not_marked_as_taken_out() {
    let mut s = TabSync::default();
    s.inbound("me", fr(json!([{"id": "a", "twitch": "a", "kick": "a", "legsOff": []}]), Some(1.0)));
    s.drop_unmarked("kick");
    let out = s.outbound(&[sp("a", "", "")], 0).unwrap();
    assert_eq!(out[0]["legsOff"], json!([]));
    // the exception is for that one send
    let mut s = TabSync::default();
    s.inbound("me", fr(json!([{"id": "a", "twitch": "a", "kick": "a"}]), Some(1.0)));
    s.drop_unmarked("kick");
    let _ = s.outbound(&[sp("a", "", "")], 0);
    let out = s.outbound(&[sp("a", "a", "")], 0).unwrap();
    let out = s.outbound(&[sp("a", "", "")], 0).unwrap_or(out);
    assert_eq!(out[0]["legsOff"], json!(["kick"]));
  }

  #[test]
  fn a_new_tab_is_written_with_the_key() {
    let mut s = TabSync::default();
    let out = s.outbound(&[sp("a", "a", "")], 0).unwrap();
    assert_eq!(out[0]["legsOff"], json!([]));
  }

  #[test]
  fn a_leg_that_repeats_a_primary_or_passes_the_cap_is_not_a_tab_leg() {
    let mut s = TabSync::default();
    let list = json!([{"id": "a", "twitch": "a", "more": [{"twitch": "A"}, {"twitch": "b"}, {"twitch": "c"},
      {"twitch": "d"}, {"twitch": "e"}, {"twitch": "f"}]}]);
    let tabs = s.inbound("me", fr(list, None)).unwrap();
    let more: Vec<_> = tabs[0].more.iter().map(|(_, v)| v.as_str()).collect();
    assert_eq!(more, ["b", "c", "d", "e", "f"], "six in all, the repeat of the primary is skipped");
  }

  #[test]
  fn a_new_tab_with_extras_writes_them() {
    let mut s = TabSync::default();
    let out = s.outbound(&[sp("a b", "", "@yone @ytwo")], 5).unwrap();
    assert_eq!(
      out[0],
      json!({"id": "a", "twitch": "a", "kick": "", "youtube": "yone", "more": [{"twitch": "b"}, {"youtube": "ytwo"}], "legsOff": []})
    );
    assert_eq!(s.tabs(), [sp("a b", "", "@yone @ytwo")]);
  }
}
