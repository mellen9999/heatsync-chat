// heatsync's "this changed" pushes, headless: a colour recolours rows already on screen, a hidden / edited /
// renumbered / moderated post changes in the list, the open thread and the chat line, lists asked again are
// rate-limited, plus and flairs go stale, a lifted block leaves. HSC_DUMP not needed: state + rows are asserted

use super::*;
use crate::model::livegate::GAP;
use crate::model::message::flag;
use crate::model::post::parse;
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::emote_ops::EmoteCmd;
use serde_json::json;
use std::time::Duration;

type Asked = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

fn post(id: &str, user: &str, reply_to: Option<&str>) -> crate::model::post::Post {
  parse(&json!({"base36_id": id, "username": user, "user_id": "9", "content": "hello feed",
    "user_color": "#ff0000", "reply_to": reply_to, "created_at": "2026-11-05T00:00:00Z"}))
  .unwrap()
}

fn boot() -> (App, Asked, usize) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.set = Settings::default();
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.canvas.resize(720, 360);
  for t in &mut app.tabs {
    t.view.resize(720);
  }
  app.me = Some(crate::net::auth::Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: None,
    twitch_id: Some(77),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  });
  app.feed.posts = vec![post("0000a1", "Bob", None), post("0000a2", "carol", None)];
  app.feed.loaded = true;
  app.feed.set_follows(vec!["bob".into()]);
  let feed = app.tabs.iter().position(|t| t.kind == Kind::Feed).expect("a feed tab");
  app.select(feed);
  app.feed_show();
  app.redraw();
  (app, asked, feed)
}

fn frame(app: &mut App, v: serde_json::Value) {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = crate::net::Out::Pipe(tx);
  crate::net::hs_ws::feed_frame(&v, &out);
  for ev in rx.try_iter() {
    app.on_net(ev);
  }
}

fn sent(asked: &mut Asked) -> Vec<Cmd> {
  std::iter::from_fn(|| asked.try_recv().ok()).collect()
}

fn row_colors(app: &App, tab: usize, id: &str) -> Vec<u32> {
  app.tabs[tab].view.msgs().filter(|m| &*m.id == id).map(|m| m.color).collect()
}

#[test]
fn a_colour_push_recolours_rows_already_shown_in_every_place_a_post_lives() {
  let (mut app, _asked, feed) = boot();
  // an inline line in the channel tab, and an open thread holding another of bob's posts
  app.on_feed_live(post("0000a3", "bob", None));
  app.feed.thread = Some(crate::model::feed::Thread {
    id: "0000a1".into(),
    op: Some(post("0000a1", "Bob", None)),
    replies: vec![post("0000a4", "bob", Some("0000a1"))],
    loading: false,
    error: false,
    focus: None,
  });
  app.feed_show();
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let before = row_colors(&app, chat, "0000a3");
  assert_eq!(before.len(), 1);
  let want = crate::model::color::readable(0x00ff00);
  frame(
    &mut app,
    json!({"type": "profile:color", "userId": "9", "usernames": ["BOB", "bob_kick"], "color": "#00ff00"}),
  );
  assert_eq!(row_colors(&app, chat, "0000a3"), vec![want], "the chat line");
  assert_eq!(row_colors(&app, feed, "0000a1"), vec![want], "the feed list");
  assert!(app.feed.find("0000a4").is_some_and(|p| p.color == want), "the thread's reply");
  assert!(app.feed.find("0000a2").is_some_and(|p| p.color != want), "carol keeps hers");
  // a colour that is not #rrggbb, or more names than the bound, changes nothing
  frame(&mut app, json!({"type": "profile:color", "userId": "9", "usernames": ["bob"], "color": "javascript:1"}));
  assert!(app.feed.find("0000a1").is_some_and(|p| p.color == want));
}

#[test]
fn a_dm_row_wears_the_new_colour_too() {
  let (mut app, _asked, _) = boot();
  let w = crate::model::whisper::parse_dm(
    &json!({"id": 5, "from_user_id": "9", "from_display_name": "Bob", "from_color": "#ff0000", "content": "hi"}),
    None,
  )
  .unwrap();
  app.on_whispers(vec![w], true);
  let want = crate::model::color::readable(0x00ffff);
  frame(&mut app, json!({"type": "profile:color", "userId": "9", "usernames": ["bob"], "color": "#00ffff"}));
  assert!(app.whisper.timeline.iter().all(|w| w.who.color == want));
  assert_eq!(app.whisper.timeline.last.as_ref().map(|l| l.color), Some(want));
  let i = app.tab_of(Kind::Whispers).unwrap();
  assert!(app.tabs[i].view.msgs().any(|m| m.color == want), "the row was rebuilt");
}

