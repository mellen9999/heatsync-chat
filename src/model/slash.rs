// every /command the message box takes, with its arguments and what it does: tab completes from
// here and the / list shows it (ext slash-registry). settings switches come from the schema
use super::schema::{self, Ctl};
#[cfg(test)]
use crate::i18n::t;

pub struct Slash {
  pub name: &'static str,
  pub args: &'static str,
  // the i18n key of what it does, shown through `t`
  pub desc: &'static str,
}

const fn s(name: &'static str, args: &'static str, desc: &'static str) -> Slash {
  Slash { name, args, desc }
}

const FIXED: [Slash; 110] = [
  s("/op", "<text>", "keys.cmd.op"),
  s("/re", "<text>", "keys.cmd.re"),
  s("/me", "<text>", "keys.cmd.me"),
  s("//", "<text>", "keys.cmd.escape"),
  s("/w", "<user> [text]", "keys.cmd.w"),
  s("/dm", "<user> [text]", "keys.cmd.dm"),
  s("/r", "<text>", "keys.cmd.r"),
  s("/join", "<channel>", "keys.cmd.join"),
  s("/j", "<channel>", "keys.cmd.join"),
  s("/part", "[channel]", "keys.cmd.part"),
  s("/leave", "[channel]", "keys.cmd.part"),
  s("/close", "[channel]", "keys.cmd.part"),
  s("/mentions", "", "keys.cmd.tab"),
  s("/feed", "", "keys.cmd.tab"),
  s("/whispers", "", "keys.cmd.tab"),
  s("/modlog", "", "keys.cmd.tab"),
  s("/keep", "", "keys.cmd.keep"),
  s("/sharelayout", "", "keys.cmd.sharelayout"),
  s("/layout", "<link>", "keys.cmd.layout"),
  s("/watch", "", "keys.cmd.watch"),
  s("/ban", "<user> [reason]", "keys.cmd.ban"),
  s("/timeout", "<user> [seconds] [reason]", "keys.cmd.timeout"),
  s("/unban", "<user>", "keys.cmd.unban"),
  s("/delete", "<message-id>", "keys.cmd.delete"),
  s("/purge", "<user>", "keys.cmd.purge"),
  s("/nuke", "<term> [seconds]", "keys.cmd.nuke"),
  s("/warn", "<user> <reason>", "keys.cmd.warn"),
  s("/shoutout", "<user>", "keys.cmd.shoutout"),
  s("/so", "<user>", "keys.cmd.so"),
  s("/shield", "[on|off]", "keys.cmd.shield"),
  s("/announce", "[blue|green|orange|purple] <text>", "keys.cmd.announce"),
  s("/vip", "<user>", "keys.cmd.vip"),
  s("/unvip", "<user>", "keys.cmd.unvip"),
  s("/mod", "<user>", "keys.cmd.mod"),
  s("/unmod", "<user>", "keys.cmd.unmod"),
  s("/raid", "<channel>", "keys.cmd.raid"),
  s("/color", "<name|#hex>", "keys.cmd.color"),
  s("/poll", "<title> | <a> | <b> [| secs]", "keys.cmd.poll"),
  s("/endpoll", "", "keys.cmd.endpoll"),
  s("/prediction", "<title> | <a> | <b> [| secs]", "keys.cmd.prediction"),
  s("/lockprediction", "", "keys.cmd.lockprediction"),
  s("/resolveprediction", "<n>", "keys.cmd.resolveprediction"),
  s("/cancelprediction", "", "keys.cmd.cancelprediction"),
  s("/modtools", "", "keys.cmd.modtools"),
  s("/unbanrequests", "", "keys.cmd.unbanrequests"),
  s("/blocked", "", "keys.cmd.blocked"),
  s("/summary", "", "keys.cmd.summary"),
  s("/status", "[channel]", "keys.cmd.status"),
  s("/predictions", "", "keys.cmd.predictions"),
  s("/slow", "[seconds|off]", "keys.cmd.slow"),
  s("/followers", "[10m|1h|1d|off]", "keys.cmd.followers"),
  s("/emoteonly", "[off]", "keys.cmd.emoteonly"),
  s("/subscribers", "[off]", "keys.cmd.subscribers"),
  s("/unique", "[off]", "keys.cmd.unique"),
  s("/modes", "[channel]", "keys.cmd.modes"),
  s("/mute", "<user> [10m|2h|3d|perm]", "keys.cmd.mute"),
  s("/unmute", "<user>", "keys.cmd.unmute"),
  s("/block", "<user>", "keys.cmd.block"),
  s("/unblock", "<user>", "keys.cmd.unblock"),
  s("/hide", "<user|tab>", "keys.cmd.hide"),
  s("/unhide", "<user>", "keys.cmd.unhide"),
  s("/show", "<tab>", "keys.cmd.show"),
  s("/note", "<user> [text]", "keys.cmd.note"),
  s("/delnote", "<user>", "keys.cmd.delnote"),
  s("/reset", "", "keys.cmd.reset"),
  s("/exportsettings", "", "keys.cmd.exportsettings"),
  s("/importsettings", "", "keys.cmd.importsettings"),
  s("/banreason", "[reason]", "keys.cmd.banreason"),
  s("/modbuttons", "[x 1m 10m 1h 24h 7d purge ban unban | off]", "keys.cmd.modbuttons"),
  s("/unbanreason", "<reason>", "keys.cmd.unbanreason"),
  s("/rule", "[add|edit|notify|sound|volume|del|on|off|up|down|list] ...", "keys.cmd.rule"),
  s("/mutes", "", "keys.cmd.mutes"),
  s("/nopings", "[user]", "keys.cmd.nopings"),
  s("/pings", "<user>", "keys.cmd.pings"),
  s("/blocks", "", "keys.cmd.blocks"),
  s("/login", "[twitch|kick|youtube]", "keys.cmd.login"),
  s("/logout", "", "keys.cmd.logout"),
  s("/account", "", "keys.cmd.account"),
  s("/following", "", "keys.cmd.following"),
  s("/live", "", "keys.cmd.live"),
  s("/import", "", "keys.cmd.import"),
  s("/allowfollows", "", "keys.cmd.allowfollows"),
  s("/emotes", "[code | load | name | bring]", "keys.cmd.emotes"),
  s("/settings", "", "keys.cmd.settings"),
  s("/keys", "", "keys.cmd.keys"),
  s("/help", "[command]", "keys.cmd.help"),
  s("/tour", "", "keys.cmd.tour"),
  s("/set", "<setting> <value>", "keys.cmd.set"),
  s("/tab", "<name>", "keys.cmd.tab"),
  s("/user", "<name>", "keys.cmd.user"),
  s("/follow", "<name>", "keys.cmd.follow"),
  s("/unfollow", "<name>", "keys.cmd.unfollow"),
  s("/kickfollows", "<names>", "keys.cmd.kickfollows"),
  s("/clearsent", "", "keys.cmd.clearsent"),
  s("/lclear", "", "keys.cmd.lclear"),
  s("/saved", "", "keys.cmd.saved"),
  s("/readall", "", "keys.cmd.readall"),
  s("/trending", "", "keys.cmd.trending"),
  s("/top", "", "keys.cmd.top"),
  s("/cats", "", "keys.cmd.cats"),
  s("/tag", "<name>", "keys.cmd.tag"),
  s("/untag", "<name>", "keys.cmd.untag"),
  s("/tags", "", "keys.cmd.tags"),
  s("/vod", "<id|link> [time]", "keys.cmd.vod"),
  s("/feedback", "", "keys.cmd.feedback"),
  s("/search", "<words>", "keys.cmd.search"),
  s("/searchposts", "<words>", "keys.cmd.searchposts"),
  s("/shrug", "[text]", "keys.cmd.shrug"),
  s("/tableflip", "[text]", "keys.cmd.tableflip"),
  s("/unflip", "[text]", "keys.cmd.unflip"),
];

