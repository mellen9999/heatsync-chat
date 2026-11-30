// the case setting's index: what a word's lowercase answers, built once per set and asked once per word. a
// plain word (nearly every word in chat) is one hash lookup per set, never a walk of its names.
// the rule is `law::fold_best`'s, kept in one place: names that lowercase alike are listed with the spelling
// that sorts first at the front (code point order), an earlier set's entry before a later one's on a tie,
// so the first entry that answers is the one the law names (a test holds the two together)
use std::collections::HashMap;

// (spelling, which set of the walk it came from: 0 for a lone set)
type Entry = (Box<str>, u8);

#[derive(Default)]
pub struct Fold(HashMap<String, Vec<Entry>>);

impl Fold {
  // `names` in the order of the walk: the set that wins a tie first
  pub fn build<'a>(names: impl Iterator<Item = (&'a str, u8)>) -> Fold {
    let mut m: HashMap<String, Vec<Entry>> = HashMap::new();
    for (n, tag) in names {
      m.entry(n.to_lowercase()).or_default().push((n.into(), tag));
    }
    for v in m.values_mut() {
      v.sort_by(|a, b| crate::law::cmp_cp(&a.0, &b.0));
    }
    Fold(m)
  }

  // the names that lowercase to `lower` (the word, lowercased), best first
  pub fn get(&self, lower: &str) -> &[Entry] {
    self.0.get(lower).map_or(&[], Vec::as_slice)
  }
}
