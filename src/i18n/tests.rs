use super::*;
use std::collections::BTreeSet;

fn holes(s: &str) -> BTreeSet<String> {
  let mut out = BTreeSet::new();
  let mut rest = s;
  while let Some(i) = rest.find('{') {
    let Some(j) = rest[i..].find('}') else { break };
    out.insert(rest[i + 1..i + j].to_owned());
    rest = &rest[i + j + 1..];
  }
  out
}

// a key's plural base: `x.y.other` → `x.y`
fn base(key: &str) -> Option<&str> {
  ["zero", "one", "two", "few", "many", "other"].iter().find_map(|f| key.strip_suffix(&format!(".{f}")))
}

#[test]
fn english_has_text_for_every_key() {
  let en = keys(lang::EN);
  assert!(en.len() > 500, "english looks empty: {}", en.len());
  for k in en {
    let v = raw(lang::EN, k).unwrap();
    assert!(!v.is_empty() && v != k, "{k}");
  }
}

#[test]
fn every_language_has_every_key() {
  let en: BTreeSet<&str> = keys(lang::EN).into_iter().collect();
  for (i, code) in lang::CODES.iter().enumerate() {
    let have: BTreeSet<&str> = keys(i).into_iter().collect();
    let missing: Vec<_> = en.iter().filter(|k| base(k).is_none() && !have.contains(*k)).take(5).collect();
    assert!(missing.is_empty(), "{code} lacks {missing:?} ({} in all)", en.difference(&have).count());
    let extra: Vec<_> = have.iter().filter(|k| !en.contains(*k) && base(k).is_none()).take(5).collect();
    assert!(extra.is_empty(), "{code} has keys english lacks: {extra:?}");
  }
}

#[test]
fn every_language_has_the_plural_forms_it_counts_by() {
  let bases: BTreeSet<&str> = keys(lang::EN).into_iter().filter_map(base).collect();
  assert!(!bases.is_empty());
  for (i, code) in lang::CODES.iter().enumerate() {
    for b in &bases {
      for form in lang::forms(i) {
        // `other` is the fallback every form may lean on; the rest must be written
        let k = format!("{b}.{form}");
        assert!(raw(i, &k).is_some_and(|v| !v.is_empty()), "{code} lacks {k}");
      }
    }
  }
}

#[test]
fn placeholders_survive_translation() {
  for k in keys(lang::EN) {
    let want = holes(raw(lang::EN, k).unwrap());
    for (i, code) in lang::CODES.iter().enumerate() {
      let Some(v) = raw(i, k) else { continue };
      let got = holes(v);
      // a plural form may drop `{n}` ("one" written as a word), never add or rename holes
      let ok = if base(k).is_some() { got.is_subset(&want) } else { got == want };
      assert!(ok, "{code} {k}: {got:?} vs english {want:?}");
    }
  }
}

// a line that carries its own gap (a label glued to the name after it, a padded button) keeps the gap in
// every language, and a line with none grows none: a stray one is a word lifted from another sentence.
// a full-width mark (zh `：`) carries the trailing gap in its own glyph
#[test]
fn a_translation_keeps_the_edge_gaps_of_its_english() {
  let wide = |c: char| ('\u{ff01}'..='\u{ff5e}').contains(&c);
  for k in keys(lang::EN) {
    let en = raw(lang::EN, k).unwrap();
    let (lead, trail) = (en.starts_with(char::is_whitespace), en.ends_with(char::is_whitespace));
    for (i, code) in lang::CODES.iter().enumerate() {
      let Some(v) = raw(i, k) else { continue };
      assert_eq!(v.starts_with(char::is_whitespace), lead, "{code} {k}: {v:?} vs english {en:?}");
      let got = v.ends_with(char::is_whitespace);
      assert!(got == trail || (trail && v.ends_with(wide)), "{code} {k}: {v:?} vs english {en:?}");
    }
  }
}

