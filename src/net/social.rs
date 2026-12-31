// heatsync's account-bound calls the whispers and feed tabs make. each command is one task; the
// session hands it the current token (None = logged out). answers go back as NetEvents
use crate::i18n::{f, t};
use serde_json::{Value, json};

use super::{NetEvent, ORIGIN, Out};
use crate::model::engage;
use crate::model::feed::View;
use crate::model::logs;
use crate::model::message::Platform;
use crate::model::post::{self, Post};
use crate::model::report::Reason;
use crate::model::unseen::{self, Surface};
use crate::model::whisper::{self, Fail, Via, Whisper, Who};
use crate::ui::theme;

const MAX_BODY: usize = 4 << 20;
// conversations opened when the whispers tab first shows, and messages read from each
const CONVERSATIONS: usize = 8;
const PER_CONVERSATION: usize = 40;

// one page of the feed: the posts of its view and no other (an empty follows list stays empty)
pub struct Page {
  // the view this answers for (the feed ignores an answer for one it has left)
  pub view: View,
  pub page: u32,
  pub posts: Vec<Post>,
  pub more: bool,
}

pub enum Cmd {
  // page 1 = a fresh load; later pages append. signed out, `authors` (the follows kept on this device, by id) are
  // the ones read: none = nobody to read, an empty list
  Feed {
    page: u32,
    authors: Vec<Box<str>>,
    view: View,
  },
  Thread {
    id: Box<str>,
  },
  // the posts the site's admins pinned (ext fetchPinned), read by anyone
  Pinned,
  // your saved posts, newest first: the first page, or the one after `cursor` (handed back unchanged)
  Saved {
    cursor: Option<Box<str>>,
  },
  // signed out: one page of the posts saved on this device, read back by id (id, when saved), newest first;
  // `later` = it is not the first page
  SavedLocal {
    ids: Vec<(Box<str>, i64)>,
    later: bool,
  },
  // the posts saved on this device (oldest first) go to the account, one at a time; answers which are done
  MergeSaved(Vec<Box<str>>),
  // the tags followed on this device (oldest first) go to the account, one at a time; answers which are done
  MergeTags(Vec<Box<str>>),
  // a held post's withheld files (the viewer pressed show)
  Media {
    id: Box<str>,
  },
  Vote {
    id: Box<str>,
  },
  // react to a post with an emote (`on`), or take your reaction back off
  React {
    id: Box<str>,
    emote: u64,
    on: bool,
  },
  // `on` = the state wanted: true bookmarks, false takes it off
  Bookmark {
    id: Box<str>,
    on: bool,
  },
  // which of these (at most 100) posts you bookmarked
  BookmarkCheck {
    ids: Vec<Box<str>>,
  },
  // your own post, new words (the server keeps the ten minute window)
  // `key` = the post was made signed out and this device holds its key: the call goes to the key's own route
  // with no login (model::postkeys)
  Edit {
    id: Box<str>,
    text: String,
    key: Option<Box<str>>,
  },
  Delete {
    id: Box<str>,
    key: Option<Box<str>>,
  },
  // someone else's post, reported for a reason
  Report {
    id: Box<str>,
    reason: Reason,
  },
  // reply_to None = a top-level post
  Post {
    text: String,
    reply_to: Option<Box<str>>,
  },
  // `me` = our twitch id (None: a login without twitch, so dms only)
  WhisperHistory {
    me: Option<u64>,
    epoch: u32,
  },
  // the next older page of each conversation that has one (`pagers` as the last read left them)
  WhisperOlder {
    me: Option<u64>,
    epoch: u32,
    pagers: Vec<whisper::Pager>,
  },
  // `id` is the twitch user id when we already know it, else it is looked up from the login
  WhisperSend {
    key: u64,
    login: Box<str>,
    id: Option<Box<str>>,
    text: String,
  },
  // a heatsync dm. `id` is their heatsync user id when known, else it is looked up from the login
  // on `platform` (the card's lookup)
  DmSend {
    key: u64,
    platform: Platform,
    login: Box<str>,
    id: Option<Box<str>>,
    text: String,
    send: String,
    refs: Box<[crate::model::message::HsEmote]>,
  },
  // take back a dm of yours: `with` is their heatsync id, `id` the dm's (digits)
  DmDelete {
    with: Box<str>,
    id: Box<str>,
  },
  // what happened while this app was closed: the unread count and a plus notice (GET /api/notifications) and
  // what your alerts caught (GET /api/mention-rules/hits)
  Away,
  // which of your dm threads are one-to-one and which are groups
  DmThreads,
  // you are looking at this dm thread: the account marks it read, for every device
  DmMark {
    thread: Box<str>,
  },
  // the user card's facts: who, on which platform, and the channel it was opened from
  Card {
    platform: Platform,
    login: Box<str>,
    channel: Option<Box<str>>,
  },
  // follow (want) or unfollow someone on heatsync; their account is looked up when its id isn't known
  Follow {
    platform: Platform,
    login: Box<str>,
    profile_id: Option<Box<str>>,
    want: bool,
  },
  // the follows kept on this device (id, name) go to the account, one at a time; answers which are done
  MergeFollows(Vec<(Box<str>, Box<str>)>),
  // `/kickfollows`: these kick names are followed (signed in) or their ids found for the device list (signed out).
  // `had` already on the list, `room` more it can hold
  KickFollows {
    names: Vec<Box<str>>,
    had: usize,
    room: usize,
  },
  // which followed channels show their event lines: the checklist's load and saves, the row menu's hide
  FollowEvents(super::followevents::Op),
  // the account's privacy switches: read them, or write one
  Privacy(super::privacy::Op),
  // the said-your-name list: read it, or say it was looked at
  OwnName(super::ownname::Op),
  // every dm and every whisper read
  ReadAll,
  // the account's followed feed tags: list, follow, unfollow
  Tags(super::tags::Op),
  // a thread was opened: one heat click for its post (the id, base36)
  HeatClick {
    id: Box<str>,
  },
  // a public list of the site for the browse screen (the ask's number comes back with the answer)
  Browse {
    id: u32,
    ask: super::browse::Ask,
  },
  // ctrl+k search: the words to ask the site (the ask's number comes back with the answer)
  Omni {
    id: u32,
    q: String,
  },
  // you are typing in this dm thread (its id, digits)
  DmTyping {
    thread: Box<str>,
  },
  // your private note on a heatsync account (empty text clears it)
  PutNote {
    platform: Platform,
    login: Box<str>,
    profile_id: Box<str>,
    text: String,
  },
  // the heatsync names you follow (signed in): which live feed posts are for you
  FollowedUsers,
  // when you last looked at the mentions, whispers and feed tabs, on any client
  SeenGet,
  // you looked at the heatsync notifications in the mentions tab: the account marks them read, for every device
  NotifsRead,
  // your settings as the account holds them
  UiStateGet,
  // the site's flagged-content switches as the account holds them
  ContentGet,
  // "are you 18 or older?" answered yes: the account records it (the site's age-verify route)
  AgeVerify,
  // you looked at one just now (`at`); the server tells your other clients
  SeenBump {
    surface: Surface,
    at: i64,
  },
  // you opened a channel tab just now (`at`, ms): the account keeps it, and your other clients clear its dot
  TabSeen {
    tab: Box<str>,
    at: i64,
  },
  // one page of a person's archived lines (the chat-log viewer)
  Logs(logs::Req),
  // a vod's facts, and five minutes of its chat (net/replay.rs)
  Vod(Box<str>),
  VodChat {
    epoch: u32,
    channel: Box<str>,
    bucket: i64,
    start: i64,
  },
  // the gifs tab's search (empty = the top list); `epoch` names the ask
  Gifs {
    q: Box<str>,
    epoch: u32,
  },
  // your mention rules: read, add, switch, remove (net/mrules.rs)
  MentionRules(super::mrules::Op),
}

