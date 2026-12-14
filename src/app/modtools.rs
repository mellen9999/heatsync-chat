// the mod tools screen (ext /modtools, mod-suite.js) for a twitch room you moderate: shield mode (enter
// flips it), automod levels (h l, 0-4), pending unban requests (y approve, x deny, then y / n) and who
// is in chat (/ filters). /modtools, /unbanrequests, or the status screen's row. asks for the twitch
// permission when it's missing
use crate::i18n::{f, t};
use winit::keyboard::{Key, NamedKey};

use super::App;
use super::screen::{Page, Target};
use crate::model::message::Platform;
use crate::model::modtools::{LEVELS, Levels, MAX_LEVEL, Unban};
use crate::model::stats;
use crate::net::Cmd;
use crate::net::blocked::Fail;
use crate::net::modtools::{Got, Op};
use crate::ui::sheet::L;
use crate::util::time::now_ms;

// the chatters listed before a filter is needed
const SHOWN_CHATTERS: usize = 300;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum View {
  Loading,
  Ready,
  Perm,
  NotMod,
  Auth,
  Error,
}

pub(super) struct Mt {
  pub chan: Box<str>,
  pub view: View,
  shield: Option<bool>,
  levels: Option<Levels>,
  unbans: Option<Vec<Unban>>,
  chatters: Option<(u64, Vec<Box<str>>)>,
  // the unban request asked about: (id, approve)
  pub confirm: Option<(Box<str>, bool)>,
  busy: bool,
  // the ask in flight is a quiet read (another copy saved): a failure of it is not shown
  quiet: bool,
  // another copy saved while an ask of ours was in flight: read again once it lands
  stale: bool,
  pub msg: String,
}

fn row(a: impl Into<String>, b: impl Into<String>) -> L {
  L::Row { a: a.into(), b: b.into(), pill: None }
}

impl Mt {
  fn new(chan: Box<str>) -> Self {
    Mt {
      chan,
      view: View::Loading,
      shield: None,
      levels: None,
      unbans: None,
      chatters: None,
      confirm: None,
      busy: false,
      quiet: false,
      stale: false,
      msg: String::new(),
    }
  }

