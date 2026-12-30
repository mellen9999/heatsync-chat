// a twitch channel's 7tv, bttv and ffz emotes: one retrying task per provider, and heatsync's copy of what
// each last said standing in while one is down. a kick or youtube channel's: heatsync's read of them
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::mpsc;

use super::{NetEvent, ORIGIN, Out, provider_name, retry, seventv};
use crate::badges;
use crate::emotes::{Leg, Provider, Set, providers};
use crate::model::ident;
use crate::model::message::Platform;

// the providers that know a channel on each platform (the server asks the same ones): 7tv by a kick
// channel's kick id, 7tv and bttv by a youtube channel's id. ffz is twitch only
const KICK: [Provider; 1] = [Provider::SevenTv];
const YOUTUBE: [Provider; 2] = [Provider::SevenTv, Provider::Bttv];
// a handle's channel id is asked for this many times: the feed connecting asks again
const RESOLVE_TRIES: u32 = 3;
// heatsync's resolve is rationed (ten calls, one more every six seconds, per address) and every tab of a
// youtube handle asks at start: they take turns, six at once and then one in six seconds
static RESOLVE_LINE: retry::Pace = retry::Pace::new(6, std::time::Duration::from_secs(6));

// the `Open` key of a channel's read: no twitch login and no `owner:` read can spell it
fn leg_key(leg: &Leg) -> String {
  format!("emotes:{}:{}", leg.0.name(), leg.1)
}

// heatsync's read of a kick or youtube channel's third-party emotes, and the providers it asks. the ids
// 7tv and bttv know such a channel by are heatsync's to look up: a kick channel goes by its address, a
// youtube one by its channel id only (a tab opened by @handle has none to give). None = nothing to ask
fn leg_url(origin: &str, (p, k): &Leg) -> Option<(String, &'static [Provider])> {
  let (ok, asked): (bool, &[Provider]) = match p {
    Platform::Kick => (ident::kick_slug(k), &KICK),
    Platform::Youtube => (ident::yt_channel_id(k), &YOUTUBE),
    Platform::Twitch => (false, &[]),
  };
  ok.then(|| (format!("{origin}/api/channel/{k}/emotes?platform={}", p.name()), asked))
}

// a youtube tab opened by `@handle` has no channel id, and 7tv and bttv know a youtube channel by nothing
// else. heatsync's resolve names the id of the stream that handle is live on
fn handle_url(origin: &str, (p, k): &Leg) -> Option<String> {
  let name = k.strip_prefix('@')?;
  let ok = *p == Platform::Youtube && ident::relay_key(name) && !name.contains('@');
  ok.then(|| format!("{origin}/api/youtube/resolve?url=https%3A%2F%2Fwww.youtube.com%2F%40{name}%2Flive"))
}

// the id in that answer: a real one, or none (not live, an older server, an answer naming something else)
fn live_id(v: &serde_json::Value) -> Option<Box<str>> {
  v.get("channelId").and_then(serde_json::Value::as_str).filter(|c| ident::yt_channel_id(c)).map(Into::into)
}

// heatsync could not reach a provider for this answer: `degraded` (it holds a copy, or nothing), `missing`
// (the providers it has nothing for). not a whole answer: an empty list here is not "the channel has none"
fn held(v: &serde_json::Value) -> bool {
  let missing = v.get("missing").and_then(serde_json::Value::as_array).is_some_and(|m| !m.is_empty());
  missing || v.get("degraded").and_then(serde_json::Value::as_bool) == Some(true)
}

// the sets of the providers asked out of heatsync's answer, and whether it is held (a partial answer: the
// sets are what heatsync could give, a provider's copy included)
fn answer(v: &serde_json::Value, asked: &[Provider]) -> (Vec<(Provider, Set)>, bool) {
  (asked.iter().map(|p| (*p, providers::kept(*p, v, ORIGIN))).collect(), held(v))
}

