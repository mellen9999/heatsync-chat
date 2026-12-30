// `/kickfollows name1 name2 …`: the line the extension's "copy my kick follows" puts on the clipboard. kick has
// no public follow list, so a person signed out learns their kick follows from this one line, pasted into the box.
// it is read on enter only, never while typing. every name is checked, nothing else in the line is kept
use super::ident;

// names one line may carry (a kick account follows far fewer; past this the rest is dropped)
pub const NAMES_MAX: usize = 2000;
// the longest line the box takes for this command: NAMES_MAX names at the longest slug plus the spaces
pub const LINE_MAX: usize = 6000;
pub const WORD: &str = "/kickfollows";

// the line is this command: the word alone or the word and a gap (`/kickfollowsx` is not it)
pub fn is_line(text: &str) -> bool {
  text.get(..WORD.len()).is_some_and(|w| w.eq_ignore_ascii_case(WORD))
    && text[WORD.len()..].chars().next().is_none_or(char::is_whitespace)
}

// the names in what follows the command: a kick slug each (1-25 of a-z 0-9 _ -, any case typed), lowercased,
// each once, in the order given, at most NAMES_MAX. anything else in the line is dropped
pub fn names(tail: &str) -> Vec<Box<str>> {
  let mut out: Vec<Box<str>> = Vec::new();
  let mut seen = std::collections::HashSet::new();
  for w in tail.split_whitespace() {
    let w = w.to_ascii_lowercase();
    if ident::kick_slug(&w) && seen.insert(w.clone()) {
      out.push(w.into());
      if out.len() >= NAMES_MAX {
        break;
      }
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_command_is_the_word_alone_or_with_a_gap() {
    for t in ["/kickfollows", "/kickfollows a b", "/KickFollows\ta", "/kickfollows  "] {
      assert!(is_line(t), "{t}");
    }
    for t in ["/kickfollowsx a", "/kick follows", "kickfollows a", "//kickfollows a", "/follow a", "", "/"] {
      assert!(!is_line(t), "{t}");
    }
  }

  #[test]
  fn every_name_is_checked_lowercased_and_kept_once() {
    let got = names("Asmongold sukasblood a-b_c asmongold bad/name ../x x\u{0} 💥 ok");
    assert_eq!(got, ["asmongold", "sukasblood", "a-b_c", "ok"].map(Box::<str>::from));
    assert!(names("").is_empty());
    assert!(names("   \n\t ").is_empty());
    assert!(names(&"x".repeat(26)).is_empty(), "a slug is 25 at most");
    assert_eq!(names(&"y".repeat(25)).len(), 1);
  }

  #[test]
  fn a_huge_line_is_cut_at_the_count_not_trusted() {
    let line = (0..NAMES_MAX + 500).map(|i| format!("n{i}")).collect::<Vec<_>>().join(" ");
    let got = names(&line);
    assert_eq!(got.len(), NAMES_MAX);
    assert_eq!(&*got[0], "n0");
    assert_eq!(&*got[NAMES_MAX - 1], format!("n{}", NAMES_MAX - 1));
  }
}