pub async fn run(http: reqwest::Client, token: Option<String>, cmd: Cmd, out: Out) {
  match cmd {
    Cmd::Feed { page, authors, view } => feed(&http, token.as_deref(), (page, view), &authors, &out).await,
    Cmd::Pinned => pinned(&http, &out).await,
    Cmd::Saved { cursor } => saved(&http, token.as_deref(), cursor, &out).await,
    Cmd::SavedLocal { ids, later } => super::savedlocal::read(http, ids, later, out).await,
    Cmd::MergeSaved(ids) => {
      if let Some(t) = token {
        super::savedlocal::merge(http, t, ids, out).await;
      }
    }
    Cmd::MergeTags(tags) => super::tags::merge(http, token, tags, out).await,
    Cmd::Thread { id } => thread(&http, token.as_deref(), id, &out).await,
    Cmd::Media { id } => media(&http, token.as_deref(), id, &out).await,
    Cmd::Vote { id } => vote(&http, token.as_deref(), id, &out).await,
    Cmd::React { id, emote, on } => react(&http, token.as_deref(), (id, emote), on, &out).await,
    Cmd::Bookmark { id, on } => bookmark(&http, token.as_deref(), id, on, &out).await,
    Cmd::BookmarkCheck { ids } => bookmark_check(&http, token.as_deref(), ids, &out).await,
    Cmd::Edit { id, text, key } => edit(&http, token.as_deref(), id, text, key, &out).await,
    Cmd::Delete { id, key } => delete(&http, token.as_deref(), id, key, &out).await,
    Cmd::Report { id, reason } => report(&http, token.as_deref(), &id, reason, &out).await,
    Cmd::Post { text, reply_to } => publish(&http, token.as_deref(), text, reply_to, &out).await,
    Cmd::WhisperHistory { me, epoch } => {
      if let Some(t) = token {
        history(&http, &t, me, epoch, &out).await;
      }
    }
    Cmd::WhisperOlder { me, epoch, pagers } => {
      if let Some(t) = token {
        older(&http, &t, me, epoch, pagers, &out).await;
      }
    }
    Cmd::UiStateGet => {
      if let Some(t) = token {
        ui_state_get(&http, &t, &out).await;
      }
    }
    Cmd::ContentGet => {
      if let Some(t) = token {
        content_get(&http, &t, &out).await;
      }
    }
    Cmd::AgeVerify => super::age::verify(&http, token.as_deref(), &out).await,
    Cmd::NotifsRead => {
      if let Some(t) = token {
        let body = json!({ "type": "all" }).to_string();
        let (status, _) = call(authed(&http, &t, "/api/notifications/mark-read", body)).await;
        // still unread on the account then, and the next look says so
        if status != 200 {
          eprintln!("notifications/mark-read: heatsync said {status}");
        }
      }
    }
    Cmd::FollowedUsers => {
      if let Some(t) = token {
        followed_users(&http, &t, &out).await;
      }
    }
    Cmd::SeenGet => {
      if let Some(t) = token {
        seen_get(&http, &t, &out).await;
      }
    }
    Cmd::SeenBump { surface, at } => {
      if let Some(t) = token {
        let body = json!({ "surface": surface.key(), "at": at }).to_string();
        call(authed(&http, &t, "/api/user/seen-state", body)).await;
      }
    }
    Cmd::TabSeen { tab, at } => {
      if let Some(t) = token {
        let body = json!({ "tab": &*tab, "at": at }).to_string();
        call(authed(&http, &t, "/api/user/tab-seen", body)).await;
      }
    }
    Cmd::MentionRules(op) => super::mrules::run(http, token, op, out).await,
    Cmd::FollowEvents(op) => super::followevents::run(http, token, op, out).await,
    Cmd::Privacy(op) => super::privacy::run(http, token, op, out).await,
    Cmd::OwnName(op) => super::ownname::run(http, token, op, out).await,
    Cmd::ReadAll => super::readall::run(http, token, out).await,
    Cmd::Tags(op) => super::tags::run(http, token, op, out).await,
    Cmd::HeatClick { id } => super::heatclick::run(http, token, id).await,
    Cmd::Browse { id, ask } => super::browse::run(http, id, ask, out).await,
    Cmd::Omni { id, q } => super::omni::run(http, id, q, out).await,
    Cmd::DmTyping { thread } => {
      if let Some(t) = token {
        super::dmthreads::typing(&http, &t, &thread).await;
      }
    }
    Cmd::Logs(req) => archive(&http, req, &out).await,
    Cmd::Vod(id) => super::replay::vod(&http, id, &out).await,
    Cmd::VodChat { epoch, channel, bucket, start } => {
      super::replay::bucket(&http, (epoch, bucket, start), &channel, &out).await
    }
    Cmd::Gifs { q, epoch } => gifs(&http, q, epoch, &out).await,
    Cmd::Away => {
      if let Some(t) = token {
        away(&http, &t, &out).await;
      }
    }
    Cmd::DmThreads => super::dmthreads::run(http, token, out).await,
    Cmd::DmMark { thread } => {
      if let Some(t) = token {
        super::dmthreads::mark_read(&http, &t, &thread).await;
      }
    }
    Cmd::Card { platform, login, channel } => card(&http, token.as_deref(), platform, login, channel, &out).await,
    Cmd::Follow { platform, login, profile_id, want } => match token {
      Some(t) => {
        let res = follow(&http, &t, platform, &login, profile_id, want).await;
        void(out.send(NetEvent::Followed { platform, login, want, res }))
      }
      // signed out the follow is kept on this device: only the person's id is asked for
      None => {
        let id = match profile_id {
          Some(id) => Ok(id),
          None => {
            profile_of(&http, None, platform, &login).await.and_then(|i| i.profile_id.ok_or(FollowFail::NotOnHeatsync))
          }
        };
        void(out.send(NetEvent::FollowId { platform, login, id }))
      }
    },
    Cmd::KickFollows { names, had, room } => super::kickfollows::run(http, token, names, had, room, out).await,
    Cmd::MergeFollows(list) => {
      if let Some(t) = token {
        merge_follows(&http, &t, list, &out).await;
      }
    }
    Cmd::PutNote { platform, login, profile_id, text } => {
      let ok = match token {
        Some(t) => {
          let body = json!({ "note": &text }).to_string();
          let url = format!("{ORIGIN}/api/user-notes/{}", crate::util::path_seg(&profile_id));
          let req = http.put(url).bearer_auth(t).header("content-type", "application/json").body(body);
          call(req).await.0 == 200
        }
        None => false,
      };
      void(out.send(NetEvent::NoteSaved { platform, login, text, ok }))
    }
    Cmd::DmSend { key, platform, login, id, text, send, refs } => {
      let res = match token {
        Some(t) => send_dm(&http, &t, platform, &login, id, Line { text: &text, send: &send, refs: &refs }).await,
        None => Err(Fail::Auth),
      };
      // heatsync's id for it first, so the row can be taken back as soon as it shows as sent
      let res = res.map(|(who, stored)| {
        if let Some(id) = stored {
          out.send(NetEvent::DmStored { key, id });
        }
        who
      });
      out.send(NetEvent::WhisperSent { key, res });
    }
    Cmd::DmDelete { with, id } => super::dmdel::run(http, token, with, id, out).await,
    Cmd::WhisperSend { key, login, id, text } => {
      let res = match token {
        Some(t) => send(&http, &t, &login, id, &text).await,
        None => Err(Fail::Auth),
      };
      out.send(NetEvent::WhisperSent { key, res });
    }
  }
}

// status + json body, the body capped. a network failure is status 0
pub(super) async fn call(req: reqwest::RequestBuilder) -> (u16, Value) {
  call_capped(req, MAX_BODY).await
}

// for the one answer that runs long (a channel's whole blocked terms list)
pub(super) async fn call_capped(req: reqwest::RequestBuilder, cap: usize) -> (u16, Value) {
  let Ok(mut r) = req.send().await else { return (0, Value::Null) };
  let status = r.status().as_u16();
  if r.content_length().is_some_and(|n| n > cap as u64) {
    return (status, Value::Null);
  }
  let mut buf = Vec::new();
  while let Ok(Some(c)) = r.chunk().await {
    if buf.len() + c.len() > cap {
      return (status, Value::Null);
    }
    buf.extend_from_slice(&c);
  }
  let body = serde_json::from_slice(&buf).unwrap_or(Value::Null);
  if login_may_be_dead(status, &body) {
    super::http::lapsed(status);
  }
  (status, body)
}

