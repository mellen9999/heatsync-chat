use super::*;

// close 4001 = bad token (contract.md); every other close, and none, is a plain reconnect
#[test]
fn only_4001_is_a_bad_token() {
  assert!(matches!(closed(Some(4001)), End::BadToken));
  assert!(matches!(closed(Some(1000)), End::Reconnect));
  assert!(matches!(closed(Some(4000)), End::Reconnect));
  assert!(matches!(closed(None), End::Reconnect));
}

// every push frame is read into one event, and a hostile or short one into none
#[test]
fn push_frames_become_events_and_bad_ones_become_nothing() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  let e = got(json!({"type": "profile:color", "userId": "1", "usernames": ["A"], "color": "#00ff00"}));
  assert!(matches!(e.as_slice(), [NetEvent::ProfileColor(c)] if *c.names == ["a".into()]));
  assert!(got(json!({"type": "profile:color", "userId": "1", "usernames": ["A"], "color": "green"})).is_empty());
  assert!(
    matches!(got(json!({"type": "message:hidden", "id": "4a"})).as_slice(), [NetEvent::PostHidden(i)] if &**i == "4a")
  );
  assert!(matches!(
    got(json!({"type": "message-deleted", "message_id": "4a"})).as_slice(),
    [NetEvent::PostDeleted(i)] if &**i == "4a"
  ));
  assert!(got(json!({"type": "message:hidden", "id": "4a4a4a4a4a"})).is_empty(), "an id past 8 is no id");
  assert!(matches!(
    got(json!({"type": "message-edited", "message_id": "4a", "content": "x"})).as_slice(),
    [NetEvent::PostEdited(_)]
  ));
  assert!(matches!(
    got(json!({"type": "message-updated", "base36_id": "4a", "reply_count": 2})).as_slice(),
    [NetEvent::PostMeta(_)]
  ));
  assert!(matches!(
    got(json!({"type": "message:approved", "id": "4a"})).as_slice(),
    [NetEvent::PostModerated(_, pushed::Mod::Approved)]
  ));
  assert!(matches!(
    got(json!({"type": "message:flagged", "id": "4a", "categories": ["nsfw"]})).as_slice(),
    [NetEvent::PostModerated(_, pushed::Mod::Flagged(_))]
  ));
  // another copy saved a mod panel, or changed a note: a bare signal naming which, nothing else read
  assert!(matches!(
    got(json!({"type": "mod:panel-changed", "panel": "blocked-terms"})).as_slice(),
    [NetEvent::ModPanel(pushed::Panel::BlockedTerms)]
  ));
  assert!(got(json!({"type": "mod:panel-changed", "panel": "nope"})).is_empty());
  assert!(matches!(
    got(json!({"type": "you:changed", "what": "notes", "id": "42"})).as_slice(),
    [NetEvent::NoteChanged(i)] if &**i == "42"
  ));
  assert!(got(json!({"type": "you:changed", "what": "tags"})).is_empty(), "no screen for the followed tags here");
  for (ty, ask) in [
    ("follows:changed", Ask::Follows),
    ("emote:blocked", Ask::EmoteBlocks),
    ("emote:unblocked", Ask::EmoteBlocks),
    ("emote:blocks-cleared", Ask::EmoteBlocks),
    ("user:blocked", Ask::Blocks),
    ("user:unblocked", Ask::Blocks),
    ("mention-rules:changed", Ask::MentionRules),
    ("own-name:changed", Ask::OwnName),
  ] {
    assert!(matches!(got(json!({"type": ty})).as_slice(), [NetEvent::Refetch(a)] if *a == ask), "{ty}");
  }
  // the site's settings frame carries one thing this app keeps: your favorite emotes, cleaned as they are read
  let favs = json!({"type": "site-settings:patch", "ts": 1, "patches": {"showNamePaints": "off", "emoteFavorites": [
    {"name": "Pog", "url": "https://cdn.7tv.app/emote/A/2x.webp"}, {"name": "", "url": "x"}, 7]}});
  assert!(matches!(got(favs).as_slice(), [NetEvent::Favorites(l)] if l.len() == 1 && &*l[0].name == "Pog"));
  assert!(
    matches!(got(json!({"type": "site-settings:patch", "patches": {"emoteFavorites": []}})).as_slice(), [NetEvent::Favorites(l)] if l.is_empty()),
    "the last one unpinned elsewhere is an empty list, not no news"
  );
  // the phone's "hide events from <channel>" (or any other copy saving the lists): read them again
  for key in ["followEventChannels", "followEventGames"] {
    let frame =
      json!({"type": "site-settings:patch", "ts": 1, "patches": {key: {"mode": "all", "list": ["gamesdonequick"]}}});
    assert!(matches!(got(frame).as_slice(), [NetEvent::Refetch(a)] if *a == Ask::EventLists), "{key}");
  }
  for other in [
    json!({"type": "site-settings:patch", "patches": {"showNamePaints": "off"}}),
    json!({"type": "site-settings:patch", "patches": {"emoteFavorites": "x"}}),
    json!({"type": "site-settings:patch"}),
  ] {
    assert!(got(other).is_empty(), "any other site setting is not this app's");
  }
  // a tab read on another client: its entry id and a real time, nothing else
  assert!(matches!(
    got(json!({"type": "tabseen:update", "tab": "x-q", "at": 1_760_000_000_000u64})).as_slice(),
    [NetEvent::TabSeen(t, 1_760_000_000_000)] if &**t == "x-q"
  ));
  for bad in [
    json!({"type": "tabseen:update"}),
    json!({"type": "tabseen:update", "tab": "x-q"}),
    json!({"type": "tabseen:update", "tab": "", "at": 5}),
    json!({"type": "tabseen:update", "tab": "x-q", "at": "5"}),
    json!({"type": "tabseen:update", "tab": "x-q", "at": -5}),
  ] {
    assert!(got(bad.clone()).is_empty(), "{bad}");
  }
  // a rule match: checked, bounded, and nothing at all when it lacks what a row needs
  let hit = json!({"type": "mention:rule-match", "data": {"ruleId": 3, "pattern": "gg", "channel": "Fo_one",
    "platform": "twitch", "username": "bob", "snippet": "gg wp"}});
  assert!(
    matches!(got(hit.clone()).as_slice(), [NetEvent::RuleHit(h)] if &*h.channel == "fo_one" && &*h.user == "bob")
  );
  for bad in [
    json!({"type": "mention:rule-match"}),
    json!({"type": "mention:rule-match", "data": "x"}),
    json!({"type": "mention:rule-match", "data": {"channel": "a b", "platform": "twitch", "username": "u", "snippet": "s"}}),
    json!({"type": "mention:rule-match", "data": {"channel": "c", "platform": "nope", "username": "u", "snippet": "s"}}),
  ] {
    assert!(got(bad).is_empty());
  }
  assert!(matches!(got(json!({"type": "notifications:read", "unread": -1})).as_slice(), [NetEvent::Unread(0)]));
  assert!(got(json!({"type": "notifications:read"})).is_empty());
  assert!(matches!(
    got(json!({"type": "bookmarks:changed", "id": "4a", "on": true})).as_slice(),
    [NetEvent::Bookmark(_, true)]
  ));
  assert!(got(json!({"type": "bookmarks:changed", "id": "4a"})).is_empty());
  assert!(matches!(
    got(json!({"type": "vote:mine", "message_id": "4a", "voted": true, "score": 2})).as_slice(),
    [NetEvent::VoteMine(id, true)] if &**id == "4a"
  ));
  assert!(got(json!({"type": "vote:mine", "message_id": "4a", "voted": "yes"})).is_empty());
  assert!(matches!(
    got(json!({"type": "user_settings:update", "plus": false, "ts": 1})).as_slice(),
    [NetEvent::PlusMoved]
  ));
  // the older single nsfw switch is the site's own; a category switch is ours, and rides with plus
  assert!(got(json!({"type": "user_settings:update", "show_nsfw_emotes": true, "ts": 1})).is_empty());
  assert!(matches!(
    got(json!({"type": "user_settings:update", "show_gore_emotes": true, "plus": true, "ts": 1})).as_slice(),
    [NetEvent::ContentPrefs(p), NetEvent::PlusMoved] if p.as_slice() == [(crate::heatsync::content::Cat::Violence, crate::heatsync::content::Half::Emotes, true)]
  ));
  // the frame cap (MAX_FRAME) keeps oversized text out before this point; a long name or edit is cut here
  let long = "x".repeat(100_000);
  assert!(got(json!({"type": "profile:color", "userId": "1", "usernames": [long], "color": "#00ff00"})).is_empty());
  let e = got(json!({"type": "message-edited", "message_id": "4a", "content": "y".repeat(100_000)}));
  assert!(matches!(e.as_slice(), [NetEvent::PostEdited(e)] if e.text.len() <= 4000));
}

#[test]
fn a_notification_frame_is_checked_and_an_inbox_look_is_heard() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  // the envelope's type is the event name; the kind is the notification's own
  let v =
    json!({"type": "notification:new", "kind": "reply", "message_id": "ab12", "content": "yo", "parent_is_op": false});
  dispatch(&v, &mut st, &out);
  let Ok(NetEvent::Notif(it)) = rx.try_recv() else { panic!("no notification") };
  assert_eq!((it.post.as_deref(), &*it.text), (Some("ab12"), "replied to your reply: yo"));
  // nothing usable, or hostile: nothing reaches the app
  for bad in [json!({"type": "notification:new"}), json!({"type": "notification:new", "kind": 7, "content": 7})] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_recv().is_err());
  dispatch(&json!({"type": "seen:update", "surface": "inbox", "at": 1_700_000_000_000i64}), &mut st, &out);
  assert!(rx.try_recv().is_err(), "the site's dm inbox time is not the notifications'");
}

#[test]
fn a_followed_channel_going_live_is_a_stream_line() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.gate.start(0);
  let v =
    json!({"type": "follow:stream:online", "platform": "twitch", "channel": "En_demo1", "game": "Chess", "title": "x"});
  assert!(dispatch(&v, &mut st, &out).is_none());
  // the followed list hears it first, then the chat gets its line
  let Ok(NetEvent::FollowChange(c)) = rx.try_recv() else { panic!("no list change") };
  assert_eq!((&*c.key, &*c.game, &*c.name), ("en_demo1", "Chess", ""));
  let Ok(NetEvent::Stream(l)) = rx.try_recv() else { panic!("no line") };
  assert_eq!((&*l.channel, &*l.text), ("en_demo1", "[en_demo1] ◆ went live — Chess"));
  // the room reporting the same go-live is the same line: not shown twice
  apply(&mut st, Cmd::Join(Platform::Twitch, "en_demo1".into()));
  let room = json!({"type": "stream:online", "platform": "twitch", "channel": "en_demo1", "game": "Chess"});
  dispatch(&room, &mut st, &out);
  assert!(rx.try_recv().is_err());
  // a followed go-live inside the connect window (heatsync's catch-up of ones you just missed) still
  // shows; one for a channel you have a tab for is left to its room: the list hears it, the chat doesn't
  let mut st = State::default();
  st.gate.start(crate::util::time::now_ms());
  dispatch(&v, &mut st, &out);
  let got: Vec<_> = rx.try_iter().collect();
  assert!(got.iter().any(|e| matches!(e, NetEvent::Stream(_))), "the catch-up is not held");
  apply(&mut st, Cmd::Join(Platform::Twitch, "other".into()));
  let tabbed = json!({"type": "follow:stream:online", "platform": "twitch", "channel": "other", "game": "Chess"});
  dispatch(&tabbed, &mut st, &out);
  let got: Vec<_> = rx.try_iter().collect();
  assert!(got.iter().any(|e| matches!(e, NetEvent::FollowChange(_))));
  assert!(!got.iter().any(|e| matches!(e, NetEvent::Stream(_))), "its room speaks for it");
}

// the frame heatsync sent for a followed channel's first game (no previous one): held for the go-live that may
// ride with it, then a line for every chat tab, whether or not you have a tab for that channel
#[test]
fn a_followed_first_game_switch_is_held_then_a_stream_line() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let v = json!({"type": "follow:stream:update", "platform": "twitch", "channel": "GamesDoneQuick",
    "game": "Super Metroid", "title": "t", "prevGame": "", "prevTitle": ""});
  assert!(dispatch(&v, &mut st, &out).is_none());
  let got: Vec<_> = rx.try_iter().collect();
  assert!(!got.iter().any(|e| matches!(e, NetEvent::Stream(_))), "held for its twin");
  let due = st.gate.next_due().expect("the wait is timed");
  assert!(st.gate.due(due - 1).is_empty());
  let lines = st.gate.due(due);
  assert_eq!(lines.len(), 1);
  assert_eq!(&*lines[0].text, "[gamesdonequick] ◆ switched — Super Metroid");
  assert_eq!(lines[0].tone, stream_events::Tone::Switch);
}

