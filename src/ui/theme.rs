// the palette. the eight slots (bg fg red green yellow blue magenta cyan) and what is derived from them (zebra, dim,
// the event fills) are a runtime theme: `set` swaps it, every paint reads it through the fns below. the default is
// heatsync's ansi 0-7 + #444444 zebra + #808080 dim (`theme_engine::preset("heatsync")`, checked against the
// brand tokens below). brand marks and sizes are fixed: they are never themed
use crate::ui::theme_engine::Theme;

pub const HEATSYNC: u32 = 0xff8700;
pub const TWITCH: u32 = 0xc8a8ff;
// the tile behind a channel's own ffz mod badge (ext HS_MOD_GREEN): ffz's art is a glyph on transparency
pub const MOD_BADGE: u32 = 0x00ad03;
// the black plate a sender's name sits on, wider than the name by this much each side (tokens row.cutPadX)
pub const CUT_PAD_X: u16 = 4;
// the plate's reach before the name: it opens over the 2px the mark or badge before leaves, so logo, 2px, badge, 2px, name
// holds on a filled row as on a chat line, that 2px black (the site's brand-rows-site.css, the ext's 21-site-slots.css)
pub const CUT_LEAD_X: u16 = 2;

// slots in the store: the eight, zebra, dim, dim_stripe, the seven fills (olive purple navy teal maroon green stream), mention
const N: usize = 19;
const ZEBRA: usize = 8;
const DIM: usize = 9;
const DIM_STRIPE: usize = 10;
const FILL: usize = 11;
const MENTION: usize = 18;

fn flat(t: &Theme) -> [u32; N] {
  let mut a = [0; N];
  a[..8].copy_from_slice(&t.base);
  (a[ZEBRA], a[DIM], a[DIM_STRIPE], a[MENTION]) = (t.zebra, t.dim, t.dim_stripe, t.mention);
  a[FILL..FILL + 7].copy_from_slice(&t.fills);
  a
}

// heatsync's own values, spelled out so the store can start as a static; a test holds them to the engine
const DEFAULT: [u32; N] = [
  0x000000, 0xffffff, 0xff0000, 0x00ff00, 0xffff00, 0x8888ff, 0xff00ff, 0x00ffff, 0x444444, 0x808080, 0xbcbcbc,
  0x808000, 0x800080, 0x000080, 0x008080, 0x800000, 0x008000, 0x5f5f00, 0x5f0000,
];

// one global in the app; a thread of its own in tests, so a test that sets a theme cannot recolour another
#[cfg(not(test))]
mod store {
  use super::{DEFAULT, N};
  use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

  static PAL: [AtomicU32; N] = {
    let mut a = [const { AtomicU32::new(0) }; N];
    let mut i = 0;
    while i < N {
      a[i] = AtomicU32::new(DEFAULT[i]);
      i += 1;
    }
    a
  };

  pub fn get(i: usize) -> u32 {
    PAL[i].load(Relaxed)
  }

  pub fn put(v: [u32; N]) {
    for (c, v) in PAL.iter().zip(v) {
      c.store(v, Relaxed)
    }
  }
}

#[cfg(test)]
mod store {
  use super::{DEFAULT, N};
  use std::cell::Cell;

  thread_local!(static PAL: Cell<[u32; N]> = const { Cell::new(DEFAULT) });

  pub fn get(i: usize) -> u32 {
    PAL.with(|p| p.get()[i])
  }

  pub fn put(v: [u32; N]) {
    PAL.with(|p| p.set(v))
  }
}

/// the palette as it was, taken before a theme change: carries a colour a row stored (its mark, its edge, a dim
/// stamp) over to the same slot of the new palette. only the eight, the dim and the stripe dim are slots; any
/// other value (a person's own colour) is not ours and stays as it is
pub struct Was([u32; N]);

pub fn was() -> Was {
  Was(std::array::from_fn(store::get))
}

impl Was {
  /// `c` in the colours now in use, if it was one of the slots' colours then. the flag bits above rgb are kept
  pub fn now(&self, c: u32) -> u32 {
    let rgb = c & 0xff_ffff;
    let slot = (0..DIM_STRIPE + 1).find(|&i| self.0[i] == rgb);
    slot.map_or(c, |i| c & !0xff_ffff | store::get(i))
  }

  /// a name's stored colour: only the text colour (a line with none of its own) moves; a chosen colour is content
  pub fn name(&self, c: u32) -> u32 {
    if c == self.0[1] { fg() } else { c }
  }
}

/// make `t` the palette. the caller re-lays-out what it drew (`Fx::Look`)
pub fn set(t: &Theme) {
  store::put(flat(t));
}

