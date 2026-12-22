// your emotes' list against the site's vector file (`emote-list.vectors.json`, vendored byte for byte): every case
// runs through this port, and a kind or a field this runner does not know fails, it never skips. then the promises
// the list makes on random lists, as the site's runner holds them
use super::list::*;
use serde_json::{Map, Value, json};

const FILE: &str = include_str!("emote-list.vectors.json");

fn file() -> Map<String, Value> {
  match serde_json::from_str::<Value>(FILE).expect("the vector file is json") {
    Value::Object(m) => m,
    _ => panic!("the vector file is an object"),
  }
}

fn obj(c: &Value, keys: &[&str], opts: &[&str]) {
  let c = c.as_object().expect("a case is an object");
  let name = c.get("name").and_then(Value::as_str).unwrap_or("?");
  for k in c.keys() {
    assert!(keys.contains(&k.as_str()), "{name}: field \"{k}\" is not one this runner understands");
  }
  for k in c.get("opts").and_then(Value::as_object).into_iter().flat_map(Map::keys) {
    assert!(opts.contains(&k.as_str()), "{name}: opts field \"{k}\" is not one this runner understands");
  }
}

fn entry_json(e: &Entry) -> Value {
  let mut v = json!({ "p": e.p.name(), "id": e.id, "n": e.n });
  if let Some(a) = &e.a {
    v["a"] = json!(a);
  }
  if e.z {
    v["z"] = json!(true);
  }
  v
}

fn entries_json(l: &[Entry]) -> Value {
  Value::Array(l.iter().map(entry_json).collect())
}

fn state_json(s: &State) -> Value {
  json!({ "entries": entries_json(&s.entries), "favs": s.favs })
}

fn note_json(n: &Note) -> Value {
  match n {
    Note::AliasDropped { key, kept, dropped } => {
      json!({ "kind": "alias_dropped", "key": key, "kept": kept, "dropped": dropped })
    }
    Note::Renamed { key, wanted, got } => json!({ "kind": "renamed", "key": key, "wanted": wanted, "got": got }),
  }
}

fn plan_json(p: &Plan) -> Value {
  let c = p.counts;
  json!({
    "entries": entries_json(&p.entries), "post": entries_json(&p.post), "left": entries_json(&p.left),
    "favs": p.favs, "favsLeft": p.favs_left, "notes": p.notes.iter().map(note_json).collect::<Vec<_>>(),
    "counts": { "found": c.found, "have": c.have, "add": c.add, "renamed": c.renamed, "aliasDropped": c.alias_dropped, "left": c.left },
  })
}

fn kind_name(e: CodeError) -> &'static str {
  match e {
    CodeError::NotCode => "not_code",
    CodeError::Cut => "cut",
    CodeError::Newer => "newer",
    CodeError::Big => "big",
  }
}

fn us(c: &Value, k: &str) -> Option<usize> {
  c.get("opts").and_then(|o| o.get(k)).and_then(Value::as_u64).map(|n| n as usize)
}