// a 401 that says our login may be dead: not a twitch relink (the login is fine, the twitch grant is not) and
// not `login_required` (no token was sent, so there is no login to check)
fn login_may_be_dead(status: u16, v: &Value) -> bool {
  let err = v.get("error").and_then(Value::as_str).unwrap_or("");
  status == 401
    && v.get("relink_required").and_then(Value::as_bool) != Some(true)
    && err != "relink_required"
    && err != "login_required"
}

fn get(http: &reqwest::Client, token: &str, path: &str) -> reqwest::RequestBuilder {
  http.get(format!("{ORIGIN}{path}")).bearer_auth(token)
}

// a read that works logged out too (the feed and threads are public)
fn read(http: &reqwest::Client, token: Option<&str>, path: &str) -> reqwest::RequestBuilder {
  let r = http.get(format!("{ORIGIN}{path}"));
  match token {
    Some(t) => r.bearer_auth(t),
    None => r,
  }
}

fn posts_of(v: Option<&Value>, ops_only: bool, drop_anon: bool) -> Vec<Post> {
  let rows = v.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  rows
    .iter()
    .take(MAX_ROWS)
    .filter_map(post::parse)
    .filter(|p| (!ops_only || p.is_op) && !(drop_anon && p.anon))
    .collect()
}

const PER_PAGE: usize = 30;
// the hot view's one page (the site asks for 50)
const HOT_ROWS: usize = 50;
const MAX_ROWS: usize = 150;

// the route a feed view reads
pub(crate) fn feed_path(view: View, page: u32, signed_in: bool, authors: &[Box<str>]) -> String {
  match view {
    View::Following => match signed_in {
      // a signed-out reader's follows live on the device: their ids are the read (the same ids /api/follow takes)
      false if !authors.is_empty() => {
        let ids: Vec<&str> = authors.iter().take(crate::model::localfollow::CAP).map(|a| &**a).collect();
        format!("/api/messages?sort=time&limit={PER_PAGE}&page={page}&authors={}", ids.join(","))
      }
      _ => format!("/api/messages?sort=time&limit={PER_PAGE}&page={page}&following=true"),
    },
    View::New => format!("/api/messages?sort=time&limit={PER_PAGE}&page={page}"),
    View::Hot => format!("/api/messages/hot?limit={HOT_ROWS}&hours=720"),
  }
}

// ext fetchFeed: the follows timeline. the site's other two feed views are read the way the site reads them: new =
// every post by time (`/api/messages?sort=time`, paged), hot = `/api/messages/hot?limit=50&hours=720` (ranked by
// heat, one page). both are public. a view only ever lists its own posts: an empty follows list is not filled
// from hot
async fn feed(http: &reqwest::Client, token: Option<&str>, at: (u32, View), authors: &[Box<str>], out: &Out) {
  let ev = feed_read(|path| async move { call(read(http, token, &path)).await }, at, token.is_some(), authors).await;
  void(out.send(ev))
}

// one feed read as the event it becomes. `fetch` answers a path with (status, body); the one read is the only one
async fn feed_read<F, Fut>(fetch: F, (page, view): (u32, View), signed_in: bool, authors: &[Box<str>]) -> NetEvent
where
  F: Fn(String) -> Fut,
  Fut: std::future::Future<Output = (u16, Value)>,
{
  // signed out with no follows kept on this device there is nobody to read: nothing is asked
  if view == View::Following && !signed_in && authors.is_empty() {
    return NetEvent::Feed(Page { view, page, posts: Vec::new(), more: false });
  }
  let (status, v) = fetch(feed_path(view, page, signed_in, authors)).await;
  if status != 200 {
    return NetEvent::FeedFailed { status, view };
  }
  let posts = posts_of(v.get("messages"), true, view == View::Following);
  let more =
    view != View::Hot && v.pointer("/pagination/hasMore").and_then(Value::as_bool).unwrap_or(posts.len() >= PER_PAGE);
  NetEvent::Feed(Page { view, page, posts, more })
}

// `GET /api/messages/pinned` -> `{messages}` (or a bare list): newest pin first, replies and all
// public: no login is sent
async fn pinned(http: &reqwest::Client, out: &Out) {
  let (status, v) = call(read(http, None, "/api/messages/pinned")).await;
  let res = if status == 200 {
    Ok(posts_of(if v.is_array() { Some(&v) } else { v.get("messages") }, false, false))
  } else {
    Err(status)
  };
  void(out.send(NetEvent::Pinned(res)))
}

// `GET /api/bookmarks?limit=50[&cursor=]`: a page of the posts you saved (the cursor goes back as it came)
async fn saved(http: &reqwest::Client, token: Option<&str>, cursor: Option<Box<str>>, out: &Out) {
  let later = cursor.is_some();
  let Some(t) = token else { return void(out.send(NetEvent::Saved(later, Err(401)))) };
  let mut path = format!("/api/bookmarks?limit={}", crate::model::saved::PAGE);
  if let Some(c) = &cursor {
    path.push_str("&cursor=");
    path.push_str(&crate::util::path_seg(c));
  }
  let (status, v) = call(get(http, t, &path)).await;
  let res = match crate::model::saved::parse(&v) {
    Some(p) if status == 200 => Ok(p),
    _ => Err(if status == 200 { 500 } else { status }),
  };
  void(out.send(NetEvent::Saved(later, res)))
}

fn void(_: bool) {}

// `GET /api/user/following` → `{following: [{username}]}`: a failed ask keeps the list we have (stale beats
// empty, like the ext)
async fn followed_users(http: &reqwest::Client, token: &str, out: &Out) {
  let (status, v) = call(get(http, token, "/api/user/following")).await;
  if status != 200 {
    return;
  }
  let names: Vec<Box<str>> = v
    .get("following")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(|f| f.get("username").and_then(Value::as_str))
    .filter(|n| (1..=64).contains(&n.len()))
    .map(|n| n.to_ascii_lowercase().into())
    .collect();
  void(out.send(NetEvent::FollowedUsers(names)));
}

// the archive is public (no login): a page of one person's lines, or the status that said why not
async fn archive(http: &reqwest::Client, req: logs::Req, out: &Out) {
  let r = http.get(format!("{ORIGIN}{}", req.path())).timeout(std::time::Duration::from_secs(12));
  let (status, v) = call(r).await;
  let res = if status == 200 { Ok(logs::parse_page(&v, &req.who)) } else { Err(status) };
  void(out.send(NetEvent::Logs { epoch: req.epoch, res }))
}