// "on" beside "off" is a state. in 17 languages it was the "on" of "on twitch.tv" (a preposition with a gap or
// a colon after it), so a lit switch read "sur", "en", "على". a state word ends in a letter or its own full stop
#[test]
fn the_on_of_a_switch_is_a_state_word_in_every_language() {
  for k in ["chat2.pings.bell_on", "mod.rule.state_on", "settings.lists.on", "settings.tour.on"] {
    for (i, code) in lang::CODES.iter().enumerate() {
      let v = raw(i, k).unwrap();
      assert!(v.ends_with(|c: char| c.is_alphanumeric() || c == '.'), "{code} {k}: {v:?}");
      let off = raw(i, &k.replace("_on", "_off").replace(".on", ".off")).unwrap();
      assert_ne!(v, off, "{code} {k}");
    }
  }
}

#[test]
fn translations_are_never_empty_or_the_raw_key() {
  for (i, code) in lang::CODES.iter().enumerate() {
    for k in keys(i) {
      let v = raw(i, k).unwrap();
      assert!(!v.trim().is_empty() && v != k, "{code} {k}");
    }
  }
}

// a line that is the english one, letter for letter, in all twelve languages that do not share its alphabet was never
// translated: a reader of arabic or japanese met english in the subscribe key's help, in "nothing here to press", in the
// example the rules box shows. only a name a person types or reads as a name may stay: the report buttons' legal names,
// the held-by-automod tag, the gif and nsfw tags, a theme code, the bits count. a line with no word of three letters
// outside {holes} has nothing to translate
#[test]
fn a_line_is_never_english_in_every_far_script_language() {
  const LEAVE: [&str; 8] = [
    "app.engage.report_csam",
    "app.engage.report_ncii",
    "chat1.held.automod",
    "chat2.post.tag_gif",
    "misc.content.nsfw",
    "settings.theme_code.none",
    "settings.theme_code.usage",
    "ui.chat.bits",
  ];
  let far: Vec<usize> = ["ar", "he", "hi", "ja", "ko", "th", "zh_CN", "zh_TW", "ru", "uk", "bg", "el"]
    .iter()
    .map(|c| lang::index(c).unwrap())
    .collect();
  let has_a_word = |s: &str| {
    let (mut depth, mut run) = (0, 0);
    s.chars().any(|c| {
      match c {
        '{' => depth += 1,
        '}' => depth -= 1,
        _ if depth == 0 => run = if c.is_ascii_alphabetic() { run + 1 } else { 0 },
        _ => {}
      }
      run >= 3
    })
  };
  let mut still_english = Vec::new();
  for k in keys(lang::EN) {
    let en = raw(lang::EN, k).unwrap();
    if LEAVE.contains(&k) || !has_a_word(en) {
      continue;
    }
    if far.iter().all(|&i| raw(i, k) == Some(en)) {
      still_english.push(k);
    }
  }
  assert!(still_english.is_empty(), "english in every far-script language: {still_english:?}");
}

// a settings title that names one platform (import "twitch" follows, "twitch" events) says something false on a
// kick or youtube row: the english names none, and no language adds one
#[test]
fn a_title_that_covers_every_platform_names_none() {
  for k in ["settings.import.title", "settings.section.stream_events"] {
    for (i, code) in lang::CODES.iter().enumerate() {
      let v = raw(i, k).unwrap();
      assert!(!v.to_lowercase().contains("twitch"), "{code} {k}: {v}");
    }
  }
}

// the thread hint drops its middle group at a narrow width (Text::elide_keys keeps the first and the last):
// the way back is the last group in every language, so it is never the one dropped
#[test]
fn the_thread_hint_ends_with_the_way_back_in_every_language() {
  for (i, code) in lang::CODES.iter().enumerate() {
    let Some(v) = raw(i, "app.input.thread") else { continue };
    let groups: Vec<&str> = v.split(" \u{b7} ").collect();
    assert!(groups.len() == 3 && groups[2].contains("esc"), "{code}: {v}");
  }
}

