// flagged third-party emotes in a twitch room and in 7tv personal sets: 7tv's own flag read off the provider's
// answer, heatsync's scanner flags stamped on by emote id, and every read of a set skipping what the viewer hides,
// so a switch flipped either way takes effect on the next draw with nothing read again
use serde_json::{Value, json};

use super::*;
use crate::heatsync::content::{ALWAYS, Cat, set_shown};
use crate::model::message::Platform;

const SEXUAL: u64 = 1 << 16;

fn stv(name: &str, id: &str, entry: u64, own: u64) -> Value {
  json!({"name": name, "flags": entry, "data": {"flags": own, "host": {"url": format!("//cdn.7tv.app/emote/{id}"), "files": []}}})
}

fn e(url: &str) -> Emote {
  Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 }
}

// heatsync's copy of a channel, as `/api/channel/<login>/emotes` answers it
fn copy(rows: Value) -> Value {
  json!({ "emotes": rows })
}

#[test]
fn seventvs_own_sexual_flag_is_read_and_the_set_entrys_bit_is_not() {
  let v = json!({"emotes": [
    stv("agagao", "01KK2NC0BQ", 0, SEXUAL),
    stv("Override", "01OVERRIDE", SEXUAL, 0),
    stv("Clean", "01CLEAN", 0, 256),
  ]});
  let s = providers::seventv(&v);
  assert_eq!(s["agagao"].cw, Cat::Sexual.bit(), "the emote's own data.flags bit 16");
  assert_eq!(s["Override"].cw, 0, "bit 16 of a set entry's flags is 7tv's override-twitch-global, not a flag");
  assert_eq!(s["Clean"].cw, 0);
  assert!(s["Clean"].zero_width);
  // a live add and a personal set are read the same way
  let add = json!({"id": "01KK2NC0BQ", "name": "agagao", "data": {"flags": SEXUAL, "host": {"files": []}}});
  assert_eq!(live::emote_of(&add).unwrap().2.cw, Cat::Sexual.bit());
  let set = json!({"id": "S1", "emotes": [{"id": "01KK2NC0BQ", "name": "agagao", "data": {"flags": SEXUAL}}]});
  assert_eq!(entitle::set_emotes(&set, "S1").unwrap()["agagao"].cw, Cat::Sexual.bit());
}

#[test]
fn heatsyncs_flags_are_read_by_provider_and_emote_id() {
  let f = providers::flags(&copy(json!([
    {"name": "WHYGOD", "provider": "7tv", "url": "https://cdn.7tv.app/emote/01F5PD4F50/2x.webp", "cw_cats": ["sexual"]},
    {"name": "agagao", "provider": "7tv", "url": "https://cdn.7tv.app/emote/01KK2NC0BQ/1x.webp", "nsfw": true, "cw_cats": ["sexual"]},
    {"name": "Bt", "provider": "bttv", "url": "https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x", "cw_cats": ["drugs", "hate"]},
    {"name": "Fz", "provider": "ffz", "url": "https://cdn.frankerfacez.com/emote/9/animated/2", "cw_cats": ["gore"]},
    {"name": "Never", "provider": "ffz", "url": "https://cdn.frankerfacez.com/emote/10/2", "cw_cats": ["csam"]},
    {"name": "Clean", "provider": "7tv", "url": "https://cdn.7tv.app/emote/01CLEAN/1x.webp", "cw_cats": []},
    {"name": "Odd", "provider": "7tv", "url": "https://cdn.7tv.app/emote/../x/1x.webp", "cw_cats": ["sexual"]},
    {"name": "Kick", "provider": "kick", "url": "https://files.kick.com/emotes/1/fullsize", "cw_cats": ["sexual"]},
    {"name": "NoUrl", "provider": "7tv", "cw_cats": ["sexual"]},
    "junk", 7
  ])));
  let at = |p, id: &str| f.get(&p).and_then(|m| m.get(id)).copied();
  assert_eq!(at(Provider::SevenTv, "01F5PD4F50"), Some(Cat::Sexual.bit()));
  assert_eq!(at(Provider::SevenTv, "01KK2NC0BQ"), Some(Cat::Sexual.bit()));
  assert_eq!(at(Provider::Bttv, "5f1b0186cf6d2144653d2970"), Some(Cat::Drugs.bit() | Cat::Hate.bit()));
  assert_eq!(at(Provider::Ffz, "9"), Some(Cat::Violence.bit()));
  assert_eq!(at(Provider::Ffz, "10"), Some(ALWAYS));
  let held: usize = f.values().map(HashMap::len).sum();
  assert_eq!(held, 5, "clean rows, bad ids, other providers and junk are not kept");
  for junk in [json!(null), json!({}), json!({"emotes": 5}), json!([1])] {
    assert!(providers::flags(&junk).is_empty());
  }
  assert_eq!(providers::emote_id("https://cdn.frankerfacez.com/emote/128054/1"), Some("128054"));
  assert_eq!(providers::emote_id("https://cdn.betterttv.net/emote/5f1b/1x.webp"), Some("5f1b"));
  assert_eq!(providers::emote_id("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0"), None);
}