// the gif corpus is public (no login, no cookies): one page, the status that said why not
async fn gifs(http: &reqwest::Client, q: Box<str>, epoch: u32, out: &Out) {
  let r = http.get(format!("{ORIGIN}{}", crate::model::gifs::path(&q))).timeout(std::time::Duration::from_secs(10));
  let (status, v) = call(r).await;
  let res = if status == 200 {
    Ok(crate::model::gifs::parse(&v))
  } else {
    Err(crate::model::gifs::Fail::of(status, &v, crate::util::time::now_ms()))
  };
  void(out.send(NetEvent::Gifs { epoch, q, res }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowFail {
  Auth,
  // no heatsync account behind the name
  NotOnHeatsync,
  // already as asked (true = already following)
  Already(bool),
  Limited,
  Other,
}

// ext pcToggleFollow: POST (follow) / DELETE (unfollow) /api/follow/:id, the id from the card when not known
pub(super) async fn follow(
  http: &reqwest::Client,
  token: &str,
  platform: Platform,
  login: &str,
  profile_id: Option<Box<str>>,
  want: bool,
) -> Result<(), FollowFail> {
  let id = match profile_id {
    Some(id) => id,
    None => {
      let info = profile_of(http, Some(token), platform, login).await?;
      if info.follow == Some(want) {
        return Err(FollowFail::Already(want));
      }
      info.profile_id.ok_or(FollowFail::NotOnHeatsync)?
    }
  };
  let url = follow_url(&id, login, want);
  let req = if want { http.post(url) } else { http.delete(url) };
  let (status, v) = call(req.bearer_auth(token)).await;
  let words = v.get("error").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
  match status {
    200..=299 => Ok(()),
    _ if words.contains("already following") => Err(FollowFail::Already(true)),
    _ if words.contains("not following") => Err(FollowFail::Already(false)),
    401 => Err(FollowFail::Auth),
    404 => Err(FollowFail::NotOnHeatsync),
    429 => Err(FollowFail::Limited),
    _ => Err(FollowFail::Other),
  }
}

// who a name is on heatsync (POST /api/card: works signed out; a login adds how you relate)
pub(super) async fn profile_of(
  http: &reqwest::Client,
  token: Option<&str>,
  platform: Platform,
  login: &str,
) -> Result<crate::model::card::Info, FollowFail> {
  let body = json!({ "platform": platform.name(), "login": login }).to_string();
  let mut req = http.post(format!("{ORIGIN}/api/card")).header("content-type", "application/json").body(body);
  if let Some(t) = token {
    req = req.bearer_auth(t);
  }
  let (status, v) = call(req).await;
  if status != 200 {
    return Err(if status == 429 { FollowFail::Limited } else { FollowFail::Other });
  }
  Ok(crate::model::card::parse(&v, crate::util::time::now_ms()))
}

// the follows kept on this device, moved to the account one at a time (the ext's lfMerge). 200/409 are done, and
// 400/404 can never work (they leave the list too); 429 or 401 ends the run, anything else keeps the entry for
// the next login. the answer is the ids that left the list
async fn merge_follows(http: &reqwest::Client, token: &str, list: Vec<(Box<str>, Box<str>)>, out: &Out) {
  let mut done: Vec<Box<str>> = Vec::new();
  for (id, name) in list.into_iter().take(crate::model::localfollow::CAP) {
    let (status, _) = call(http.post(follow_url(&id, &name, true)).bearer_auth(token)).await;
    match status {
      429 | 401 => break,
      200..=299 | 400 | 404 | 409 => done.push(id),
      _ => {}
    }
  }
  void(out.send(NetEvent::FollowsMerged(done)))
}

// a kick id alone can't be turned into a profile: a follow of one carries the name (the server checks the pair)
fn follow_url(id: &str, login: &str, want: bool) -> String {
  let hint = if want && id.starts_with("kick_") {
    format!("?kickUsername={}", crate::util::path_seg(login))
  } else {
    String::new()
  };
  format!("{ORIGIN}/api/follow/{}{hint}", crate::util::path_seg(id))
}

// POST /api/card: profile, followage, archive counts in one trip (works logged out; a login adds how you relate)
async fn card(
  http: &reqwest::Client,
  token: Option<&str>,
  platform: Platform,
  login: Box<str>,
  channel: Option<Box<str>>,
  out: &Out,
) {
  let who = platform.name();
  let mut body = json!({ "platform": who, "login": &*login });
  if let Some(c) = channel.filter(|_| platform == Platform::Twitch) {
    body["channel"] = json!(&*c);
  }
  let mut req =
    http.post(format!("{ORIGIN}/api/card")).header("content-type", "application/json").body(body.to_string());
  if let Some(t) = token {
    req = req.bearer_auth(t);
  }
  let (status, v) = call(req).await;
  let mut res =
    if status == 200 { Ok(crate::model::card::parse(&v, crate::util::time::now_ms())) } else { Err(status) };
  // a linked twitch account keeps its twitch color (ext hsResolveUserColor step 1), and anyone on
  // twitch without a heatsync picture gets twitch's. one anonymous read, 3s at most; a miss leaves
  // the heatsync color and no picture. the answer is cached with the card
  if let Ok(info) = &mut res
    && platform == Platform::Twitch
    && (info.twitch_name.is_some() || info.avatar.is_none())
  {
    let name = info.twitch_name.clone().unwrap_or_else(|| login.clone());
    let (c, pic) = twitch_user(http, &name, out).await;
    if info.twitch_name.is_some() && c.is_some() {
      info.color = c;
    }
    info.avatar = info.avatar.take().or(pic);
  }
  void(out.send(NetEvent::Card { platform, login, res }))
}

// twitch's own chat color and picture for a login: the public web gql, no auth (ext hsResolveUserColor)
// no equivalent on heatsync's server: with the gql shut the card keeps heatsync's color and picture (or none)
async fn twitch_user(http: &reqwest::Client, login: &str, out: &Out) -> (Option<u32>, Option<Box<str>>) {
  let body = json!({
    "query": "query($login:String!){user(login:$login){chatColor profileImageURL(width:70)}}",
    "variables": { "login": login },
  });
  let asked = crate::badges::gql::ask(http, body.to_string(), std::time::Duration::from_secs(3), 256 << 10, out);
  let Ok(v) = asked.await else { return (None, None) };
  (crate::model::card::chat_color(&v), crate::model::card::twitch_avatar(&v))
}

// replies per request after a thread's first page, and where a thread stops being read: 20 requests.
// a page stays well under the body cap (the route allows 1000 a page, which could pass it)
const THREAD_PAGE: usize = 500;
const THREAD_MAX: usize = 10_000;

// the OP and its replies, replies oldest first (the server pages newest first, 100 a page by default).
// follows the route's hasMore to the end; a page that fails fails the load, never a thread with a hole
async fn thread(http: &reqwest::Client, token: Option<&str>, id: Box<str>, out: &Out) {
  let (status, v) = call(read(http, token, &format!("/api/thread/{id}"))).await;
  let Some(op) = (status == 200).then(|| v.get("original").and_then(post::parse)).flatten() else {
    return void(out.send(NetEvent::Thread { id, res: Err(status) }));
  };
  let mut replies = Vec::new();
  merge_replies(&mut replies, v.get("replies"));
  let mut more = v.get("hasMore").and_then(Value::as_bool) == Some(true);
  let mut offset = v.get("limit").and_then(Value::as_u64).map_or(replies.len(), |n| n as usize);
  while more && offset > 0 && offset < THREAD_MAX {
    let path = format!("/api/thread/{id}?offset={offset}&limit={THREAD_PAGE}");
    let (st, page) = call(read(http, token, &path)).await;
    let Some(rows) = (st == 200).then(|| page.get("replies")).flatten() else {
      return void(out.send(NetEvent::Thread { id, res: Err(if st == 200 { 0 } else { st }) }));
    };
    let before = replies.len();
    merge_replies(&mut replies, Some(rows));
    more = page.get("hasMore").and_then(Value::as_bool) == Some(true) && replies.len() > before;
    offset += THREAD_PAGE;
  }
  replies.reverse();
  void(out.send(NetEvent::Thread { id, res: Ok((op, replies)) }))
}

// a page of replies onto the ones read so far. new replies shift the pages while they are read, so a
// row can come twice: kept once
fn merge_replies(into: &mut Vec<Post>, page: Option<&Value>) {
  let rows = page.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  let mut seen: std::collections::HashSet<Box<str>> = into.iter().map(|p| p.id.clone()).collect();
  for p in rows.iter().take(THREAD_PAGE * 2).filter_map(post::parse) {
    if seen.insert(p.id.clone()) {
      into.push(p);
    }
  }
}

// logged out reads as not cleared: either way the answer is to log in as an adult
async fn media(http: &reqwest::Client, token: Option<&str>, id: Box<str>, out: &Out) {
  let (status, v) = call(read(http, token, &format!("/api/messages/{}/media", crate::util::path_seg(&id)))).await;
  // 403 says why: not logged in (log in), or this account isn't cleared for it (451 here: no button helps)
  let res = match status {
    200 => Ok(post::media_of(&v)),
    401 => Err(403),
    403 if v.get("code").and_then(Value::as_str) == Some("not_available") => Err(451),
    s => Err(s),
  };
  void(out.send(NetEvent::Media { id, res }))
}

fn authed(http: &reqwest::Client, token: &str, path: &str, body: String) -> reqwest::RequestBuilder {
  http.post(format!("{ORIGIN}{path}")).bearer_auth(token).header("content-type", "application/json").body(body)
}

async fn ui_state_get(http: &reqwest::Client, token: &str, out: &Out) {
  let (status, v) = call(get(http, token, "/api/user/ui-state")).await;
  if status != 200 {
    return;
  }
  let (state, _) = crate::model::sync::pluck(v.get("state").unwrap_or(&Value::Null));
  if !state.is_empty() {
    void(out.send(NetEvent::UiState(state)));
  }
}

async fn content_get(http: &reqwest::Client, token: &str, out: &Out) {
  let (status, v) = call(get(http, token, "/api/user/settings")).await;
  // the account's word on age, told first so the switches below land with it
  super::age::told(status == 200, &v, out);
  let prefs = crate::net::pushed::content_prefs(&v);
  if status == 200 && !prefs.is_empty() {
    void(out.send(NetEvent::ContentPrefs(prefs)));
  }
}

async fn seen_get(http: &reqwest::Client, token: &str, out: &Out) {
  let (status, v) = call(get(http, token, "/api/user/seen-state")).await;
  if status != 200 {
    return;
  }
  for surface in unseen::ALL {
    if let Some(at) = unseen::at(v.get(surface.key())) {
      void(out.send(NetEvent::Seen { surface, at }));
    }
  }
  // each channel tab's read time (at most the server's 500)
  if let Some(tabs) = v.get("tabs").and_then(Value::as_object) {
    for (tab, at) in tabs.iter().take(500) {
      if let Some((tab, at)) = super::pushed::tab_seen(tab, at) {
        void(out.send(NetEvent::TabSeen(tab, at)));
      }
    }
  }
}

// toggles your upvote. ok = (voted now, heat if the server said)
async fn vote(http: &reqwest::Client, token: Option<&str>, id: Box<str>, out: &Out) {
  let Some(t) = token else { return void(out.send(NetEvent::Voted { id, res: Err(401) })) };
  let (status, v) =
    call(authed(http, t, &format!("/api/messages/{id}/vote"), json!({ "vote_type": 1 }).to_string())).await;
  let res = if status == 200 && v.get("success").and_then(Value::as_bool) == Some(true) {
    let heat = v.get("heat").and_then(Value::as_f64).filter(|h| h.is_finite() && *h >= 0.0).map(|h| h.min(1e9) as u32);
    Ok((v.get("user_vote").and_then(Value::as_i64) == Some(1), heat))
  } else {
    Err(status)
  };
  void(out.send(NetEvent::Voted { id, res }))
}

// POST /api/messages/:id/react {emote_id} adds your reaction (`added:false` = you already had it), DELETE
// .../react/:emote_id takes it off (ext feedReactionToggle). ok = whether the server added it. taking back one
// that is not there (404) is as good as done
async fn react(http: &reqwest::Client, token: Option<&str>, (id, emote): (Box<str>, u64), on: bool, out: &Out) {
  let Some(t) = token else { return void(out.send(NetEvent::Reacted { id, emote, on, res: Err(401) })) };
  let base = format!("/api/messages/{}/react", crate::util::path_seg(&id));
  let (status, v) = if on {
    call(authed(http, t, &base, json!({ "emote_id": emote }).to_string())).await
  } else {
    call(http.delete(format!("{ORIGIN}{base}/{emote}")).bearer_auth(t)).await
  };
  let res = if (200..300).contains(&status) {
    Ok(v.get("added").and_then(Value::as_bool).unwrap_or(true))
  } else if !on && status == 404 {
    Ok(true)
  } else {
    Err(status)
  };
  void(out.send(NetEvent::Reacted { id, emote, on, res }))
}

// POST adds a bookmark, DELETE takes it off (ext feedBookmarkToggle); 2xx = settled
async fn bookmark(http: &reqwest::Client, token: Option<&str>, id: Box<str>, on: bool, out: &Out) {
  let Some(t) = token else { return void(out.send(NetEvent::Bookmarked { id, on, res: Err(401) })) };
  let url = format!("{ORIGIN}/api/bookmarks/{}", crate::util::path_seg(&id));
  let req = if on { http.post(url) } else { http.delete(url) }.bearer_auth(t);
  let (status, _) = call(req).await;
  let res = if (200..300).contains(&status) { Ok(()) } else { Err(status) };
  void(out.send(NetEvent::Bookmarked { id, on, res }))
}

async fn bookmark_check(http: &reqwest::Client, token: Option<&str>, ids: Vec<Box<str>>, out: &Out) {
  let Some(t) = token.filter(|_| !ids.is_empty()) else { return };
  let ids: Vec<Box<str>> = ids.into_iter().take(engage::CHECK_CHUNK).collect();
  let (status, v) = call(authed(http, t, "/api/bookmarks/check", json!({ "message_ids": &ids }).to_string())).await;
  let res = if status == 200 { engage::parse_checked(&v, &ids).ok_or(500) } else { Err(status) };
  void(out.send(NetEvent::Marks { ids, res }))
}

// your own post's route: with the device's key (a post made signed out) it is /api/anon-posts/:id and no login, else
// /api/messages/:id with it. None = neither (signed out and no key)
fn own_post(
  http: &reqwest::Client,
  method: reqwest::Method,
  token: Option<&str>,
  id: &str,
  key: Option<&str>,
) -> Option<reqwest::RequestBuilder> {
  let id = crate::util::path_seg(id);
  match (key, token) {
    (Some(k), _) => {
      Some(http.request(method, format!("{ORIGIN}/api/anon-posts/{id}")).header(crate::model::postkeys::HEADER, k))
    }
    (None, Some(t)) => Some(http.request(method, format!("{ORIGIN}/api/messages/{id}")).bearer_auth(t)),
    (None, None) => None,
  }
}

// PATCH /api/messages/:id { content }: the saved words come back
async fn edit(
  http: &reqwest::Client,
  token: Option<&str>,
  id: Box<str>,
  text: String,
  key: Option<Box<str>>,
  out: &Out,
) {
  let Some(req) = own_post(http, reqwest::Method::PATCH, token, &id, key.as_deref()) else {
    return void(out.send(NetEvent::Edited { id, res: Err(401) }));
  };
  let (status, v) =
    call(req.header("content-type", "application/json").body(json!({ "content": text }).to_string())).await;
  let res = match engage::parse_edit(&v) {
    Some(saved) if (200..300).contains(&status) => Ok(saved),
    _ => Err(if (200..300).contains(&status) { 500 } else { status }),
  };
  void(out.send(NetEvent::Edited { id, res }))
}

// DELETE /api/messages/:id: a soft delete. already gone (410) is as good as done
async fn delete(http: &reqwest::Client, token: Option<&str>, id: Box<str>, key: Option<Box<str>>, out: &Out) {
  let Some(req) = own_post(http, reqwest::Method::DELETE, token, &id, key.as_deref()) else {
    return void(out.send(NetEvent::Deleted { id, res: Err(401) }));
  };
  let (status, _) = call(req).await;
  let res = if (200..300).contains(&status) || status == 410 { Ok(()) } else { Err(status) };
  void(out.send(NetEvent::Deleted { id, res }))
}

// POST /api/report: 2xx = taken (an already-reported post answers 2xx too). only the status goes back, never the
// server's words. the request itself is net/social/reportreq.rs
mod reportreq;
async fn report(http: &reqwest::Client, token: Option<&str>, id: &str, reason: Reason, out: &Out) {
  let (status, _) = call(reportreq::build(http, token, id, reason)).await;
  void(out.send(NetEvent::Reported { res: if (200..300).contains(&status) { Ok(()) } else { Err(status) } }))
}

// the status a refused post is told to the app by. the site answers a reply to a locked thread with a 403 whose code is
// thread_locked (server lib/thread-lock.ts); the app has no other use for a 403 body, so that one answer is 423 (locked)
pub(crate) const LOCKED: u16 = 423;
fn post_refusal(status: u16, body: &Value) -> u16 {
  let locked = body.get("code").or_else(|| body.get("error_code")).and_then(Value::as_str) == Some("thread_locked");
  if status == 403 && locked { LOCKED } else { status }
}

async fn publish(http: &reqwest::Client, token: Option<&str>, text: String, reply_to: Option<Box<str>>, out: &Out) {
  let mut body = json!({ "content": text });
  if let Some(r) = &reply_to {
    body["reply_to"] = json!(r);
  }
  // signed out it is the site's anonymous post: the same call with no login
  let mut req =
    http.post(format!("{ORIGIN}/api/messages")).header("content-type", "application/json").body(body.to_string());
  if let Some(t) = token {
    req = req.bearer_auth(t);
  }
  let (status, v) = call(req).await;
  let res = match v.get("message").and_then(post::parse) {
    Some(p) if (200..300).contains(&status) => Ok(p),
    _ => Err(if (200..300).contains(&status) { 500 } else { post_refusal(status, &v) }),
  };
  // signed out the site hands back the key to the post: kept on this device, it is how the post is edited or deleted
  let key = crate::model::postkeys::from_answer(&v).map(|(_, k)| k);
  void(out.send(NetEvent::Posted { res, key }))
}

async fn history(http: &reqwest::Client, token: &str, me: Option<u64>, epoch: u32, out: &Out) {
  let (mut all, mut pagers) = match me {
    Some(me) => twitch_history(http, token, me, out).await,
    None => Default::default(),
  };
  let (dms, dm_pagers) = dm_history(http, token, out).await;
  all.extend(dms);
  pagers.extend(dm_pagers);
  all.sort_by_key(|w| w.ts);
  out.send(NetEvent::WhisperPagers { epoch, pagers });
  out.send(NetEvent::Whispers { items: all, live: false, epoch: Some(epoch) });
}

// the time away: both reads are asked together, and each says nothing when it did not answer
async fn away(http: &reqwest::Client, token: &str, out: &Out) {
  let (n, h) = tokio::join!(
    call(get(http, token, "/api/notifications")),
    call(get(http, token, "/api/mention-rules/hits?limit=25")),
  );
  let items = if n.0 == 200 { crate::model::inbox::away(&n.1, crate::util::time::now_ms()) } else { Vec::new() };
  let hits = if h.0 == 200 { crate::model::mrules::away_hits(&h.1) } else { Vec::new() };
  if !items.is_empty() || !hits.is_empty() {
    out.send(NetEvent::Away { items, hits });
  }
}

// the next older page of every conversation that has one. a conversation whose read fails keeps its cursor
// (asked again at the next look); one with no cursor is done
async fn older(
  http: &reqwest::Client,
  token: &str,
  me: Option<u64>,
  epoch: u32,
  pagers: Vec<whisper::Pager>,
  out: &Out,
) {
  let mut all = Vec::new();
  let mut next = Vec::with_capacity(pagers.len());
  for p in pagers.into_iter().take(CONVERSATIONS * 2) {
    let Some(cursor) = p.cursor.clone() else {
      next.push(p);
      continue;
    };
    let page = match p.who.via {
      Via::Twitch => convo_page(http, token, &p.who, me, Some(&cursor)).await,
      Via::Heatsync => match crate::model::dmplace::split_cursor(&cursor) {
        Some((thread, below)) => thread_read(http, token, &p.who, thread, Some(below)).await,
        None => None,
      },
    };
    match page {
      Some((items, cursor)) => {
        all.extend(items);
        next.push(whisper::Pager { who: p.who, cursor });
      }
      None => next.push(p),
    }
  }
  out.send(NetEvent::WhisperPagers { epoch, pagers: next });
  out.send(NetEvent::Whispers { items: all, live: false, epoch: Some(epoch) });
}

// one read of a conversation: its newest page, or the page below `cursor`. None = no answer
async fn convo_page(
  http: &reqwest::Client,
  token: &str,
  who: &Who,
  me: Option<u64>,
  cursor: Option<&str>,
) -> Option<(Vec<Whisper>, Option<Box<str>>)> {
  // a heatsync conversation is read by `thread_page`, which marks nothing read
  if who.via != Via::Twitch {
    return None;
  }
  let base = format!("/api/whispers/{}", who.id);
  let mut url = format!("{base}?limit={PER_CONVERSATION}");
  if let Some(c) = cursor {
    url.push_str(&format!("&cursor={}", crate::util::path_seg(c)));
  }
  let (status, thread) = call(get(http, token, &url)).await;
  if status != 200 {
    return None;
  }
  let rows = thread.get("messages").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  let rows = rows.iter().take(PER_CONVERSATION);
  let me = me?;
  let items = rows.filter_map(|m| whisper::parse(m, me, Some(who))).collect();
  Some((items, whisper::cursor_of(&thread)))
}

// one read of a heatsync conversation through its thread: the newest page, or the one below the message the
// cursor (`<thread>.<id>`) names. the thread route reads nothing as read; `GET /api/dm/:id` marks the whole
// conversation read on the account, so the app never calls it
async fn thread_read(
  http: &reqwest::Client,
  token: &str,
  who: &Who,
  thread: &str,
  below: Option<&str>,
) -> Option<(Vec<Whisper>, Option<Box<str>>)> {
  let mut url = format!("/api/dm/threads/{}/messages?limit={PER_CONVERSATION}", crate::util::path_seg(thread));
  if let Some(id) = below {
    url.push_str(&format!("&before_id={}", crate::util::path_seg(id)));
  }
  let (status, v) = call(get(http, token, &url)).await;
  (status == 200).then(|| crate::model::dmplace::thread_page(&v, thread, who, PER_CONVERSATION))
}

async fn twitch_history(
  http: &reqwest::Client,
  token: &str,
  me: u64,
  out: &Out,
) -> (Vec<Whisper>, Vec<whisper::Pager>) {
  let (status, list) = call(get(http, token, "/api/whispers")).await;
  if status != 200 {
    out.status(f("net1.social.whispers_failed", &[("why", &fail_text(&classify(status, &list)))]));
    return Default::default();
  }
  let (mut all, mut pagers) = (Vec::new(), Vec::new());
  let convos = list.get("conversations").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  for c in convos.iter().take(CONVERSATIONS) {
    let Some(id) =
      c.get("other_twitch_id").and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())))
    else {
      continue;
    };
    if id.is_empty() || id.len() > 20 || !id.bytes().all(|b| b.is_ascii_digit()) {
      continue;
    }
    let login: Box<str> = c
      .get("other_twitch_login")
      .and_then(Value::as_str)
      .unwrap_or("")
      .to_lowercase()
      .chars()
      .take(25)
      .collect::<String>()
      .into();
    let name: Box<str> = c
      .get("other_twitch_display")
      .and_then(Value::as_str)
      .filter(|s| !s.is_empty())
      .unwrap_or(&login)
      .chars()
      .take(100)
      .collect::<String>()
      .into();
    let color = c
      .get("other_color")
      .and_then(Value::as_str)
      .and_then(crate::model::color::parse_hex)
      .map_or(theme::fg(), crate::model::color::readable);
    let who = Who { via: Via::Twitch, id: id.clone().into(), login, name, color };
    let Some((items, cursor)) = convo_page(http, token, &who, Some(me), None).await else { continue };
    all.extend(items);
    pagers.push(whisper::Pager { who, cursor });
  }
  (all, pagers)
}

