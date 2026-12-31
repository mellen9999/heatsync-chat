// image host allowlist: https only, no userinfo, bare host, exact or dot-suffix match.
// (the `kick.com:@evil.com` bypass is why userinfo is rejected outright)
const HOSTS: [&str; 12] = [
  "7tv.app",
  "7tv.io",
  "betterttv.net",
  "frankerfacez.com",
  "kick.com",
  "ggpht.com",
  "googleusercontent.com",
  // a youtube stream's live preview, for the tab card
  "ytimg.com",
  "static-cdn.jtvnw.net",
  "heatsync.org",
  "fourtf.com",
  // twitch cheermote art, the one host heatsync hands out for it (model/cheermotes.rs)
  "d3aqoihi2n8ty8.cloudfront.net",
];
const MAX_URL: usize = 2048;

pub fn host(url: &str) -> Option<&str> {
  let rest = url.strip_prefix("https://")?;
  let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
  let host = &rest[..end];
  let ok = !host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
  ok.then_some(host)
}

// each provider's emote files, smallest first: the file's name and how tall the picture is
const RUNGS: [(&str, &[(&str, u32)]); 4] = [
  ("7tv.app", &[("1x", 32), ("2x", 64), ("3x", 96), ("4x", 128)]),
  ("betterttv.net", &[("1x", 28), ("2x", 56), ("3x", 112)]),
  ("frankerfacez.com", &[("1", 32), ("2", 64), ("4", 128)]),
  ("jtvnw.net", &[("1.0", 28), ("2.0", 56), ("3.0", 112)]),
];

// the file of the same emote that is at least `px` tall, or the biggest it has: the next rung up from the
// one the url names. None when the url has no bigger rung (heatsync and kick emotes are one file)
pub fn rung(url: &str, px: u32) -> Option<String> {
  let h = host(url)?.to_ascii_lowercase();
  let (dir, file) = url.rsplit_once('/')?;
  let (_, rungs) = RUNGS.iter().find(|(d, _)| h == *d || h.strip_suffix(d).is_some_and(|p| p.ends_with('.')))?;
  // the file is a rung's name, then its extension if it has one
  let (now, ext) = rungs.iter().enumerate().find_map(|(i, (name, _))| {
    file.strip_prefix(name).filter(|e| e.is_empty() || e.starts_with('.')).map(|e| (i, e))
  })?;
  let to = rungs.iter().position(|r| r.1 >= px).unwrap_or(rungs.len() - 1);
  (to > now).then(|| format!("{dir}/{}{ext}", rungs[to].0))
}

// a badge's art is made 18 logical px tall and comes as whole multiples of it: twitch /1 /2 /3, ffz /1 /2 /4,
// 7tv 1x to 4x, chatterino's name, name2x, name3x. each size's name and its height
type Sizes = &'static [(&'static str, u32)];

// where the size name sits in a badge url: (start, length, the sizes this provider has)
fn badge_name(url: &str) -> Option<(usize, usize, Sizes)> {
  let host = host(url)?;
  let h = host.to_ascii_lowercase();
  let on = |d: &str| h == d || h.strip_suffix(d).is_some_and(|p| p.ends_with('.'));
  let end = url.find(['?', '#']).unwrap_or(url.len());
  let path = &url[8 + host.len()..end];
  let at = url[..end].rfind('/')? + 1;
  let file = &url[at..end];
  let ext = file.rfind('.');
  if on("jtvnw.net") && path.starts_with("/badges/v1/") {
    Some((at, file.len(), &[("1", 18), ("2", 36), ("3", 72)]))
  } else if on("frankerfacez.com") && (path.starts_with("/badge/") || path.starts_with("/room/")) {
    Some((at, file.len(), &[("1", 18), ("2", 36), ("4", 72)]))
  } else if on("7tv.app") && path.starts_with("/badge/") {
    Some((at, ext.unwrap_or(file.len()), &[("1x", 18), ("2x", 36), ("3x", 54), ("4x", 72)]))
  } else if on("fourtf.com") && path.starts_with("/chatterino/badges/") {
    let base = ext.unwrap_or(file.len());
    let n = if base > 2 && matches!(&file.as_bytes()[base - 2..base], b"2x" | b"3x") { 2 } else { 0 };
    Some((at + base - n, n, &[("", 18), ("2x", 36), ("3x", 72)]))
  } else {
    None
  }
}