impl Slash {
  // takes no argument, or only an optional one: typed out in full it is complete
  pub fn runs_alone(&self) -> bool {
    self.args.is_empty() || self.args.starts_with('[')
  }
}

// the box holds exactly this command, whole, and it needs nothing more: Enter runs it instead of filling
// in what is already there (the ext's slashRunsAsTyped)
pub fn runs_as_typed(c: &Slash, typed: &str) -> bool {
  c.runs_alone() && typed.trim().eq_ignore_ascii_case(c.name)
}

// the command word a line names: `/` and a letter start one, up to the first space (the ext's /^\/[a-zA-Z]/, the
// terminal's rule). `/`, `/ x`, `/:)`, `/3` and `/ツ` are text
pub fn word(text: &str) -> Option<&str> {
  let t = text.trim().strip_prefix('/')?;
  t.starts_with(|c: char| c.is_ascii_alphabetic()).then(|| t.split(char::is_whitespace).next().unwrap_or(t))
}

// `/me` is a line's own form (a room's action), not a command of ours: it reaches the room as typed
pub fn is_me(word: &str) -> bool {
  word.eq_ignore_ascii_case("me")
}

// the line starts with two slashes: the person means a line that starts with one
pub fn escaped(text: &str) -> bool {
  text.trim().starts_with("//")
}

