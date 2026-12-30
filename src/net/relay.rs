// kick + youtube lines as the heatsync server relays them (live ws frames and /api/recent rows).
// every field is hostile: bounded, typed, urls allowlisted
use crate::i18n::{f, t};
use serde_json::Value;

use crate::heatsync::content::emote_hidden;
use crate::heatsync::valid_name;
use crate::images::url::{allowed, canonical};
use crate::model::chain;
use crate::model::color;
use crate::model::message::{HsEmote, Kind, Message, Notice, Placed, Platform, REPLY_TEXT};
use crate::util::clamp;
use crate::util::time::{now_ms, parse_iso};

const MAX_TEXT: usize = 2000;
const MAX_NAME: usize = 100;
pub const MAX_BATCH: usize = 250;
const MAX_HS: usize = 50;
// emote pictures per line (any platform): past it the words stay as plain text
pub const MAX_EMOTES: usize = 50;

fn str_of<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
  v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn ts(v: &Value) -> i64 {
  match v.get("timestamp").or_else(|| v.get("ts")) {
    Some(Value::Number(n)) => n.as_i64().unwrap_or_else(now_ms),
    Some(Value::String(s)) => parse_iso(s).unwrap_or_else(now_ms),
    _ => now_ms(),
  }
}

// heatsync's per-sender emote refs, server-resolved from the sender's inventory
pub(crate) fn hs_emotes(v: Option<&Value>) -> Box<[HsEmote]> {
  let Some(map) = v.and_then(Value::as_object) else { return Box::new([]) };
  map
    .iter()
    .filter_map(|(word, e)| {
      let url = str_of(e, "url")?;
      (valid_name(word) && !emote_hidden(e) && allowed(url)).then(|| {
        (word.as_str().into(), canonical(url).into(), e.get("zeroWidth").and_then(Value::as_bool) == Some(true))
      })
    })
    .take(MAX_HS)
    .collect()
}

// refs that arrived apart from their line, added by name: a name already on the line keeps its ref (the
// ext's merge: additive, never overwriting). true when any landed
pub fn merge_hs(into: &mut Box<[HsEmote]>, add: &[HsEmote]) -> bool {
  let fresh: Vec<&HsEmote> = add.iter().filter(|a| !into.iter().any(|h| h.0 == a.0)).collect();
  let room = MAX_HS.saturating_sub(into.len());
  if fresh.is_empty() || room == 0 {
    return false;
  }
  let mut v = std::mem::take(into).into_vec();
  v.extend(fresh.into_iter().take(room).cloned());
  *into = v.into();
  true
}

// the moderator a kick removal names, as one short plain word: controls and direction marks dropped, bounded
pub fn mod_name(s: &str) -> Box<str> {
  let clean: String = s
    .chars()
    .filter(|c| {
      !c.is_control()
        && !('\u{200b}'..='\u{200f}').contains(c)
        && !('\u{202a}'..='\u{202e}').contains(c)
        && !('\u{2066}'..='\u{2069}').contains(c)
    })
    .collect();
  clamp(clean.trim(), 40).into()
}

fn base(platform: Platform, id: &str, login: &str, nick: &str, color: Option<&str>, body: String, ts: i64) -> Message {
  // a kick or youtube line is one line: a break in it drew a second row with no name, looking like a notice
  // (one byte for one, so the emote positions already read off it still fit)
  let body = body.replace(['\n', '\r'], " ");
  let login: Box<str> = clamp(login, MAX_NAME).to_lowercase().into();
  let c = color.and_then(color::parse_hex).unwrap_or_else(|| color::heatsync_for(&login));
  Message {
    id: clamp(id, 100).into(),
    ts,
    platform,
    kind: Kind::Chat,
    flags: 0,
    user_id: "".into(),
    nick: clamp(nick, MAX_NAME).replace(['\n', '\r'], " ").into(),
    login,
    color: c,
    body: body.into(),
    emotes: Box::new([]),
    hs: Box::new([]),
    badges: Box::new([]),
    reply_to: None,
    reply_text: None,
    system: None,
    x: None,
  }
}

// kick text carries `[emote:<id>:<name>]` tokens: swap in the name, remember the image by range
fn kick_text(raw: &str) -> (String, Vec<Placed>) {
  let raw = clamp(raw, MAX_TEXT);
  let mut out = String::with_capacity(raw.len());
  let mut emotes = Vec::new();
  let mut rest = raw;
  while let Some(i) = rest.find("[emote:") {
    out.push_str(&rest[..i]);
    let tail = &rest[i + 7..];
    let parsed = tail.find(']').and_then(|end| {
      let (id, name) = tail[..end].split_once(':')?;
      (id.bytes().all(|b| b.is_ascii_digit()) && !id.is_empty() && !name.is_empty() && !name.contains(' '))
        .then_some((id, name, end))
    });
    match parsed {
      Some((id, name, end)) => {
        let a = out.len() as u32;
        out.push_str(name);
        if emotes.len() < MAX_EMOTES {
          emotes.push((a..out.len() as u32, format!("https://files.kick.com/emotes/{id}/fullsize").into()));
        }
        rest = &tail[end + 1..];
      }
      None => {
        out.push_str("[emote:");
        rest = tail;
      }
    }
  }
  out.push_str(rest);
  (out, emotes)
}

// kick text as it reads once its emote tokens are names (what a kick line's body holds)
pub fn unkick(raw: &str) -> String {
  kick_text(raw).0
}

