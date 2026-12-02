//! seasons for the emote law: which month a holiday lives in, and which emote names belong to it.
//! a port of the site's `shared/emote-seasons.ts`. pure: no clock, no io. the client reads its local
//! month and hands the law a season; nothing here reads a date.
//!
//! a season word counts in a name at a word edge: it starts the name, follows a non-letter, starts a
//! camelCase hump, or ends the name (`pepexmas`). a word buried mid-lowercase is a miss. `witch` is
//! start-edge only (it ends `twitch` and `switch`). a 7tv tag counts only when it IS a season word.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Season {
  Christmas,
  Halloween,
}

impl Season {
  pub fn parse(s: &str) -> Option<Season> {
    match s {
      "christmas" => Some(Season::Christmas),
      "halloween" => Some(Season::Halloween),
      _ => None,
    }
  }
  /// the word the site's route and the vectors call it
  pub fn as_str(self) -> &'static str {
    match self {
      Season::Christmas => "christmas",
      Season::Halloween => "halloween",
    }
  }
  fn months(self) -> &'static [u32] {
    match self {
      Season::Christmas => &[12],
      Season::Halloween => &[10],
    }
  }
  fn words(self) -> &'static [&'static str] {
    match self {
      Season::Christmas => &[
        "xmas",
        "christmas",
        "santa",
        "holiday",
        "festive",
        "snowman",
        "reindeer",
        "grinch",
        "jingle",
        "candycane",
        "mistletoe",
      ],
      Season::Halloween => &["halloween", "spooky", "pumpkin", "witch", "vampire", "candycorn", "trickortreat"],
    }
  }
}

const ORDER: [Season; 2] = [Season::Christmas, Season::Halloween];

/// words that may not match as the tail of a longer name: they end real, unrelated names
const START_ONLY: &[&str] = &["witch"];

/// the season a local month (1-12) is in
pub fn season_of(month: u32) -> Option<Season> {
  ORDER.into_iter().find(|s| s.months().contains(&month))
}

fn lower1(c: char) -> char {
  c.to_lowercase().next().unwrap_or(c)
}
fn is_letter(c: char) -> bool {
  c.to_lowercase().ne(c.to_uppercase())
}
fn is_upper(c: char) -> bool {
  lower1(c) != c
}
fn is_lower(c: char) -> bool {
  c.to_uppercase().ne(std::iter::once(c))
}

/// does the word at `pos` sit at a word edge: the start, after a non-letter, a camelCase hump, or the end (unless start-only)
fn at_edge(name: &[char], len: usize, word: &str, pos: usize) -> bool {
  if pos == 0 {
    return true;
  }
  let prev = name[pos - 1];
  if !is_letter(prev) || (is_upper(name[pos]) && is_lower(prev)) {
    return true;
  }
  pos + word.chars().count() == len && !START_ONLY.contains(&word)
}

/// every place `word` sits in `lower`
fn hits(lower: &[char], word: &str) -> Vec<usize> {
  let w: Vec<char> = word.chars().collect();
  if w.len() > lower.len() {
    return Vec::new();
  }
  (0..=(lower.len() - w.len())).filter(|&p| lower[p..p + w.len()] == w[..]).collect()
}

fn has_word(name: &[char], lower: &[char], word: &str) -> bool {
  hits(lower, word).into_iter().any(|p| at_edge(name, lower.len(), word, p))
}

/// does this name, or one of its 7tv tags, belong to this season
pub fn is_seasonal(name: &str, season: Season, tags: &[&str]) -> bool {
  if tags.iter().any(|t| season.words().contains(&t.to_lowercase().as_str())) {
    return true;
  }
  let chars: Vec<char> = name.chars().collect();
  let lower: Vec<char> = chars.iter().map(|&c| lower1(c)).collect();
  season.words().iter().any(|w| has_word(&chars, &lower, w))
}

/// is `name` the season's own version of the word `typed`: seasonal, and with one season word taken out at
/// the edge the name rule matched it (and the `_`/`-` left at that seam) it spells `typed`, any case.
/// `pepeXmas`, `XmasPepe`, `pepe_santa` are christmas twins of `pepe`; `pepeHatXmas` is not, nor `pepe`, nor a name that is only the season word
pub fn is_season_twin(name: &str, typed: &str, season: Season, tags: &[&str]) -> bool {
  let want = typed.to_lowercase();
  if want.is_empty() || !is_seasonal(name, season, tags) {
    return false;
  }
  let chars: Vec<char> = name.chars().collect();
  let lower: Vec<char> = chars.iter().map(|&c| lower1(c)).collect();
  let seam = |c: char| c == '_' || c == '-';
  for word in season.words() {
    let n = word.chars().count();
    for pos in hits(&lower, word) {
      if !at_edge(&chars, lower.len(), word, pos) {
        continue;
      }
      let head = chars[..pos].iter().collect::<String>();
      let tail = chars[pos + n..].iter().collect::<String>();
      let rest = format!("{}{}", head.trim_end_matches(seam), tail.trim_start_matches(seam));
      if !rest.is_empty() && rest.to_lowercase() == want {
        return true;
      }
    }
  }
  false
}

