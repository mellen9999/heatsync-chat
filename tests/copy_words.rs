//! the words a person reads match the emote design: your emotes are a plain saved list, no inventory, no slots, no
//! visible cap. a fixed list of copy paths (never a code identifier) is scanned for `inventory`, `slot(s)`, `5,000` /
//! `5000` and `bring your emotes`; locale files are read by value, so a key's name never trips it. an allowed hit is
//! named by exact path or key with its reason, and an entry that no longer hits fails too, so the list stays short
use regex::Regex;
use std::fs;
use std::path::Path;

// the whole file is allowed: wire words stay as the server says them
const ALLOW_PATHS: &[(&str, &str)] = &[
  (
    "docs/contract.md",
    "the wire contract: route paths, response fields, protocol limits and the server's own words for what it keeps",
  ),
  (
    "packaging/winget.sh",
    "writes the description winget already accepted, word for word (tests/winget_manifests.rs diffs it): changing it reopens review",
  ),
];

// a locale key, in every language, allowed: the word means something else there
const ALLOW_KEYS: &[(&str, &str)] = &[
  ("app.temp.note", "a temporary tab takes a tab slot, not an emote slot"),
  ("keys.followed.02", "the one temporary tab slot, not an emote slot"),
];

// every file a person reads that is not a locale file (those are all of src/i18n/locales/*.json)
const COPY: &[&str] = &[
  "README.md",
  "CONTRIBUTING.md",
  "SECURITY.md",
  "docs/PRIVACY.md",
  "docs/contract.md",
  "Cargo.toml",
  "packaging/arch/PKGBUILD",
  "packaging/aur/PKGBUILD",
  "packaging/nfpm.yaml",
  "packaging/heatsync-chat.desktop",
  "packaging/winget.sh",
  "packaging/winget/HeatSync.Chat.yaml",
  "packaging/winget/HeatSync.Chat.installer.yaml",
  "packaging/winget/HeatSync.Chat.locale.en-US.yaml",
];

fn root() -> &'static Path {
  Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn words() -> Regex {
  Regex::new(r"(?i)inventor|inventar|\bslots?\b|\b5,?000\b|bring your emotes").unwrap()
}

#[test]
fn copy_paths_say_no_inventory_slots_or_cap() {
  let re = words();
  let mut bad = vec![];
  for rel in COPY {
    if ALLOW_PATHS.iter().any(|(p, _)| p == rel) {
      continue;
    }
    let text = fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    for (i, l) in text.lines().enumerate() {
      if re.is_match(l) {
        bad.push(format!("{rel}:{}: {}", i + 1, l.trim().chars().take(100).collect::<String>()));
      }
    }
  }
  assert!(bad.is_empty(), "old emote words in copy:\n{}", bad.join("\n"));
}

#[test]
fn locale_values_say_no_inventory_slots_or_cap() {
  let re = words();
  let mut bad = vec![];
  let mut allowed_hit = vec![false; ALLOW_KEYS.len()];
  let dir = root().join("src/i18n/locales");
  let mut files: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
  files.sort();
  for f in files {
    let table: std::collections::BTreeMap<String, String> =
      serde_json::from_str(&fs::read_to_string(&f).unwrap()).unwrap();
    for (k, v) in table {
      if !re.is_match(&v) {
        continue;
      }
      match ALLOW_KEYS.iter().position(|(a, _)| *a == k) {
        Some(i) => allowed_hit[i] = true,
        None => bad.push(format!("{}: {k}: {v}", f.file_name().unwrap().to_string_lossy())),
      }
    }
  }
  assert!(bad.is_empty(), "old emote words in locale values:\n{}", bad.join("\n"));
  for (i, hit) in allowed_hit.iter().enumerate() {
    assert!(hit, "allowlist entry {} no longer hits: drop it", ALLOW_KEYS[i].0);
  }
}

#[test]
fn the_allowed_path_still_needs_its_allowance() {
  let re = words();
  for (p, _) in ALLOW_PATHS {
    let text = fs::read_to_string(root().join(p)).unwrap();
    assert!(re.is_match(&text), "{p} no longer hits: drop it from the allowlist");
  }
}
