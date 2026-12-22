// bringing the emotes kept on this device into the account (docs/planning/device-emotes-2026-12-21.md, section 7).
// the two lists meet by the picture and never lose one. what is posted is what the account's own routes already
// take: pictures with no name of your own in batches to `POST /api/user/emotes/import` (it skips what is held and can
// be undone), and one with a name of your own as an add under the picture's REAL name and then the rename: the server
// files an add's name as the picture's own row, which then vouches for it to every anonymous sender, so a private
// name must never ride on an add. nothing here runs before the person said yes. what the account is then seen to
// hold leaves the device; one that failed stays, and the next sign-in asks again
use reqwest::Method;
use serde_json::{Value, json};
use std::collections::HashSet;

use super::{NetEvent, ORIGIN, Out};
use crate::emotes::list::{Entry, Note, State, UnionOpts, plan_union};
use crate::emotes::yours::{entry_of, picture_url};

// the import route's own bound
const BATCH: usize = 1000;
// 5000 rows of a long name and a url each, with room
const MAX_LIST: usize = 8 << 20;
const MAX_REPLY: usize = 256 << 10;
// a slot number the server could have stored
const MAX_SLOT: u64 = 50_000;

// how a sign-in's post splits: a batch, the add-then-rename pairs, and what stays on the device
#[derive(Debug, PartialEq)]
pub struct Split {
  pub batch: Vec<Entry>,
  pub aliased: Vec<Entry>,
  pub stays: Vec<Entry>,
}

// what came of it, for the line that says so
#[derive(Debug, Default, PartialEq)]
pub struct Brought {
  // what is still only on this device, when the account could be read back; None = unknown, so nothing leaves
  pub rest: Option<Vec<Entry>>,
  pub brought: usize,
  pub notes: Vec<Note>,
  pub failed: bool,
}

// the account's rows (`GET /api/user/emotes`) as list entries: the picture by its address, the word the account holds
// it under. a row with no picture a reference can carry is left out. hostile input: bounded, every field checked
pub fn account_entries(v: &Value) -> Vec<Entry> {
  let rows = v.get("emotes").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
  let mut raw = Vec::new();
  for r in rows.iter().take(crate::model::inventory::MAX_SLOTS as usize) {
    let s = |k: &str| r.get(k).and_then(Value::as_str);
    let (Some(word), Some(url)) = (s("custom_name").or_else(|| s("name")), s("url")) else { continue };
    let zw = r.get("zero_width").and_then(Value::as_bool) == Some(true);
    if let Some(e) = entry_of(word, url, zw) {
      raw.push(e);
    }
  }
  crate::emotes::list::dedupe(&raw, crate::emotes::list::LIST_MAX)
}

fn fold(s: &str) -> String {
  s.to_lowercase()
}

// which of the entries a sign-in can post as a batch, which need the add-then-rename pair, and which stay on the
// device. an aliased entry is added under its REAL name, so a real name the account already holds (or a batch entry is
// about to) cannot go: the add would be refused or would swap the account's own emote out. it stays on the device,
// counted, and nothing is lost. a heatsync picture stays too: its address is a fact of the server's table. `held` is
// the words the account holds
pub fn split_post(post: &[Entry], held: &[String]) -> Split {
  let mut taken: HashSet<String> = held.iter().map(|w| fold(w)).collect();
  for e in post {
    if e.p != crate::emotes::list::Prov::Hs && e.a.is_none() {
      taken.insert(fold(&e.n));
    }
  }
  let mut s = Split { batch: Vec::new(), aliased: Vec::new(), stays: Vec::new() };
  for e in post {
    if e.p == crate::emotes::list::Prov::Hs {
      s.stays.push(e.clone());
    } else if e.a.is_none() {
      s.batch.push(e.clone());
    } else if taken.contains(&fold(&e.n)) {
      s.stays.push(e.clone());
    } else {
      taken.insert(fold(&e.n));
      s.aliased.push(e.clone());
    }
  }
  s
}