// GET /api/dm (newest conversation first), then each one's messages
async fn dm_history(http: &reqwest::Client, token: &str, out: &Out) -> (Vec<Whisper>, Vec<whisper::Pager>) {
  let (status, list) = call(get(http, token, "/api/dm")).await;
  if status != 200 {
    out.status(f("net1.social.dms_failed", &[("why", &fail_text(&classify_dm(status, &list, "")))]));
    return Default::default();
  }
  // each conversation is read through its thread, which reads nothing as read
  let (status, threads) = call(get(http, token, "/api/dm/threads")).await;
  if status != 200 {
    out.status(f("net1.social.dms_failed", &[("why", &fail_text(&classify_dm(status, &threads, "")))]));
    return Default::default();
  }
  let (mut all, mut pagers) = (Vec::new(), Vec::new());
  let convos = list.get("conversations").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
  for c in convos.iter().take(CONVERSATIONS) {
    let Some(who) = dm_person(c) else { continue };
    let Some(thread) = super::dmdel::thread_with(&threads, &who.id) else { continue };
    let Some((items, cursor)) = thread_read(http, token, &who, &thread, None).await else { continue };
    all.extend(items);
    pagers.push(whisper::Pager { who, cursor });
  }
  (all, pagers)
}

// the other side of one GET /api/dm conversation
fn dm_person(c: &Value) -> Option<Who> {
  let id = whisper::user_id(c.get("other_user_id"))?;
  let text = |k: &str| c.get(k).and_then(Value::as_str).map(|s| s.trim().chars().take(100).collect::<String>());
  let login: Box<str> = text("username").unwrap_or_default().to_lowercase().into();
  let name: Box<str> = text("display_name").filter(|n| !n.is_empty()).map_or_else(|| login.clone(), Into::into);
  let color = c
    .get("user_color")
    .and_then(Value::as_str)
    .and_then(crate::model::color::parse_hex)
    .map_or(theme::fg(), crate::model::color::readable);
  Some(Who { via: Via::Heatsync, id, login, name, color })
}

