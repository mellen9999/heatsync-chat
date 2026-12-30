// the same chat in every heatsync client: one recorded stream (src/app/chat-parity.vectors.json, a byte copy of the
// extension's) goes through this app's own readers: twitch's irc lines as twitch sends them, everything else as the
// server's frames. what the app drew is read back as rows (mark, name, colour, badges, flags, fill, words with each
// picture as its id) and held to the extension's rows, which are the spec. where this client differs on purpose the
// file's `settled` says why; a red test names the first row that drifted.
//   HSC_PARITY_DUMP=/tmp/rows.json cargo test --release chatparity    writes the rows this client drew
use super::*;
use crate::emotes::{Emote, Provider};
use crate::model::message::{Kind as MsgKind, Message, Notice, flag};
use crate::net::auth::Me;
use crate::net::hs_ws::Tap;
use crate::net::irc;
use crate::ui::chat_view::parity;
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("chat-parity.vectors.json");
const SHA: &str = include_str!("chat-parity.vectors.sha256");

#[test]
fn the_vendored_chat_stream_is_the_extensions() {
  let got: String = ring::digest::digest(&ring::digest::SHA256, FIXTURE.as_bytes())
    .as_ref()
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect();
  assert_eq!(got, SHA.trim(), "the vendored stream was edited: refresh it with scripts/sync-chat-parity.sh");
}

