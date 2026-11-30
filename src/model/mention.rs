// who counts as "you" and which lines mention you (ext mentions.js isMention): the sender is not
// you, a reply to your line, or `name` as a whole word (an `@` joins nothing, so `@name` counts), case-insensitive.
// names are your heatsync name plus the twitch / kick / youtube names linked to it
use super::hsorigin::bare;
use super::seen::Seen;
use crate::model::message::Message;

// shared chat: how many source ids of lines already taken in are kept (a session's lines come back this soon)
const HEARD: usize = 400;

pub struct Mentions {
  // lowercase, unique, 2 to 64 code points, any script; a space or symbol inside is kept (the name is matched as a phrase)
  names: Vec<Box<str>>,
  // source ids of shared-chat lines already taken in
  heard: Seen,
  // source ids a copy of which actually alerted (an unmuted room's): a muted room's copy never uses one up
  pinged: Seen,
}

impl Default for Mentions {
  fn default() -> Self {
    Mentions { names: Vec::new(), heard: Seen::capped(HEARD), pinged: Seen::capped(HEARD) }
  }
}

// a character that joins a name into a longer word: a letter, digit, mark or underscore in any script. han,
// hiragana and katakana have no spaces, so they never join (a name inside a run of cjk is a hit). the rule
// as data: `mention-match.vectors.json`, the site's `shared/mention-match.vectors.json` byte for byte. the
// code points come from `mention_joins.rs`, read off the site's own matcher (`char::is_alphanumeric` and
// js `\p{L}\p{N}\p{M}` disagree on thai tone marks, viramas and circled letters)
fn joins(c: char) -> bool {
  let c = c as u32;
  super::mention_joins::JOINS
    .binary_search_by(|&(lo, hi)| {
      if hi < c {
        std::cmp::Ordering::Less
      } else if lo > c {
        std::cmp::Ordering::Greater
      } else {
        std::cmp::Ordering::Equal
      }
    })
    .is_ok()
}

// `name` as a whole word of `text` (both already lowercased): every hit is walked, so a mid-word one never hides a later standalone one
fn whole_word(text: &str, name: &str) -> bool {
  let Some(first) = name.chars().next() else { return false };
  let mut from = 0;
  while let Some(i) = text[from..].find(name).map(|i| i + from) {
    let (before, after) = (text[..i].chars().next_back(), text[i + name.len()..].chars().next());
    if !before.is_some_and(joins) && !after.is_some_and(joins) {
      return true;
    }
    from = i + first.len_utf8();
  }
  false
}