// a real switch of a followed channel (a game before it): a line once its short wait for a go-live twin is up, and
// again inside a minute is the same news
#[test]
fn a_followed_real_game_switch_is_a_stream_line_after_the_wait_for_a_go_live_twin() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.gate.start(0);
  let v = json!({"type": "follow:stream:update", "platform": "twitch", "channel": "MrLammasc",
    "game": "Diablo II: Resurrected", "title": "t", "prevGame": "Just Chatting", "prevTitle": "t"});
  assert!(dispatch(&v, &mut st, &out).is_none());
  assert!(!rx.try_iter().any(|e| matches!(e, NetEvent::Stream(_))), "held for a go-live it could echo");
  let due = st.gate.next_due().expect("the wait is timed");
  let lines = st.gate.due(due);
  assert_eq!(lines.len(), 1);
  assert_eq!(&*lines[0].text, "[mrlammasc] ◆ switched — Diablo II: Resurrected");
  assert_eq!(lines[0].tone, stream_events::Tone::Switch);
  dispatch(&v, &mut st, &out);
  assert!(st.gate.due(due + 5_000).is_empty(), "the same switch twice is one line");
}

// a category set before going live, read off the channel's own page by a device with no heatsync login: a line even
// for a channel with a tab open (its room is not live, so it says nothing); the server's own frame for that channel
// is still left to the room
#[test]
fn a_switch_read_off_the_channels_page_is_a_line_even_with_a_tab_open() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.gate.start(0);
  apply(&mut st, Cmd::Join(Platform::Twitch, "dansgaming".into()));
  let frame = |by: bool, game: &str, prev: &str| {
    let mut v = json!({"type": "follow:stream:update", "platform": "twitch", "channel": "dansgaming",
      "game": game, "title": "t", "prevGame": prev});
    if by {
      v["by"] = json!("channel");
    }
    v
  };
  dispatch(&frame(false, "Elden Ring", "Just Chatting"), &mut st, &out);
  assert!(!rx.try_iter().any(|e| matches!(e, NetEvent::Stream(_))), "the server's frame for a tab is the room's");
  dispatch(&frame(true, "Elden Ring", "Just Chatting"), &mut st, &out);
  let mut lines: Vec<_> =
    rx.try_iter().filter_map(|e| if let NetEvent::Stream(l) = e { Some(l) } else { None }).collect();
  lines.extend(st.gate.due(crate::util::time::now_ms() + 60_000)); // a switch waits a moment for a go-live twin
  assert_eq!(lines.len(), 1);
  assert_eq!(&*lines[0].text, "[dansgaming] ◆ switched — Elden Ring");
}

#[test]
fn a_frame_user_id_and_color_ride_the_line_and_hostile_ones_are_dropped() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.gate.start(0);
  let mut id = |n: &str, ch: &str, plat: &str| {
    let v = json!({"type": "follow:stream:online", "platform": plat, "channel": ch, "game": "Chess",
      "displayName": "MixedCase", "userId": n, "color": "#ff0000"});
    dispatch(&v, &mut st, &out);
    rx.try_iter()
      .find_map(|e| if let NetEvent::Stream(l) = e { Some(l) } else { None })
      .map(|l| (l.user_id, l.color, l.name))
  };
  let got = id("12345", "aaa", "twitch").unwrap();
  assert_eq!((got.0.as_deref(), got.1, &*got.2), (Some("12345"), Some(0xff0000), "aaa"));
  assert_eq!(id("77", "bbb", "kick").unwrap().0.as_deref(), Some("77"));
  for bad in ["12a", "kick_5", "yt_UCabcdefghijklmnopqrstuv", "", "0", &"9".repeat(25), "-1"] {
    assert_eq!(id(bad, &format!("c{}", bad.len()), "twitch").unwrap().0, None, "{bad}");
  }
  assert_eq!(
    super::stream_events::user_id(Platform::Youtube, Some(&json!("UCabcdefghijklmnopqrstuv"))).as_deref(),
    Some("UCabcdefghijklmnopqrstuv")
  );
  assert_eq!(super::stream_events::user_id(Platform::Youtube, Some(&json!("UCshort"))), None);
  assert_eq!(super::stream_events::user_id(Platform::Twitch, Some(&json!(5))), None);
}

#[test]
fn follow_history_keeps_recent_switched_and_offline_rows_only() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let now = crate::util::time::now_ms();
  let row = |ty: &str, ago: i64| {
    json!({"type": ty, "platform": "twitch", "channel": "En_demo1", "game": "Chess", "prevGame": "Go",
    "time": now - ago, "color": "#00ff00", "userId": "99"})
  };
  let rows = vec![
    row("follow:stream:update", 60_000),
    row("follow:stream:offline", 120_000),
    row("follow:stream:online", 30_000),
    row("follow:stream:update", 20 * 60_000),
    json!({"type": "follow:stream:offline", "platform": "youtube", "channel": "x", "time": now}),
    json!(7),
  ];
  dispatch(&json!({"type": "follow:history", "events": rows}), &mut st, &out);
  let Ok(NetEvent::StreamHistory(got)) = rx.try_recv() else { panic!("no history") };
  let got: Vec<_> = got.iter().map(|(t, l)| (now - t, &*l.text, l.color, l.user_id.as_deref())).collect();
  assert_eq!(got.len(), 2);
  assert!(got[0].0 >= 120_000 && got[1].0 >= 60_000, "oldest first, at their own times");
  assert_eq!((got[0].1, got[0].2, got[0].3), ("[en_demo1] ◆ went offline", Some(0x00ff00), Some("99")));
  assert_eq!(got[1].1, "[en_demo1] ◆ switched — Chess");
  // bounded: 200 rows are read, no more
  let many: Vec<_> = (0..500).map(|_| row("follow:stream:offline", 1000)).collect();
  dispatch(&json!({"type": "follow:history", "events": many}), &mut st, &out);
  let Ok(NetEvent::StreamHistory(got)) = rx.try_recv() else { panic!("no history") };
  assert_eq!(got.len(), 200);
}

// the plain `stream:*` of a room is no follow: the list ignores it. the snapshot is bounded and checked
#[test]
fn the_followed_list_hears_follow_frames_and_the_snapshot_only() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.gate.start(0);
  apply(&mut st, Cmd::Join(Platform::Twitch, "en_demo1".into()));
  let room = json!({"type": "stream:online", "platform": "twitch", "channel": "en_demo1", "game": "Chess"});
  dispatch(&room, &mut st, &out);
  assert!(!rx.try_iter().any(|e| matches!(e, NetEvent::FollowChange(_))), "a room's own news is not a follow");
  for bad in [json!({"platform": "twitch", "channel": "a b"}), json!({"platform": "youtube", "channel": "x"})] {
    let mut v = bad;
    v["type"] = json!("follow:stream:offline");
    dispatch(&v, &mut st, &out);
  }
  assert!(rx.try_iter().next().is_none(), "junk makes nothing");
  let many: Vec<_> =
    (0..2000).map(|i| json!({"platform": "twitch", "username": format!("u{i}"), "viewerCount": i})).collect();
  dispatch(&json!({"type": "follow:live:snapshot", "streams": many}), &mut st, &out);
  let Ok(NetEvent::FollowSnapshot(rows)) = rx.try_recv() else { panic!("no snapshot") };
  assert_eq!(rows.len(), crate::model::following::MAX_ROWS);
  for junk in
    [json!({"type": "follow:live:snapshot"}), json!({"type": "follow:live:snapshot", "streams": [1, "x", null]})]
  {
    dispatch(&junk, &mut st, &out);
  }
  assert!(rx.try_recv().is_err(), "no rows, no event");
}

// kick-moderation: a timeout carries its length, a ban none; a junk name is no removal
#[test]
fn a_kick_removal_says_how_long() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let f = |action: &str, user: &str| json!({"type": "kick-moderation", "channel": "x_q", "action": action, "username": user, "durationSec": 300});
  let got = |rx: &std::sync::mpsc::Receiver<NetEvent>| match rx.try_recv() {
    Ok(NetEvent::RelayClear { login, penalty, .. }) => Some((login.to_string(), penalty)),
    _ => None,
  };
  dispatch(&f("timeout", "Bob"), &mut st, &out);
  assert_eq!(got(&rx), Some(("bob".into(), Penalty::Timeout(Some(300)))));
  dispatch(&f("ban", "bob"), &mut st, &out);
  assert_eq!(got(&rx), Some(("bob".into(), Penalty::Ban)));
  dispatch(&f("ban", "a b\n"), &mut st, &out);
  assert_eq!(got(&rx), None);
}

// a timeout the frame gives no length for is still a timeout, never a ban; the moderator rides along, cleaned
#[test]
fn a_kick_timeout_with_no_length_is_not_a_ban_and_names_its_moderator() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |frame: Value| {
    dispatch(&frame, &mut st, &out);
    match rx.try_recv() {
      Ok(NetEvent::RelayClear { penalty, by, .. }) => Some((penalty, by.to_string())),
      _ => None,
    }
  };
  let base = |extra: Value| {
    let mut v = json!({"type": "kick-moderation", "channel": "x_q", "action": "timeout", "username": "bob"});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    v
  };
  assert_eq!(got(base(json!({}))), Some((Penalty::Timeout(None), String::new())));
  assert_eq!(got(base(json!({"durationSec": 0}))), Some((Penalty::Timeout(None), String::new())));
  assert_eq!(
    got(base(json!({"durationSec": 60, "moderator": "Mod One"}))),
    Some((Penalty::Timeout(Some(60)), "Mod One".into()))
  );
  assert_eq!(got(base(json!({"action": "ban", "moderator": "mod"}))), Some((Penalty::Ban, "mod".into())));
  // hostile: controls and direction marks go, the length is bounded, a non-string is no name
  let hostile = format!("a\u{202e}b\n\u{0}c{}", "x".repeat(500));
  let (_, by) = got(base(json!({"moderator": hostile}))).unwrap();
  assert!(by.starts_with("abc") && by.len() <= 40 && !by.chars().any(|c| c.is_control() || c == '\u{202e}'));
  assert_eq!(got(base(json!({"moderator": 7}))), Some((Penalty::Timeout(None), String::new())));
}

// a kick unban names the person and the moderator, cleaned; a junk name is no unban, and it is never read as a ban
#[test]
fn a_kick_unban_names_the_person_and_the_moderator() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let f = |user: Value, extra: Value| {
    let mut v = json!({"type": "kick-moderation", "platform": "kick", "channel": "x_q", "action": "unban", "username": user, "timestamp": 1});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    v
  };
  let mut got = |frame: Value| {
    dispatch(&frame, &mut st, &out);
    rx.try_iter().collect::<Vec<_>>()
  };
  let one = got(f(json!("Bob"), json!({"moderator": "Mod One"})));
  assert!(
    matches!(one.as_slice(), [NetEvent::RelayUnban { platform: Platform::Kick, key, login, by }]
      if &**key == "x_q" && &**login == "bob" && &**by == "Mod One"),
    "an unban lifts, it is not a ban"
  );
  let bare = got(f(json!("bob"), json!({})));
  assert!(matches!(bare.as_slice(), [NetEvent::RelayUnban { by, .. }] if by.is_empty()));
  for junk in [json!("a b\n"), json!(""), json!(7), Value::Null] {
    assert!(got(f(junk, json!({}))).is_empty(), "no name drawable, nobody unbanned");
  }
  let hostile = format!("a\u{202e}b\n\u{0}c{}", "x".repeat(500));
  let h = got(f(json!("bob"), json!({"moderator": hostile})));
  assert!(matches!(h.as_slice(), [NetEvent::RelayUnban { by, .. }]
    if by.starts_with("abc") && by.len() <= 40 && !by.chars().any(|c| c.is_control() || c == '\u{202e}')));
}

// kick's room modes that moved: each named mode is one change, in a twitch ROOMSTATE's units, in our rooms only
#[test]
fn a_kick_room_mode_frame_is_the_modes_that_moved() {
  use crate::model::modes::{Mode, Set};
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("kick", "x_q".into()));
  let f = |ch: &str, platform: &str, extra: Value| {
    let mut v = json!({"type": "stream:room-mode", "platform": platform, "channel": ch});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    v
  };
  assert!(
    dispatch(&f("X_Q", "kick", json!({"slow": 3, "subs": true, "emote": false, "followers": 10})), &mut st, &out)
      .is_none()
  );
  let got: Vec<_> = rx.try_iter().collect();
  assert!(matches!(got.as_slice(), [NetEvent::RelayModes { platform: Platform::Kick, key, sets }]
  if &**key == "x_q" && sets == &[
    Set { mode: Mode::Slow, on: Some(3) }, Set { mode: Mode::Subs, on: Some(0) },
    Set { mode: Mode::Emote, on: None }, Set { mode: Mode::Followers, on: Some(10) },
  ]));
  // off: slow 0 and followers -1
  dispatch(&f("x_q", "kick", json!({"slow": 0, "followers": -1})), &mut st, &out);
  let off: Vec<_> = rx.try_iter().collect();
  assert!(matches!(off.as_slice(), [NetEvent::RelayModes { sets, .. }]
    if sets == &[Set { mode: Mode::Slow, on: None }, Set { mode: Mode::Followers, on: None }]));
  // not our room, not kick, a hostile name, no modes, wrong types: nothing
  dispatch(&f("fo_one", "kick", json!({"slow": 3})), &mut st, &out);
  dispatch(&f("x_q", "twitch", json!({"slow": 3})), &mut st, &out);
  dispatch(&f("x q\n", "kick", json!({"slow": 3})), &mut st, &out);
  dispatch(&f("x_q", "kick", json!({})), &mut st, &out);
  dispatch(&f("x_q", "kick", json!({"slow": "3", "subs": 1, "emote": null, "followers": "x"})), &mut st, &out);
  assert!(rx.try_iter().next().is_none());
  // a long wait is bounded
  dispatch(&f("x_q", "kick", json!({"slow": 9_000_000_000_i64, "followers": 9_000_000_000_i64})), &mut st, &out);
  let big: Vec<_> = rx.try_iter().collect();
  assert!(matches!(big.as_slice(), [NetEvent::RelayModes { sets, .. }]
    if sets == &[Set { mode: Mode::Slow, on: Some(86_400) }, Set { mode: Mode::Followers, on: Some(129_600) }]));
  assert!(st.unknown.is_empty(), "read, never an unknown frame");
}

