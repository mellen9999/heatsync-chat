// the colour theme engine, ported from the site's shared/theme.js (themes.vectors.json runs both).
// a theme is eight colours: bg, fg, red, green, yellow, blue, magenta, cyan. everything else is derived.
// dark only: `clamp` keeps any eight dark and readable instead of refusing them. a colour is 0xrrggbb.

/// the eight slots, in code order
#[cfg(test)]
pub const SLOTS: [&str; 8] = ["bg", "fg", "red", "green", "yellow", "blue", "magenta", "cyan"];

pub const BG_MAX_LUM: f64 = 0.0375;
pub const FG_MIN_RATIO: f64 = 7.0;
pub const ACCENT_MIN_RATIO: f64 = 4.5;
const FILL_LABEL_MIN_RATIO: f64 = 3.0;
const FILL_FG_MIN_RATIO: f64 = 4.5;
const NAME_MIN_RATIO: f64 = 3.0;

pub const CODE_PREFIX: &str = "hs1:";
pub const CODE_MAX_LEN: usize = 80;

const FILL_K: u32 = 128;
const MENTION_K: u32 = 95;
const ZEBRA_ON_BLACK: u32 = 0x444444;
const FG_ON_ZEBRA_MIN_RATIO: f64 = 4.5;
const DIM_ON_BLACK: u32 = 0x808080;
const DIM_STRIPE_ON_STRIPE: u32 = 0xbcbcbc;

pub type Base8 = [u32; 8];

/// (id, name, the eight). the first is the default
pub const PRESETS: [(&str, &str, Base8); 8] = [
  ("heatsync", "heatsync", [0x000000, 0xffffff, 0xff0000, 0x00ff00, 0xffff00, 0x8888ff, 0xff00ff, 0x00ffff]),
  ("soft", "soft black", [0x121212, 0xe0e0e0, 0xff6666, 0x66ff66, 0xffff66, 0x9999ff, 0xff66ff, 0x66ffff]),
  ("gruvbox", "gruvbox", [0x282828, 0xebdbb2, 0xfb5441, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c]),
  ("nord", "nord", [0x2e3440, 0xd8dee9, 0xcf8990, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb691af, 0x88c0d0]),
  ("dracula", "dracula", [0x282a36, 0xf8f8f2, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd]),
  ("solarized", "solarized", [0x002b36, 0xa9b4b4, 0xe56663, 0x859900, 0xb58900, 0x3094da, 0xdd629d, 0x2aa198]),
  ("tokyonight", "tokyo night", [0x1a1b26, 0xc0caf5, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff]),
  ("catppuccin", "catppuccin", [0x1e1e2e, 0xcdd6f4, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5]),
];

/// everything the ui paints, derived from the eight
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
  pub base: Base8,
  pub zebra: u32,
  pub dim: u32,
  pub dim_stripe: u32,
  /// olive, purple, navy, teal, maroon, green, stream (went live / switched)
  pub fills: [u32; 7],
  pub mention: u32,
  pub mention_stripe: u32,
  pub name_ratio: f64,
}

#[cfg(test)]
impl Theme {
  pub fn bg(&self) -> u32 {
    self.base[0]
  }
  pub fn fg(&self) -> u32 {
    self.base[1]
  }
  /// the preset id the eight are exactly, else "custom"
  pub fn id(&self) -> &'static str {
    PRESETS.iter().find(|p| p.2 == self.base).map_or("custom", |p| p.0)
  }
}

// ---------------------------------------------------------------- colour maths

fn rgb(c: u32) -> [f64; 3] {
  [(c >> 16 & 255) as f64, (c >> 8 & 255) as f64, (c & 255) as f64]
}

fn byte(n: f64) -> u32 {
  n.clamp(0.0, 255.0).round() as u32
}

fn to_hex(r: f64, g: f64, b: f64) -> u32 {
  byte(r) << 16 | byte(g) << 8 | byte(b)
}

