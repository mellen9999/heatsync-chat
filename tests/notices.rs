//! THIRD-PARTY-NOTICES.txt: the licence text and copyright lines of every crate the app is built from (the
//! licences ask that they travel with each copy; the binary prints the file for `--licenses`).
//! the test always runs, offline: the packages the file lists must be exactly the registry packages in Cargo.lock,
//! so a changed dependency fails here until the file is regenerated:
//!   HS_NOTICES=write cargo test --release --test notices
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

const FILE: &str = "THIRD-PARTY-NOTICES.txt";
const REGEN: &str = "HS_NOTICES=write cargo test --release --test notices";
const SEP: &str = "----------------------------------------";

fn root() -> &'static Path {
  Path::new(env!("CARGO_MANIFEST_DIR"))
}

// `name version` of every registry package in Cargo.lock
fn locked() -> BTreeSet<String> {
  let lock = fs::read_to_string(root().join("Cargo.lock")).unwrap();
  let mut out = BTreeSet::new();
  for block in lock.split("[[package]]").skip(1) {
    let get = |k: &str| block.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(" = \"")?.strip_suffix('"'));
    if let (Some(n), Some(v), Some(s)) = (get("name"), get("version"), get("source"))
      && s.starts_with("registry+")
    {
      out.insert(format!("{n} {v}"));
    }
  }
  out
}

// the `name version` of each line of the file's package list
fn listed(file: &str) -> BTreeSet<String> {
  let list = file.split("== packages ==").nth(1).and_then(|s| s.split("\n== ").next()).unwrap_or("");
  list.lines().filter_map(|l| l.split(" — ").next().filter(|p| p.contains(' ')).map(str::to_string)).collect()
}

fn is_copyright(line: &str) -> bool {
  let t = line.trim();
  let low = t.to_lowercase();
  (low.starts_with("copyright") || low.starts_with("(c)") || t.starts_with('©'))
    && t.len() < 160
    && !["[yyyy]", "[name", "<year>", "owner"].iter().any(|w| low.contains(w))
    && (low.contains("(c)") || t.contains('©') || t.chars().any(|c| c.is_ascii_digit()))
}

// one licence file as (copyright lines, body): the body with the copyright lines taken out and the whitespace
// evened, so two copies that differ only in their copyright lines are the same text
fn split(text: &str, mail: &Regex) -> (Vec<String>, String) {
  let (mut copy, mut body) = (Vec::new(), String::new());
  let mut blank = true;
  for l in text.replace("\r\n", "\n").lines() {
    let l = l.trim_end();
    if is_copyright(l) {
      copy.push(mail.replace_all(l.trim(), "").trim().to_string());
    } else if l.is_empty() {
      if !blank {
        body.push('\n');
      }
      blank = true;
    } else {
      body.push_str(l);
      body.push('\n');
      blank = false;
    }
  }
  copy.sort();
  copy.dedup();
  (copy, body.trim_end().to_string())
}

fn standard_id(body: &str) -> Option<&'static str> {
  if body.contains("Permission is hereby granted, free of charge")
    && body.contains("THE SOFTWARE IS PROVIDED \"AS IS\"")
  {
    Some("MIT")
  } else if body.contains("Apache License") && body.contains("Version 2.0, January 2004") {
    Some("Apache-2.0")
  } else if body.contains("altered source versions must be plainly marked") {
    Some("Zlib")
  } else {
    None
  }
}

fn licence_files(dir: &Path, extra: Option<&str>) -> Vec<String> {
  let mut names: Vec<String> = fs::read_dir(dir)
    .unwrap()
    .flatten()
    .filter(|e| e.path().is_file())
    .map(|e| e.file_name().to_string_lossy().to_string())
    .filter(|n| {
      let l = n.to_lowercase();
      ["license", "licence", "copying", "notice", "unlicense", "copyright"].iter().any(|p| l.starts_with(p))
    })
    .collect();
  if let Some(x) = extra.filter(|x| dir.join(x).is_file() && !names.iter().any(|n| n == x)) {
    names.push(x.to_string());
  }
  names.sort();
  names
}