async fn send(http: &reqwest::Client, token: &str, login: &str, id: Option<Box<str>>, text: &str) -> Result<Who, Fail> {
  let who = match id {
    Some(id) => Who { via: Via::Twitch, id, login: login.into(), name: login.into(), color: theme::fg() },
    None => resolve(http, login).await?,
  };
  let req = http
    .post(format!("{ORIGIN}/api/twitch/whisper"))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .body(json!({ "toUserId": &*who.id, "message": text }).to_string());
  let (status, v) = call(req).await;
  if (200..300).contains(&status) && v.get("error").is_none() { Ok(who) } else { Err(classify(status, &v)) }
}

pub(super) async fn resolve(http: &reqwest::Client, login: &str) -> Result<Who, Fail> {
  let (status, v) = call(http.get(format!("{ORIGIN}/api/resolve/twitch/{login}"))).await;
  if status == 404 {
    return Err(Fail::Other(f("net1.social.user_not_found", &[("login", login)]).into()));
  }
  let id = v.get("id").and_then(|i| i.as_str().map(String::from).or_else(|| i.as_u64().map(|n| n.to_string())));
  match id.filter(|i| !i.is_empty() && i.len() <= 20 && i.bytes().all(|b| b.is_ascii_digit())) {
    Some(id) if status == 200 => {
      let name = v.get("displayName").and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or(login);
      Ok(Who {
        via: Via::Twitch,
        id: id.into(),
        login: login.into(),
        name: name.chars().take(100).collect::<String>().into(),
        color: theme::fg(),
      })
    }
    _ => Err(Fail::Other(t("net1.social.resolve_failed").into())),
  }
}

