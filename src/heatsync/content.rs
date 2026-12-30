// what sensitive pictures show (ext Filters › Content, viewer_show_*): one rule for feed media and
// heatsync emotes. five switches, all off by default. the net threads parse emotes, so the switches
// live here as one atomic the app keeps in step with its settings
use std::sync::atomic::{AtomicU8, Ordering};

use serde_json::Value;

use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat {
  Sexual,
  Violence,
  Weapons,
  Drugs,
  Hate,
}

impl Cat {
  // what the hidden box says (ext HS_MEDIA_SETTING labels)
  pub fn label(self) -> &'static str {
    match self {
      Cat::Sexual => t("misc.content.nsfw"),
      Cat::Violence => t("misc.content.violence"),
      Cat::Weapons => t("misc.content.weapons"),
      Cat::Drugs => t("misc.content.drugs"),
      Cat::Hate => t("misc.content.hate"),
    }
  }

  // the server's names: media moderation (nsfw violence weapons drugs hate) and emote cw_cats
  // (sexual gore weapon drug hate)
  pub fn of(name: &str) -> Option<Cat> {
    Some(match name {
      "nsfw" | "sexual" => Cat::Sexual,
      "violence" | "gore" => Cat::Violence,
      "weapons" | "weapon" => Cat::Weapons,
      "drugs" | "drug" => Cat::Drugs,
      "hate" => Cat::Hate,
      _ => return None,
    })
  }

  pub fn bit(self) -> u8 {
    1 << self as u8
  }

  // the word a hidden emote's stub carries: the server's name for the category (cw_cats), lowercase
  pub fn word(self) -> &'static str {
    match self {
      Cat::Sexual => "sexual",
      Cat::Violence => "gore",
      Cat::Weapons => "weapons",
      Cat::Drugs => "drugs",
      Cat::Hate => "hate",
    }
  }
}

const CATS: [Cat; 5] = [Cat::Sexual, Cat::Violence, Cat::Drugs, Cat::Hate, Cat::Weapons];

#[cfg(not(test))]
static SHOWN: AtomicU8 = AtomicU8::new(0);
// each test runs on its own thread: its own switches, so parallel tests never see each other's
#[cfg(test)]
thread_local!(static SHOWN: AtomicU8 = const { AtomicU8::new(0) });

fn mask() -> u8 {
  #[cfg(not(test))]
  return SHOWN.load(Ordering::Relaxed);
  #[cfg(test)]
  SHOWN.with(|s| s.load(Ordering::Relaxed))
}

// the app's switches, after a load or a flip
pub fn set_shown(on: impl IntoIterator<Item = (Cat, bool)>) {
  let m = on.into_iter().filter(|x| x.1).fold(0, |m, (c, _)| m | c.bit());
  #[cfg(not(test))]
  SHOWN.store(m, Ordering::Relaxed);
  #[cfg(test)]
  SHOWN.with(|s| s.store(m, Ordering::Relaxed));
}

pub fn shown(c: Cat) -> bool {
  mask() & c.bit() != 0
}

// the switches that are on, as bits: what a fetch cut for them was cut for
pub fn shown_mask() -> u8 {
  mask()
}

// a flagged emote's categories as bits (`Cat::bit`), plus ALWAYS for what nobody opts in to. 0 = clean
pub type Cw = u8;
// csam, self_harm, scam, spam (no switch covers them) and any name we do not know: the server drops the first four
// everywhere it can; one that reaches us anyway never shows
pub const ALWAYS: Cw = 1 << 7;
// heatsync has not said what is flagged in this set yet (or could not): held like any flagged emote until it does.
// no switch is this bit, so every viewer's choices hide it; the flags that arrive take it off (`Emotes::stamp`)
pub const UNREAD: Cw = 1 << 6;

// one category name as its bit. only the five a switch covers have one; csam, self_harm, scam, spam and a name we
// don't know never show (ext cwHiddenCat, the site's ownCwHiddenCat: a category no switch covers stays hidden),
// so a category the server adds later is held until this app knows it
pub fn cw_of(name: &str) -> Cw {
  Cat::of(name).map_or(ALWAYS, Cat::bit)
}