fn generate() -> String {
  let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
  let out = Command::new(cargo)
    .args(["metadata", "--format-version", "1", "--locked", "--offline"])
    .current_dir(root())
    .output()
    .expect("cargo metadata");
  assert!(out.status.success(), "cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr));
  let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
  let mail = Regex::new(r"\s*[<(]?[\w.+-]+@[\w.-]+\.\w+[>)]?").unwrap();
  let want = locked();

  let mut lines = BTreeSet::new();
  // body → copyright lines → the packages that ship it
  let mut texts: BTreeMap<String, BTreeMap<Vec<String>, BTreeSet<String>>> = BTreeMap::new();
  let mut bare = Vec::new();
  for p in meta["packages"].as_array().unwrap() {
    if !p["source"].as_str().is_some_and(|s| s.starts_with("registry+")) {
      continue;
    }
    let s = |k: &str| p[k].as_str().unwrap_or("");
    let id = format!("{} {}", s("name"), s("version"));
    lines.insert(format!("{id} — {} — {}", s("license"), p["repository"].as_str().unwrap_or("-")));
    let dir = Path::new(s("manifest_path")).parent().unwrap();
    let files = licence_files(dir, p["license_file"].as_str());
    for f in &files {
      let (copy, body) = split(&String::from_utf8_lossy(&fs::read(dir.join(f)).unwrap()), &mail);
      if !body.is_empty() {
        texts.entry(body).or_default().entry(copy).or_default().insert(id.clone());
      }
    }
    if files.is_empty() {
      bare.push((id, p.clone()));
    }
  }
  assert_eq!(lines.iter().map(|l| l.split(" — ").next().unwrap().to_string()).collect::<BTreeSet<_>>(), want);

  // a package with no licence file: its authors' copyright line and the standard text of each licence it names,
  // taken from the identical text another package ships
  let mut standard: BTreeMap<&str, (usize, String)> = BTreeMap::new();
  for (body, by) in &texts {
    if let Some(id) = standard_id(body) {
      let n = by.values().map(BTreeSet::len).sum();
      if standard.get(id).is_none_or(|(m, _)| n > *m) {
        standard.insert(id, (n, body.clone()));
      }
    }
  }
  for (id, p) in &bare {
    let expr = p["license"].as_str().unwrap_or("");
    let mut ids = Vec::new();
    let mut after_with = false;
    for t in expr.split(|c: char| !(c.is_ascii_alphanumeric() || ".+-".contains(c))).filter(|t| !t.is_empty()) {
      match t {
        "OR" | "AND" => after_with = false,
        "WITH" => after_with = true,
        _ if !after_with => ids.push(t),
        _ => {}
      }
    }
    let have: Vec<&str> = ids.iter().copied().filter(|i| standard.contains_key(i)).collect();
    assert!(
      !have.is_empty() && (have.len() == ids.len() || !expr.contains(" AND ")),
      "{id}: no licence file and no standard text on hand for {expr}"
    );
    let authors: Vec<String> = p["authors"]
      .as_array()
      .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| mail.replace_all(x, "").trim().to_string()).collect())
      .unwrap_or_default();
    let who = if authors.iter().all(String::is_empty) {
      format!("the {} authors", p["name"].as_str().unwrap())
    } else {
      authors.join(", ")
    };
    for i in have {
      texts.get_mut(&standard[i].1).unwrap().entry(vec![format!("copyright {who}")]).or_default().insert(id.clone());
    }
  }

  let mut out = String::new();
  out.push_str("heatsync chat is built from the open-source packages listed here. each keeps its own licence, and the texts and copyright lines they ask to travel with a copy are kept below\n");
  out.push_str("the list is every package in Cargo.lock, so it also names ones used only to build or test the app. to refresh it: ");
  out.push_str(REGEN);
  out.push_str("\n\n== packages ==\n");
  for l in &lines {
    out.push_str(l);
    out.push('\n');
  }
  out.push_str("\n== licence texts ==\n");
  let mut groups: Vec<_> = texts.iter().collect();
  groups.sort_by_key(|(b, by)| (std::cmp::Reverse(by.values().map(BTreeSet::len).sum::<usize>()), (*b).clone()));
  for (body, by) in groups {
    out.push_str(&format!("\n{SEP}\n"));
    for (copy, pkgs) in by {
      out.push_str(&format!("used by: {}\n", pkgs.iter().cloned().collect::<Vec<_>>().join(", ")));
      for c in copy {
        out.push_str(&format!("{c}\n"));
      }
    }
    out.push_str(&format!("\n{body}\n"));
  }
  // someone else's work the app carries that is not a package
  let mit = &standard["MIT"].1;
  out.push_str(&format!(
    "\n== bundled files ==\n\n{SEP}\nsrc/model/emoji.txt: the emoji shortcode names follow gemoji (mit licence)\nCopyright (c) 2019 GitHub, Inc.\n\n{mit}\n"
  ));
  out
}

#[test]
fn the_notices_list_every_locked_package() {
  let path = root().join(FILE);
  if std::env::var("HS_NOTICES").is_ok_and(|v| v == "write") {
    fs::write(&path, generate()).unwrap();
  }
  let file = fs::read_to_string(&path).unwrap_or_else(|_| panic!("{FILE} is missing: run {REGEN}"));
  let (have, want) = (listed(&file), locked());
  let show = |s: Vec<&String>| s.into_iter().take(10).cloned().collect::<Vec<_>>().join(", ");
  let (extra, missing) = (have.difference(&want).collect::<Vec<_>>(), want.difference(&have).collect::<Vec<_>>());
  assert!(
    extra.is_empty() && missing.is_empty(),
    "{FILE} is behind Cargo.lock (missing: [{}], gone: [{}]): run {REGEN}",
    show(missing),
    show(extra)
  );
}

// what broke for a person: `heatsync-chat --licenses` printed nothing, or not the shipped file
#[test]
fn the_licenses_flag_prints_the_shipped_file() {
  let out = Command::new(env!("CARGO_BIN_EXE_heatsync-chat")).arg("--licenses").output().unwrap();
  assert!(out.status.success());
  assert_eq!(String::from_utf8_lossy(&out.stdout), fs::read_to_string(root().join(FILE)).unwrap());
}

// what broke for a person: `heatsync-chat --licenses | head -1` panicked "failed printing to stdout" (exit 101)
#[test]
fn a_reader_that_stops_early_is_not_a_failure() {
  use std::io::{BufRead, BufReader};
  use std::process::Stdio;
  let mut child = Command::new(env!("CARGO_BIN_EXE_heatsync-chat"))
    .arg("--licenses")
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  let mut first = String::new();
  BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
  assert!(first.starts_with("heatsync chat is built from"), "{first}");
  // the reader is gone with the rest unread: the file is far bigger than a pipe holds
  let out = child.wait_with_output().unwrap();
  let err = String::from_utf8_lossy(&out.stderr);
  assert!(!err.contains("panicked") && err.is_empty(), "{err}");
  assert!(out.status.success(), "{:?}", out.status);
}