// live `kick-chat-message.data` / backfill rows / `/api/recent/kick` rows
pub fn kick(v: &Value) -> Option<Message> {
  let login = str_of(v, "username").or_else(|| str_of(v, "sender"))?;
  let nick = str_of(v, "displayName").or_else(|| str_of(v, "display_name")).unwrap_or(login);
  // the ticket and the dup-bypass char come off before anything reads the words (net::dupe::ticket)
  let (raw, ticket) = super::dupe::strip(str_of(v, "content").or_else(|| str_of(v, "text")).unwrap_or(""));
  let (body, emotes) = kick_text(raw);
  let mut m = base(Platform::Kick, str_of(v, "id").unwrap_or(""), login, nick, str_of(v, "color"), body, ts(v));
  m.emotes = emotes.into();
  if ticket.is_some() {
    m.extra().ticket = ticket;
  }
  // the sender's kick id (frames from before it was sent carry none: plain name)
  m.user_id =
    v.get("senderId").and_then(Value::as_u64).filter(|n| *n > 0).map(|n| n.to_string().into()).unwrap_or_default();
  m.hs = hs_emotes(v.get("hsEmotes"));
  m.badges = crate::badges::relay::kick(v.get("badges"));
  m.reply_to = v.get("replyTo").and_then(|r| str_of(r, "username")).map(|u| clamp(u, MAX_NAME).into());
  m.reply_text = v
    .get("replyTo")
    .and_then(|r| str_of(r, "content"))
    .map(|t| clamp(&unkick(super::dupe::strip(t).0), REPLY_TEXT).into());
  if let Some(r) = v.get("replyTo") {
    // ids come as strings (the ext's relay) or bare numbers. the relay names the line a reply answers `messageId`;
    // `id` is what older frames carried
    let id = |ks: &[&str]| {
      ks.iter().find_map(|k| match r.get(*k)? {
        Value::String(s) => chain::clean_id(s),
        Value::Number(n) => chain::clean_id(&n.to_string()),
        _ => None,
      })
    };
    let parent = id(&["messageId", "id", "message_id"]).unwrap_or_default();
    let root = id(&["threadId", "thread_id"]).unwrap_or_default();
    if !parent.is_empty() || !root.is_empty() {
      let x = m.extra();
      (x.parent, x.root) = (parent, root);
    }
  }
  Some(m)
}

// a kick sub / gift (`kick-sub-event`) or KICKs gift (`kick-kicks-event`), as the ext's irc.js words it:
// the event's own line in its color; a KICKs gift's words follow under the giver's name. never a chat
// line (nothing to reply to), so never counted as one
pub fn kick_event(v: &Value, kicks: bool) -> Option<Message> {
  let who = str_of(v, "username").filter(|u| crate::model::ident::relay_key(u))?;
  let flat = |s: &str, n: usize| clamp(s, n).chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
  let (said, notice) = if kicks {
    let amount = v.get("amount").and_then(Value::as_u64).filter(|&n| (1..=10_000_000).contains(&n))?;
    let gift = str_of(v, "giftName").map(|g| format!(" ({})", flat(g, 40))).unwrap_or_default();
    (f("net1.relay.kicks_gift", &[("who", who), ("amount", &amount.to_string()), ("gift", &gift)]), Notice::Bits)
  } else {
    let said =
      str_of(v, "message").map(|t| flat(t, 200)).unwrap_or_else(|| f("net1.relay.subscribed", &[("who", who)]));
    (said, Notice::Sub)
  };
  let words = if kicks { str_of(v, "message").map(|t| flat(t, MAX_TEXT)).unwrap_or_default() } else { String::new() };
  // the id and time the frame carries: the live frame and the join's day of them (`kick-notices-backfill`) are
  // one line under the same pair, so a row seen live is not drawn again when the room opens
  let mut m = base(Platform::Kick, str_of(v, "id").unwrap_or(""), who, who, None, String::new(), ts(v));
  if words.trim().is_empty() {
    m.kind = Kind::System;
    m.body = said.into();
  } else {
    m.kind = Kind::Event;
    m.body = words.trim().into();
    m.system = Some(said.into());
  }
  m.extra().notice = notice;
  Some(m)
}

// youtube emoji urls come at odd sizes; ask google's resizer for 48px
fn yt_url(url: &str) -> Option<Box<str>> {
  if !allowed(url) {
    return None;
  }
  let Some(i) = url.find("=w") else { return Some(url.into()) };
  let tail = &url[i + 2..];
  let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
  let w = digits(tail);
  let ok = w > 0 && tail[w..].starts_with("-h") && digits(&tail[w + 2..]) > 0;
  if !ok {
    return Some(url.into());
  }
  let after = &tail[w + 2 + digits(&tail[w + 2..])..];
  Some(format!("{}=w48-h48{after}", &url[..i]).into())
}

// the body with a space wherever a placed emote touches a character that is not one; the ranges follow
fn apart(body: &str, emotes: &mut [(std::ops::Range<u32>, Box<str>)]) -> String {
  let mut out = String::with_capacity(body.len() + emotes.len());
  let mut at = 0;
  for (r, _) in emotes.iter_mut() {
    let (a, b) = (r.start as usize, r.end as usize);
    if a < at {
      // two codes cut across each other: the later one stays text
      *r = 0..0;
      continue;
    }
    out.push_str(&body[at..a]);
    if !out.is_empty() && !out.ends_with(' ') {
      out.push(' ');
    }
    let start = out.len() as u32;
    out.push_str(&body[a..b]);
    *r = start..out.len() as u32;
    if body.as_bytes().get(b).is_some_and(|c| *c != b' ') {
      out.push(' ');
    }
    at = b;
  }
  out.push_str(&body[at..]);
  out
}