// the ground (the site's --bg) and the text on it (--fg)
pub fn bg() -> u32 {
  store::get(0)
}
pub fn fg() -> u32 {
  store::get(1)
}
pub fn red() -> u32 {
  store::get(2)
}
pub fn green() -> u32 {
  store::get(3)
}
pub fn yellow() -> u32 {
  store::get(4)
}
pub fn blue() -> u32 {
  store::get(5)
}
pub fn magenta() -> u32 {
  store::get(6)
}
pub fn cyan() -> u32 {
  store::get(7)
}
// a hidden emote's stub, by category word (the site's .hs-emote-cw[data-cw]); weapons and anything unknown are cyan
pub fn stub_ink(word: &str) -> u32 {
  match word {
    "sexual" => magenta(),
    "gore" => red(),
    "drugs" => green(),
    "hate" => fg(),
    _ => cyan(),
  }
}
pub fn zebra() -> u32 {
  store::get(ZEBRA)
}
pub fn dim() -> u32 {
  store::get(DIM)
}
// dim text on a zebra stripe, where the dim grey sinks into the stripe (the reply line)
pub fn dim_stripe() -> u32 {
  store::get(DIM_STRIPE)
}
// a line that pings you (ext --hs-mention-bg): a solid fill like the rest below, so it never takes a stripe
pub fn mention_bg() -> u32 {
  store::get(MENTION)
}

// filled rows (heatsync shared/brand/tokens.json `fills`, `labels`, `row`): a notification row is a solid fill
// from the dim set, the dim twin of what it means. body text on one is the text colour; the label keeps `label_*`
pub fn fill_olive() -> u32 {
  store::get(FILL) // stream notes: offline, hype, polls, predictions
}
pub fn fill_purple() -> u32 {
  store::get(FILL + 1) // new people, first messages
}
pub fn fill_navy() -> u32 {
  store::get(FILL + 2) // support: subs, gifts, cheers
}
pub fn fill_teal() -> u32 {
  store::get(FILL + 3) // channel points + the broadcaster's voice
}
pub fn fill_maroon() -> u32 {
  store::get(FILL + 4) // a rule's red
}
pub fn fill_green() -> u32 {
  store::get(FILL + 5) // a rule's green
}
// went live / switched (tokens fills.stream): yellow at the mention red's step, so the green and cyan words read
pub fn fill_stream() -> u32 {
  store::get(FILL + 6)
}
pub fn label_stream() -> u32 {
  fg()
}
pub fn label_olive() -> u32 {
  yellow()
}
pub fn label_green() -> u32 {
  fg() // mod anniversaries
}
pub fn label_purple() -> u32 {
  fg()
}
pub fn label_navy() -> u32 {
  blue()
}
pub fn label_teal() -> u32 {
  cyan()
}
pub fn label_red() -> u32 {
  fg() // the mention fill and every rule fill
}

// a rule's colour, as its place in the rule palette (red green yellow blue magenta cyan, then the text colour) -> its
// row fill: the dim twin, the text colour = the zebra gray
pub fn rule_fill(ink: usize) -> u32 {
  match ink {
    0 => fill_maroon(),
    1 => fill_green(),
    2 => fill_olive(),
    3 => fill_navy(),
    4 => fill_purple(),
    5 => fill_teal(),
    _ => zebra(),
  }
}

// the arrow that opens a reply's line and the reply chip over the box: the site's `↪`, one glyph for every client
pub const REPLY_MARK: &str = "↪";

// a whisper's direction (`you ► name` in the whispers tab), the solid U+25BA pointer drawn big (`Ink::BIG`) and bold:
// the thin → was a hairline at the text size
pub const WHISPER_ARROW: &str = "►";

pub const FONT_PX: f32 = 15.0;
pub const LINE_PX: f32 = 20.0;
pub const PAD_X: f32 = 4.0;
// over a hint (an empty box's dim words) the caret stands this far left of the text, in the padding. at the
// text's own origin it filled the first letter's left edge: "no channels" read "ho channels", and a box's
// "channel name" lost half its c
pub const HINT_CARET_BACK: i32 = 3;

#[cfg(test)]
mod tests {
  use super::*;

  // the site draws a reply as `↪@name` (chat-reply-ctx, the reply chip); the desktop drew `↳`
  #[test]
  fn a_reply_opens_with_the_sites_arrow() {
    assert_eq!(REPLY_MARK, "\u{21aa}");
  }

  const TOKENS: &str = include_str!("brand-tokens.json");