// gap 4: a twitch room's bttv / ffz / 7tv sets came straight from the providers with no flag, so a scanner-flagged
// emote drew for everyone. heatsync's flags stamp them whichever lands first, and a live 7tv add is stamped too.
// until they land (or if heatsync cannot say) the provider's set is held: words, never pictures
#[test]
fn a_twitch_rooms_sets_are_held_until_heatsyncs_flags_land_then_stamped_whichever_comes_first() {
  set_shown([]);
  let mut em = Emotes::default();
  let flags = providers::flags(&copy(json!([
    {"provider": "bttv", "url": "https://cdn.betterttv.net/emote/B1/1x", "cw_cats": ["sexual"]},
    {"provider": "ffz", "url": "https://cdn.frankerfacez.com/emote/2/1", "cw_cats": ["drugs"]},
    {"provider": "7tv", "url": "https://cdn.7tv.app/emote/LIVE/1x.webp", "cw_cats": ["hate"]},
  ])));
  em.arrived(Some("c"), Provider::Bttv, [("Dog".into(), e("https://cdn.betterttv.net/emote/B1/1x.webp"))].into());
  em.arrived(Some("c"), Provider::SevenTv, [("Ok".into(), e("https://cdn.7tv.app/emote/OK/1x.webp"))].into());
  assert!(em.channel_on("c", Platform::Twitch, "Dog").is_none(), "before heatsync answers, nothing is drawn");
  assert!(em.channel_on("c", Platform::Twitch, "Ok").is_none(), "not even the clean one: it cannot be told apart yet");
  assert!(em.channel_all("c", Platform::Twitch).is_empty(), "and nothing is offered to tab or the picker");
  em.stamp("c", flags);
  assert!(em.channel_on("c", Platform::Twitch, "Dog").is_none(), "stamped on what was there");
  assert!(em.channel_on("c", Platform::Twitch, "Ok").is_some(), "the clean one is released");
  em.arrived(Some("c"), Provider::Ffz, [("Joint".into(), e("https://cdn.frankerfacez.com/emote/2/1"))].into());
  assert!(em.channel_on("c", Platform::Twitch, "Joint").is_none(), "and on a set that comes after");
  let add = live::Delta { add: vec![("LIVE".into(), "Late".into(), e(&url7("LIVE")))], ..Default::default() };
  assert!(em.patched("c", &add));
  assert!(em.channel_on("c", Platform::Twitch, "Late").is_none(), "and on a live add");
  // another channel's flags are its own: heatsync has not said anything of it yet
  em.arrived(Some("d"), Provider::Bttv, [("Dog".into(), e("https://cdn.betterttv.net/emote/B1/1x.webp"))].into());
  assert!(em.channel_on("d", Platform::Twitch, "Dog").is_none());
  em.drop_channel("c");
  em.arrived(Some("c"), Provider::Bttv, [("Dog".into(), e("https://cdn.betterttv.net/emote/B1/1x.webp"))].into());
  assert!(em.channel_on("c", Platform::Twitch, "Dog").is_none(), "a closed channel's flags go with it");
}

