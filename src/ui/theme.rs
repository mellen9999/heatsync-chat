// ansi 0-7 + the three sanctioned grays/brand tokens. nothing else paints
pub const BLACK: u32 = 0x000000;
pub const RED: u32 = 0xff0000;
pub const GREEN: u32 = 0x00ff00;
pub const YELLOW: u32 = 0xffff00;
pub const BLUE: u32 = 0x8888ff;
pub const MAGENTA: u32 = 0xff00ff;
pub const CYAN: u32 = 0x00ffff;
pub const WHITE: u32 = 0xffffff;
pub const ZEBRA: u32 = 0x444444;
pub const DIM: u32 = 0x808080;
// dim text on a zebra stripe, where #808080 sinks into the gray (the reply line)
pub const DIM_STRIPE: u32 = 0xbcbcbc;
pub const HEATSYNC: u32 = 0xff8700;
pub const TWITCH: u32 = 0xc8a8ff;
// the tile behind a channel's own ffz mod badge (ext HS_MOD_GREEN): ffz's art is a glyph on transparency
pub const MOD_BADGE: u32 = 0x00ad03;
// a line that pings you (ext --hs-mention-bg): a solid fill like the rest below, so it never takes a stripe
pub const MENTION_BG: u32 = 0x5f0000;

// filled rows (heatsync shared/brand/tokens.json `fills`, `labels`, `row`): a notification row is a solid fill
// from the dim set, the dim twin of what it means. body text on one is white; the label keeps `LABEL_*`
pub const FILL_OLIVE: u32 = 0x808000; // stream events
pub const FILL_PURPLE: u32 = 0x800080; // new people, first messages
pub const FILL_NAVY: u32 = 0x000080; // support: subs, gifts, cheers
pub const FILL_TEAL: u32 = 0x008080; // channel points + the broadcaster's voice
pub const FILL_MAROON: u32 = 0x800000; // a rule's red
pub const FILL_GREEN: u32 = 0x008000; // a rule's green
pub const LABEL_OLIVE: u32 = YELLOW;
pub const LABEL_GREEN: u32 = WHITE; // mod anniversaries
pub const LABEL_PURPLE: u32 = WHITE;
pub const LABEL_NAVY: u32 = BLUE;
pub const LABEL_TEAL: u32 = CYAN;
pub const LABEL_RED: u32 = WHITE; // the mention fill and every rule fill
// the black plate a sender's name sits on, wider than the name by this much each side (tokens row.cutPadX)
pub const CUT_PAD_X: u16 = 4;

// a rule's colour (one of the eight) -> its row fill (tokens ruleFill): the dim twin, white = the zebra gray
pub fn rule_fill(ink: u32) -> u32 {
  match ink {
    RED => FILL_MAROON,
    GREEN => FILL_GREEN,
    YELLOW => FILL_OLIVE,
    BLUE => FILL_NAVY,
    MAGENTA => FILL_PURPLE,
    CYAN => FILL_TEAL,
    _ => ZEBRA,
  }
}

// the arrow that opens a reply's line and the reply chip over the box: the site's `↪`, one glyph for every client
pub const REPLY_MARK: &str = "↪";

// a whisper's direction (`name → you`, and your own send told back: `→ name: text`), drawn big (`Ink::BIG`):
// at the text size it was a hairline
pub const WHISPER_ARROW: &str = "→";

pub const FONT_PX: f32 = 15.0;
pub const LINE_PX: f32 = 20.0;
pub const PAD_X: f32 = 4.0;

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
      ("olive", FILL_OLIVE),
      ("purple", FILL_PURPLE),
      ("navy", FILL_NAVY),
      ("teal", FILL_TEAL),
      ("maroon", FILL_MAROON),
      ("green", FILL_GREEN),
    ] {
      assert_eq!(hex(&f[k]), mine, "fill {k}");
    }
    assert_eq!(hex(&t["mention"]["bg"]), MENTION_BG);
    assert_eq!(hex(&t["zebra"]), ZEBRA);
    let label = |n: &str| hex(&t["palette"][t["labels"][n].as_str().unwrap()]);
    for (k, mine) in [
      ("olive", LABEL_OLIVE),
      ("purple", LABEL_PURPLE),
      ("navy", LABEL_NAVY),
      ("teal", LABEL_TEAL),
      ("green", LABEL_GREEN),
    ] {
      assert_eq!(label(k), mine, "label {k}");
    }
    assert_eq!(label("red"), LABEL_RED);
    assert_eq!(t["row"]["cutPadX"].as_str(), Some("4px"));
    for (name, ink) in [
      ("red", RED),
      ("green", GREEN),
      ("yellow", YELLOW),
      ("blue", BLUE),
      ("magenta", MAGENTA),
      ("cyan", CYAN),
      ("white", WHITE),
    ] {
      let want = match t["ruleFill"][name].as_str().unwrap() {
        "zebra" => ZEBRA,
        fill => hex(&f[fill]),
      };
      assert_eq!(rule_fill(ink), want, "rule {name}");
    }
  }
}