#[test]
fn hidden_edited_updated_and_moderated_posts_change_everywhere() {
  let (mut app, _asked, feed) = boot();
  app.on_feed_live(post("0000a3", "bob", None));
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  // edit: new words and heatsync emote refs on the post
  frame(
    &mut app,
    json!({"type": "message-edited", "message_id": "0000a1", "content": "new &lt;words&gt;",
      "emote_refs": {"KEKW": "https://cdn.7tv.app/emote/1/1x.webp"}, "edited_at": "2026-11-05T00:01:00Z"}),
  );
  let p = app.feed.find("0000a1").unwrap();
  assert_eq!((&*p.text, p.edited, p.refs.len()), ("new <words>", true, 1));
  assert!(app.tabs[feed].view.msgs().any(|m| &*m.id == "0000a1" && m.body.contains("new <words>")));
  // the same edit twice is no change; a frame for a post we do not hold is nothing
  frame(&mut app, json!({"type": "message-edited", "message_id": "0000ff", "content": "x"}));
  assert!(app.feed.find("0000ff").is_none());
  // numbers: reply count and heat on the root
  frame(&mut app, json!({"type": "message-updated", "base36_id": "0000a2", "reply_count": 4, "heat": "12"}));
  let p = app.feed.find("0000a2").unwrap();
  assert_eq!((p.replies, p.heat), (4, 12));
  // moderation: flagged media hold, approved clears pending
  app.feed.posts[0].pending = true;
  frame(&mut app, json!({"type": "message:approved", "id": "0000a1"}));
  assert!(!app.feed.find("0000a1").unwrap().pending);
  frame(&mut app, json!({"type": "message:flagged", "id": "0000a2", "categories": ["nsfw"]}));
  assert_eq!(app.feed.find("0000a2").unwrap().cats.as_ref(), ["nsfw".into()]);
  // hidden: gone from the list, the chat line greyed
  frame(&mut app, json!({"type": "message:hidden", "id": "0000a3", "reason": "x"}));
  assert!(app.feed.find("0000a3").is_none());
  assert!(app.tabs[chat].view.msgs().any(|m| &*m.id == "0000a3" && m.flags & flag::CLEARED != 0));
  assert!(app.tabs[chat].view.msgs().any(|m| &*m.id == "0000a3" && m.body.contains("hello")), "hidden keeps its words");
  frame(&mut app, json!({"type": "message:hidden", "id": "0000a1"}));
  assert!(app.feed.posts.iter().all(|p| &*p.id != "0000a1"));
  // deleted (author, moderator or admin): the same ending, from `message_id`
  app.feed.posts.push(post("0000a4", "dave", None));
  frame(&mut app, json!({"type": "message-deleted", "message_id": "0000a4"}));
  assert!(app.feed.find("0000a4").is_none());
  // the author's delete empties the chat copy instead of greying it
  app.feed.set_follows(vec!["bob".into(), "eve".into()]);
  app.on_feed_live(post("0000a5", "eve", None));
  frame(&mut app, json!({"type": "message-deleted", "message_id": "0000a5"}));
  let line = app.tabs[chat].view.msgs().find(|m| &*m.id == "0000a5").unwrap();
  assert_eq!(&*line.body, "message deleted");
  frame(&mut app, json!({"type": "message-deleted", "message_id": "../x"}));
  frame(&mut app, json!({"type": "message-deleted"}));
  // hostile frames reach nothing
  for bad in [
    json!({"type": "message:hidden", "id": "../../etc"}),
    json!({"type": "message-edited", "message_id": "0000a2", "content": 7}),
    json!({"type": "message-updated", "base36_id": "0000a2", "reply_count": "lots"}),
    json!({"type": "message:flagged", "id": "0000a2", "categories": "nsfw"}),
  ] {
    frame(&mut app, bad);
  }
  assert!(app.feed.find("0000a2").is_some_and(|p| p.text.as_ref() == "hello feed"));
}

#[test]
fn bookmarks_and_the_unread_count_follow_the_account() {
  let (mut app, _asked, _) = boot();
  assert!(!app.feed.marks.get("0000a1"));
  frame(&mut app, json!({"type": "bookmarks:changed", "id": "0000A1", "on": true}));
  assert!(app.feed.marks.get("0000a1"));
  frame(&mut app, json!({"type": "bookmarks:changed", "id": "0000a1", "on": false}));
  assert!(!app.feed.marks.get("0000a1"));
  // a press of ours still out wins over the push
  assert_eq!(app.feed.marks.begin("0000a2"), Some(true));
  frame(&mut app, json!({"type": "bookmarks:changed", "id": "0000a2", "on": false}));
  assert!(app.feed.marks.get("0000a2"));
  frame(&mut app, json!({"type": "bookmarks:changed", "id": "zz zz", "on": false}));
  // read elsewhere: nothing left to mark here; a count above 0 or a negative one invents nothing
  app.notif_unread = true;
  frame(&mut app, json!({"type": "notifications:read", "unread": 3}));
  assert!(app.notif_unread);
  frame(&mut app, json!({"type": "notifications:read", "unread": -4}));
  assert!(!app.notif_unread);
}

#[test]
fn lists_asked_again_by_a_push_are_one_request_per_gap() {
  let (mut app, mut asked, _) = boot();
  sent(&mut asked);
  let blocked = |c: &Cmd| matches!(c, Cmd::Emote(EmoteCmd::Blocked));
  let follows = |c: &Cmd| matches!(c, Cmd::Following(..));
  for _ in 0..300 {
    frame(&mut app, json!({"type": "follows:changed"}));
    frame(&mut app, json!({"type": "emote:blocked", "hash": "ab"}));
    frame(&mut app, json!({"type": "user:unblocked", "blocked_user_id": "5", "timestamp": 1}));
  }
  let got = sent(&mut asked);
  assert_eq!(got.iter().filter(|c| follows(c)).count(), 1, "one follows ask at once");
  assert_eq!(got.iter().filter(|c| blocked(c)).count(), 1);
  assert_eq!(got.iter().filter(|c| matches!(c, Cmd::Lists)).count(), 1);
  // the rest fold into one trailing ask each, when the gap ends
  let due = app.pushed_due().expect("a trailing ask waits");
  app.pushed_tick(due - std::time::Duration::from_millis(10));
  assert!(sent(&mut asked).is_empty());
  app.pushed_tick(due.max(Instant::now() + GAP));
  let got = sent(&mut asked);
  assert_eq!((got.iter().filter(|c| follows(c)).count(), got.iter().filter(|c| blocked(c)).count()), (1, 1));
  assert!(app.pushed_due().is_none());
  // signed out: a push asks nothing
  app.me = None;
  frame(&mut app, json!({"type": "follows:changed"}));
  assert!(sent(&mut asked).is_empty());
}

// the socket came back after a drop: what the account pushed while it was down went to nobody, so every list this
// app holds of it is read again (the lists through the same gate a push uses), the whispers history when its tab is
// next looked at (at once if it is up), and signed out nothing is asked
#[test]
fn a_socket_that_comes_back_reads_the_account_again() {
  use crate::net::social;
  let (mut app, mut asked, _) = boot();
  sent(&mut asked);
  app.whisper.loaded = true;
  app.on_net(NetEvent::HsUp);
  let got = sent(&mut asked);
  let n = |f: fn(&Cmd) -> bool| got.iter().filter(|c| f(c)).count();
  assert_eq!(n(|c| matches!(c, Cmd::Following(..))), 1, "follows");
  assert_eq!(n(|c| matches!(c, Cmd::Emote(EmoteCmd::Blocked))), 1, "blocked emotes");
  assert_eq!(n(|c| matches!(c, Cmd::Lists)), 1, "mutes and blocks");
  assert_eq!(n(|c| matches!(c, Cmd::Social(social::Cmd::SeenGet))), 1, "read marks");
  assert_eq!(n(|c| matches!(c, Cmd::Sender(77, Some(_)))), 0, "your own emotes wait for `emotes:ver`");
  assert!(app.ver_wait.is_some(), "and an older server that never says it gets one read");
  assert!(!app.whisper.loaded, "the history is read again when its tab is next looked at");
  assert_eq!(n(|c| matches!(c, Cmd::Social(social::Cmd::WhisperHistory { .. }))), 0, "not while it is not on screen");
  // looking at the whispers tab: read at once
  let tab = app.tab_of(Kind::Whispers).expect("a whispers tab");
  app.select(tab);
  app.whisper.loaded = true;
  sent(&mut asked);
  app.on_net(NetEvent::HsUp);
  let got = sent(&mut asked);
  assert_eq!(got.iter().filter(|c| matches!(c, Cmd::Social(social::Cmd::WhisperHistory { .. }))).count(), 1);
  // signed out: the account is nobody's to read
  app.me = None;
  sent(&mut asked);
  app.on_net(NetEvent::HsUp);
  assert!(
    sent(&mut asked).iter().all(|c| !matches!(
      c,
      Cmd::Following(..) | Cmd::Lists | Cmd::Social(_) | Cmd::Sender(..) | Cmd::Emote(EmoteCmd::Blocked)
    )),
    "signed out reads nothing of an account"
  );
}