// live `youtube:chat.messages[]` / `/api/recent/youtube` rows
pub fn youtube(v: &Value) -> Option<Message> {
  // an anonymous giving donation, a poll and a room mode change have no author: the line is the server's own words
  // ("Anonymous donated $50.00 to ...", "poll: ...", "Slow mode is on"), so they draw with no name
  let nameless_gift = matches!(str_of(v, "type"), Some("gift" | "poll" | "mode")) && str_of(v, "systemMsg").is_some();
  let nick = str_of(v, "user")
    .or_else(|| str_of(v, "display_name"))
    .or_else(|| str_of(v, "sender"))
    .or(nameless_gift.then_some(""))?;
  let (text, ticket) = super::dupe::strip(str_of(v, "text").or_else(|| str_of(v, "message")).unwrap_or(""));
  let body = clamp(text, MAX_TEXT).to_owned();
  let mut m = base(Platform::Youtube, str_of(v, "id").unwrap_or(""), nick, nick, str_of(v, "color"), body, ts(v));
  if ticket.is_some() {
    m.extra().ticket = ticket;
  }
  // youtube has no name colour of its own: a chatter with none wears heatsync's palette, as in the ext and the site
  if str_of(v, "color").and_then(color::parse_hex).is_none() {
    m.color = color::heatsync_for(&m.login);
  }
  m.user_id = str_of(v, "authorChannelId").map(|c| clamp(c, 64).into()).unwrap_or_default();
  // the video the line was said in: the logo's link, kept only when it has a video id's shape
  if let Some(id) = str_of(v, "videoId").filter(|i| crate::images::logo::video_url(i).is_some()) {
    m.extra().video = id.into();
  }
  m.hs = hs_emotes(v.get("hsEmotes"));
  // the server tags a heatsync send's youtube line with its send id: the line joins the send's row, whether or not
  // the `chat:origin` push beats it (the site's `_sendId`). the id alone is no [H]: only a second leg folding in is
  let sid = super::origins::sid_of(v.get("_sendId"));
  if !sid.is_empty() {
    m.extra().send = sid;
  }
  m.badges = crate::badges::relay::youtube(v.get("badges"));
  let mut emotes: Vec<(std::ops::Range<u32>, Box<str>)> = Vec::new();
  let mut seen: Vec<&str> = Vec::new();
  // the frame names a code once per use: place each distinct code once, at every spot it stands. an archive row
  // (`/api/recent`) keeps the same list under `emote_refs.emotes`
  let named = v.get("emotes").or_else(|| v.get("emote_refs").and_then(|r| r.get("emotes")));
  for e in named.and_then(Value::as_array).into_iter().flatten().take(50) {
    let (Some(alt), Some(url)) = (str_of(e, "alt"), str_of(e, "url").and_then(yt_url)) else { continue };
    if alt.is_empty() || seen.contains(&alt) {
      continue;
    }
    seen.push(alt);
    let mut from = 0;
    while emotes.len() < MAX_EMOTES
      && let Some(i) = m.body[from..].find(alt)
    {
      let a = from + i;
      emotes.push((a as u32..(a + alt.len()) as u32, url.clone()));
      from = a + alt.len();
    }
  }
  emotes.sort_by_key(|(r, _)| r.start);
  // every reader of the body cuts words on spaces, so a code touching its neighbour (`:_a::_a:`) is one
  // word that no picture lines up with: give each placed code its own word
  m.body = apart(&m.body, &mut emotes).into();
  emotes.retain(|(r, _)| !r.is_empty());
  m.emotes = emotes.into();
  // a paid line or a member's news is an event row, the way twitch's sub is: its words over the sender's own
  // line, or alone when they typed nothing. youtube's other system lines stay plain
  if let Some((said, notice)) = yt_event(v, &m.nick) {
    m.extra().notice = notice;
    if m.body.is_empty()
      && let Some(url) = sticker(v)
    {
      // a super sticker is its picture: a line of one word drawn as that image, the event's words over it. a sticker
      // whose address is refused keeps the words alone (below)
      let word = t("net1.relay.yt_sticker_word");
      m.emotes = Box::new([(0..word.len() as u32, url)]);
      m.body = word.into();
      m.system = Some(said.into());
    } else if m.body.is_empty() {
      m.kind = Kind::System;
      m.body = said.into();
    } else {
      m.system = Some(said.into());
    }
  } else if m.body.is_empty() {
    let sys = str_of(v, "systemMsg")?;
    m.kind = Kind::System;
    m.body = clamp(sys, MAX_TEXT).into();
  } else if let Some(sys) = str_of(v, "systemMsg") {
    m.system = Some(clamp(sys, MAX_TEXT).into());
  }
  Some(m)
}

// a super sticker's picture: the frame's `sticker.url` (youtube sends them protocol-relative, `//lh3...`) on the image
// allowlist, as the site's ytStickerSrc does (https, google's image hosts). anything else is no picture
fn sticker(v: &Value) -> Option<Box<str>> {
  if str_of(v, "type") != Some("supersticker") {
    return None;
  }
  let url = str_of(v.get("sticker")?, "url")?;
  match url.strip_prefix("//") {
    Some(rest) => yt_url(&format!("https://{rest}")),
    None => yt_url(url),
  }
}

// what a superchat, super sticker, new member, member milestone or membership gift announces, and what kind of row it is
// (the ext's dispatchYtStreamEvent). a milestone and a gift keep youtube's own words, which already name the sender
fn yt_event(v: &Value, nick: &str) -> Option<(String, Notice)> {
  let who: String = nick.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
  let amount = str_of(v, "amount").map_or("", |a| clamp(a, 32).trim());
  let said = |key: &str| f(key, &[("who", &who), ("amount", amount)]).trim().to_owned();
  let sys = str_of(v, "systemMsg").map(|t| clamp(t, MAX_TEXT).trim()).filter(|t| !t.is_empty());
  match str_of(v, "type")? {
    "superchat" => Some((said("net1.relay.yt_superchat"), Notice::Bits)),
    "supersticker" => Some((said("net1.relay.yt_sticker"), Notice::Bits)),
    "membership" => match sys.filter(|t| yt_milestone(t)) {
      Some(t) => Some((t.to_owned(), Notice::Milestone)),
      None => Some((said("net1.relay.yt_member"), Notice::Sub)),
    },
    "giftpurchase" => sys.map(|t| (t.to_owned(), Notice::Sub)),
    _ => None,
  }
}

