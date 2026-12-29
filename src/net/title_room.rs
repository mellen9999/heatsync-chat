// a went-live row's streamer's room: heatsync's copy of their channel's emotes (ffz, 7tv, bttv; kick: 7tv)
// and their own heatsync emotes, read once for a row's title (emotes/title.rs). first-party only, two small
// reads, two at a time. an answer that cannot be had is `None`: the title stays on the globals, and a later
// row asks again once the failure is old
use std::sync::OnceLock;

use tokio::sync::Semaphore;

use super::{NetEvent, ORIGIN, Out, owner};
use crate::emotes::title::Room;
use crate::emotes::{Leg, Provider, Set, providers};
use crate::heatsync::senders::parse_owner;
use crate::model::ident;
use crate::model::message::Platform;

// rooms read at once
const AT_ONCE: usize = 2;

// the route and the providers it answers for. None for a key that is no channel name (it goes into a path)
fn channel_url(origin: &str, (p, k): &Leg) -> Option<(String, &'static [Provider])> {
  match p {
    Platform::Twitch => ident::twitch_room(k)
      .then(|| (format!("{origin}/api/channel/{k}/emotes"), &[Provider::Ffz, Provider::SevenTv, Provider::Bttv][..])),
    Platform::Kick => {
      ident::kick_slug(k).then(|| (format!("{origin}/api/channel/{k}/emotes?platform=kick"), &[Provider::SevenTv][..]))
    }
    Platform::Youtube => None,
  }
}

pub fn ask(http: &reqwest::Client, out: &Out, leg: Leg) {
  static LINE: OnceLock<Semaphore> = OnceLock::new();
  let Some((url, asked)) = channel_url(ORIGIN, &leg) else {
    out.send(NetEvent::TitleRoom(leg, None));
    return;
  };
  let (http, to) = (http.clone(), out.clone());
  let task = async move {
    let line = LINE.get_or_init(|| Semaphore::new(AT_ONCE));
    let room = match line.acquire().await {
      Ok(_turn) => read(&http, &url, asked, &leg).await,
      Err(_) => None,
    };
    to.send(NetEvent::TitleRoom(leg, room));
  };
  super::watch("title emotes", task, out.clone());
}

async fn read(http: &reqwest::Client, url: &str, asked: &[Provider], leg: &Leg) -> Option<Room> {
  let v = providers::fetch(http, url).await.ok()?;
  let sets: Vec<(Provider, Set)> = asked.iter().map(|p| (*p, providers::kept(*p, &v, ORIGIN))).collect();
  let own = match owner::url(ORIGIN, leg) {
    Some(u) => providers::fetch(http, &u).await.ok().map(|v| parse_owner(&v, ORIGIN)).unwrap_or_default(),
    None => Set::new(),
  };
  Some(Room::new(own, sets))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_address_names_the_channel_and_its_platform_and_nothing_else() {
    let at = |p, k: &str| channel_url("https://h", &(p, k.into()));
    let (u, asked) = at(Platform::Twitch, "fo_one").unwrap();
    assert_eq!(u, "https://h/api/channel/fo_one/emotes");
    assert_eq!(asked, [Provider::Ffz, Provider::SevenTv, Provider::Bttv]);
    let (u, asked) = at(Platform::Kick, "x-qc").unwrap();
    assert_eq!(u, "https://h/api/channel/x-qc/emotes?platform=kick");
    assert_eq!(asked, [Provider::SevenTv]);
    assert!(at(Platform::Youtube, "UCabc").is_none());
    assert!(at(Platform::Twitch, "../x").is_none());
    assert!(at(Platform::Kick, "a/b").is_none());
  }
}