// a kick channel raiding a room is the raid row in that room only, with the raider cleaned and the count bounded
#[test]
fn a_kick_raid_in_is_a_raid_line_in_its_own_room_only() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("kick", "alpha".into()));
  let f = |ch: &str, platform: &str, from: Value, viewers: Value| json!({"type": "stream:raid-in", "platform": platform, "channel": ch, "from": from, "viewers": viewers});
  dispatch(&f("Alpha", "kick", json!("Big\nRaider"), json!(346)), &mut st, &out);
  let got: Vec<_> = rx.try_iter().collect();
  assert!(matches!(got.as_slice(), [NetEvent::Stream(l)]
      if l.tone == stream_events::Tone::Raid && &*l.text == "[alpha] ◆ Big Raider raided in with 346 viewers"));
  dispatch(&f("fo_one", "kick", json!("x"), json!(1)), &mut st, &out);
  dispatch(&f("alpha", "twitch", json!("x"), json!(1)), &mut st, &out);
  dispatch(&f("al pha\n", "kick", json!("x"), json!(1)), &mut st, &out);
  dispatch(&f("alpha", "kick", json!(""), json!(1)), &mut st, &out);
  dispatch(&f("alpha", "kick", Value::Null, json!(1)), &mut st, &out);
  assert!(rx.try_iter().next().is_none(), "not our room, not kick, no raider are nothing");
  assert!(st.unknown.is_empty());
}

// a kick delete names the line, never a person: it greys that line, and a junk or missing id removes nothing
#[test]
fn a_kick_delete_names_the_line() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let del = |id: Value| json!({"type": "kick-moderation", "channel": "x_q", "action": "delete", "messageId": id, "timestamp": 1});
  dispatch(&del(json!("0b1c-uuid")), &mut st, &out);
  match rx.try_recv() {
    Ok(NetEvent::RelayDelete { key, id, .. }) => assert_eq!((&*key, &*id), ("x_q", "0b1c-uuid")),
    _ => panic!("no delete"),
  }
  for junk in [json!("a b"), json!(""), json!(7), Value::Null] {
    dispatch(&del(junk), &mut st, &out);
  }
  assert!(rx.try_recv().is_err(), "nothing to grey, nobody removed");
}

#[test]
fn the_heat_push_becomes_scores_by_login_and_a_bad_one_is_dropped() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let f = json!({"type": "user:heat_batch_update", "updates": [
    {"username": "Bob", "userHeat": 120, "op": 1, "re": 2}, {"username": "bad name", "userHeat": 5}, {"userHeat": 9}, 7]});
  dispatch(&f, &mut st, &out);
  let Ok(NetEvent::Heat(got)) = rx.try_recv() else { panic!("no heat") };
  assert_eq!(got, vec![("bob".into(), 120)]);
  dispatch(&json!({"type": "user:heat_batch_update", "updates": "x"}), &mut st, &out);
  dispatch(&json!({"type": "user:heat_batch_update"}), &mut st, &out);
  assert!(rx.try_recv().is_err(), "nothing readable: nothing sent");
}

#[test]
fn a_live_grid_broadcast_for_a_channel_without_a_tab_is_dropped() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.gate.start(0);
  let grid = json!({"type": "stream:online", "platform": "twitch", "channel": "zbra", "game": "Overwatch"});
  dispatch(&grid, &mut st, &out);
  assert!(rx.try_recv().is_err(), "not followed, not tabbed: no line");
  apply(&mut st, Cmd::Join(Platform::Twitch, "zbra".into()));
  dispatch(&grid, &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Stream(_))), "its own tab still hears it");
}

// the relay names the video once, on the frame; its lines carry none of their own. a live line, a backlog line and a
// frame with a video id of no shape: the first two take the frame's, the last keeps no link
#[test]
fn a_youtube_frame_gives_its_video_to_the_lines_that_name_none() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  apply(&mut st, Cmd::YtSub("@Chan".into()));
  let frame = |extra: serde_json::Value| {
    let mut f = json!({"type": "youtube:chat", "channelId": "@chan", "videoId": "dQw4w9WgXcQ",
      "messages": [{"id": "m1", "type": "text", "user": "@redacted1", "text": "hi", "timestamp": 5}]});
    f.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    f
  };
  dispatch(&frame(json!({})), &mut st, &out);
  let Ok(NetEvent::Relay { msgs, .. }) = rx.try_recv() else { panic!("no live batch") };
  assert_eq!(&*msgs[0].x.as_ref().unwrap().video, "dQw4w9WgXcQ", "a live line");
  dispatch(&frame(json!({"replay": true})), &mut st, &out);
  let Ok(NetEvent::Replay { msgs, .. }) = rx.try_recv() else { panic!("no replay") };
  assert_eq!(&*msgs[0].x.as_ref().unwrap().video, "dQw4w9WgXcQ", "a backlog line");
  dispatch(&frame(json!({"videoId": "no way"})), &mut st, &out);
  let Ok(NetEvent::Relay { msgs, .. }) = rx.try_recv() else { panic!("no batch") };
  assert!(msgs[0].x.as_ref().is_none_or(|x| x.video.is_empty()), "an id of no shape is no link");
}

#[test]
fn a_youtube_replay_is_history_on_a_first_socket_and_fills_the_gap_after_a_drop() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  apply(&mut st, Cmd::YtSub("@Chan".into()));
  // a real subscribe backlog (names redacted): the relay's own lines carry what the archive's copies lack, a
  // superchat's amount, the member badge's art, the emoji pictures
  let replay = json!({"type": "youtube:chat", "channelId": "@chan", "replay": true,
    "messages": [{"id": "m1", "type": "superchat", "user": "@redacted1", "text": "hi", "amount": "$4.99",
      "color": "#00bfa5", "timestamp": 5}, {"user": "bo", "text": "no id"}]});
  // first socket: the backlog is the room's history, id-less lines left out (nothing to match them by)
  assert!(resubscribed(&st).is_empty());
  dispatch(&replay, &mut st, &out);
  let Ok(NetEvent::Replay { key, msgs }) = rx.try_recv() else { panic!("no replay") };
  assert_eq!((&*key, msgs.len(), &*msgs[0].id), ("@chan", 1, "m1"));
  assert!(rx.try_recv().is_err());
  // after a drop the same replay is what was said meanwhile: kept by id, the id-less line is not
  st.resumed = true;
  st.catching = resubscribed(&st);
  assert!(st.catching.contains("@chan"));
  dispatch(&replay, &mut st, &out);
  let Ok(NetEvent::CatchUp { platform, key, msgs }) = rx.try_recv() else { panic!("no catch-up") };
  assert_eq!((platform, &*key, msgs.len()), (Platform::Youtube, "@chan", 1));
  assert_eq!(&*msgs[0].id, "m1");
  // a feed that wasn't re-subscribed (added since) is on its first subscribe: history, and live batches go as before
  let other = json!({"type": "youtube:chat", "channelId": "@new", "replay": true,
    "messages": [{"id": "x", "user": "al", "text": "hi"}]});
  dispatch(&other, &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Replay { .. })));
  let live =
    json!({"type": "youtube:chat", "channelId": "@chan", "messages": [{"id": "m2", "user": "al", "text": "yo"}]});
  dispatch(&live, &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Relay { history: false, .. })));
  // a backlog of nothing readable says nothing
  let empty =
    json!({"type": "youtube:chat", "channelId": "@new", "replay": true, "messages": [{"user": "bo", "text": "x"}]});
  dispatch(&empty, &mut st, &out);
  assert!(rx.try_recv().is_err());
}

// a youtube frame's lines carry their chatter's picture: it goes ahead of the lines, once per name, so a line
// lays out with its face. the backlog does the same
#[test]
fn a_youtube_frame_hands_over_each_face_ahead_of_its_lines() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let face = "https://yt4.ggpht.com/aaaa=s64-c-k-c0x00ffffff-no-rj";
  let line = |id: &str, user: &str| json!({"id": id, "user": user, "text": "lol", "avatar": face});
  let live = json!({"type": "youtube:chat", "channelId": "@chan", "messages": [line("a", "@Alpha"), line("b", "@Alpha"), line("c", "@Beta")]});
  dispatch(&live, &mut st, &out);
  let faces: Vec<_> = (0..2)
    .map(|_| match rx.try_recv() {
      Ok(NetEvent::Avatar(Platform::Youtube, login, Some(url))) => (login, url),
      _ => panic!("no face"),
    })
    .collect();
  assert_eq!(faces, [("@alpha".into(), face.into()), ("@beta".into(), face.into())]);
  let Ok(NetEvent::Relay { msgs, .. }) = rx.try_recv() else { panic!("no lines") };
  assert_eq!(msgs.len(), 3);
  assert!(rx.try_recv().is_err());
  // a backlog's lines bring theirs too, and a frame with no picture sends none
  let replay = json!({"type": "youtube:chat", "channelId": "@chan", "replay": true, "messages": [line("d", "@Gamma")]});
  dispatch(&replay, &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Avatar(Platform::Youtube, ..))));
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Replay { .. })));
  let bare =
    json!({"type": "youtube:chat", "channelId": "@chan", "messages": [{"id": "e", "user": "@Zed", "text": "x"}]});
  dispatch(&bare, &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Relay { .. })));
}

#[test]
fn apply_validates_and_dedupes() {
  let mut st = State::default();
  assert_eq!(apply(&mut st, Cmd::Join(Platform::Kick, "x_q".into())).len(), 1);
  assert!(apply(&mut st, Cmd::Join(Platform::Kick, "x_q".into())).is_empty());
  assert!(apply(&mut st, Cmd::Join(Platform::Kick, "bad name".into())).is_empty());
  assert_eq!(apply(&mut st, Cmd::YtSub("@handle".into())).len(), 2, "subscribe + room join");
  let f = apply(&mut st, Cmd::Leave(Platform::Kick, "x_q".into()));
  assert_eq!((f.len(), &f[0]["type"]), (1, &json!("channel:leave")));
}

#[test]
fn cosmetic_changed_keeps_each_id_in_its_own_namespace() {
  let v = json!({"type": "cosmetic:changed", "ids": ["10000003", "kick_5", "yt_UC1", 7, "x"]});
  // a bare id refreshes the twitch chatter and a native account of that id; kick_5 only kick 5
  assert_eq!(cosmetic_ids(&v), vec![PaintId::Native("10000003".into()), PaintId::Twitch(10000003), PaintId::Kick(5)]);
  assert!(cosmetic_ids(&json!({"type": "cosmetic:changed"})).is_empty());
}

#[test]
fn youtube_delete_and_emotes_refresh_are_bounded_and_the_site_only_frames_are_ignored() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let del = json!({"type": "youtube:delete", "channelId": "@chan", "videoId": "v",
    "messageIds": ["m1", "bad id", 5], "authorChannelIds": []});
  dispatch(&del, &mut st, &out);
  let Ok(NetEvent::YtGone { key, gone }) = rx.try_recv() else { panic!("no delete") };
  assert_eq!((&*key, gone.ids.len(), gone.authors.len()), ("@chan", 1, 0));
  // no room, a hostile room, or nothing usable to remove: nothing
  for bad in [
    json!({"type": "youtube:delete", "messageIds": ["m1"]}),
    json!({"type": "youtube:delete", "channelId": "a b", "messageIds": ["m1"]}),
    json!({"type": "youtube:delete", "channelId": "@chan", "messageIds": "m1"}),
  ] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_recv().is_err());
  // emotes:refresh is a bare nudge; whatever rides along is never read
  dispatch(&json!({"type": "emotes:refresh", "junk": "x".repeat(10_000)}), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Inventory { removed: None })));
  // settings:delete is the site's (setting keys): nothing here uses it
  dispatch(&json!({"type": "settings:delete", "key": "theme", "ts": 1}), &mut st, &out);
  assert!(rx.try_recv().is_err());
}