// what a dm says: its words, its one send id, and the emotes the words are
struct Line<'a> {
  text: &'a str,
  send: &'a str,
  refs: &'a [crate::model::message::HsEmote],
}

// POST /api/dm { toUserId, content }. their heatsync id comes from the card when it isn't known. the person,
// and the id heatsync gave the dm (digits) when its answer said
async fn send_dm(
  http: &reqwest::Client,
  token: &str,
  platform: Platform,
  login: &str,
  id: Option<Box<str>>,
  line: Line<'_>,
) -> Result<(Who, Option<Box<str>>), Fail> {
  let who = match id {
    Some(id) => Who { via: Via::Heatsync, id, login: login.into(), name: login.into(), color: theme::fg() },
    None => {
      let body = json!({ "platform": platform.name(), "login": login }).to_string();
      let (status, v) = call(authed(http, token, "/api/card", body)).await;
      if status != 200 {
        return Err(classify_dm(status, &v, login));
      }
      let info = crate::model::card::parse(&v, crate::util::time::now_ms());
      let Some(id) = info.profile_id else {
        return Err(Fail::Other(f("net1.social.not_on_heatsync", &[("login", login)]).into()));
      };
      let color = info.color.map_or(theme::fg(), crate::model::color::readable);
      Who { via: Via::Heatsync, id, login: login.into(), name: login.into(), color }
    }
  };
  let body = dm_body(&who.id, line.text, line.send, line.refs);
  let (status, v) = call(authed(http, token, "/api/dm", body)).await;
  if (200..300).contains(&status) && v.get("error").is_none() {
    Ok((who, whisper::digits(v.get("dm").and_then(|d| d.get("id")))))
  } else {
    Err(classify_dm(status, &v, login))
  }
}

// the dm's body; `send` is the dm's one id, so a send repeated after a lost answer is stored once
// `refs`: the emotes its words are, as the server keeps them (`{name: {url, provider, zeroWidth}}`); none, none sent
fn dm_body(to: &str, text: &str, send: &str, refs: &[crate::model::message::HsEmote]) -> String {
  let mut body = json!({ "toUserId": to, "content": text, "sendId": send });
  if !refs.is_empty() {
    let each = refs.iter().map(|(name, url, zw)| {
      let mut r = json!({ "url": url, "provider": crate::emotes::draft::host(url) });
      if *zw {
        r["zeroWidth"] = json!(true);
      }
      (name.to_string(), r)
    });
    body["emoteRefs"] = Value::Object(each.collect());
  }
  body.to_string()
}

fn fail_text(f: &Fail) -> String {
  whisper::fail_text(f)
}

// why a send failed, by the ext's rules (whispers.js sendTwitchWhisper): a missing whispers permission
// (the server flags it, or says re-link) beats a plain logged-out answer; 5xx or no answer is the server
pub fn classify(status: u16, v: &Value) -> Fail {
  let err = v.get("error").and_then(Value::as_str).unwrap_or("");
  let low = err.to_ascii_lowercase();
  let flagged = status == 401
    && (v.get("relink_required").and_then(Value::as_bool) == Some(true)
      || v.get("scope_pack").and_then(Value::as_str) == Some("whispers"));
  if flagged || low.contains("relink") || low.contains("re-link") {
    Fail::Relink
  } else if status == 401 && ["no twitch token", "not authenticated", "re-login"].iter().any(|k| low.contains(k)) {
    Fail::Auth
  } else if status == 0 || status >= 500 {
    Fail::Server
  } else if err.is_empty() {
    Fail::Other(super::http::plain_status(status).into())
  } else {
    Fail::Other(super::http::server_words(err).into())
  }
}

// why a dm failed (ext whispers.js): the server's `code` is the contract, its prose is for humans
pub fn classify_dm(status: u16, v: &Value, login: &str) -> Fail {
  let code = v.get("code").and_then(Value::as_str).unwrap_or("");
  let err = v.get("error").and_then(Value::as_str).unwrap_or("");
  if code == "mutual_follow_required" {
    Fail::Follow(login.into())
  } else if status == 401 {
    Fail::Auth
  } else if status == 0 || status >= 500 {
    Fail::Server
  } else if err.is_empty() {
    Fail::Other(super::http::plain_status(status).into())
  } else {
    Fail::Other(super::http::server_words(err).into())
  }
}

#[cfg(test)]
mod tests {
  // a reply to a thread an admin locked is told apart from every other refusal; nothing else changes its status
  #[test]
  fn a_locked_thread_is_its_own_refusal() {
    use super::{LOCKED, post_refusal};
    let locked =
      serde_json::json!({"error": "thread is locked", "error_code": "thread_locked", "code": "thread_locked"});
    assert_eq!(post_refusal(403, &locked), LOCKED);
    assert_eq!(
      post_refusal(403, &serde_json::json!({"error_code": "thread_locked"})),
      LOCKED,
      "either spelling of the code"
    );
    assert_eq!(post_refusal(403, &serde_json::json!({"error": "csrf"})), 403, "any other 403 stays a 403");
    assert_eq!(post_refusal(403, &serde_json::Value::Null), 403);
    assert_eq!(post_refusal(429, &locked), 429, "only a 403 is read for it");
  }

  // each feed view reads the route the website's own view reads; the follows read is the only one that depends on a login
  #[test]
  fn each_feed_view_reads_its_own_route() {
    use super::{View, feed_path};
    let ids: Vec<Box<str>> = vec!["u1".into(), "u2".into()];
    assert_eq!(feed_path(View::Following, 2, true, &ids), "/api/messages?sort=time&limit=30&page=2&following=true");
    assert_eq!(feed_path(View::Following, 1, false, &ids), "/api/messages?sort=time&limit=30&page=1&authors=u1,u2");
    assert_eq!(feed_path(View::Following, 1, false, &[]), "/api/messages?sort=time&limit=30&page=1&following=true");
    assert_eq!(feed_path(View::New, 3, false, &ids), "/api/messages?sort=time&limit=30&page=3");
    assert_eq!(feed_path(View::New, 1, true, &ids), "/api/messages?sort=time&limit=30&page=1");
    // hot is ranked by heat and has no pages
    assert_eq!(feed_path(View::Hot, 1, true, &ids), "/api/messages/hot?limit=50&hours=720");
    assert_eq!(feed_path(View::Hot, 5, false, &[]), "/api/messages/hot?limit=50&hours=720");
  }