fn me(name: &str) -> Me {
  Me {
    username: name.into(),
    platform: "twitch".into(),
    twitch: Some(name.into()),
    twitch_id: Some(7),
    names: vec![name.into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

fn emotes(app: &mut App, fx: &Value, room: &str) {
  for p in [("7tv", Provider::SevenTv), ("bttv", Provider::Bttv), ("ffz", Provider::Ffz)] {
    let set = fx["emotes"]
      .as_array()
      .unwrap()
      .iter()
      .filter(|e| e["provider"] == p.0)
      .map(|e| {
        let id = e["id"].as_str().unwrap();
        let url = match p.0 {
          "7tv" => format!("https://cdn.7tv.app/emote/{id}/2x.webp"),
          "bttv" => format!("https://cdn.betterttv.net/emote/{id}/2x.webp"),
          _ => format!("https://cdn.frankerfacez.com/emote/{id}/2"),
        };
        let w = e["w"].as_u64().unwrap_or(0) as u16;
        let h = e["h"].as_u64().unwrap_or(0) as u16;
        (
          e["name"].as_str().unwrap().into(),
          Emote { url: url.into(), w, h, zero_width: e["zw"].as_bool().unwrap_or(false), season: None, cw: 0 },
        )
      })
      .collect();
    app.res.emotes.set(Some(room), p.1, set);
  }
}

fn boot(fx: &Value) -> App {
  let room = &fx["room"];
  let (twitch, yt) = (room["twitch"].as_str().unwrap(), room["youtube"].as_str().unwrap());
  let (net, _rx) = Net::tap();
  let tab = format!("{twitch} kick:{} yt:@{yt}", room["kick"].as_str().unwrap());
  let mut app = App::new(net, vec![tab.into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  app.on_net(NetEvent::Me(Some(me(room["me"].as_str().unwrap()))));
  emotes(&mut app, fx, twitch);
  app
}

fn stamp(raw: &str) -> String {
  raw.replace("@T@", &now_ms().to_string())
}

// every frame of the stream in order, through the readers the sockets use
fn drawn() -> (App, Value) {
  let fx: Value = serde_json::from_str(FIXTURE).expect("chat-parity.vectors.json");
  let mut app = boot(&fx);
  let room = &fx["room"];
  let (twitch, kick) = (room["twitch"].as_str().unwrap(), room["kick"].as_str().unwrap());
  // a youtube feed is named by its handle, `@` and all, in the tab and in the frames
  let yt = format!("@{}", room["youtube"].as_str().unwrap());
  let mut tap = Tap::join(
    &[(Platform::Twitch, twitch), (Platform::Kick, kick), (Platform::Youtube, &yt)],
    &[room["me"].as_str().unwrap()],
  );
  for f in fx["frames"].as_array().unwrap() {
    let mut frame = f["frame"].clone();
    if frame["channelId"] == room["youtube"] {
      frame["channelId"] = yt.as_str().into();
    }
    let f = &json!({"frame": frame, "irc": f["irc"]});
    // twitch lines come over irc, as twitch sends them; heatsync's copy of the line is read for its picture refs
    if let Some(lines) = f["irc"].as_array() {
      for l in lines {
        let raw = stamp(l.as_str().unwrap());
        if let Some((ch, ev)) = irc::parse(&raw).and_then(|l| irc::to_chat(&l)) {
          app.on_chat(&ch, ev);
        }
      }
      for ev in tap.hear(&f["frame"]) {
        app.on_net(ev);
      }
    } else {
      for ev in tap.hear(&f["frame"]) {
        app.on_net(ev);
      }
    }
    // youtube's lines drip out at their real pace: the recorded stream does not wait for it
    let waiting = app.pacer.flush(&yt);
    app.relay_show(Platform::Youtube, &yt, waiting, false);
  }
  (app, fx)
}

fn badge_ids(m: &Message) -> Vec<String> {
  m.badges.iter().map(|(set, _)| set.to_string()).collect()
}

fn notice_name(n: Notice) -> &'static str {
  match n {
    Notice::Sub => "sub",
    Notice::Raid => "raid",
    Notice::Bits => "cheer",
    Notice::ModAnniv => "modanniv",
    Notice::Announce => "announce",
    Notice::Streak => "streak",
    Notice::Milestone => "milestone",
    Notice::Redeem => "redeem",
    Notice::Plain => "notice",
  }
}

// the words of a stream line (went live, switched, offline): its head and tail runs, the glyph dropped
fn stream_words(m: &Message) -> String {
  let x = m.x.as_deref();
  let mut all: String = x.into_iter().flat_map(|x| x.head.iter().chain(x.tail.iter())).map(|s| &*s.text).collect();
  // a title is the row's body, drawn after the tail's dim dot and the row's own space
  if !m.body.is_empty() {
    all.push(' ');
    all.push_str(&m.body);
  }
  all.trim().trim_start_matches(['●', '→', '◆']).trim().to_string()
}

fn row_of(app: &mut App, m: &Message) -> Value {
  let seen = parity::read(&mut app.res, "probechan", m);
  let mut r = Map::new();
  r.insert(
    "mark".into(),
    match m.platform {
      Platform::Twitch => "T",
      Platform::Kick => "K",
      Platform::Youtube => "Y",
    }
    .into(),
  );
  let notice = m.notice();
  let said = !seen.body.is_empty() && m.kind != MsgKind::System;
  let streamed = m.kind == MsgKind::Event && m.x.as_deref().is_some_and(|x| !x.tail.is_empty());
  // a line a notice rides on (a redeem, a bits line) is a chat line with a flag; the label above it is not a row
  let paid = m.x.as_deref().is_some_and(|x| x.bits > 0);
  let chat =
    matches!(m.kind, MsgKind::Chat | MsgKind::Action) && (matches!(notice, Notice::Plain | Notice::Redeem) || paid);
  let (kind, what) = if streamed {
    let words = stream_words(m);
    (
      "event",
      Some(if words.starts_with("went live") {
        "live"
      } else if words.starts_with("switched") {
        "switch"
      } else {
        "offline"
      }),
    )
  } else if chat {
    (if m.kind == MsgKind::Action { "action" } else { "chat" }, None)
  } else {
    ("notice", Some(notice_name(notice)))
  };
  r.insert("kind".into(), kind.into());
  if let Some(w) = what {
    r.insert("what".into(), w.into());
  }
  // the whole line of a notice: a stream line's words, the server's line, or the body when nobody said anything
  let (headline, body) = if streamed {
    let words = stream_words(m);
    let (head, title) = words.split_once(" · ").unwrap_or((&words, ""));
    (Some(head.to_string()), title.to_string())
  } else if chat || notice == Notice::Announce {
    (None, seen.body.clone())
  } else if let Some(s) = &m.system {
    (Some(s.to_string()), seen.body.clone())
  } else {
    (Some(seen.body.clone()), String::new())
  };
  if let Some(h) = headline.filter(|h| !h.is_empty()) {
    r.insert("headline".into(), h.into());
  }
  let sender = chat || streamed || said || m.system.is_some() && !body.is_empty();
  if sender && !m.nick.is_empty() {
    r.insert("name".into(), (&*m.nick).into());
    // a stream line names the streamer in the stream's own words: its name has no colour of its own to compare
    if let Some(c) = seen.ink.filter(|_| !streamed) {
      r.insert("color".into(), format!("#{c:06x}").into());
    }
  }
  let badges = badge_ids(m);
  if !badges.is_empty() {
    r.insert("badges".into(), json!(badges));
  }
  let mut flags: Vec<String> = Vec::new();
  if m.has(flag::FIRST) {
    flags.push("first".into());
  }
  if m.has(flag::HIGHLIGHTED) {
    flags.push("highlight".into());
  }
  if notice == Notice::Redeem && chat {
    flags.push("redeem".into());
  }
  if let Some(x) = m.x.as_deref()
    && x.bits > 0
  {
    flags.push(format!("bits:{}", x.bits));
  }
  if !flags.is_empty() {
    r.insert("flags".into(), json!(flags));
  }
  // the label line over a chat line: a redeem's or a highlight's own words, then twitch's first-message ring
  let mut labels: Vec<String> = Vec::new();
  if chat && (notice == Notice::Redeem || m.has(flag::HIGHLIGHTED)) {
    labels.extend(m.system.as_deref().map(str::to_string));
  }
  if m.has(flag::FIRST) && m.kind.said() {
    labels.push(t("ui.chat.first_message").to_string());
  }
  if !labels.is_empty() {
    r.insert("label".into(), labels.join(" + ").into());
  }
  if let Some(f) = seen.fill {
    r.insert("fill".into(), f.into());
  }
  if !body.is_empty() {
    r.insert("body".into(), body.into());
  }
  if let Some(to) = &m.reply_to {
    r.insert("reply".into(), (&**to).into());
  }
  if m.has(flag::CLEARED) {
    r.insert("gone".into(), if m.has(flag::DELETED) { "deleted" } else { "struck" }.into());
  }
  // the person a reply answers is the reply line's, not a name in the words
  let named: Vec<&String> =
    seen.named.iter().filter(|n| m.reply_to.as_deref().is_none_or(|to| !to.eq_ignore_ascii_case(n))).collect();
  if !named.is_empty() {
    r.insert("named".into(), json!(named));
  }
  Value::Object(r)
}

// the golden rows with this app's settled differences applied: `set` changes a row's keys (null takes one away),
// `drop` is a row this app does not draw, `insert` is a row only this app draws, standing before golden row `at`
fn expected(fx: &Value, who: &str) -> Vec<Value> {
  let golden = fx["rows"].as_array().cloned().unwrap_or_default();
  let ops: Vec<&Value> = fx["settled"].as_array().into_iter().flatten().filter(|o| o["app"] == who).collect();
  let mut out = Vec::new();
  for (i, row) in golden.into_iter().enumerate() {
    for o in ops.iter().filter(|o| o["op"] == "insert" && o["at"] == i) {
      out.push(o["row"].clone());
    }
    match ops.iter().find(|o| o["at"] == i && o["op"] != "insert") {
      Some(o) if o["op"] == "drop" => {}
      Some(o) => {
        let mut r = row;
        for (k, v) in o["row"].as_object().into_iter().flatten() {
          if v.is_null() {
            r.as_object_mut().unwrap().remove(k);
          } else {
            r[k] = v.clone();
          }
        }
        out.push(r);
      }
      None => out.push(row),
    }
  }
  let end = out.len();
  for o in ops.iter().filter(|o| o["op"] == "insert" && o["at"].as_u64().is_some_and(|a| a as usize >= end)) {
    out.push(o["row"].clone());
  }
  out
}

// the whispers tab: who it is from, the colour of the name, the words
fn whispers_of(app: &mut App) -> Vec<Value> {
  let Some(i) = app.tab_of(Kind::Whispers) else { return Vec::new() };
  let msgs: Vec<Message> = app.tabs[i].chat().msgs().cloned().collect();
  msgs
    .iter()
    .map(|m| {
      let seen = parity::read(&mut app.res, "probechan", m);
      json!({"name": &*m.nick, "color": format!("#{:06x}", seen.ink.unwrap_or(0)), "body": seen.body})
    })
    .collect()
}

#[test]
fn the_stream_reads_the_same_in_the_desktop() {
  let (mut app, fx) = drawn();
  let t = app.tabs.iter().position(|t| &*t.name == "probechan").expect("the merged tab");
  let msgs: Vec<Message> = app.tabs[t].chat().msgs().cloned().collect();
  // a whisper that lands while you read another tab is one cyan line in the chat on screen: its row is the whispers list's
  let got: Vec<Value> = msgs
    .iter()
    .filter(|m| m.x.as_deref().is_none_or(|x| x.words != crate::ui::theme::cyan()))
    .map(|m| row_of(&mut app, m))
    .collect();
  if let Ok(path) = std::env::var("HSC_PARITY_DUMP") {
    let w = whispers_of(&mut app);
    std::fs::write(path, serde_json::to_string_pretty(&json!({"rows": got, "whispers": w})).unwrap()).unwrap();
  }
  let want = expected(&fx, "desktop");
  assert_eq!(got, want, "the desktop's rows against the golden, with its settled differences");
  let w = whispers_of(&mut app);
  assert_eq!(w, fx["whispers"].as_array().cloned().unwrap_or_default(), "the whispers tab");
}