  pub(super) fn lines(&self, q: &str) -> (Vec<L>, Vec<Target>) {
    let say = |a: &str| (vec![row(a, "")], vec![Target::None]);
    match self.view {
      View::Loading => return say(t("mod.tools.loading")),
      View::NotMod => return say(t("mod.tools.not_mod")),
      View::Auth => {
        return (
          vec![row(t("mod.tools.sign_in"), ""), row(t("mod.common.retry"), "")],
          vec![Target::None, Target::Retry],
        );
      }
      View::Error => {
        return (
          vec![row(t("mod.tools.unreachable"), ""), row(t("mod.common.retry"), "")],
          vec![Target::None, Target::Retry],
        );
      }
      View::Perm => {
        return (
          vec![row(t("mod.tools.perm"), ""), row(t("mod.tools.allow"), ""), row(t("mod.common.retry"), "")],
          vec![Target::None, Target::Allow, Target::Retry],
        );
      }
      View::Ready => {}
    }
    let q = q.trim().to_ascii_lowercase();
    let (mut lines, mut marks) = (Vec::new(), Vec::new());
    let mut put = |l: L, tg: Target| {
      lines.push(l);
      marks.push(tg);
    };
    let fail = t("mod.tools.load_failed");
    put(L::Head(t("mod.tools.shield").into()), Target::None);
    match self.shield {
      Some(on) => put(L::Row { a: t("mod.tools.shield").into(), b: String::new(), pill: Some(on) }, Target::Shield),
      None => put(row(fail, ""), Target::None),
    }
    put(L::Head(t("mod.tools.automod_head").into()), Target::None);
    match &self.levels {
      Some(lv) => {
        for (i, ((_, key), n)) in LEVELS.iter().zip(lv).enumerate() {
          put(row(t(key), n.map_or_else(|| "-".to_owned(), |n| n.to_string())), Target::Level(i as u8));
        }
      }
      None => put(row(fail, ""), Target::None),
    }
    match &self.unbans {
      Some(u) => {
        put(L::Head(f("mod.tools.unban_head", &[("n", &u.len().to_string())])), Target::None);
        let now = now_ms();
        let shown: Vec<(usize, &Unban)> = u
          .iter()
          .enumerate()
          .filter(|(_, r)| q.is_empty() || r.login.contains(&q) || r.text.to_lowercase().contains(&q))
          .collect();
        if shown.is_empty() {
          put(
            row(if u.is_empty() { t("mod.tools.none_waiting") } else { t("mod.tools.nothing_matches") }, ""),
            Target::None,
          );
        }
        for (i, r) in shown {
          let a = match &self.confirm {
            Some((id, yes)) if *id == r.id => {
              f(if *yes { "mod.tools.approve_ask" } else { "mod.tools.deny_ask" }, &[("name", &r.name)])
            }
            _ if r.text.is_empty() => r.name.to_string(),
            _ => format!("{}: {}", r.name, r.text),
          };
          let ago = if r.at > 0 { f("mod.tools.ago", &[("span", &stats::span(now - r.at))]) } else { String::new() };
          put(row(a, ago), Target::Unban(i));
        }
      }
      None => {
        put(L::Head(t("mod.tools.unban_head_plain").into()), Target::None);
        put(row(fail, ""), Target::None);
      }
    }
    match &self.chatters {
      Some((total, c)) => {
        put(L::Head(f("mod.tools.chatters_head", &[("n", &stats::group(*total))])), Target::None);
        let hits: Vec<&Box<str>> = c.iter().filter(|l| q.is_empty() || l.contains(&q)).collect();
        for l in hits.iter().take(SHOWN_CHATTERS) {
          put(row(&***l, ""), Target::None);
        }
        if hits.len() > SHOWN_CHATTERS {
          put(
            row(f("mod.tools.more", &[("n", &stats::group((hits.len() - SHOWN_CHATTERS) as u64))]), ""),
            Target::None,
          );
        }
      }
      None => {
        put(L::Head(t("mod.tools.chatters").into()), Target::None);
        put(row(fail, ""), Target::None);
      }
    }
    (lines, marks)
  }
}

impl App {
  // /modtools, /unbanrequests
  pub(super) fn tools_here(&mut self) {
    match self.twitch_here() {
      Some(chan) => self.tools_open(chan),
      None => self.say(t("mod.tools.need_tab")),
    }
  }

  pub(super) fn tools_open(&mut self, chan: Box<str>) {
    if self.me.is_none() {
      return self.say(t("mod.common.login_first"));
    }
    if !self.can_mod(Platform::Twitch, &chan) {
      return self.say(f("mod.tools.needs_mod", &[("chan", &chan)]));
    }
    self.open_screen(Page::ModTools);
    if let Some(s) = &mut self.screen {
      s.mt = Some(Box::new(Mt::new(chan)));
    }
    self.tools_load();
  }

  fn mt(&mut self) -> Option<&mut Mt> {
    self.screen.as_mut()?.mt.as_deref_mut()
  }

  fn tools_ask(&mut self, op: Op) {
    let Some(mt) = self.mt() else { return };
    if mt.busy {
      return;
    }
    mt.busy = true;
    let chan = mt.chan.clone();
    self.net.send(Cmd::Tools(chan, op));
  }

  fn tools_load(&mut self) {
    if let Some(mt) = self.mt() {
      (mt.view, mt.confirm, mt.busy, mt.quiet, mt.stale) = (View::Loading, None, false, false, false);
    }
    self.tools_ask(Op::Load);
  }