#[test]
fn plus_and_flairs_are_asked_again() {
  let (mut app, _asked, _) = boot();
  let me = PaintId::Twitch(77);
  app.res.cosmetics.get(&me);
  app.res.cosmetics.take_wanted();
  app.res.flairs.get(5);
  app.res.flairs.put(5, None);
  app.res.flairs.take_wanted();
  // only the plus keys count: the site's own settings keys are not ours
  frame(&mut app, json!({"type": "user_settings:update", "show_nsfw_emotes": true, "ts": 1}));
  assert!(app.res.cosmetics.take_wanted().is_empty());
  frame(
    &mut app,
    json!({"type": "user_settings:update", "plus": true, "plus_expires_at": "2027-01-01T00:00:00Z", "ts": 1}),
  );
  assert!(app.res.cosmetics.take_wanted().contains(&me));
  // a cosmetic change names chatters: their paint and their flair are both asked again, once each
  for _ in 0..3 {
    frame(&mut app, json!({"type": "cosmetic:changed", "ids": ["5", "5"]}));
  }
  assert_eq!(app.res.flairs.take_wanted(), vec![5]);
  frame(&mut app, json!({"type": "cosmetic:changed", "ids": [5, "x y", "kick_9"]}));
  assert!(app.res.flairs.take_wanted().is_empty(), "kick ids and junk have no twitch flair");
}

#[test]
fn a_block_lifted_elsewhere_leaves_but_your_own_stay() {
  let (mut app, _asked, _) = boot();
  crate::model::filter::edit(|f| {
    f.block_synced("gone");
    f.block_synced("kept");
    f.block("mine");
  });
  let lists = |blocks: &[&str], known| crate::net::mutes::Lists {
    mutes: vec![],
    blocks: blocks.iter().map(|b| (*b).into()).collect(),
    blocks_known: known,
    pings: None,
  };
  // a failed block read says nothing
  app.on_net(NetEvent::Lists(lists(&[], false)));
  assert!(crate::model::filter::with(|f| f.blocked("gone")));
  app.on_net(NetEvent::Lists(lists(&["kept"], true)));
  crate::model::filter::with(|f| {
    assert!(!f.blocked("gone") && f.blocked("kept") && f.blocked("mine"));
  });
}

// the account's five flagged-content switches follow it, live, each on only when both its halves are (the emote
// column and the picture one: the server's foldAllow). a half pushed alone folds with the other as last heard; the
// older single switch, junk values and a signed-out window change nothing
#[test]
fn the_sites_content_switches_apply_here_and_nothing_else_does() {
  let (mut app, _asked, _) = boot();
  // the account holds the 18+ yes (the site never turns these on without it): this device keeps it
  app.on_net(NetEvent::AgeKnown);
  assert!(!app.set.show_nsfw && !app.set.show_violence && !app.set.show_hate);
  frame(
    &mut app,
    json!({"type": "user_settings:update", "show_sexual_emotes": true, "show_gore_emotes": true, "ts": 1}),
  );
  assert!(!app.set.show_nsfw && !app.set.show_violence, "the emote half alone: the picture half has said nothing");
  frame(&mut app, json!({"type": "user_settings:update", "allow_nsfw_images": true, "allow_violent_content": true}));
  assert!(app.set.show_nsfw && app.set.show_violence, "both halves: on");
  assert!(Settings::load().show_nsfw, "saved");
  assert!(crate::heatsync::content::shown(crate::heatsync::content::Cat::Sexual), "the picture rule follows");
  frame(&mut app, json!({"type": "user_settings:update", "allow_nsfw_images": false}));
  assert!(!app.set.show_nsfw && app.set.show_violence, "either half off: off");
  frame(&mut app, json!({"type": "user_settings:update", "show_sexual_emotes": false, "allow_nsfw_images": true}));
  assert!(!app.set.show_nsfw);
  // not ours: the older switch, wrong types
  let before = app.set;
  for junk in [
    json!({"show_nsfw_emotes": true}),
    json!({"show_weapon_emotes": "yes", "show_drug_emotes": 1, "show_violence": false, "allow_drugs": "on"}),
  ] {
    let mut f = junk;
    f["type"] = json!("user_settings:update");
    frame(&mut app, f);
  }
  assert!(app.set == before);
  // signed out: a stray frame changes nothing
  app.me = None;
  frame(&mut app, json!({"type": "user_settings:update", "show_drug_emotes": true, "allow_drugs": true}));
  assert!(!app.set.show_drugs);
}

// a channel emote broadcast: the sender's set is asked again now (with a cache-bust), only for a chatter whose
// set we hold, and a stranger asks nothing
#[test]
fn an_emote_broadcast_reads_the_senders_set_again() {
  use crate::cosmetics::id::PaintId;
  let (mut app, mut asked, _) = boot();
  app.res.chatters.learned(crate::model::message::Platform::Twitch, "bob", 0xff0000, Some(PaintId::Twitch(5)));
  let _ = app.res.senders.lookup(5, "KEKW", 0);
  sent(&mut asked);
  let url = "https://heatsync.org/uploads/emotes/a.webp";
  frame(
    &mut app,
    json!({"type": "emote:broadcast", "username": "Bob", "emoteName": "KEKW", "emoteData": {"url": url}}),
  );
  assert!(matches!(sent(&mut asked).as_slice(), [Cmd::Sender(5, Some(_))]));
  frame(
    &mut app,
    json!({"type": "emote:broadcast", "username": "carol", "emoteName": "KEKW", "emoteData": {"url": url}}),
  );
  assert!(sent(&mut asked).is_empty(), "never seen: nothing to refetch");
}

