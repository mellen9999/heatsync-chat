// when the network side comes back from trouble: lines a feed said while it was down are slotted in
// among the ones on screen, and esc gives up a sign-in that is still waiting on the browser
use winit::keyboard::{Key, NamedKey};

use super::App;
use crate::model::message::{Message, Platform, flag};
use crate::net::Cmd;
use crate::net::irc::Chat;

impl App {
  // each tab's youtube logo links to its first youtube channel when a line names nothing of its own
  pub(super) fn route_youtube(&mut self) {
    for t in &mut self.tabs {
      let chan: Box<str> = t.sources.iter().find(|s| s.0 == Platform::Youtube).map(|s| s.1.clone()).unwrap_or_default();
      for v in t.views() {
        v.set_youtube(&chan);
      }
    }
  }

  // what a feed said while it was down (twitch irc dropped, a youtube subscription resumed): slotted
  // into every tab carrying it by time, skipping the lines already there. tinted for a ping but, like
  // history, no sound or mentions entry for something that's already old
  pub(super) fn on_catch_up(&mut self, p: Platform, key: &str, mut msgs: Vec<Message>) {
    for m in &mut msgs {
      m.flags |= flag::HISTORY;
      // counted as delivered: the socket's own copy of a line the fetch already held (it was said as the fetch was
      // asked), or heatsync's copy of a line of yours, comes after and is not a second row
      if m.kind.said() {
        self.delivered.first_old(p, &m.id);
      }
      self.res.chatters.heard(m);
      self.scan_mention(p, key, m);
      m.stamp_feed(key);
      self.hs_origin(p, key, m);
    }
    let got = msgs.len();
    for i in self.tabs_with(p, key) {
      let put = self.tabs[i].chat().fill_gap(msgs.clone());
      crate::util::trace::own(format_args!("catch-up {key}: {got} lines, {put} drawn in tab {i}"));
      if put > 0 && i == self.active {
        self.wake();
      }
    }
    self.trim_soon();
  }

  // the history a channel opens with (its last lines from heatsync): drawn by time among what is on screen, in every
  // tab that carries the channel (the second twitch channel of a tab has no tab named after it)
  pub(super) fn on_backfill(&mut self, ch: Box<str>, events: Vec<Chat>) {
    let tabs = self.tabs_with(Platform::Twitch, &ch);
    if tabs.is_empty() {
      crate::util::trace::own(format_args!("backfill {ch}: no tab carries it, the {} lines are dropped", events.len()));
      return;
    }
    let mut history: Vec<Message> = events
      .into_iter()
      .filter_map(|e| match e {
        Chat::Msg(m) => Some(m),
        _ => None,
      })
      .collect();
    // every line first, so an older line without an id (heatsync's archived part) can take
    // the one a newer line from the same person carries
    for m in &history {
      self.res.chatters.heard(m);
      self.note_own(&ch, m);
    }
    for m in &mut history {
      m.flags |= flag::HISTORY;
      // counted as delivered (see on_catch_up): the socket's copy of a line the archive holds is not a second row
      if m.kind.said() {
        self.delivered.first_old(Platform::Twitch, &m.id);
      }
      if m.user_id.is_empty()
        && let Some(id) = self.res.chatters.twitch_id(&m.login)
      {
        m.user_id = id.to_string().into();
      }
      self.scan_mention(Platform::Twitch, &ch, m);
      self.hs_origin(Platform::Twitch, &ch, m);
      self.ticket_cold(m);
    }
    let got = history.len();
    let own = if crate::util::trace::on() {
      history.iter().filter(|m| m.kind.said() && self.mentions.mine(m)).count()
    } else {
      0
    };
    for &i in &tabs {
      let (put, here, cleared) = self.tabs[i].chat().prepend(history.clone());
      crate::util::trace::own(format_args!(
        "backfill {ch}: {got} lines ({own} yours), {put} drawn in tab {i}, {here} already on screen, {cleared} older than a clear"
      ));
    }
    self.ask_went_live(&ch);
    self.trim_soon();
    if tabs.contains(&self.active) {
      self.wake();
    }
  }

  // youtube's own backlog of a room, which the relay sends on subscribe: the room's history, richer than the
  // archive's copies of the same lines, which it takes the place of where they already show
  pub(super) fn on_replay(&mut self, key: &str, mut msgs: Vec<Message>) {
    for m in &mut msgs {
      m.flags |= flag::HISTORY;
      self.res.chatters.heard(m);
      self.scan_mention(Platform::Youtube, key, m);
      m.stamp_feed(key);
      self.hs_origin(Platform::Youtube, key, m);
      self.leg_echo(Platform::Youtube, key, m);
    }
    for i in self.tabs_with(Platform::Youtube, key) {
      self.tabs[i].chat().enrich(msgs.clone());
      if i == self.active {
        self.wake();
      }
    }
    self.trim_soon();
  }