impl Mentions {
  pub fn set<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
    self.names.clear();
    for n in names {
      let n = bare(n.trim()).to_lowercase();
      if (2..=64).contains(&n.chars().count()) && !self.names.iter().any(|x| **x == *n) {
        self.names.push(n.into());
      }
    }
  }

  // twitch shared chat sends one line to every room in the session, each copy under the same source id.
  // true when a copy of this line was taken in before (from another room): it pings and lands once
  pub fn again(&mut self, m: &Message) -> bool {
    m.x.as_ref().is_some_and(|x| !x.source.is_empty() && !self.heard.first(&x.source))
  }

  // true when an unmuted room's copy of this shared-chat line already alerted. an unmuted copy marks the
  // id; a muted one only looks, so the other room's copy still gets its ping
  pub fn pinged(&mut self, m: &Message, muted: bool) -> bool {
    let Some(x) = m.x.as_ref().filter(|x| !x.source.is_empty()) else { return false };
    if muted { self.pinged.seen(&x.source) } else { !self.pinged.first(&x.source) }
  }

  pub fn is_me(&self, who: &str) -> bool {
    let who = bare(who);
    !who.is_empty() && self.names.iter().any(|n| n.eq_ignore_ascii_case(who))
  }

  // a line said by you, under any of your linked names
  pub fn mine(&self, m: &Message) -> bool {
    self.is_me(&m.login) || self.is_me(&m.nick)
  }

  pub fn hit(&self, m: &Message) -> bool {
    if self.names.is_empty() || !m.kind.said() {
      return false;
    }
    // your own lines never ping you
    if self.mine(m) {
      return false;
    }
    if m.reply_to.as_deref().is_some_and(|r| self.is_me(r)) {
      return true;
    }
    let body = m.body.to_lowercase();
    self.names.iter().any(|n| whole_word(&body, n))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::Platform;

  fn line(login: &str, body: &str) -> Message {
    let mut m = Message::system(1, Platform::Twitch, "x");
    m.kind = crate::model::message::Kind::Chat;
    m.login = login.into();
    m.nick = login.into();
    m.body = body.into();
    m
  }

  fn me() -> Mentions {
    let mut m = Mentions::default();
    m.set(["Mellen", "mellen9999", "mellen"]);
    m
  }

  #[test]
  fn names_are_cleaned() {
    assert_eq!(me().names.len(), 2);
    let mut m = Mentions::default();
    m.set(["", "w", "太", "x".repeat(65).as_str()]);
    assert!(m.names.is_empty());
    m.set(["ab", "太郎", "x".repeat(64).as_str(), "john smith", "c++", "a-b"]);
    assert_eq!(m.names.len(), 6, "two code points to 64, any script, spaces and symbols kept");
  }

  #[test]
  fn a_one_character_name_pings_nothing() {
    let mut m = Mentions::default();
    m.set(["w", "a", "太"]);
    assert!(!m.hit(&line("bob", "W is this a bug 太郎")) && !m.hit(&line("bob", "@w")));
  }

  #[test]
  fn an_at_name_needs_the_same_boundary_as_a_bare_one() {
    let m = me();
    for t in ["@mellen,", "@mellen:", "(@mellen)", "hi @mellen", "@mellen"] {
      assert!(m.hit(&line("bob", t)), "{t}");
    }
    for t in ["@mellenfoo", "@mellen_9", "@mellen9", "@mellené"] {
      assert!(!m.hit(&line("bob", t)), "{t}");
    }
  }

  #[test]
  fn a_name_with_a_space_or_a_symbol_pings_as_a_phrase() {
    let mut m = Mentions::default();
    m.set(["John Smith", "C++", "🔥fire"]);
    assert!(m.hit(&line("bob", "hey john smith!")) && m.hit(&line("bob", "i like c++, you?")));
    assert!(m.hit(&line("bob", "x 🔥fire x")));
    assert!(!m.hit(&line("bob", "john smithy")) && !m.hit(&line("bob", "john  smith")));
    assert!(!m.hit(&line("bob", "abc++")), "a letter before joins");
  }

  #[test]
  fn whole_words_and_at_signs() {
    let m = me();
    assert!(m.hit(&line("bob", "hey MELLEN how are you")));
    assert!(m.hit(&line("bob", "mellen, hi")));
    assert!(m.hit(&line("bob", "@Mellen9999")));
    assert!(!m.hit(&line("bob", "@mellenfan lol")));
    // a bare name inside a longer word is not you
    assert!(!m.hit(&line("bob", "mellens cat")));
    assert!(!m.hit(&line("bob", "nomellen")));
    assert!(!m.hit(&line("bob", "mellen_x")));
    assert!(m.hit(&line("bob", "(mellen)")));
    assert!(!m.hit(&line("bob", "hello world")));
  }

  #[test]
  fn not_yourself_not_system_replies_count() {
    let m = me();
    assert!(!m.hit(&line("mellen9999", "@mellen test")));
    assert!(!m.hit(&Message::system(1, Platform::Twitch, "mellen was timed out")));
    let mut r = line("bob", "yeah agreed");
    assert!(!m.hit(&r));
    r.reply_to = Some("Mellen".into());
    assert!(m.hit(&r));
    r.reply_to = Some("someoneelse".into());
    assert!(!m.hit(&r));
    // no names yet (logged out): nothing pings
    assert!(!Mentions::default().hit(&line("bob", "@mellen")));
  }

  #[test]
  fn a_youtube_handle_is_you_with_or_without_the_at() {
    let mut m = Mentions::default();
    m.set(["@YtGuy", "mellen"]);
    assert!(m.is_me("@ytguy") && m.is_me("YTGUY") && m.is_me("@MELLEN"));
    assert!(!m.is_me("@") && !m.is_me("") && !m.is_me("@@ytguy") && !m.is_me("@bob"));
    let mut yt = line("@YtGuy", "@ytguy hi");
    yt.platform = Platform::Youtube;
    assert!(m.mine(&yt) && !m.hit(&yt), "your own youtube line never pings you");
    let mut r = line("bob", "yeah");
    r.reply_to = Some("@ytguy".into());
    assert!(m.hit(&r), "a reply to @you is a reply to you");
  }

  // the one rule as data: the site's shared/mention-match.vectors.json byte for byte (scripts/sync-emote-vectors.sh)
  const VECTORS: &str = include_str!("mention-match.vectors.json");

  #[test]
  fn the_vendored_vectors_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, VECTORS.as_bytes());
    let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, include_str!("mention-match.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }

  #[test]
  fn every_line_is_judged_as_the_vectors_say() {
    let v: serde_json::Value = serde_json::from_str(VECTORS).expect("the vector file is json");
    let cases = v["cases"].as_array().expect("cases");
    assert!(cases.len() >= 40);
    for c in cases {
      let o = c.as_object().expect("a case is an object");
      assert!(
        o.keys().all(|k| ["text", "needle", "expected", "note"].contains(&k.as_str())),
        "a field this runner does not know"
      );
      let (text, needle) = (c["text"].as_str().unwrap().to_lowercase(), c["needle"].as_str().unwrap().to_lowercase());
      assert_eq!(whole_word(&text, &needle), c["expected"].as_bool().unwrap(), "{}", c["note"]);
    }
  }

  #[test]
  fn a_name_in_any_script_pings_as_a_whole_word() {
    let mut m = Mentions::default();
    m.set(["Кир"]);
    assert!(m.hit(&line("bob", "привет КИР")) && m.hit(&line("bob", "@кир")));
    assert!(!m.hit(&line("bob", "кирилл")));
  }

  // the engines disagree about marks unless the table is the site's: a thai tone mark, a virama and a
  // variation selector all join a word in js, none of them is `is_alphanumeric` here
  #[test]
  fn marks_join_the_way_the_site_says() {
    for (text, name, hit) in [
      ("สวัสดี ก\u{E48}า", "ก\u{E48}", false),
      ("\u{E01}\u{E48}", "\u{E01}", false),
      ("नमस्ते राम\u{94D}", "राम", false),
      ("राम\u{94D}", "राम", false),
      ("x\u{180B}cat", "cat", false),
      ("cat\u{E0100}", "cat", false),
      ("cat Ⓐ", "cat", true),
      ("Ⓐcat", "cat", true),
      ("cat\u{3006}", "cat", true),
    ] {
      assert_eq!(whole_word(text, name), hit, "{text:?} / {name:?}");
    }
    let mut m = Mentions::default();
    m.set(["ก\u{E48}า"]);
    assert!(m.hit(&line("bob", "hi ก\u{E48}า!")), "a thai name with a tone mark is kept");
  }

  #[test]
  fn a_long_line_against_many_names_is_fast_and_never_splits_a_char() {
    let mut m = Mentions::default();
    let names: Vec<String> = (0..50).map(|i| format!("кир{i}ß")).collect();
    m.set(names.iter().map(String::as_str));
    let body = "кир1ßx 😀кир2 ".repeat(40) + &"aé́".repeat(40);
    assert!(body.chars().count() >= 500);
    let t = std::time::Instant::now();
    assert!(!m.hit(&line("bob", &body)));
    assert!(m.hit(&line("bob", &(body + " КИР7ß"))));
    assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
  }

  #[test]
  fn non_ascii_text_is_safe() {
    let m = me();
    assert!(m.hit(&line("bob", "こんにちは mellen です")));
    assert!(!m.hit(&line("bob", "日本語だけ")));
    assert!(m.hit(&line("bob", "é@mellen")));
  }
}