// one batch as the import route takes it: the picture by provider and id, its own name, never a private one
pub fn import_body(batch: &[Entry]) -> Value {
  let rows: Vec<Value> = batch
    .iter()
    .map(|e| {
      let mut o = json!({ "name": e.n, "url": picture_url(e), "provider": e.p.name(), "id": e.id });
      if e.z {
        o["zeroWidth"] = Value::Bool(true);
      }
      o
    })
    .collect();
  json!({ "emotes": rows, "source": "device" })
}

// an add under the picture's own name: `customName` is the real name too, the private name goes by the rename
pub fn add_body(e: &Entry) -> Value {
  let mut b = json!({
    "emoteUrl": picture_url(e), "emoteName": e.n, "customName": e.n, "source": e.p.name(), "sourceId": e.id,
  });
  if e.z {
    b["zeroWidth"] = Value::Bool(true);
  }
  b
}

async fn call(
  http: &reqwest::Client,
  token: &str,
  method: Method,
  path: &str,
  body: Option<Value>,
  max: usize,
) -> Result<Value, String> {
  let mut b = http.request(method, format!("{ORIGIN}{path}")).bearer_auth(token);
  if let Some(body) = body {
    b = b.header("content-type", "application/json").body(body.to_string());
  }
  let r = b.send().await.map_err(|e| super::http::offline("heatsync", e))?;
  let code = r.status().as_u16();
  super::http::lapsed(code);
  let bytes = super::http::read(r, max).await?;
  let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
  if (200..300).contains(&code) { Ok(v) } else { Err(super::emote_ops::why(code, &v)) }
}

pub async fn bring(http: &reqwest::Client, token: &str, device: &[Entry]) -> (Brought, bool) {
  let mut out = Brought::default();
  if device.is_empty() {
    return (out, false);
  }
  let rows = match call(http, token, Method::GET, "/api/user/emotes", None, MAX_LIST).await {
    Ok(v) => v,
    Err(e) => {
      eprintln!("bring emotes: the account list would not read: {e}");
      return (Brought { failed: true, ..out }, false);
    }
  };
  let mine = account_entries(&rows);
  let plan = plan_union(
    &State { entries: mine.clone(), favs: vec![] },
    &State { entries: device.to_vec(), favs: vec![] },
    &UnionOpts::default(),
  );
  out.notes = plan.notes.clone();
  let held: Vec<String> = mine.iter().map(|e| e.word().to_owned()).collect();
  let split = split_post(&plan.post, &held);
  let mut wrote = false;
  for chunk in split.batch.chunks(BATCH) {
    match call(http, token, Method::POST, "/api/user/emotes/import", Some(import_body(chunk)), MAX_REPLY).await {
      Ok(_) => wrote = true,
      Err(e) => {
        out.failed = true;
        eprintln!("bring emotes: a batch was refused: {e}");
      }
    }
  }
  for e in &split.aliased {
    let added = call(http, token, Method::POST, "/api/user/emotes", Some(add_body(e)), MAX_REPLY).await;
    let slot = added.as_ref().ok().and_then(|v| v.get("slot")?.as_u64()).filter(|&s| s <= MAX_SLOT);
    let Some(slot) = slot else {
      out.failed = true;
      eprintln!("bring emotes: an add was refused");
      continue;
    };
    wrote = true;
    let body = Some(json!({ "newName": e.word() }));
    if let Err(e) = call(http, token, Method::PUT, &format!("/api/user/emotes/{slot}/rename"), body, MAX_REPLY).await {
      out.failed = true;
      eprintln!("bring emotes: a rename was refused: {e}");
    }
  }
  // what the account holds now is the answer: an entry it holds leaves the device, whatever the posts said
  match call(http, token, Method::GET, "/api/user/emotes", None, MAX_LIST).await {
    Ok(v) => {
      let now: HashSet<String> = account_entries(&v).iter().map(Entry::key).collect();
      let rest: Vec<Entry> = device.iter().filter(|e| !now.contains(&e.key())).cloned().collect();
      out.brought = device.len() - rest.len();
      out.rest = Some(rest);
    }
    Err(e) => {
      out.failed = true;
      eprintln!("bring emotes: the account list would not read back: {e}");
    }
  }
  (out, wrote)
}