// "bob: Member for 11 months" is a renewal, "bob became a member" a join (the ext's classifyYtMembership)
fn yt_milestone(sys: &str) -> bool {
  let l = sys.to_lowercase();
  let w: Vec<&str> = l.split_whitespace().collect();
  l.contains("member for")
    || w.windows(2).any(|p| {
      !p[0].is_empty()
        && p[0].bytes().all(|b| b.is_ascii_digit())
        && (p[1].starts_with("month") || p[1].starts_with("year"))
    })
}

// the picture each youtube chatter in a frame wears, once per name (a frame carries it on every line). keyed the
// way the line's own login is, so the line finds it. only an allowlisted image reaches the cache
pub fn youtube_faces(list: Option<&Value>) -> Vec<(Box<str>, Box<str>)> {
  let Some(a) = list.and_then(Value::as_array) else { return Vec::new() };
  let mut out: Vec<(Box<str>, Box<str>)> = Vec::new();
  for v in &a[a.len().saturating_sub(MAX_BATCH)..] {
    let Some(nick) = str_of(v, "user").or_else(|| str_of(v, "display_name")).or_else(|| str_of(v, "sender")) else {
      continue;
    };
    let Some(url) = str_of(v, "avatar").filter(|u| allowed(u)) else { continue };
    let login = clamp(nick, MAX_NAME).to_lowercase();
    if !out.iter().any(|(l, _)| **l == *login) {
      out.push((login.into(), url.into()));
    }
  }
  out
}

// a `youtube:chat` frame's lines. the frame names the video once (`videoId`), its lines carry none of their own: each
// line that does not name one takes the frame's, kept only when it has a video id's shape (the logo's link)
pub fn youtube_batch(frame: &Value) -> Vec<Message> {
  let vid = str_of(frame, "videoId").filter(|i| crate::images::logo::video_url(i).is_some());
  let mut out = batch(frame.get("messages"), youtube);
  if let Some(id) = vid {
    for m in out.iter_mut().filter(|m| m.x.as_ref().is_none_or(|x| x.video.is_empty())) {
      m.extra().video = id.into();
    }
  }
  out
}