// which of a badge's files to draw at `px` device px: the one made at exactly that height, else the smallest
// that is twice as tall (art shrunk by 2x or more keeps its edges, art shrunk by 1.3x smears them), else the
// biggest it has. heights are smallest first
pub fn badge_size(heights: &[u32], px: u32) -> usize {
  heights
    .iter()
    .position(|&h| h == px)
    .or_else(|| heights.iter().position(|&h| h >= px.saturating_mul(2)))
    .unwrap_or(heights.len() - 1)
}

// a youtube picture's `=s<px>` is any size the host cuts it at: asked at twice what is drawn
fn youtube_size(url: &str, px: u32) -> Option<String> {
  let h = host(url)?.to_ascii_lowercase();
  if !["ggpht.com", "googleusercontent.com"].iter().any(|d| h.strip_suffix(d).is_some_and(|p| p.ends_with('.'))) {
    return None;
  }
  let at = url.find("=s")? + 2;
  let digits = url[at..].bytes().take_while(u8::is_ascii_digit).count();
  let to = px.saturating_mul(2).clamp(32, 512);
  (digits > 0 && url[at..at + digits] != to.to_string()).then(|| format!("{}{to}{}", &url[..at], &url[at + digits..]))
}

// the file of the same badge to draw at `px` device px (`badge_size`), or None when the url is already that file
// or is not a badge with sizes. a badge drawn at 18 takes the art made for it, 1:1; one drawn at 23 takes the
// 54 or 72, shrunk, never the 18 stretched
pub fn badge_rung(url: &str, px: u32) -> Option<String> {
  let Some((at, len, sizes)) = badge_name(url) else { return youtube_size(url, px) };
  let now = sizes.iter().position(|s| s.0 == &url[at..at + len])?;
  let to = badge_size(&sizes.iter().map(|s| s.1).collect::<Vec<_>>(), px);
  (to != now).then(|| format!("{}{}{}", &url[..at], sizes[to].0, &url[at + len..]))
}

// the biggest rung, like the ext's getHighResUrl: 7tv 4x, bttv 3x, ffz 4, twitch 3.0
pub fn hires(url: &str) -> Option<String> {
  rung(url, u32::MAX)
}

// a 7tv avif is its webp (the site's canonicalEmoteUrl): the app decodes webp only, and the server stores
// some refs under the avif. rewrites only what it recognises
pub fn canonical(url: &str) -> String {
  let Some(rest) = url.strip_prefix("https://cdn.7tv.app/emote/") else { return url.into() };
  let Some((id, file)) = rest.split_once('/') else { return url.into() };
  let (name, tail) = file.find(['?', '#']).map_or((file, ""), |i| file.split_at(i));
  match name.strip_suffix(".avif") {
    Some(stem)
      if !id.is_empty() && matches!(stem.strip_suffix("_static").unwrap_or(stem), "1x" | "2x" | "3x" | "4x") =>
    {
      format!("https://cdn.7tv.app/emote/{id}/{stem}.webp{tail}")
    }
    _ => url.into(),
  }
}

// a file heatsync hosts itself (an emote someone uploaded): the site's own address or its cdn mirror, under /uploads/
pub fn own_upload(url: &str) -> bool {
  let Some(h) = host(url) else { return false };
  let rest = &url[8 + h.len()..];
  matches!(h.to_ascii_lowercase().as_str(), "heatsync.org" | "cdn.heatsync.org") && rest.starts_with("/uploads/")
}

// our own server's copy of the original file behind one of our uploads (the cdn mirror's copy or one of its smaller
// `-1x`..`-4x` sizes): the cdn follows a new file minutes late, the original is on heatsync.org at once. None for
// any other address, and for the original itself
pub fn own_original(url: &str) -> Option<String> {
  if !own_upload(url) {
    return None;
  }
  let h = host(url)?;
  let path = &url[8 + h.len() + "/uploads/".len()..];
  let name = path.split(['?', '#']).next()?;
  let (stem, ext) = name.rsplit_once('.')?;
  let id = match stem.rsplit_once('-') {
    Some((id, "1x" | "2x" | "3x" | "4x")) => id,
    _ => stem,
  };
  let ok = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
  if !ok(id) || !ok(ext) {
    return None;
  }
  let original = format!("https://heatsync.org/uploads/{id}.{ext}");
  (original != url).then_some(original)
}

