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
  assert_eq!(say("heatsync", "global", "", "https://cdn.heatsync.org/uploads/a.webp"), "heatsync");
  assert_eq!(pool("youtube", "channel"), "youtube");
  assert_eq!(pool("emoji", "global"), "emoji");
}

#[test]
fn an_inventory_emote_is_heatsyncs_unless_its_address_says_whose_it_was() {
  assert_eq!(say("inventory", "", "", "https://cdn.heatsync.org/uploads/abc-1x.webp"), "heatsync");
  assert_eq!(say("upload", "", "", "/uploads/x.webp"), "heatsync");
  assert_eq!(say("inventory", "", "", "https://cdn.7tv.app/emote/01ABC/2x.webp"), "7tv");
  assert_eq!(say("heatsync", "", "", "https://cdn.betterttv.net/emote/abc/3x"), "bttv");
  assert_eq!(say("inventory", "", "", "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/3.0"), "twitch");
}

#[test]
fn it_knows_nothing_it_was_not_told() {
  // a claim of heatsync is only a claim: no address that says so, no provider, never heatsync by default
  assert_eq!(pool("inventory", ""), "");
  assert_eq!(pool("heatsync", ""), "");
  assert_eq!(pool("upload", ""), "");
  assert_eq!(say("heatsync", "", "", "https://example.com/x.png"), "");
  assert_eq!(say("inventory", "", "", "https://imgur.com/x.png"), "");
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

// the picture heatsync keeps of another provider's emote: `heatsync.org/e/<provider>/<id>`
fn mirror(p: &str, id: &str) -> String {
  format!("https://heatsync.org/e/{p}/{id}")
}

#[test]
fn heatsyncs_mirror_of_an_emote_is_the_providers_emote() {
  assert_eq!(of_url(&mirror("7tv", "01ABC")), Some(Prov::SevenTv));
  assert_eq!(of_url(&mirror("bttv", "5f1b")), Some(Prov::Bttv));
  assert_eq!(of_url(&mirror("ffz", "9")), Some(Prov::Ffz));
  assert_eq!(of_url(&mirror("twitch", "25")), Some(Prov::Twitch));
  assert_eq!(of_url(&mirror("kick", "4")), Some(Prov::Kick));
  assert_eq!(of_url(&mirror("yt", "abc")), Some(Prov::Youtube));
  assert_eq!(of_url("https://cdn.heatsync.org/e/7tv/01ABC.webp"), Some(Prov::SevenTv));
  assert_eq!(of_url("/e/7tv/01ABC"), Some(Prov::SevenTv));
  // what is literally on our hosts is ours
  for ours in [
    "https://cdn.heatsync.org/uploads/abc-1x.webp",
    "https://heatsync.org/uploads/abc.webp",
    "https://heatsync.org/e/hs/abc",
    "https://heatsync.org/emotes/seed.png",
    "/uploads/x.webp",
  ] {
    assert_eq!(of_url(ours), Some(Prov::Heatsync), "{ours}");
  }
  // no heatsync host, no heatsync label; a look-alike host is nobody's
  assert_eq!(of_url("https://cdn.heatsync.org.evil.example/e/7tv/01ABC"), None);
  assert_eq!(of_url("https://evil.example/e/7tv/01ABC"), None);
  assert_eq!(of_url("https://yt3.ggpht.com/abc=w24-h24"), Some(Prov::Youtube));
}

// the same emote said by a person (its own cdn, found in the room's set) and by a bot (a ticketed or saved copy
// that heatsync serves from its mirror): one word on the card
#[test]
fn a_person_and_a_bot_line_give_the_same_label() {
  let e = world();
  for (person, bot, said) in [
    (url7("ROOM").to_string(), mirror("7tv", "ROOM"), "7tv channel"),
    (url7("GLOBAL").to_string(), mirror("7tv", "GLOBAL"), "7tv global"),
    (url7("ELSEWHERE").to_string(), mirror("7tv", "ELSEWHERE"), "7tv"),
    ("https://cdn.betterttv.net/emote/5f1b/1x.webp".into(), mirror("bttv", "5f1b"), "bttv"),
    ("https://cdn.frankerfacez.com/emote/9/1".into(), mirror("ffz", "9"), "ffz"),
    (super::twitch_url("25"), mirror("twitch", "25"), "twitch global"),
    ("https://files.kick.com/emotes/4/fullsize".into(), mirror("kick", "4"), "kick"),
  ] {
    assert_eq!(card(&e, &person, Hint::Found(Scope::Channel)), said, "person {person}");
    assert_eq!(card(&e, &bot, Hint::Found(Scope::Hs)), said, "bot {bot}");
    assert_eq!(card(&e, &bot, Hint::Unsaid), said, "bot, no stamp {bot}");
  }
}

#[test]
fn an_emote_nothing_names_has_no_provider_whoever_holds_it() {
  let e = world();
  for url in
    ["https://example.com/x.png", "https://heatsync.org.evil.example/uploads/a.webp", "https://cdn.heatsync.org/e/zz/1"]
  {
    let want = if url.contains("cdn.heatsync.org") { "heatsync" } else { "" };
    assert_eq!(card(&e, url, Hint::Found(Scope::Hs)), want, "{url}");
  }
  assert_eq!(card(&e, "https://example.com/x.png", Hint::Unsaid), "");
}

// the ticket's answer for a bot's line, read as the app reads it, then labelled
#[test]
fn a_ticketed_pick_from_a_saved_copy_says_what_the_emote_is() {
  use crate::net::tickets::{Answer, read};
  let v = serde_json::json!({"refs": {
    "claude": {"p": "hs", "id": "9", "url": "/e/7tv/01ABCDEFGHJKMNPQRSTVWXYZ01"},
    "mine": {"p": "hs", "id": "8", "url": "/uploads/mine.webp"},
  }});
  let Answer::Found(picks) = read(&v) else { panic!("found") };
  let say = |n: &str| {
    let (_, url, _) = picks.iter().find(|p| &*p.0 == n).expect("a pick");
    card(&world(), url, Hint::Found(Scope::Hs))
  };
  assert_eq!(say("claude"), "7tv");
  assert_eq!(say("mine"), "heatsync");
}
