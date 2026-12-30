// recent twitch history on join, via heatsync's robotty proxy (raw irc lines)
use crate::i18n::f;
use crate::model::ident;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use tokio::time::sleep;

use super::http;
use super::irc::{self, Chat};
use super::retry::{self, Watch};
use super::{NetEvent, ORIGIN, Out};
use crate::emotes::live::valid_id;
use crate::heatsync::content::emote_hidden;
use crate::heatsync::valid_name;
use crate::images::url::allowed;
use crate::model::message::{HsEmote, Message, Platform, REPLY_TEXT};
use crate::util::clamp;

pub const LIMIT: usize = 800;
// ~800 raw irc lines
const MAX_BODY: usize = 2 << 20;
const CATCH_TRIES: u32 = 3;

#[derive(Deserialize)]
struct Recent {
  #[serde(default)]
  messages: Vec<String>,
  // line id -> { word: ref }: the emotes each sender's app shipped with its line, as the server recorded
  // them. read loosely (a shape we do not know is no refs, never no history)
  #[serde(default)]
  emote_refs: Value,
}

// picks kept per line: past it the words read as any hand-typed word
const MAX_PICKS: usize = 50;

// one recorded ref as this app draws it: `{ p, id, z?, a? }`, an `hs` one with the `url` the server
// resolved, or `{ gone: true }` for one taken down since (an empty url: the reader makes the word text,
// never another emote of the name). 7tv, bttv and ffz are named as their own answers name them (the 1x file).
// a ref flagged with a category the viewer hides (`cw_cats`, `nsfw`, a `cw` stub) reads as gone: the sender's pick
// is the line's top tier, so the word stays a word rather than falling to the room's emote of the name
fn pick(word: &str, r: &Value) -> Option<HsEmote> {
  if !valid_name(word) {
    return None;
  }
  if r.get("gone").and_then(Value::as_bool) == Some(true) || emote_hidden(r) {
    return Some((word.into(), "".into(), false));
  }
  let s = |k: &str| r.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
  let id = s("id")?;
  let moving = r.get("a").and_then(Value::as_bool) == Some(true);
  let url = match s("p")? {
    "hs" => {
      let u = s("url")?;
      if u.starts_with('/') && !u.starts_with("//") { format!("{ORIGIN}{u}") } else { u.to_owned() }
    }
    "7tv" if valid_id(id) => format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
    "bttv" if valid_id(id) => format!("https://cdn.betterttv.net/emote/{id}/1x.webp"),
    "ffz" if id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit()) => {
      format!("https://cdn.frankerfacez.com/emote/{id}/{}1", if moving { "animated/" } else { "" })
    }
    _ => return None,
  };
  allowed(&url).then(|| (word.into(), url.into(), r.get("z").and_then(Value::as_bool) == Some(true)))
}

pub(super) fn picks(refs: &Value) -> Box<[HsEmote]> {
  let words = refs.as_object().into_iter().flatten();
  words.filter_map(|(w, r)| pick(w, r)).take(MAX_PICKS).collect()
}

// one ask for a channel's last `limit` lines; Err is the technical reason (stderr, not the screen)
async fn get(http: &reqwest::Client, ch: &str, limit: usize) -> Result<Vec<Chat>, String> {
  // the name goes into the url: only a real channel name does
  if !ident::twitch_room(ch) {
    return Ok(Vec::new());
  }
  let url = format!(
    "{ORIGIN}/api/recent-messages/{ch}?limit={limit}&hide_moderation_messages=false&hide_moderated_messages=false&clearchatToNotice=true"
  );
  let r = http.get(url).send().await.map_err(|e| {
    crate::util::trace::own(format_args!("history GET /api/recent-messages/{ch} no answer"));
    e.to_string()
  })?;
  crate::util::trace::own(format_args!("history GET /api/recent-messages/{ch} status {}", r.status().as_u16()));
  if !r.status().is_success() {
    return Err(format!("http {}", r.status().as_u16()));
  }
  let body = http::read(r, MAX_BODY).await?;
  let recent = serde_json::from_slice::<Recent>(&body).map_err(|e| e.to_string())?;
  let start = recent.messages.len().saturating_sub(LIMIT);
  let evs = events(&recent.messages[start..], ch, &recent.emote_refs);
  crate::util::trace::own(format_args!(
    "history {ch} got {} lines, read {} of them as chat",
    recent.messages.len() - start,
    evs.len()
  ));
  Ok(evs)
}