  // `mod:panel-changed` for a panel this screen draws (automod levels, unban requests): the same panel was saved
  // on another copy of the account, or here. the screen reads again where it stands: nothing flips to loading,
  // a failed read says nothing, and a change of ours still in flight is read after, once
  fn tools_reread(&mut self) {
    let Some(mt) = self.mt() else { return };
    if mt.view != View::Ready {
      return;
    }
    if mt.busy {
      mt.stale = true;
      return;
    }
    mt.quiet = true;
    self.tools_ask(Op::Load);
  }

  // the push for any mod panel: whichever of this app's mod screens is open and draws it reads again. chat modes
  // (the status screen) come back as the room's own state from twitch, so they need no read
  pub(super) fn mod_panel_changed(&mut self, panel: crate::net::pushed::Panel) {
    use crate::net::pushed::Panel;
    match panel {
      Panel::Automod | Panel::Unban if self.screen_is(Page::ModTools) => self.tools_reread(),
      Panel::BlockedTerms if self.screen_is(Page::Blocked) => self.blocked_reread(),
      _ => {}
    }
  }

  // enter / click, and h / l (Some(up))
  pub(super) fn tools_pick(&mut self, tg: Target, adjust: Option<bool>) {
    let Some(mt) = self.mt() else { return };
    let op = match (tg, adjust) {
      (Target::Allow, None) => {
        self.say(super::feed::needs_twitch(t("mod.tools.noun")));
        return self.net.send(Cmd::Relink("modsuite"));
      }
      (Target::Retry, None) => return self.tools_load(),
      (Target::Shield, _) => {
        let Some(on) = mt.shield else { return };
        let want = adjust.unwrap_or(!on);
        (want != on).then_some(Op::Shield(want))
      }
      (Target::Level(i), _) => {
        let Some(cur) = mt.levels.as_ref().map(|l| l[i as usize].unwrap_or(0)) else { return };
        let next = match adjust {
          Some(true) => (cur + 1).min(MAX_LEVEL),
          Some(false) => cur.saturating_sub(1),
          None => (cur + 1) % (MAX_LEVEL + 1),
        };
        (next != cur).then_some(Op::Level(i as usize, next))
      }
      (Target::Unban(i), None) => {
        mt.confirm = mt.unbans.as_ref().and_then(|u| u.get(i)).map(|r| (r.id.clone(), true));
        None
      }
      _ => None,
    };
    if let Some(op) = op {
      self.tools_ask(op);
    }
  }

  pub(super) fn on_tools(&mut self, chan: Box<str>, res: Result<Got, Fail>) {
    let Some(mt) = self.mt().filter(|m| m.chan == chan) else { return };
    mt.busy = false;
    let quiet = std::mem::take(&mut mt.quiet);
    let mut lapse = false;
    match res {
      // a read that failed quietly changes nothing and says nothing (a lapsed login is still a lapsed login)
      Err(e) if quiet && e != Fail::Auth => {}
      Ok(Got::Loaded(l)) => {
        (mt.shield, mt.levels, mt.unbans, mt.chatters) = (l.shield, l.levels, l.unbans, l.chatters);
        mt.view = View::Ready;
        // a question about a request that is no longer there goes with it
        if let (Some((id, _)), Some(u)) = (&mt.confirm, &mt.unbans)
          && !u.iter().any(|r| r.id == *id)
        {
          mt.confirm = None;
        }
      }
      Ok(Got::Shield(on)) => {
        mt.shield = Some(on);
        mt.msg = t(if on { "mod.tools.shield_on" } else { "mod.tools.shield_off" }).into();
      }
      Ok(Got::Levels(l)) => {
        mt.levels = Some(l);
        mt.msg = t("mod.tools.automod_updated").into();
      }
      Ok(Got::Resolved(id, approve)) => {
        let who = mt.unbans.as_ref().and_then(|u| u.iter().find(|r| r.id == id)).map(|r| r.name.to_string());
        if let Some(u) = &mut mt.unbans {
          u.retain(|r| r.id != id);
        }
        mt.confirm = None;
        mt.msg =
          f(if approve { "mod.tools.unbanned" } else { "mod.tools.denied" }, &[("name", &who.unwrap_or_default())]);
      }
      Err(Fail::Relink) => mt.view = View::Perm,
      Err(Fail::NotMod) => mt.view = View::NotMod,
      Err(Fail::Auth) => {
        mt.view = View::Auth;
        lapse = true;
      }
      Err(Fail::Limited) => mt.msg = t("mod.common.slow_down").into(),
      Err(_) if mt.view == View::Loading => mt.view = View::Error,
      // a request someone else settled already
      Err(Fail::Gone) => {
        if let Some((id, _)) = mt.confirm.take()
          && let Some(u) = &mut mt.unbans
        {
          u.retain(|r| r.id != id);
        }
        mt.msg = t("mod.tools.settled").into();
      }
      Err(Fail::Other) => mt.msg = t("mod.tools.try_again").into(),
    }
    if lapse {
      self.lapsed();
    }
    if self.mt().is_some_and(|m| std::mem::take(&mut m.stale)) {
      self.tools_reread();
    }
    self.wake();
  }