// the empty message box's words, the same in the extension, the terminal app and the site (their tests pin the same
// lines): change one here and the others follow, or this fails and says which
#[test]
fn the_empty_box_says_the_words_every_app_says() {
  let want = [
    ("app.input.lead", "type to chat"),
    ("app.input.lead_as", "{lead} as {name}"),
    ("app.hint.login", "ctrl-l log in"),
    ("app.input.mentions", "enter or click opens its channel"),
    ("app.input.whisper", "/w user msg \u{b7} /dm user msg"),
    ("app.input.whisper_to", "type to {to} \u{b7} /w user msg \u{b7} /dm user msg"),
    ("app.feed.hint_post", "post to heatsync..."),
    ("app.input.send_to", "send to {name}"),
    ("app.input.send_to_many", "send to {n}: {list}"),
    ("app.input.reply_in", "reply to @{user} in {chan}"),
    ("chat1.lock.banned", "you are banned from this channel"),
    ("chat1.lock.timeout_left", "you are timed out \u{b7} {left} left"),
    ("chat1.lock.followers", "followers-only mode \u{2014} follow the channel to chat"),
    ("chat1.lock.subs", "subscribers-only \u{2014} sub to chat here"),
    ("chat1.lock.emote", "emote-only mode \u{2014} message must be all emotes"),
  ];
  for (k, en) in want {
    assert_eq!(raw(lang::EN, k), Some(en), "{k}");
  }
}

fn sources(dir: &std::path::Path, out: &mut Vec<String>) {
  for e in std::fs::read_dir(dir).unwrap().flatten() {
    let p = e.path();
    if p.is_dir() {
      if p.file_name().is_some_and(|n| n == "i18n") {
        continue;
      }
      sources(&p, out);
    } else if p.extension().is_some_and(|x| x == "rs") {
      out.push(std::fs::read_to_string(&p).unwrap());
    }
  }
}

