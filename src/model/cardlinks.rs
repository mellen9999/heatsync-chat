// where a user card can send you: their heatsync profile, their chatter page (public, no login), and their
// own page on each platform they are known on (the shared card model's nav row, client/card/card-render.js).
// "follow on twitch", "follow on kick" and "subscribe on youtube" are that same page said as what to do there: the
// person follows or subscribes themselves, no follow api, no scope, nothing sent to heatsync.
// every address is built here from names that passed their platform's own rule, never from a server string
use super::card::Info;
use super::ident;
use super::message::Platform;
use crate::i18n::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
  Profile,
  Chatter,
  Page(Platform),
  // the page above, as the thing to do on it
  Follow(Platform),
}

impl Link {
  // the row's words
  pub fn label(self) -> &'static str {
    match self {
      Link::Profile => "app.card.link_profile",
      Link::Chatter => "app.card.link_chatter",
      Link::Page(Platform::Twitch) => "app.card.link_twitch",
      Link::Page(Platform::Kick) => "app.card.link_kick",
      Link::Page(Platform::Youtube) => "app.card.link_youtube",
      Link::Follow(Platform::Twitch) => "app.card.follow_twitch",
      Link::Follow(Platform::Kick) => "app.card.follow_kick",
      Link::Follow(Platform::Youtube) => "app.card.subscribe_youtube",
    }
  }
}

// a youtube name that is a handle, with its one `@`
fn handle(s: &str) -> Option<String> {
  let bare = s.strip_prefix('@').unwrap_or(s);
  ident::yt_handle(bare).then(|| format!("@{bare}"))
}

// the name a platform page is under, for a person the card was opened on (`login`, and a youtube line's channel
// id), else for what heatsync linked to their account. None = no page to offer
fn page_name(p: Platform, login: &str, user_id: &str, own: Platform, info: Option<&Info>) -> Option<String> {
  if p == own {
    let mine = match p {
      Platform::Twitch => ident::twitch_login(login).then(|| login.to_ascii_lowercase()),
      Platform::Kick => Some(login.to_ascii_lowercase()).filter(|l| ident::kick_slug(l)),
      // a channel id names a channel for certain; a display name is not a handle
      Platform::Youtube => {
        ident::yt_channel_id(user_id).then(|| format!("channel/{user_id}")).or_else(|| handle(login))
      }
    };
    if mine.is_some() {
      return mine;
    }
  }
  info?.pages.iter().find(|(q, _)| *q == p).map(|(_, n)| n.to_string())
}

fn seg(s: &str) -> String {
  crate::util::path_seg(s)
}

// the address of one link, or None when the card cannot name it
pub fn url(l: Link, platform: Platform, login: &str, user_id: &str, info: Option<&Info>) -> Option<String> {
  match l {
    Link::Profile => {
      let name = info?.username.as_deref().filter(|n| crate::heatsync::valid_name(n))?;
      Some(format!("{}/profile/{}", crate::net::ORIGIN, seg(name)))
    }
    Link::Chatter => {
      let who = match platform {
        Platform::Twitch => ident::twitch_login(login).then(|| login.to_ascii_lowercase()),
        Platform::Kick => ident::chatter_login(login).then(|| login.to_ascii_lowercase()),
        Platform::Youtube => handle(login),
      }?;
      Some(format!("{}/chatter/{}/{}", crate::net::ORIGIN, platform.name(), seg(&who)))
    }
    Link::Page(p) | Link::Follow(p) => {
      let n = page_name(p, login, user_id, platform, info)?;
      Some(match p {
        Platform::Twitch => format!("https://www.twitch.tv/{}", seg(&n)),
        Platform::Kick => format!("https://kick.com/{}", seg(&n)),
        // `channel/UC…` and `@handle` are youtube's own two address shapes: keep the slash, encode each part
        Platform::Youtube => format!("https://www.youtube.com/{}", n.split('/').map(seg).collect::<Vec<_>>().join("/")),
      })
    }
  }
}

// the rows a card offers, in order: profile, chatter page, then the person's own platform first, then the others,
// then what to do on each of those pages (follow, subscribe) in the same order
pub fn links(platform: Platform, login: &str, user_id: &str, info: Option<&Info>) -> Vec<Link> {
  let mut pages = vec![platform];
  pages.extend([Platform::Twitch, Platform::Kick, Platform::Youtube].into_iter().filter(|p| *p != platform));
  let mut order = vec![Link::Profile, Link::Chatter];
  order.extend(pages.iter().copied().map(Link::Page));
  order.extend([Platform::Twitch, Platform::Kick, Platform::Youtube].into_iter().map(Link::Follow));
  order.into_iter().filter(|l| url(*l, platform, login, user_id, info).is_some()).collect()
}

