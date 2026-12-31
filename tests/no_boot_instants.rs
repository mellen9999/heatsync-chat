//! an Instant counts from boot on windows, so `Instant::now() - 10 min` panics on a machine up for under 10 minutes
//! (a fresh ci runner, a user who just logged in). move a clock forward (`util::clock::age_by`) or use `checked_sub`
use std::path::Path;

fn scan(dir: &Path, hits: &mut Vec<String>) {
  for e in std::fs::read_dir(dir).unwrap().flatten() {
    let p = e.path();
    if p.is_dir() {
      scan(&p, hits);
    } else if p.extension().is_some_and(|x| x == "rs") {
      let text = std::fs::read_to_string(&p).unwrap();
      for (n, l) in text.lines().enumerate() {
        let code = l.split("//").next().unwrap_or("");
        let squeezed: String = code.split_whitespace().collect();
        if squeezed.contains("Instant::now()-") || squeezed.contains("epoch-=") {
          hits.push(format!("{}:{}: {}", p.display(), n + 1, l.trim()));
        }
      }
    }
  }
}

#[test]
fn no_instant_is_taken_back_from_now_without_a_check() {
  let mut hits = Vec::new();
  scan(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
  assert!(hits.is_empty(), "an Instant before boot panics on windows:\n{}", hits.join("\n"));
}