// every key the code asks for by literal exists in english, so nothing can draw as a raw key
#[test]
fn every_key_in_the_code_has_english_text() {
  let re = regex::Regex::new(r#"\b(?:t|f|tn)\(\s*"([a-z0-9_]+(?:\.[a-z0-9_]+)+)""#).unwrap();
  let mut files = Vec::new();
  sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
  let mut seen = 0;
  let mut bad = Vec::new();
  for src in &files {
    for c in re.captures_iter(src) {
      seen += 1;
      let k = &c[1];
      if lookup_in(lang::EN, k).is_none() && lookup_in(lang::EN, &format!("{k}.other")).is_none() {
        bad.push(k.to_owned());
      }
    }
  }
  assert!(seen > 300, "the scan found only {seen} keys");
  assert!(bad.is_empty(), "keys with no english text: {bad:?}");
}

// every hole of an english line is one its caller fills: a `{name}` the call does not pass would draw raw. the
// translations are held to english's holes above, so this is the one place a call and its line meet
#[test]
fn every_hole_of_a_line_is_filled_by_the_call_that_asks_for_it() {
  let call = regex::Regex::new(r#"(?s)\bf\(\s*"([a-z0-9_]+(?:\.[a-z0-9_]+)+)"\s*,\s*&\[(.*?)\]\s*\)"#).unwrap();
  let arg = regex::Regex::new(r#"\(\s*"([a-z0-9_]+)"\s*,"#).unwrap();
  let mut files = Vec::new();
  sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
  let (mut seen, mut bad) = (0, Vec::new());
  for src in &files {
    for c in call.captures_iter(src) {
      let Some(text) = lookup_in(lang::EN, &c[1]) else { continue };
      seen += 1;
      let passed: BTreeSet<String> = arg.captures_iter(&c[2]).map(|a| a[1].to_owned()).collect();
      let missing: Vec<_> = holes(text).difference(&passed).cloned().collect();
      if !missing.is_empty() {
        bad.push(format!("{}: never filled {missing:?}", &c[1]));
      }
    }
  }
  assert!(seen > 40, "the scan found only {seen} calls");
  assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn the_setting_beats_the_os_language() {
  let (de, fr) = (lang::index("de").unwrap(), lang::index("fr").unwrap());
  // 0 = auto follows the os into a reviewed language only, any other value is its own language whatever the os says
  assert_eq!(resolve(0, lang::EN), lang::EN);
  assert_eq!(resolve(lang::index("ja").unwrap() + 1, fr), lang::index("ja").unwrap());
  assert_eq!(resolve(de + 1, fr), de);
  assert_eq!(crate::model::settings::Language::ALL.len(), lang::CODES.len() + 1);
  for (i, c) in lang::CODES.iter().enumerate() {
    assert_eq!(crate::model::settings::Language::CHOICE.names[i + 1], c.to_lowercase());
  }
}

// what broke for a person: a computer set to german showed the app in a german nobody had read. auto now lands on
// english unless the computer's language was reviewed; a picked language still always wins
#[test]
fn auto_follows_the_computer_only_into_a_reviewed_language() {
  let (de, fr, ja) = (lang::index("de").unwrap(), lang::index("fr").unwrap(), lang::index("ja").unwrap());
  assert_eq!(lang::REVIEWED, ["en"]);
  // an unreviewed computer language shows english on auto
  assert_eq!(resolve(0, de), lang::EN);
  assert_eq!(resolve(0, ja), lang::EN);
  assert_eq!(resolve(0, lang::EN), lang::EN);
  // a picked language is that language, reviewed or not, whatever the computer says
  assert_eq!(resolve(de + 1, fr), de);
  assert_eq!(resolve(ja + 1, lang::EN), ja);
  // a language added to the reviewed list is followed again; the others still are not
  assert_eq!(lang::auto_in(de, &["en", "de"]), de);
  assert_eq!(lang::auto_in(fr, &["en", "de"]), lang::EN);
  assert_eq!(lang::auto_in(lang::EN, &["de"]), lang::EN);
  // the computer's own tag still maps to its nearest language: only the pick is held back
  assert_eq!(lang::map_tag("de_AT.UTF-8"), Some(de));
  assert_eq!(lang::auto(lang::map_tag("de_AT.UTF-8").unwrap()), lang::EN);
}

#[test]
fn a_missing_key_falls_back_to_english_and_an_unknown_one_to_nothing() {
  assert_eq!(lookup_in(lang::index("de").unwrap(), "no.such.key"), None);
  assert_eq!(f_in("x {a} y", &[("a", "1")]), "x 1 y");
}

fn f_in(text: &str, args: &[(&str, &str)]) -> String {
  fill(text, args)
}

// a newcomer who has not logged in is told what that means and what to do, in plain words (not "read-only")
#[test]
fn the_signed_out_notice_says_what_to_do_and_the_login_chooser_says_what_it_gives() {
  let en = lang::EN;
  let ro = raw(en, "net1.irc.connected_ro").unwrap();
  assert!(ro.contains("log in to send") && !ro.contains("read-only"), "{ro}");
  let gives = raw(en, "app.pop.log_in_gives").unwrap();
  assert!(gives.contains("emotes") && gives.contains("settings") && gives.contains("send"), "{gives}");
  for (i, code) in lang::CODES.iter().enumerate() {
    for k in ["net1.irc.connected_ro", "app.pop.log_in_gives"] {
      assert!(raw(i, k).is_some_and(|v| !v.is_empty()), "{code} {k}");
    }
  }
}

// the language in use is one test's own: a test that picks another (the input storm walks the settings, language
// row included) must not turn the words another test reads into that language
#[test]
fn a_language_picked_in_one_test_is_not_heard_by_another() {
  set(lang::index("ar").unwrap());
  let elsewhere = std::thread::spawn(current).join().unwrap();
  set(lang::EN);
  assert_eq!(elsewhere, lang::EN);
}