// the site's heat beat reaches every client; a post's number is absolute and checked
#[test]
fn the_heat_beat_becomes_a_posts_number_and_a_bad_one_is_dropped() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let beat =
    |id: Value, heat: Value| json!({"type": "heat:updated", "messageId": id, "newHeat": heat, "newMaxHeat": 99});
  dispatch(&beat(json!("00AB12"), json!(9.6)), &mut st, &out);
  let Ok(NetEvent::PostHeat { id, heat }) = rx.try_recv() else { panic!("no heat") };
  assert_eq!((&*id, heat), ("00ab12", 10), "lowercase id, the number rounded");
  dispatch(&beat(json!("ab12"), json!(1e30)), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::PostHeat { heat: 1_000_000_000, .. })), "bounded");
  for bad in [
    beat(json!("ab 12"), json!(5)),
    beat(json!("a".repeat(9)), json!(5)),
    beat(json!(""), json!(5)),
    beat(json!(7), json!(5)),
    beat(json!("ab12"), json!(-3)),
    beat(json!("ab12"), json!("5")),
    beat(json!("ab12"), Value::Null),
    json!({"type": "heat:updated", "newHeat": 5}),
    json!({"type": "heat:updated", "messageId": "ab12"}),
  ] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_recv().is_err());
}

// a dm taken down by either of its people: the frame names it by id, flat like `dm:new`
#[test]
fn a_deleted_dm_names_its_row_and_a_bad_frame_is_dropped() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let gone = |id: Value| json!({"type": "dm:message-deleted", "threadId": "3", "messageId": id});
  dispatch(&gone(json!("42")), &mut st, &out);
  let Ok(NetEvent::DmGone(key)) = rx.try_recv() else { panic!("no dm gone") };
  assert_eq!(&*key, "dm42");
  dispatch(&gone(json!(43)), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::DmGone(k)) if &*k == "dm43"), "a number reads the same");
  for bad in [
    gone(json!("")),
    gone(json!("../x")),
    gone(json!("x".repeat(70))),
    gone(json!({"a": 1})),
    gone(Value::Null),
    json!({"type": "dm:message-deleted", "threadId": "3"}),
  ] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_recv().is_err());
}

// a dm told by the thread store (the site's dm page sends nothing else): one line, or nothing for a frame that
// does not name its thread, its sender and its words
#[test]
fn a_thread_dm_frame_is_one_line_and_a_bad_one_is_dropped() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let msg = json!({"id": "90", "sender_id": "7", "sender_username": "amy", "content": "hi"});
  dispatch(&json!({"type": "dm:message", "threadId": "12", "message": msg}), &mut st, &out);
  let Ok(NetEvent::ThreadDm(d)) = rx.try_recv() else { panic!("no thread dm") };
  assert_eq!((&*d.thread, &*d.from, &*d.line.text, &*d.line.ext), ("12", "7", "hi", "dm90"));
  for bad in [
    json!({"type": "dm:message", "message": msg}),
    json!({"type": "dm:message", "threadId": "12"}),
    json!({"type": "dm:message", "threadId": "12", "message": {"id": "90", "content": "hi"}}),
    json!({"type": "dm:message", "threadId": "12", "message": {"sender_id": "7", "sender_username": "a", "content": "x"}}),
  ] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_recv().is_err());
}

// dms read on another device: the frames carry no payload that is read; one thread's must still name a thread
#[test]
fn dm_read_frames_become_one_event_each() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  dispatch(&json!({"type": "inbox:read"}), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::DmRead { all: true })));
  dispatch(&json!({"type": "dm:read", "threadId": "12"}), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::DmRead { all: false })));
  for bad in [json!({"type": "dm:read"}), json!({"type": "dm:read", "threadId": "../x"})] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_recv().is_err());
}

#[test]
fn a_typing_frame_is_a_user_id_and_nothing_else() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  dispatch(&json!({"type": "dm:typing", "threadId": "3", "userId": "77"}), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::DmTyping { thread, user }) if &*thread == "3" && &*user == "77"));
  dispatch(&json!({"type": "dm:typing", "threadId": "3", "userId": 78}), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::DmTyping { user, .. }) if &*user == "78"), "a number reads the same");
  for bad in [
    json!({"type": "dm:typing", "threadId": "3"}),
    json!({"type": "dm:typing", "userId": "77"}),
    json!({"type": "dm:typing", "threadId": "3", "userId": "../x"}),
    json!({"type": "dm:typing", "threadId": "3", "userId": {"a": 1}}),
    json!({"type": "dm:typing", "threadId": "../x", "userId": "77"}),
    json!({"type": "dm:typing", "threadId": null, "userId": "77"}),
  ] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_recv().is_err());
}

#[test]
fn leaving_a_room_forgets_its_resume_seq() {
  let mut st = State::default();
  for (p, c) in [(Platform::Kick, "x_q"), (Platform::Twitch, "fo_one")] {
    apply(&mut st, Cmd::Join(p, c.into()));
  }
  apply(&mut st, Cmd::YtSub("@Chan".into()));
  for ch in ["kick/x_q", "twitch/fo_one", "youtube/chan"] {
    st.seqs.note(ch, 7);
  }
  apply(&mut st, Cmd::Leave(Platform::Kick, "x_q".into()));
  apply(&mut st, Cmd::Leave(Platform::Twitch, "fo_one".into()));
  apply(&mut st, Cmd::YtUnsub("@Chan".into()));
  assert!(st.seqs.is_empty());
}

fn numbered(ch: &str, seq: u64) -> Value {
  let gif = "https://media.giphy.com/media/joSNxeswxuc74Juo8X/giphy.gif";
  json!({"type": "chat:gif", "platform": "twitch", "channel": "fo_one", "messageId": format!("m{seq}"),
    "gifs": [{"text": "[Mood Lol GIF by Giphy]", "url": gif}], "_ch": ch, "_seq": seq})
}

// every kind of room is numbered by the server, not only kick: the last number per room is what a new socket
// asks the server to send again from, and a frame that comes back with a number already heard is not drawn twice
#[test]
fn every_room_kind_is_counted_for_the_resume_and_a_replayed_frame_is_not_drawn_twice() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  apply(&mut st, Cmd::Join(Platform::Twitch, "fo_one".into()));
  apply(&mut st, Cmd::Join(Platform::Kick, "x_q".into()));
  apply(&mut st, Cmd::YtSub("@Chan".into()));
  assert!(ack(&st).is_none(), "nothing heard, nothing to resume");
  for seq in [4, 5] {
    dispatch(&numbered("twitch/fo_one", seq), &mut st, &out);
  }
  let kick = json!({"type": "kick-chat-message", "_ch": "kick/x_q", "_seq": 9,
    "data": {"id": "k1", "content": "hi", "sender": {"username": "bo", "id": 3}, "channel": "x_q"}});
  dispatch(&kick, &mut st, &out);
  let yt = json!({"type": "chat:origin_broadcast", "_ch": "youtube/chan", "_seq": 2});
  dispatch(&yt, &mut st, &out);
  let ack = ack(&st).expect("an ack");
  let mut got: Vec<(String, u64)> = ack["channels"]
    .as_array()
    .unwrap()
    .iter()
    .map(|c| (c["channel"].as_str().unwrap().to_owned(), c["lastSeq"].as_u64().unwrap()))
    .collect();
  got.sort();
  assert_eq!(got, [("kick/x_q".to_owned(), 9), ("twitch/fo_one".to_owned(), 5), ("youtube/chan".to_owned(), 2)]);
  // the server sends 4 and 5 again after the drop: heard once each, drawn once
  let drawn = |rx: &std::sync::mpsc::Receiver<NetEvent>| {
    std::iter::from_fn(|| rx.try_recv().ok()).filter(|e| matches!(e, NetEvent::Gif(_))).count()
  };
  assert_eq!(drawn(&rx), 2);
  for seq in [4, 5] {
    dispatch(&numbered("twitch/fo_one", seq), &mut st, &out);
  }
  assert_eq!(drawn(&rx), 0, "the replay is not drawn again");
  // a late number below the highest, never heard, is a frame like any other (workers are not in strict order)
  dispatch(&numbered("twitch/fo_one", 3), &mut st, &out);
  assert_eq!(drawn(&rx), 1);
  assert_eq!(st.seqs.top("twitch/fo_one"), Some(5));
}

#[test]
fn a_numbered_frame_from_a_room_we_are_not_in_takes_no_slot_and_a_restarted_count_is_heard() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  apply(&mut st, Cmd::Join(Platform::Twitch, "fo_one".into()));
  for bad in ["twitch/other", "kick/fo_one", "dm/fo_one", "twitch/", "twitch/a b", "fo_one"] {
    dispatch(&numbered(bad, 1), &mut st, &out);
  }
  assert!(st.seqs.is_empty());
  // a number that is not a number
  let mut v = numbered("twitch/fo_one", 1);
  v["_seq"] = json!("1");
  dispatch(&v, &mut st, &out);
  v["_seq"] = json!(-1);
  dispatch(&v, &mut st, &out);
  assert!(st.seqs.is_empty());
  while rx.try_recv().is_ok() {}
  // the server's count restarts after an idle room expires: far below what we heard is a new start, not a repeat
  dispatch(&numbered("twitch/fo_one", 5000), &mut st, &out);
  dispatch(&numbered("twitch/fo_one", 2), &mut st, &out);
  assert_eq!(st.seqs.top("twitch/fo_one"), Some(2));
  assert_eq!(std::iter::from_fn(|| rx.try_recv().ok()).count(), 2);
  // never more than the server takes in one ack
  for i in 0..400 {
    st.seqs.note(&format!("kick/r{i}"), 1);
  }
  assert!(ack(&st).unwrap()["channels"].as_array().unwrap().len() <= 200);
}

// a twitch room joins heatsync's copy of its chat too, and leaves it with the room
#[test]
fn a_twitch_room_joins_and_parts_heatsyncs_irc_copy() {
  let mut st = State::default();
  let types = |f: &[Value]| f.iter().map(|f| f["type"].as_str().unwrap_or("").to_owned()).collect::<Vec<_>>();
  let f = apply(&mut st, Cmd::Join(Platform::Twitch, "fo_one".into()));
  assert_eq!(types(&f), ["channel:join", "irc:join"]);
  assert_eq!(f[1]["channel"], "fo_one");
  assert_eq!(types(&apply(&mut st, Cmd::Leave(Platform::Twitch, "fo_one".into()))), ["channel:leave", "irc:part"]);
  assert_eq!(types(&apply(&mut st, Cmd::Join(Platform::Kick, "fo_one".into()))), ["channel:join"]);
}

