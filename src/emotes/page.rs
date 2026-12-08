// where an emote lives on its provider's own site (ext openEmoteCtxMenu: open on 7tv / bttv / ffz): read off
// the picture's cdn url, so the page is the emote's exact id and never a search by name. the ids are the
// ones block.rs already trusts (letters, digits and a few url-safe marks), the pages are built here
use super::block::id_after;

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
}