// `on`: read a kick or youtube channel's 7tv and bttv emotes, until they arrive or no tab is the channel
// any more; asked again, the newer read takes over. off: stop asking. a kick line draws its own channel's
// 7tv emotes from this, as kick viewers with 7tv see them; before it, a kick or youtube room had none
// a youtube tab opened by `@handle` learns its channel id first (handle_url): it had no emotes at all
pub(super) fn leg(http: &reqwest::Client, open: &retry::Open, out: &Out, leg: Leg, on: bool) {
  let key = leg_key(&leg);
  if !on {
    return open.part(&key);
  }
  let (direct, by_handle) = (leg_url(ORIGIN, &leg), handle_url(ORIGIN, &leg));
  if direct.is_none() && by_handle.is_none() {
    return;
  }
  let (http, tab, to) = (http.clone(), open.join(&key), out.clone());
  let read = async move {
    let what = format!("{}'s {} emotes", leg.1, leg.0.name());
    let found = match (direct, by_handle) {
      (Some(d), _) => Some(d),
      // not live (heatsync answers 404, read as nothing) or no id in the answer: nothing to ask by. the
      // app asks again when the feed connects, which is when there are lines to draw
      (None, Some(u)) => retry::until_n(
        &to,
        &what,
        RESOLVE_TRIES,
        || tab.alive(),
        || async {
          RESOLVE_LINE.turn().await;
          providers::fetch(&http, &u).await
        },
      )
      .await
      .and_then(|v| live_id(&v))
      .and_then(|uc| leg_url(ORIGIN, &(Platform::Youtube, uc))),
      (None, None) => None,
    };
    let Some((url, asked)) = found else { return };
    let held = AtomicBool::new(false);
    let ask = || async {
      held.store(false, Ordering::Relaxed);
      let v = providers::fetch(&http, &url).await?;
      let (sets, partial) = answer(&v, asked);
      if !partial {
        return Ok(sets);
      }
      // a provider was not answering heatsync: its copy of what that one last said goes up now (nothing,
      // where it has none: what is drawn stays), and heatsync is asked again until the answer is whole
      let have: Vec<(Provider, Set)> = sets.into_iter().filter(|s| !s.1.is_empty()).collect();
      held.store(true, Ordering::Relaxed);
      if !have.is_empty() && tab.alive() {
        to.send(NetEvent::LegEmotes(leg.clone(), have));
      }
      Err("a provider was not answering heatsync".to_owned())
    };
    let Some(sets) = retry::until_held(&to, &what, || tab.alive(), &held, ask).await else { return };
    to.send(NetEvent::LegEmotes(leg.clone(), sets.clone()));
    // the room's own edits come in while the tab is open: heatsync's copy is read again, and what changed replaces
    let salt = format!("{}:{}", leg.0.name(), leg.1);
    retry::every(
      || tab.alive(),
      |ok| retry::reread(&salt, ok),
      retry::room_key(leg.0.name(), &leg.1, "").map(|k| retry::wake_of(&k)),
      sets,
      |last| {
        let (http, url, leg, to) = (http.clone(), url.clone(), leg.clone(), to.clone());
        async move { reread_leg(&http, &url, asked, &leg, &to, last).await }
      },
    )
    .await;
  };
  super::watch("channel emotes", read, out.clone());
}

// one provider's emotes for a channel out of heatsync's copy. None when there is nothing to stand in: the
// copy did not answer, or holds none of that provider's (a channel nobody opened on heatsync has no copy)
async fn kept_emotes(http: &reqwest::Client, ch: &str, p: Provider) -> Option<Set> {
  let v = providers::fetch(http, &providers::kept_url(ORIGIN, ch)?).await.ok()?;
  Some(providers::kept(p, &v, ORIGIN)).filter(|s| !s.is_empty())
}