// a server copy of a twitch line hands over its refs by id; one without refs is never parsed, one for a
// room we're not in or with a hostile ref is dropped
#[test]
fn an_irc_copy_hands_over_its_refs() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  apply(&mut st, Cmd::Join(Platform::Twitch, "fo_one".into()));
  let frame = |ch: &str, refs: Value| {
    json!({"type": "irc:message", "channel": ch, "message": {"type": "privmsg", "id": "abc", "username": "bob",
      "content": "kek hi", "hsEmotes": refs}})
  };
  let good = json!({"kek": {"url": "https://cdn.7tv.app/emote/x/1x.webp", "provider": "7tv", "zeroWidth": true},
    "evil": {"url": "https://evil.example/x.png"}});
  dispatch(&frame("fo_one", good.clone()), &mut st, &out);
  let Ok(NetEvent::HsRefs { chan, id, refs }) = rx.try_recv() else { panic!("no refs") };
  assert_eq!((&*chan, &*id), ("fo_one", "abc"));
  assert_eq!(&*refs, [("kek".into(), "https://cdn.7tv.app/emote/x/1x.webp".into(), true)]);
  dispatch(&frame("x_q", good), &mut st, &out);
  assert!(rx.try_recv().is_err(), "not our room");
  assert!(refless(r#"{"type":"irc:message","channel":"fo_one","message":{"id":"x","content":"hi"}}"#, &[]));
  assert!(!refless(&frame("fo_one", json!({})).to_string(), &[]));
  assert!(!refless(r#"{"type":"kick-chat-message"}"#, &[]));
}

// account:changed, and a later socket's sign-in (one sent while we were away is lost), re-read the account
#[test]
fn the_account_is_read_again_on_account_changed_and_on_a_later_sign_in() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let auth = json!({"type": "authenticated"});
  let got =
    |rx: &std::sync::mpsc::Receiver<NetEvent>| rx.try_iter().filter(|e| matches!(e, NetEvent::AccountChanged)).count();
  dispatch(&auth, &mut st, &out);
  assert_eq!(got(&rx), 0, "the first sign-in: login just read it");
  dispatch(&json!({"type": "account:changed"}), &mut st, &out);
  assert_eq!(got(&rx), 1);
  dispatch(&auth, &mut st, &out);
  assert_eq!(got(&rx), 0, "the same socket signing in again is not a comeback");
  st.socket_authed = false;
  dispatch(&auth, &mut st, &out);
  assert_eq!(got(&rx), 1, "a new socket's sign-in");
}

// your own inventory changed from another device or the site (add, remove, rename, slot swap): the frame names a
// slot or an emote id and no username, which is how it is told from the viewer push about someone else's set
// the site tells an upload's address as `/uploads/..` or as an absolute `https://cdn.heatsync.org/uploads/..`: the
// frame is read the same either way (the app asks for the set again and takes the address from that, never from the frame)
#[test]
fn an_added_emote_frame_reads_the_same_with_a_relative_or_an_absolute_address() {
  for url in ["/uploads/abc.webp", "https://heatsync.org/uploads/abc.webp", "https://cdn.heatsync.org/uploads/abc.webp"]
  {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    let mut st = State::default();
    let mut got = |v: Value| {
      assert!(dispatch(&v, &mut st, &out).is_none());
      rx.try_iter().collect::<Vec<_>>()
    };
    let e = got(
      json!({"type": "emote:added", "slot": 3, "name": "Pog", "emoteId": "01A", "url": url, "_seq": 4, "_ch": "emotes/7"}),
    );
    assert!(matches!(e.as_slice(), [NetEvent::Inventory { removed: None }]), "{url}");
    let e = got(
      json!({"type": "emote:added", "username": "x_7", "emoteName": "Pog", "emoteData": {"url": url}, "senderKeys": ["twitch:7"], "ver": 2}),
    );
    assert!(matches!(e.as_slice(), [NetEvent::SendersStale { .. }]), "{url}");
  }
}

#[test]
fn your_own_inventory_frames_read_it_again_and_a_removed_name_scrubs_it() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  let e = got(json!({"type": "emote:added", "slot": 3, "name": "Pog", "emoteId": "01ABC"}));
  assert!(matches!(e.as_slice(), [NetEvent::Inventory { removed: None }]), "an add: read it again");
  let e = got(json!({"type": "emote:removed", "slot": 3, "name": "Pog", "emoteId": "01ABC"}));
  assert!(matches!(e.as_slice(), [NetEvent::Inventory { removed: Some(n) }] if &**n == "Pog"), "a remove names it");
  let e = got(json!({"type": "emote:removed", "emoteId": "01ABC"}));
  assert!(matches!(e.as_slice(), [NetEvent::Inventory { removed: None }]), "no name: still read again");
  let e = got(json!({"type": "emote:removed", "slot": 3, "name": "not a name!!"}));
  assert!(matches!(e.as_slice(), [NetEvent::Inventory { removed: None }]), "a bad name is not scrubbed");
  assert!(got(json!({"type": "emote:added", "data": {}})).is_empty(), "the owner's sync carries data, not a slot");
  assert!(got(json!({"type": "emote:added"})).is_empty(), "no slot, no id, no username: nothing to read");
  let e = got(json!({"type": "emote:added", "username": "someone", "senderKeys": ["twitch:1"], "ver": 2}));
  assert!(matches!(e.as_slice(), [NetEvent::SendersStale { .. }]), "another user's set is still the viewer push");
}

// your own send, said on the site or another device, comes back as an echo to draw; one that lacks what its row needs
// is nothing
#[test]
fn your_own_sends_from_other_devices_become_echoes() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  let e = got(json!({"type": "whisper:sent", "id": 91, "from_twitch_id": "1", "to_twitch_id": "42", "content": "hey",
    "created_at": "2026-12-13T10:00:00Z"}));
  assert!(matches!(e.as_slice(), [NetEvent::Echo(w)] if w.out && &*w.ext == "db91" && &*w.who.id == "42"));
  let e = got(json!({"type": "dm:sent", "id": 9, "from_user_id": "5", "to_user_id": "7", "content": "yo"}));
  assert!(matches!(e.as_slice(), [NetEvent::Echo(w)] if w.out && &*w.ext == "dm9" && &*w.who.id == "7"));
  assert!(got(json!({"type": "whisper:sent", "to_twitch_id": "42", "content": "no row id"})).is_empty());
  assert!(got(json!({"type": "dm:sent", "id": 9, "content": "no person"})).is_empty());
}

// a mod's warning reaches the status line with its reason; one with no reason says nothing
#[test]
fn a_warning_from_a_mod_is_a_status_line_with_its_reason() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  let e = got(json!({"type": "user-warned", "reason": "be\nnice", "ts": 1}));
  assert!(
    matches!(e.as_slice(), [NetEvent::Status(s)] if s.contains("be nice") && s.contains("warned")),
    "{}",
    e.len()
  );
  assert!(got(json!({"type": "user-warned", "ts": 1})).is_empty());
  assert!(got(json!({"type": "user-warned", "reason": "   "})).is_empty());
}

// one thread room at a time (naming another leaves the last), hostile ids refused, and its frames only
// count while it is joined
#[test]
fn a_thread_room_is_joined_alone_and_its_frames_need_it() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let react =
    json!({"type": "reaction:added", "message_id": "00004a", "user_id": "7", "emote_id": 1, "emote_name": "k"});
  dispatch(&react, &mut st, &out);
  assert!(rx.try_recv().is_err(), "no room joined: ignored");
  let f = apply(&mut st, Cmd::Thread(Some("00004A".into())));
  assert_eq!((f.len(), f[0]["type"].clone(), f[0]["feed"].clone()), (1, json!("feed:join"), json!("thread:00004a")));
  assert!(apply(&mut st, Cmd::Thread(Some("00004a".into()))).is_empty());
  let f = apply(&mut st, Cmd::Thread(Some("00004b".into())));
  assert_eq!((&f[0]["type"], &f[1]["type"]), (&json!("feed:leave"), &json!("feed:join")));
  assert!(apply(&mut st, Cmd::Thread(Some("bad id!".into()))).len() == 1, "a bad id only leaves");
  apply(&mut st, Cmd::Thread(Some("00004a".into())));
  dispatch(&react, &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::Reaction(_))));
  dispatch(&json!({"type": "vote:updated", "message_id": "00004a", "heat": 12.0}), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::PostHeat { heat: 12, .. })));
  dispatch(&json!({"type": "vote:updated", "message_id": "no way", "heat": 1}), &mut st, &out);
  assert!(rx.try_recv().is_err());
  dispatch(&json!({"type": "authenticated", "userId": "u-9"}), &mut st, &out);
  assert!(matches!(rx.try_recv(), Ok(NetEvent::HsUser(u)) if &*u == "u-9"));
  assert!(matches!(rx.try_recv(), Ok(NetEvent::HsAuth(true))));
  let f = apply(&mut st, Cmd::Thread(None));
  assert_eq!(f[0]["type"], "feed:leave");
}

// a frame nothing reads is counted by type (and named once on stderr), and the table is bounded
#[test]
fn unknown_frames_are_counted_not_dropped_silently() {
  let (tx, _rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  for _ in 0..3 {
    assert!(dispatch(&json!({"type": "brand:new"}), &mut st, &out).is_none());
  }
  assert!(dispatch(&json!({"type": "other:new"}), &mut st, &out).is_none());
  assert_eq!((st.unknown["brand:new"], st.unknown["other:new"]), (3, 1));
  // a type this client reads never lands in the table
  dispatch(&json!({"type": "message:hidden", "id": "4a"}), &mut st, &out);
  assert!(!st.unknown.contains_key("message:hidden"));
  for i in 0..500 {
    dispatch(&json!({"type": format!("junk:{i}")}), &mut st, &out);
  }
  assert!(st.unknown.len() <= more::MAX_UNKNOWN);
}

// `stream:sub` is a line in the room's own tab as the gift bomb is: only for a room we are in, hostile names cleaned
#[test]
fn a_new_sub_is_a_line_in_its_own_room_only() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("twitch", "x_q".into()));
  let sub = |ch: &str, user: &str| json!({"type": "stream:sub", "platform": "twitch", "channel": ch, "user": user});
  assert!(dispatch(&sub("x_q", "Bob\nX"), &mut st, &out).is_none());
  let got: Vec<_> = rx.try_iter().collect();
  assert!(matches!(got.as_slice(), [NetEvent::Stream(l)]
    if l.tone == stream_events::Tone::Gift && &*l.text == "[x_q] ◆ Bob X subscribed"));
  dispatch(&sub("fo_one", "bob"), &mut st, &out);
  dispatch(&sub("x_q", ""), &mut st, &out);
  assert!(rx.try_iter().next().is_none(), "not our room, and no name, are nothing");
  assert!(st.unknown.is_empty(), "stream:sub is read now");
}

// a connected twitch streamer's poll or prediction is the server's line in the room's own tab, olive like a prediction
#[test]
fn a_twitch_poll_and_prediction_are_lines_in_their_own_room_only() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("twitch", "alpha".into()));
  let frame = |ty: &str, ch: &str, msg: &str| json!({"type": ty, "platform": "twitch", "channel": ch, "phase": "begin", "id": "p1", "message": msg});
  assert!(
    dispatch(&frame("stream:poll", "Alpha", "poll: best pizza?\u{0}\n — pepperoni / cheese"), &mut st, &out).is_none()
  );
  assert!(dispatch(&frame("stream:prediction", "alpha", "prediction: win? — yes / no"), &mut st, &out).is_none());
  let got: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(got.as_slice(), [NetEvent::Stream(a), NetEvent::Stream(b)]
    if a.tone == stream_events::Tone::Pred && b.tone == stream_events::Tone::Pred
      && &*a.text == "[alpha] ◆ poll: best pizza?   — pepperoni / cheese" && &*b.text == "[alpha] ◆ prediction: win? — yes / no"),
    "a poll and a prediction are two olive lines"
  );
  dispatch(&frame("stream:poll", "fo_one", "poll: x"), &mut st, &out);
  dispatch(&frame("stream:poll", "alpha", ""), &mut st, &out);
  dispatch(&frame("stream:poll", "alpha", "x".repeat(5000).as_str()), &mut st, &out);
  let more: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(more.as_slice(), [NetEvent::Stream(l)] if l.text.chars().count() < 450),
    "not our room and no words are nothing, long words are capped"
  );
  assert!(st.unknown.is_empty(), "both are read now");
}

// a connected streamer's hype train standing and a shoutout, in the room's own tab: the standing is the train's open line
// (a frame with no percent says nothing), the shoutout names the other channel, cleaned, by direction
#[test]
fn a_hype_standing_and_a_shoutout_are_lines_in_their_own_room_only() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("twitch", "alpha".into()));
  let prog = |ch: &str, level: Value, percent: Value| json!({"type": "stream:hype-progress", "platform": "twitch", "channel": ch, "level": level, "percent": percent});
  dispatch(&prog("Alpha", json!(3), json!(62)), &mut st, &out);
  dispatch(&json!({"type": "stream:hype-start", "platform": "twitch", "channel": "alpha", "level": 1}), &mut st, &out);
  dispatch(&json!({"type": "stream:hype-end", "platform": "twitch", "channel": "alpha", "level": 3}), &mut st, &out);
  let got: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(got.as_slice(), [NetEvent::Stream(p), NetEvent::Stream(s), NetEvent::Stream(e)]
      if &*p.text == "[alpha] ◆ hype train — level 3 · 62%" && p.train == Some(stream_events::Train::Standing)
        && s.train == Some(stream_events::Train::Running) && e.train == Some(stream_events::Train::Ended)),
    "a standing, a start and an end each say where the train is"
  );
  for bad in [
    prog("fo_one", json!(3), json!(62)),
    prog("alpha", json!(3), json!(101)),
    prog("alpha", json!(3), Value::Null),
    prog("alpha", json!(3), json!("9")),
  ] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_iter().next().is_none(), "not our room, no percent, a percent past 100 and a word are nothing");
  let so = |ch: &str, dir: Value, user: Value| json!({"type": "stream:shoutout", "platform": "twitch", "channel": ch, "dir": dir, "user": user, "viewers": 12});
  dispatch(&so("Alpha", json!("out"), json!("Be\nta")), &mut st, &out);
  dispatch(&so("alpha", json!("in"), json!("Gamma")), &mut st, &out);
  let got: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(got.as_slice(), [NetEvent::Stream(a), NetEvent::Stream(b)]
      if a.tone == stream_events::Tone::Shout && b.tone == stream_events::Tone::Shout
        && &*a.text == "[alpha] ◆ shoutout to Be ta" && &*b.text == "[alpha] ◆ Gamma shouted us out"),
    "a shoutout out and one in are two olive lines"
  );
  for bad in [
    so("fo_one", json!("out"), json!("x")),
    so("alpha", json!("sideways"), json!("x")),
    so("alpha", json!("out"), json!("")),
    so("alpha", Value::Null, json!("x")),
  ] {
    dispatch(&bad, &mut st, &out);
  }
  assert!(rx.try_iter().next().is_none(), "not our room, a direction that is neither and no name are nothing");
  assert!(st.unknown.is_empty(), "both are read now");
}