pub async fn run(http: reqwest::Client, token: Option<String>, device: Vec<Entry>, out: Out) {
  let Some(token) = token else {
    out.send(NetEvent::Brought(Brought { failed: true, ..Brought::default() }));
    return;
  };
  let (done, wrote) = bring(&http, &token, &device).await;
  if wrote {
    // the sender path reads the account's set again: your own lines draw the new words
    out.send(NetEvent::Inventory { removed: None });
  }
  out.send(NetEvent::Brought(done));
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::emotes::list::Prov;

  fn e(p: Prov, id: &str, n: &str, a: Option<&str>) -> Entry {
    Entry { p, id: id.into(), n: n.into(), a: a.map(Into::into), z: false }
  }

  const A: &str = "60a1b2c3d4e5f60718293a4b";
  const B: &str = "60a1b2c3d4e5f60718293a4c";
  const C: &str = "60a1b2c3d4e5f60718293a4d";

  // the account's rows are read as pictures with the word the account holds them under
  #[test]
  fn the_accounts_rows_are_pictures_under_the_words_it_holds() {
    let v = json!({ "emotes": [
      { "custom_name": "kek", "name": "KEKW", "url": format!("https://cdn.7tv.app/emote/{A}/2x.webp") },
      { "custom_name": "Pog", "url": format!("https://cdn.betterttv.net/emote/{B}/1x.webp"), "zero_width": true },
      { "custom_name": "twitchy", "url": "https://static-cdn.jtvnw.net/emoticons/v2/555/default/dark/1.0" },
      { "custom_name": "two words", "url": format!("https://cdn.7tv.app/emote/{C}/1x.webp") },
      { "custom_name": "same", "url": format!("https://cdn.7tv.app/emote/{A}/1x.webp") },
      "junk", { "url": 5 },
    ]});
    let got = account_entries(&v);
    assert_eq!(got.len(), 2, "a platform's emote, a spaced word, a second row of one picture and junk are no entries");
    assert_eq!((got[0].key(), got[0].word()), (format!("7tv:{A}"), "kek"));
    assert!(got[1].z && got[1].word() == "Pog");
  }

  // an aliased entry is posted under its real name, and only when that name is free on the account and in the batch
  #[test]
  fn a_private_name_is_added_under_the_real_name_or_stays() {
    let plain = e(Prov::SevenTv, A, "KEKW", None);
    let aliased = e(Prov::Bttv, B, "Pog", Some("pog1"));
    let taken = e(Prov::Ffz, "123", "Pog", Some("p2"));
    let hs = e(Prov::Hs, "ab12cd34", "mine", None);
    let s = split_post(&[plain.clone(), aliased.clone(), taken.clone(), hs.clone()], &["kekw2".into()]);
    assert_eq!(s.batch, vec![plain]);
    assert_eq!(s.aliased, vec![aliased]);
    assert_eq!(s.stays, vec![taken, hs], "the second Pog and the heatsync picture stay on the device");
    // a real name the account holds stays too, whatever the case
    let s = split_post(&[e(Prov::SevenTv, A, "KEKW", Some("kek"))], &["kekw".into()]);
    assert_eq!((s.batch.len(), s.aliased.len(), s.stays.len()), (0, 0, 1));
  }

  // the add never carries a private name; the rename is its own call
  #[test]
  fn no_body_carries_a_private_name_as_a_picture_name() {
    let a = e(Prov::SevenTv, A, "KEKW", Some("kek"));
    let add = add_body(&a);
    assert_eq!((add["emoteName"].as_str(), add["customName"].as_str()), (Some("KEKW"), Some("KEKW")));
    assert!(!add.to_string().contains("kek\""), "the alias is nowhere in an add");
    let imp = import_body(&[e(Prov::Bttv, B, "Pog", None)]);
    assert_eq!(imp["source"], "device");
    assert_eq!(
      imp["emotes"][0],
      json!({ "name": "Pog", "url": format!("https://cdn.betterttv.net/emote/{B}/1x.webp"), "provider": "bttv", "id": B })
    );
  }
}