  // the vendored copy is the site's, byte for byte (scripts/sync-emote-vectors.sh refreshes both)
  #[test]
  fn the_vendored_brand_tokens_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, TOKENS.as_bytes());
    let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, include_str!("brand-tokens.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }

  // when the site checkout is here (HSC_TOKENS, next to this repo, or under $HOME/projects) the vendored copy must equal it.
  // absent = a failure, never a silent pass. a box without the site (a contributor's, ci) sets HSC_PARITY_SKIP_OK=1;
  // the vendored test above still gates it
  #[test]
  fn the_vendored_brand_tokens_equal_the_site_checkout_when_present() {
    let rel = "heatsync/shared/brand/tokens.json";
    let m = env!("CARGO_MANIFEST_DIR");
    let mut tries: Vec<String> = std::env::var("HSC_TOKENS").into_iter().collect();
    tries.push(format!("{m}/../{rel}"));
    tries.push(format!("{m}/../../{rel}"));
    if let Ok(h) = std::env::var("HOME") {
      tries.push(format!("{h}/projects/{rel}"));
    }
    match tries.iter().find_map(|p| std::fs::read_to_string(p).ok()) {
      Some(site) => assert_eq!(site, TOKENS, "the site's tokens.json moved: run scripts/sync-emote-vectors.sh"),
      None if std::env::var("HSC_PARITY_SKIP_OK").as_deref() == Ok("1") => {
        eprintln!("skipped on request (HSC_PARITY_SKIP_OK=1): no site checkout; tried {tries:?}")
      }
      None => panic!(
        "no site checkout to compare the brand tokens against. set HSC_TOKENS to its tokens.json, or HSC_PARITY_SKIP_OK=1 to skip this one check; tried {tries:?}"
      ),
    }
  }

  // the numbers above against the vendored tokens.json: runs everywhere
  #[test]
  fn fills_match_the_brand_tokens() {
    let raw = TOKENS;
    let t: serde_json::Value = serde_json::from_str(raw).unwrap();
    let hex = |v: &serde_json::Value| u32::from_str_radix(v.as_str().unwrap().trim_start_matches('#'), 16).unwrap();
    let f = &t["fills"];
    for (k, mine) in [
      ("olive", fill_olive()),
      ("purple", fill_purple()),
      ("navy", fill_navy()),
      ("teal", fill_teal()),
      ("maroon", fill_maroon()),
      ("green", fill_green()),
      ("stream", fill_stream()),
    ] {
      assert_eq!(hex(&f[k]), mine, "fill {k}");
    }
    assert_eq!(hex(&t["mention"]["bg"]), mention_bg());
    assert_eq!(hex(&t["zebra"]), zebra());
    let label = |n: &str| hex(&t["palette"][t["labels"][n].as_str().unwrap()]);
    for (k, mine) in [
      ("olive", label_olive()),
      ("purple", label_purple()),
      ("navy", label_navy()),
      ("teal", label_teal()),
      ("green", label_green()),
      ("stream", label_stream()),
    ] {
      assert_eq!(label(k), mine, "label {k}");
    }
    assert_eq!(label("red"), label_red());
    assert_eq!(t["row"]["cutPadX"].as_str(), Some("4px"));
    for (name, ink) in [("red", 0), ("green", 1), ("yellow", 2), ("blue", 3), ("magenta", 4), ("cyan", 5), ("white", 6)]
    {
      let want = match t["ruleFill"][name].as_str().unwrap() {
        "zebra" => zebra(),
        fill => hex(&f[fill]),
      };
      assert_eq!(rule_fill(ink), want, "rule {name}");
    }
  }

  // the static the store starts from is what the engine derives for heatsync
  #[test]
  fn the_default_palette_is_the_engines_heatsync() {
    use crate::ui::theme_engine::preset;
    assert_eq!(flat(&preset("heatsync")), DEFAULT);
  }

  #[test]
  fn was_carries_a_stored_slot_colour_to_the_new_palette_and_leaves_a_chosen_one() {
    use crate::ui::text::Ink;
    use crate::ui::theme_engine::preset;
    let was = was();
    set(&preset("gruvbox"));
    assert_eq!(
      (was.now(0xff0000), was.now(0x808080), was.now(0xbcbcbc)),
      (0xfb5441, preset("gruvbox").dim, preset("gruvbox").dim_stripe)
    );
    assert_eq!(was.now(Ink::BIG | 0xffffff) & 0xff_ffff, 0xebdbb2);
    assert_eq!(was.now(Ink::BIG | 0xffffff) & !0xff_ffff, Ink::BIG, "the flags stay");
    assert_eq!((was.now(0x123456), was.name(0xff0000), was.name(0xffffff)), (0x123456, 0xff0000, 0xebdbb2));
  }

  #[test]
  fn set_swaps_every_reader_and_a_test_thread_keeps_its_own() {
    use crate::ui::theme_engine::preset;
    set(&preset("gruvbox"));
    assert_eq!((bg(), fg(), red()), (0x282828, 0xebdbb2, 0xfb5441));
    assert_eq!(
      (zebra(), fill_olive(), mention_bg()),
      (preset("gruvbox").zebra, preset("gruvbox").fills[0], preset("gruvbox").mention)
    );
    assert_eq!(flat(&preset("gruvbox"))[..8], preset("gruvbox").base);
    std::thread::spawn(|| assert_eq!(bg(), 0x000000)).join().unwrap();
    set(&preset("heatsync"));
    assert_eq!((bg(), fg(), zebra(), dim()), (0, 0xffffff, 0x444444, 0x808080));
  }
}