  // follows lists the people you follow and nobody else: an empty answer is the whole answer. the one read is made
  // and hot is never asked for to fill the list
  #[tokio::test]
  async fn an_empty_follows_read_stays_empty_and_asks_for_nothing_else() {
    use super::{NetEvent, View, feed_read};
    use std::sync::Mutex;
    let asked = Mutex::new(Vec::<String>::new());
    let body = |posts: serde_json::Value| serde_json::json!({"messages": posts, "pagination": {"hasMore": false}});
    let fetch = |path: String| {
      asked.lock().unwrap().push(path);
      let b = body(serde_json::json!([]));
      async move { (200u16, b) }
    };
    let NetEvent::Feed(p) = feed_read(&fetch, (1, View::Following), true, &[]).await else { panic!("a page") };
    assert!(p.posts.is_empty() && p.view == View::Following && !p.more);
    assert_eq!(*asked.lock().unwrap(), ["/api/messages?sort=time&limit=30&page=1&following=true"], "one read, no hot");
    // signed out with no follows kept on this device there is nobody to read: nothing is asked at all
    asked.lock().unwrap().clear();
    let NetEvent::Feed(p) = feed_read(&fetch, (1, View::Following), false, &[]).await else { panic!("a page") };
    assert!(p.posts.is_empty());
    assert!(asked.lock().unwrap().is_empty());
    // a refused read is a failure for its own view
    let refused = |_: String| async { (500u16, serde_json::Value::Null) };
    assert!(matches!(
      feed_read(&refused, (1, View::Following), true, &[]).await,
      NetEvent::FeedFailed { status: 500, view: View::Following }
    ));
  }

  #[test]
  fn the_dm_body_carries_the_send_id() {
    let v: serde_json::Value = serde_json::from_str(&super::dm_body("9", "hi", "hsc-dm-1-2", &[])).unwrap();
    assert_eq!(v["sendId"], "hsc-dm-1-2");
    assert_eq!(v["toUserId"], "9");
    assert_eq!(v["content"], "hi");
  }

  // the emotes a dm's words are ride in the shape the server keeps (`{name: {url, provider, zeroWidth}}`); a line
  // with none sends no key at all
  #[test]
  fn the_dm_body_carries_emote_refs_only_when_there_are_some() {
    let none: serde_json::Value = serde_json::from_str(&super::dm_body("9", "hi", "s", &[])).unwrap();
    assert!(none.get("emoteRefs").is_none());
    let refs = [
      ("zqA".into(), "https://cdn.7tv.app/emote/A/1x.webp".into(), false),
      ("zqB".into(), "https://cdn.heatsync.org/e/b.webp".into(), true),
    ];
    let v: serde_json::Value = serde_json::from_str(&super::dm_body("9", "zqA zqB", "s", &refs)).unwrap();
    assert_eq!(
      v["emoteRefs"]["zqA"],
      serde_json::json!({"url": "https://cdn.7tv.app/emote/A/1x.webp", "provider": "7tv"})
    );
    assert_eq!(
      v["emoteRefs"]["zqB"],
      serde_json::json!({"url": "https://cdn.heatsync.org/e/b.webp", "provider": "heatsync", "zeroWidth": true})
    );
  }

  #[test]
  fn a_follow_of_a_kick_account_carries_the_name() {
    assert_eq!(
      super::follow_url("kick_9", "Some-One", true),
      format!("{}/api/follow/kick_9?kickUsername=Some-One", super::ORIGIN)
    );
    assert!(super::follow_url("kick_9", "x", false).ends_with("/api/follow/kick_9"));
    assert!(super::follow_url("yt_UCabc", "x", true).ends_with("/api/follow/yt_UCabc"));
    assert!(super::follow_url("u42", "x", true).ends_with("/api/follow/u42"));
  }

  use super::*;

  #[test]
  fn only_a_plain_401_asks_for_the_login_check() {
    assert!(login_may_be_dead(401, &Value::Null));
    assert!(login_may_be_dead(401, &json!({"error": "invalid token"})));
    assert!(!login_may_be_dead(401, &json!({"error": "relink_required", "reason": "scope"})));
    assert!(!login_may_be_dead(401, &json!({"error": "No Twitch token", "relink_required": true})));
    assert!(!login_may_be_dead(401, &json!({"error": "login_required"})));
    assert!(!login_may_be_dead(403, &Value::Null));
  }

  #[test]
  fn dm_failures_read_plainly() {
    let m = json!({"error": "mutual follow required to send DMs", "code": "mutual_follow_required"});
    assert_eq!(classify_dm(403, &m, "amy"), Fail::Follow("amy".into()));
    assert_eq!(classify_dm(401, &Value::Null, "amy"), Fail::Auth);
    assert_eq!(classify_dm(0, &Value::Null, "amy"), Fail::Server);
    assert_eq!(classify_dm(500, &json!({}), "amy"), Fail::Server);
    assert_eq!(classify_dm(403, &json!({"error": "blocked", "code": "blocked"}), "amy"), Fail::Other("blocked".into()));
    assert_eq!(classify_dm(400, &Value::Null, "amy"), Fail::Other("that didn't work, try again".into()));
    let long = json!({"error": "x\u{7}".repeat(300)});
    assert_eq!(classify_dm(400, &long, "a"), Fail::Other("x".repeat(100).into()));
  }

  #[test]
  fn a_dm_conversation_names_the_other_side() {
    let c = json!({"other_user_id": "77", "username": "Amy", "display_name": "Amy_X", "user_color": "#00ff00"});
    let w = dm_person(&c).unwrap();
    assert_eq!((w.via, &*w.id, &*w.login, &*w.name), (Via::Heatsync, "77", "amy", "Amy_X"));
    assert!(dm_person(&json!({"other_user_id": "../x"})).is_none());
    assert!(dm_person(&json!({"username": "amy"})).is_none());
    assert_eq!(&*dm_person(&json!({"other_user_id": 5, "username": "Bo"})).unwrap().name, "bo");
  }

  #[test]
  fn failures_are_classified_like_the_ext() {
    let relink = json!({"error": "No Twitch token — re-link on heatsync.org", "relink_required": true});
    assert_eq!(classify(401, &relink), Fail::Relink);
    assert_eq!(classify(403, &json!({"error": "Please re-link twitch"})), Fail::Relink);
    assert_eq!(classify(401, &json!({"error": "Not authenticated with Twitch"})), Fail::Auth);
    assert_eq!(classify(0, &Value::Null), Fail::Server);
    assert_eq!(classify(502, &json!({})), Fail::Server);
    assert_eq!(classify(400, &json!({"error": "Message too long"})), Fail::Other("message too long".into()));
    assert_eq!(classify(429, &Value::Null), Fail::Other("slow down, try again in a bit".into()));
    // a bare 401 with an unknown reason is shown as the server said it
    assert_eq!(classify(401, &json!({"error": "nope"})), Fail::Other("nope".into()));
  }

  #[test]
  fn thread_pages_join_once_each() {
    let row = |id: &str| json!({"base36_id": id, "content": "x", "user_id": 1, "username": "amy"});
    let mut all = Vec::new();
    merge_replies(&mut all, Some(&json!([row("00002"), row("00001"), row("00002")])));
    // a reply that arrived while paging shifts the next page down: its first row comes twice
    merge_replies(&mut all, Some(&json!([row("00001"), row("00000")])));
    merge_replies(&mut all, None);
    let ids: Vec<&str> = all.iter().map(|p| &*p.id).collect();
    assert_eq!(ids, ["00002", "00001", "00000"]);
  }
}