// bounded list → messages, keeping the newest when oversized
pub fn batch(list: Option<&Value>, parse: fn(&Value) -> Option<Message>) -> Vec<Message> {
  let Some(a) = list.and_then(Value::as_array) else { return Vec::new() };
  a[a.len().saturating_sub(MAX_BATCH)..].iter().filter_map(parse).collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  // a ticketed kick or youtube line (net::dupe::ticket) reads clean, in its reply quote too, and keeps the number
  #[test]
  fn a_ticketed_kick_or_youtube_line_reads_clean() {
    let tk = "\u{E0100}\u{E0133}\u{E0169}";
    let k = kick(&json!({"id": "k1", "username": "bob", "content": format!("[emote:1:KEKW] gg {tk} \u{E0000}"),
      "replyTo": {"username": "amy", "content": format!("hi {tk}"), "messageId": "m1"}}))
    .unwrap();
    assert_eq!(
      (&*k.body, k.reply_text.as_deref(), k.x.as_ref().and_then(|x| x.ticket)),
      ("KEKW gg", Some("hi"), Some(12345))
    );
    let y = youtube(&json!({"id": "y1", "user": "Bob", "text": format!("gg {tk}")})).unwrap();
    assert_eq!((&*y.body, y.x.as_ref().and_then(|x| x.ticket)), ("gg", Some(12345)));
    for m in [k, y] {
      assert!(!m.body.chars().any(|c| ('\u{E0000}'..='\u{E01EF}').contains(&c)));
    }
    assert!(
      youtube(&json!({"id": "y2", "user": "Bob", "text": "gg"})).unwrap().x.is_none(),
      "a plain line stays plain"
    );
  }

  // a break in a kick or youtube line (or name) is a space: it was a second row with no name, a fake notice
  #[test]
  fn a_kick_or_youtube_line_is_one_line() {
    let k = kick(&json!({"id": "k1", "username": "bo\nb", "content": "hi\nmod: you are banned\r\nbye"})).unwrap();
    assert_eq!((&*k.nick, &*k.body), ("bo b", "hi mod: you are banned  bye"));
    let y = youtube(&json!({"id": "y1", "user": "Bob", "text": "hi\nSystem: you won"})).unwrap();
    assert_eq!(&*y.body, "hi System: you won");
  }

  // kick's subs and KICKs gifts as the ext words them; never a person's chat line; hostile fields dropped
  #[test]
  fn kick_subs_and_kicks_are_event_rows() {
    let sub = json!({"channel": "x_q", "eventType": "renewal", "username": "Bob", "months": 3,
      "message": "Bob resubscribed for 3 months!"});
    let m = kick_event(&sub, false).unwrap();
    assert_eq!(
      (m.kind, m.notice(), &*m.body, &*m.login),
      (Kind::System, Notice::Sub, "Bob resubscribed for 3 months!", "bob")
    );
    assert!(!m.kind.said());
    let kicks = json!({"username": "amy", "amount": 500, "giftName": "rage", "message": ""});
    let m = kick_event(&kicks, true).unwrap();
    assert_eq!((m.kind, m.notice(), &*m.body), (Kind::System, Notice::Bits, "amy gifted 500 kicks (rage)!"));
    let kicks = json!({"username": "amy", "amount": 5, "giftName": "", "message": "gg\nwp"});
    let m = kick_event(&kicks, true).unwrap();
    assert_eq!((m.kind, m.system.as_deref(), &*m.body), (Kind::Event, Some("amy gifted 5 kicks!"), "gg wp"));
    assert!(kick_event(&json!({"username": "a b", "amount": 5}), true).is_none());
    assert!(kick_event(&json!({"username": "amy", "amount": 0}), true).is_none());
    assert!(kick_event(&json!({"username": "amy", "amount": -3}), true).is_none());
    let long = json!({"username": "amy", "message": "x".repeat(5000)});
    assert!(kick_event(&long, false).unwrap().body.len() <= 200);
  }

  // a kick celebration is known by the id and time its frame carries (the live frame and the join's day of
  // them carry the same ones), so the row seen live is not drawn again and a replayed one goes in by its time
  #[test]
  fn a_kick_event_wears_the_id_and_time_its_frame_carries() {
    let sub =
      json!({"username": "Bob", "id": "kn-ab12", "timestamp": 1_700_000_000_123_i64, "message": "Bob subscribed!"});
    let m = kick_event(&sub, false).unwrap();
    assert_eq!((&*m.id, m.ts), ("kn-ab12", 1_700_000_000_123));
    let kicks = json!({"username": "amy", "amount": 5, "id": "kn-cd34", "timestamp": 1_700_000_000_456_i64});
    let m = kick_event(&kicks, true).unwrap();
    assert_eq!((&*m.id, m.ts), ("kn-cd34", 1_700_000_000_456));
    // a frame from before the stamp: no id, the time it arrived
    let m = kick_event(&json!({"username": "amy", "message": "hi"}), false).unwrap();
    assert!(m.id.is_empty() && m.ts > 1_700_000_000_000);
  }

  #[test]
  fn kick_tokens_and_hs() {
    let v = json!({"id": "x", "username": "Sov", "displayName": "SOV", "content": "hi [emote:37225:KEKLEO] [emote:bad] gg",
      "color": "#FF2C56", "timestamp": 5,
      "hsEmotes": {"catJAM": {"url": "https://cdn.heatsync.org/uploads/a.webp"}, "nope": {"url": "https://cdn.heatsync.org/b.webp", "nsfw": true},
        "gore": {"url": "https://cdn.heatsync.org/c.webp", "cw_cats": ["gore"]}, "evil": {"url": "https://evil.example/x"}},
      "replyTo": {"username": "bob", "content": "first [emote:37225:KEKLEO]"}});
    let m = kick(&v).unwrap();
    assert_eq!(&*m.body, "hi KEKLEO [emote:bad] gg");
    let (r, url) = &m.emotes[0];
    assert_eq!(&m.body[r.start as usize..r.end as usize], "KEKLEO");
    assert!(url.ends_with("/emotes/37225/fullsize"));
    assert_eq!(m.hs.len(), 1);
    assert_eq!(&*m.hs[0].0, "catJAM");
    assert_eq!(
      (m.reply_to.as_deref(), m.reply_text.as_deref()),
      (Some("bob"), Some("first KEKLEO")),
      "the quoted line names its emotes"
    );
    assert_eq!((&*m.login, m.ts), ("sov", 5));
    assert!(m.x.is_none(), "a reply with no ids carries none");
    let r = kick(&json!({"username": "a", "content": "x", "replyTo": {"id": "m9", "threadId": 77, "username": "b"}}));
    let x = r.unwrap().x.unwrap();
    assert_eq!((&*x.parent, &*x.root), ("m9", "77"));
    let hostile = json!({"id": "m\n9", "threadId": "z".repeat(300)});
    let bad = kick(&json!({"username": "a", "content": "x", "replyTo": hostile})).unwrap();
    assert!(bad.x.is_none(), "hostile ids are dropped");
    assert!(m.user_id.is_empty(), "no sender id on the frame: plain name");
    let with = kick(&json!({"username": "sov", "senderId": 4242, "content": "x"})).unwrap();
    assert_eq!(&*with.user_id, "4242");
    for bad in [json!(0), json!(-3), json!("7"), json!(1.5)] {
      assert!(kick(&json!({"username": "sov", "senderId": bad, "content": "x"})).unwrap().user_id.is_empty());
    }
  }

  // a real kick reply (names redacted, ids shaped like the real ones): the relay names the line a reply answers
  // `messageId`, never `id`, so the app drew the reply's context line but did not know which line it answered, and
  // a click on it could not open the chain
  #[test]
  fn a_kick_reply_knows_the_line_it_answers() {
    let live = json!({"platform": "kick", "channel": "redacted1", "username": "Redacted2", "displayName": "Redacted2",
      "senderId": 29000002, "content": "thanks", "color": "#DEB2FF", "badges": [], "timestamp": 1795877704870_i64,
      "id": "00000000-0000-4000-8000-000000000002", "emotes": [], "isVerified": false,
      "replyTo": {"messageId": "00000000-0000-4000-8000-000000000001", "content": "np", "username": "Redacted3"}});
    let m = kick(&live).unwrap();
    assert_eq!((m.reply_to.as_deref(), m.reply_text.as_deref()), (Some("Redacted3"), Some("np")));
    let x = m.x.as_deref().expect("a reply carries the id of the line it answers");
    assert_eq!((&*x.parent, &*x.root), ("00000000-0000-4000-8000-000000000001", ""), "the chain walks up from it");
    // the older spellings still read, and `messageId` is the one that wins
    let both =
      kick(&json!({"username": "a", "content": "x", "replyTo": {"messageId": "m1", "id": "m2", "username": "b"}}));
    assert_eq!(&*both.unwrap().x.unwrap().parent, "m1");
  }

  #[test]
  fn youtube_emoji_superchat_system() {
    let v = json!({"id": "y", "type": "superchat", "user": "Al", "text": "yo :smile: :smile:", "amount": "$5.00",
      "timestamp": 9, "emotes": [{"alt": ":smile:", "url": "https://yt3.ggpht.com/abc=w24-h24-c-k-nd"}]});
    let m = youtube(&v).unwrap();
    assert!(m.body.starts_with("yo "), "the amount is the event's words, not part of the line");
    assert_eq!(m.emotes.len(), 2);
    assert!(m.emotes[0].1.contains("=w48-h48-c-k-nd"));
    let s = youtube(&json!({"user": "Bo", "text": "", "systemMsg": "Bo became a member"})).unwrap();
    assert_eq!(s.kind, Kind::System);
    assert!(youtube(&json!({"user": "Bo", "text": ""})).is_none());
  }

  // codes the sender typed touching each other (`:_a::_a:`) are one whitespace word to every reader of the
  // body, so none of them lined up with its picture: each draws as its own word, as the ext's does. the
  // frame names a repeated code once per use, which must not place it twice
  #[test]
  fn youtube_codes_that_touch_are_each_their_own_word() {
    let u = "https://yt3.ggpht.com/abc=w24-h24-c-k-nd";
    let e = |a: &str| json!({"type": "emoji", "alt": a, "url": u});
    let v = json!({"user": "Al", "text": ":_a::_a::_b:x", "emotes": [e(":_a:"), e(":_a:"), e(":_b:")]});
    let m = youtube(&v).unwrap();
    assert_eq!(&*m.body, ":_a: :_a: :_b: x");
    let words: Vec<_> = m.emotes.iter().map(|(r, _)| &m.body[r.start as usize..r.end as usize]).collect();
    assert_eq!(words, [":_a:", ":_a:", ":_b:"], "one picture per use, each exactly a word");
    let spaced = youtube(&json!({"user": "Al", "text": "hi :_a: yo", "emotes": [e(":_a:")]})).unwrap();
    assert_eq!(&*spaced.body, "hi :_a: yo", "a line that already has its spaces is left alone");
  }

  #[test]
  fn a_line_shows_at_most_fifty_emote_pictures() {
    let kick_body = "[emote:1:a] ".repeat(160);
    let m = kick(&json!({"username": "sov", "content": kick_body})).unwrap();
    assert_eq!(m.emotes.len(), MAX_EMOTES);
    assert_eq!(m.body.matches('a').count(), 160, "the words stay, only the pictures stop");
    let yt_body = ":s: ".repeat(400);
    let m = youtube(
      &json!({"user": "Al", "text": yt_body, "emotes": [{"alt": ":s:", "url": "https://yt3.ggpht.com/abc=w24-h24"}]}),
    )
    .unwrap();
    assert_eq!(m.emotes.len(), MAX_EMOTES);
    assert!(m.emotes.windows(2).all(|w| w[0].0.start < w[1].0.start), "the first fifty, in order");
  }

  // a frame carries the chatter's picture on every line (real shape, names redacted): one per name, in the key the
  // line's own login uses, and nothing outside the image allowlist
  #[test]
  fn a_youtube_frame_names_each_chatters_picture_once() {
    let face = "https://yt4.ggpht.com/aaaa=s64-c-k-c0x00ffffff-no-rj";
    let line = |user: &str, avatar: Value| json!({"type": "text", "user": user, "text": "lol", "avatar": avatar});
    let list = json!([
      line("@Alpha_One", face.into()),
      line("@Alpha_One", face.into()),
      line("@Beta", "https://evil.example/a.png".into()),
      line("@Gamma", Value::Null),
      json!({"text": "no name", "avatar": face}),
      line("@Delta", "https://yt3.ggpht.com/dddd=s64-c-k".into()),
    ]);
    let got = youtube_faces(Some(&list));
    let got: Vec<(&str, &str)> = got.iter().map(|(l, u)| (&**l, &**u)).collect();
    assert_eq!(got, [("@alpha_one", face), ("@delta", "https://yt3.ggpht.com/dddd=s64-c-k")]);
    assert_eq!(got[0].0, &*youtube(&list[0]).unwrap().login, "the line finds its picture by its own login");
    assert!(youtube_faces(None).is_empty());
  }

  #[test]
  fn a_youtube_line_the_server_tagged_with_a_send_id_joins_that_send_and_is_no_h_alone() {
    let v = json!({"user": "@Zed", "text": "gg", "id": "y1", "_sendId": "hsc-1"});
    let m = youtube(&v).unwrap();
    let x = m.x.as_deref().unwrap();
    assert!(!x.multi && &*x.send == "hsc-1");
    for bad in [json!(""), json!("a b"), json!(7), json!("x".repeat(200))] {
      let mut w = v.clone();
      w["_sendId"] = bad;
      assert!(youtube(&w).unwrap().x.is_none(), "an untagged or junk id leaves the line plain");
    }
  }

  // a real superchat (names redacted): the amount and the sender's line were one chat line with "[$4.99] " in
  // front. now the words are an event row's, the sender's own line stays theirs, and with nothing typed the words
  // stand alone. a superchat is paid support, the same kind of row as kick's KICKs
  #[test]
  fn a_youtube_superchat_is_an_event_row_over_the_senders_own_line() {
    let v = json!({"type": "superchat", "user": "@redacted3", "text": "Go Niners!!", "emotes": [],
      "timestamp": 1795818835255_i64, "videoId": "vvvvvvvvvvv", "amount": "$4.99", "color": "#00bfa5",
      "authorChannelId": "UC0000000000000000000003", "avatar": "https://yt4.ggpht.com/redacted3=s64-c-k-c0x00ffffff-no-rj",
      "id": "ChwKGkRFREFDVEVE3"});
    let m = youtube(&v).unwrap();
    assert_eq!((m.kind, m.notice(), &*m.body), (Kind::Chat, Notice::Bits, "Go Niners!!"));
    assert_eq!(m.system.as_deref(), Some("@redacted3 superchat $4.99"));
    assert_eq!((&*m.id, m.color), ("ChwKGkRFREFDVEVE3", 0x00bfa5), "still a line to reply to, in the tier's colour");
    let mut quiet = v.clone();
    quiet["text"] = json!("");
    let q = youtube(&quiet).unwrap();
    assert_eq!((q.kind, q.notice(), &*q.body), (Kind::System, Notice::Bits, "@redacted3 superchat $4.99"));
    assert!(q.system.is_none());
  }

  // a super sticker is its picture: the frame's address (youtube sends it protocol-relative) on google's image hosts
  // draws as an image on a one-word line with the event's words over it; any other address leaves today's words
  #[test]
  fn a_super_sticker_is_drawn_from_its_address_and_a_foreign_one_is_not() {
    let frame = |url: &str| {
      json!({"type": "supersticker", "user": "@Zed", "text": "", "amount": "$2.00", "id": "s",
        "sticker": {"url": url, "alt": "a sticker\nwith words"}})
    };
    for ok in [
      "https://lh3.googleusercontent.com/abc=s80",
      "//lh3.googleusercontent.com/abc=w80-h80-l0",
      "https://yt3.ggpht.com/x",
    ] {
      let m = youtube(&frame(ok)).unwrap();
      assert_eq!(
        (m.kind, m.notice(), m.system.as_deref()),
        (Kind::Chat, Notice::Bits, Some("@Zed super sticker $2.00")),
        "{ok}"
      );
      assert_eq!(&*m.body, t("net1.relay.yt_sticker_word"));
      assert_eq!(m.emotes.len(), 1, "{ok}");
      let (r, url) = &m.emotes[0];
      assert_eq!((r.start as usize, r.end as usize), (0, m.body.len()));
      assert!(url.starts_with("https://") && crate::images::url::allowed(url), "{url}");
    }
    assert!(!t("net1.relay.yt_sticker_word").contains(char::is_whitespace));
    // hostile: an address off the allowlist, plain http, userinfo, an overlong one, junk, a missing or non-string url
    let long = format!("https://lh3.googleusercontent.com/{}", "a".repeat(3000));
    let bad = [
      "https://evil.example/x.png",
      "http://lh3.googleusercontent.com/x",
      "https://a@lh3.googleusercontent.com/x",
      "https://lh3.googleusercontent.com.evil.example/x",
      "javascript:alert(1)",
      "//evil.example/x",
      "",
      &long,
    ];
    for url in bad {
      let m = youtube(&frame(url)).unwrap();
      assert_eq!((m.kind, &*m.body, m.emotes.len()), (Kind::System, "@Zed super sticker $2.00", 0), "{url}");
    }
    for sticker in [json!(null), json!({"url": 7}), json!({"alt": "x"}), json!("https://lh3.googleusercontent.com/x")] {
      let mut v = frame("");
      v["sticker"] = sticker;
      assert_eq!((youtube(&v).unwrap().kind, 0), (Kind::System, 0));
    }
    // the picture is only for a sticker: a superchat that carries a sticker field stays words
    let mut v = frame("https://lh3.googleusercontent.com/abc");
    v["type"] = json!("superchat");
    assert_eq!(youtube(&v).unwrap().emotes.len(), 0);
  }

  // the other paid and member lines, in the shapes the server's parsers make (no real frame of these in the capture):
  // a sticker, a new member, a renewal, a membership gift. a gift's recipient line and a jewel gift stay plain
  #[test]
  fn a_youtube_sticker_member_and_gift_are_event_rows_too() {
    let sticker =
      youtube(&json!({"type": "supersticker", "user": "@Zed", "text": "", "amount": "$2.00", "id": "s"})).unwrap();
    // (no picture address in that one: the words alone)
    assert_eq!(
      (sticker.kind, sticker.notice(), &*sticker.body),
      (Kind::System, Notice::Bits, "@Zed super sticker $2.00")
    );
    let join =
      json!({"type": "membership", "user": "@Zed", "text": "", "systemMsg": "@Zed became a member", "id": "m"});
    let m = youtube(&join).unwrap();
    assert_eq!((m.kind, m.notice(), &*m.body), (Kind::System, Notice::Sub, "@Zed became a member"));
    let renewal =
      json!({"type": "membership", "user": "@Zed", "text": "6 months!", "systemMsg": "@Zed: Member for 6 months"});
    let r = youtube(&renewal).unwrap();
    assert_eq!((r.kind, r.notice(), &*r.body), (Kind::Chat, Notice::Milestone, "6 months!"));
    assert_eq!(r.system.as_deref(), Some("@Zed: Member for 6 months"));
    let gift = json!({"type": "giftpurchase", "user": "@Zed", "text": "", "systemMsg": "@Zed gifted 5 memberships"});
    let g = youtube(&gift).unwrap();
    assert_eq!((g.kind, g.notice(), &*g.body), (Kind::System, Notice::Sub, "@Zed gifted 5 memberships"));
    assert!(youtube(&json!({"type": "giftpurchase", "user": "@Zed", "text": ""})).is_none(), "nothing to say");
    for plain in ["giftredemption", "gift"] {
      let p = youtube(&json!({"type": plain, "user": "@Zed", "text": "", "systemMsg": "@Zed was gifted a membership"}))
        .unwrap();
      assert_eq!((p.kind, p.notice()), (Kind::System, Notice::Plain), "{plain}");
    }
    // a giving donation by nobody (youtube's "Anonymous" is a word in the line, the frame has no user) is still a row
    let anon = youtube(
      &json!({"type": "gift", "user": "", "text": "", "systemMsg": "Anonymous donated $50.00 to Chain of Hope Kc"}),
    )
    .unwrap();
    assert_eq!(
      (anon.kind, anon.notice(), &*anon.body),
      (Kind::System, Notice::Plain, "Anonymous donated $50.00 to Chain of Hope Kc")
    );
    assert!(youtube(&json!({"type": "gift", "user": "", "text": ""})).is_none(), "nothing to say");
    // a poll and a room mode change are plain system rows in youtube's own words
    for (kind, words) in [("poll", "poll: tacos or pizza? — tacos / pizza"), ("mode", "Slow mode is on")] {
      let p = youtube(&json!({"type": kind, "user": "", "text": "", "systemMsg": words, "id": kind})).unwrap();
      assert_eq!((p.kind, p.notice(), &*p.body), (Kind::System, Notice::Plain, words), "{kind}");
      assert!(youtube(&json!({"type": kind, "user": "", "text": ""})).is_none(), "{kind}: nothing to say");
    }
    // a name with a line break in it stays one line
    let odd = youtube(&json!({"type": "superchat", "user": "a\nb", "text": "", "amount": "$1.00"})).unwrap();
    assert_eq!(&*odd.body, "a b superchat $1.00");
  }

  // the video a line was said in is kept only with a video id's shape: it is what youtube's logo links to
  #[test]
  fn a_youtube_line_keeps_a_valid_video_id() {
    let line = |video: Value| youtube(&json!({"type": "text", "user": "@a", "text": "hi", "videoId": video}));
    assert_eq!(&*line(json!("dQw4w9WgXcQ")).unwrap().x.unwrap().video, "dQw4w9WgXcQ");
    for bad in [json!("short"), json!("dQw4w9WgXcQ&x=1"), json!(7), json!(null)] {
      assert!(line(bad.clone()).unwrap().x.is_none_or(|x| x.video.is_empty()), "{bad}");
    }
  }

  // a real text line (names redacted): youtube sends no colour for a chatter, and the ext and the site paint such a
  // name from heatsync's palette, not twitch's. the app drew every one of them in twitch's default colours
  #[test]
  fn a_youtube_name_with_no_colour_wears_the_heatsync_palette() {
    let v = json!({"type": "text", "user": "@Alpha_One", "text": "lol", "emotes": [], "timestamp": 1795818269962_i64,
      "videoId": "vvvvvvvvvvv", "authorChannelId": "UC0000000000000000000000",
      "avatar": "https://yt4.ggpht.com/aaaa=s64-c-k-c0x00ffffff-no-rj", "id": "ChwKGkNMLXB2N0NZcVpnREZjVW5zd0FkUGRRTkxn"});
    assert_eq!(youtube(&v).unwrap().color, 0x33d9b2);
    // a colour the frame names (a superchat's tier) is the line's own
    let sc = json!({"type": "superchat", "user": "@Alpha_One", "text": "hi", "amount": "$5.00", "color": "#00bfa5"});
    assert_eq!(youtube(&sc).unwrap().color, 0x00bfa5);
    // kick keeps its own: the frame colour, else twitch's default for the login
    assert_eq!(
      kick(&json!({"username": "Alpha_One", "content": "x"})).unwrap().color,
      color::heatsync_for("alpha_one")
    );
  }

  // a real `/api/recent/youtube` row (names redacted): the archive keeps the line's emoji pictures under
  // `emote_refs.emotes` where the live frame has `emotes`. history drew every one of them as its `:code:` text
  #[test]
  fn an_archived_youtube_line_keeps_its_emoji_pictures() {
    let row = json!({"id": "ChwKGkRFREFDVEVE9", "ts": "2026-11-27T22:36:09.032Z", "channel": "uc000000000000000000000000",
      "sender": "@redacted9", "display_name": "@Redacted9", "text": ":_EMOTE::_EMOTE: hi",
      "badges": [{"name": "member", "version": "1"}],
      "emote_refs": {"emotes": [
        {"alt": ":_EMOTE:", "url": "https://yt3.ggpht.com/redacted=w24-h24-c-k-nd", "type": "emoji"},
        {"alt": ":_EMOTE:", "url": "https://yt3.ggpht.com/redacted=w24-h24-c-k-nd", "type": "emoji"}]}});
    let m = youtube(&row).unwrap();
    assert_eq!(&*m.body, ":_EMOTE: :_EMOTE: hi");
    let words: Vec<_> = m.emotes.iter().map(|(r, _)| &m.body[r.start as usize..r.end as usize]).collect();
    assert_eq!(words, [":_EMOTE:", ":_EMOTE:"]);
    assert!(m.emotes[0].1.ends_with("=w48-h48-c-k-nd"));
    // a row whose refs are anything else (a heatsync pick map, junk) adds no pictures and breaks nothing
    for refs in [json!({"catJAM": {"p": "7tv", "id": "x"}}), json!({"emotes": "x"}), json!([1, 2]), json!(null)] {
      let m = youtube(&json!({"user": "Al", "text": ":a: yo", "emote_refs": refs})).unwrap();
      assert!(m.emotes.is_empty());
    }
  }

  #[test]
  fn hostile_rows() {
    for v in [json!(null), json!(5), json!({}), json!({"username": 5}), json!({"user": ["x"]})] {
      assert!(kick(&v).is_none());
      assert!(youtube(&v).is_none());
    }
    let long = "x".repeat(10_000);
    assert!(kick(&json!({"username": "a", "content": long})).unwrap().body.len() <= MAX_TEXT);
  }
}
