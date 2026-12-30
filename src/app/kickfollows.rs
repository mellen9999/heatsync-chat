// `/kickfollows name1 name2 …`: the line the extension's "copy my kick follows" puts on the clipboard, pasted into
// the box and entered. the names are kick channels; each is added to this device's follow list (the one a follow
// made here goes to, signed out) or followed on the account (signed in). nothing is ever removed or replaced. the
// line is handled here and never sent to a room. heatsync is asked only what a follow made by hand asks (net/kickfollows.rs)
use super::App;
use super::follow::LOCAL;
use crate::i18n::{f, t};
use crate::model::kickfollows;
use crate::model::localfollow::{Add, CAP};
use crate::model::localwatch::Add as WAdd;
use crate::model::message::Platform;
use crate::net::{Cmd, social};
use crate::store;

// names asked of heatsync in one line: twice what the list holds, so a line of names heatsync does not know cannot
// keep the lookups running for minutes. the rest is counted as not added
const ASK_MAX: usize = 2 * CAP;

impl App {
  pub(super) fn kick_follows(&mut self, tail: &str) {
    let names = kickfollows::names(tail);
    if names.is_empty() {
      return self.say(t("app.kickfollows.none"));
    }
    // signed out the device list knows who is there already; signed in the account answers "already following"
    let kept = |n: &str| {
      self.local_follows.entries().iter().any(|e| e.id.starts_with("kick_") && e.name.eq_ignore_ascii_case(n))
    };
    let signed_out = self.me.is_none();
    // a name already kept by name is counted too, signed in or out: that list is this machine's alone
    let watched = |n: &str| self.local_watch.has(Platform::Kick, n);
    let (had, mut fresh): (Vec<_>, Vec<_>) = names.into_iter().partition(|n| (signed_out && kept(n)) || watched(n));
    let (had, room) = (had.len(), CAP.saturating_sub(self.local_follows.entries().len()));
    let over = fresh.len().saturating_sub(ASK_MAX);
    fresh.truncate(ASK_MAX);
    if fresh.is_empty() || (signed_out && room == 0) {
      let missed = fresh.len() + over;
      return self.kick_follows_said(0, had, missed, 0, signed_out && room == 0 && missed > 0);
    }
    self.say(f("app.kickfollows.looking", &[("n", &fresh.len().to_string())]));
    self.net.send(Cmd::Social(social::Cmd::KickFollows { names: fresh, had, room }));
    // the names past the cap are told with the answer
    self.kick_over = over;
  }

  pub(super) fn on_kick_follows(
    &mut self,
    found: Vec<(Box<str>, Box<str>)>,
    watch: Vec<Box<str>>,
    followed: usize,
    had: usize,
    missed: usize,
  ) {
    let (mut added, mut had, mut missed, mut full) =
      (followed, had, missed + std::mem::take(&mut self.kick_over), false);
    for (id, name) in &found {
      match self.local_follows.add(id, name) {
        Add::Added => added += 1,
        Add::Have => had += 1,
        Add::Full => {
          full = true;
          missed += 1;
        }
        Add::Bad => missed += 1,
      }
    }
    if !found.is_empty() {
      let _ = store::write(LOCAL, &self.local_follows.text());
      self.following_kept_changed();
    }
    // nobody on heatsync for these: kept by name for their live lines (the list a login never takes off)
    let mut watched = 0;
    for name in &watch {
      match self.local_watch.add(Platform::Kick, name) {
        WAdd::Added => watched += 1,
        WAdd::Have => had += 1,
        WAdd::Full | WAdd::Bad => missed += 1,
      }
    }
    if watched > 0 {
      self.watch_kept_changed();
    }
    if added > 0 {
      if self.me.is_some() {
        // who the live feed takes posts from just changed
        self.net.send(Cmd::Social(social::Cmd::FollowedUsers));
      }
      self.feed_refollowed();
    }
    self.kick_follows_said(added, had, missed, watched, full);
  }

  fn kick_follows_said(&mut self, added: usize, had: usize, missed: usize, watched: usize, full: bool) {
    let (n, m, k) = (added.to_string(), had.to_string(), missed.to_string());
    let key = if missed > 0 { "app.kickfollows.done_missed" } else { "app.kickfollows.done" };
    self.say(f(key, &[("n", &n), ("m", &m), ("k", &k)]));
    if watched > 0 {
      self.say(f("app.kickfollows.watched", &[("w", &watched.to_string())]));
    }
    if full {
      self.say(t("app.follow.local_full"));
    }
    self.wake();
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::message::Platform;
  use crate::net::{Net, NetEvent};

  type Rx = tokio::sync::mpsc::UnboundedReceiver<Cmd>;

  fn boot() -> (App, Rx) {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    while rx.try_recv().is_ok() {}
    app.me = None;
    (app, rx)
  }

  fn cmds(rx: &mut Rx) -> Vec<Cmd> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
  }

  fn said(app: &App) -> Vec<String> {
    app.tabs[app.active].view.msgs().map(|m| m.body.to_string()).collect()
  }

