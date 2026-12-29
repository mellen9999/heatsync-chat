// the ext's small composer commands: /shrug, /tableflip, /unflip add their face to what you say;
// /set <setting> <value> reaches any settings row by its id, command or label
use super::schema::{DEFS, Def};

// `/shrug hi` → `hi ¯\_(ツ)_/¯`; None for anything else
pub fn face(text: &str) -> Option<String> {
  let rest = text.trim_start().strip_prefix('/')?;
  let (word, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
  let face = match word.to_ascii_lowercase().as_str() {
    "shrug" => r"¯\_(ツ)_/¯",
    "tableflip" => "(╯°□°)╯︵ ┻━┻",
    "unflip" => "┬─┬ノ( ゜-゜ノ)",
    _ => return None,
  };
  let arg = arg.trim();
  Some(if arg.is_empty() { face.to_owned() } else { format!("{arg} {face}") })
}

// a /set key: the row's id (`tab_modlog`), its command (`glow`, `/glow`) or its label (`mod log tab`,
// `mod_log_tab`). an id or a command wins over a label: the clock row is labelled `timestamps`, and `timestamps`
// stays the on/off switch it always named
pub fn setting(key: &str) -> Option<&'static Def> {
  let k = key.trim().to_ascii_lowercase().replace(['-', ' '], "_");
  let k = k.trim_start_matches('/');
  DEFS
    .iter()
    .find(|d| d.id == k || d.cmd.is_some_and(|c| c.trim_start_matches('/') == k))
    .or_else(|| DEFS.iter().find(|d| d.label.replace([' ', '-'], "_") == k))
    .or_else(|| super::schema::merged_into(k))
    .or_else(|| by_ext_key(key.trim()))
}

// the extension's own name for a row (`viMode`, `showPlatformBadges`): the first word of its alias text, or any
// word written like a key (camelCase, with an underscore) in it. only when exactly one row names it: the plain
// words the alias text also holds (`clock`, `zebra`) are for searching
fn by_ext_key(key: &str) -> Option<&'static Def> {
  let key = key.to_ascii_lowercase();
  let is_key = |w: &str, first: bool| first || w.contains('_') || w.chars().skip(1).any(|c| c.is_ascii_uppercase());
  let mut hits = DEFS.iter().filter(|d| {
    d.alias.split_whitespace().enumerate().any(|(i, w)| is_key(w, i == 0) && w.to_ascii_lowercase() == key)
  });
  let one = hits.next()?;
  hits.next().is_none().then_some(one)
}

// on / off as people type it (ext /set's words)
pub fn switch(v: &str) -> Option<bool> {
  match v.trim().to_ascii_lowercase().as_str() {
    "on" | "true" | "1" | "yes" | "enable" | "enabled" | "show" => Some(true),
    "off" | "false" | "0" | "no" | "disable" | "disabled" | "hide" => Some(false),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_setting_answers_to_the_extensions_key_name_when_it_is_one_rows() {
    assert_eq!(setting("viMode").map(|d| d.id), Some("vi"));
    assert_eq!(setting("VIMODE").map(|d| d.id), Some("vi"));
    assert_eq!(setting("showPlatformBadges").map(|d| d.id), Some("platform_tags"));
    assert_eq!(setting("hs_readable_names").map(|d| d.id), Some("readable"));
    // plain search words never are keys: `rows` is on one row but is not key-like. `clock` is a row of its own
    assert_eq!(setting("clock").map(|d| d.id), Some("clock"));
    // the clock row's label is `timestamps`, but the word is still the switch's id: only `clock` is the row
    assert_eq!(setting("timestamps").map(|d| d.id), Some("timestamps"));
    assert!(setting("rows").is_none());
    assert!(setting("nosuchkey").is_none());
  }

  #[test]
  fn faces_and_settings_read_like_the_ext() {
    assert_eq!(face("/shrug").as_deref(), Some(r"¯\_(ツ)_/¯"));
    assert_eq!(face("/tableflip  rage ").as_deref(), Some("rage (╯°□°)╯︵ ┻━┻"));
    assert!(face("/shrugs").is_none() && face("shrug").is_none());
    assert_eq!(setting("tab_modlog").map(|d| d.id), Some("tab_modlog"));
    assert_eq!(setting("Mod-Log-Tab").map(|d| d.id), Some("tab_modlog"));
    assert_eq!(setting("/glow").map(|d| d.id), Some("first_glow"));
    assert!(setting("nope").is_none());
    assert_eq!((switch("ON"), switch("hide"), switch("maybe")), (Some(true), Some(false), None));
  }
}