  // the screen's own keys: r reloads; on a request y asks to approve, x to deny, then y / n. true = spent
  pub(super) fn tools_key(&mut self, key: &Key<&str>) -> bool {
    let ctrl = self.mods.control_key();
    let Some(s) = self.screen.as_mut() else { return false };
    if s.typing || ctrl {
      return false;
    }
    let at = s.target();
    let Some(mt) = s.mt.as_deref_mut() else { return false };
    let op = if let Some((id, yes)) = mt.confirm.clone() {
      match key {
        Key::Character("y") | Key::Named(NamedKey::Enter) => Some(Op::Resolve(id, yes)),
        Key::Character("n") | Key::Named(NamedKey::Escape) => {
          mt.confirm = None;
          None
        }
        _ => None,
      }
    } else {
      match (key, at) {
        (Key::Character("r"), _) => {
          self.tools_load();
          return true;
        }
        (Key::Character(k @ ("y" | "x")), Some(Target::Unban(i))) => {
          mt.confirm = mt.unbans.as_ref().and_then(|u| u.get(i)).map(|r| (r.id.clone(), *k == "y"));
          None
        }
        _ => return false,
      }
    };
    if let Some(op) = op {
      self.tools_ask(op);
    }
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::irc::Chat;
  use crate::net::modtools::Loaded;
  use crate::net::{Net, NetEvent};

  fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| match c {
        Cmd::Tools(c, Op::Load) => Some(format!("{c} load")),
        Cmd::Tools(c, Op::Shield(on)) => Some(format!("{c} shield {on}")),
        Cmd::Tools(c, Op::Resolve(id, yes)) => Some(format!("{c} resolve {id} {yes}")),
        Cmd::Tools(c, Op::Level(i, n)) => Some(format!("{c} level {i} {n}")),
        Cmd::Relink(p) => Some(format!("relink {p}")),
        _ => None,
      })
      .collect()
  }

  fn rows(app: &App) -> Vec<String> {
    let s = app.screen.as_ref().unwrap();
    let (lines, _) = s.mt.as_ref().unwrap().lines(&s.q.text);
    lines
      .into_iter()
      .map(|l| match l {
        L::Head(h) => format!("# {h}"),
        L::Tint { a, .. } => a,
        L::Row { a, pill: Some(on), .. } => format!("{a} [{on}]"),
        L::Row { a, b, .. } if b.is_empty() => a,
        L::Row { a, b, .. } => format!("{a} | {b}"),
      })
      .collect()
  }

  #[test]
  fn a_mod_flips_shield_sets_automod_and_settles_unban_requests() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(720, 400);
    let tab = app.tabs.iter().position(|t| &*t.name == "forsen").unwrap();
    app.select(tab);
    app.me = Some(crate::net::auth::Me {
      username: "mellen".into(),
      platform: "twitch".into(),
      twitch: Some("mellen".into()),
      twitch_id: Some(1),
      names: vec!["mellen".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.tools_here();
    assert!(app.screen.is_none(), "not a mod");
    app.on_chat("forsen", Chat::Mod(true));
    app.tools_here();
    assert_eq!(asked(&mut rx), ["forsen load"]);
    // the permission is missing: offer it
    app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Err(Fail::Relink) });
    app.tools_pick(Target::Allow, None);
    assert_eq!(asked(&mut rx), ["relink modsuite"]);
    app.tools_pick(Target::Retry, None);
    let mut levels = [Some(1); 9];
    levels[0] = Some(2);
    let unban =
      |id: &str, who: &str| Unban { id: id.into(), login: who.into(), name: who.into(), text: "sorry".into(), at: 0 };
    let loaded = Loaded {
      shield: Some(false),
      levels: Some(levels),
      unbans: Some(vec![unban("u1", "bob"), unban("u2", "amy")]),
      chatters: Some((3, vec!["amy".into(), "bob".into(), "zed".into()])),
    };
    app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Ok(Got::Loaded(Box::new(loaded))) });
    let r = rows(&app);
    assert!(r.contains(&"shield mode [false]".to_owned()));
    assert!(r.contains(&"overall | 2".to_owned()));
    assert!(r.contains(&"# unban requests · 2 pending".to_owned()));
    assert!(r.contains(&"bob: sorry".to_owned()));
    assert!(r.contains(&"# chatters · 3".to_owned()));
    app.redraw();
    assert_eq!(asked(&mut rx), ["forsen load"]);
    app.tools_pick(Target::Shield, None);
    app.tools_pick(Target::Level(0), Some(true));
    assert_eq!(asked(&mut rx), ["forsen shield true"], "one ask at a time");
    app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Ok(Got::Shield(true)) });
    app.tools_pick(Target::Level(0), Some(true));
    assert_eq!(asked(&mut rx), ["forsen level 0 3"]);
    app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Ok(Got::Levels([Some(3); 9])) });
    // deny amy: x asks, y confirms
    let at =
      app.screen.as_ref().unwrap().mt.as_ref().unwrap().lines("").1.iter().position(|t| matches!(t, Target::Unban(1)));
    app.screen.as_mut().unwrap().st.at = at.unwrap();
    assert!(app.tools_key(&Key::Character("x")));
    assert!(rows(&app).contains(&"deny amy?  y yes · n no".to_owned()));
    assert!(app.tools_key(&Key::Character("y")));
    assert_eq!(asked(&mut rx), ["forsen resolve u2 false"]);
    app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Ok(Got::Resolved("u2".into(), false)) });
    assert!(rows(&app).contains(&"# unban requests · 1 pending".to_owned()));
    assert_eq!(app.screen.as_ref().unwrap().mt.as_ref().unwrap().msg, "denied amy");
    // a filter narrows requests and chatters
    app.screen.as_mut().unwrap().q.set_text("zed".into());
    let r = rows(&app);
    assert!(r.contains(&"zed".to_owned()) && !r.contains(&"bob: sorry".to_owned()));
  }

  fn ready(chan: &str) -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec![chan.into()], false);
    app.dpi = 1.0;
    app.res.set_scale(app.scale());
    app.resized(720, 400);
    let tab = app.tabs.iter().position(|t| &*t.name == chan).unwrap();
    app.select(tab);
    app.me = Some(crate::net::auth::Me {
      username: "mellen".into(),
      platform: "twitch".into(),
      twitch: Some("mellen".into()),
      twitch_id: Some(1),
      names: vec!["mellen".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    app.on_chat(chan, Chat::Mod(true));
    app.tools_here();
    asked(&mut rx);
    let unban =
      |id: &str, who: &str| Unban { id: id.into(), login: who.into(), name: who.into(), text: "sorry".into(), at: 0 };
    let loaded = Loaded {
      shield: Some(false),
      levels: Some([Some(1); 9]),
      unbans: Some(vec![unban("u1", "bob"), unban("u2", "amy")]),
      chatters: Some((1, vec!["zed".into()])),
    };
    app.on_net(NetEvent::Tools { chan: chan.into(), res: Ok(Got::Loaded(Box::new(loaded))) });
    (app, rx)
  }

  // the same mod screen open in another window saved an automod level or settled a request: this one reads again
  // without a loading view, keeps what it draws until the answer lands, says nothing of a read that failed, and
  // takes the answer in place (a request settled elsewhere leaves the list, and a question about it with it)
  #[test]
  fn an_open_mod_screen_reads_again_quietly_when_another_copy_saves() {
    use crate::net::pushed::Panel;
    let (mut app, mut rx) = ready("forsen");
    for p in [Panel::Automod, Panel::Unban] {
      app.on_net(NetEvent::ModPanel(p));
      assert_eq!(asked(&mut rx), ["forsen load"], "{p:?}");
      app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Err(Fail::Other) });
      let s = app.screen.as_ref().unwrap();
      assert_eq!(s.mt.as_ref().unwrap().view, View::Ready, "a failed quiet read changes nothing on screen");
      assert!(s.mt.as_ref().unwrap().msg.is_empty(), "and says nothing");
      assert!(rows(&app).contains(&"bob: sorry".to_owned()));
    }
    // other panels are not this screen's
    for p in [Panel::BlockedTerms, Panel::ChatSettings] {
      app.on_net(NetEvent::ModPanel(p));
    }
    assert!(asked(&mut rx).is_empty());
    // a question about a request is open when the request is settled in the other window
    let at =
      app.screen.as_ref().unwrap().mt.as_ref().unwrap().lines("").1.iter().position(|t| matches!(t, Target::Unban(1)));
    app.screen.as_mut().unwrap().st.at = at.unwrap();
    assert!(app.tools_key(&Key::Character("x")));
    assert!(rows(&app).contains(&"deny amy?  y yes · n no".to_owned()));
    asked(&mut rx);
    app.on_net(NetEvent::ModPanel(Panel::Unban));
    assert_eq!(asked(&mut rx), ["forsen load"]);
    let unban =
      |id: &str, who: &str| Unban { id: id.into(), login: who.into(), name: who.into(), text: "sorry".into(), at: 0 };
    let loaded = Loaded {
      shield: Some(true),
      levels: Some([Some(3); 9]),
      unbans: Some(vec![unban("u1", "bob")]),
      chatters: Some((1, vec!["zed".into()])),
    };
    app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Ok(Got::Loaded(Box::new(loaded))) });
    let r = rows(&app);
    assert!(r.contains(&"shield mode [true]".to_owned()) && r.contains(&"overall | 3".to_owned()));
    assert!(r.contains(&"# unban requests · 1 pending".to_owned()));
    assert!(!r.iter().any(|x| x.contains("deny amy")), "the question about a settled request is gone");
    assert!(app.screen.as_ref().unwrap().mt.as_ref().unwrap().confirm.is_none());
    // a frame while a change of ours is in flight waits for it, then asks once
    app.tools_pick(Target::Shield, None);
    assert_eq!(asked(&mut rx), ["forsen shield false"]);
    app.on_net(NetEvent::ModPanel(Panel::Automod));
    app.on_net(NetEvent::ModPanel(Panel::Unban));
    assert!(asked(&mut rx).is_empty(), "one ask at a time");
    app.on_net(NetEvent::Tools { chan: "forsen".into(), res: Ok(Got::Shield(false)) });
    assert_eq!(asked(&mut rx), ["forsen load"], "once, when the change landed");
    // no mod screen open: nothing is asked
    app.close_screen();
    asked(&mut rx);
    app.on_net(NetEvent::ModPanel(Panel::Automod));
    assert!(asked(&mut rx).is_empty());
  }
}
