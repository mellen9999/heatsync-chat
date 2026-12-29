// the frames the socket reads past the main match in hs_ws.rs: news the site and the ext take live that
// this client used to drop on the floor, and the count of every type nothing here reads at all
use serde_json::Value;

use super::{End, Out, State};
use crate::heatsync::valid_name;
use crate::images::url::allowed;
use crate::model::ident;
use crate::net::NetEvent;

// distinct unknown types kept: a hostile socket must not grow the table without end
pub(super) const MAX_UNKNOWN: usize = 64;

// the most feed rooms (beyond the thread) a socket holds: `new`, the logs of the person on screen, their profile
const MAX_FEEDS: usize = 8;

// a feed room the server takes (ws-handlers validateFeedKey): `new`, or `ulog:<platform>:<login>` for one person's
// archive lines. the login is lowercase `[a-z0-9_]`, or a youtube `@handle`
pub(crate) fn feed_key(key: &str) -> Option<Box<str>> {
  let key = key.to_ascii_lowercase();
  if key == "new" {
    return Some(key.into());
  }
  // a profile's room: its heatsync user id, digits
  if let Some(id) = key.strip_prefix("author:") {
    return ((1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())).then(|| key.into());
  }
  let (platform, login) = key.strip_prefix("ulog:")?.split_once(':')?;
  let ok = match (platform, login.strip_prefix('@')) {
    ("youtube", Some(h)) => {
      (3..=30).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    }
    ("twitch" | "kick", None) => {
      (1..=40).contains(&login.len()) && login.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }
    _ => false,
  };
  ok.then(|| key.into())
}

// a feed room asked for or let go: the frame to send now (none when it already is as asked)
pub(super) fn feed_cmd(st: &mut State, key: Box<str>, on: bool) -> Vec<Value> {
  let Some(key) = feed_key(&key) else { return Vec::new() };
  let changed = if on { st.feeds.len() < MAX_FEEDS && st.feeds.insert(key.clone()) } else { st.feeds.remove(&key) };
  let ty = if on { "feed:join" } else { "feed:leave" };
  if changed { vec![serde_json::json!({"type": ty, "feed": &*key})] } else { Vec::new() }
}

// a frame with no arm: counted by type, and named on stderr the first time it is seen, so a missing arm shows
// up in a log without one line per frame
pub(super) fn unknown(st: &mut State, ty: &str) {
  if let Some(n) = st.unknown.get_mut(ty) {
    *n = n.saturating_add(1);
  } else if st.unknown.len() < MAX_UNKNOWN {
    eprintln!("heatsync socket: no arm for frame type {:?}", ty.chars().take(64).collect::<String>());
    st.unknown.insert(ty.into(), 1);
  }
}

pub(super) fn more(ty: &str, v: &Value, st: &mut State, out: &Out) -> Option<End> {
  let send = |ev: NetEvent| (!out.send(ev)).then_some(End::Quit);
  match ty {
    // someone in a room we are in sent a line with a pick (`username`, `emoteName`, `emoteData`): their app
    // saying which emote that word of their line is. the server relays it only from a signed-in member of the
    // room, with its own moderation flags on it. it is their line's pick (the emote law: a pick draws over the
    // room's emote of the name), and their set is read again at once, so a word of theirs with no pick draws
    // as the picture now and not when the set ages out
    "emote:broadcast" => {
      let login: Box<str> =
        v.get("username").and_then(Value::as_str).filter(|u| ident::relay_key(u))?.to_lowercase().into();
      let name = v.get("emoteName").and_then(Value::as_str).filter(|n| valid_name(n))?;
      let data = v.get("emoteData")?;
      let url = data.get("url").and_then(Value::as_str).filter(|u| allowed(u))?;
      let zero = ["zeroWidth", "zero_width"].iter().any(|k| data.get(k).and_then(Value::as_bool) == Some(true));
      let pick = (!crate::heatsync::content::emote_hidden(data)).then(|| (name.into(), url.into(), zero));
      send(NetEvent::SenderUsed(login, pick))
    }
    // a new archive line for a person whose logs are open (the room is `feed:ulog:<platform>:<login>`)
    "user-log" => {
      let data = v.get("data").filter(|d| d.is_object())?;
      send(NetEvent::UserLog(Box::new(data.clone())))
    }
    "user-log:removed" => {
      let r = crate::model::logs::parse_removal(v.get("data")?)?;
      send(NetEvent::UserLogGone(r))
    }
    // the profile you have open changed (a bare signal, nothing about what): its id, a string or a number
    "profile:updated" => {
      let id = match v.get("userId")? {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
      };
      let ok = (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
      ok.then(|| send(NetEvent::ProfileUpdated(id.into()))).flatten()
    }
    // a mod panel was saved on one of this account's copies (this one's own save included): an open screen of it
    // reads again, quietly
    "mod:panel-changed" => crate::net::pushed::panel(v).and_then(|p| send(NetEvent::ModPanel(p))),
    // one of your small private lists changed elsewhere: only a note on a person has a place here (the card)
    "you:changed" => crate::net::pushed::note_changed(v).and_then(|id| send(NetEvent::NoteChanged(id))),
    // read on purpose and dropped: the answer to our keepalive, and the site's viewer count
    "pong" | "presence:count" => None,
    // the answer to a youtube send made over the socket (`ok`, `error`, the send's `reqId`): this app sends youtube
    // over http, where each answer is its own request's, so a result here is no send of ours and says nothing
    // about the sign-in, the socket or any other platform
    "chat:send_youtube_result" => None,
    // the server refused a frame because this socket is not signed in: the tag it answers is kept for the next
    // sign-in (tags.rs) and the socket starts fresh, which signs in again as it opens. refusals of anything
    // else (a rate limit, a ban) say nothing about the sign-in and are left alone
    "error" if v.get("code").and_then(Value::as_str) == Some("auth_required") => {
      st.socket_authed = false;
      st.tags.refused(tokio::time::Instant::now());
      Some(End::Reconnect)
    }
    // the server holds 50 rooms a socket and turned a join away: it names no room, it answers the join sent last
    "error" if v.get("message").and_then(Value::as_str) == Some("max channels reached") => {
      st.refused_by_server();
      (!super::tell_full(st, out)).then_some(End::Quit)
    }
    // the sign-in is too old: the server closes the socket (4001) right after this frame
    "session_expired" => {
      st.tags.refused(tokio::time::Instant::now());
      None
    }
    _ => {
      unknown(st, ty);
      None
    }
  }
}