  fn kick_asks(sent: Vec<Cmd>) -> Vec<(Vec<Box<str>>, usize, usize)> {
    sent
      .into_iter()
      .filter_map(|c| match c {
        Cmd::Social(social::Cmd::KickFollows { names, had, room }) => Some((names, had, room)),
        _ => None,
      })
      .collect()
  }

  fn typed(app: &mut App, text: &str) {
    app.line.insert(text);
    app.send();
  }

  #[test]
  fn the_line_is_a_command_here_and_never_chat() {
    let (mut app, mut rx) = boot();
    let before = said(&app).len();
    typed(&mut app, "/kickfollows asmongold sukasblood");
    let sent = cmds(&mut rx);
    assert!(app.line.text.is_empty(), "taken out of the box");
    assert!(!sent.iter().any(|c| matches!(c, Cmd::Send { .. })), "nothing is sent as a line");
    assert_eq!(kick_asks(sent), [(vec!["asmongold".into(), "sukasblood".into()], 0, CAP)]);
    assert_eq!(said(&app)[before..], ["adding 2 kick follows…"]);
  }

  #[test]
  fn a_line_with_no_good_name_asks_nobody_and_says_so() {
    let (mut app, mut rx) = boot();
    typed(&mut app, "/kickfollows ../x bad/name");
    assert!(kick_asks(cmds(&mut rx)).is_empty());
    assert_eq!(said(&app).last().unwrap(), "no kick names found · paste the line the extension copied");
    typed(&mut app, "/kickfollows");
    assert_eq!(said(&app).last().unwrap(), "no kick names found · paste the line the extension copied");
  }

  #[test]
  fn names_found_go_on_the_device_list_and_nothing_already_there_is_touched() {
    let (mut app, mut rx) = boot();
    app.local_follows.add("u42", "bob");
    app.local_follows.add("kick_7", "kim");
    typed(&mut app, "/kickfollows Kim asmongold sukasblood");
    // "kim" is a kick follow already: only the other two are asked
    assert_eq!(kick_asks(cmds(&mut rx)), [(vec!["asmongold".into(), "sukasblood".into()], 1, CAP - 2)]);
    app.on_net(NetEvent::KickFollows {
      watch: vec![],
      found: vec![("kick_1".into(), "asmongold".into()), ("kick_2".into(), "sukasblood".into())],
      followed: 0,
      had: 1,
      missed: 0,
    });
    assert_eq!(
      app.local_follows.authors(),
      ["u42", "kick_7", "kick_1", "kick_2"].map(Box::<str>::from),
      "added after, nothing removed or reordered"
    );
    assert_eq!(said(&app).last().unwrap(), "added 2 kick follows (1 already there)");
    // kept on disk
    assert_eq!(crate::model::localfollow::List::parse(&store::read(LOCAL).unwrap()).authors().len(), 4);
  }

  #[test]
  fn a_name_with_no_heatsync_account_is_kept_by_name_and_counted_as_watched_not_missed() {
    let (mut app, mut rx) = boot();
    let _ = cmds(&mut rx);
    app.on_net(NetEvent::KickFollows {
      watch: vec!["ghost".into(), "other".into()],
      found: vec![("kick_1".into(), "a".into())],
      followed: 0,
      had: 0,
      missed: 0,
    });
    assert!(app.local_watch.has(Platform::Kick, "ghost") && app.local_watch.has(Platform::Kick, "other"));
    assert_eq!(app.local_follows.entries().len(), 1, "only the one with an account is a follow");
    let lines = said(&app);
    assert_eq!(lines[lines.len() - 2], "added 1 kick follows (0 already there)");
    assert_eq!(lines.last().unwrap(), "2 more kept by name for live lines");
    // kept on disk, and asked for in the live read beside the follows
    assert!(store::read(super::super::follow::WATCH).unwrap().contains("kick\tghost"));
    app.following_ask();
    let asked: Vec<_> = cmds(&mut rx)
      .into_iter()
      .filter_map(|c| match c {
        Cmd::Following(_, w) => Some(w),
        _ => None,
      })
      .collect();
    assert!(
      asked.iter().any(|w| w.iter().any(|(p, l)| *p == Platform::Kick && &**l == "ghost")),
      "asked for ghost: {asked:?}"
    );
  }

  #[test]
  fn a_name_already_kept_by_name_is_counted_not_asked() {
    let (mut app, mut rx) = boot();
    app.local_watch.add(Platform::Kick, "ghost");
    typed(&mut app, "/kickfollows Ghost fresh");
    assert_eq!(kick_asks(cmds(&mut rx)), [(vec!["fresh".into()], 1, CAP)]);
  }

  #[test]
  fn a_twitch_follow_of_the_same_name_is_not_a_kick_follow_already_there() {
    let (mut app, mut rx) = boot();
    app.local_follows.add("55", "asmongold");
    typed(&mut app, "/kickfollows asmongold");
    assert_eq!(kick_asks(cmds(&mut rx)).len(), 1, "a different person on another platform");
  }

  #[test]
  fn names_that_were_all_there_already_answer_at_once() {
    let (mut app, mut rx) = boot();
    app.local_follows.add("kick_7", "kim");
    typed(&mut app, "/kickfollows kim");
    assert!(kick_asks(cmds(&mut rx)).is_empty());
    assert_eq!(said(&app).last().unwrap(), "added 0 kick follows (1 already there)");
  }