// the same gap on the globals: 7tv, bttv and ffz's global sets came straight from the providers with no flag, so a
// scanner-flagged global drew for everyone. they are held until heatsync's catalog has said what it flags, then
// stamped, whichever lands first
#[test]
fn the_global_sets_are_held_until_heatsyncs_catalog_lands_then_stamped_whichever_comes_first() {
  set_shown([]);
  let mut em = Emotes::default();
  let flags = providers::flags(&copy(json!([
    {"provider": "7tv", "url": "https://cdn.7tv.app/emote/BAD7/2x.webp", "cw_cats": ["sexual"]},
    {"provider": "bttv", "url": "https://cdn.betterttv.net/emote/B1/3x.webp", "cw_cats": ["drugs"]},
    {"provider": "ffz", "url": "https://cdn.frankerfacez.com/emote/2/2", "cw_cats": ["gore"]},
    {"provider": "7tv", "url": "https://cdn.7tv.app/emote/CLEAN7/2x.webp"},
  ])));
  em.arrived(None, Provider::SevenTv, [("Bad".into(), e(&url7("BAD7"))), ("Fine".into(), e(&url7("CLEAN7")))].into());
  em.arrived(None, Provider::Bttv, [("Dog".into(), e("https://cdn.betterttv.net/emote/B1/1x.webp"))].into());
  assert!(em.global("Fine").is_none() && em.global("Bad").is_none(), "before the catalog answers nothing is drawn");
  assert!(em.global_all().is_empty() && em.global_entries().is_empty(), "nor offered to tab or the picker");
  em.stamp_global(flags);
  assert!(em.global("Fine").is_some(), "the clean one is released");
  assert!(em.global("Bad").is_none() && em.global("Dog").is_none(), "the flagged ones stay words");
  em.arrived(None, Provider::Ffz, [("Gore".into(), e("https://cdn.frankerfacez.com/emote/2/1"))].into());
  assert!(em.global("Gore").is_none(), "and a set that comes after is stamped on arrival");
  set_shown([(Cat::Sexual, true), (Cat::Drugs, true), (Cat::Violence, true)]);
  assert!(
    em.global("Bad").is_some() && em.global("Dog").is_some() && em.global("Gore").is_some(),
    "a switch frees them"
  );
  set_shown([]);
  // heatsync that cannot say (no answer, so no stamp) shows nothing, never everything
  let mut silent = Emotes::default();
  silent.arrived(None, Provider::SevenTv, [("Fine".into(), e(&url7("CLEAN7")))].into());
  assert!(silent.global("Fine").is_none());
  // twitch's own globals carry no scan to wait for
  silent.arrived(
    None,
    Provider::Twitch,
    [("LUL".into(), e("https://static-cdn.jtvnw.net/emoticons/v2/425618/default/dark/1.0"))].into(),
  );
  assert!(silent.global("LUL").is_some());
}

// a live add before the flags land is held with the rest, and released with them
#[test]
fn a_live_add_before_the_flags_is_held_and_released_with_them() {
  set_shown([]);
  let mut em = Emotes::default();
  let add = live::Delta { add: vec![("NEW".into(), "Fresh".into(), e(&url7("NEW")))], ..Default::default() };
  assert!(em.patched("c", &add));
  assert!(em.channel_on("c", Platform::Twitch, "Fresh").is_none());
  em.stamp("c", providers::flags(&copy(json!([]))));
  assert!(em.channel_on("c", Platform::Twitch, "Fresh").is_some(), "an empty answer is a real one: nothing flagged");
}

// what no switch covers never shows, whatever it is called
#[test]
fn a_category_no_switch_covers_is_never_shown() {
  set_shown([(Cat::Sexual, true), (Cat::Violence, true), (Cat::Weapons, true), (Cat::Drugs, true), (Cat::Hate, true)]);
  for name in ["csam", "self_harm", "scam", "spam", "a_future_one"] {
    let row = json!({ "cw_cats": [name] });
    assert!(crate::heatsync::content::emote_hidden(&row), "{name}");
  }
  set_shown([]);
}

fn url7(id: &str) -> String {
  format!("https://cdn.7tv.app/emote/{id}/1x.webp")
}