// heatsync's flags on a twitch channel's 7tv, bttv and ffz emotes (`providers::flags`), read as the tab opens and
// asked again until they land, for as long as the tab is open. the providers' answers say nothing of heatsync's scan,
// so their sets are held (words, not pictures) until this answers: heatsync that cannot say what is flagged shows
// nothing, never everything
async fn emote_flags(http: &reqwest::Client, ch: &str, tab: &retry::Watch, out: &Out) {
  let Some(url) = providers::kept_url(ORIGIN, ch) else { return };
  let what = format!("{ch}'s emote flags");
  let ask = || async { providers::fetch(http, &url).await };
  if let Some(v) = retry::until(out, &what, || tab.alive(), ask).await {
    out.send(NetEvent::EmoteFlags(ch.into(), providers::flags(&v)));
  }
}

// a channel's emote sets, one retrying task per provider so a down one doesn't hold up the others, and heatsync's
// flags on them. they stop when the tab closes
pub(super) async fn channel_emotes(
  http: reqwest::Client,
  ch: Box<str>,
  room: Box<str>,
  stv: mpsc::UnboundedSender<seventv::Cmd>,
  open: retry::Open,
  out: Out,
) {
  if !room.bytes().all(|b| b.is_ascii_digit()) {
    return;
  }
  if let Some(tab) = open.watch(&ch) {
    let (http, ch, out) = (http.clone(), ch.clone(), out.clone());
    tokio::spawn(async move { emote_flags(&http, &ch, &tab, &out).await });
  }
  for (p, u) in providers::channel_urls(&room) {
    let Some(tab) = open.watch(&ch) else { return };
    let (http, ch, room, stv, out) = (http.clone(), ch.clone(), room.clone(), stv.clone(), out.clone());
    tokio::spawn(async move {
      let what = format!("{ch}'s {} emotes", provider_name(p));
      // a provider that is not answering: heatsync's copy of what it last said here stands in, so the room
      // keeps its emotes through the outage. the provider is asked until it answers (the status line says
      // so), and its own answer replaces the copy
      let stand_in = || async {
        if let Some(set) = kept_emotes(&http, &ch, p).await
          && tab.alive()
        {
          out.send(NetEvent::Emotes(Some(ch.clone()), p, set));
        }
      };
      let Some(v) = retry::until_or(&out, &what, || tab.alive(), stand_in, || providers::fetch(&http, &u)).await else {
        return;
      };
      if p == Provider::SevenTv
        && let Some(set) = providers::seventv_set_id(&v)
      {
        // live edits for this channel's set; the broadcaster's own cosmetics too
        let user = providers::seventv_user_id(&v).zip(room.parse().ok());
        let _ = stv.send(seventv::Cmd::Watch { ch: ch.clone(), set, user });
      }
      if p == Provider::Ffz {
        out.send(NetEvent::FfzRoomBadges(ch.clone(), badges::fetch::ffz_room(&v)));
      }
      let set = providers::parse_channel(p, &v);
      out.send(NetEvent::Emotes(Some(ch.clone()), p, set.clone()));
      // bttv and ffz send nothing when a room's set changes (7tv's edits come over its own socket): read them again
      // while the tab is open, five minutes apart
      if p == Provider::SevenTv {
        return;
      }
      let salt = format!("{ch}:{}", provider_name(p));
      retry::every(
        || tab.alive(),
        |ok| retry::reread(&salt, ok),
        retry::room_key("twitch", &ch, provider_name(p)).map(|k| retry::wake_of(&k)),
        set,
        |last| {
          let (http, ch, u, out) = (http.clone(), ch.clone(), u.clone(), out.clone());
          async move { reread_room(&http, &ch, p, &u, &out, last).await }
        },
      )
      .await;
    });
  }
}

// what a room's set was and what one read of it says, the same words under the same name and picture
pub(super) fn same_set(a: &Set, b: &Set) -> bool {
  a.len() == b.len()
    && a.iter().all(|(k, x)| b.get(k).is_some_and(|y| x.url == y.url && x.zero_width == y.zero_width && x.cw == y.cw))
}

