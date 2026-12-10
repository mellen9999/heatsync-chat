// the colour theme as a setting: a preset (`Scheme`) or your own eight colours kept as an `hs1:` code
// (`Settings::theme_custom`). the pick row steps the presets, the code row reads and writes the code, and
// the account carries the code. what the engine derives and clamps is ui/theme_engine.rs
use crate::model::settings::{Scheme, Settings};
use crate::ui::theme_engine::{self as engine, Base8, CODE_PREFIX, Note, PRESETS, Theme};

// the eight as an `hs1:` code, spelled out even when they are a preset's (a custom start from a preset)
pub fn spelled(base: &Base8) -> String {
  let parts: Vec<String> = base.iter().map(|c| format!("{c:06x}")).collect();
  format!("{CODE_PREFIX}{}", parts.join("."))
}

impl Settings {
  /// the theme in use: the preset picked, or the code of your own (a code that no longer parses is heatsync)
  pub fn theme(&self) -> Theme {
    match self.theme {
      Scheme::Custom => engine::decode(self.theme_custom.as_str()),
      p => engine::preset(PRESETS[p as usize].0),
    }
  }

  /// the code in use, as the code row shows and copies it: a preset's id, or your own `hs1:` code
  pub fn theme_code(&self) -> &str {
    match self.theme {
      Scheme::Custom => self.theme_custom.as_str(),
      p => PRESETS[p as usize].0,
    }
  }

  /// the code as the account holds it: the preset's id when the eight are exactly a preset's
  pub fn theme_wire(&self) -> String {
    engine::encode(&self.theme().base)
  }

  /// a code typed, pasted or synced: a preset id picks it, a code becomes your own (clamped, so what is kept reads);
  /// empty is the default. false = not a code, nothing changed
  pub fn set_theme_code(&mut self, code: &str) -> bool {
    let code = code.trim();
    if code.is_empty() {
      self.theme = Scheme::Heatsync;
      return true;
    }
    let Some((t, _)) = engine::parse(code) else { return false };
    match PRESETS.iter().position(|p| p.0 == code.to_lowercase()) {
      Some(i) => self.theme = Scheme::ALL[i],
      None => {
        // a code that is a preset spelled out stays your own, as typed: that is how a custom starts
        self.theme_custom.set(&spelled(&t.base));
        self.theme = Scheme::Custom;
      }
    }
    true
  }

  /// the pick row: a preset, or "custom". custom starts as the colours in use, and comes back as you left it
  pub fn pick_scheme(&mut self, to: Scheme) {
    if to == Scheme::Custom && self.theme_custom.is_empty() {
      self.theme_custom.set(&spelled(&self.theme().base));
    }
    self.theme = to;
  }
}

/// what the clamp said about a code, in plain words
pub fn notes_of(code: &str) -> Vec<Note> {
  engine::parse(code).map(|(_, n)| n).unwrap_or_default()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_pick_names_are_the_engines_presets_then_custom() {
    let names: Vec<&str> = Scheme::CHOICE.names.to_vec();
    let ids: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
    assert_eq!(names[..ids.len()], ids[..]);
    assert_eq!(names[ids.len()..], ["custom"]);
    assert_eq!(Scheme::ALL.len(), ids.len() + 1);
  }

  #[test]
  fn the_default_is_the_house_look_and_writes_its_id() {
    let s = Settings::default();
    assert_eq!((s.theme_code(), s.theme_wire().as_str()), ("heatsync", "heatsync"));
    assert_eq!(s.theme(), engine::preset("heatsync"));
  }

  #[test]
  fn a_preset_id_in_any_case_picks_it_and_a_code_becomes_your_own() {
    let mut s = Settings::default();
    assert!(s.set_theme_code("  Nord "));
    assert_eq!((s.theme, s.theme_code()), (Scheme::Nord, "nord"));
    assert!(s.set_theme_code("hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff"));
    assert_eq!(s.theme, Scheme::Custom);
    assert_eq!(s.theme_code(), "hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff");
    assert_eq!(s.theme().base[0], 0x101018);
    assert!(s.set_theme_code(""), "empty is the default");
    assert_eq!(s.theme, Scheme::Heatsync);
  }

  #[test]
  fn a_bad_code_changes_nothing() {
    let mut s = Settings::default();
    s.set_theme_code("gruvbox");
    let before = s;
    for bad in ["monokai", "hs1:", "hs1:000000.ffffff", "hs2:000000.ffffff.ff0000.00ff00.ffff00.8888ff.ff00ff.00ffff"] {
      assert!(!s.set_theme_code(bad), "{bad}");
    }
    assert_eq!(s, before);
  }

  #[test]
  fn a_light_code_is_kept_clamped_and_the_notes_say_so() {
    let mut s = Settings::default();
    let light = "hs1:ffffff.000000.ff0000.00ff00.ffff00.0000ff.ff00ff.00ffff";
    assert!(!notes_of(light).is_empty());
    assert!(s.set_theme_code(light));
    assert_eq!(s.theme_code(), "hs1:363636.c6c6c6.ff7373.00ff00.ffff00.9494ff.ff52ff.00ffff");
    assert!(notes_of(s.theme_code()).is_empty(), "what is kept needs no note");
  }

  #[test]
  fn custom_starts_as_the_colours_in_use_and_comes_back_as_you_left_it() {
    let mut s = Settings::default();
    s.set_theme_code("dracula");
    s.pick_scheme(Scheme::Custom);
    assert_eq!(s.theme_code(), spelled(&engine::preset("dracula").base));
    assert_eq!(s.theme_wire(), "dracula", "the account holds a preset's own colours as its id");
    s.set_theme_code("hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff");
    s.pick_scheme(Scheme::Nord);
    s.pick_scheme(Scheme::Custom);
    assert_eq!(s.theme().base[0], 0x101018);
  }

  #[test]
  fn the_file_round_trips_the_theme() {
    let mut s = Settings::default();
    s.set_theme_code("hs1:101018.e0e0e0.ff5555.55ff55.ffff55.8888ff.ff55ff.55ffff");
    let back = Settings::parse(&s.render());
    assert_eq!((back.theme, back.theme_code()), (s.theme, s.theme_code()));
    s.set_theme_code("tokyonight");
    assert_eq!(Settings::parse(&s.render()).theme, Scheme::Tokyonight);
  }
}