// a channel emote broadcast asks for the sender's set again: only for a real login, a real name and an image
// host we allow
#[test]
fn an_emote_broadcast_names_the_sender_and_carries_their_pick() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let url = "https://heatsync.org/uploads/emotes/a.webp";
  let mut f = |who: Value, name: Value, url: Value| {
    let v = json!({"type": "emote:broadcast", "username": who, "emoteName": name, "emoteData": {"url": url}});
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  match f(json!("Bob"), json!("KEKW"), json!(url)).as_slice() {
    [NetEvent::SenderUsed(l, Some(pick))] => {
      assert_eq!((&**l, &*pick.0, &*pick.1, pick.2), ("bob", "KEKW", url, false), "the sender, and their pick");
    }
    other => panic!("expected the sender and their pick, got {} event(s)", other.len()),
  }
  assert!(f(json!("bad name"), json!("KEKW"), json!(url)).is_empty());
  assert!(f(json!("bob"), json!("not a name!"), json!(url)).is_empty());
  assert!(f(json!("bob"), json!("KEKW"), json!("https://evil.example/a.png")).is_empty());
  assert!(f(json!("bob"), json!("KEKW"), json!(null)).is_empty());
  assert!(f(json!(7), json!("KEKW"), json!(url)).is_empty());
  // an emote this viewer keeps hidden is no pick: the sender is still named, so their set is read again
  let v = json!({"type": "emote:broadcast", "username": "bob", "emoteName": "KEKW",
    "emoteData": {"url": url, "nsfw": true, "zeroWidth": true}});
  assert!(dispatch(&v, &mut st, &out).is_none());
  assert!(matches!(rx.try_iter().collect::<Vec<_>>().as_slice(), [NetEvent::SenderUsed(l, None)] if &**l == "bob"));
  assert!(st.unknown.is_empty(), "emote:broadcast is read now");
}

// a feed room is validated like the server does, joined once, left once, bounded, and kept for the next socket
#[test]
fn feed_rooms_join_and_leave_once_and_are_kept() {
  let mut st = State::default();
  let join = |st: &mut State, k: &str| apply(st, Cmd::Feed(k.into(), true));
  let leave = |st: &mut State, k: &str| apply(st, Cmd::Feed(k.into(), false));
  assert_eq!(join(&mut st, "new"), [json!({"type": "feed:join", "feed": "new"})]);
  assert!(join(&mut st, "new").is_empty(), "already in it");
  assert_eq!(join(&mut st, "ulog:twitch:Bob_1"), [json!({"type": "feed:join", "feed": "ulog:twitch:bob_1"})]);
  assert_eq!(join(&mut st, "ulog:youtube:@Some.Handle").len(), 1);
  assert_eq!(join(&mut st, "author:42").len(), 1);
  assert_eq!(st.feeds.len(), 4, "kept for the next socket");
  for bad in [
    "live",
    "following",
    "thread:ab",
    "ulog:twitch:",
    "ulog:twitch:a b",
    "ulog:mixer:a",
    "ulog:twitch:@abc",
    "ulog:youtube:abc",
    "ulog:youtube:@ab",
    "author:",
    "author:4x",
  ] {
    assert!(join(&mut st, bad).is_empty(), "{bad}");
  }
  assert_eq!(leave(&mut st, "new"), [json!({"type": "feed:leave", "feed": "new"})]);
  assert!(leave(&mut st, "new").is_empty(), "already out");
  assert_eq!(st.feeds.len(), 3);
  for i in 0..20 {
    join(&mut st, &format!("ulog:kick:p{i}"));
  }
  assert!(st.feeds.len() <= 8, "bounded");
}

// the server sends `chat:origin` only to a socket in the room `youtube/<handle>`; `youtube:subscribe` joins none,
// so a youtube feed also does `channel:join` (handle lowercase, no @), and a new socket re-joins it
#[test]
fn a_channel_id_subscribes_by_its_page_and_keeps_its_case() {
  const UC: &str = "UCexample000000000000002";
  let id = yt_sub(UC);
  assert_eq!(id["url"], format!("https://www.youtube.com/channel/{UC}/live"));
  assert_eq!(id["channelId"], UC);
  assert_eq!(yt_sub("@MrBeast")["channelId"], "@mrbeast");
  assert_eq!(yt_sub("@MrBeast")["url"], "@MrBeast");
  // its origin room is the lowercase id, as the server keys it
  let mut st = State::default();
  let f = apply(&mut st, Cmd::YtSub(UC.into()));
  let join = f.iter().find(|v| v["type"] == "channel:join").expect("a channel:join");
  assert_eq!(join["channel"], UC.to_ascii_lowercase());
}

#[test]
fn a_youtube_feed_joins_its_origin_room_and_leaves_it() {
  let mut st = State::default();
  let f = apply(&mut st, Cmd::YtSub("@MrBeast".into()));
  let join = f.iter().find(|v| v["type"] == "channel:join").expect("a channel:join");
  assert_eq!((&join["platform"], &join["channel"]), (&json!("youtube"), &json!("mrbeast")));
  assert!(f.iter().any(|v| v["type"] == "youtube:subscribe"));
  assert!(st.rooms.contains(&("youtube", "mrbeast".into())), "kept for the next socket's hello");
  assert!(apply(&mut st, Cmd::YtSub("@MrBeast".into())).is_empty(), "once");
  let f = apply(&mut st, Cmd::YtUnsub("@MrBeast".into()));
  assert!(f.iter().any(|v| v["type"] == "channel:leave" && v["channel"] == "mrbeast"));
  assert!(st.rooms.is_empty());
}

// the server lets go of a youtube video only on `youtube:unsubscribe {videoId}`, and the video is in the answer
// to the subscribe: closing a feed sends it, once the last feed on that video is gone, and never a made-up id
#[test]
fn closing_a_youtube_feed_says_which_video_to_let_go_of() {
  let (tx, _rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let status =
    |ch: &str, video: Value, s: &str| json!({"type": "youtube:status", "channelId": ch, "videoId": video, "status": s});
  for h in ["@a", "@b", "@c"] {
    apply(&mut st, Cmd::YtSub(h.into()));
  }
  dispatch(&status("@a", json!("vid_AAAAAAA"), "live"), &mut st, &out);
  dispatch(&status("@b", json!("vid_AAAAAAA"), "live"), &mut st, &out);
  dispatch(&status("@c", json!("../x"), "live"), &mut st, &out);
  let unsub = |st: &mut State, h: &str| {
    apply(st, Cmd::YtUnsub(h.into())).into_iter().filter(|v| v["type"] == "youtube:unsubscribe").collect::<Vec<_>>()
  };
  assert!(unsub(&mut st, "@a").is_empty(), "@b is still on that video");
  assert_eq!(unsub(&mut st, "@b"), [json!({"type": "youtube:unsubscribe", "videoId": "vid_AAAAAAA"})]);
  assert!(unsub(&mut st, "@c").is_empty(), "an id that is not a video id is never sent");
  assert!(unsub(&mut st, "@b").is_empty(), "once");
  // not live: no video to let go of
  apply(&mut st, Cmd::YtSub("@D".into()));
  dispatch(&status("@d", json!("vid_BBBBBBB"), "live"), &mut st, &out);
  dispatch(&status("@d", json!(""), "not-live"), &mut st, &out);
  assert!(unsub(&mut st, "@D").is_empty());
  // a handle typed in capitals is named lowercase by the answer, and found again by it
  apply(&mut st, Cmd::YtSub("@E".into()));
  dispatch(&status("@e", json!("vid_CCCCCCC"), "live"), &mut st, &out);
  assert_eq!(unsub(&mut st, "@E").len(), 1);
  assert!(st.yt_video.is_empty());
}

// the picture of a twitch gif-keyboard line comes to the room we joined, like `chat:origin`: one event for a
// room we are in, nothing for another room, a host that is not giphy or tenor, or a frame that names no line
#[test]
fn a_gif_frame_for_a_room_we_are_in_becomes_one_event() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let gif = |ch: &str, id: &str, url: &str| {
    json!({"type": "chat:gif", "platform": "twitch", "channel": ch, "messageId": id,
      "gifs": [{"text": "[Mood Lol GIF by Giphy]", "url": url}]})
  };
  const GOOD: &str = "https://media.giphy.com/media/joSNxeswxuc74Juo8X/giphy.gif";
  assert!(dispatch(&gif("fo_one", "m1", GOOD), &mut st, &out).is_none());
  assert!(rx.try_recv().is_err(), "a room we are not in");
  apply(&mut st, Cmd::Join(Platform::Twitch, "fo_one".into()));
  assert!(dispatch(&gif("fo_one", "m1", GOOD), &mut st, &out).is_none());
  let Ok(NetEvent::Gif(f)) = rx.try_recv() else { panic!("no event") };
  assert_eq!((&*f.key, &*f.id, &*f.pic.url), ("fo_one", "m1", GOOD));
  assert!(rx.try_recv().is_err(), "one");
  for bad in [
    gif("fo_one", "m2", "https://evil.example/a.gif"),
    gif("fo_one", "m2", "http://media.giphy.com/a.gif"),
    gif("fo_one", "m2", "https://media.giphy.com/media/a/"),
    gif("fo_one", "", GOOD),
    json!({"type": "chat:gif", "platform": "twitch", "channel": "fo_one", "messageId": "m2"}),
  ] {
    assert!(dispatch(&bad, &mut st, &out).is_none());
  }
  assert!(rx.try_recv().is_err(), "none of those");
}

// a sender's pick, told to the room: any platform's room we hold a tab for is judged app-side, the frame itself
// must name a platform, a room, a message id and a picture this app can draw
#[test]
fn a_chat_refs_frame_becomes_picks_and_junk_is_nothing() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let refs = |p: &str, id: &str| {
    json!({"type": "chat:refs", "platform": p, "channel": "fo_one", "messageId": id,
      "refs": {"YEPPERS": {"p": "7tv", "id": "01FNXTBTSR0001BCZZ99DVHQN2"}}})
  };
  assert!(dispatch(&refs("twitch", "m1"), &mut st, &out).is_none());
  let Ok(NetEvent::Picks(f)) = rx.try_recv() else { panic!("no event") };
  assert_eq!((&*f.key, &*f.id, &*f.picks[0].0), ("fo_one", "m1", "YEPPERS"));
  assert!(rx.try_recv().is_err(), "one");
  for bad in [
    refs("mixer", "m2"),
    refs("twitch", ""),
    json!({"type": "chat:refs", "platform": "twitch", "channel": "fo_one", "messageId": "m2", "refs": {}}),
    json!({"type": "chat:refs", "platform": "twitch", "channel": "fo_one", "messageId": "m2"}),
  ] {
    assert!(dispatch(&bad, &mut st, &out).is_none());
  }
  assert!(rx.try_recv().is_err(), "none of those");
}

fn origin(sid: &str) -> Cmd {
  Cmd::Origin("fo_one".into(), "gg".into(), sid.into(), Vec::new())
}

// a leg's picks told ahead of its line only go on a signed-in socket, and never wait: a stale telling helps nobody
#[test]
fn a_pick_told_ahead_goes_at_once_on_a_signed_in_socket_and_is_never_held() {
  let url = "https://cdn.7tv.app/emote/01GA1QJ0Y0000BDEF2V3M7Q4TP/1x.webp";
  let cmd = |p| {
    Cmd::Pending(
      p,
      "fo_one".into(),
      "hi catJAM".into(),
      vec![Vouch { name: "catJAM".into(), url: url.into(), provider: "7tv" }],
    )
  };
  let mut st = State { token: Some("t".into()), ..State::default() };
  assert!(apply(&mut st, cmd(Platform::Twitch)).is_empty(), "not signed in yet");
  assert!(st.tags.due(true, Instant::now()).is_empty(), "and not held for later");
  st.socket_authed = true;
  let out = apply(&mut st, cmd(Platform::Twitch));
  assert_eq!((out.len(), out[0]["type"].as_str()), (1, Some("chat:pending_refs")));
  assert_eq!(apply(&mut st, cmd(Platform::Kick))[0]["platform"], "kick");
  assert!(apply(&mut st, cmd(Platform::Youtube)).is_empty(), "twitch and kick rooms only");
  st.token = None;
  assert!(apply(&mut st, cmd(Platform::Twitch)).is_empty(), "signed out");
}

// a tag sent while the socket is not signed in used to vanish (the server drops it without a word): the first
// line after the app starts showed twice on every other device. now it waits for the sign-in and goes once
#[test]
fn a_tag_waits_for_the_socket_to_be_signed_in() {
  let mut st = State { token: Some("t".into()), ..State::default() };
  assert!(apply(&mut st, origin("hsc-1")).is_empty());
  assert!(st.tags.due(false, Instant::now()).is_empty());
  let (tx, _rx) = std::sync::mpsc::channel();
  assert!(dispatch(&json!({"type": "authenticated", "userId": "7"}), &mut st, &Out::Pipe(tx)).is_none());
  let due = st.tags.due(st.socket_authed, Instant::now());
  assert_eq!(due.len(), 1);
  assert_eq!(due[0]["sendId"], "hsc-1");
  // signed in: a tag goes at once
  assert_eq!(apply(&mut st, origin("hsc-2")).len(), 1);
}