// the open profile card is read again when a colour, a flair or a follow changes for its person (and only
// then), the rows stay up until the answer lands, and a burst of pushes is one request
#[test]
fn the_open_card_is_read_again_when_its_person_changes() {
  use crate::cosmetics::id::PaintId;
  use crate::model::message::{Kind as MsgKind, Message, Platform};
  use crate::net::social;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let mut m = Message::system(crate::util::time::now_ms(), Platform::Twitch, "hi");
  m.kind = MsgKind::Chat;
  (m.login, m.nick, m.user_id) = ("alice".into(), "alice".into(), "42".into());
  app.open_card(app.subject_of(&m).expect("a chatter"));
  let cards =
    |asked: &mut Asked| sent(asked).into_iter().filter(|c| matches!(c, Cmd::Social(social::Cmd::Card { .. }))).count();
  assert_eq!(cards(&mut asked), 1, "asked on open");
  let age = |app: &mut App| app.cards.backdate(Platform::Twitch, "alice", std::time::Duration::from_secs(60));
  // inside the gap nothing is asked again
  frame(&mut app, json!({"type": "profile:color", "userId": "1", "usernames": ["Alice"], "color": "#00ff00"}));
  assert_eq!(cards(&mut asked), 0, "a push right after the open is the same answer");
  age(&mut app);
  // someone else's colour: nothing
  frame(&mut app, json!({"type": "profile:color", "userId": "1", "usernames": ["carol"], "color": "#00ff00"}));
  assert_eq!(cards(&mut asked), 0);
  // hers: asked, and a second push in a burst is not a second request
  frame(&mut app, json!({"type": "profile:color", "userId": "1", "usernames": ["alice"], "color": "#00ff00"}));
  assert_eq!(cards(&mut asked), 1);
  frame(&mut app, json!({"type": "profile:color", "userId": "1", "usernames": ["alice"], "color": "#ff0000"}));
  assert_eq!(cards(&mut asked), 0);
  // a paint change by id: hers asks, another's does not
  age(&mut app);
  app.on_net(NetEvent::CosmeticsChanged(vec![PaintId::Twitch(7)]));
  assert_eq!(cards(&mut asked), 0);
  app.on_net(NetEvent::CosmeticsChanged(vec![PaintId::Twitch(42)]));
  assert_eq!(cards(&mut asked), 1);
  // a follow changed on another device: the card's follow row may have flipped
  age(&mut app);
  app.me = boot().0.me;
  frame(&mut app, json!({"type": "follows:changed"}));
  app.pushed_tick(std::time::Instant::now() + std::time::Duration::from_secs(10));
  assert_eq!(cards(&mut asked), 1);
  // no card open: nothing asked
  app.close_card();
  frame(&mut app, json!({"type": "profile:color", "userId": "1", "usernames": ["alice"], "color": "#00ff00"}));
  assert_eq!(cards(&mut asked), 0);
}

// the live `new` room: joined while you are signed in with the feed tab up, let go otherwise, and its posts are
// taken only from the people you follow, you, and the thread open now
#[test]
fn live_feed_posts_are_the_ones_you_follow() {
  use crate::net::hs_ws::Cmd as HsCmd;
  let (mut app, mut asked, _) = boot();
  let rooms = |asked: &mut Asked| {
    sent(asked)
      .into_iter()
      .filter_map(|c| if let Cmd::Hs(HsCmd::Feed(k, on)) = c { Some((k.to_string(), on)) } else { None })
      .collect::<Vec<_>>()
  };
  app.feed_room_sync();
  assert_eq!(rooms(&mut asked), [("new".to_string(), true)]);
  app.feed_room_sync();
  assert!(rooms(&mut asked).is_empty(), "once");
  // nothing is taken before the follow list lands
  let live = |app: &mut App, id: &str, user: &str, to: Option<&str>| {
    app.on_net(NetEvent::FeedLive(post(id, user, to)));
    app.feed.find(id).is_some()
  };
  assert!(!live(&mut app, "0000b1", "dave", None));
  app.on_net(NetEvent::FollowedUsers(vec!["dave".into(), "erin".into()]));
  assert!(live(&mut app, "0000b2", "Dave", None), "a followed name, any case");
  assert!(!live(&mut app, "0000b3", "frank", None), "not followed");
  assert!(live(&mut app, "0000b4", "me_dev", None), "your own");
  // a reply in the thread open now comes whoever wrote it
  app.feed.open("0000a1", None);
  assert!(live(&mut app, "0000b5", "frank", Some("0000a1")));
  assert!(!live(&mut app, "0000b6", "frank", Some("0000a2")), "another thread");
  // the tab put away: the inline rows still want the room; with all three switches off it is let go, and a
  // switch coming back on joins it again
  app.set.show(Kind::Feed, false);
  app.fix_active();
  assert!(rooms(&mut asked).is_empty(), "the inline switches hold it");
  let flip = |app: &mut App, on: bool| {
    (app.set.feed_op, app.set.feed_mop, app.set.feed_re) = (on, on, on);
    app.applied(crate::model::schema::Fx::FeedRoom);
  };
  flip(&mut app, false);
  assert_eq!(rooms(&mut asked), [("new".to_string(), false)]);
  flip(&mut app, true);
  assert_eq!(rooms(&mut asked), [("new".to_string(), true)]);
  flip(&mut app, false);
  assert_eq!(rooms(&mut asked), [("new".to_string(), false)]);
  // signing out does not let it go: the room is the account-free one, and it carries every post's counts
  app.set.show(Kind::Feed, true);
  app.fix_active();
  assert_eq!(rooms(&mut asked), [("new".to_string(), true)]);
  app.me = None;
  app.feed_room_sync();
  assert!(rooms(&mut asked).is_empty(), "signed out keeps the room it holds");
}

// signed out, the feed tab (or an inline switch) joins `new` all the same: reply counts and heat arrive there
#[test]
fn a_signed_out_feed_tab_joins_the_new_room() {
  use crate::net::hs_ws::Cmd as HsCmd;
  let (mut app, mut asked, _) = boot();
  app.me = None;
  sent(&mut asked);
  app.feed_room_sync();
  let rooms: Vec<_> = sent(&mut asked)
    .into_iter()
    .filter_map(|c| if let Cmd::Hs(HsCmd::Feed(k, on)) = c { Some((k.to_string(), on)) } else { None })
    .collect();
  assert_eq!(rooms, [("new".to_string(), true)]);
  // nothing shows it and no inline switch is on: let go, signed out as in
  app.set.show(Kind::Feed, false);
  (app.set.feed_op, app.set.feed_mop, app.set.feed_re) = (false, false, false);
  app.feed_room_sync();
  let rooms: Vec<_> = sent(&mut asked)
    .into_iter()
    .filter_map(|c| if let Cmd::Hs(HsCmd::Feed(k, on)) = c { Some((k.to_string(), on)) } else { None })
    .collect();
  assert_eq!(rooms, [("new".to_string(), false)]);
}