/// the first season a name belongs to
pub fn season_of_name(name: &str) -> Option<Season> {
  ORDER.into_iter().find(|&s| is_seasonal(name, s, &[]))
}

/// a 7tv emote's `season`: only season words in its tags count
pub fn season_of_tags<S: AsRef<str>>(tags: &[S]) -> Option<Season> {
  ORDER.into_iter().find(|s| tags.iter().any(|t| s.words().contains(&t.as_ref().to_lowercase().as_str())))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn months() {
    assert_eq!(season_of(12), Some(Season::Christmas));
    assert_eq!(season_of(10), Some(Season::Halloween));
    for m in [1, 2, 3, 4, 5, 6, 7, 8, 9, 11] {
      assert_eq!(season_of(m), None);
    }
  }

  #[test]
  fn word_edges() {
    for n in [
      "xmasPepe",
      "PepeXmas",
      "pepexmas",
      "pepe_xmas",
      "Pepe-Santa",
      "SantaHat",
      "PEPEXMAS",
      "MerryChristmas",
      "ChristmasTree",
    ] {
      assert!(is_seasonal(n, Season::Christmas, &[]), "{n}");
    }
    for n in ["PepeSpooky", "spookyPepe", "HalloweenCat", "WitchHat", "pepeWitch", "PumpkinKing"] {
      assert!(is_seasonal(n, Season::Halloween, &[]), "{n}");
    }
  }

  #[test]
  fn witch_never_tails_twitch() {
    for n in ["twitch", "Twitch", "TWITCH", "PepeTwitch", "pepeSwitch", "switch", "NintendoSwitch", "twitchy"] {
      assert!(!is_seasonal(n, Season::Halloween, &[]), "{n}");
    }
  }

  #[test]
  fn buried_is_a_miss() {
    assert!(!is_seasonal("pepesantahat", Season::Christmas, &[]));
    assert!(!is_seasonal("pleasantly", Season::Christmas, &[]));
  }

  #[test]
  fn year_round_names_stay_out() {
    for n in ["ghost", "Skeleton", "zombie", "Boo", "PepeGhost"] {
      assert_eq!(season_of_name(n), None, "{n}");
    }
  }

  #[test]
  fn tags_count_whole() {
    assert!(is_seasonal("PepeSad", Season::Christmas, &["XMAS"]));
    assert!(!is_seasonal("PepeSad", Season::Christmas, &["higher", "better"]));
    assert!(!is_seasonal("PepeSad", Season::Christmas, &["xmasy"]));
    assert_eq!(season_of_tags(&["spooky", "x"]), Some(Season::Halloween));
    assert_eq!(season_of_tags(&["higher"]), None);
    assert_eq!(season_of_tags::<&str>(&[]), None);
  }

  #[test]
  fn twins() {
    for n in ["pepeXmas", "XmasPepe", "pepe_santa", "pepexmas", "PEPEXMAS", "Pepe-Xmas", "xmas_pepe"] {
      assert!(is_season_twin(n, "pepe", Season::Christmas, &[]), "{n}");
    }
    assert!(is_season_twin("peepoChristmas", "peepo", Season::Christmas, &[]));
    assert!(is_season_twin("pepeXmas", "PEPE", Season::Christmas, &[]));
    for (n, t) in [
      ("pepeHatXmas", "pepe"),
      ("PepeSantaHat", "pepe"),
      ("pepe", "pepe"),
      ("peepoXmas", "pepe"),
      ("Santa", "santa"),
      ("Santa", ""),
      ("pepeXmas", ""),
      ("xmas_", ""),
      ("pepesantahat", "pepehat"),
    ] {
      assert!(!is_season_twin(n, t, Season::Christmas, &[]), "{n} {t}");
    }
  }

  #[test]
  fn twin_witch_is_start_only() {
    assert!(is_season_twin("witchPepe", "pepe", Season::Halloween, &[]));
    assert!(is_season_twin("pepeWitch", "pepe", Season::Halloween, &[]));
    assert!(is_season_twin("pepeSpooky", "pepe", Season::Halloween, &[]));
    assert!(!is_season_twin("pepewitch", "pepe", Season::Halloween, &[]));
    assert!(!is_season_twin("twitch", "twi", Season::Halloween, &[]));
    assert!(!is_season_twin("pepeSpooky", "pepe", Season::Christmas, &[]));
  }

  #[test]
  fn words_are_lowercase() {
    for s in ORDER {
      for w in s.words() {
        assert_eq!(*w, w.to_lowercase());
      }
    }
  }
}