// the server said this socket is not signed in: the tag it was answering comes back after the next sign-in
#[test]
fn a_refused_tag_is_sent_again_after_the_sign_in() {
  let mut st = State { token: Some("t".into()), socket_authed: true, ..State::default() };
  assert_eq!(apply(&mut st, origin("hsc-3")).len(), 1);
  let (tx, _rx) = std::sync::mpsc::channel();
  let end = dispatch(&json!({"type": "error", "code": "auth_required", "message": "x"}), &mut st, &Out::Pipe(tx));
  assert!(matches!(end, Some(End::Reconnect)));
  assert!(!st.socket_authed);
  st.socket_authed = true;
  let due = st.tags.due(true, Instant::now());
  assert_eq!(due.iter().map(|f| f["sendId"].as_str()).collect::<Vec<_>>(), [Some("hsc-3")]);
}

// a refusal that is not about the sign-in (a rate limit) says nothing about it: the socket stays
#[test]
fn another_refusal_leaves_the_socket_alone() {
  let mut st = State { token: Some("t".into()), socket_authed: true, ..State::default() };
  let (tx, _rx) = std::sync::mpsc::channel();
  let end = dispatch(&json!({"type": "error", "message": "too many requests"}), &mut st, &Out::Pipe(tx));
  assert!(end.is_none() && st.socket_authed);
}

// a youtube send answered "sign in" on the socket is not a sign-out of this one: the socket stays as it was, the frame
// is read on purpose (not an unknown type), and nothing leaves for the app (it sends youtube over http, each send its own)
#[test]
fn a_youtube_send_result_on_the_socket_leaves_everything_alone() {
  let mut st = State { token: Some("t".into()), socket_authed: true, ..State::default() };
  let (tx, rx) = std::sync::mpsc::channel();
  let frame = json!({"type": "chat:send_youtube_result", "ok": false, "error": "auth_required", "reqId": 4});
  assert!(dispatch(&frame, &mut st, &Out::Pipe(tx)).is_none());
  assert!(st.socket_authed && st.token.is_some());
  assert!(!st.unknown.contains_key("chat:send_youtube_result"));
  assert!(rx.try_recv().is_err());
}

// the last day of a kick room's subs, gifts and kicks arrives once, when the room opens: history rows in that
// room, each under the id and time its live frame carries, as the site, ext and terminal draw them
#[test]
fn a_kick_rooms_day_of_celebrations_is_history_in_that_room() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("kick", "x_q".into()));
  let sub = |id: &str, at: i64, who: &str| {
    json!({"type": "kick-sub-event", "platform": "kick", "channel": "someoneelse", "id": id, "timestamp": at,
      "username": who, "eventType": "renewal", "months": 3, "message": format!("{who} resubscribed for 3 months!")})
  };
  let kicks = json!({"type": "kick-kicks-event", "platform": "kick", "channel": "x_q", "id": "kn-2", "timestamp": 2000,
    "username": "amy", "amount": 500, "giftName": "rage", "message": "gg"});
  let frame = json!({"type": "kick-notices-backfill", "channel": "X_Q",
    "notices": [sub("kn-1", 1000, "Bob"), kicks, {"type": "chat-thing"}, "nope", 7, sub("kn-3", 3000, "a b")]});
  assert!(dispatch(&frame, &mut st, &out).is_none());
  let got: Vec<_> = rx.try_iter().collect();
  let [NetEvent::Relay { platform, key, msgs, history }] = got.as_slice() else {
    panic!("one history batch, got {} events", got.len())
  };
  assert_eq!((*platform, &**key, *history), (Platform::Kick, "x_q", true));
  assert_eq!(
    msgs.iter().map(|m| (&*m.id, m.ts, &*m.login)).collect::<Vec<_>>(),
    [("kn-1", 1000, "bob"), ("kn-2", 2000, "amy")],
    "a notice of another type, a hostile one and a name with a space are skipped; ids and times kept"
  );
  assert_eq!(&*msgs[0].body, "Bob resubscribed for 3 months!");
  assert_eq!(msgs[1].system.as_deref(), Some("amy gifted 500 kicks (rage)!"));
  assert!(st.unknown.is_empty(), "the frame is read");
  // not a room we are in, no channel, no list, an empty list: nothing
  for f in [
    json!({"type": "kick-notices-backfill", "channel": "fo_one", "notices": [sub("kn-4", 1, "bob")]}),
    json!({"type": "kick-notices-backfill", "notices": [sub("kn-4", 1, "bob")]}),
    json!({"type": "kick-notices-backfill", "channel": "x_q", "notices": "x"}),
    json!({"type": "kick-notices-backfill", "channel": "x_q", "notices": []}),
  ] {
    assert!(dispatch(&f, &mut st, &out).is_none());
  }
  assert!(rx.try_iter().next().is_none());
  // the server keeps 100 a room: a longer list is read to the hundredth
  let many: Vec<_> = (0..300).map(|i| sub(&format!("kn-m{i}"), i, "bob")).collect();
  dispatch(&json!({"type": "kick-notices-backfill", "channel": "x_q", "notices": many}), &mut st, &out);
  let got: Vec<_> = rx.try_iter().collect();
  assert!(matches!(got.as_slice(), [NetEvent::Relay { msgs, .. }] if msgs.len() == 100));
}

// the room-gated stream frames the audit named: a channel's own news reaches its tab and no other
#[test]
fn a_rooms_offline_update_raid_gift_and_redeem_frames_wait_at_the_room_gate() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("twitch", "alpha".into()));
  let f = |ty: &str, ch: &str, extra: Value| {
    let mut v = json!({"type": ty, "platform": "twitch", "channel": ch});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    v
  };
  let seen = |rx: &std::sync::mpsc::Receiver<NetEvent>| -> Vec<(stream_events::Tone, String)> {
    rx.try_iter()
      .filter_map(|e| match e {
        NetEvent::Stream(l) => Some((l.tone, l.text.to_string())),
        _ => None,
      })
      .collect()
  };
  use stream_events::Tone;
  // our room: each says its own thing in its own tone
  for (ty, extra) in [
    ("stream:offline", json!({})),
    ("stream:raid", json!({"target": "beta", "viewers": 12})),
    ("stream:sub-gift", json!({"user": "Bob", "count": 5})),
    ("stream:redeem", json!({"user": "Bob", "title": "hydrate", "cost": 500, "input": "now"})),
  ] {
    dispatch(&f(ty, "alpha", extra), &mut st, &out);
  }
  let ours = seen(&rx);
  assert_eq!(ours.iter().map(|(t, _)| *t).collect::<Vec<_>>(), [Tone::Offline, Tone::Raid, Tone::Gift, Tone::Redeem]);
  assert!(ours[1].1.contains("raided beta with 12 viewers") && ours[2].1.contains("gifted 5 subs"), "{ours:?}");
  assert!(ours[3].1.contains("redeemed \"hydrate\" (500): now"), "{ours:?}");
  // a room we hold no tab for: none of them
  for (ty, extra) in [
    ("stream:offline", json!({})),
    ("stream:update", json!({"game": "Doom", "prevGame": "Quake"})),
    ("stream:raid", json!({"target": "beta", "viewers": 12})),
    ("stream:sub-gift", json!({"user": "Bob", "count": 5})),
    ("stream:redeem", json!({"user": "Bob", "title": "hydrate"})),
  ] {
    dispatch(&f(ty, "fo_one", extra), &mut st, &out);
  }
  assert!(seen(&rx).is_empty());
  // a hostile channel name is no room
  dispatch(&f("stream:raid", "al pha\n", json!({"target": "beta", "viewers": 1})), &mut st, &out);
  assert!(seen(&rx).is_empty());
  // an update for our room is read (the gate may hold it for its twin; it is never an unknown frame)
  dispatch(&f("stream:update", "alpha", json!({"game": "Doom", "prevGame": "Quake"})), &mut st, &out);
  assert!(st.unknown.is_empty());
}

// the room's spike, the followed channels' colours, the room's pin, a mod's held line ending: each is read into its
// one event, and a hostile frame into none
#[test]
fn spike_follow_colour_pin_and_held_end_frames_become_their_events() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  let e =
    got(json!({"type": "moment:spike", "platform": "twitch", "channel": "Alpha", "rate": 120.4, "baseline": 30.0}));
  assert!(
    matches!(e.as_slice(), [NetEvent::Moment { key, text, .. }] if &**key == "alpha" && text.contains("exploding"))
  );
  assert!(got(json!({"type": "moment:spike", "channel": "alpha", "rate": "x"})).is_empty(), "no numbers, no line");
  assert!(got(json!({"type": "moment:spike", "channel": "a b", "rate": 1, "baseline": 1})).is_empty());
  let e = got(json!({"type": "follow:colors", "colors": {"Alpha": "#ff0000", "b c": "#00ff00", "beta": "red"}}));
  assert!(matches!(e.as_slice(), [NetEvent::FollowColors(c)] if c.len() == 1 && &*c[0].0 == "alpha"));
  assert!(got(json!({"type": "follow:colors", "colors": {}})).is_empty());
  let pin = json!({"id": "1", "content": "hello"});
  let e = got(json!({"type": "pin:set", "platform": "kick", "channel": "X_Q", "pin": pin}));
  assert!(matches!(e.as_slice(), [NetEvent::Pin { key, pin: Some(_), .. }] if &**key == "x_q"));
  let e = got(json!({"type": "pin:clear", "platform": "kick", "channel": "x_q"}));
  assert!(matches!(e.as_slice(), [NetEvent::Pin { pin: None, .. }]));
  assert!(got(json!({"type": "pin:set", "platform": "kick", "channel": "x_q"})).is_empty(), "a set with no pin");
  assert!(got(json!({"type": "pin:clear", "platform": "mixer", "channel": "x_q"})).is_empty());
  let e = got(
    json!({"type": "automod:update", "msgId": "abc-123", "broadcasterLogin": "Alpha", "status": "approved", "modLogin": "Mod"}),
  );
  assert!(matches!(e.as_slice(), [NetEvent::HeldEnd { chan, id, .. }] if &**chan == "alpha" && &**id == "abc-123"));
  assert!(got(json!({"type": "automod:update", "broadcasterLogin": "alpha", "status": "denied"})).is_empty(), "no id");
}

// a kick room's recent lines arrive once on opening it, as history; a post, an unhidden post, a whisper, your settings and
// a shutdown notice are each their one event
#[test]
fn backfill_feed_whisper_settings_and_shutdown_frames_become_their_events() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    let end = dispatch(&v, &mut st, &out);
    (end, rx.try_iter().collect::<Vec<_>>())
  };
  let line = |id: &str, text: &str| json!({"id": id, "content": text, "username": "bo"});
  let (end, e) = got(
    json!({"type": "kick-chat-backfill", "channel": "x_q", "messages": [line("k1", "one"), line("k2", "two"), "junk", 7]}),
  );
  assert!(end.is_none());
  assert!(
    matches!(e.as_slice(), [NetEvent::Relay { key, msgs, history: true, .. }] if &**key == "x_q" && msgs.len() == 2),
    "history, the junk entries skipped"
  );
  assert!(got(json!({"type": "kick-chat-backfill", "channel": "x q", "messages": []})).1.is_empty());
  let post = json!({"base36_id": "4a", "content": "hello", "username": "amy", "user_id": 7, "created_at": "2026-12-20T10:00:00Z"});
  let (_, e) = got(json!({"type": "new-message", "data": post}));
  assert!(matches!(e.as_slice(), [NetEvent::FeedLive(p)] if &*p.id == "4a"), "x");
  assert!(got(json!({"type": "new-message", "data": {"content": "no id"}})).1.is_empty());
  assert!(got(json!({"type": "new-message"})).1.is_empty());
  let (_, e) = got(json!({"type": "message:unhidden", "id": "4a"}));
  assert!(matches!(e.as_slice(), [NetEvent::PostUnhidden(i)] if &**i == "4a"));
  assert!(got(json!({"type": "message:unhidden", "id": "4a4a4a4a4a"})).1.is_empty(), "an id past 8 is no id");
  let (_, e) = got(
    json!({"type": "whisper:new", "from_twitch_id": "12", "to_twitch_id": "34", "from_twitch_login": "Amy", "content": "psst"}),
  );
  assert!(matches!(e.as_slice(), [NetEvent::Whispers { items, live: true, .. }] if items.len() == 1), "x");
  assert!(
    got(json!({"type": "whisper:new", "from_twitch_id": "12", "content": ""})).1.is_empty(),
    "no words, no whisper"
  );
  assert!(got(json!({"type": "whisper:new", "content": "x"})).1.is_empty(), "no sender, no whisper");
  let (_, e) = got(json!({"type": "ui-state:update", "state": {"showNamePaints": false}}));
  assert!(matches!(e.as_slice(), [NetEvent::UiState(s)] if !s.is_empty()), "x");
  assert!(got(json!({"type": "ui-state:update", "state": {"noSuchKey": 1}})).1.is_empty());
  assert!(got(json!({"type": "ui-state:update"})).1.is_empty());
  let (end, _) = got(json!({"type": "server:shutdown", "reconnectSpreadMs": 5000}));
  assert!(matches!(end, Some(End::Shutdown(5000))));
  let (end, _) = got(json!({"type": "server:shutdown"}));
  assert!(matches!(end, Some(End::Shutdown(60_000))), "no spread says a minute");
}

