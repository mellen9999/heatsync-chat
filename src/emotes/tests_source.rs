// the words on an emote's hover card: the site's table (shared/emote-source-label.ts, tests/unit/emote-source-label
// .test.ts) cases as one pure function, and the pools that stamp the scope
use super::block::Scope;
use super::source::{Hint, Input, Pool, Prov, label, of_url};
use super::*;

fn show((p, s): (Option<Prov>, Option<Pool>)) -> String {
  match (p, s) {
    (None, _) => String::new(),
    (Some(p), None) => p.word().into(),
    (Some(p), Some(Pool::Global)) => format!("{} global", p.word()),
    (Some(p), Some(Pool::Channel)) => format!("{} channel", p.word()),
    (Some(p), Some(Pool::Sub)) => format!("{} sub", p.word()),
  }
}

fn say(provider: &str, scope: &str, kind: &str, url: &str) -> String {
  show(label(&Input { provider, scope, kind, url }))
}

fn pool(provider: &str, scope: &str) -> String {
  say(provider, scope, "", "")
}

#[test]
fn a_pool_the_emote_carries_names_provider_and_scope() {
  assert_eq!(pool("twitch", "global"), "twitch global");
  assert_eq!(pool("7tv", "channel"), "7tv channel");
  assert_eq!(pool("7tv", "global"), "7tv global");
  assert_eq!(pool("bttv", "channel"), "bttv channel");
  assert_eq!(pool("ffz", "global"), "ffz global");
  assert_eq!(pool("kick", "channel"), "kick channel");
}

#[test]
fn a_scope_it_does_not_carry_is_left_off_never_guessed() {
  assert_eq!(pool("7tv", ""), "7tv");
  assert_eq!(pool("twitch", ""), "twitch");
  assert_eq!(pool("kick", "somewhere"), "kick");
}

#[test]
fn twitchs_own_set_type_is_the_exact_scope() {
  assert_eq!(say("twitch", "channel", "subscriptions", ""), "twitch sub");
  assert_eq!(pool("subscription", ""), "twitch sub");
  assert_eq!(say("twitch", "", "follower", ""), "twitch channel");
  assert_eq!(say("twitch", "", "bitstier", ""), "twitch channel");
  assert_eq!(say("twitch", "global", "globals", ""), "twitch global");
  assert_eq!(say("twitch", "channel", "hypetrain", ""), "twitch channel");
  assert_eq!(pool("hypetrain", ""), "twitch");
}

#[test]
fn heatsync_youtube_and_emoji_never_take_a_scope() {
  assert_eq!(pool("heatsync", "global"), "heatsync");
  assert_eq!(pool("youtube", "channel"), "youtube");
  assert_eq!(pool("emoji", "global"), "emoji");
}

#[test]
fn an_inventory_emote_is_heatsyncs_unless_its_address_says_whose_it_was() {
  assert_eq!(pool("inventory", ""), "heatsync");
  assert_eq!(say("inventory", "", "", "https://cdn.heatsync.org/uploads/abc-1x.webp"), "heatsync");
  assert_eq!(say("upload", "", "", "/uploads/x.webp"), "heatsync");
  assert_eq!(say("inventory", "", "", "https://cdn.7tv.app/emote/01ABC/2x.webp"), "7tv");
  assert_eq!(say("heatsync", "", "", "https://cdn.betterttv.net/emote/abc/3x"), "bttv");
  assert_eq!(say("inventory", "", "", "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/3.0"), "twitch");
}

#[test]
fn it_knows_nothing_it_was_not_told() {
  assert_eq!(pool("unknown", ""), "");
  assert_eq!(pool("", ""), "");
  assert_eq!(say("", "", "", "https://cdn.7tv.app/emote/x/2x.webp"), "7tv");
}

