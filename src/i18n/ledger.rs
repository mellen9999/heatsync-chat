// the translation ledger (test-only): src/i18n/ledger.txt ties each english line to the translations made from it.
// an english edit that touches no translation fails the tests until the line is re-translated, or marked as
// "same meaning" (a typo, a capital). one line per english key: `key<TAB>en<TAB>tr`, sorted by key
use super::{lang, table};
use std::collections::{BTreeMap, BTreeSet};

pub const FILE: &str = "src/i18n/ledger.txt";
pub const REFRESH: &str = "HS_LEDGER=write cargo test --release ledger";

const HEAD: &str = "# translation ledger: one line per english key, `key<TAB>en<TAB>tr`, sorted by key.
# en = fingerprint of the english line. tr = fingerprint of every other language's line for that key.
# an english edit that leaves the translations alone fails the tests until each language is re-translated.
# after re-translating (or after any other locale change), rewrite this file:
#   HS_LEDGER=write cargo test --release ledger
# english changed but the meaning did not (a typo, a capital)? name the key(s) and rewrite:
#   HS_LEDGER=write HS_LEDGER_SAME=key1,key2 cargo test --release ledger
";

// key → (en, tr)
pub type Rows = BTreeMap<String, (String, String)>;

// fnv-1a, 32 bits, 8 lowercase hex digits
pub fn fnv(bytes: &[u8]) -> String {
  let mut h: u32 = 0x811c_9dc5;
  for b in bytes {
    h = (h ^ u32::from(*b)).wrapping_mul(0x0100_0193);
  }
  format!("{h:08x}")
}

// the ledger as the locale files say it now
pub fn current() -> Rows {
  let mut codes: Vec<(&str, usize)> =
    lang::CODES.iter().enumerate().filter(|(i, _)| *i != lang::EN).map(|(i, c)| (*c, i)).collect();
  codes.sort();
  let mut rows = Rows::new();
  for (key, text) in table(lang::EN) {
    let mut all = Vec::new();
    for (code, i) in &codes {
      all.extend_from_slice(code.as_bytes());
      all.push(0);
      all.extend_from_slice(table(*i).get(key).map_or("", String::as_str).as_bytes());
      all.push(0);
    }
    rows.insert(key.clone(), (fnv(text.as_bytes()), fnv(&all)));
  }
  rows
}

pub fn render(rows: &Rows) -> String {
  let mut out = String::from(HEAD);
  for (k, (en, tr)) in rows {
    out.push_str(&format!("{k}\t{en}\t{tr}\n"));
  }
  out
}

pub fn parse(text: &str) -> Rows {
  let mut rows = Rows::new();
  for (n, l) in text.lines().enumerate().filter(|(_, l)| !l.is_empty() && !l.starts_with('#')) {
    let f: Vec<&str> = l.split('\t').collect();
    assert!(f.len() == 3, "{FILE} line {}: want key, en, tr", n + 1);
    rows.insert(f[0].to_string(), (f[1].to_string(), f[2].to_string()));
  }
  rows
}

#[derive(Debug, Default, PartialEq)]
pub struct Drift {
  // the english changed and no translation did, and nobody said the meaning held
  pub stale: Vec<String>,
  // the ledger just needs rewriting: both changed, a translation alone changed, a new key, a removed key, or a
  // stale key named as same-meaning
  pub behind: Vec<String>,
}

// what the ledger lacks to match the locale files. `same` names keys whose english changed without its meaning
pub fn classify(ledger: &Rows, now: &Rows, same: &BTreeSet<String>) -> Drift {
  let mut d = Drift::default();
  for key in ledger.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
    match (ledger.get(key), now.get(key)) {
      (Some(a), Some(b)) if a == b => {}
      (Some((en0, tr0)), Some((en1, tr1))) if en0 != en1 && tr0 == tr1 && !same.contains(key) => {
        d.stale.push(key.clone())
      }
      _ => d.behind.push(key.clone()),
    }
  }
  d
}

fn list(keys: &[String]) -> String {
  let mut s = keys.iter().take(10).map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ");
  if keys.len() > 10 {
    s.push_str(&format!(" +{} more", keys.len() - 10));
  }
  s
}

// the failure text for a drift, or None when the ledger is in step
pub fn complain(d: &Drift) -> Option<String> {
  if !d.stale.is_empty() {
    let first: Vec<_> = d.stale.iter().take(10).cloned().collect();
    return Some(format!(
      "the english of {} changed and no translation did. re-translate it in every language, or if the meaning did not \
       change (a typo, a capital) run `HS_LEDGER=write HS_LEDGER_SAME={} cargo test --release ledger`",
      list(&d.stale),
      first.join(",")
    ));
  }
  (!d.behind.is_empty())
    .then(|| format!("the ledger is behind the locale files ({}): run `{REFRESH}`", list(&d.behind)))
}