fn run(c: &Value) -> Value {
  let kind = c["kind"].as_str().expect("a case has a kind");
  match kind {
    "clean" => {
      obj(c, &["kind", "name", "in", "opts", "expect"], &["max"]);
      let (entries, d) = clean_list(&c["in"], us(c, "max").unwrap_or(LIST_MAX));
      json!({ "entries": entries_json(&entries), "dropped": { "invalid": d.invalid, "duplicate": d.duplicate, "aliases": d.aliases, "over": d.over } })
    }
    "crc" => {
      obj(c, &["kind", "name", "text", "expect"], &[]);
      json!(crc32(c["text"].as_str().expect("text")))
    }
    "encode" => {
      obj(c, &["kind", "name", "list", "expect"], &[]);
      let l = &c["list"];
      json!(encode_code(&State::from_json(l, usize::MAX, usize::MAX)))
    }
    "decode" => {
      obj(c, &["kind", "name", "text", "opts", "expect"], &["maxChars", "maxEntries", "maxFavs"]);
      let o = DecodeOpts {
        max_chars: us(c, "maxChars").unwrap_or(CODE_MAX),
        max_entries: us(c, "maxEntries").unwrap_or(LIST_MAX),
        max_favs: us(c, "maxFavs").unwrap_or(FAV_MAX),
      };
      match decode_code(c["text"].as_str().expect("text"), &o) {
        Ok(s) => json!({ "ok": true, "list": state_json(&s) }),
        Err(e) => json!({ "ok": false, "kind": kind_name(e) }),
      }
    }
    "union" => {
      obj(
        c,
        &["kind", "name", "held", "other", "opts", "idempotent", "expect"],
        &["max", "maxFavs", "maxBytes", "sizes"],
      );
      let sizes: Option<Map<String, Value>> = c["opts"]["sizes"].as_object().cloned();
      let size = |k: &str| sizes.as_ref().and_then(|s| s.get(k)).and_then(Value::as_u64).unwrap_or(0) as usize;
      let o = UnionOpts {
        max: us(c, "max").unwrap_or(LIST_MAX),
        max_favs: us(c, "maxFavs").unwrap_or(FAV_MAX),
        max_bytes: us(c, "maxBytes"),
        size: sizes.is_some().then_some(&size as &dyn Fn(&str) -> usize),
      };
      let side = o.max.max(LIST_MAX);
      let held = State::from_json(&c["held"], side, usize::MAX);
      let other = State::from_json(&c["other"], side, usize::MAX);
      let plan = plan_union(&held, &other, &o);
      if c["idempotent"] == json!(true) {
        // the same picture lists again after a dropped connection: the retry answers the same list and posts nothing
        let again = plan_union(&State { entries: plan.entries.clone(), favs: plan.favs.clone() }, &other, &o);
        assert_eq!(again.entries, plan.entries, "{}: a retry changes the list", c["name"]);
        assert!(again.post.is_empty(), "{}: a retry posts again", c["name"]);
        assert_eq!(again.favs, plan.favs);
      }
      plan_json(&plan)
    }
    other => panic!("case kind \"{other}\" is not one this runner understands"),
  }
}