// every read skips a hidden emote, and the switch decides at the read: flipped on, the same set shows it
#[test]
fn every_read_of_a_room_skips_what_the_viewer_hides_and_a_flip_shows_it_at_once() {
  set_shown([]);
  let mut em = Emotes::default();
  let flagged = |url: &str| Emote { cw: Cat::Sexual.bit(), ..e(url) };
  em.set(Some("c"), Provider::SevenTv, [("Dog".into(), flagged(&url7("D"))), ("Ok".into(), e(&url7("O")))].into());
  em.set(Some("c"), Provider::Bttv, [("Dog".into(), e("https://cdn.betterttv.net/emote/B/1x.webp"))].into());
  em.set(None, Provider::SevenTv, [("GDog".into(), flagged(&url7("G")))].into());
  let room = |em: &Emotes| {
    let mut n: Vec<String> = em.channel_entries("c", Platform::Twitch).iter().map(|x| x.0.to_string()).collect();
    n.sort();
    n
  };
  assert_eq!(
    &*em.channel_on("c", Platform::Twitch, "Dog").unwrap().url,
    "https://cdn.betterttv.net/emote/B/1x.webp",
    "a hidden emote is not there: the name falls to a clean one, as if 7tv had none"
  );
  assert_eq!(room(&em), ["Dog", "Ok"]);
  assert_eq!(em.channel_all("c", Platform::Twitch).len(), 2, "the hidden copy is not offered to tab or the picker");
  assert!(em.global("GDog").is_none() && em.global_all().is_empty() && em.global_entries().is_empty());
  assert!(em.global_fold("gdog").is_none());
  assert!(em.room_fold("c", Platform::Twitch, "ok", true).is_some());
  set_shown([(Cat::Sexual, true)]);
  em.drop_fold();
  assert_eq!(
    &*em.channel_on("c", Platform::Twitch, "Dog").unwrap().url,
    url7("D"),
    "shown: 7tv's again, as the law says"
  );
  assert!(em.global("GDog").is_some() && em.global_fold("gdog").is_some());
  assert_eq!(em.channel_all("c", Platform::Twitch).len(), 3);
  set_shown([]);
}

// a kick or youtube room and a streamer's own set come from heatsync with their flags: held, never drawn, and shown
// once the switch is on, with nothing read again
#[test]
fn a_streamers_and_a_legs_flagged_emotes_wait_for_the_switch() {
  set_shown([]);
  let mut em = Emotes::default();
  let kick: Leg = (Platform::Kick, "k".into());
  em.route_owner([("room", &[kick.clone()][..])]);
  let rows = json!({"emotes": [
    {"name": "Nsfw", "url": "https://cdn.7tv.app/emote/N/1x.webp", "provider": "7tv", "nsfw": true},
    {"name": "Fine", "url": "https://cdn.7tv.app/emote/F/1x.webp", "provider": "7tv"},
  ]});
  em.set_owner(kick.clone(), crate::heatsync::senders::parse_owner(&rows, "https://h"));
  em.set_leg(kick, vec![(Provider::SevenTv, providers::kept(Provider::SevenTv, &rows, "https://h"))]);
  assert!(
    em.owner_on("room", Platform::Kick, "Nsfw").is_none() && em.owner_on("room", Platform::Kick, "Fine").is_some()
  );
  assert!(em.channel_on("room", Platform::Kick, "Nsfw").is_none());
  assert_eq!(em.owner_all("room", Platform::Kick).len(), 1);
  set_shown([(Cat::Sexual, true)]);
  assert!(
    em.owner_on("room", Platform::Kick, "Nsfw").is_some() && em.channel_on("room", Platform::Kick, "Nsfw").is_some()
  );
  set_shown([]);
}

// a 7tv personal set: the sender's own flagged emote never draws on their line, and is not in their own picker
#[test]
fn a_flagged_personal_emote_is_skipped_on_every_read() {
  set_shown([]);
  let mut p = personal::Personal::default();
  p.set_on(true);
  p.apply(personal::Ev::Grant { users: vec![5], set: "S".into() });
  let set = json!({"id": "S", "emotes": [
    {"id": "01KK2NC0BQ", "name": "agagao", "data": {"flags": SEXUAL}},
    {"id": "01CLEAN", "name": "Clean", "data": {"flags": 0}},
  ]});
  p.apply(personal::Ev::Set("S".into(), entitle::set_emotes(&set, "S").unwrap()));
  assert!(p.peek(5, "agagao").is_none() && p.peek(5, "Clean").is_some());
  assert!(p.peek_as(5, "AGAGAO", true).is_none());
  assert_eq!(p.entries(5).iter().map(|x| x.0).collect::<Vec<_>>(), ["Clean"]);
  set_shown([(Cat::Sexual, true)]);
  p.drop_fold();
  assert!(p.peek(5, "agagao").is_some() && p.peek_as(5, "AGAGAO", true).is_some());
  set_shown([]);
}
