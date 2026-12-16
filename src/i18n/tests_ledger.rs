use super::ledger::*;
use std::collections::BTreeSet;

fn rows(list: &[(&str, &str, &str)]) -> Rows {
  list.iter().map(|(k, en, tr)| (k.to_string(), (en.to_string(), tr.to_string()))).collect()
}

fn same(keys: &[&str]) -> BTreeSet<String> {
  keys.iter().map(|k| k.to_string()).collect()
}

#[test]
fn the_fingerprint_is_fnv_1a_32() {
  assert_eq!(fnv(b""), "811c9dc5");
  assert_eq!(fnv(b"a"), "e40c292c");
  assert_eq!(fnv(b"foobar"), "bf9cf968");
}

// what broke for a person: an english line was edited and nothing told us the 33 others still said the old thing
#[test]
fn each_kind_of_drift_is_told_apart() {
  let ledger = rows(&[("a", "e1", "t1"), ("b", "e1", "t1"), ("c", "e1", "t1"), ("d", "e1", "t1"), ("e", "e1", "t1")]);
  let now = rows(&[("a", "e2", "t1"), ("b", "e2", "t2"), ("c", "e1", "t2"), ("e", "e1", "t1"), ("f", "e1", "t1")]);
  let d = classify(&ledger, &now, &same(&[]));
  // a: english alone changed. b: both. c: a translation alone. d: gone. f: new. e: untouched
  assert_eq!(d.stale, ["a"]);
  assert_eq!(d.behind, ["b", "c", "d", "f"]);
}

#[test]
fn an_in_step_ledger_has_nothing_to_say() {
  let r = rows(&[("a", "e1", "t1"), ("b", "e2", "t2")]);
  let d = classify(&r, &r, &same(&[]));
  assert_eq!(d, Drift::default());
  assert_eq!(complain(&d), None);
}

#[test]
fn a_same_meaning_key_may_be_rewritten_but_only_that_key() {
  let ledger = rows(&[("a", "e1", "t1"), ("b", "e1", "t1")]);
  let now = rows(&[("a", "e2", "t1"), ("b", "e2", "t1")]);
  let d = classify(&ledger, &now, &same(&["a"]));
  assert_eq!(d.stale, ["b"]);
  assert_eq!(d.behind, ["a"]);
  let d = classify(&ledger, &now, &same(&["a", "b"]));
  assert!(d.stale.is_empty());
  assert_eq!(d.behind, ["a", "b"]);
}

#[test]
fn the_complaint_names_the_key_the_fix_and_caps_its_list() {
  let stale = Drift { stale: vec!["x.y".into()], behind: vec![] };
  let m = complain(&stale).unwrap();
  assert!(m.contains("the english of `x.y` changed and no translation did"), "{m}");
  assert!(m.contains("HS_LEDGER_SAME=x.y"), "{m}");
  let many: Vec<String> = (0..13).map(|i| format!("k{i:02}")).collect();
  let m = complain(&Drift { stale: vec![], behind: many }).unwrap();
  assert!(m.contains("the ledger is behind the locale files"), "{m}");
  assert!(m.contains("`k09`") && !m.contains("`k10`") && m.contains("+3 more"), "{m}");
  assert!(m.contains(REFRESH), "{m}");
  // a stale key outranks the rest: the person is told to translate before refreshing
  let both = Drift { stale: vec!["s".into()], behind: vec!["b".into()] };
  assert!(complain(&both).unwrap().contains("no translation did"));
}

#[test]
fn the_ledger_text_reads_back_as_it_was_written() {
  let r = rows(&[("a.b", "00000001", "00000002"), ("a.c", "0000000a", "0000000b")]);
  let text = render(&r);
  assert!(text.starts_with("# translation ledger"));
  assert_eq!(parse(&text), r);
  assert_eq!(render(&parse(&text)), text);
}

// the ledger file must say what the locale files say now. `HS_LEDGER=write` rewrites it, and refuses while an
// english line changed with no translation touched (unless HS_LEDGER_SAME names the key: its meaning held)
#[test]
fn the_ledger_matches_the_locale_files() {
  let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
  let now = current();
  let have = std::fs::read_to_string(&path).map(|t| parse(&t)).unwrap_or_default();
  let named = std::env::var("HS_LEDGER_SAME").unwrap_or_default();
  let named: BTreeSet<String> = named.split(',').filter(|k| !k.is_empty()).map(str::to_string).collect();
  let unknown: Vec<_> = named.iter().filter(|k| !now.contains_key(*k)).collect();
  assert!(unknown.is_empty(), "HS_LEDGER_SAME names keys english does not have: {unknown:?}");
  let writing = std::env::var("HS_LEDGER").is_ok_and(|v| v == "write");
  let named = if writing { named } else { BTreeSet::new() };
  let drift = classify(&have, &now, &named);
  if let Some(why) = complain(&Drift { stale: drift.stale.clone(), behind: vec![] }) {
    panic!("{why}");
  }
  if writing {
    std::fs::write(&path, render(&now)).unwrap();
    return;
  }
  if let Some(why) = complain(&drift) {
    panic!("{why}");
  }
}
