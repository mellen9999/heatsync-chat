// the regex helpers the filter rules use (the ext's multichat/filter-rules.js, minus its all-caps check, which is a
// rule now). a pattern now is a hide rule (model/rules.rs). your own lines are never touched; mods and the broadcaster
// are not exempt (the ext only spares your own). which patterns run is the site's regex engine's say
// (model/regex_engine.rs): one it refuses matches nothing until it is fixed, never its own text, so a rule that
// stopped hiding is not turned into one that hides something else. rust's regex is linear-time, so a pattern the
// engine runs cannot stall a tab here either
use regex::{Regex, RegexBuilder};

// a user's own regex reads this much of a line, as in the ext: it holds the longest message of every site (500).
// the ext also answers a slow pattern from the first 256 only, because js cannot stop a regex once it runs; rust's
// is linear-time, so there is no slow pattern and no timing. keywords and `contains` read the whole line
pub const SCAN: usize = 512;

// the first SCAN characters of a line, for a regex
pub fn scan(text: &str) -> &str {
  if text.len() <= SCAN {
    return text;
  }
  text.char_indices().nth(SCAN).map_or(text, |(i, _)| &text[..i])
}

// what a word is made of, for a keyword's edges: letters, digits, the underscore and combining marks, in any script
fn is_word(c: char) -> bool {
  c.is_alphanumeric()
    || c == '_'
    || matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

// a keyword is a whole word: on a side where it is itself a word character it may not run on into another, so
// "here" is in "(here)", "here-ish" and "here🥹" and not in "there" or "hereby". a keyword that starts or ends
// with a mark or an emoji needs no edge on that side (the ext's rule)
pub fn word_at(text: &str, val: &str) -> bool {
  let (pre, post) = (val.chars().next().is_some_and(is_word), val.chars().next_back().is_some_and(is_word));
  text.match_indices(val).any(|(i, _)| {
    (!pre || !text[..i].chars().next_back().is_some_and(is_word))
      && (!post || !text[i + val.len()..].chars().next().is_some_and(is_word))
  })
}

pub fn build(src: &str, ci: bool) -> Option<Regex> {
  RegexBuilder::new(src).case_insensitive(ci).size_limit(1 << 20).dfa_size_limit(1 << 20).nest_limit(40).build().ok()
}

// the text the old all-caps switch was saved as, and what it always meant (case-sensitive, by its exact text): a line
// of 11 characters or more with no line break in its first 11, no lower case a-z anywhere, and 8 or more capitals. a
// lookahead is not a pattern the engine runs, so a plain function answers it
pub const OLD_ALL_CAPS: &str = "^(?=.{9}..)[^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-z]*$";

fn all_caps(text: &str) -> bool {
  let (mut len, mut caps) = (0, 0);
  // UTF-16 units, as the site counts a line
  for (i, u) in text.encode_utf16().enumerate() {
    match u {
      0x0a | 0x0d | 0x2028 | 0x2029 if i < 11 => return false,
      0x61..=0x7a => return false,
      0x41..=0x5a => caps += 1,
      _ => {}
    }
    len = i + 1;
  }
  len >= 11 && caps >= 8
}

// a pattern the rules run
#[derive(Clone, Debug)]
pub enum Pat {
  Re(Regex),
  // the old all-caps switch
  AllCaps,
  // a pattern the engine refuses: no line matches it
  Never,
}

impl Pat {
  pub fn is_match(&self, text: &str) -> bool {
    match self {
      Pat::Re(re) => re.is_match(text),
      Pat::AllCaps => all_caps(text),
      Pat::Never => false,
    }
  }
}

// the pattern as the engine runs it, or None when the engine will not (nor will rust's regex build what it reads).
// a rule whose text is None matches nothing
pub fn safe_regex(p: &str, ci: bool) -> Option<Pat> {
  if !ci && p == OLD_ALL_CAPS {
    return Some(Pat::AllCaps);
  }
  if !super::regex_engine::runs(p) {
    return None;
  }
  build(p, ci).map(Pat::Re)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn hits(src: &str, text: &str) -> bool {
    safe_regex(src, true).is_some_and(|re| re.is_match(scan(text)))
  }

  #[test]
  fn a_keyword_ends_where_letters_and_digits_end() {
    for t in [
      "I was here\u{1f979}",
      "\u{1f979}here",
      "(here)",
      "here-ish",
      "here/there",
      "\u{ab}here\u{bb}",
      "here\u{2026}",
      "here",
    ] {
      assert!(word_at(t, "here"), "{t}");
    }
    for t in
      ["there", "hereby", "here2", "here_now", "where", "her\u{e8}", "\u{3053}\u{3053}here\u{3067}\u{3059}", "3here"]
    {
      assert!(!word_at(t, "here"), "{t}");
    }
    // a keyword that starts or ends with a mark or an emoji needs no edge on that side
    assert!(
      word_at("here\u{1f979}\u{1f979}", "\u{1f979}") && word_at("type!drop now", "!drop") && word_at("c++ is", "c++")
    );
    assert!(!word_at("!dropped", "!drop") && !word_at("abc++", "c++") && !word_at("axb", "a.b"));
    assert!(word_at(
      "\u{43d}\u{443} \u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}!",
      "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}"
    ));
    assert!(!word_at(
      "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}\u{438}\u{43a}",
      "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}"
    ));
  }

  #[test]
  fn a_pattern_the_engine_refuses_matches_nothing_never_its_own_text() {
    for (p, text) in [
      ("oh(no", "well OH(NO then"),
      ("oh(no", "ohno"),
      ("(?<=a)b", "x (?<=a)b y"),
      ("(?<=a)b", "ab"),
      ("(a)\\1", "(a)\\1"),
      ("(a)\\1", "aa"),
      ("a(?=b)", "ab"),
      ("a(?=b)", "a(?=b)"),
      ("^(?=.{5})[a-z]+$", "abcdef"),
      ("\\p{L}+", "abc"),
      ("a{65}", &"a".repeat(70)),
      ("", "anything"),
    ] {
      assert!(!hits(p, text), "{p} on {text}");
    }
    assert!(hits(r"buy \d+ followers", "BUY 500 Followers now"));
    // a repeat of a repeat is a real regex, and so is one the old shape check refused
    assert!(hits("^(ha)+$", "hahaha") && !hits("^(ha)+$", "hahb"));
    assert!(hits("(a+)+$", "aaa"));
  }

  #[test]
  fn the_old_all_caps_text_is_a_function_by_its_exact_text() {
    let caps = |t: &str| safe_regex(OLD_ALL_CAPS, false).is_some_and(|p| p.is_match(t));
    assert!(caps("ABCDEFGH   "), "11 characters, 8 capitals");
    assert!(caps("HELLO CHAT WHAT"));
    assert!(caps("!!! 12 HELLO THERE FRIENDS ???"));
    assert!(!caps("ABCDEFGH  "), "10 characters");
    assert!(!caps("THIS IS VERY LOUD but"), "a lower case letter");
    assert!(!caps("ABCDEFG 12345"), "7 capitals");
    assert!(!caps("ABCDEFGH\nIJ"), "a line break in the first 11");
    assert!(caps("ABCDEFGHIJK\nLOWER"), "a break past the 11th is no break");
    // only by its exact text, and only case-sensitive: any other lookahead is the engine's, which refuses it
    assert!(!safe_regex(OLD_ALL_CAPS, true).is_some_and(|p| p.is_match("HELLO CHAT WHAT")));
    assert!(safe_regex(&format!("{OLD_ALL_CAPS} "), false).is_none());
  }

  #[test]
  fn catastrophic_shapes_are_linear() {
    let t = std::time::Instant::now();
    for p in ["(a+)+$", "(a|a)+b", "(.*)*x"] {
      assert!(!hits(p, &format!("{}!", "a".repeat(250))));
    }
    assert!(t.elapsed().as_millis() < 100);
  }

  #[test]
  fn a_long_or_big_pattern_matches_nothing_and_a_regex_reads_the_head() {
    // over 200 characters: refused, so the | and . in it are no regex and no text
    let long = format!("a.c|{}", "b".repeat(220));
    assert!(!hits(&long, "abc") && !hits(&long, "a.c") && !hits(&long, &format!("a.c|{}", "b".repeat(220))));
    // a repeat too big for the engine is refused, never panics
    assert!(!hits("x{9999}{9999}", "x{9999}{9999}"));
    // a regex reads the first SCAN characters
    assert!(!hits("needle", &format!("{}needle", "x".repeat(SCAN + 40))));
    assert!(hits("needle", &format!("needle{}", "x".repeat(SCAN + 40))));
    assert!(hits("needle$", &format!("{}needle", "x ".repeat(247))));
  }
}
