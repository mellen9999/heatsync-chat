// where an emote lives on its provider's own site (ext openEmoteCtxMenu: open on 7tv / bttv / ffz): read off
// the picture's cdn url, so the page is the emote's exact id and never a search by name. the ids are the
// ones block.rs already trusts (letters, digits and a few url-safe marks), the pages are built here
use super::block::{Scope, emote_hash, id_after};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Site {
  SevenTv,
  Bttv,
  Ffz,
}

// the emote's page, None for a picture that is not one of these three's (heatsync, twitch, kick)
pub fn page(url: &str) -> Option<(Site, String)> {
  let id = |host, marker| id_after(url, host, marker);
  if let Some(i) = id("cdn.7tv.app", "emote/") {
    return Some((Site::SevenTv, format!("https://7tv.app/emotes/{i}")));
  }
  if let Some(i) = id("cdn.betterttv.net", "emote/") {
    return Some((Site::Bttv, format!("https://betterttv.com/emotes/{i}")));
  }
  id("cdn.frankerfacez.com", "emote/").map(|i| (Site::Ffz, format!("https://www.frankerfacez.com/emoticon/{i}")))
}

// the page heatsync serves for an emote, who uses it (the site's emote menu: `/search/emotes/<hash>`). the hash is
// the sha256 the server files the picture under; twitch's own emotes are filed by id, which no page serves, so
// they have none (the site's rule too: a row only for a 64-hex hash)
pub fn heatsync(url: &str) -> Option<String> {
  let hash = emote_hash(url, Scope::Hs);
  let hex = hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
  hex.then(|| format!("{}/search/emotes/{hash}", crate::net::ORIGIN))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn each_providers_picture_names_its_page() {
    assert_eq!(
      page("https://cdn.7tv.app/emote/01F6MQ33FG000FFJ97ZB8MWDBY/2x.webp"),
      Some((Site::SevenTv, "https://7tv.app/emotes/01F6MQ33FG000FFJ97ZB8MWDBY".into()))
    );
    assert_eq!(
      page("https://cdn.betterttv.net/emote/54fa8f1401e468494b85b537/1x"),
      Some((Site::Bttv, "https://betterttv.com/emotes/54fa8f1401e468494b85b537".into()))
    );
    assert_eq!(
      page("https://cdn.frankerfacez.com/emote/28138/1"),
      Some((Site::Ffz, "https://www.frankerfacez.com/emoticon/28138".into()))
    );
  }

  #[test]
  fn anything_else_has_no_page_and_a_lookalike_host_is_not_one() {
    for u in [
      "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0",
      "https://cdn.heatsync.org/e/abc",
      "https://cdn.7tv.app.evil.example/emote/ABC/1x.webp",
      "http://cdn.7tv.app/emote/ABC/1x.webp",
      "https://evil.example/cdn.7tv.app/emote/ABC/1x.webp",
      "https://cdn.7tv.app/emote//1x.webp",
      "https://cdn.7tv.app/emote/a b/1x.webp",
    ] {
      assert_eq!(page(u), None, "{u}");
    }
  }

  // the page heatsync serves for an emote, who uses it (`/search/emotes/<sha256 of the normalised address>`):
  // for any picture whose hash is the server's sha, never for twitch's own (filed by id, never persisted there)
  #[test]
  fn an_emote_heatsync_holds_has_a_page_by_its_hash() {
    // the sha the server files this picture under (the block tests hold the same value, computed with python)
    let tv = "https://cdn.7tv.app/emote/01ABC/1x.webp";
    assert_eq!(
      heatsync(tv),
      Some(
        "https://heatsync.org/search/emotes/b77bff3d9068dbd6ac26734d183ecb9480e63250de106a79ab1c317d0360dc65".into()
      )
    );
    // a first-party address hashes as its path, so the cdn and the site are one emote
    assert_eq!(heatsync("https://cdn.heatsync.org/uploads/a.webp"), heatsync("https://heatsync.org/uploads/a.webp"));
    // twitch's own emote is filed by its id: no page
    assert_eq!(heatsync("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0"), None);
  }
}