// what a row says about itself: `nsfw` (7tv's own flag, or the scanner's sexual), `cw_cats` (the scanner's
// categories) and a `cw` stub's one category
pub fn cw_mask(e: &Value) -> Cw {
  let nsfw = if e.get("nsfw").and_then(Value::as_bool) == Some(true) { Cat::Sexual.bit() } else { 0 };
  let cats = e.get("cw_cats").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
  let stub = e.get("cw").and_then(Value::as_str).into_iter();
  cats.chain(stub).fold(nsfw, |m, c| m | cw_of(c))
}

// flagged with something the viewer has not switched on
pub fn cw_hidden(m: Cw) -> bool {
  m & ALWAYS != 0 || m & !mask() != 0
}

// what the stub of a hidden emote says: the first category it is flagged with that the viewer has not switched on;
// a flag no switch covers (`ALWAYS`) says `hidden`. None while heatsync has not said (`UNREAD`: that is loading, a
// plain word) and for what nothing hides
pub fn stub_word(cw: Cw) -> Option<&'static str> {
  if cw & UNREAD != 0 || !cw_hidden(cw) {
    return None;
  }
  let own = CATS.iter().find(|c| cw & c.bit() != 0 && !shown(**c)).map(|c| c.word());
  own.or(Some("hidden"))
}

// the account keeps each category twice: the emote half (`show_<x>_emotes`, users) and the picture half (`allow_*`,
// user_settings). one preference: it is on only when both halves say yes (the server's foldAllow, the site's
// foldToCategories), and a half not heard from yet says no
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
  Emotes,
  Media,
}

#[derive(Default)]
pub struct Halves([[Option<bool>; 2]; 5]);

impl Halves {
  // a word from the account (the read at login, or a push of what changed): each category it named, folded
  pub fn hear(&mut self, said: &[(Cat, Half, bool)]) -> Vec<(Cat, bool)> {
    let mut out: Vec<(Cat, bool)> = Vec::new();
    for &(c, h, on) in said {
      self.0[c as usize][h as usize] = Some(on);
      if !out.iter().any(|o| o.0 == c) {
        out.push((c, false));
      }
    }
    for o in &mut out {
      o.1 = self.0[o.0 as usize] == [Some(true); 2];
    }
    out
  }
}

// a feed picture the viewer has not asked to see: what the box says, and whether `show` can lift it.
// csam never shows; a category we don't know is held too (ext hsHeldMediaCat: held unless switched on)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
  pub label: Box<str>,
  pub can_show: bool,
}

pub fn held<'a>(cats: impl IntoIterator<Item = &'a str>) -> Option<Hold> {
  let mut first = None;
  for c in cats {
    // a scan that has not answered (or failed and is being retried) is unknown, and unknown is not clean: held
    // from every viewer, and the server opens it for nobody, so there is no show
    if c == "scan_pending" || c == "scan_failed" {
      return Some(Hold { label: t("chat2.post.checking").into(), can_show: false });
    }
    if c == "csam" {
      return Some(Hold { label: t("misc.content.blocked").into(), can_show: false });
    }
    if first.is_none() && Cat::of(c).is_none_or(|k| !shown(k)) {
      let label: &str = match Cat::of(c) {
        Some(k) => k.label(),
        None => c,
      };
      first = Some(Hold { label: crate::util::strip(label).take(32).collect(), can_show: true });
    }
  }
  first
}