pub fn luminance(c: u32) -> f64 {
  let [r, g, b] = rgb(c).map(|v| {
    let v = v / 255.0;
    if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
  });
  0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn contrast(a: u32, b: u32) -> f64 {
  let (la, lb) = (luminance(a), luminance(b));
  (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn to_hsl(c: u32) -> (f64, f64, f64) {
  let [r, g, b] = rgb(c).map(|v| v / 255.0);
  let max = r.max(g).max(b);
  let min = r.min(g).min(b);
  let l = (max + min) / 2.0;
  if max == min {
    return (0.0, 0.0, l);
  }
  let d = max - min;
  let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
  let h = if max == r {
    (g - b) / d + if g < b { 6.0 } else { 0.0 }
  } else if max == g {
    (b - r) / d + 2.0
  } else {
    (r - g) / d + 4.0
  };
  (h / 6.0, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> u32 {
  let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
  let p = 2.0 * l - q;
  let f = |mut t: f64| {
    if t < 0.0 {
      t += 1.0
    }
    if t > 1.0 {
      t -= 1.0
    }
    if t < 1.0 / 6.0 {
      p + (q - p) * 6.0 * t
    } else if t < 0.5 {
      q
    } else if t < 2.0 / 3.0 {
      p + (q - p) * (2.0 / 3.0 - t) * 6.0
    } else {
      p
    }
  };
  to_hex(f(h + 1.0 / 3.0) * 255.0, f(h) * 255.0, f(h - 1.0 / 3.0) * 255.0)
}

/// lift HSL lightness in 0.5% steps until `ratio` on `ground`; hue and saturation stay, white ends it
pub fn lift_to_contrast(c: u32, ground: u32, ratio: f64) -> u32 {
  if contrast(c, ground) >= ratio {
    return c;
  }
  let (h, s, l) = to_hsl(c);
  for step in 1..=200 {
    let lt = l + step as f64 * 0.005;
    if lt >= 1.0 {
      break;
    }
    let out = from_hsl(h, s, lt);
    if contrast(out, ground) >= ratio {
      return out;
    }
  }
  0xffffff
}

/// scale RGB by one factor until the luminance is under the cap: hue and saturation stay
pub fn darken_bg(c: u32) -> u32 {
  if luminance(c) <= BG_MAX_LUM {
    return c;
  }
  let [r, g, b] = rgb(c);
  let at = |k: f64| to_hex(r * k, g * k, b * k);
  let (mut lo, mut hi) = (0.0, 1.0);
  for _ in 0..24 {
    let mid = (lo + hi) / 2.0;
    if luminance(at(mid)) <= BG_MAX_LUM { lo = mid } else { hi = mid }
  }
  let mut out = at(lo);
  let mut k = lo;
  while luminance(out) > BG_MAX_LUM && k > 0.0 {
    out = at(k);
    k -= 0.002;
  }
  out
}

fn mix(a: u32, b: u32, k: u32) -> u32 {
  let (a, b, t) = (rgb(a), rgb(b), k as f64 / 255.0);
  to_hex(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t)
}

/// the accent at ANSI strength: lightness above 0.5 comes down to 0.5
fn pure(c: u32) -> u32 {
  let (h, s, l) = to_hsl(c);
  if l > 0.5 { from_hsl(h, s, 0.5) } else { c }
}

fn zebra_on(bg: u32, fg: u32) -> u32 {
  let cap = (luminance(fg) + 0.05) / FG_ON_ZEBRA_MIN_RATIO - 0.05;
  let full = luminance(bg) + luminance(ZEBRA_ON_BLACK);
  let want = full.min(cap);
  let [r, g, b] = rgb(bg);
  let at = |f: f64| to_hex(r + (255.0 - r) * f, g + (255.0 - g) * f, b + (255.0 - b) * f);
  let (mut lo, mut hi) = (0.0, 1.0);
  for _ in 0..24 {
    let mid = (lo + hi) / 2.0;
    if luminance(at(mid)) < want { lo = mid } else { hi = mid }
  }
  let mut out = at(hi);
  // capped: rounding to a byte can tip the stripe under the ratio, so step back down
  if want < full {
    let mut f = hi;
    while contrast(fg, out) < FG_ON_ZEBRA_MIN_RATIO && f > 0.0 {
      out = at(f);
      f -= 0.001;
    }
  }
  out
}

fn grey_on(base: u32, ground: u32, ratio: f64) -> u32 {
  for v in (base & 255)..255 {
    let c = v << 16 | v << 8 | v;
    if contrast(c, ground) >= ratio {
      return c;
    }
  }
  0xffffff
}

// ---------------------------------------------------------------- derive

/// the eight in, everything out. the eight must already be clamped (or a preset)
pub fn derive(base: Base8) -> Theme {
  let [bg, fg, red, green, yellow, blue, magenta, cyan] = base;
  let zebra = zebra_on(bg, fg);
  let dim = grey_on(DIM_ON_BLACK, bg, contrast(DIM_ON_BLACK, 0));
  let dim_stripe = grey_on(DIM_STRIPE_ON_STRIPE, zebra, contrast(DIM_STRIPE_ON_STRIPE, ZEBRA_ON_BLACK));
  let fill = |accent: u32, label: u32, ratio: f64, k0: u32| {
    let a = pure(accent);
    for k in (1..=k0).rev() {
      let out = mix(bg, a, k);
      if contrast(label, out) >= ratio {
        return out;
      }
    }
    bg
  };
  let fills = [
    fill(yellow, yellow, FILL_LABEL_MIN_RATIO, FILL_K),
    fill(magenta, fg, FILL_FG_MIN_RATIO, FILL_K),
    fill(blue, blue, FILL_LABEL_MIN_RATIO, FILL_K),
    fill(cyan, cyan, FILL_LABEL_MIN_RATIO, FILL_K),
    fill(red, fg, FILL_FG_MIN_RATIO, FILL_K),
    fill(green, fg, FILL_FG_MIN_RATIO, FILL_K),
    fill(yellow, fg, FILL_FG_MIN_RATIO, MENTION_K),
  ];
  Theme {
    base,
    zebra,
    dim,
    dim_stripe,
    fills,
    mention: fill(red, fg, FILL_FG_MIN_RATIO, MENTION_K),
    mention_stripe: fill(red, fg, FILL_FG_MIN_RATIO, 135),
    name_ratio: NAME_MIN_RATIO * (luminance(zebra) + 0.05) / 0.05,
  }
}

pub fn preset(id: &str) -> Theme {
  derive(PRESETS.iter().find(|p| p.0 == id).unwrap_or(&PRESETS[0]).2)
}

// ---------------------------------------------------------------- clamp

/// what the clamp changed, for the picker to say plainly
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
  /// the slot was not a colour: the default is used
  NotAColour(usize),
  BgDarkened,
  FgLightened,
  /// an accent (slot 2..8) was lightened
  AccentLightened(usize),
}

#[cfg(test)]
impl Note {
  /// the site's wording, which the vectors carry
  pub fn english(self) -> String {
    let label = |s: usize| ["background", "text"].get(s).copied().unwrap_or(SLOTS[s]);
    match self {
      Note::NotAColour(s) => format!("{} was not a colour, so the default is used", label(s)),
      Note::BgDarkened => "background darkened so text stays readable".into(),
      Note::FgLightened => "text lightened so it reads on the background".into(),
      Note::AccentLightened(s) => format!("{} lightened so it reads on the background", SLOTS[s]),
    }
  }
}

/// any eight (a None is not a colour) as a dark, readable theme; never refuses, says what it changed
pub fn clamp(input: [Option<u32>; 8]) -> (Theme, Vec<Note>) {
  let mut notes = Vec::new();
  let mut out = PRESETS[0].2;
  for (s, c) in input.iter().enumerate() {
    match c {
      Some(c) => out[s] = *c,
      None => notes.push(Note::NotAColour(s)),
    }
  }
  let bg = darken_bg(out[0]);
  if bg != out[0] {
    notes.push(Note::BgDarkened);
  }
  out[0] = bg;
  let fg = lift_to_contrast(out[1], bg, FG_MIN_RATIO);
  if fg != out[1] {
    notes.push(Note::FgLightened);
  }
  out[1] = fg;
  for (s, slot) in out.iter_mut().enumerate().skip(2) {
    let c = lift_to_contrast(*slot, bg, ACCENT_MIN_RATIO);
    if c != *slot {
      notes.push(Note::AccentLightened(s));
    }
    *slot = c;
  }
  (derive(out), notes)
}

// ---------------------------------------------------------------- code

/// `#rgb` / `#rrggbb` in any case
#[cfg(test)]
pub fn norm_hex(s: &str) -> Option<u32> {
  let h = s.trim().strip_prefix('#')?;
  if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
    return None;
  }
  match h.len() {
    6 => u32::from_str_radix(h, 16).ok(),
    3 => {
      let v = u32::from_str_radix(h, 16).ok()?;
      Some(((v >> 8 & 15) * 17) << 16 | ((v >> 4 & 15) * 17) << 8 | ((v & 15) * 17))
    }
    _ => None,
  }
}

/// the string a theme is stored, synced and shared as: a preset's bare id, else `hs1:` + the eight as hex joined by `.`
pub fn encode(base: &Base8) -> String {
  if let Some(p) = PRESETS.iter().find(|p| p.2 == *base) {
    return p.0.into();
  }
  let parts: Vec<String> = base.iter().map(|c| format!("{c:06x}")).collect();
  format!("{CODE_PREFIX}{}", parts.join("."))
}

/// a well-formed code or preset id as its clamped theme and the notes; None for anything else
pub fn parse(code: &str) -> Option<(Theme, Vec<Note>)> {
  if code.len() > CODE_MAX_LEN {
    return None;
  }
  let s = code.trim().to_lowercase();
  if let Some(p) = PRESETS.iter().find(|p| p.0 == s) {
    return Some((derive(p.2), Vec::new()));
  }
  let rest = s.strip_prefix(CODE_PREFIX)?;
  let parts: Vec<&str> = rest.split('.').collect();
  if parts.len() != 8 || !parts.iter().all(|p| p.len() == 6 && p.bytes().all(|b| b.is_ascii_hexdigit())) {
    return None;
  }
  let mut base = [None; 8];
  for (i, p) in parts.iter().enumerate() {
    base[i] = u32::from_str_radix(p, 16).ok();
  }
  Some(clamp(base))
}

/// a stored code as a theme: anything unusable is heatsync
pub fn decode(code: &str) -> Theme {
  parse(code).map_or_else(|| preset("heatsync"), |(t, _)| t)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::Value;

  const VECTORS: &str = include_str!("themes.vectors.json");

  fn hex(v: &Value) -> u32 {
    norm_hex(v.as_str().unwrap()).unwrap()
  }

  fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
  }

  #[test]
  fn the_vendored_vectors_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, VECTORS.as_bytes());
    let got: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(got, include_str!("themes.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }

  fn same(name: &str, got: &Theme, want: &Value) {
    let b = |k: &str| hex(&want[k]);
    let base: Base8 = SLOTS.map(b);
    assert_eq!(got.base, base, "{name}: base");
    assert_eq!(got.zebra, b("zebra"), "{name}: zebra");
    assert_eq!(got.dim, b("dim"), "{name}: dim");
    assert_eq!(got.dim_stripe, b("dimStripe"), "{name}: dimStripe");
    assert_eq!(got.fg(), b("hoverBg"), "{name}: hoverBg");
    assert_eq!(got.bg(), b("hoverFg"), "{name}: hoverFg");
    for (i, k) in ["olive", "purple", "navy", "teal", "maroon", "green", "stream"].iter().enumerate() {
      assert_eq!(got.fills[i], hex(&want["fills"][k]), "{name}: fill {k}");
    }
    assert_eq!(got.mention, hex(&want["mention"]["bg"]), "{name}: mention bg");
    assert_eq!(got.mention_stripe, hex(&want["mention"]["stripe"]), "{name}: mention stripe");
    let ratio = want["nameRatio"].as_f64().unwrap();
    assert!((got.name_ratio - ratio).abs() < 1e-9, "{name}: nameRatio {} vs {ratio}", got.name_ratio);
    assert_eq!(got.id(), want["id"].as_str().unwrap(), "{name}: id");
  }

  #[test]
  fn the_constants_are_the_sites() {
    let c = &vectors()["constants"];
    assert_eq!(c["bgMaxLum"].as_f64(), Some(BG_MAX_LUM));
    assert_eq!(c["fgMinRatio"].as_f64(), Some(FG_MIN_RATIO));
    assert_eq!(c["accentMinRatio"].as_f64(), Some(ACCENT_MIN_RATIO));
    assert_eq!(c["fillLabelMinRatio"].as_f64(), Some(FILL_LABEL_MIN_RATIO));
    assert_eq!(c["fillFgMinRatio"].as_f64(), Some(FILL_FG_MIN_RATIO));
    assert_eq!(c["fgOnZebraMinRatio"].as_f64(), Some(FG_ON_ZEBRA_MIN_RATIO));
    assert_eq!(c["nameMinRatio"].as_f64(), Some(NAME_MIN_RATIO));
    assert_eq!(c["codePrefix"].as_str(), Some(CODE_PREFIX));
    assert_eq!(c["codeMaxLen"].as_u64(), Some(CODE_MAX_LEN as u64));
    let ids: Vec<&str> = c["presetIds"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(ids, PRESETS.map(|p| p.0));
  }

  #[test]
  fn every_preset_derives_as_the_site_does() {
    let v = vectors();
    for (id, name, base) in PRESETS {
      let p = &v["presets"][id];
      assert_eq!(p["name"].as_str(), Some(name), "{id}: name");
      same(id, &preset(id), &p["theme"]);
      assert_eq!(base, SLOTS.map(|s| hex(&p["base"][s])), "{id}: the eight");
    }
  }

  fn slot_input(v: &Value) -> [Option<u32>; 8] {
    SLOTS.map(|s| v.get(s).and_then(Value::as_str).and_then(norm_hex))
  }

  #[test]
  fn the_clamp_matches_every_site_case() {
    for case in vectors()["clamp"].as_array().unwrap() {
      let name = case["name"].as_str().unwrap();
      let (t, notes) = clamp(slot_input(&case["input"]));
      same(name, &t, &case["theme"]);
      let want: Vec<&str> = case["notes"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
      let got: Vec<String> = notes.iter().map(|n| n.english()).collect();
      assert_eq!(got, want, "{name}: notes");
      let codes: Vec<(String, Option<String>)> = case["noteCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["code"].as_str().unwrap().to_string(), c["slot"].as_str().map(String::from)))
        .collect();
      let mine: Vec<(String, Option<String>)> = notes
        .iter()
        .map(|n| {
          let (code, slot) = match n {
            Note::NotAColour(s) => ("slot-bad", Some(*s)),
            Note::BgDarkened => ("bg-darkened", None),
            Note::FgLightened => ("fg-lightened", None),
            Note::AccentLightened(s) => ("accent-lightened", Some(*s)),
          };
          (code.to_string(), slot.map(|s| SLOTS[s].to_string()))
        })
        .collect();
      assert_eq!(mine, codes, "{name}: note codes");
    }
  }

  #[test]
  fn the_codes_decode_and_encode_as_the_site_does() {
    for case in vectors()["decode"].as_array().unwrap() {
      let name = case["name"].as_str().unwrap();
      let t = case["input"].as_str().map_or_else(|| preset("heatsync"), decode);
      assert_eq!(t.id(), case["id"].as_str().unwrap(), "{name}: id");
      assert_eq!(t.base, SLOTS.map(|s| hex(&case["base"][s])), "{name}: base");
      assert_eq!(encode(&t.base), case["canonical"].as_str().unwrap(), "{name}: canonical");
    }
  }

  #[test]
  fn a_bad_code_parses_to_nothing() {
    for bad in
      ["", "monokai", "hs1:", "hs1:000000.ffffff", "hs2:000000.ffffff.ff0000.00ff00.ffff00.8888ff.ff00ff.00ffff"]
    {
      assert!(parse(bad).is_none(), "{bad}");
    }
    assert!(parse("  Nord ").is_some());
  }

  // the floors hold for every preset and for a spread of hostile customs; the clamp is idempotent
  #[test]
  fn any_eight_come_out_dark_and_readable() {
    let mut seed = 0x9e3779b9u32;
    let mut next = || {
      seed ^= seed << 13;
      seed ^= seed >> 17;
      seed ^= seed << 5;
      seed & 0xffffff
    };
    for _ in 0..300 {
      let input = [(); 8].map(|_| Some(next()));
      let (t, _) = clamp(input);
      assert!(luminance(t.bg()) <= BG_MAX_LUM);
      assert!(contrast(t.fg(), t.bg()) >= FG_MIN_RATIO - 1e-9 || t.fg() == 0xffffff);
      for s in 2..8 {
        assert!(contrast(t.base[s], t.bg()) >= ACCENT_MIN_RATIO - 1e-9 || t.base[s] == 0xffffff);
      }
      let (again, notes) = clamp(t.base.map(Some));
      assert_eq!(again, t);
      assert!(notes.is_empty());
    }
  }
}
