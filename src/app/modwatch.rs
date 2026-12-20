// the mod log watch (ext chat/mod-log-watch.js): once the twitch login has granted the opt-in `modlog` permission,
// heatsync is told of each open twitch room you moderate (POST /api/mod/log-watch) and then names the moderator behind
// each action there (`modlog:action`, model::modactor). it drops a watch nobody renewed for 48 hours, so this asks
// again every 25 minutes, and at once for a room you just became a moderator in. without the permission it asks
// nothing: the offer to grant it lives on the site's mod log tab
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::App;
use crate::model::message::Platform;
use crate::model::modactor::room_id;
use crate::net::Cmd;

const RENEW: Duration = Duration::from_secs(25 * 60);

#[derive(Default)]
pub(super) struct State {
  // room login -> when its watch was last asked for
  asked: HashMap<Box<str>, Instant>,
  due: Option<Instant>,
}

impl App {
  pub(super) fn modwatch_due(&self) -> Option<Instant> {
    self.modwatch.due
  }

  // ask for the watch of every open twitch room we moderate that has none lately, and plan the next look
  pub(super) fn modwatch_sweep(&mut self) {
    self.modwatch_sweep_at(Instant::now())
  }

  // the sweep at a given moment: a test moves the clock forward, never an Instant back (a windows runner a few
  // minutes after boot cannot hold an Instant 25 minutes old)
  fn modwatch_sweep_at(&mut self, now: Instant) {
    self.modwatch.due = None;
    let granted = self.me.as_ref().is_some_and(|m| m.has_pack("modlog"));
    let rooms: Vec<(Box<str>, Box<str>)> = if granted {
      self.rooms.iter().filter(|(ch, id)| room_id(id) && self.can_mod(Platform::Twitch, ch)).cloned().collect()
    } else {
      Vec::new()
    };
    self.modwatch.asked.retain(|ch, _| rooms.iter().any(|r| r.0 == *ch));
    for (ch, id) in rooms {
      if self.modwatch.asked.get(&ch).is_none_or(|t| now >= *t + RENEW) {
        self.modwatch.asked.insert(ch, now);
        self.net.send(Cmd::ModLogWatch(id));
      }
    }
    self.modwatch.due = self.modwatch.asked.values().map(|t| *t + RENEW).min();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::Net;
  use crate::net::irc::Chat;

  fn me(packs: &[&str]) -> crate::net::auth::Me {
    crate::net::auth::Me {
      username: "mellen".into(),
      platform: "twitch".into(),
      twitch: Some("mellen".into()),
      twitch_id: Some(1),
      names: vec!["mellen".into()],
      kick: None,
      youtube: None,
      packs: packs.iter().map(|&p| p.into()).collect(),
    }
  }

  fn watched(asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Box<str>> {
    std::iter::from_fn(|| asked.try_recv().ok())
      .filter_map(|c| if let Cmd::ModLogWatch(r) = c { Some(r) } else { None })
      .collect()
  }

  #[test]
  fn a_room_you_moderate_is_watched_once_the_permission_is_granted_and_renewed_by_the_clock() {
    let (net, mut asked) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into(), "xqc".into()], false);
    app.me = Some(me(&["base"]));
    app.on_chat("forsen", Chat::Room { id: "22484632".into(), modes: Vec::new() });
    app.on_chat("forsen", Chat::Mod(true));
    app.on_chat("xqc", Chat::Room { id: "71092938".into(), modes: Vec::new() });
    assert!(watched(&mut asked).is_empty(), "the permission is opt-in: no ask without it");
    assert!(app.modwatch_due().is_none(), "and nothing to wake for");
    // the grant arrives with the account: the room we moderate is asked, the other one is not
    app.me = Some(me(&["base", "modlog"]));
    app.modwatch_sweep();
    assert_eq!(watched(&mut asked), vec!["22484632".into()]);
    app.modwatch_sweep();
    assert!(watched(&mut asked).is_empty(), "renewed by the clock, not on every look");
    assert!(app.modwatch_due().is_some_and(|t| t > Instant::now() + RENEW - Duration::from_secs(5)));
    // 25 minutes on, it is asked again
    app.modwatch_sweep_at(Instant::now() + RENEW);
    assert_eq!(watched(&mut asked), vec!["22484632".into()]);
    // a moderator in a second room: asked at once, from the news that we are one
    app.on_chat("xqc", Chat::Mod(true));
    assert_eq!(watched(&mut asked), vec!["71092938".into()]);
    // no longer a moderator, or signed out: nothing is kept to renew
    app.on_chat("xqc", Chat::Mod(false));
    app.modwatch_sweep();
    assert!(!app.modwatch.asked.contains_key("xqc"));
    app.me = None;
    app.modwatch_sweep();
    assert!(app.modwatch.asked.is_empty() && app.modwatch_due().is_none());
  }

  #[test]
  fn a_room_whose_id_is_not_plain_digits_is_never_sent_to_the_route() {
    let (net, mut asked) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.me = Some(me(&["modlog"]));
    app.on_chat("forsen", Chat::Room { id: "12\"}".into(), modes: Vec::new() });
    app.on_chat("forsen", Chat::Mod(true));
    app.modwatch_sweep();
    assert!(watched(&mut asked).is_empty());
  }
}