#[test]
fn the_vendored_vectors_are_the_ones_synced() {
  let sum = ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes());
  let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
  assert_eq!(hex, include_str!("emote-list.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
}

#[test]
fn the_limits_are_the_ones_of_the_file() {
  let f = file();
  assert_eq!(
    f["limits"],
    json!({ "list": LIST_MAX, "favs": FAV_MAX, "name": NAME_MAX, "code": CODE_MAX, "prefix": CODE_PREFIX })
  );
  assert!(
    f.keys().all(|k| ["version", "about", "limits", "cases"].contains(&k.as_str())),
    "a field this runner does not know"
  );
}

#[test]
fn every_case_reads_as_the_vectors_say() {
  let f = file();
  let cases = f["cases"].as_array().expect("cases");
  assert!(cases.len() >= 78, "the file shrank");
  let mut names = std::collections::HashSet::new();
  let mut bad = Vec::new();
  for c in cases {
    assert!(names.insert(c["name"].as_str().expect("name")), "a case name twice: {}", c["name"]);
    let got = run(c);
    if got != c["expect"] {
      bad.push(format!("{}: {}\n  want {}\n  got  {got}", c["kind"], c["name"], c["expect"]));
    }
  }
  assert!(bad.is_empty(), "{} case(s) differ:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn a_case_it_does_not_understand_is_refused_not_skipped() {
  assert!(std::panic::catch_unwind(|| run(&json!({ "kind": "rank", "name": "x" }))).is_err());
  assert!(
    std::panic::catch_unwind(|| run(&json!({ "kind": "clean", "name": "x", "in": [], "mx": 1, "expect": {} })))
      .is_err()
  );
  assert!(
    std::panic::catch_unwind(|| run(
      &json!({ "kind": "union", "name": "x", "held": {}, "other": {}, "opts": { "maxx": 1 }, "expect": {} })
    ))
    .is_err()
  );
}

// ── promises, on random lists ────────────────────────────────────────────────

struct Rng(u32);
impl Rng {
  fn next(&mut self) -> u32 {
    self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    self.0 >> 8
  }
  fn below(&mut self, n: usize) -> usize {
    self.next() as usize % n
  }
}

const NAMES: [&str; 13] =
  ["KEKW", "kekw", "Pog", "pog", "pog2", "cat", "Cat", "x", "é😀", "a:b;c|d%e=", "__proto__", "Éa", "éa"];

fn random_entry(r: &mut Rng) -> Entry {
  let i = r.below(14);
  let p = [Prov::SevenTv, Prov::Bttv, Prov::Ffz, Prov::Hs][i % 4];
  let hx = |n: usize| format!("{:x}", n % 16);
  let id = match p {
    Prov::Ffz => (100 + i).to_string(),
    Prov::Hs => format!("ab12cd{}{}", hx(i), hx(i >> 2)),
    _ => format!("60a1b2c3d4e5f60718293a{}{}", hx(i), hx(i >> 1)),
  };
  let mut v = json!({ "p": p.name(), "id": id, "n": NAMES[r.below(NAMES.len())] });
  if r.below(10) < 4 {
    v["a"] = json!(NAMES[r.below(NAMES.len())]);
  }
  if r.below(10) < 2 {
    v["z"] = json!(true);
  }
  clean_entry(&v).expect("a random entry is clean").0
}

fn random_list(r: &mut Rng, max: usize) -> Vec<Entry> {
  let n = r.below(max + 1);
  dedupe(&(0..n).map(|_| random_entry(r)).collect::<Vec<_>>(), LIST_MAX)
}

fn word(e: &Entry) -> String {
  e.word().to_lowercase()
}

#[test]
fn a_union_keeps_every_picture_and_gives_no_two_new_entries_one_word_and_answers_the_same_twice() {
  for seed in 1..=300 {
    let mut r = Rng(seed);
    let held =
      plan_union(&State::default(), &State { entries: random_list(&mut r, 10), favs: vec![] }, &UnionOpts::default())
        .entries;
    let other = random_list(&mut r, 10);
    let (hs, os) = (State { entries: held.clone(), favs: vec![] }, State { entries: other.clone(), favs: vec![] });
    let plan = plan_union(&hs, &os, &UnionOpts::default());
    assert_eq!(&plan.entries[..held.len()], &held[..], "seed {seed}");
    for e in held.iter().chain(&other) {
      assert!(plan.entries.iter().chain(&plan.left).any(|x| x.key() == e.key()), "seed {seed}: {} lost", e.key());
    }
    let words: Vec<String> = plan.entries.iter().map(word).collect();
    let uniq: std::collections::HashSet<&String> = words.iter().collect();
    assert_eq!(uniq.len(), words.len(), "seed {seed}: one word, two pictures");
    let again = plan_union(&State { entries: plan.entries.clone(), favs: vec![] }, &os, &UnionOpts::default());
    assert_eq!(again.entries, plan.entries, "seed {seed}: a retry changes the list");
    assert!(again.post.is_empty(), "seed {seed}");
  }
}

#[test]
fn a_code_reads_back_as_it_was_made_and_a_mangled_paste_never_reads() {
  for seed in 1..=300 {
    let mut r = Rng(seed);
    let list =
      plan_union(&State::default(), &State { entries: random_list(&mut r, 12), favs: vec![] }, &UnionOpts::default())
        .entries;
    let state = State { entries: list, favs: vec![] };
    let code = encode_code(&state);
    let back = decode_code(&code, &DecodeOpts::default()).unwrap_or_else(|e| panic!("seed {seed}: {e:?}"));
    let mut want = state.entries.clone();
    want.sort_by_key(|e| format!("{}:{}", e.p.name(), e.id));
    let mut got = back.entries.clone();
    got.sort_by_key(|e| format!("{}:{}", e.p.name(), e.id));
    assert_eq!(got.len(), want.len(), "seed {seed}");
    assert_eq!(encode_code(&back), code, "seed {seed}: one list is one code");
    // every cut and every changed character is caught
    for cut in 0..code.len() {
      assert!(decode_code(&code[..cut], &DecodeOpts::default()).is_err(), "seed {seed}: a cut at {cut} reads");
    }
    let body = code.find('.').map_or(0, |i| i + 1);
    for at in body..code.len() {
      let mut bytes = code.clone().into_bytes();
      bytes[at] = if bytes[at] == b'x' { b'y' } else { b'x' };
      let mangled = String::from_utf8(bytes).expect("ascii");
      assert!(decode_code(&mangled, &DecodeOpts::default()).is_err(), "seed {seed}: a change at {at} reads");
    }
  }
}
