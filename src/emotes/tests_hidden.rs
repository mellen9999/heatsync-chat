// a hidden emote is still a word to every read (`find_word` says None), and the line asks `hidden_word` what its
// stub says: the first category the viewer has not switched on, the emote's own size, and nothing while heatsync
// has not yet said what is flagged. a pick on a line (your own included) is a url alone: flagged by that url
use serde_json::json;

use super::resolve::{Sources, find_word, hidden_word};
use super::*;
use crate::emotes::personal::Personal;
use crate::heatsync::content::{ALWAYS, Cat, set_shown, stub_word};
use crate::heatsync::senders::Senders;
use crate::model::message::{Kind, Message, flag};

fn url7(id: &str) -> String {
  format!("https://cdn.7tv.app/emote/{id}/1x.webp")
}

fn emote(id: &str, cw: u8) -> Emote {
  Emote { url: url7(id).into(), w: 28, h: 20, zero_width: false, season: None, cw }
}

// (drawn as a picture, the stub's word and the emote's size)
type Read = (bool, Option<(&'static str, (u16, u16))>);

struct World {
  emotes: Emotes,
  senders: Senders,
  personal: Personal,
}

impl World {
  fn new() -> Self {
    Self { emotes: Emotes::default(), senders: Senders::default(), personal: Personal::default() }
  }

  fn src(&mut self) -> Sources<'_> {
    Sources {
      emotes: &self.emotes,
      senders: &mut self.senders,
      personal: &mut self.personal,
      inventory: true,
      fold: false,
    }
  }

  // (what a read draws, what the stub says and the size it keeps)
  fn read(&mut self, m: &Message, word: &str) -> Read {
    let drawn = find_word(&mut self.src(), "c", m, 0, word.len(), word).is_some();
    let stub = hidden_word(&mut self.src(), "c", m, 0, word.len(), word).map(|h| (h.word, h.dims));
    (drawn, stub)
  }
}

fn said(body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = body.into();
  m
}

#[test]
fn a_stub_says_the_first_category_the_viewer_has_not_switched_on() {
  set_shown([]);
  let (sx, gr, dr, ht, wp) =
    (Cat::Sexual.bit(), Cat::Violence.bit(), Cat::Drugs.bit(), Cat::Hate.bit(), Cat::Weapons.bit());
  assert_eq!(stub_word(sx), Some("sexual"));
  assert_eq!(stub_word(gr), Some("gore"));
  assert_eq!(stub_word(dr), Some("drugs"));
  assert_eq!(stub_word(ht), Some("hate"));
  assert_eq!(stub_word(wp), Some("weapons"));
  assert_eq!(stub_word(ALWAYS), Some("hidden"), "a flag no switch covers: the stub says only that it is hidden");
  assert_eq!(stub_word(sx | gr), Some("sexual"));
  set_shown([(Cat::Sexual, true)]);
  assert_eq!(stub_word(sx | gr), Some("gore"), "the one still hidden");
  assert_eq!(stub_word(sx), None, "nothing hides it");
  assert_eq!(stub_word(0), None);
  assert_eq!(stub_word(crate::heatsync::content::UNREAD | sx), None, "not yet read: loading, a plain word");
  set_shown([]);
}

#[test]
fn a_hidden_emote_is_a_word_to_the_read_and_a_stub_to_the_line() {
  set_shown([]);
  let mut w = World::new();
  w.emotes.set(
    Some("c"),
    Provider::SevenTv,
    [("Lewd".into(), emote("L", Cat::Sexual.bit())), ("Fine".into(), emote("F", 0))].into(),
  );
  w.emotes.set(None, Provider::Bttv, [("Gun".into(), emote("G", Cat::Weapons.bit()))].into());
  let m = said("x");
  assert_eq!(w.read(&m, "Lewd"), (false, Some(("sexual", (28, 20)))), "its own size kept for the box");
  assert_eq!(w.read(&m, "Gun"), (false, Some(("weapons", (28, 20)))), "a global too");
  assert_eq!(w.read(&m, "Fine"), (true, None), "a shown emote is a picture and no stub");
  assert_eq!(w.read(&m, "plain"), (false, None), "a word that is no emote at all");
  assert_eq!(w.read(&m, "Lewd"), (false, Some(("sexual", (28, 20)))), "looking leaves the read as it was");
  set_shown([(Cat::Sexual, true)]);
  assert_eq!(w.read(&m, "Lewd"), (true, None), "switched on: the picture, the stub gone");
  set_shown([]);
}

#[test]
fn an_emote_waiting_for_heatsyncs_flags_stays_a_plain_word() {
  set_shown([]);
  let mut w = World::new();
  w.emotes.arrived(Some("c"), Provider::SevenTv, [("Held".into(), emote("H", 0))].into());
  assert_eq!(w.read(&said("x"), "Held"), (false, None), "loading is not hidden");
  w.emotes.stamp(
    "c",
    providers::flags(&json!({"emotes": [
      {"provider": "7tv", "url": url7("H"), "cw_cats": ["drugs"]}
    ]})),
  );
  assert_eq!(w.read(&said("x"), "Held"), (false, Some(("drugs", (28, 20)))), "now it is known");
}

// a pick is a url alone: heatsync's flag on that picture is read at the draw, so a switch turned off after the
// send hides it, on your own line as on anyone's
#[test]
fn a_pick_is_hidden_by_what_heatsync_flags_its_picture_as() {
  set_shown([(Cat::Sexual, true)]);
  let mut w = World::new();
  w.emotes.stamp(
    "c",
    providers::flags(&json!({"emotes": [
      {"provider": "7tv", "url": url7("LEWD"), "cw_cats": ["sexual"]}
    ]})),
  );
  let mut own = said("pick");
  own.flags |= flag::OWN;
  own.extra().picks = Box::new([("pick".into(), url7("LEWD").into(), false)]);
  assert_eq!(w.read(&own, "pick"), (true, None), "shown while the switch is on");
  set_shown([]);
  assert_eq!(w.read(&own, "pick"), (false, Some(("sexual", (0, 0)))), "switched off later: hidden");
  let mut clean = said("pick");
  clean.extra().picks = Box::new([("pick".into(), url7("OTHER").into(), false)]);
  assert_eq!(w.read(&clean, "pick"), (true, None), "a picture nothing is known of draws");
}