// a profile change for the open card's person reads it again, and its `feed:author` room is joined while it is up
#[test]
fn an_open_card_follows_its_profile_room() {
  use crate::model::card::Info;
  use crate::model::message::{Kind as MsgKind, Message, Platform};
  use crate::net::hs_ws::Cmd as HsCmd;
  use crate::net::social;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let info = Info { registered: true, profile_id: Some("42".into()), ..Info::default() };
  app.cards.put(Platform::Twitch, "alice", Ok(info));
  let mut m = Message::system(crate::util::time::now_ms(), Platform::Twitch, "hi");
  m.kind = MsgKind::Chat;
  (m.login, m.nick, m.user_id) = ("alice".into(), "alice".into(), "7".into());
  app.open_card(app.subject_of(&m).expect("a chatter"));
  app.redraw();
  let room = |asked: &mut Asked| {
    sent(asked)
      .into_iter()
      .filter_map(|c| if let Cmd::Hs(HsCmd::Feed(k, on)) = c { Some((k.to_string(), on)) } else { None })
      .collect::<Vec<_>>()
  };
  assert_eq!(room(&mut asked), [("author:42".to_string(), true)]);
  app.cards.backdate(Platform::Twitch, "alice", std::time::Duration::from_secs(60));
  frame(&mut app, json!({"type": "profile:updated", "userId": "99"}));
  assert!(sent(&mut asked).is_empty(), "someone else's profile");
  frame(&mut app, json!({"type": "profile:updated", "userId": "42"}));
  assert!(sent(&mut asked).iter().any(|c| matches!(c, Cmd::Social(social::Cmd::Card { .. }))));
  frame(&mut app, json!({"type": "profile:updated", "userId": "4x"}));
  app.close_card();
  app.redraw();
  assert_eq!(room(&mut asked), [("author:42".to_string(), false)]);
}

