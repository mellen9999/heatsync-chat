// the colour of each action word in a message menu. one map for every heatsync app: the site's
// shared/menu-actions.vectors.json, held here byte for byte (src/ui/menu-actions.vectors.json). an action's
// words are bold in its kind's colour (reply blue, mention magenta, copy green, open cyan, mod yellow, delete
// and ban red, the rest the text colour); a name in the row is dim and not bold (ui/menu.rs draws it).
// the tests below fail when this port and the file differ, or when a row of the line menu has no id
use super::pop::Act;
use crate::model::modcmd::Verb;
use crate::ui::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
  Reply,
  Mention,
  Copy,
  Open,
  Mod,
  Danger,
  Plain,
}

impl Kind {
  // the theme colour it is drawn in (the map's slot: blue, magenta, green, cyan, yellow, red, fg)
  pub fn ink(self) -> u32 {
    match self {
      Kind::Reply => theme::blue(),
      Kind::Mention => theme::magenta(),
      Kind::Copy => theme::green(),
      Kind::Open => theme::cyan(),
      Kind::Mod => theme::yellow(),
      Kind::Danger => theme::red(),
      Kind::Plain => theme::fg(),
    }
  }
}

// the map's `actions`: the kind of an action id
pub fn kind(id: &str) -> Option<Kind> {
  Some(match id {
    "reply" | "quote" => Kind::Reply,
    "mention" | "whisper" | "dm" => Kind::Mention,
    "copy_name" | "copy_message" | "copy_link" | "copy_thread" | "copy_to_input" | "copy_emoji" | "copy_shortcode"
    | "share" | "repost" => Kind::Copy,
    "profile" | "card" | "logs" | "thread" | "filter" | "viewer_card" | "open" => Kind::Open,
    "timeout" | "purge" | "unban" | "warn" | "shoutout" | "pin" | "unpin" | "blocked_terms" | "chat_modes"
    | "shield" | "mod_tools" | "vip" | "unvip" | "mod" | "unmod" | "held_allow" | "held_deny" => Kind::Mod,
    "delete" | "delete_message" | "ban" | "block" | "report" | "remove_post" => Kind::Danger,
    "follow" | "unfollow" | "unblock" | "mute" | "unmute" | "hide" | "unhide" | "hide_in_tab" | "unhide_in_tab"
    | "no_pings" | "allow_pings" | "paint_hide" | "paint_show" | "hide_events" | "upvote" | "remove_upvote"
    | "bookmark" | "remove_bookmark" | "add_to_set" | "remove_from_set" | "edit" | "note" | "block_emote" | "clip"
    | "cancel" => Kind::Plain,
    _ => return None,
  })
}

// the action id of a line menu row. None: the row is not an action on a message or its sender (a login
// row, a question's answers, the message box's own menu), and is drawn plain
pub fn id(act: Act) -> Option<&'static str> {
  Some(match act {
    Act::Reply => "reply",
    Act::OpToFeed => "quote",
    Act::Mention => "mention",
    Act::Whisper => "whisper",
    Act::Dm => "dm",
    Act::Open(_) | Act::OpenUrl(_) => "open",
    Act::CopyUrl(_) => "copy_link",
    Act::CopyName => "copy_name",
    Act::CopyMessage => "copy_message",
    Act::CopyLink => "copy_link",
    Act::CopyThread => "copy_thread",
    Act::Quote => "copy_to_input",
    Act::Card => "card",
    Act::Logs => "logs",
    Act::FilterTo => "filter",
    Act::Viewer => "viewer_card",
    Act::Do(Verb::Timeout(_)) => "timeout",
    Act::Do(Verb::Purge) => "purge",
    Act::Do(Verb::Unban) => "unban",
    Act::Warn => "warn",
    Act::Shoutout => "shoutout",
    Act::Pin => "pin",
    Act::Unpin => "unpin",
    Act::BlockedTerms => "blocked_terms",
    Act::Vip(true) => "vip",
    Act::Vip(false) => "unvip",
    Act::Mod(true) => "mod",
    Act::Mod(false) => "unmod",
    Act::Held(true) => "held_allow",
    Act::Held(false) => "held_deny",
    Act::Do(Verb::Delete) => "delete_message",
    Act::Do(Verb::Ban) => "ban",
    Act::Block => "block",
    Act::Report => "report",
    Act::Delete | Act::DmAsk => "delete",
    Act::Follow(true) => "follow",
    Act::Follow(false) => "unfollow",
    Act::Unblock => "unblock",
    Act::Mute => "mute",
    Act::Unmute => "unmute",
    Act::HideInTab(true) => "hide_in_tab",
    Act::HideInTab(false) => "unhide_in_tab",
    Act::NoPings => "no_pings",
    Act::AllowPings => "allow_pings",
    // one row flips the paint: hide and show are the same kind
    Act::Paint => "paint_hide",
    Act::HideEvents => "hide_events",
    Act::Upvote => "upvote",
    Act::Bookmark => "bookmark",
    Act::Edit => "edit",
    Act::Note => "note",
    Act::Clip => "clip",
    _ => return None,
  })
}

// the colour a menu row's action is drawn in (ui::menu::Menu::inked)
pub fn ink(act: &Act) -> Option<u32> {
  id(*act).and_then(kind).map(Kind::ink)
}

#[cfg(test)]
mod tests {
  use super::super::engage::PostCtx;
  use super::super::pop::{Ctx, Who, line_rows};
  use super::*;
  use crate::model::message::Platform;
  use serde_json::Value;

  const MAP: &str = include_str!("../ui/menu-actions.vectors.json");

  fn map() -> Value {
    serde_json::from_str(MAP).expect("the map parses")
  }