// a twitch room's hype train is one line when it starts and one when it ends, in that room's own tab only, olive on
// the hype switch; a hostile level is clamped, and a room we do not hold is nothing
#[test]
fn a_hype_train_is_two_lines_in_its_own_room_only() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.rooms.insert(("twitch", "alpha".into()));
  let frame =
    |ty: &str, ch: &str, level: Value| json!({"type": ty, "platform": "twitch", "channel": ch, "level": level});
  assert!(dispatch(&frame("stream:hype-start", "Alpha", json!(2)), &mut st, &out).is_none());
  assert!(dispatch(&frame("stream:hype-end", "alpha", json!(4)), &mut st, &out).is_none());
  let got: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(got.as_slice(), [NetEvent::Stream(a), NetEvent::Stream(b)]
    if a.tone == stream_events::Tone::Hype && b.tone == stream_events::Tone::Hype
      && &*a.text == "[alpha] ◆ hype train — level 2" && &*b.text == "[alpha] ◆ hype train ended — level 4"),
    "x"
  );
  dispatch(&frame("stream:hype-start", "fo_one", json!(3)), &mut st, &out);
  dispatch(&frame("stream:hype-start", "alpha", json!(99_999_999_999u64)), &mut st, &out);
  dispatch(&frame("stream:hype-end", "alpha", json!("x")), &mut st, &out);
  let more: Vec<_> = rx.try_iter().collect();
  assert!(
    matches!(more.as_slice(), [NetEvent::Stream(a), NetEvent::Stream(b)]
    if a.text.ends_with("level 1000") && b.text.ends_with("level 1")),
    "not our room is nothing, a wild level is clamped"
  );
  assert!(st.unknown.is_empty(), "both are read now");
}

// a youtube leg that is not live says so once: the same word again (the server answers every ask) is no new row,
// and a change of word (connected, then not live again) says it again
#[test]
fn a_youtube_not_live_answer_is_one_event_until_the_status_changes() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  apply(&mut st, Cmd::YtSub("@Chan".into()));
  let status = |s: &str, v: &str| json!({"type": "youtube:status", "channelId": "@chan", "videoId": v, "status": s});
  let said = |rx: &std::sync::mpsc::Receiver<NetEvent>| {
    rx.try_iter().filter(|e| matches!(e, NetEvent::YtStatus { status, .. } if &**status == "not-live")).count()
  };
  for _ in 0..3 {
    dispatch(&status("not-live", ""), &mut st, &out);
  }
  assert_eq!(said(&rx), 1, "three answers, one row");
  dispatch(&status("connected", "vid_AAAAAAA"), &mut st, &out);
  dispatch(&status("not-live", ""), &mut st, &out);
  assert_eq!(said(&rx), 1, "it changed and came back: said again");
}

// the server pushes nothing when a youtube channel goes live after its tab asked: a status that says "not there now"
// puts the feed on the list of those asked again, whatever the frames' own dedup says, and one that is up takes it off
#[test]
fn a_youtube_status_that_is_not_live_is_asked_again_and_a_live_one_is_not() {
  let (tx, _rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  apply(&mut st, Cmd::YtSub("@Chan".into()));
  let status = |s: &str| json!({"type": "youtube:status", "channelId": "@chan", "videoId": "", "status": s});
  let later = |secs: u64| Instant::now() + Duration::from_secs(secs);
  let ask = |st: &mut State, secs: u64| st.yt_asks.due(["@chan"].into_iter(), later(secs)).map(str::to_owned);
  dispatch(&status("not-live"), &mut st, &out);
  assert_eq!(ask(&mut st, 10), None);
  assert_eq!(ask(&mut st, 95).as_deref(), Some("@chan"));
  // the same word again is no news to the tab, but it is an answer: the wait starts over
  dispatch(&status("not-live"), &mut st, &out);
  assert_eq!(ask(&mut st, 100), None);
  dispatch(
    &json!({"type": "youtube:status", "channelId": "@chan", "videoId": "vid_AAAAAAA", "status": "connected"}),
    &mut st,
    &out,
  );
  assert_eq!(ask(&mut st, 9999), None, "up: nothing to ask");
  dispatch(&status("ended"), &mut st, &out);
  // (the clock is faked by adding to now: the asks above moved the last one to 9999s ahead)
  assert_eq!(ask(&mut st, 9999 + 95).as_deref(), Some("@chan"), "a stream that ended is asked about too");
  apply(&mut st, Cmd::YtUnsub("@Chan".into()));
  assert_eq!(ask(&mut st, 99999), None, "closed: never asked");
}

// a device with a twitch sign-in and no heatsync login reads who is live at twitch itself (followrows.rs): what it
// finds goes through the very arm the server's frames do, so a go-live and a switch are the same lines
#[test]
fn the_devices_own_poll_makes_the_same_lines_as_the_servers_frames() {
  use crate::model::followrows::{Row, Tracker};
  let row = |g: &str| Row { game: g.into(), title: "t".into(), name: "".into(), id: "11".into(), started: 0 };
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  st.gate.start(0);
  let mut t = Tracker::default();
  assert!(t.step(vec![("alpha".into(), row("Chess"))], true).is_empty());
  let frames = t.step(vec![("alpha".into(), row("Go")), ("beta".into(), row("Chess"))], true);
  assert!(frames.iter().all(followed_frame));
  for f in &frames {
    assert!(dispatch(f, &mut st, &out).is_none());
  }
  let mut lines: Vec<_> =
    rx.try_iter().filter_map(|e| if let NetEvent::Stream(l) = e { Some(l) } else { None }).collect();
  lines.extend(st.gate.due(crate::util::time::now_ms() + 60_000)); // a switch waits a moment for a go-live twin
  let text: Vec<&str> = lines.iter().map(|l| &*l.text).collect();
  assert_eq!(text, ["[beta] ◆ went live — Chess", "[alpha] ◆ switched — Go"]);
  assert_eq!(lines[0].user_id.as_deref(), Some("11"));
  assert!(!followed_frame(&json!({"type": "message-deleted"})), "only the three follow frames are taken");
  assert!(!followed_frame(&json!({"type": "stream:online"})), "a room's frame is the server's alone");
}

// the room's copy of a line of yours (said on another device) is read only when it names a login of yours, and
// only as a plain line in a room we are in
#[test]
fn the_room_copy_of_your_own_line_is_read_and_nobody_elses() {
  let frame = |ch: &str, user: &str, ty: &str| {
    json!({"type": "irc:message", "channel": ch, "message": {"type": ty, "id": "abc", "username": user,
      "displayName": "Me", "userId": "1", "content": "hi\nthere; x", "color": "#FF0000", "badges": "", "timestamp": 5}})
  };
  let said = |v: &Value| {
    heard_by(v, &["me_dev", "@yt_name", "Bad Name!"])
      .into_iter()
      .filter_map(|e| match e {
        NetEvent::HsOwn { chan, msg } => Some((chan, msg.login.clone(), msg.body.to_string())),
        _ => None,
      })
      .collect::<Vec<_>>()
  };
  assert_eq!(
    said(&frame("fo_one", "me_dev", "privmsg")),
    [("fo_one".into(), "me_dev".into(), "hi\nthere; x".to_owned())]
  );
  assert!(said(&frame("fo_one", "bob", "privmsg")).is_empty(), "someone else");
  assert!(said(&frame("fo_one", "me_dev", "usernotice")).is_empty(), "not a plain line");
  assert!(said(&frame("x_q", "me_dev", "privmsg")).is_empty(), "not a room we are in");
  assert!(said(&frame("fo_one", "yt_name", "privmsg")).len() == 1, "a name with the @ youtube writes is bare here");
  let mut hostile = frame("fo_one", "me_dev", "privmsg");
  hostile["message"]["id"] = json!("a".repeat(101));
  assert!(said(&hostile).is_empty(), "an id too long");
}

// HS_TRACE_FOLLOW: sign-in and follow frames say their type and channel, and nothing anyone said
#[test]
fn the_follow_trace_names_the_sign_in_and_each_follow_frame_and_no_words() {
  let mut st = State::default();
  st.rooms.insert(("kick", "asmon".into()));
  let line = |v: Value| follow_line(v.get("type").and_then(Value::as_str).unwrap(), &v, &st);
  assert_eq!(
    line(json!({"type": "authenticated", "userId": "u1", "worker": "w2"})).as_deref(),
    Some("authenticated yes fields=type,userId,worker")
  );
  assert_eq!(line(json!({"type": "authentication_failed"})).as_deref(), Some("authenticated no"));
  assert_eq!(
    line(json!({"type": "error", "message": "too many connections"})).as_deref(),
    Some("error too many connections")
  );
  let f = json!({"type": "follow:stream:online", "platform": "kick", "channel": "Asmon", "game": "SECRETGAME", "title": "SECRETTITLE"});
  let got = line(f.clone()).unwrap();
  assert_eq!(got, "follow:stream:online kick/Asmon tabbed=true socket_authed=false");
  assert!(!got.contains("SECRET"));
  assert!(
    line(json!({"type": "follow:stream:update", "platform": "twitch", "channel": "a b"})).unwrap().contains("twitch/?")
  );
  assert!(line(json!({"type": "chat:message"})).is_none());
}

// the live frame of a picture post whose scan is still running, as the server sends it to every socket: no file,
// held as scan_pending, being checked. it reaches the feed as a post that is drawn "being checked", never dropped
// and never as "no picture"; the scan's word follows as message:approved / message:flagged
#[test]
fn a_picture_post_frame_held_for_its_scan_arrives_pending_and_its_verdicts_follow() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  let frame = json!({"type": "new-message", "data": {"base36_id": "0000b1", "username": "bob", "user_id": "9",
    "content": "look", "created_at": "2026-12-31T00:00:00Z", "has_media": true, "media": [], "media_url": null,
    "thumbnail_url": null, "media_held": ["scan_pending"], "moderation_pending": true}});
  match got(frame).as_slice() {
    [NetEvent::FeedLive(p)] => {
      assert!(p.pending && p.withheld && p.media.is_empty() && p.media_count == 1);
      assert_eq!(p.cats.as_ref(), ["scan_pending".into()]);
    }
    other => panic!("the post must reach the feed, got {} events", other.len()),
  }
  assert!(matches!(
    got(json!({"type": "message:approved", "id": "0000b1"})).as_slice(),
    [NetEvent::PostModerated(i, pushed::Mod::Approved)] if &**i == "0000b1"
  ));
  assert!(matches!(
    got(json!({"type": "message:flagged", "id": "0000b1", "categories": ["nsfw"]})).as_slice(),
    [NetEvent::PostModerated(_, pushed::Mod::Flagged(c))] if *c == vec![Box::<str>::from("nsfw")]
  ));
}

// the site's contract (every new field optional): `emote:removed` carries hash and ver, `emotes:ver` follows every connect
#[test]
fn the_versioned_frames_are_read_and_the_old_fields_still_work() {
  let (tx, rx) = std::sync::mpsc::channel();
  let out = Out::Pipe(tx);
  let mut st = State::default();
  let mut got = |v: Value| {
    assert!(dispatch(&v, &mut st, &out).is_none());
    rx.try_iter().collect::<Vec<_>>()
  };
  let e = got(json!({"type": "emote:removed", "slot": 12, "name": "Clap", "hash": "4be0", "ver": 9}));
  assert!(matches!(e.as_slice(), [NetEvent::Inventory { removed: Some(n) }] if &**n == "Clap"));
  let e = got(json!({"type": "emote:added", "slot": 12, "name": "Clap", "emoteId": 481, "hash": "4be0", "ver": 10}));
  assert!(matches!(e.as_slice(), [NetEvent::Inventory { removed: None }]));
  let e = got(json!({"type": "emotes:ver", "ver": 7}));
  assert!(matches!(e.as_slice(), [NetEvent::EmoteVer(Some(7))]));
  let e = got(json!({"type": "emotes:ver", "ver": 0}));
  assert!(matches!(e.as_slice(), [NetEvent::EmoteVer(Some(0))]), "zero is a version");
  let e = got(json!({"type": "emotes:ver"}));
  assert!(matches!(e.as_slice(), [NetEvent::EmoteVer(None)]), "left out: unknown");
  let e = got(json!({"type": "emotes:ver", "ver": "x"}));
  assert!(matches!(e.as_slice(), [NetEvent::EmoteVer(None)]));
}