// my note on a person changed on another copy of this account: the open card of that person reads again (its answer
// carries the note), once per gap; a note on someone else, or a list this app has no screen for, asks nothing
#[test]
fn an_open_card_reads_again_when_my_note_on_its_person_changes_elsewhere() {
  use crate::model::card::Info;
  use crate::model::message::{Kind as MsgKind, Message, Platform};
  use crate::net::social;
  let (net, mut asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  let info = Info { registered: true, profile_id: Some("42".into()), ..Info::default() };
  app.cards.put(Platform::Twitch, "alice", Ok(info));
  let mut m = Message::system(crate::util::time::now_ms(), Platform::Twitch, "hi");
  m.kind = MsgKind::Chat;
  (m.login, m.nick, m.user_id) = ("alice".into(), "alice".into(), "7".into());
  app.open_card(app.subject_of(&m).expect("a chatter"));
  app.redraw();
  sent(&mut asked);
  app.cards.backdate(Platform::Twitch, "alice", std::time::Duration::from_secs(60));
  frame(&mut app, json!({"type": "you:changed", "what": "notes", "id": "99"}));
  frame(&mut app, json!({"type": "you:changed", "what": "tags"}));
  frame(&mut app, json!({"type": "you:changed", "what": "notes", "id": "4x"}));
  assert!(sent(&mut asked).iter().all(|c| !matches!(c, Cmd::Social(social::Cmd::Card { .. }))), "not their note");
  frame(&mut app, json!({"type": "you:changed", "what": "notes", "id": "42"}));
  assert!(sent(&mut asked).iter().any(|c| matches!(c, Cmd::Social(social::Cmd::Card { .. }))));
  // no card open: nothing to read again
  app.close_card();
  app.redraw();
  sent(&mut asked);
  frame(&mut app, json!({"type": "you:changed", "what": "notes", "id": "42"}));
  assert!(sent(&mut asked).iter().all(|c| !matches!(c, Cmd::Social(social::Cmd::Card { .. }))));
}

// a vote cast on the site (or in another app) turns the arrow here without a read of the list
#[test]
fn a_vote_made_elsewhere_turns_the_arrow_on_every_copy() {
  let (mut app, _asked, feed) = boot();
  app.on_feed_live(post("0000a3", "bob", None));
  let voted = |app: &App, id: &str| app.feed.find(id).is_some_and(|p| p.voted);
  assert!(!voted(&app, "0000a1"));
  frame(&mut app, json!({"type": "vote:mine", "message_id": "0000a1", "voted": true, "score": 4}));
  assert!(voted(&app, "0000a1"), "the list's copy");
  assert!(app.feed.find("0000a2").is_some_and(|p| !p.voted), "another post keeps its own");
  let shown = |app: &App| app.tabs[feed].view.msgs().any(|m| &*m.id == "0000a1");
  assert!(shown(&app));
  // taken back
  frame(&mut app, json!({"type": "vote:mine", "message_id": "0000a1", "voted": false, "score": 3}));
  assert!(!voted(&app, "0000a1"));
  // a post not held, or a frame without a real bool, changes nothing
  frame(&mut app, json!({"type": "vote:mine", "message_id": "0000ff", "voted": true}));
  frame(&mut app, json!({"type": "vote:mine", "message_id": "0000a1", "voted": 1}));
  assert!(!voted(&app, "0000a1") && app.feed.find("0000ff").is_none());
  // your own press is still out: its answer decides, a stale push does not undo the arrow it shows
  assert!(app.feed.begin_vote("0000a2"));
  frame(&mut app, json!({"type": "vote:mine", "message_id": "0000a2", "voted": false}));
  assert!(voted(&app, "0000a2"));
  // signed out: nothing is taken
  app.me = None;
  frame(&mut app, json!({"type": "vote:mine", "message_id": "0000a1", "voted": true}));
  assert!(!voted(&app, "0000a1"));
}

// a post an admin restored comes back without a restart: the list is read again, now when it is in view
#[test]
fn a_restored_post_reads_the_feed_again() {
  let (mut app, mut asked, feed) = boot();
  frame(&mut app, json!({"type": "message:hidden", "id": "0000a1", "reason": "x"}));
  assert!(app.feed.find("0000a1").is_none());
  sent(&mut asked);
  app.feed.loading = false;
  app.feed.fetched = now_ms();
  frame(&mut app, json!({"type": "message:unhidden", "id": "0000a1"}));
  let feeds = |asked: &mut Asked| {
    sent(asked).iter().filter(|c| matches!(c, Cmd::Social(crate::net::social::Cmd::Feed { page: 1, .. }))).count()
  };
  assert_eq!(feeds(&mut asked), 1, "the feed tab is up: read again now");
  // a burst is one ask, and a frame without an id is none
  frame(&mut app, json!({"type": "message:unhidden", "id": "0000a1"}));
  frame(&mut app, json!({"type": "message:unhidden"}));
  assert_eq!(feeds(&mut asked), 0);
  // not in view: nothing asked, but the next look reads
  app.feed.loading = false;
  let other = app.tabs.iter().position(|t| t.kind == Kind::Chat).unwrap();
  app.select(other);
  app.feed.fetched = now_ms();
  frame(&mut app, json!({"type": "message:unhidden", "id": "0000a1"}));
  assert_eq!(feeds(&mut asked), 0);
  assert_eq!(app.feed.fetched, 0);
  app.select(feed);
  assert_eq!(feeds(&mut asked), 1);
}

// the chat tabs show a feed post for the people you follow and for you, by its kind's switch: never a stranger's
#[test]
fn only_followed_authors_and_your_own_posts_show_in_chat_by_kind() {
  let (mut app, _asked, _) = boot();
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let shown = |app: &App, id: &str| app.tabs[chat].view.msgs().any(|m| &*m.id == id);
  let live = |app: &mut App, id: &str, user: &str, to: Option<&str>| app.on_net(NetEvent::FeedLive(post(id, user, to)));
  live(&mut app, "0000c1", "bob", None);
  live(&mut app, "0000c2", "frank", None);
  live(&mut app, "0000c3", "me_dev", None);
  live(&mut app, "0000c4", "frank", Some("0000a1"));
  assert!(shown(&app, "0000c1"), "a followed post");
  assert!(!shown(&app, "0000c2"), "a stranger's post is the feed's, not the chat's");
  assert!(shown(&app, "0000c3"), "your own");
  assert!(!shown(&app, "0000c4"), "a stranger's reply, even in a thread you follow");
  // each kind has its switch
  app.set.feed_op = false;
  live(&mut app, "0000c5", "bob", None);
  assert!(!shown(&app, "0000c5"), "posts off");
  app.set.feed_re = false;
  live(&mut app, "0000c6", "bob", Some("0000a2"));
  assert!(!shown(&app, "0000c6"), "replies off");
  app.set.feed_re = true;
  live(&mut app, "0000c7", "bob", Some("0000a2"));
  assert!(shown(&app, "0000c7"), "replies on");
  // an anonymous post is never one
  let anon = parse(&json!({"base36_id": "0000c8", "username": "Anonymous", "user_id": "9", "content": "x",
    "user_color": "#ff0000", "created_at": "2026-11-05T00:00:00Z", "is_anonymous": true}))
  .unwrap();
  app.feed.set_follows(vec!["bob".into(), "anonymous".into()]);
  app.on_net(NetEvent::FeedLive(anon));
  assert!(!shown(&app, "0000c8"), "anonymous");
}

// the room is joined for the inline rows with the feed tab put away, and its list takes nothing then
#[test]
fn the_feed_list_takes_nothing_while_its_tab_is_put_away() {
  let (mut app, _asked, _) = boot();
  app.set.show(Kind::Feed, false);
  app.fix_active();
  app.on_net(NetEvent::FeedLive(post("0000d1", "bob", None)));
  assert!(app.feed.posts.iter().all(|p| &*p.id != "0000d1"), "not in the list");
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  assert!(app.tabs[chat].view.msgs().any(|m| &*m.id == "0000d1"), "in the chat");
}

// a reply on an inline row points /re at that post's thread and starts it in the box
#[test]
fn reply_on_an_inline_post_row_answers_its_thread() {
  let (mut app, _asked, _) = boot();
  app.on_net(NetEvent::FeedLive(post("0000e1", "bob", Some("0000a1"))));
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  app.select(chat);
  app.redraw();
  let h = app.chat_area().h;
  let res = &mut app.res;
  assert!(app.tabs[chat].view.select_id("0000e1", res, h));
  app.reply_to(None);
  assert_eq!(app.feed.last_op().as_deref(), Some("0000a1"), "its thread's root");
  assert!(app.reply.is_none(), "not a platform reply");
  assert_eq!(app.line.text, "/re ");
  // a newer [OP] heard takes the answer back
  app.on_net(NetEvent::FeedLive(post("0000e2", "bob", None)));
  assert_eq!(app.feed.last_op().as_deref(), Some("0000e2"));
}

// a room's bttv set changed: the frame wakes that one set's read and no other, the read's answer lands in the room, and
// the half-typed line (text, caret) and a chat scrolled up away from the newest line stay exactly where they were
#[tokio::test]
async fn a_room_emote_frame_reads_one_set_and_leaves_the_box_and_the_scroll_alone() {
  use crate::emotes::{Emote, Provider};
  use crate::model::message::{Message, Platform};
  use crate::net::retry;
  use futures_util::FutureExt;
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["fo_nudgeroom".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(420, 400);
  for i in 0..60 {
    let mut m = Message::system(i, Platform::Twitch, format!("line {i}"));
    m.id = format!("id{i}").into();
    app.tabs[app.active].chat().push(m);
  }
  app.redraw();
  app.tabs[app.active].view.scroll_by(300, &mut app.res);
  app.redraw();
  app.line.insert("half a lin");
  let (text, cursor, scroll) = (app.line.text.clone(), app.line.cursor, app.tabs[app.active].view.scroll_px());
  assert!(scroll > 0, "scrolled up");

  let (bttv, ffz) = (retry::wake_of("twitch:fo_nudgeroom:bttv"), retry::wake_of("twitch:fo_nudgeroom:ffz"));
  frame(
    &mut app,
    json!({"type": "channel-emotes:changed", "platform": "twitch", "channel": "fo_nudgeroom", "provider": "bttv"}),
  );
  assert!(bttv.notified().now_or_never().is_some(), "that set's read is woken");
  assert!(ffz.notified().now_or_never().is_none(), "the room's other set is not");

  // what the woken read brings: the room's new set
  let e = Emote {
    url: "https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x.webp".into(),
    w: 28,
    h: 28,
    zero_width: false,
    season: None,
    cw: 0,
  };
  app.on_net(NetEvent::Emotes(Some("fo_nudgeroom".into()), Provider::Bttv, [("OMEGALUL".into(), e)].into()));
  app.redraw();
  assert_eq!((app.line.text.as_str(), app.line.cursor), (text.as_str(), cursor), "the box is as it was");
  assert_eq!(app.tabs[app.active].view.scroll_px(), scroll, "the chat did not move");
}

// the live frame of a post whose scan is still running: the file is left out, the box says it is being checked
fn held_frame(id: &str) -> crate::model::post::Post {
  parse(
    &json!({"base36_id": id, "username": "bob", "user_id": "9", "content": "look", "created_at": "2026-12-31T00:00:00Z",
    "has_media": true, "media": [], "media_url": null, "thumbnail_url": null, "media_held": ["scan_pending"],
    "moderation_pending": true}),
  )
  .unwrap()
}

fn media_asks(asked: &mut Asked) -> Vec<Box<str>> {
  sent(asked)
    .into_iter()
    .filter_map(|c| match c {
      Cmd::Social(crate::net::social::Cmd::MediaScanned { id }) => Some(id),
      _ => None,
    })
    .collect()
}

fn box_of(app: &App, id: &str) -> crate::model::message::Pic {
  let p = app.feed.find(id).unwrap();
  crate::model::post::pic(p, true, app.feed.reveal(id)).unwrap()
}

const ANSWER: &str = r#"{"media":[{"id":1,"type":"image","url":"https://heatsync.org/uploads/a.webp","thumbnail_url":null,"width":800,"height":600}],"media_url":"https://heatsync.org/uploads/a.webp","media_type":"image","media_width":800,"media_height":600}"#;

fn answer() -> Box<[crate::model::post::Media]> {
  crate::model::post::media_of(&serde_json::from_str(ANSWER).unwrap())
}

#[test]
fn an_approved_post_whose_file_the_frame_left_out_is_fetched_once_and_fills_every_copy() {
  let (mut app, mut asked, _) = boot();
  app.feed.posts = vec![held_frame("0000b1")];
  app.feed.thread = Some(crate::model::feed::Thread {
    id: "0000b1".into(),
    op: Some(held_frame("0000b1")),
    replies: vec![],
    loading: false,
    error: false,
    focus: None,
  });
  app.feed_show();
  // while the scan runs: the box says being checked, no show to press, nothing asked
  let b = box_of(&app, "0000b1");
  assert_eq!(b.hidden.as_deref(), Some("[media hidden — being checked]"));
  assert!(b.button.is_none() && b.items.is_empty());
  assert!(media_asks(&mut asked).is_empty());
  // approved: one fetch, in the background, and the box still says being checked (not a show button)
  frame(&mut app, json!({"type": "message:approved", "id": "0000b1"}));
  assert_eq!(media_asks(&mut asked), vec![Box::<str>::from("0000b1")]);
  assert_eq!(app.feed.reveal("0000b1"), Some(crate::model::post::Reveal::Waiting));
  let b = box_of(&app, "0000b1");
  assert_eq!(b.hidden.as_deref(), Some("[media hidden — being checked]"));
  assert!(b.button.is_none(), "no show to press while the fetch is out");
  // the same word again (a second socket, a replay) asks for nothing more
  frame(&mut app, json!({"type": "message:approved", "id": "0000b1"}));
  assert!(media_asks(&mut asked).is_empty());
  // the answer: every copy takes the files, the box is gone, the size the server named rides with the picture
  app.on_net(NetEvent::Media { id: "0000b1".into(), res: Ok(answer()) });
  let all = [app.feed.posts[0].clone(), app.feed.thread.as_ref().unwrap().op.clone().unwrap()];
  for p in &all {
    assert_eq!(p.media.len(), 1, "every copy has the picture");
  }
  let b = box_of(&app, "0000b1");
  assert!(b.hidden.is_none() && b.button.is_none(), "the picture is in place, no box and no button");
  assert_eq!(b.items.len(), 1);
  assert_eq!(b.items[0].2, (800, 600), "its size is known before it decodes");
  assert!(media_asks(&mut asked).is_empty(), "one fetch in all");
}

// the whole road, from the socket's own frames: the live frame, the scan's word, the file's answer. the chat line
// the post made (its [img] tag) has nothing to peek while it is checked, and peeks the picture once it lands
#[test]
fn the_chat_line_of_a_held_live_post_peeks_the_picture_once_it_lands() {
  let (mut app, mut asked, _) = boot();
  let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
  let peek = |app: &App| {
    let m = app.tabs[chat].view.msgs().find(|m| &*m.id == "0000b6").expect("the post is a chat line, not dropped");
    m.x.as_ref().and_then(|x| x.pic.as_ref()).map(|p| (p.tag.to_string(), p.peek.as_deref().map(str::to_string)))
  };
  frame(
    &mut app,
    json!({"type": "new-message", "data": {"base36_id": "0000b6", "username": "bob", "user_id": "9",
      "content": "look", "created_at": "2026-12-31T00:00:00Z", "is_op": true, "has_media": true, "media": [],
      "media_url": null, "thumbnail_url": null, "media_held": ["scan_pending"], "moderation_pending": true}}),
  );
  assert_eq!(peek(&app), Some(("[img]".to_string(), None)), "checked: the tag, nothing to peek yet");
  frame(&mut app, json!({"type": "message:approved", "id": "0000b6"}));
  assert_eq!(media_asks(&mut asked), vec![Box::<str>::from("0000b6")]);
  app.on_net(NetEvent::Media { id: "0000b6".into(), res: Ok(answer()) });
  assert_eq!(
    peek(&app),
    Some(("[img]".to_string(), Some("https://heatsync.org/uploads/a.webp".to_string()))),
    "the chat line peeks the picture that landed"
  );
}

#[test]
fn a_fetch_that_fails_leaves_a_box_with_a_button_and_a_gone_post_loses_its_box() {
  for (status, want) in [(500, "retry"), (0, "retry"), (403, "log in as an adult to view")] {
    let (mut app, mut asked, _) = boot();
    app.feed.posts = vec![held_frame("0000b2")];
    frame(&mut app, json!({"type": "message:approved", "id": "0000b2"}));
    assert_eq!(media_asks(&mut asked).len(), 1);
    app.on_net(NetEvent::Media { id: "0000b2".into(), res: Err(status) });
    assert_eq!(box_of(&app, "0000b2").button.as_deref(), Some(want), "{status}");
    // the button asks again by the same road a pressed show does
    assert_eq!(app.feed.toggle_reveal("0000b2").as_deref(), Some("0000b2"));
  }
  let (mut app, _asked, _) = boot();
  app.feed.posts = vec![held_frame("0000b3")];
  frame(&mut app, json!({"type": "message:approved", "id": "0000b3"}));
  app.on_net(NetEvent::Media { id: "0000b3".into(), res: Err(404) });
  assert!(crate::model::post::pic(app.feed.find("0000b3").unwrap(), true, app.feed.reveal("0000b3")).is_none());
}

#[test]
fn a_flag_or_the_posters_own_copy_asks_for_nothing() {
  let (mut app, mut asked, _) = boot();
  // flagged: held by its category, the box a post that arrived flagged wears, not "being checked" for ever
  app.feed.posts = vec![held_frame("0000b4")];
  frame(&mut app, json!({"type": "message:flagged", "id": "0000b4", "categories": ["nsfw"]}));
  assert!(media_asks(&mut asked).is_empty());
  let p = app.feed.find("0000b4").unwrap();
  assert_eq!(p.cats.as_ref(), ["nsfw".into()]);
  assert!(!p.pending);
  let arrived = parse(&json!({"base36_id": "0000b4", "username": "bob", "user_id": "9", "content": "look",
    "created_at": "2026-12-31T00:00:00Z", "has_media": true, "media": [], "media_held": ["nsfw"]}))
  .unwrap();
  assert_eq!(box_of(&app, "0000b4"), crate::model::post::pic(&arrived, true, None).unwrap());
  // the poster's own copy has its file from the post itself: approval only clears the flag
  let mut own = held_frame("0000b5");
  own.cats = Box::new([]);
  own.media = answer();
  own.withheld = false;
  app.feed.posts = vec![own];
  frame(&mut app, json!({"type": "message:approved", "id": "0000b5"}));
  assert!(media_asks(&mut asked).is_empty());
  assert!(!app.feed.find("0000b5").unwrap().pending);
  assert_eq!(app.feed.find("0000b5").unwrap().media.len(), 1);
}

// the site's contract for your own emote set: `emote:removed {slot, name, hash?, ver?}`, `emotes:ver {ver}` after every
// connect. every new field is optional; the frames below are exactly what the server sends
#[test]
fn your_emote_set_follows_the_version_the_server_says() {
  let (mut app, mut asked, _) = boot();
  sent(&mut asked);
  let own = |c: &Cmd| matches!(c, Cmd::Sender(77, Some(_)));
  let reads = |asked: &mut _| sent(asked).iter().filter(|c| own(c)).count();
  // the first frame of a run: nothing held yet, one read, and that version is held
  frame(&mut app, json!({"type": "emotes:ver", "ver": 4}));
  assert_eq!(reads(&mut asked), 1);
  // the same version after a reconnect: no request
  app.on_net(NetEvent::HsUp);
  assert!(app.ver_wait.is_some());
  sent(&mut asked);
  frame(&mut app, json!({"type": "emotes:ver", "ver": 4}));
  assert_eq!(reads(&mut asked), 0, "unchanged: nothing is asked");
  assert!(app.ver_wait.is_none(), "and the wait is over");
  // it moved while the socket was down: one read
  app.on_net(NetEvent::HsUp);
  sent(&mut asked);
  frame(&mut app, json!({"type": "emotes:ver", "ver": 6}));
  assert_eq!(reads(&mut asked), 1);
  // zero is a version: the same zero is nothing
  app.own_ver = Some(0);
  frame(&mut app, json!({"type": "emotes:ver", "ver": 0}));
  assert_eq!(reads(&mut asked), 0);
  // a frame that left it out cannot be compared: one read
  frame(&mut app, json!({"type": "emotes:ver"}));
  assert_eq!(reads(&mut asked), 1);
  // a single removal never sets the held version (only a frame does)
  app.own_ver = Some(6);
  frame(&mut app, json!({"type": "emote:removed", "slot": 1, "name": "Pog", "hash": "ab", "ver": 9}));
  assert_eq!(app.own_ver, Some(6));
  assert_eq!(reads(&mut asked), 1, "the removal reads the set");
  // signed out: nothing
  app.me = None;
  frame(&mut app, json!({"type": "emotes:ver", "ver": 99}));
  assert_eq!(reads(&mut asked), 0);
}

#[test]
fn a_reconnect_with_no_emotes_ver_reads_the_set_once_after_the_wait() {
  let (mut app, mut asked, _) = boot();
  app.own_ver = Some(4);
  app.on_net(NetEvent::HsUp);
  sent(&mut asked);
  let due = app.ver_wait.expect("waiting");
  assert!(app.pushed_due().is_some_and(|t| t <= due));
  app.pushed_tick(due - Duration::from_millis(1));
  assert!(sent(&mut asked).is_empty(), "not yet");
  app.pushed_tick(due);
  let got = sent(&mut asked);
  assert_eq!(got.iter().filter(|c| matches!(c, Cmd::Sender(77, Some(_)))).count(), 1);
  app.pushed_tick(due + Duration::from_secs(60));
  assert!(sent(&mut asked).is_empty(), "once");
}

// the read of your own set says its own counter (the batch answer's `vers` map, by twitch id): that, not the last
// frame, is held; a frame with another number reads once under `&v=<ver>`
#[test]
fn the_counter_a_read_of_your_own_set_comes_back_with_is_the_one_held() {
  let (mut app, mut asked, _) = boot();
  sent(&mut asked);
  // an older server (no `vers`): the frame's version stands in, and the read goes under it
  frame(&mut app, json!({"type": "emotes:ver", "ver": 4}));
  assert_eq!(app.own_ver, Some(4));
  assert!(matches!(sent(&mut asked).as_slice(), [Cmd::Sender(77, Some(v))] if &**v == "4"));
  // a server with `vers`: somebody else's counter is not ours, yours is held
  app.on_net(NetEvent::SetVers(vec![(5, 99)]));
  assert_eq!(app.own_ver, Some(4));
  app.on_net(NetEvent::SetVers(vec![(5, 99), (77, 6)]));
  assert_eq!(app.own_ver, Some(6));
  // so the next connect's frame says the same thing and asks nothing
  app.on_net(NetEvent::HsUp);
  sent(&mut asked);
  frame(&mut app, json!({"type": "emotes:ver", "ver": 6}));
  assert!(sent(&mut asked).iter().all(|c| !matches!(c, Cmd::Sender(77, Some(_)))));
  // and another number reads once, under its own number
  frame(&mut app, json!({"type": "emotes:ver", "ver": 8}));
  assert!(matches!(sent(&mut asked).as_slice(), [Cmd::Sender(77, Some(v))] if &**v == "8"));
  // signed out: nothing is held
  app.me = None;
  app.on_net(NetEvent::SetVers(vec![(77, 9)]));
  assert_eq!(app.own_ver, Some(8), "nobody's to keep; cleared at sign-out");
}