  #[test]
  fn a_full_list_keeps_every_follow_and_says_what_did_not_fit() {
    let (mut app, mut rx) = boot();
    for i in 0..CAP {
      app.local_follows.add(&format!("u{i}"), "x");
    }
    typed(&mut app, "/kickfollows asmongold");
    assert!(kick_asks(cmds(&mut rx)).is_empty(), "no room: nobody asked");
    let lines = said(&app);
    assert!(lines.iter().any(|l| l == "added 0 kick follows (0 already there, 1 not added)"), "{lines:?}");
    assert!(lines.last().unwrap().contains("full"), "{lines:?}");
    assert_eq!(app.local_follows.entries().len(), CAP);
  }

  #[test]
  fn an_answer_past_the_room_left_adds_what_fits_and_counts_the_rest() {
    let (mut app, _rx) = boot();
    for i in 0..CAP - 1 {
      app.local_follows.add(&format!("u{i}"), "x");
    }
    app.on_net(NetEvent::KickFollows {
      watch: vec![],
      found: vec![("kick_1".into(), "a".into()), ("kick_2".into(), "b".into())],
      followed: 0,
      had: 0,
      missed: 1,
    });
    assert_eq!(app.local_follows.entries().len(), CAP);
    assert_eq!(said(&app)[said(&app).len() - 2], "added 1 kick follows (0 already there, 2 not added)");
  }

  #[test]
  fn a_huge_line_asks_for_no_more_than_the_cap_and_counts_the_rest() {
    let (mut app, mut rx) = boot();
    let line = (0..900).map(|i| format!("n{i}")).collect::<Vec<_>>().join(" ");
    typed(&mut app, &format!("/kickfollows {line}"));
    let asks = kick_asks(cmds(&mut rx));
    assert_eq!(asks[0].0.len(), ASK_MAX);
    app.on_net(NetEvent::KickFollows { watch: vec![], found: vec![], followed: 0, had: 0, missed: 0 });
    assert_eq!(
      said(&app).last().unwrap(),
      &format!("added 0 kick follows (0 already there, {} not added)", 900 - ASK_MAX)
    );
  }

  #[test]
  fn signed_in_the_answer_is_the_account_follows_and_the_device_list_is_left_alone() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: None,
      twitch_id: None,
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.local_follows.add("u42", "bob");
    let _ = cmds(&mut rx);
    typed(&mut app, "/kickfollows asmongold");
    assert_eq!(kick_asks(cmds(&mut rx)), [(vec!["asmongold".into()], 0, CAP - 1)]);
    app.on_net(NetEvent::KickFollows { watch: vec![], found: vec![], followed: 1, had: 0, missed: 0 });
    assert_eq!(said(&app).last().unwrap(), "added 1 kick follows (0 already there)");
    assert_eq!(app.local_follows.authors(), [Box::<str>::from("u42")]);
    assert!(cmds(&mut rx).iter().any(|c| matches!(c, Cmd::Social(social::Cmd::FollowedUsers))));
  }

  // a kick channel the line named is a followed channel: its go-live reaches the went-live rows. the device list
  // is what the signed-out live read is asked for, by id
  #[test]
  fn a_kick_follow_added_this_way_is_asked_for_and_its_go_live_is_told() {
    use crate::model::following;
    use serde_json::json;
    let (mut app, mut rx) = boot();
    app.on_net(NetEvent::KickFollows {
      watch: vec![],
      found: vec![("kick_123".into(), "asmongold".into())],
      followed: 0,
      had: 0,
      missed: 0,
    });
    let asked: Vec<_> = cmds(&mut rx)
      .into_iter()
      .filter_map(|c| match c {
        Cmd::Following(a, _) => Some(a),
        _ => None,
      })
      .collect();
    assert!(app.reads_following(), "the live read runs for the new follow");
    app.following_ask();
    let mut sent = asked;
    sent.extend(cmds(&mut rx).into_iter().filter_map(|c| match c {
      Cmd::Following(a, _) => Some(a),
      _ => None,
    }));
    assert!(sent.iter().any(|a| a.iter().any(|id| &**id == "kick_123")), "asked for kick_123: {sent:?}");
    // first answer is the baseline, then the channel comes live
    app.on_net(NetEvent::Following(Ok(Vec::new())));
    let live = following::parse(Some(&json!([
      {"platform": "kick", "username": "asmongold", "displayName": "Asmongold", "category": "Chess", "viewerCount": 9000}
    ])));
    app.on_net(NetEvent::Following(Ok(live)));
    let t = app.tabs.iter().find(|t| &*t.name == "fo_one").unwrap();
    let rows: Vec<_> = t
      .view
      .msgs()
      .filter(|m| m.id.is_empty() && !m.login.is_empty())
      .map(|m| (m.platform, m.login.to_string()))
      .collect();
    assert_eq!(rows, [(Platform::Kick, "asmongold".to_string())], "one went-live row for the kick channel");
  }
}
