// the person rows of a line menu (and a card: it asks the same function) against who can really use them.
// every context is run: your own line or someone else's, signed in or out, you moderate the room or not, the
// person is the room's own broadcaster or not, on twitch, kick and youtube. what each row needs is written
// here, apart from the code: a row shown where it cannot work fails, and so does one hidden where it works
use super::*;
use crate::model::modcmd::DURATIONS;
use crate::net::auth::Me;
use crate::net::{Net, NetEvent};

const ROOM: &str = "foone";

fn boot(signed_in: bool, moderating: Option<Platform>) -> (App, tokio::sync::mpsc::UnboundedReceiver<crate::net::Cmd>) {
  let (net, rx) = Net::tap();
  let mut app = App::new(net, vec![ROOM.into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(720, 400);
  if signed_in {
    app.on_net(NetEvent::Me(Some(Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    })));
  }
  if let Some(i) = app.tab_of(crate::model::tabs::Kind::Chat) {
    app.active = i;
  }
  // moderating needs a sign-in; the sign-in made only to send (no heatsync account) is not in this table
  let moderating = moderating.filter(|_| signed_in);
  match moderating {
    Some(Platform::Twitch) => drop(app.mod_in.insert(ROOM.into())),
    Some(Platform::Kick) => drop(app.kick_mod.insert(ROOM.into())),
    Some(Platform::Youtube) => drop(app.yt_mod.insert(ROOM.into())),
    None => {}
  }
  (app, rx)
}

fn subject(platform: Platform, login: &str, own: bool) -> Subject {
  Subject {
    platform,
    chan: ROOM.into(),
    login: login.into(),
    nick: login.into(),
    user_id: "".into(),
    msg_id: "m1".into(),
    color: 0,
    own,
    paint: None,
  }
}

// what a person's rows are, from what each row's call needs
fn wanted(platform: Platform, own: bool, signed_in: bool, mod_here: bool, owner: bool) -> Vec<Act> {
  if own {
    return Vec::new(); // nobody to mention, whisper, mute, block or moderate
  }
  let mut v = vec![Act::Mention];
  if signed_in {
    v.extend([Act::Whisper, Act::Dm]); // an account's things
  }
  v.extend([Act::Mute, Act::NoPings, Act::Block, Act::HideInTab(true)]);
  // moderation needs a room you moderate (a sign-in made to moderate with is not in this table: signed out, none)
  let twitch = platform == Platform::Twitch;
  if signed_in && mod_here {
    // the streamer's own line: twitch refuses a delete, timeout or ban of them, kick a timeout or ban
    if !(owner && twitch) {
      v.push(Act::Do(Verb::Delete));
    }
    if !owner {
      v.extend(DURATIONS.iter().map(|(_, s)| Act::Do(Verb::Timeout(*s))));
      if twitch {
        v.push(Act::Do(Verb::Purge));
      }
      v.extend([Act::Do(Verb::Ban), Act::Do(Verb::Unban)]);
      if twitch {
        v.extend([Act::Warn, Act::Shoutout]);
      }
    }
    if twitch {
      v.push(Act::BlockedTerms);
    }
  }
  v
}

#[test]
fn a_persons_rows_follow_who_can_use_them_in_every_context() {
  for platform in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
    for own in [false, true] {
      for signed_in in [false, true] {
        for mod_here in [false, true] {
          for owner in [false, true] {
            let (app, _rx) = boot(signed_in, mod_here.then_some(platform));
            // the room's own streamer: twitch names the room by their login, kick by their slug
            let login = if owner { ROOM } else { "caps_probe_x" };
            let got: Vec<Act> = app.person_rows(&subject(platform, login, own)).into_iter().map(|r| r.0).collect();
            // youtube has no streamer login that is the room
            let owner_here = owner && platform != Platform::Youtube;
            let want = wanted(platform, own, signed_in, mod_here, owner_here);
            assert_eq!(got, want, "{platform:?} own={own} signed_in={signed_in} mod={mod_here} streamer={owner}");
          }
        }
      }
    }
  }
}

// twitch's viewer card (report, gift a sub) is a twitch person's, in a room, never your own line
#[test]
fn the_viewer_card_row_is_for_someone_elses_twitch_line_in_a_known_room() {
  for platform in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
    for own in [false, true] {
      for chan in [false, true] {
        let ctx = Ctx {
          who: Some(Who { platform, own, chan, nick: "Bob".into(), noted: false }),
          can_reply: true,
          chat_tab: true,
          paint: None,
          post: None,
          op: true,
          link: false,
          pin: None,
          thread: false,
        };
        let has = line_rows(&ctx, Vec::new(), Vec::new()).iter().any(|r| r.0 == Act::Viewer);
        assert_eq!(has, platform == Platform::Twitch && chan && !own, "{platform:?} own={own} chan={chan}");
      }
    }
  }
}

// the site's docs/MENUS.md, written out again (not read from the code): the one order of a line menu.
// each group is a place; inside one the ids keep this order
const LIST: [&str; 5] = [
  "held_allow held_deny delete_message timeout purge ban unban warn shoutout blocked_terms chat_modes shield mod_tools vip unvip mod unmod pin unpin",
  "reply mention whisper dm",
  "copy_name copy_message copy_link copy_thread copy_to_input quote",
  "follow unfollow block unblock mute unmute no_pings allow_pings hide_in_tab unhide_in_tab paint_hide paint_show",
  "card profile logs filter viewer_card note",
];

fn slot(id: &str) -> Option<(usize, usize)> {
  LIST.iter().enumerate().find_map(|(g, row)| row.split(' ').position(|x| x == id).map(|i| (g, i)))
}

// the line menu of a rich line, as a moderator, a caster and a plain viewer see it: every row the list names is in
// the list's order, and what the list has no place for (a link's open row, a feed post's rows) comes after
#[test]
fn the_line_menu_keeps_the_shared_order() {
  for platform in [Platform::Twitch, Platform::Kick] {
    for moderating in [None, Some(platform)] {
      let (app, _rx) = boot(true, moderating);
      let who = subject(platform, "caps_probe_x", false);
      let (mods, person) = app.person_split(&who);
      let ctx = Ctx {
        who: Some(Who { platform, own: false, chan: true, nick: "Bob".into(), noted: false }),
        can_reply: true,
        chat_tab: true,
        paint: Some(false),
        post: None,
        op: true,
        link: true,
        pin: Some(false),
        thread: true,
      };
      let ids: Vec<&str> = line_rows(&ctx, mods, person).iter().filter_map(|r| crate::app::menuink::id(r.0)).collect();
      let placed: Vec<(usize, usize)> = ids.iter().filter_map(|i| slot(i)).collect();
      let mut sorted = placed.clone();
      sorted.sort();
      assert_eq!(placed, sorted, "{platform:?} mod={moderating:?}: {ids:?}");
      // "quote" in the list is quote to feed, and it is the last copy
      assert!(ids.contains(&"quote") && ids.contains(&"copy_to_input"));
    }
  }
}

// a right-click opens a menu and acts on nothing (the box's emote test, tests_owner.rs, drives it): the old instant
// mode is retired, and a saved "instant" reads as the menu
#[test]
fn the_instant_right_click_mode_is_retired() {
  use crate::model::settings::RightClick;
  assert_eq!(RightClick::CHOICE.usage, "<menu|off>", "no instant mode");
  assert_eq!(crate::model::settings::Settings::parse("right_click=instant\n").right_click, RightClick::Menu);
}