// what a line says once it leaves the box: `//x` is `/x` (the terminal's rule), `/ME x` is `/me x` (what the
// platforms and the row logic read). everything else as typed
pub fn said(text: &str) -> std::borrow::Cow<'_, str> {
  use std::borrow::Cow;
  if escaped(text) {
    return Cow::Owned(text.trim().strip_prefix('/').unwrap_or(text).to_owned());
  }
  match word(text) {
    Some(w) if is_me(w) && w != "me" => Cow::Owned(format!("/me{}", &text.trim()[1 + w.len()..])),
    _ => Cow::Borrowed(text),
  }
}

pub fn all() -> Vec<Slash> {
  let switches = schema::DEFS.iter().filter_map(|d| match d.ctl {
    Ctl::Pill(..) => Some(s(d.cmd?, "[on|off]", d.label_key())),
    Ctl::Zoom => Some(s(d.cmd?, "[percent]", d.label_key())),
    Ctl::Side => Some(s(d.cmd?, "<top|bottom|left|right>", d.label_key())),
    Ctl::Counter => Some(s(d.cmd?, "<unread|heat|off>", d.label_key())),
    Ctl::Pick(c, ..) => Some(s(d.cmd?, c.usage, d.label_key())),
    Ctl::Text(w) => Some(s(d.cmd?, w.usage, d.label_key())),
    _ => None,
  });
  FIXED.into_iter().chain(switches).collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_whole_command_that_needs_nothing_runs_as_typed() {
    let all = all();
    let by = |n: &str| all.iter().find(|c| c.name == n).unwrap();
    assert!(runs_as_typed(by("/lclear"), "/lclear"));
    assert!(runs_as_typed(by("/lclear"), " /LClear "));
    // an optional argument still runs bare; a required one never does; a part of a name is not the name
    assert!(runs_as_typed(by("/shrug"), "/shrug"));
    assert!(!runs_as_typed(by("/op"), "/op"));
    assert!(!runs_as_typed(by("/lclear"), "/lcle"));
  }

  #[test]
  fn a_command_word_is_a_slash_and_a_letter() {
    assert_eq!(word("/shurg x"), Some("shurg"));
    assert_eq!(word("  /ME waves"), Some("ME"));
    assert_eq!(word("/r/foo"), Some("r/foo"));
    for text in ["/", "/ x", "/:)", "/3", "/ツ", "hi /x", "", "//x"] {
      assert_eq!(word(text), None, "{text}");
    }
  }

  #[test]
  fn two_slashes_say_one_and_me_is_lowercase() {
    assert_eq!(said("//x y"), "/x y");
    assert_eq!(said("///x"), "//x");
    assert_eq!(said("//"), "/");
    assert!(escaped(" //x") && !escaped("/x") && !escaped("x//"));
    assert_eq!(said("/ME waves"), "/me waves");
    assert_eq!(said("/Me"), "/me");
    assert_eq!(said("/me waves"), "/me waves");
    assert_eq!(said("hello"), "hello");
    assert_eq!(said("/mean"), "/mean");
  }

  #[test]
  fn every_command_is_handled_and_listed_once() {
    let all = all();
    let mut names: Vec<&str> = all.iter().map(|c| c.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all.len());
    for c in &all {
      assert!(c.name.starts_with('/') && !c.desc.is_empty(), "{}", c.name);
    }
    // the fixed rows each read as lowercase english (the settings switches take their schema label's key)
    for c in &FIXED {
      let d = t(c.desc);
      assert!(!d.is_empty() && d == d.to_lowercase(), "{}", c.name);
    }
    for c in ["/vi", "/zoom", "/glow", "/ban", "/mute", "/op", "/re", "/w", "/join", "/keys"] {
      assert!(names.contains(&c), "{c}");
    }
  }
}
