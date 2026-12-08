// chat badges: twitch (global + per channel, keyed set/version) and third-party per-user sets
// (ffz, chatterino; 7tv lands with its event api). all images go through the url allowlist
pub mod fetch;
pub mod gql;
pub mod relay;

use std::collections::HashMap;

use crate::model::message::Message;

#[derive(Clone, Debug)]
pub struct Badge {
  pub url: Box<str>,
  // ffz badges are glyphs drawn over a colored tile
  pub bg: Option<u32>,
}

pub type TwitchSet = HashMap<Box<str>, Badge>;

#[derive(Default, Debug)]
pub struct UserBadges {
  pub list: Vec<Badge>,
  pub users: HashMap<u64, Vec<u16>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
  Bttv,
  Ffz,
  Chatterino,
}

#[derive(Default)]
pub struct Badges {
  global: TwitchSet,
  channels: HashMap<Box<str>, TwitchSet>,
  // a channel's own ffz mod / vip art, over twitch's for those two (kept apart: either fetch can land first)
  ffz_room: HashMap<Box<str>, TwitchSet>,
  bttv: UserBadges,
  ffz: UserBadges,
  chatterino: UserBadges,
  // each joined kick channel's subscriber art by months, by slug (sorted by months). kick never falls
  // back to twitch's art: twitch versions are tiers, kick's are months
  kick: HashMap<Box<str>, Vec<(u32, Box<str>)>>,
  // which kick channel each room (a tab's chat key) wears the art of: a line knows its room, not its slug
  kick_rooms: HashMap<Box<str>, Box<str>>,
}

pub fn key(set: &str, version: &str) -> Box<str> {
  format!("{set}/{version}").into()
}

impl Badges {
  pub fn set_twitch(&mut self, channel: Option<&str>, set: TwitchSet) {
    match channel {
      Some(c) => {
        self.channels.insert(c.into(), set);
      }
      None => self.global = set,
    }
  }

  pub fn set_ffz_room(&mut self, channel: &str, set: TwitchSet) {
    self.ffz_room.insert(channel.into(), set);
  }

  pub fn set_kick(&mut self, slug: &str, mut art: Vec<(u32, Box<str>)>) {
    art.sort_by_key(|a| a.0);
    self.kick.insert(slug.into(), art);
  }

  pub fn drop_kick(&mut self, slug: &str) {
    self.kick.remove(slug);
  }