  // esc while a sign-in waits on the browser gives it up. true = the key was that
  pub(super) fn login_esc(&mut self, k: &Key<&str>) -> bool {
    if !self.login_wait || *k != Key::Named(NamedKey::Escape) {
      return false;
    }
    self.login_wait = false;
    self.net.send(Cmd::CancelLogin);
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::{Net, NetEvent};

  fn line(id: &str, ts: i64, body: &str) -> Message {
    let mut m = Message::system(ts, Platform::Twitch, body);
    m.kind = crate::model::message::Kind::Chat;
    m.id = id.into();
    m.nick = "bob".into();
    m.login = "bob".into();
    m
  }

  fn app() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, asked) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(720, 400);
    (app, asked)
  }

  fn shown(app: &mut App) -> Vec<String> {
    let i = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    app.tabs[i].chat().bodies()
  }

  #[test]
  fn what_was_said_while_twitch_was_down_lands_in_order_and_nothing_doubles() {
    let (mut app, _asked) = app();
    for (id, ts) in [("a", 10), ("b", 20), ("e", 50)] {
      app.on_net(NetEvent::Chat("fo_one".into(), crate::net::irc::Chat::Msg(line(id, ts, id))));
    }
    // c and d were said while the socket was down; b and e are lines we saw
    let gap = vec![line("b", 20, "b"), line("c", 30, "c"), line("d", 40, "d"), line("e", 50, "e")];
    app.on_net(NetEvent::CatchUp { platform: Platform::Twitch, key: "fo_one".into(), msgs: gap.clone() });
    assert_eq!(shown(&mut app), ["a", "b", "c", "d", "e"]);
    app.on_net(NetEvent::CatchUp { platform: Platform::Twitch, key: "fo_one".into(), msgs: gap });
    assert_eq!(shown(&mut app), ["a", "b", "c", "d", "e"], "a second catch-up adds nothing");
    // a feed with no tab is nobody's business
    app.on_net(NetEvent::CatchUp { platform: Platform::Twitch, key: "nobody".into(), msgs: vec![line("z", 99, "z")] });
    assert_eq!(shown(&mut app).len(), 5);
  }

  // a youtube tab opens on the archive's lean fifty and the relay's own backlog lands (before or after): the
  // lines they share end as the rich copy, with its emoji pictures, in either order. real rows, names redacted
  #[test]
  fn the_relays_backlog_and_the_archives_lines_end_as_one_rich_history() {
    use crate::net::relay;
    use serde_json::json;
    let archive = |id: &str, ts: &str, text: &str| json!({"id": id, "ts": ts, "channel": "uc0", "sender": "@redacted1", "display_name": "@Redacted1", "text": text});
    let live = |id: &str, ts: i64, text: &str| {
      json!({"type": "text", "id": id, "user": "@Redacted1", "text": text, "timestamp": ts, "videoId": "vvvvvvvvvvv",
        "emotes": [{"type": "emoji", "alt": ":_EMOTE:", "url": "https://yt3.ggpht.com/redacted=w24-h24-c-k-nd"}]})
    };
    for backlog_first in [false, true] {
      let net_app = Net::tap();
      let mut app = App::new(net_app.0, vec!["yt:@abc".into()], false);
      app.dpi = 1.0;
      app.res.set_scale(app.scale());
      app.resized(720, 400);
      let rows = || {
        json!([
          archive("a", "2026-11-27T22:35:38.122Z", ":_EMOTE: hi"),
          archive("z", "2026-11-27T22:35:30.000Z", "old")
        ])
      };
      let archived = relay::batch(Some(&rows()), relay::youtube);
      let backlog = relay::batch(
        Some(&json!([live("a", 1795818938122, ":_EMOTE: hi"), live("b", 1795818939000, ":_EMOTE:")])),
        relay::youtube,
      );
      let (hist, replay) = (
        NetEvent::Relay { platform: Platform::Youtube, key: "@abc".into(), msgs: archived, history: true },
        NetEvent::Replay { key: "@abc".into(), msgs: backlog },
      );
      if backlog_first {
        app.on_net(replay);
        app.on_net(hist);
      } else {
        app.on_net(hist);
        app.on_net(replay);
      }
      let i = app.tabs.iter().position(|t| t.sources.iter().any(|s| s.0 == Platform::Youtube)).unwrap();
      let got: Vec<_> = app.tabs[i].chat().msgs().map(|m| (m.id.to_string(), m.emotes.len())).collect();
      assert_eq!(got, [("z".into(), 0), ("a".into(), 1), ("b".into(), 1)], "backlog first: {backlog_first}");
    }
  }

  #[test]
  fn esc_gives_up_a_sign_in_that_is_waiting_and_only_then() {
    let (mut app, mut asked) = app();
    // the joins the app sent on start
    while asked.try_recv().is_ok() {}
    let esc = Key::Named(NamedKey::Escape);
    assert!(!app.login_esc(&esc), "nothing waiting: esc is esc");
    app.on_net(NetEvent::LoginWait(true));
    assert!(!app.login_esc(&Key::Character("x")));
    assert!(app.login_esc(&esc));
    assert!(matches!(asked.try_recv(), Ok(Cmd::CancelLogin)));
    assert!(!app.login_esc(&esc), "one cancel per sign-in");
    assert!(asked.try_recv().is_err());
    app.on_net(NetEvent::LoginWait(true));
    app.on_net(NetEvent::LoginWait(false));
    assert!(!app.login_esc(&esc), "it finished by itself");
  }
}