pub fn allowed(url: &str) -> bool {
  if url.len() > MAX_URL || url.bytes().any(|b| b.is_ascii_control() || b == b' ') {
    return false;
  }
  let Some(h) = host(url) else { return false };
  let h = h.to_ascii_lowercase();
  HOSTS.iter().any(|a| h == *a || h.strip_suffix(a).is_some_and(|p| p.ends_with('.')))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn avif_is_its_webp_and_nothing_else_moves() {
    let b = "https://cdn.7tv.app/emote/01ABC";
    assert_eq!(canonical(&format!("{b}/1x.avif")), format!("{b}/1x.webp"));
    assert_eq!(canonical(&format!("{b}/2x_static.avif?v=1")), format!("{b}/2x_static.webp?v=1"));
    for same in [format!("{b}/1x.webp"), format!("{b}/9x.avif"), "https://x.example/1x.avif".into(), b.to_string()] {
      assert_eq!(canonical(&same), same);
    }
  }

  #[test]
  fn our_own_uploads_are_the_site_and_its_mirror_under_uploads() {
    assert!(own_upload("https://cdn.heatsync.org/uploads/a.webp"));
    assert!(own_upload("https://heatsync.org/uploads/emotes/u.webp"));
    assert!(own_upload("https://CDN.HeatSync.org/uploads/a.webp?v=2"));
    for no in [
      "https://cdn.heatsync.org/emotes/a.webp",
      "https://cdn.heatsync.org.evil.com/uploads/a.webp",
      "https://cdn.7tv.app/uploads/a.webp",
      "http://cdn.heatsync.org/uploads/a.webp",
      "https://cdn.heatsync.org",
    ] {
      assert!(!own_upload(no), "{no}");
    }
  }

  #[test]
  fn the_original_on_our_server_stands_behind_every_copy_of_an_upload() {
    let o = Some("https://heatsync.org/uploads/abc_1-Z.webp".to_string());
    for u in [
      "https://cdn.heatsync.org/uploads/abc_1-Z.webp",
      "https://cdn.heatsync.org/uploads/abc_1-Z-2x.webp",
      "https://heatsync.org/uploads/abc_1-Z-1x.webp",
      "https://cdn.heatsync.org/uploads/abc_1-Z-4x.webp?v=2",
    ] {
      assert_eq!(own_original(u), o, "{u}");
    }
    for u in [
      "https://heatsync.org/uploads/abc_1-Z.webp",
      "https://cdn.7tv.app/emote/x/1x.webp",
      "https://cdn.heatsync.org/emotes/a.webp",
      "https://cdn.heatsync.org.evil.test/uploads/a.webp",
      "https://cdn.heatsync.org/uploads/a/b.webp",
      "https://cdn.heatsync.org/uploads/.webp",
    ] {
      assert_eq!(own_original(u), None, "{u}");
    }
  }

  #[test]
  fn allowlist() {
    assert!(allowed("https://cdn.7tv.app/emote/x/1x.webp"));
    assert!(allowed("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0"));
    assert!(allowed("https://cdn.heatsync.org/uploads/a.webp"));
    assert!(!allowed("http://cdn.7tv.app/x"));
    assert!(!allowed("https://kick.com:@evil.com/x"));
    assert!(!allowed("https://user@cdn.7tv.app/x"));
    assert!(!allowed("https://evil7tv.app/x"));
    assert!(!allowed("https://7tv.app.evil.com/x"));
    assert!(!allowed("https://cdn.7tv.app/x\n"));
    assert!(!allowed("https://cdn.7tv.app:8443/x"));
    assert!(allowed("https://d3aqoihi2n8ty8.cloudfront.net/actions/cheer/dark/static/1/1.png"));
    assert!(!allowed("https://evil.cloudfront.net/x.png") && !allowed("https://cloudfront.net/x.png"));
  }

  #[test]
  fn the_big_rung_per_provider() {
    let h = |u| hires(u);
    assert_eq!(
      h("https://cdn.7tv.app/emote/01ABC/1x.webp").as_deref(),
      Some("https://cdn.7tv.app/emote/01ABC/4x.webp")
    );
    assert_eq!(
      h("https://cdn.7tv.app/emote/01ABC/2x.avif").as_deref(),
      Some("https://cdn.7tv.app/emote/01ABC/4x.avif")
    );
    assert_eq!(
      h("https://cdn.betterttv.net/emote/5/1x.webp").as_deref(),
      Some("https://cdn.betterttv.net/emote/5/3x.webp")
    );
    assert_eq!(h("https://cdn.frankerfacez.com/emote/9/1").as_deref(), Some("https://cdn.frankerfacez.com/emote/9/4"));
    assert_eq!(
      h("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0").as_deref(),
      Some("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/3.0")
    );
    // already big, one-file hosts, other hosts, junk
    for u in [
      "https://cdn.7tv.app/emote/01ABC/4x.webp",
      "https://cdn.heatsync.org/e/1x.png",
      "https://evil.example/1x.webp",
      "x",
    ] {
      assert_eq!(h(u), None, "{u}");
    }
    // the rung swap never leaves the allowlist
    assert!(allowed(&h("https://cdn.7tv.app/emote/01ABC/1x.webp").unwrap()));
  }

  // the size a badge is fetched at, by the device px it is drawn at: the smallest file that is that tall
  #[test]
  fn a_badge_takes_the_file_made_for_the_size_it_is_drawn_at() {
    let tw = |n: u32| format!("https://static-cdn.jtvnw.net/badges/v1/6ae7ce40-99e6/{n}");
    let r = |u: &str, px| badge_rung(u, px);
    // twitch: 18 / 36 / 72, from whichever file the list named
    assert_eq!(r(&tw(1), 18), None);
    assert_eq!(r(&tw(1), 19).as_deref(), Some(tw(3).as_str()), "off the made sizes: at least twice as tall");
    assert_eq!(r(&tw(1), 23).as_deref(), Some(tw(3).as_str()));
    assert_eq!(r(&tw(1), 36).as_deref(), Some(tw(2).as_str()), "a made size is drawn 1:1");
    assert_eq!(r(&tw(1), 37).as_deref(), Some(tw(3).as_str()));
    assert_eq!(r(&tw(1), 500).as_deref(), Some(tw(3).as_str()), "the biggest it has");
    assert_eq!(r(&tw(3), 18).as_deref(), Some(tw(1).as_str()), "a 72 for an 18 drawn is the 18");
    assert_eq!(r(&tw(2), 36), None);
    // ffz: 1 / 2 / 4, the badge list and a room's own art
    assert_eq!(
      r("https://cdn.frankerfacez.com/badge/2/1", 40).as_deref(),
      Some("https://cdn.frankerfacez.com/badge/2/4")
    );
    assert_eq!(
      r("https://cdn.frankerfacez.com/room/7/mod/2", 18).as_deref(),
      Some("https://cdn.frankerfacez.com/room/7/mod/1")
    );
    // 7tv: 1x to 4x, the extension and a query kept
    assert_eq!(
      r("https://cdn.7tv.app/badge/01ABC/2x.webp", 23).as_deref(),
      Some("https://cdn.7tv.app/badge/01ABC/3x.webp"),
      "46 tall or more: the 54"
    );
    assert_eq!(
      r("https://cdn.7tv.app/badge/01ABC/2x.webp?v=1", 18).as_deref(),
      Some("https://cdn.7tv.app/badge/01ABC/1x.webp?v=1")
    );
    assert_eq!(
      r("https://cdn.7tv.app/badge/01ABC/2x.webp", 27).as_deref(),
      Some("https://cdn.7tv.app/badge/01ABC/3x.webp")
    );
    assert_eq!(
      r("https://cdn.7tv.app/badge/01ABC/1x.webp", 63).as_deref(),
      Some("https://cdn.7tv.app/badge/01ABC/4x.webp")
    );
    // chatterino: name.png, name2x.png, name3x.png (a tall badge keeps its own shape)
    assert_eq!(
      r("https://fourtf.com/chatterino/badges/topd.png", 23).as_deref(),
      Some("https://fourtf.com/chatterino/badges/topd3x.png")
    );
    assert_eq!(
      r("https://fourtf.com/chatterino/badges/topd3x.png", 18).as_deref(),
      Some("https://fourtf.com/chatterino/badges/topd.png")
    );
    // youtube's member art is cut at any size, twice what is drawn
    assert_eq!(
      r("https://yt3.ggpht.com/abc=s16-c-k-c0x00ffffff-no-rj", 23).as_deref(),
      Some("https://yt3.ggpht.com/abc=s46-c-k-c0x00ffffff-no-rj")
    );
    assert_eq!(r("https://yt3.ggpht.com/abc=s64", 32), None);
    assert_eq!(r("https://yt3.ggpht.com/abc", 32), None);
    // one-file art (kick, bttv's svg), an emote, other hosts, junk: nothing to swap
    for u in [
      "https://files.kick.com/channel_subscriber_badges/1/original",
      "https://cdn.betterttv.net/badges/developer.svg",
      "https://cdn.7tv.app/emote/01ABC/1x.webp",
      "https://heatsync.org/assets/badges/sub/sub-012-18.png",
      "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0",
      "https://evil7tv.app/badge/01ABC/1x.webp",
      "https://cdn.7tv.app/badge/01ABC/9x.webp",
      "https://static-cdn.jtvnw.net/badges/v1/abc/9",
      "x",
    ] {
      assert_eq!(r(u, 36), None, "{u}");
    }
    // the swap never leaves the allowlist
    assert!(allowed(&r(&tw(1), 36).unwrap()));
  }

  // chat's 1x file, asked for at a height: the smallest rung that is that tall, never the same file
  #[test]
  fn the_rung_for_a_height_is_the_next_one_that_is_tall_enough() {
    let r = rung;
    // a big line at 1x display: 56 high
    assert_eq!(
      r("https://cdn.7tv.app/emote/01ABC/1x.webp", 56).as_deref(),
      Some("https://cdn.7tv.app/emote/01ABC/2x.webp")
    );
    assert_eq!(
      r("https://cdn.betterttv.net/emote/5/1x.webp", 56).as_deref(),
      Some("https://cdn.betterttv.net/emote/5/2x.webp")
    );
    assert_eq!(
      r("https://cdn.frankerfacez.com/emote/9/animated/1", 56).as_deref(),
      Some("https://cdn.frankerfacez.com/emote/9/animated/2")
    );
    assert_eq!(
      r("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0", 56).as_deref(),
      Some("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0")
    );
    // 112 high (a 2x display): the one that holds it, and the biggest when none does
    assert_eq!(
      r("https://cdn.7tv.app/emote/01ABC/1x.webp", 112).as_deref(),
      Some("https://cdn.7tv.app/emote/01ABC/4x.webp")
    );
    assert_eq!(
      r("https://cdn.betterttv.net/emote/5/1x.webp", 112).as_deref(),
      Some("https://cdn.betterttv.net/emote/5/3x.webp")
    );
    assert_eq!(
      r("https://cdn.7tv.app/emote/01ABC/1x.webp", 900).as_deref(),
      Some("https://cdn.7tv.app/emote/01ABC/4x.webp")
    );
    // already tall enough, one file only, another host, junk: nothing to swap
    for (u, px) in [
      ("https://cdn.7tv.app/emote/01ABC/2x.webp", 56),
      ("https://cdn.7tv.app/emote/01ABC/4x.webp", 900),
      ("https://cdn.7tv.app/emote/01ABC/1x.webp", 16),
      ("https://cdn.heatsync.org/e/1x.png", 56),
      ("https://kick.com/emotes/37225/fullsize", 56),
      ("https://evil7tv.app/emote/01ABC/1x.webp", 56),
      ("https://cdn.7tv.app/emote/01ABC/10x.webp", 56),
      ("x", 56),
    ] {
      assert_eq!(r(u, px), None, "{u} at {px}");
    }
    // the swap never leaves the allowlist
    assert!(allowed(&r("https://cdn.7tv.app/emote/01ABC/1x.webp", 56).unwrap()));
  }
}