  fn name(k: Kind) -> &'static str {
    match k {
      Kind::Reply => "reply",
      Kind::Mention => "mention",
      Kind::Copy => "copy",
      Kind::Open => "open",
      Kind::Mod => "mod",
      Kind::Danger => "danger",
      Kind::Plain => "plain",
    }
  }

  const KINDS: [Kind; 7] = [Kind::Reply, Kind::Mention, Kind::Copy, Kind::Open, Kind::Mod, Kind::Danger, Kind::Plain];

  // the theme colour a slot of the map names
  fn slot(s: &str) -> u32 {
    match s {
      "fg" => theme::fg(),
      "dim" => theme::dim(),
      "red" => theme::red(),
      "green" => theme::green(),
      "yellow" => theme::yellow(),
      "blue" => theme::blue(),
      "magenta" => theme::magenta(),
      "cyan" => theme::cyan(),
      other => panic!("a slot this app does not know: {other}"),
    }
  }

  #[test]
  fn the_map_is_a_version_this_port_knows() {
    let m = map();
    assert_eq!(m["version"], 1);
    assert_eq!(m["bold"], true, "an action word is bold: colour is never the only sign of it");
    assert_eq!(m["extra"], "dim", "ui/menu.rs draws a name in theme::dim()");
    // a field this port does not know is a failure, never a skip
    let mut keys: Vec<&str> = m.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["about", "actions", "bold", "extra", "kinds", "slots", "version"]);
  }

  #[test]
  fn every_action_of_the_map_has_the_maps_kind_here() {
    let m = map();
    let actions = m["actions"].as_object().unwrap();
    assert!(actions.len() > 40);
    for (id, k) in actions {
      assert_eq!(kind(id).map(name), k.as_str(), "{id}");
    }
    assert_eq!(kind("no_such_action"), None);
  }

  #[test]
  fn every_kind_is_drawn_in_the_maps_colour() {
    let m = map();
    let kinds = m["kinds"].as_object().unwrap();
    assert_eq!(kinds.len(), KINDS.len());
    for k in KINDS {
      let s = kinds[name(k)].as_str().unwrap();
      assert_eq!(k.ink(), slot(s), "{} is {s}", name(k));
    }
    // no two kinds look the same
    let mut inks: Vec<u32> = KINDS.iter().map(|k| k.ink()).collect();
    inks.sort_unstable();
    inks.dedup();
    assert_eq!(inks.len(), KINDS.len());
  }

  // every act the line menu can show, the person and moderator rows included
  fn line_acts() -> Vec<Act> {
    let who = |own| Who { platform: Platform::Twitch, own, chan: true, nick: "bob".into(), noted: false };
    let post = |own| PostCtx { out: false, own, voted: false, marked: false, left: Some(60_000) };
    let mut acts = Vec::new();
    for own in [false, true] {
      for pin in [Some(false), Some(true)] {
        let c = Ctx {
          who: Some(who(own)),
          can_reply: true,
          chat_tab: true,
          paint: Some(false),
          post: Some(post(own)),
          op: true,
          link: true,
          pin,
          thread: true,
        };
        acts.extend(line_rows(&c, Vec::new(), Vec::new()).into_iter().map(|r| r.0));
      }
    }
    // the person's rows and a moderator's (App::person_split), and the rows other menus of a line add
    acts.extend([
      Act::Mention,
      Act::Whisper,
      Act::Mute,
      Act::Unmute,
      Act::NoPings,
      Act::AllowPings,
      Act::Block,
      Act::Unblock,
      Act::HideInTab(true),
      Act::HideInTab(false),
      Act::Do(Verb::Delete),
      Act::Do(Verb::Timeout(600)),
      Act::Do(Verb::Purge),
      Act::Do(Verb::Ban),
      Act::Do(Verb::Unban),
      Act::Warn,
      Act::Shoutout,
      Act::BlockedTerms,
      Act::Vip(true),
      Act::Vip(false),
      Act::Mod(true),
      Act::Mod(false),
      Act::Held(true),
      Act::Held(false),
      Act::HideEvents,
      Act::DmAsk,
      // the user card's own rows (card.rs card_rows)
      Act::Logs,
      Act::Follow(true),
      Act::Follow(false),
      Act::Clip,
    ]);
    acts
  }

  #[test]
  fn no_row_of_the_line_menu_is_left_without_an_action_id() {
    let m = map();
    let actions = m["actions"].as_object().unwrap();
    let acts = line_acts();
    assert!(acts.len() > 40);
    for act in acts {
      let id = id(act).unwrap_or_else(|| panic!("{act:?} has no action id"));
      assert!(actions.contains_key(id), "{act:?} -> {id} is not in the map");
      assert!(ink(&act).is_some());
    }
  }

  #[test]
  fn the_asked_colours() {
    assert_eq!(ink(&Act::Reply), Some(theme::blue()));
    assert_eq!(ink(&Act::Mention), Some(theme::magenta()));
    assert_eq!(ink(&Act::CopyMessage), Some(theme::green()));
    assert_eq!(ink(&Act::Logs), Some(theme::cyan()));
    assert_eq!(ink(&Act::Do(Verb::Timeout(60))), Some(theme::yellow()));
    assert_eq!(ink(&Act::Do(Verb::Ban)), Some(theme::red()));
    assert_eq!(ink(&Act::Delete), Some(theme::red()));
    assert_eq!(ink(&Act::Mute), Some(theme::fg()));
    // not an action on a message: drawn as it was
    assert_eq!(ink(&Act::Logout), None);
    assert_eq!(ink(&Act::Yes), None);
    assert_eq!(ink(&Act::BoxPaste), None);
  }
}
