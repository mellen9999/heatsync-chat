//! the readme can't drift: every key, /command and flag it names must exist in the source, nothing outside a
//! code block may be a version, a date or a size (they go stale), and every relative link must point at a file.
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> &'static Path {
  Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
  fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
  for e in fs::read_dir(dir).unwrap().flatten() {
    let p = e.path();
    if p.is_dir() {
      walk(&p, ext, out);
    } else if p.extension().is_some_and(|x| x == ext) {
      out.push(p);
    }
  }
}

// every source file and the install script, as one string: what a command or flag has to appear in
fn source() -> String {
  let mut files = vec![];
  walk(&root().join("src"), "rs", &mut files);
  walk(&root().join("packaging"), "sh", &mut files);
  files.iter().map(|p| fs::read_to_string(p).unwrap()).collect::<Vec<_>>().join("\n")
}

// the readme with fenced blocks blanked out (their lines stay, so a report can name the line)
fn prose(readme: &str) -> Vec<(usize, String)> {
  let mut fenced = false;
  readme
    .lines()
    .enumerate()
    .map(|(i, l)| {
      if l.trim_start().starts_with("```") {
        fenced = !fenced;
        return (i + 1, String::new());
      }
      (i + 1, if fenced { String::new() } else { l.to_string() })
    })
    .collect()
}

fn spans(line: &str) -> Vec<String> {
  Regex::new(r"`([^`]+)`").unwrap().captures_iter(line).map(|c| c[1].to_string()).collect()
}

// the key strings `?` teaches, one token per key or word
fn key_tokens() -> Vec<String> {
  let text = read("src/model/keys.rs");
  Regex::new(r#"\b[kv]\("([^"]+)""#).unwrap().captures_iter(&text).map(|c| c[1].to_string()).collect()
}

// the claims in a readme, as one list of what is wrong with it
fn check(readme: &str, src: &str, keys: &[String], exists: &dyn Fn(&str) -> bool) -> Vec<String> {
  let mut bad = vec![];
  let key = Regex::new(r"^((ctrl|alt|shift)-\S+|f\d{1,2})$").unwrap();
  let cmd = Regex::new(r"^/[a-z?]+").unwrap();
  let version = Regex::new(r"\bv\d+\.\d+|\b\d+\.\d+\.\d+\b").unwrap();
  let date = Regex::new(r"\b\d{4}-\d{2}-\d{2}\b").unwrap();
  let size = Regex::new(r"(?i)\b\d+(\.\d+)?\s?(kb|mb|gb|tb|kib|mib|gib)\b").unwrap();
  let link = Regex::new(r"\]\(([^)\s]+)\)").unwrap();
  for (n, line) in prose(readme) {
    for s in spans(&line) {
      let first = s.split_whitespace().next().unwrap_or("");
      if key.is_match(&s) && !keys.iter().any(|k| k.split_whitespace().any(|t| t == s)) {
        bad.push(format!("line {n}: key `{s}` is not in src/model/keys.rs"));
      } else if cmd.is_match(first) && !src.contains(&format!("\"{first}\"")) {
        bad.push(format!("line {n}: command `{first}` is not in the source"));
      } else if first.starts_with("--") && !src.contains(&format!("\"{first}\"")) && !src.contains(first) {
        bad.push(format!("line {n}: flag `{first}` is not in the source"));
      }
    }
    for (what, re) in [("version", &version), ("date", &date), ("size", &size)] {
      if let Some(m) = re.find(&line) {
        bad.push(format!("line {n}: {what} `{}` outside a code block goes stale", m.as_str()));
      }
    }
    for c in link.captures_iter(&line) {
      let target = c[1].split('#').next().unwrap_or("");
      if !target.is_empty() && !target.contains("://") && !target.starts_with("mailto:") && !exists(target) {
        bad.push(format!("line {n}: link {target} points at a missing file"));
      }
    }
  }
  bad
}

#[test]
fn readme_claims() {
  let bad = check(&read("README.md"), &source(), &key_tokens(), &|p| root().join(p).exists());
  assert!(bad.is_empty(), "README.md:\n{}", bad.join("\n"));
}

#[test]
fn the_checker_bites() {
  let src = source();
  let keys = key_tokens();
  let none = |_: &str| false;
  let bad = check(
    "`ctrl-j` `/hsnope` `--hsnope` 9.9.9 2026-01-01 25MB [a](gone.md)\n```\n9.9.9 /hsnope\n```\n",
    &src,
    &keys,
    &none,
  );
  assert_eq!(bad.len(), 7, "{bad:?}");
  let ok = check("`ctrl-t` `f1` `/vi` `--bench` [a](#x) [b](https://x.org/a)", &src, &keys, &none);
  assert!(ok.is_empty(), "{ok:?}");
}
