// the platform logos that stand where [T] [K] [Y] stood: twitch's glitch, the K of kick's wordmark and youtube's
// icon, each as the brand's own file drawn unmodified in its official colours. youtube's rules say its icon must link
// to youtube content, and a channel page is youtube content: a click on the picture opens the line's own video, else
// the tab's live video, else the channel's page (`youtube_href`). only a line with no video and no channel keeps the
// letter [Y]. assets/logos/source holds the files and their sha256; the png
// beside each is that svg rasterised once, tall enough for a 4x screen. they are inside the exe: asked for by a
// made-up address, made here, never fetched, never cached on disk.
//
// LOGO_PX is the one number: the mark's height, the badge height. every logo is drawn at that full height at its own
// width (never shrunk, never stretched). the mark is the leftmost badge and the next one follows at the badges' own
// 2px: no gap is added.
use super::decode::{self, Decoded};
use crate::model::mark::Mark;

/// the mark's height in logical px: the badge height. change it here and nowhere else
pub const LOGO_PX: u16 = 18;

const SCHEME: &str = "heatsync-logo:";
const TWITCH: &[u8] = include_bytes!("../../assets/logos/twitch.png");
const KICK: &[u8] = include_bytes!("../../assets/logos/kick.png");
const YOUTUBE: &[u8] = include_bytes!("../../assets/logos/youtube.png");

/// a platform's logo address, `None` for the mark that stays a letter ([?]) and for heatsync's, which draws nothing. youtube's is drawn only with a video
/// to link to (`video_url`)
pub fn url(m: Mark) -> Option<&'static str> {
  match m {
    Mark::Twitch => Some("heatsync-logo:twitch"),
    Mark::Kick => Some("heatsync-logo:kick"),
    Mark::Youtube => Some("heatsync-logo:youtube"),
    Mark::Heatsync | Mark::Unknown => None,
  }
}

/// where youtube's logo links: the line's own video, `None` when its id does not have a video id's shape (11 of
/// letters, digits, `_`, `-`). built from nothing but that id
pub fn video_url(id: &str) -> Option<String> {
  (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then(|| format!("https://www.youtube.com/watch?v={id}"))
}

/// where youtube's logo links when no video is known: the channel's page, by its UC id (`/channel/`) or its handle
/// (`/@`, with or without the at sign). `None` unless the key has one of those shapes. built from nothing but the key
pub fn channel_url(key: &str) -> Option<String> {
  if crate::model::ident::yt_channel_id(key) {
    return Some(format!("https://www.youtube.com/channel/{key}"));
  }
  let h = key.strip_prefix('@').unwrap_or(key);
  ((3..=30).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)))
    .then(|| format!("https://www.youtube.com/@{h}"))
}

/// where youtube's logo links: the first that passes its shape of the line's own video, the tab's live video, the
/// line's own channel, the tab's channel. a line with none of them has no link, so it wears the letter
pub fn youtube_href(own_video: &str, tab_video: &str, own_chan: &str, tab_chan: &str) -> Option<String> {
  video_url(own_video)
    .or_else(|| video_url(tab_video))
    .or_else(|| channel_url(own_chan))
    .or_else(|| channel_url(tab_chan))
}

pub fn is_logo(url: &str) -> bool {
  url.starts_with(SCHEME)
}

/// a logo's own width over its height, as the picture says it (for the room the layout keeps before it decodes)
pub fn native(m: Mark) -> (u16, u16) {
  match m {
    Mark::Twitch => (124, 144),
    Mark::Youtube => (206, 144),
    _ => (128, 144),
  }
}

/// a logo's box outside a chat row (a chip, a card): the badge height at text scale `k` (the text's px over its
/// logical size), and its own width at that height
pub fn box_px(k: f32, m: Mark) -> (u32, u32) {
  let h = ((LOGO_PX as f32 * k).round() as u32).max(1);
  let (nw, nh) = native(m);
  ((h * nw as u32).div_ceil(nh.max(1) as u32), h)
}

/// the logo an address names, decoded to `target` (the decoder's height word)
pub fn picture(url: &str, target: u32) -> Result<Decoded, String> {
  let bytes = match url.strip_prefix(SCHEME) {
    Some("twitch") => TWITCH,
    Some("kick") => KICK,
    Some("youtube") => YOUTUBE,
    _ => return Err("no such logo".into()),
  };
  decode::decode(bytes, target)
}

#[cfg(test)]
mod tests {
  use super::*;

  const SOURCE: &str = "assets/logos/source";
  fn file(name: &str) -> String {
    std::fs::read_to_string(format!("{}/{SOURCE}/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
  }

  #[test]
  fn the_logo_files_are_the_recorded_bytes() {
    let sums = file("SHA256SUMS");
    assert_eq!(sums.lines().count(), 4, "the twitch kit file, kick's wordmark and its K, youtube's icon");
    for l in sums.lines() {
      let (sum, name) = l.split_once("  ").unwrap();
      let got = ring::digest::digest(&ring::digest::SHA256, file(name).as_bytes());
      let hex: String = got.as_ref().iter().map(|b| format!("{b:02x}")).collect();
      assert_eq!(hex, sum, "{name} is not the file that was recorded");
    }
  }

  // kick's K is the first glyph of the wordmark file: its path, byte for byte
  #[test]
  fn kicks_k_is_the_wordmarks_first_glyph() {
    let d = |s: &str| s.split(" d=\"").nth(1).unwrap().split('"').next().unwrap().to_owned();
    let word = d(&file("kick-wordmark-green-site.svg"));
    let k = d(&file("kick-mark-k.svg"));
    assert_eq!(word.split("ZM").next().unwrap().to_owned() + "Z", k);
  }

  #[test]
  fn every_logo_decodes_at_the_badge_height_and_keeps_its_shape() {
    for m in [Mark::Twitch, Mark::Kick, Mark::Youtube] {
      let d = picture(url(m).unwrap(), LOGO_PX as u32).unwrap();
      assert_eq!(d.h, LOGO_PX as u32, "{m:?}");
      let (nw, nh) = native(m);
      let want = (nw as f64 * LOGO_PX as f64 / nh as f64).round() as u32;
      assert!(d.w.abs_diff(want) <= 1, "{m:?}: {} wide, shape says {want}", d.w);
    }
    assert!(
      url(Mark::Heatsync).is_none() && url(Mark::Unknown).is_none(),
      "heatsync draws nothing and [?] stays a letter"
    );
  }

  // youtube's rules ask its icon to link to youtube content: it links only a video id of a video id's shape
  #[test]
  fn youtube_links_only_a_real_video_id() {
    assert_eq!(video_url("dQw4w9WgXcQ").as_deref(), Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
    assert_eq!(video_url("a_b-c1D2e3F").as_deref(), Some("https://www.youtube.com/watch?v=a_b-c1D2e3F"));
    for bad in ["", "short", "twelve chars", "dQw4w9WgXc?", "dQw4w9WgXcQ&x=1", "dQw4w9WgXc/", "dQw4w9WgXcQ "] {
      assert!(video_url(bad).is_none(), "{bad:?}");
    }
  }

  #[test]
  fn an_address_that_is_no_logo_makes_nothing() {
    assert!(!is_logo("https://x.example/a.png"));
    assert!(picture("heatsync-logo:mixer", 18).is_err());
  }
}
