// your own twitch line, said on another device (the phone, the extension, the terminal app), as heatsync's copy of the
// room carries it. twitch's irc is not the only road these lines can come by, and the app must not hang on it: the
// copy is held back a moment (app/own_copy.rs) and drawn only if the irc socket never handed the line over. other
// people's copies are never parsed here: a frame is looked at only when it names one of your own logins
use serde_json::Value;

use crate::model::ident;
use crate::model::message::Message;
use crate::net::irc::{self, Chat};

const MAX_NAMES: usize = 8;
const MAX_TAG: usize = 2_000;

// the logins that are yours on twitch, as the frame writes a sender (`"username":"<login>"`, lowercase)
pub fn needles(names: &[Box<str>]) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  for n in names {
    let n = n.trim().to_ascii_lowercase();
    let n = n.strip_prefix('@').unwrap_or(&n);
    let needle = format!(r#""username":"{n}""#);
    if ident::twitch_room(n) && !out.contains(&needle) && out.len() < MAX_NAMES {
      out.push(needle);
    }
  }
  out
}

// a server copy worth parsing: one that names a login of yours (the text is looked at, nothing is parsed)
pub fn yours(text: &str, needles: &[String]) -> bool {
  needles.iter().any(|n| text.contains(n.as_str()))
}

// a tag value as irc writes it
fn esc(s: &str) -> String {
  let mut out = String::with_capacity(s.len().min(MAX_TAG));
  for c in s.chars().take(MAX_TAG) {
    match c {
      '\\' => out.push_str("\\\\"),
      ';' => out.push_str("\\:"),
      ' ' => out.push_str("\\s"),
      '\r' => out.push_str("\\r"),
      '\n' => out.push_str("\\n"),
      c if c.is_control() => {}
      c => out.push(c),
    }
  }
  out
}

fn text<'a>(m: &'a Value, k: &str) -> &'a str {
  m.get(k).and_then(Value::as_str).unwrap_or("")
}

// the frame's privmsg, if it is yours, as the line twitch would have handed our own socket
pub fn line(v: &Value, mine: &[String]) -> Option<(Box<str>, Message)> {
  let ch = v.get("channel").and_then(Value::as_str).filter(|c| ident::twitch_room(c))?;
  let m = v.get("message")?;
  if text(m, "type") != "privmsg" {
    return None;
  }
  let user = text(m, "username");
  let id = text(m, "id");
  if !ident::twitch_room(user) || !mine.iter().any(|n| *n == format!(r#""username":"{user}""#)) {
    return None;
  }
  if !(1..=100).contains(&id.len()) || id.chars().any(char::is_control) {
    return None;
  }
  let reply = m.get("replyTo").filter(|r| r.is_object());
  let mut tags = vec![
    format!("id={}", esc(id)),
    format!("display-name={}", esc(text(m, "displayName"))),
    format!("user-id={}", esc(text(m, "userId"))),
    format!("badges={}", esc(text(m, "badges"))),
    format!("badge-info={}", esc(text(m, "badgeInfo"))),
    format!("color={}", esc(text(m, "color"))),
  ];
  if let Some(ts) = m.get("timestamp").and_then(Value::as_i64) {
    tags.push(format!("tmi-sent-ts={ts}"));
  }
  if m.get("isFirstMsg").and_then(Value::as_bool) == Some(true) {
    tags.push("first-msg=1".into());
  }
  match reply {
    // the server dropped the `@parent ` the words began with: the places the emotes sit moved, so they are not told
    Some(r) => {
      tags.push(format!("reply-parent-display-name={}", esc(text(r, "username"))));
      tags.push(format!("reply-parent-msg-body={}", esc(text(r, "content"))));
      tags.push(format!("reply-parent-msg-id={}", esc(text(r, "messageId"))));
      tags.push(format!("reply-thread-parent-msg-id={}", esc(text(r, "threadId"))));
    }
    None => tags.push(format!("emotes={}", esc(text(m, "emotes")))),
  }
  let words = text(m, "content");
  let words = match m.get("isAction").and_then(Value::as_bool) {
    Some(true) => format!("\u{1}ACTION {words}\u{1}"),
    _ => words.to_owned(),
  };
  let raw = format!("@{} :{user}!{user}@{user}.tmi.twitch.tv PRIVMSG #{ch} :{words}", tags.join(";"));
  match irc::to_chat(&irc::parse(&raw)?)? {
    (_, Chat::Msg(msg)) if msg.kind.said() => Some((ch.into(), msg)),
    _ => None,
  }
}