// one more read of a twitch room's bttv or ffz set. the set on screen is replaced only when it differs, and only once
// heatsync has said what it flags among the new rows (it can't: nothing is replaced, and the read is tried again soon).
// a provider that answers 404 or not at all leaves the set as it was. true = the read worked
async fn reread_room(http: &reqwest::Client, ch: &str, p: Provider, url: &str, out: &Out, last: Set) -> (Set, bool) {
  if !super::http::cool_left().is_zero() {
    return (last, false);
  }
  let Ok(v) = providers::fetch(http, url).await else { return (last, false) };
  if v.is_null() {
    return (last, true);
  }
  let next = providers::parse_channel(p, &v);
  if same_set(&next, &last) {
    return (last, true);
  }
  let Some(kept) = providers::kept_url(ORIGIN, ch) else { return (last, true) };
  let Ok(flags) = providers::fetch(http, &kept).await else { return (last, false) };
  out.send(NetEvent::EmoteFlags(ch.into(), providers::flags(&flags)));
  if p == Provider::Ffz {
    out.send(NetEvent::FfzRoomBadges(ch.into(), badges::fetch::ffz_room(&v)));
  }
  out.send(NetEvent::Emotes(Some(ch.into()), p, next.clone()));
  (next, true)
}

// one more read of a kick or youtube room's sets out of heatsync's copy: what changed replaces, an answer heatsync could
// not complete (a provider was down) changes nothing and is tried again soon
async fn reread_leg(
  http: &reqwest::Client,
  url: &str,
  asked: &[Provider],
  leg: &Leg,
  out: &Out,
  last: Vec<(Provider, Set)>,
) -> (Vec<(Provider, Set)>, bool) {
  if !super::http::cool_left().is_zero() {
    return (last, false);
  }
  let Ok(v) = providers::fetch(http, url).await else { return (last, false) };
  let (sets, partial) = answer(&v, asked);
  if partial {
    return (last, false);
  }
  let same = sets.len() == last.len() && sets.iter().zip(&last).all(|(a, b)| a.0 == b.0 && same_set(&a.1, &b.1));
  if !same {
    out.send(NetEvent::LegEmotes(leg.clone(), sets.clone()));
  }
  (sets, true)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_kick_or_youtube_channels_read_names_the_channel_its_platform_and_who_is_asked() {
    let at = |p, k: &str| leg_url("https://h", &(p, k.into()));
    let (url, asked) = at(Platform::Kick, "x-qc").unwrap();
    assert_eq!((url.as_str(), asked), ("https://h/api/channel/x-qc/emotes?platform=kick", &[Provider::SevenTv][..]));
    let uc = "UCabcdefghijklmnopqrstuv";
    let (url, asked) = at(Platform::Youtube, uc).unwrap();
    assert_eq!(url, format!("https://h/api/channel/{uc}/emotes?platform=youtube"));
    assert_eq!(asked, [Provider::SevenTv, Provider::Bttv]);
    // a youtube tab opened by @handle has no channel id to ask by yet (handle_url); a twitch channel asks the providers
    assert!(at(Platform::Youtube, "@some.one").is_none() && at(Platform::Twitch, "fo_one").is_none());
    for bad in ["", "..", "a/b", "a?b", "a b", "a#b", "a%2f", "X_Q"] {
      assert!(at(Platform::Kick, bad).is_none() && at(Platform::Youtube, bad).is_none(), "{bad}");
    }
    assert_ne!(leg_key(&(Platform::Kick, "x_q".into())), leg_key(&(Platform::Youtube, "x_q".into())));
  }

  #[test]
  fn a_youtube_handle_asks_heatsync_for_its_channel_id_and_only_a_real_id_is_taken() {
    use serde_json::json;
    let at = |p, k: &str| handle_url("https://h", &(p, k.into()));
    assert_eq!(
      at(Platform::Youtube, "@some.one").unwrap(),
      "https://h/api/youtube/resolve?url=https%3A%2F%2Fwww.youtube.com%2F%40some.one%2Flive"
    );
    // a channel id is asked by directly; a kick or twitch name is no handle; nothing odd goes into the address
    for (p, bad) in [
      (Platform::Youtube, "UCabcdefghijklmnopqrstuv"),
      (Platform::Youtube, "some.one"),
      (Platform::Youtube, "@"),
      (Platform::Youtube, "@a/b"),
      (Platform::Youtube, "@a&x=1"),
      (Platform::Youtube, "@@a"),
      (Platform::Kick, "@some.one"),
      (Platform::Twitch, "@some.one"),
    ] {
      assert!(at(p, bad).is_none(), "{bad}");
    }
    let uc = "UCabcdefghijklmnopqrstuv";
    assert_eq!(live_id(&json!({"videoId": "v", "channelId": uc})).as_deref(), Some(uc));
    for none in [json!({"videoId": "v", "channelId": null}), json!({"videoId": "v"}), json!(null)] {
      assert!(live_id(&none).is_none(), "{none}");
    }
    // a lowercased id, a video id, a handle: not a channel id, so nothing is asked by it
    for wrong in ["ucabcdefghijklmnopqrstuv", "dQw4w9WgXcQ", "@some.one", "UCshort", "UCabcdefghijklmnopqrstu/"] {
      assert!(live_id(&json!({"channelId": wrong})).is_none(), "{wrong}");
    }
  }

  // heatsync once answered a kick channel with no emotes and `degraded` while 7tv timed out, and the real set a
  // moment later. an answer like that is asked again, never taken as "this channel has none"
  #[test]
  fn an_answer_heatsync_could_not_complete_is_not_the_channels_emotes() {
    use serde_json::json;
    assert!(held(&json!({"emotes": [], "degraded": true})));
    assert!(held(&json!({"emotes": [], "missing": ["7tv"]})));
    assert!(!held(&json!({"emotes": [], "count": 0})), "a channel with no 7tv emotes: a whole answer");
    assert!(!held(&json!({"emotes": [], "missing": [], "degraded": false})) && !held(&serde_json::Value::Null));
  }

  // what heatsync answered for a kick channel when its kick id lookup was shed and it served its own copy of
  // the 7tv set: whole emotes, but `degraded` with a `lastFresh` time. the emotes in it are drawn at once and
  // heatsync is asked again; a copy-less answer (`missing`) draws nothing
  #[test]
  fn a_held_answer_with_a_copy_still_draws_what_it_holds() {
    use serde_json::json;
    let row = |n: &str, id: &str| {
      json!({"name": n, "url": format!("https://cdn.7tv.app/emote/{id}/1x.webp"), "provider": "7tv", "id": id,
        "animated": false, "width": 32, "height": 32})
    };
    let copy = json!({
      "channel": "xqc", "count": 2, "seventvEmoteSetId": "01JBFJ7JMP7ND89794FJBV34JV",
      "emotes": [row("peepoClap", "01FNEXWQJG000FZADBM40VPG4E"), row("Wokege", "01FNF1D29R0001BCZZ99DVFPKV")],
      "degraded": true, "lastFresh": {"7tv": "2026-12-28T15:17:31.657Z"}, "providers": {"7tv": 2, "bttv": 0, "ffz": 0}
    });
    let (sets, partial) = answer(&copy, &KICK);
    assert!(partial);
    let names: Vec<&str> = sets[0].1.keys().map(|k| &**k).collect();
    assert_eq!((sets[0].0, sets[0].1.len()), (Provider::SevenTv, 2), "{names:?}");
    let hole = json!({"channel": "xqc", "emotes": [], "degraded": true, "missing": ["7tv"]});
    let (sets, partial) = answer(&hole, &KICK);
    assert!(partial && sets[0].1.is_empty());
    let whole = json!({"channel": "xqc", "emotes": [row("Wokege", "01FNF1D29R0001BCZZ99DVFPKV")], "count": 1});
    assert!(!answer(&whole, &KICK).1);
  }

  fn emote(url: &str) -> crate::emotes::Emote {
    crate::emotes::Emote { url: url.into(), w: 0, h: 0, zero_width: false, season: None, cw: 0 }
  }

  // a room's set is the same set when every word keeps its picture and flags; a swapped picture, a new word, a
  // lost word or a changed flag is a change the screen must take
  #[test]
  fn a_set_is_the_same_set_until_a_word_its_picture_or_its_flag_moves() {
    let a: Set = [("Kappa".into(), emote("https://cdn.7tv.app/emote/a/1x.webp"))].into();
    assert!(same_set(&a, &a.clone()));
    let mut b = a.clone();
    b.get_mut("Kappa").unwrap().url = "https://cdn.7tv.app/emote/b/1x.webp".into();
    assert!(!same_set(&a, &b), "a swapped picture");
    let mut c = a.clone();
    c.insert("LUL".into(), emote("https://cdn.7tv.app/emote/c/1x.webp"));
    assert!(!same_set(&a, &c) && !same_set(&c, &a), "a new word, a lost word");
    let mut d = a.clone();
    d.get_mut("Kappa").unwrap().cw = 4;
    assert!(!same_set(&a, &d), "a flag");
  }

  // a kick room read again while its tab is open: the same answer says nothing, an answer heatsync could not complete
  // changes nothing (and asks again soon), a changed one replaces
  #[tokio::test]
  async fn a_room_read_again_replaces_only_a_changed_set() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let row = |n: &str, id: &str| {
      json!({"name": n, "url": format!("https://cdn.7tv.app/emote/{id}/1x.webp"), "provider": "7tv", "id": id,
        "animated": false, "width": 32, "height": 32})
    };
    let one = json!({"channel": "xqc", "emotes": [row("Wokege", "01FNF1D29R0001BCZZ99DVFPKV")], "count": 1});
    let partial = json!({"channel": "xqc", "emotes": [], "degraded": true, "missing": ["7tv"]});
    let two = json!({"channel": "xqc", "count": 2, "emotes": [
      row("Wokege", "01FNF1D29R0001BCZZ99DVFPKV"), row("peepoClap", "01FNEXWQJG000FZADBM40VPG4E")]});
    let replies: Vec<String> = [&one, &partial, &two].iter().map(|v| v.to_string()).collect();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", l.local_addr().unwrap());
    tokio::spawn(async move {
      for body in replies {
        let (mut s, _) = l.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let _ = s.read(&mut buf).await;
        let head = format!(
          "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
          body.len()
        );
        let _ = s.write_all(head.as_bytes()).await;
        let _ = s.write_all(body.as_bytes()).await;
      }
    });
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let http = reqwest::Client::new();
    let leg: Leg = (Platform::Kick, "xqc".into());
    let (last, _) = answer(&one, &KICK);
    let (kept, ok) = reread_leg(&http, &url, &KICK, &leg, &out, last.clone()).await;
    assert!(ok && rx.try_recv().is_err() && same_set(&kept[0].1, &last[0].1), "the same answer: nothing sent");
    let (kept, ok) = reread_leg(&http, &url, &KICK, &leg, &out, last.clone()).await;
    assert!(!ok && rx.try_recv().is_err() && kept[0].1.len() == 1, "a partial answer: kept, tried again soon");
    let (kept, ok) = reread_leg(&http, &url, &KICK, &leg, &out, last).await;
    assert!(ok && kept[0].1.len() == 2);
    match rx.try_recv() {
      Ok(NetEvent::LegEmotes(l, sets)) => assert!(l == leg && sets[0].1.len() == 2),
      _ => panic!("the changed set was not sent"),
    }
  }
}