// the history a tab opens with, asked again until it comes (or the tab closes)
pub async fn fetch(http: reqwest::Client, ch: Box<str>, tab: Watch, out: Out) {
  let what = f("net2.recent.what", &[("channel", &ch)]);
  if let Some(evs) = retry::until(&out, &what, || tab.alive(), || get(&http, &ch, LIMIT)).await {
    out.send(NetEvent::Backfill(ch, evs));
  } else {
    crate::util::trace::own(format_args!("history {ch} never came: the tab closed first"));
  }
}

// the gap since twitch dropped, as one fill-in at a time: a drop that comes before the last fill-in landed ends it
// (its channels are asked again by the next one, which reaches back as far as the first gap began)
#[derive(Clone, Default)]
pub struct Gap {
  epoch: Arc<AtomicU64>,
  filled: Arc<AtomicBool>,
}

// one fill-in's hold on its gap: alive while no newer fill-in or drop has taken over
pub struct Ask {
  gap: Gap,
  mine: u64,
}

impl Gap {
  // a fill-in starts; any still running stops
  pub fn start(&self) -> Ask {
    self.filled.store(false, Ordering::SeqCst);
    Ask { gap: self.clone(), mine: self.epoch.fetch_add(1, Ordering::SeqCst) + 1 }
  }

  // the socket dropped again: the running fill-in stops (it was for a socket that is gone)
  pub fn stop(&self) {
    self.epoch.fetch_add(1, Ordering::SeqCst);
  }

  // did the last fill-in bring every channel's lines in
  pub fn filled(&self) -> bool {
    self.filled.load(Ordering::SeqCst)
  }
}

impl Ask {
  fn alive(&self) -> bool {
    self.gap.epoch.load(Ordering::SeqCst) == self.mine
  }
}

// twitch came back after a drop: what each channel said meanwhile, for the app to slot in by time. one channel
// at a time (a hundred tabs shouldn't be a hundred requests at once). a channel that cannot be reached is asked
// again, a little less often each time and never faster than once a minute, for as long as the socket is up
pub async fn catch_up(http: reqwest::Client, chans: Vec<Box<str>>, limit: usize, out: Out, ask: Ask) {
  let wait = |round: u32| super::backoff(round).max(http::cool_left());
  let get_one = |ch: Box<str>| {
    let http = http.clone();
    async move { get(&http, &ch, limit).await }
  };
  catch_up_with(chans, out, ask, get_one, wait).await;
}

async fn catch_up_with<F, Fut>(chans: Vec<Box<str>>, out: Out, ask: Ask, mut get: F, wait: impl Fn(u32) -> Duration)
where
  F: FnMut(Box<str>) -> Fut,
  Fut: Future<Output = Result<Vec<Chat>, String>>,
{
  let (mut left, mut round) = (chans, 0u32);
  while !left.is_empty() && ask.alive() {
    let mut failed = Vec::new();
    for ch in left {
      match get(ch.clone()).await {
        Ok(evs) => {
          let msgs = settled(evs);
          crate::util::trace::own(format_args!("catch-up {ch} has {} lines with an id", msgs.len()));
          if !msgs.is_empty() && ask.alive() {
            out.send(NetEvent::CatchUp { platform: Platform::Twitch, key: ch, msgs });
          }
        }
        Err(e) => {
          eprintln!("catching up on a channel: {e}");
          failed.push(ch);
        }
      }
    }
    round += 1;
    // said once, after a few tries: the asking goes on quietly
    if round == CATCH_TRIES {
      for ch in &failed {
        out.status(f("net2.recent.missed", &[("channel", ch)]));
      }
    }
    left = failed;
    if !left.is_empty() {
      sleep(wait(round)).await;
    }
  }
  if left.is_empty() && ask.alive() {
    ask.gap.filled.store(true, Ordering::SeqCst);
  }
}

// only lines a catch-up can place safely: the ones with an id (the id is how a line we already have
// is told from one we missed). plain notices and mod events have none and are left out
fn settled(evs: Vec<Chat>) -> Vec<Message> {
  evs
    .into_iter()
    .filter_map(|e| match e {
      Chat::Msg(m) if !m.id.is_empty() => Some(m),
      _ => None,
    })
    .collect()
}