  // rebuilt whole from the tabs (as `Emotes::route_kick`), so an edited or closed tab leaves nothing stale
  pub fn route_kick<'a>(&mut self, rooms: impl IntoIterator<Item = (&'a str, &'a str)>) {
    self.kick_rooms.clear();
    for (room, slug) in rooms {
      self.kick_rooms.entry(room.into()).or_insert_with(|| slug.into());
    }
  }

  // the picture for a sub of `months`: the exact tier, else the nearest lower one (the ext's
  // findNearestKickBadgeVersion); none when the channel has no art that low
  pub fn kick_sub(&self, room: &str, months: u32) -> Option<&str> {
    let art = self.kick.get(self.kick_rooms.get(room)?)?;
    let i = art.partition_point(|a| a.0 <= months);
    art[..i].last().map(|a| &*a.1)
  }

  pub fn drop_channel(&mut self, channel: &str) {
    self.channels.remove(channel);
    self.ffz_room.remove(channel);
  }

  pub fn set_users(&mut self, src: Source, b: UserBadges) {
    match src {
      Source::Bttv => self.bttv = b,
      Source::Ffz => self.ffz = b,
      Source::Chatterino => self.chatterino = b,
    }
  }

  // display order: twitch's own (tag order), then bttv, chatterino, ffz; the three third-party sets behind one
  // switch (`on`)
  pub fn for_message<'a>(&'a self, channel: &str, m: &Message, on: bool) -> Vec<&'a Badge> {
    self.for_badges(channel, &m.badges, m.user_id.parse().ok(), on)
  }

  // the same for a set of twitch badges and a twitch id that are not the line's own (your kick line, wearing
  // the badges your twitch self has in the room)
  pub fn for_badges<'a>(
    &'a self,
    channel: &str,
    badges: &[(Box<str>, Box<str>)],
    uid: Option<u64>,
    on: bool,
  ) -> Vec<&'a Badge> {
    let ch = self.channels.get(channel);
    let room = self.ffz_room.get(channel);
    let mut out: Vec<&Badge> = badges
      .iter()
      .filter_map(|(s, v)| {
        let k = key(s, v);
        room.and_then(|r| r.get(&k)).or_else(|| ch.and_then(|c| c.get(&k))).or_else(|| self.global.get(&k))
      })
      .collect();
    out.extend(self.third_party(uid, on));
    out
  }

  // the bttv, chatterino then ffz badges one chatter holds (none when `on` is off)
  pub fn third_party(&self, uid: Option<u64>, on: bool) -> Vec<&Badge> {
    let mut out = Vec::new();
    if let (true, Some(uid)) = (on, uid) {
      for ub in [&self.bttv, &self.chatterino, &self.ffz] {
        if let Some(ix) = ub.users.get(&uid) {
          out.extend(ix.iter().filter_map(|&i| ub.list.get(i as usize)));
        }
      }
    }
    out
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::{Kind, Platform};

  fn b(url: &str) -> Badge {
    Badge { url: url.into(), bg: None }
  }

  #[test]
  fn channel_overrides_global_then_third_party() {
    let mut bs = Badges::default();
    bs.set_twitch(None, [(key("subscriber", "0"), b("g-sub")), (key("moderator", "1"), b("g-mod"))].into());
    bs.set_twitch(Some("c"), [(key("subscriber", "0"), b("c-sub"))].into());
    bs.set_users(Source::Ffz, UserBadges { list: vec![b("ffz")], users: [(42, vec![0])].into() });
    let mut m = Message::system(0, Platform::Twitch, "x");
    m.kind = Kind::Chat;
    m.user_id = "42".into();
    m.badges =
      vec![("moderator".into(), "1".into()), ("subscriber".into(), "0".into()), ("nope".into(), "1".into())].into();
    let urls: Vec<&str> = bs.for_message("c", &m, true).iter().map(|b| &*b.url).collect();
    assert_eq!(urls, ["g-mod", "c-sub", "ffz"]);
    bs.set_ffz_room("c", [(key("moderator", "1"), b("ffz-mod"))].into());
    let urls: Vec<&str> = bs.for_message("c", &m, true).iter().map(|b| &*b.url).collect();
    assert_eq!(urls, ["ffz-mod", "c-sub", "ffz"], "the channel's ffz mod art wins");
    assert_eq!(&*bs.for_message("other", &m, true)[0].url, "g-mod", "only in its own channel");
    let urls: Vec<&str> = bs.for_message("c", &m, false).iter().map(|b| &*b.url).collect();
    assert_eq!(urls, ["ffz-mod", "c-sub"], "third-party badges off: the channel's own ffz mod art stays");
  }

  #[test]
  fn bttv_badges_come_first_and_one_switch_turns_all_three_off() {
    let mut bs = Badges::default();
    bs.set_users(Source::Bttv, UserBadges { list: vec![b("bttv")], users: [(42, vec![0])].into() });
    bs.set_users(Source::Chatterino, UserBadges { list: vec![b("chat")], users: [(42, vec![0])].into() });
    bs.set_users(Source::Ffz, UserBadges { list: vec![b("ffz")], users: [(42, vec![0])].into() });
    let mut m = Message::system(0, Platform::Twitch, "x");
    m.kind = Kind::Chat;
    m.user_id = "42".into();
    let urls = |m: &Message, on| {
      bs.third_party(m.user_id.parse().ok(), on).iter().map(|b| b.url.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(urls(&m, true), ["bttv", "chat", "ffz"]);
    assert!(urls(&m, false).is_empty(), "off: none of the three");
    m.user_id = "43".into();
    assert!(urls(&m, true).is_empty(), "someone else holds none");
    m.user_id = "x".into();
    assert!(urls(&m, true).is_empty(), "no twitch id, no badge");
  }

  #[test]
  fn kick_sub_art_is_the_nearest_lower_month() {
    let mut bs = Badges::default();
    bs.set_kick("k", vec![(6, "six".into()), (1, "one".into()), (12, "twelve".into())]);
    bs.route_kick([("c", "k")]);
    let at = |m| bs.kick_sub("c", m);
    assert_eq!((at(1), at(5), at(6)), (Some("one"), Some("one"), Some("six")));
    assert_eq!((at(11), at(999)), (Some("six"), Some("twelve")));
    assert_eq!((at(0), bs.kick_sub("other", 3)), (None, None));
  }

  // a kick-only tab `kick:xqc` lays its lines out under room `xqc`; the art follows the room, not the name
  #[test]
  fn kick_art_follows_the_room_and_goes_with_the_kick_channel() {
    let mut bs = Badges::default();
    bs.set_kick("xqc", vec![(1, "x".into())]);
    assert_eq!(bs.kick_sub("xqc", 1), None, "not routed yet");
    bs.route_kick([("forsen", "xqc")]);
    assert_eq!((bs.kick_sub("forsen", 1), bs.kick_sub("xqc", 1)), (Some("x"), None));
    bs.route_kick([("xqc", "xqc")]);
    assert_eq!((bs.kick_sub("forsen", 1), bs.kick_sub("xqc", 1)), (None, Some("x")), "the tab was edited");
    bs.drop_kick("xqc");
    assert_eq!(bs.kick_sub("xqc", 1), None, "left");
  }
}