// an emote the viewer hides: flagged (`nsfw`, a `cw_cats` category, a `cw` stub) with that category switched off,
// or with one nobody opts in to
pub fn emote_hidden(e: &Value) -> bool {
  cw_hidden(cw_mask(e))
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn the_switches_decide() {
    set_shown([]);
    assert_eq!(held(["violence"]), Some(Hold { label: "violence".into(), can_show: true }));
    assert_eq!(held(["sexual"]).map(|h| h.label), Some("nsfw".into()));
    assert_eq!(held(["csam", "violence"]).map(|h| h.can_show), Some(false));
    assert_eq!(held(["mystery"]).map(|h| h.label), Some("mystery".into()), "unknown: held");
    assert_eq!(held([]), None);
    assert!(emote_hidden(&json!({"nsfw": true})));
    assert!(emote_hidden(&json!({"cw_cats": ["weapon"]})));
    assert!(emote_hidden(&json!({"cw_cats": ["mystery"]})), "unknown: hidden");
    assert!(!emote_hidden(&json!({})));
    set_shown([(Cat::Violence, true), (Cat::Sexual, true)]);
    assert_eq!(held(["gore"]), None);
    assert_eq!(held(["violence", "drugs"]).map(|h| h.label), Some("drugs".into()), "the first held one names it");
    assert_eq!(held(["csam"]).map(|h| h.can_show), Some(false), "csam never shows");
    assert!(!emote_hidden(&json!({"nsfw": true, "cw_cats": ["gore"]})));
    assert!(emote_hidden(&json!({"cw_cats": ["sexual", "hate"]})));
  }

  // what nobody opts in to never shows, whatever the switches; a `cw` stub names its category like `cw_cats` does
  #[test]
  fn flags_fold_to_bits_and_what_nobody_opts_in_to_never_shows() {
    assert_eq!(cw_mask(&json!({"nsfw": true, "cw_cats": ["drugs", "drug"]})), Cat::Sexual.bit() | Cat::Drugs.bit());
    assert_eq!(cw_mask(&json!({"cw": "gore"})), Cat::Violence.bit());
    assert_eq!(cw_mask(&json!({"cw_cats": [7, null], "nsfw": "yes"})), 0, "junk: nothing");
    assert_eq!(cw_mask(&json!({"cw_cats": ["mystery"]})), ALWAYS, "a name we don't know never shows");
    for never in ["csam", "self_harm", "scam", "spam"] {
      assert_eq!(cw_of(never), ALWAYS);
    }
    let all = [Cat::Sexual, Cat::Violence, Cat::Weapons, Cat::Drugs, Cat::Hate];
    set_shown(all.map(|c| (c, true)));
    assert!(!emote_hidden(&json!({"nsfw": true, "cw_cats": ["gore", "weapons", "drugs", "hate"]})));
    assert!(emote_hidden(&json!({"cw_cats": ["self_harm"]})), "never shown, every switch on");
    assert!(cw_hidden(ALWAYS) && !cw_hidden(0));
    assert!(cw_hidden(UNREAD), "held until heatsync has said what is flagged, whatever the switches");
    assert_eq!(shown_mask(), all.iter().fold(0, |m, c| m | c.bit()));
    set_shown([]);
  }

  // one preference stored twice: on only when both halves say yes, a half pushed alone folds with the other as last
  // heard, and a half never heard says no (the server's foldAllow)
  #[test]
  fn a_category_is_on_only_when_both_halves_are() {
    use Half::{Emotes, Media};
    let mut h = Halves::default();
    assert_eq!(h.hear(&[(Cat::Sexual, Emotes, true)]), [(Cat::Sexual, false)], "the picture half not heard yet");
    assert_eq!(h.hear(&[(Cat::Sexual, Media, true)]), [(Cat::Sexual, true)]);
    assert_eq!(h.hear(&[(Cat::Drugs, Media, true), (Cat::Drugs, Emotes, true)]), [(Cat::Drugs, true)], "once each");
    assert_eq!(h.hear(&[(Cat::Sexual, Emotes, false)]), [(Cat::Sexual, false)]);
    assert_eq!(
      h.hear(&[(Cat::Sexual, Emotes, true), (Cat::Hate, Emotes, true)]),
      [(Cat::Sexual, true), (Cat::Hate, false)]
    );
    assert!(h.hear(&[]).is_empty(), "a word that names nothing moves nothing");
  }
}