#[test]
fn the_provider_is_read_off_whole_hosts_only() {
  assert_eq!(of_url("https://cdn.frankerfacez.com/emote/1/2"), Some(Prov::Ffz));
  assert_eq!(of_url("https://files.kick.com/emotes/1/fullsize"), Some(Prov::Kick));
  assert_eq!(of_url("https://example.com/x.png"), None);
  assert_eq!(of_url("https://cdn.7tv.app.evil.example/x"), None);
}

fn url7(id: &str) -> Box<str> {
  format!("https://cdn.7tv.app/emote/{id}/1x.webp").into()
}

fn em(url: Box<str>) -> Emote {
  Emote { url, w: 28, h: 20, zero_width: false, season: None, cw: 0 }
}

fn set(items: &[(&str, Box<str>)]) -> Set {
  items.iter().map(|(n, u)| ((*n).into(), em(u.clone()))).collect()
}

fn twitch_url(id: &str) -> Box<str> {
  super::twitch_url(id).into()
}

// the pools as the app builds them: twitch's globals, the room's 7tv, the global 7tv, one sub and one follower emote
fn world() -> Emotes {
  let mut e = Emotes::default();
  e.set(None, Provider::Twitch, set(&[("Kappa", twitch_url("25"))]));
  e.set(None, Provider::SevenTv, set(&[("OMEGALUL", url7("GLOBAL"))]));
  e.set(Some("room"), Provider::SevenTv, set(&[("Wide", url7("ROOM"))]));
  e.set_subs(set(&[("subHi", twitch_url("301"))]));
  e.set_followers("room", set(&[("follHi", twitch_url("302"))]));
  e
}

fn card(e: &Emotes, url: &str, hint: Hint) -> String {
  show(e.source("room", url, hint))
}

#[test]
fn a_twitch_global_says_twitch_global() {
  let e = world();
  assert_eq!(card(&e, &super::twitch_url("25"), Hint::Found(Scope::Native)), "twitch global");
  // the same picture at another size is the same emote
  assert_eq!(
    card(&e, "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/3.0", Hint::Found(Scope::Native)),
    "twitch global"
  );
  // our own echo is stamped global for a sub emote too: the sets say which it is
  assert_eq!(card(&e, &super::twitch_url("301"), Hint::Found(Scope::Global)), "twitch sub");
  assert_eq!(card(&e, &super::twitch_url("302"), Hint::Found(Scope::Native)), "twitch channel");
}

#[test]
fn a_channel_and_a_global_set_stamp_their_scope() {
  let e = world();
  assert_eq!(card(&e, &url7("ROOM"), Hint::Found(Scope::Channel)), "7tv channel");
  assert_eq!(card(&e, &url7("GLOBAL"), Hint::Found(Scope::Global)), "7tv global");
}

#[test]
fn a_saved_7tv_copy_says_7tv_and_its_pool_never_heatsync() {
  let e = world();
  // a heatsync inventory holding a copy of the room's 7tv emote: it is a 7tv emote there
  assert_eq!(card(&e, &url7("ROOM"), Hint::Found(Scope::Hs)), "7tv channel");
  assert_eq!(card(&e, &url7("GLOBAL"), Hint::Found(Scope::Hs)), "7tv global");
  // one no pool holds: the provider alone, its address is the truth
  assert_eq!(card(&e, &url7("ELSEWHERE"), Hint::Found(Scope::Hs)), "7tv");
}

#[test]
fn a_heatsync_upload_says_heatsync() {
  let e = world();
  assert_eq!(card(&e, "https://cdn.heatsync.org/uploads/abc-1x.webp", Hint::Found(Scope::Hs)), "heatsync");
  // a stranger's picture nobody names, from a non-inventory source, claims no provider
  assert_eq!(card(&e, "https://example.com/x.png", Hint::Found(Scope::Channel)), "");
}

#[test]
fn the_emoji_picker_says_emoji() {
  assert_eq!(card(&Emotes::default(), "😀", Hint::Emoji), "emoji");
}