// the channel's lines, oldest first. heatsync's archive keeps a reply's parent id but not its name or
// words: those come from the parent line, when it is in the same history
fn events(raw: &[String], ch: &str, refs: &Value) -> Vec<Chat> {
  let mut seen: HashMap<Box<str>, (Box<str>, Box<str>)> = HashMap::new();
  let mut out = Vec::with_capacity(raw.len());
  for r in raw {
    let Some(l) = irc::parse(r) else { continue };
    let Some((c, mut ev)) = irc::to_chat(&l) else { continue };
    if *c != *ch {
      continue;
    }
    if let Chat::Msg(m) = &mut ev {
      if m.reply_to.is_none()
        && let Some((nick, body)) = l.tag("reply-parent-msg-id").and_then(|id| seen.get(id.as_str()))
      {
        m.reply_to = Some(nick.clone());
        m.reply_text = Some(clamp(body, REPLY_TEXT).into());
      }
      if !m.id.is_empty() {
        seen.insert(m.id.clone(), (m.nick.clone(), m.body.clone()));
        // what the sender's app shipped with this line: a scrolled-back line draws what it drew live
        let shipped = refs.get(&*m.id).map(picks).unwrap_or_default();
        if !shipped.is_empty() {
          // the server's own record of this line's pictures: its ticket has nothing to add
          let x = m.extra();
          (x.picks, x.ticket) = (shipped, None);
        }
      }
    }
    out.push(ev);
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn line(id: &str) -> Chat {
    let raw = format!("@id={id} :amy!amy@amy.tmi.twitch.tv PRIVMSG #x_q :hi {id}");
    irc::to_chat(&irc::parse(&raw).unwrap()).unwrap().1
  }

  fn heard(rx: &std::sync::mpsc::Receiver<NetEvent>) -> (usize, usize) {
    let (mut said, mut status) = (0, 0);
    for e in rx.try_iter() {
      match e {
        NetEvent::CatchUp { .. } => said += 1,
        NetEvent::Status(_) => status += 1,
        _ => {}
      }
    }
    (said, status)
  }

  // restart, reconnect, sleep, lost network: twitch is back but heatsync's api is not. the gap is asked again until
  // it lands, however many tries that takes, the miss said once, and the line of tries ends the moment it works
  #[tokio::test]
  async fn a_gap_that_cannot_be_fetched_is_asked_again_until_it_can() {
    let (tx, rx) = std::sync::mpsc::channel();
    let gap = Gap::default();
    let calls = std::cell::Cell::new(0u32);
    let waits = std::cell::RefCell::new(Vec::new());
    catch_up_with(
      vec!["x_q".into()],
      Out::Pipe(tx),
      gap.start(),
      |_| {
        calls.set(calls.get() + 1);
        let n = calls.get();
        async move { if n < 9 { Err("http 503".to_string()) } else { Ok(vec![line("a1")]) } }
      },
      |round| {
        waits.borrow_mut().push(round);
        Duration::from_millis(1)
      },
    )
    .await;
    assert_eq!(calls.get(), 9, "past the old three tries, to the first answer");
    assert_eq!(*waits.borrow(), (1..=8).collect::<Vec<u32>>(), "a longer wait each round");
    assert_eq!(heard(&rx), (1, 1), "the lines once, the miss said once");
    assert!(gap.filled());
  }

  // the wait between tries is capped: never hot, never longer than a minute
  #[test]
  fn the_wait_between_tries_grows_to_a_minute_and_stays() {
    let w = |n: u32| super::super::backoff(n);
    assert!(w(1) < Duration::from_secs(4), "{:?}", w(1));
    for n in 6..40 {
      assert!(w(n) >= Duration::from_secs(40) && w(n) <= Duration::from_secs(75), "{n}: {:?}", w(n));
    }
  }

  // the socket dropped, or a newer fill-in began: the old one stops asking and the gap stays unfilled for the next
  #[tokio::test]
  async fn a_fill_in_a_newer_one_replaced_stops_asking() {
    let (tx, rx) = std::sync::mpsc::channel();
    let gap = Gap::default();
    let old = gap.start();
    let calls = std::cell::Cell::new(0u32);
    let g2 = gap.clone();
    catch_up_with(
      vec!["x_q".into()],
      Out::Pipe(tx),
      old,
      |_| {
        calls.set(calls.get() + 1);
        if calls.get() == 2 {
          g2.stop();
        }
        async { Err("http 503".to_string()) }
      },
      |_| Duration::from_millis(1),
    )
    .await;
    assert_eq!(calls.get(), 2, "no try after the stop");
    assert!(!gap.filled(), "the unfilled gap is the next one's to fill");
    assert_eq!(heard(&rx).0, 0);
  }

  #[test]
  fn a_reply_finds_its_parent_in_the_history() {
    let raw = [
      "@id=p1;display-name=MarwN1 :marwn1!marwn1@marwn1.tmi.twitch.tv PRIVMSG #x_q :what set is that",
      "@id=r1;display-name=oredokzx;reply-parent-msg-id=p1 :oredokzx!o@o.tmi.twitch.tv PRIVMSG #x_q :@MarwN1 30th",
      "@id=r2;display-name=x;reply-parent-msg-id=gone :x!x@x.tmi.twitch.tv PRIVMSG #x_q :@y hi",
    ]
    .map(String::from);
    let ev = events(&raw, "x_q", &Value::Null);
    let reply = |i: usize| match &ev[i] {
      Chat::Msg(m) => (m.reply_to.as_deref(), m.reply_text.as_deref()),
      _ => panic!(),
    };
    assert_eq!(reply(1), (Some("MarwN1"), Some("what set is that")));
    assert_eq!(reply(2), (None, None), "a parent older than the history: plain line");
  }

  // gap: a signed-in sender's flagged pick drew for every viewer, over the room's own copy. the server names its flags
  // on the ref; a category the viewer hides reads as a taken-down pick (the word as text, never another emote of
  // it), one they show draws, and what nobody opts in to never does
  #[test]
  fn a_flagged_pick_reads_as_text_unless_the_viewer_shows_it() {
    use crate::heatsync::content::{Cat, set_shown};
    let refs = serde_json::json!({
      "agagao": { "p": "7tv", "id": "01KK2NC0BQ", "cw_cats": ["sexual"] },
      "SevenOwn": { "p": "7tv", "id": "01SEVEN", "nsfw": true },
      "SmokeTime": { "p": "7tv", "id": "01FFD93358", "cw_cats": ["drugs"] },
      "Stub": { "p": "bttv", "id": "5f1b0186cf6d2144653d2970", "cw": "gore" },
      "Clean": { "p": "7tv", "id": "01CLEAN", "cw_cats": [] },
      "Never": { "p": "ffz", "id": "9", "cw_cats": ["csam"] },
    });
    let got = || {
      let mut v: Vec<(String, bool)> = picks(&refs).iter().map(|(w, u, _)| (w.to_string(), u.is_empty())).collect();
      v.sort();
      v
    };
    let row = |w: &str, text: bool| (w.to_string(), text);
    set_shown([]);
    assert_eq!(
      got(),
      [
        row("Clean", false),
        row("Never", true),
        row("SevenOwn", true),
        row("SmokeTime", true),
        row("Stub", true),
        row("agagao", true)
      ]
    );
    set_shown([(Cat::Sexual, true), (Cat::Drugs, true)]);
    assert_eq!(
      got(),
      [
        row("Clean", false),
        row("Never", true),
        row("SevenOwn", false),
        row("SmokeTime", false),
        row("Stub", true),
        row("agagao", false)
      ]
    );
    set_shown([]);
  }

  // the server's record of what each sender's app shipped rides beside the lines: a scrolled-back line
  // reads the same picks its live copy did, and a pick taken down since is marked (the reader: text)
  #[test]
  fn a_history_line_keeps_the_emotes_its_sender_shipped() {
    let line = |id: &str, text: &str| format!("@id={id};display-name=A :a!a@a.tmi.twitch.tv PRIVMSG #x_q :{text}");
    let raw = [line("m1", "KEKW Mine Old"), line("m2", "KEKW"), line("m3", "Wide Moving Over0"), line("m4", "x")];
    let refs = serde_json::json!({
      "m1": {
        "KEKW": { "p": "7tv", "id": "01ABC" },
        "Mine": { "p": "hs", "id": "h1", "url": "/uploads/emotes/mine.webp", "z": true },
        "Old": { "p": "hs", "id": "h2", "gone": true },
      },
      "m3": {
        "Wide": { "p": "bttv", "id": "5f1b0186cf6d2144653d2970" },
        "Moving": { "p": "ffz", "id": "128054", "a": true },
        "Over0": { "p": "ffz", "id": "9" },
      },
      "m4": {
        "bad name": { "p": "7tv", "id": "01ABC" },
        "Path": { "p": "7tv", "id": "../x" },
        "Ffz": { "p": "ffz", "id": "12a" },
        "Evil": { "p": "hs", "id": "h3", "url": "https://evil.example/x.webp" },
        "NoUrl": { "p": "hs", "id": "h4" },
        "Other": { "p": "twitch", "id": "25" },
        "Junk": 7,
      },
      "nobody": { "KEKW": { "p": "7tv", "id": "01ABD" } },
    });
    let ev = events(&raw, "x_q", &refs);
    let of = |i: usize| match &ev[i] {
      Chat::Msg(m) => {
        let mut p: Vec<(String, String, bool)> =
          m.x.iter().flat_map(|x| x.picks.iter()).map(|(w, u, z)| (w.to_string(), u.to_string(), *z)).collect();
        p.sort();
        p
      }
      _ => panic!(),
    };
    let row = |w: &str, u: &str, z: bool| (w.to_string(), u.to_string(), z);
    assert_eq!(
      of(0),
      [
        row("KEKW", "https://cdn.7tv.app/emote/01ABC/1x.webp", false),
        row("Mine", "https://heatsync.org/uploads/emotes/mine.webp", true),
        row("Old", "", false),
      ],
      "the pick, the sender's own by the address the server resolved, and a taken-down one as a marker"
    );
    assert!(of(1).is_empty(), "a line with no record reads as any line does");
    assert_eq!(
      of(2),
      [
        row("Moving", "https://cdn.frankerfacez.com/emote/128054/animated/1", false),
        row("Over0", "https://cdn.frankerfacez.com/emote/9/1", false),
        row("Wide", "https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x.webp", false),
      ]
    );
    assert!(of(3).is_empty(), "nothing malformed, off the allowlist or of an unknown provider is kept: {:?}", of(3));
    for junk in [Value::Null, serde_json::json!([1]), serde_json::json!("x"), serde_json::json!({ "m1": [1] })] {
      let ev = events(&raw, "x_q", &junk);
      assert_eq!(ev.len(), 4, "a record we cannot read costs no history");
      assert!(matches!(&ev[0], Chat::Msg(m) if m.x.as_ref().is_none_or(|x| x.picks.is_empty())));
    }
  }
  // nl_kripp 12-30: one `ouhh` (a 31x32 7tv personal emote) came as an `hs` ref carrying the 7tv 1x file and, on the
  // next line, as a `7tv` ref. On a phone the first drew at half size. Here both are one picture, and it is drawn at the
  // row's height whatever its pixels, so the file's own size can never make one smaller than the other
  #[test]
  fn one_picture_named_two_ways_is_drawn_at_one_height() {
    const FIXTURE: &str = include_str!("../../tests/fixtures/ouhh-nl_kripp-1230.json");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/ouhh-1x.webp");
    let fx: Value = serde_json::from_str(FIXTURE).unwrap();
    let raw: Vec<String> = fx["messages"].as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_owned()).collect();
    let ev = events(&raw, "nl_kripp", &fx["emote_refs"]);
    let url_of = |i: usize| match &ev[i] {
      Chat::Msg(m) => {
        m.x.iter().flat_map(|x| x.picks.iter()).map(|(w, u, _)| (w.to_string(), u.to_string())).collect::<Vec<_>>()
      }
      _ => panic!(),
    };
    let want = vec![("ouhh".to_string(), "https://cdn.7tv.app/emote/01M6CGE9WFXJS33NK924RB5AAD/1x.webp".to_string())];
    assert_eq!(url_of(0), want, "the hs ref reads as the picture it names");
    assert_eq!(url_of(1), want, "and so does the 7tv ref");
    for row in [28u32, 32, 56, 64] {
      let d = crate::images::decode::decode(FILE, row).unwrap();
      assert_eq!(d.h, row, "a 31x32 file fills a {row}px row");
      assert_eq!(d.w, (31 * row).div_ceil(32), "at its own shape");
    }
  }
}
