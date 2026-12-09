// live 7tv channel-emote edits from the EventAPI (`emote_set.update`): adds, removals, renames.
// the body is hostile: ids are checked, lists capped, every url is built by us on the 7tv cdn
use serde_json::Value;

use super::{Emote, MAX_SET, Provider, Scope, Set, valid_name};

const MAX_ITEMS: usize = 200;

#[derive(Default, Debug, Clone)]
pub struct Delta {
  // (emote id, name, emote)
  pub add: Vec<(Box<str>, Box<str>, Emote)>,
  pub remove: Vec<Box<str>>,
  // (emote id, new name, zero-width when the event says)
  pub rename: Vec<(Box<str>, Box<str>, Option<bool>)>,
  // the editor who made the change (display name, else login), empty when the event does not say
  pub actor: Box<str>,
}

impl Delta {
  pub fn is_empty(&self) -> bool {
    self.add.is_empty() && self.remove.is_empty() && self.rename.is_empty()
  }
}

pub fn valid_id(id: &str) -> bool {
  (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

// the 7tv emote id inside one of our cdn urls
pub fn id_of(url: &str) -> Option<&str> {
  url.strip_prefix("https://cdn.7tv.app/emote/")?.split('/').next()
}

fn flags_zero_width(v: &Value) -> Option<bool> {
  let f = v.get("flags").and_then(Value::as_u64);
  let d = v.get("data").and_then(|d| d.get("flags")).and_then(Value::as_u64);
  (f.is_some() || d.is_some()).then(|| f.unwrap_or(0) & 1 != 0 || d.unwrap_or(0) & 256 != 0)
}

pub(super) fn emote_of(v: &Value) -> Option<(Box<str>, Box<str>, Emote)> {
  let id = v.get("id")?.as_str().filter(|i| valid_id(i))?;
  let name = v.get("name")?.as_str().filter(|n| valid_name(n))?;
  let file = v
    .get("data")
    .and_then(|d| d.get("host"))
    .and_then(|h| h.get("files"))
    .and_then(Value::as_array)
    .and_then(|fs| fs.iter().find(|f| f.get("name").and_then(Value::as_str) == Some("1x.webp")));
  let dim = |k| file.and_then(|f| f.get(k)).and_then(Value::as_u64).map_or(0, |n| n.min(u16::MAX as u64) as u16);
  let e = Emote {
    url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
    w: dim("width"),
    h: dim("height"),
    zero_width: flags_zero_width(v).unwrap_or(false),
    season: None,
    cw: super::providers::seventv_cw(v.pointer("/data/flags").and_then(Value::as_u64).unwrap_or(0)),
  };
  Some((id.into(), name.into(), e))
}

fn items<'a>(body: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
  body
    .get(k)
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .take(MAX_ITEMS)
    .filter(|i| i.get("key").and_then(Value::as_str) == Some("emotes"))
}

// set id + what changed
pub fn parse(body: &Value) -> Option<(Box<str>, Delta)> {
  let set = body.get("id")?.as_str().filter(|i| valid_id(i))?;
  let mut d = Delta::default();
  let who = |k: &str| {
    let n = crate::model::stream_events::clean(body.get("actor")?.get(k)?.as_str()?);
    (!n.is_empty()).then_some(n)
  };
  d.actor = who("display_name").or_else(|| who("username")).unwrap_or_default();
  for i in items(body, "pushed") {
    d.add.extend(i.get("value").and_then(emote_of));
  }
  for i in items(body, "pulled") {
    if let Some(id) = i.get("old_value").and_then(|o| o.get("id")).and_then(Value::as_str).filter(|i| valid_id(i)) {
      d.remove.push(id.into());
    }
  }
  for i in items(body, "updated") {
    let Some(v) = i.get("value") else { continue };
    let id = v.get("id").and_then(Value::as_str).filter(|i| valid_id(i));
    let name = v.get("name").and_then(Value::as_str).filter(|n| valid_name(n));
    if let (Some(id), Some(name)) = (id, name) {
      d.rename.push((id.into(), name.into(), flags_zero_width(v)));
    }
  }
  Some((set.into(), d))
}

// apply an edit to a set of at most `cap` emotes. true when anything changed
pub fn patch_set(set: &mut Set, d: &Delta, cap: usize) -> bool {
  let before = set.len();
  let find = |set: &Set, id: &str| set.iter().find(|(_, e)| id_of(&e.url) == Some(id)).map(|(k, _)| k.clone());
  let mut changed = false;
  for id in &d.remove {
    if let Some(k) = find(set, id) {
      set.remove(&k);
      changed = true;
    }
  }
  for (id, name, zw) in &d.rename {
    if let Some(k) = find(set, id)
      && let Some(mut e) = set.remove(&k)
    {
      e.zero_width = zw.unwrap_or(e.zero_width);
      set.insert(name.clone(), e);
      changed = true;
    }
  }
  for (id, name, e) in &d.add {
    // a re-push of an emote we hold under another name is a rename
    if let Some(k) = find(set, id) {
      set.remove(&k);
    }
    if set.len() < cap || set.contains_key(name) {
      set.insert(name.clone(), e.clone());
      changed = true;
    }
  }
  changed || set.len() != before
}

// one live edit as the row says it: who did it (the name on its cutout, empty when the event does not say),
// the words before and after the name, each piece `(words, an emote's name)`. the label is the words, the
// emote names are the body (site seventv-events.js row: a stream line, olive)
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Said {
  pub head: Vec<(String, bool)>,
  pub who: String,
  pub tail: Vec<(String, bool)>,
}

// a template cut at its `{holes}`: the words around them are the label, a hole's value an emote's name. a hole
// the args do not fill stays as written
fn pieces(tpl: &str, args: &[(&str, &str)]) -> Vec<(String, bool)> {
  let (mut out, mut lit, mut rest) = (Vec::new(), String::new(), tpl);
  while let Some(c) = rest.chars().next() {
    let hole = rest
      .strip_prefix('{')
      .and_then(|r| r.split_once('}'))
      .and_then(|(k, r)| args.iter().find(|a| a.0 == k).map(|a| (a.1, r)));
    if let Some((value, after)) = hole {
      if !lit.is_empty() {
        out.push((std::mem::take(&mut lit), false));
      }
      out.push((value.to_owned(), true));
      rest = after;
    } else {
      lit.push(c);
      rest = &rest[c.len_utf8()..];
    }
  }
  if !lit.is_empty() {
    out.push((lit, false));
  }
  out
}

// the one line each live edit says in the room (site seventv-events.js): who added, removed or renamed which
// emote. read from the set BEFORE the patch, which is what gives a rename its old name and makes the same
// event twice say nothing the second time: the set already holds the change. an id the set never held
// has no name to remove or rename, so says nothing
pub fn notices(set: Option<&Set>, d: &Delta) -> Vec<Said> {
  let name_of = |id: &str| set?.iter().find(|(_, e)| id_of(&e.url) == Some(id)).map(|(k, _)| k.clone());
  let say = |key: &str, args: &[(&str, &str)]| {
    let key = format!("chat2.seventv.{key}{}", if d.actor.is_empty() { "" } else { "_by" });
    // the editor's name sits where the sentence puts it, the rest of the sentence either side of it
    let tpl = crate::i18n::t(&key);
    match tpl.split_once("{who}") {
      Some((head, tail)) => Said { head: pieces(head, args), who: d.actor.to_string(), tail: pieces(tail, args) },
      None => Said { tail: pieces(tpl, args), ..Said::default() },
    }
  };
  let mut out = Vec::new();
  for id in &d.remove {
    if let Some(n) = name_of(id) {
      out.push(say("removed", &[("name", &n)]));
    }
  }
  for (id, name, _) in &d.rename {
    if let Some(n) = name_of(id).filter(|n| n != name) {
      out.push(say("renamed", &[("from", &n), ("to", name)]));
    }
  }
  for (id, name, _) in &d.add {
    match name_of(id) {
      Some(n) if n == *name => {}
      Some(n) => out.push(say("renamed", &[("from", &n), ("to", name)])),
      None => out.push(say("added", &[("name", name)])),
    }
  }
  out
}

impl super::Emotes {
  // the lines an edit would say, asked before `patch`
  pub fn notices(&self, channel: &str, d: &Delta) -> Vec<Said> {
    notices(self.names.channels.get(channel).and_then(|s| s.sets.get(&Provider::SevenTv)), d)
  }

  // apply an edit to a channel's 7tv set. true when anything changed
  pub fn patch(&mut self, channel: &str, d: &Delta) -> bool {
    let n = &mut *self.names;
    let scope: &mut Scope = n.channels.entry(channel.into()).or_default();
    let set = scope.sets.entry(Provider::SevenTv).or_default();
    let changed = patch_set(set, d, MAX_SET);
    // an emote added live is one heatsync may already know about
    if changed && let Some(f) = n.flags.get(channel) {
      super::providers::stamp(Provider::SevenTv, set, f);
    }
    changed
  }

  // `patch` for an edit the net heard: before heatsync's flags for the room land, an emote added live is held like
  // the rest of its set (`arrived`)
  pub fn patched(&mut self, channel: &str, d: &Delta) -> bool {
    let changed = self.patch(channel, d);
    let n = &mut *self.names;
    if changed
      && !n.flags.contains_key(channel)
      && let Some(set) = n.channels.get_mut(channel).and_then(|s| s.sets.get_mut(&Provider::SevenTv))
    {
      super::hold(Provider::SevenTv, set);
    }
    changed
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::emotes::Emotes;
  use serde_json::json;

  fn pushed(id: &str, name: &str) -> Value {
    json!({"key": "emotes", "index": 0, "value": {"id": id, "name": name, "flags": 0,
      "data": {"flags": 256, "host": {"files": [{"name": "1x.webp", "width": 32, "height": 28}]}}}})
  }

  #[test]
  fn add_rename_remove_roundtrip() {
    let mut em = Emotes::default();
    let body = json!({"id": "SET1", "pushed": [pushed("A1", "Kappa"), pushed("B2", "Pog")]});
    let (set, d) = parse(&body).unwrap();
    assert_eq!(&*set, "SET1");
    assert!(em.patch("c", &d));
    let e = em.channel("c", "Kappa").unwrap();
    assert_eq!((&*e.url, e.w, e.h, e.zero_width), ("https://cdn.7tv.app/emote/A1/1x.webp", 32, 28, true));
    let ren = json!({"id": "SET1", "updated": [{"key": "emotes", "old_value": {"id": "A1", "name": "Kappa"},
      "value": {"id": "A1", "name": "Kappa2"}}]});
    assert!(em.patch("c", &parse(&ren).unwrap().1));
    assert!(em.channel("c", "Kappa").is_none());
    assert!(em.channel("c", "Kappa2").unwrap().zero_width);
    let gone = json!({"id": "SET1", "pulled": [{"key": "emotes", "old_value": {"id": "B2", "name": "Pog"}}]});
    assert!(em.patch("c", &parse(&gone).unwrap().1));
    assert!(em.channel("c", "Pog").is_none());
    // removing what isn't there changes nothing
    assert!(!em.patch("c", &parse(&gone).unwrap().1));
  }

  #[test]
  fn hostile_bodies_are_dropped() {
    assert!(parse(&json!({"id": "bad id!"})).is_none());
    assert!(parse(&json!({"id": 5})).is_none());
    let body = json!({"id": "S", "pushed": [
      pushed("../../evil", "x"), pushed("A", "has space"), pushed("A", ""),
      {"key": "other", "value": {"id": "Z", "name": "z"}}, {"value": 7}, 3, null]});
    assert!(parse(&body).unwrap().1.is_empty());
    let many: Vec<Value> = (0..1000).map(|i| pushed(&format!("I{i}"), &format!("n{i}"))).collect();
    assert_eq!(parse(&json!({"id": "S", "pushed": many})).unwrap().1.add.len(), MAX_ITEMS);
  }

  #[test]
  fn set_stays_bounded() {
    let mut em = Emotes::default();
    let d = Delta {
      add: (0..MAX_SET + 50)
        .map(|i| {
          (
            format!("I{i}").into(),
            format!("n{i}").into(),
            Emote { url: "u".into(), w: 0, h: 0, zero_width: false, season: None, cw: 0 },
          )
        })
        .collect(),
      ..Delta::default()
    };
    em.patch("c", &d);
    assert_eq!(em.channel_entries("c", crate::model::message::Platform::Twitch).len(), MAX_SET);
  }
}