// a refused line's words for a followers-only room: the way to follow, as `follow on kick: https://kick.com/room`.
// the room is a name that passed its platform's rule or there are no words (youtube has no followers-only mode)
pub fn follow_words(platform: Platform, room: &str) -> Option<String> {
  if platform == Platform::Youtube {
    return None;
  }
  let link = Link::Follow(platform);
  let addr = url(link, platform, room, "", None)?;
  Some(format!("{}: {addr}", t(link.label())))
}

// the other platforms' pages offered right after a heatsync follow: the twitch and kick accounts the card already
// holds (names that passed their platform's rule), never the platform the follow came from. (platform, address)
pub fn offers(info: &Info, from: Platform) -> Vec<(&'static str, String)> {
  [Platform::Twitch, Platform::Kick]
    .into_iter()
    .filter(|p| *p != from)
    .filter_map(|p| url(Link::Page(p), from, "", "", Some(info)).map(|u| (p.name(), u)))
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn info() -> Info {
    Info {
      registered: true,
      username: Some("Alice".into()),
      pages: vec![(Platform::Twitch, "alice_tv".into()), (Platform::Youtube, "@alice".into())],
      ..Info::default()
    }
  }

  #[test]
  fn a_card_names_its_pages_from_validated_names_only() {
    let i = info();
    let got = |l, p, login: &str, uid: &str, i: Option<&Info>| url(l, p, login, uid, i);
    assert_eq!(
      got(Link::Profile, Platform::Twitch, "bob", "", Some(&i)).as_deref(),
      Some("https://heatsync.org/profile/Alice")
    );
    assert_eq!(
      got(Link::Profile, Platform::Twitch, "bob", "", None),
      None,
      "no answer yet / no account: no profile row"
    );
    assert_eq!(
      got(Link::Chatter, Platform::Twitch, "Bob_1", "", None).as_deref(),
      Some("https://heatsync.org/chatter/twitch/bob_1")
    );
    assert_eq!(
      got(Link::Chatter, Platform::Youtube, "@zed", "", None).as_deref(),
      Some("https://heatsync.org/chatter/youtube/%40zed")
    );
    assert_eq!(got(Link::Chatter, Platform::Youtube, "Zed Smith", "", None), None, "a display name is not a handle");
    assert_eq!(
      got(Link::Page(Platform::Twitch), Platform::Twitch, "Bob", "", None).as_deref(),
      Some("https://www.twitch.tv/bob")
    );
    assert_eq!(
      got(Link::Page(Platform::Kick), Platform::Kick, "sov", "1", None).as_deref(),
      Some("https://kick.com/sov")
    );
    // a youtube line's channel id is exact; the card's linked accounts fill the other platforms
    let uc = "UCabcdefghijklmnopqrstuv";
    assert_eq!(
      got(Link::Page(Platform::Youtube), Platform::Youtube, "Zed Smith", uc, None).as_deref(),
      Some(&*format!("https://www.youtube.com/channel/{uc}"))
    );
    assert_eq!(
      got(Link::Page(Platform::Twitch), Platform::Kick, "sov", "1", Some(&i)).as_deref(),
      Some("https://www.twitch.tv/alice_tv")
    );
    assert_eq!(
      got(Link::Page(Platform::Youtube), Platform::Kick, "sov", "1", Some(&i)).as_deref(),
      Some("https://www.youtube.com/%40alice")
    );
    assert_eq!(
      got(Link::Page(Platform::Kick), Platform::Twitch, "bob", "", Some(&i)),
      None,
      "nothing links a kick page"
    );
  }

  #[test]
  fn hostile_names_make_no_row_and_no_address() {
    let mut i = info();
    i.username = Some("a b/../c".into());
    for bad in ["", "a/b", "a b", "a?b", "..", "x\n", "é", &"a".repeat(80)] {
      for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
        let none = Info::default();
        assert_eq!(url(Link::Chatter, p, bad, "", Some(&none)), None, "{bad:?} {p:?}");
        assert_eq!(url(Link::Page(p), p, bad, "UC/../x", Some(&none)), None, "{bad:?} {p:?}");
      }
    }
    assert_eq!(url(Link::Profile, Platform::Twitch, "bob", "", Some(&i)), None, "a name with spaces is no profile");
  }

  #[test]
  fn the_rows_come_in_order_and_only_where_there_is_an_address() {
    let i = info();
    assert_eq!(
      links(Platform::Kick, "sov", "1", Some(&i)),
      [
        Link::Profile,
        Link::Chatter,
        Link::Page(Platform::Kick),
        Link::Page(Platform::Twitch),
        Link::Page(Platform::Youtube),
        Link::Follow(Platform::Twitch),
        Link::Follow(Platform::Kick),
        Link::Follow(Platform::Youtube)
      ]
    );
    assert_eq!(
      links(Platform::Twitch, "bob", "", None),
      [Link::Chatter, Link::Page(Platform::Twitch), Link::Follow(Platform::Twitch)]
    );
  }

  #[test]
  fn a_follow_offers_the_other_platforms_page_and_never_the_one_it_came_from() {
    let pages =
      vec![(Platform::Twitch, "alice_tv".into()), (Platform::Kick, "al-ice".into()), (Platform::Youtube, "@a".into())];
    let i = Info { pages, ..Info::default() };
    assert_eq!(
      offers(&i, Platform::Youtube),
      [("twitch", "https://www.twitch.tv/alice_tv".to_string()), ("kick", "https://kick.com/al-ice".to_string())]
    );
    assert_eq!(offers(&i, Platform::Twitch), [("kick", "https://kick.com/al-ice".to_string())]);
    assert_eq!(offers(&i, Platform::Kick), [("twitch", "https://www.twitch.tv/alice_tv".to_string())]);
    assert!(offers(&Info::default(), Platform::Twitch).is_empty(), "no linked account, no offer");
    let only_yt = Info { pages: vec![(Platform::Youtube, "@a".into())], ..Info::default() };
    assert!(offers(&only_yt, Platform::Kick).is_empty(), "youtube is not offered");
  }

  #[test]
  fn a_weird_linked_name_is_encoded_and_cannot_break_the_address() {
    // the card model drops a hostile name before it is kept; one that slipped through is still one path part
    let bad = Info {
      pages: vec![(Platform::Kick, "a/../b?x=1#y".into()), (Platform::Twitch, "a b%".into())],
      ..Info::default()
    };
    for (_, u) in offers(&bad, Platform::Youtube) {
      let tail = u.strip_prefix("https://kick.com/").or_else(|| u.strip_prefix("https://www.twitch.tv/")).unwrap();
      assert!(!tail.contains(['/', '?', '#', ' ']) && !tail.contains("%%"), "{u}");
    }
  }

  // follow on twitch / follow on kick / subscribe on youtube open the person's own page, for the platforms the card
  // names a page on and no others
  #[test]
  fn a_follow_row_opens_the_own_page_and_only_where_the_card_has_one() {
    let i = info();
    let got = |l, p, login: &str, i: Option<&Info>| url(l, p, login, "", i);
    assert_eq!(
      got(Link::Follow(Platform::Twitch), Platform::Twitch, "Bob", None).as_deref(),
      Some("https://www.twitch.tv/bob")
    );
    assert_eq!(got(Link::Follow(Platform::Kick), Platform::Kick, "sov", None).as_deref(), Some("https://kick.com/sov"));
    assert_eq!(
      got(Link::Follow(Platform::Youtube), Platform::Kick, "sov", Some(&i)).as_deref(),
      Some("https://www.youtube.com/%40alice")
    );
    assert_eq!(got(Link::Follow(Platform::Kick), Platform::Twitch, "bob", Some(&i)), None, "no kick page known");
    assert_eq!(got(Link::Follow(Platform::Twitch), Platform::Twitch, "a/b", None), None, "a hostile name is no row");
    // the same address as the page row, so the two can never disagree
    for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
      assert_eq!(
        got(Link::Follow(p), Platform::Kick, "sov", Some(&i)),
        got(Link::Page(p), Platform::Kick, "sov", Some(&i))
      );
    }
  }

  // a followers-only refusal says where to follow, as words with the address in them (a link in the row)
  #[test]
  fn a_followers_only_refusal_names_the_page_to_follow_on() {
    assert_eq!(follow_words(Platform::Twitch, "Zq7").as_deref(), Some("follow on twitch: https://www.twitch.tv/zq7"));
    assert_eq!(follow_words(Platform::Kick, "zq-7").as_deref(), Some("follow on kick: https://kick.com/zq-7"));
    assert_eq!(follow_words(Platform::Kick, "a/../b"), None);
    assert_eq!(follow_words(Platform::Twitch, ""), None);
    assert_eq!(follow_words(Platform::Youtube, "@zq7"), None, "youtube has no followers-only room");
  }
}
