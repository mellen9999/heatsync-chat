// the lists you keep, as screens over the chat: who you muted, blocked or hid, your filter rules (hidden
// words, highlights and patterns are rules) and ban reasons. j/k move, x removes the picked one, a (or
// enter on the add row) types a new one, enter on a person opens their card, esc closes. every change is
// the slash command's own path (`filter_cmd`), so /mute, /rule and this screen can never disagree.
// the mention rules are the exception: they live on the server, so a change is asked of it (app/mrules.rs)
// and enter switches a rule on or off
use winit::keyboard::{Key, NamedKey};

use super::App;
use super::filters::span_text;
use super::screen::{Page, Target};
use crate::emotes::block::Entry;
use crate::i18n::{f, t};
use crate::model::filter;
use crate::model::filtercmd::{self, Cmd, RuleCmd};
use crate::model::line::Line;
use crate::model::modcmd::Verb;
use crate::model::mrules::{self, Rule};
use crate::model::ownname::Hit;
use crate::ui::sheet::L;
use crate::ui::theme;
use crate::util::time::now_ms;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
  People,
  Rules,
  Reasons,
  // the server's mention rules
  Alerts,
  // your own slash commands
  Commands,
  // the mod toolbar's buttons: each one on or off
  Buttons,
  // which followed channels show their event lines, and for which games (app/followevents.rs)
  Follows,
  // the emotes you blocked, by name (app/lists_emotes.rs)
  Emotes,
  // the lines that said your name while you were away (app/ownname.rs)
  Named,
  // the pictures saved on this device, each with the word you type for it (app/yours.rs)
  Yours,
}

impl Kind {
  // the locale key's last part for each kind
  fn id(self) -> &'static str {
    match self {
      Kind::People => "people",
      Kind::Rules => "rules",
      Kind::Reasons => "reasons",
      Kind::Alerts => "alerts",
      Kind::Commands => "commands",
      Kind::Buttons => "buttons",
      Kind::Follows => "follows",
      Kind::Emotes => "emotes",
      Kind::Named => "named",
      Kind::Yours => "yours",
    }
  }

  fn title(self) -> &'static str {
    t(&format!("settings.lists.title.{}", self.id()))
  }

  fn addable(self) -> bool {
    !matches!(self, Kind::People | Kind::Buttons | Kind::Follows | Kind::Emotes | Kind::Named | Kind::Yours)
  }

  fn hint(self) -> &'static str {
    t(&format!("settings.lists.hint.{}", self.id()))
  }

  // the advanced syntax, behind ?
  fn more(self) -> Option<&'static str> {
    match self {
      Kind::Rules => Some(t("settings.lists.more.rules")),
      Kind::Alerts => Some(t("settings.lists.more.alerts")),
      _ => None,
    }
  }

  fn adding(self) -> &'static str {
    match self {
      Kind::Rules => t("settings.lists.adding.rules"),
      Kind::Reasons => t("settings.lists.adding.reasons"),
      Kind::Alerts => t("settings.lists.adding.alerts"),
      Kind::Commands => t("settings.lists.adding.commands"),
      Kind::Yours => t("settings.lists.adding.yours"),
      _ => t("settings.lists.adding.misc"),
    }
  }

  fn none(self) -> &'static str {
    match self {
      Kind::People => t("settings.lists.none.people"),
      Kind::Emotes => t("settings.lists.none.emotes"),
      Kind::Yours => t("settings.lists.none.yours"),
      _ => t("settings.lists.none.misc"),
    }
  }
}

// what x does to a row
#[derive(Clone, PartialEq, Eq, Debug)]
enum Del {
  Unmute(String),
  Unblock(String),
  AllowPings(String),
  Unhide(String),
  Reason(String),
  // its number in /rule list
  Rule(usize),
  // a mention rule, by the server's id
  Alert(u64),
  // one of your commands, by name
  Command(String),
  // a mod toolbar button, by its place in the catalog
  Button(usize),
  // a line that said your name: its address on the site, when it has one
  Said(Option<Box<str>>),
  // a blocked emote, by its entry in the block list
  Emote(Entry),
  // a saved picture, by its key (`provider:id`)
  Yours(String),
}

struct Item {
  text: String,
  detail: String,
  del: Del,
}

pub(super) struct Ls {
  pub kind: Kind,
  // who is hidden in the tab the screen was opened from
  hidden: Vec<Box<str>>,
  pub adding: bool,
  pub add: Line,
  // the rule being rewritten in the add box (its number), else None: enter saves it where it stands
  pub editing: Option<usize>,
  // the alert being tried on a line typed in the add box (its id), else None: enter asks the server, not adds
  pub trying: Option<u64>,
  // what the last change said, under the list
  pub msg: String,
  // the mention rules as the app holds them, and what an empty list says (signed out, still reading, none)
  mr: Vec<Rule>,
  mr_note: &'static str,
  // your commands as they stand
  cmds: Vec<(String, String)>,
  // the mod toolbar's picked buttons
  mask: u16,
  // the alerts' add box tried on the last day (alert_peek.rs)
  pub(super) peek: super::alert_peek::State,
  // the follow events screen: what the account holds, and the search
  pub(super) fe: super::followevents::View,
  // the blocked emotes as the app holds them (app/lists_emotes.rs)
  pub(super) emotes: Vec<(Entry, Option<Box<str>>)>,
  // the pictures saved on this device, as the list holds them (app/yours.rs keeps it current)
  pub(super) yours: Vec<crate::emotes::list::Entry>,
  // the lines that said your name, and what an empty list says (app/ownname.rs)
  said: Vec<Hit>,
  said_note: &'static str,
}

impl Ls {
  fn items(&self) -> Vec<Item> {
    let item = |text: &str, detail: &str, del| Item { text: text.to_owned(), detail: detail.to_owned(), del };
    filter::with(|fl| match self.kind {
      Kind::People => {
        let now = now_ms();
        let mut v: Vec<Item> = fl
          .mutes()
          .into_iter()
          .filter(|(_, until)| until.is_none_or(|u| u > now))
          .map(|(n, until)| {
            let left = until.map_or(t("settings.lists.forever").to_owned(), |u| {
              f("settings.lists.left", &[("span", &span_text((u - now) / 1000))])
            });
            item(n, &f("settings.lists.muted", &[("left", &left)]), Del::Unmute(n.to_owned()))
          })
          .collect();
        v.extend(fl.blocks_sorted().iter().map(|n| item(n, t("settings.lists.blocked"), Del::Unblock(n.clone()))));
        v.extend(
          fl.no_pings()
            .sorted()
            .into_iter()
            .map(|n| item(n, t("settings.lists.no_pings"), Del::AllowPings(n.to_owned()))),
        );
        v.extend(self.hidden.iter().map(|n| item(n, t("settings.lists.hidden"), Del::Unhide(n.to_string()))));
        v
      }
      Kind::Buttons => crate::model::modbar::CATALOG
        .iter()
        .enumerate()
        .map(|(i, c)| {
          let what = match c.verb {
            Verb::Delete => t("settings.lists.btn.delete").to_owned(),
            Verb::Timeout(s) => f("settings.lists.btn.timeout", &[("span", &span_text(i64::from(s)))]),
            Verb::Purge => t("settings.lists.btn.purge").to_owned(),
            Verb::Ban => t("settings.lists.btn.ban").to_owned(),
            Verb::Unban => t("settings.lists.btn.unban").to_owned(),
          };
          let on = t(if self.mask >> i & 1 == 1 { "settings.lists.on" } else { "settings.lists.off" });
          item(&f("settings.lists.btn.row", &[("label", c.label), ("what", &what)]), on, Del::Button(i))
        })
        .collect(),
      Kind::Commands => self.cmds.iter().map(|(n, e)| item(&format!("/{n}"), e, Del::Command(n.clone()))).collect(),
      Kind::Reasons => fl.reasons().iter().map(|r| item(r, "", Del::Reason(r.to_string()))).collect(),
      Kind::Alerts => self
        .mr
        .iter()
        .map(|r| {
          let (pattern, detail) = mrules::describe(r);
          item(&pattern, &detail, Del::Alert(r.id))
        })
        .collect(),
      Kind::Follows => Vec::new(),
      Kind::Named => {
        let now = now_ms();
        self
          .said
          .iter()
          .map(|h| {
            item(
              &format!("{}: {}", h.name, h.snippet),
              &format!("{} {} · {}", h.platform.name(), h.channel, crate::model::card::ago(now, h.at)),
              Del::Said(h.url.clone()),
            )
          })
          .collect()
      }
      Kind::Yours => self
        .yours
        .iter()
        .map(|e| {
          let from = if e.a.is_some() { format!("{} · {}", e.n, e.p.name()) } else { e.p.name().to_owned() };
          item(e.word(), &from, Del::Yours(e.key()))
        })
        .collect(),
      Kind::Emotes => super::lists_emotes::rows(&self.emotes)
        .into_iter()
        .map(|(text, detail, e)| item(&text, &detail, Del::Emote(e)))
        .collect(),
      Kind::Rules => fl
        .rules()
        .describe()
        .iter()
        .enumerate()
        .map(|(i, d)| item(d.split_once(' ').map_or(&**d, |x| x.1), &fl.rules().extras(i), Del::Rule(i + 1)))
        .collect(),
    })
  }

  pub(super) fn lines(&self) -> (Vec<L>, Vec<Target>) {
    if self.kind == Kind::Follows {
      return self.fe.lines();
    }
    let items = self.items();
    let row = |a: String, b: String| L::Row { a, b, pill: None };
    let mut lines: Vec<L> = items.iter().map(|i| row(i.text.clone(), i.detail.clone())).collect();
    let mut marks: Vec<Target> = (0..items.len()).map(Target::Item).collect();
    if items.is_empty() {
      let none = match self.kind {
        Kind::Alerts => self.mr_note,
        Kind::Named => self.said_note,
        _ => self.kind.none(),
      };
      lines.push(row(none.into(), String::new()));
      marks.push(Target::None);
    }
    if self.kind.addable() {
      lines.push(row(t("settings.lists.add").into(), "a".into()));
      marks.push(Target::AddItem);
    }
    // what the rule being typed would have caught, under the add row
    for (said, at) in &self.peek.rows {
      lines.push(L::Tint { a: said.clone(), b: at.clone(), ink: theme::dim() });
      marks.push(Target::None);
    }
    (lines, marks)
  }

  pub(super) fn title(&self) -> String {
    let n = self.items().len();
    if n == 0 {
      self.kind.title().to_owned()
    } else {
      f("settings.lists.title_n", &[("title", self.kind.title()), ("n", &n.to_string())])
    }
  }

  pub(super) fn tip(&self) -> &str {
    if self.msg.is_empty() { self.kind.hint() } else { &self.msg }
  }

  pub(super) fn keys(&self) -> &'static str {
    if self.kind == Kind::Follows {
      return match (self.adding, self.fe.search) {
        (true, true) => t("settings.lists.keys.search"),
        (true, false) => t("settings.lists.keys.add"),
        _ => t("settings.lists.keys.follows"),
      };
    }
    match (self.adding, self.kind.addable()) {
      (true, _) if self.trying.is_some() => t("settings.lists.keys.try"),
      (true, _) if self.editing.is_some() => t("settings.lists.keys.edit"),
      (true, _) => t("settings.lists.keys.add"),
      (_, true) if self.kind == Kind::Alerts => t("settings.lists.keys.alerts"),
      (_, true) if self.kind == Kind::Rules => t("settings.lists.keys.rules"),
      (_, true) => t("settings.lists.keys.addable"),
      _ if self.kind == Kind::Buttons => t("settings.lists.keys.buttons"),
      _ if self.kind == Kind::Emotes => t("settings.lists.keys.emotes"),
      _ if self.kind == Kind::Named => t("settings.lists.keys.named"),
      _ if self.kind == Kind::Yours => t("settings.lists.keys.yours"),
      _ => t("settings.lists.keys.people"),
    }
  }

  pub(super) fn prompt(&self) -> String {
    if self.kind == Kind::Follows {
      return f(
        "settings.lists.prompt",
        &[("what", t(if self.fe.search { "settings.fe.search" } else { "settings.fe.game_ph" }))],
      );
    }
    let what = if self.trying.is_some() { t("settings.lists.adding.try") } else { self.kind.adding() };
    f("settings.lists.prompt", &[("what", what)])
  }
}

impl App {
  pub(super) fn list_open(&mut self, kind: Kind) {
    let hidden = self.tabs.get(self.active).map(|t| t.view.hidden_users()).unwrap_or_default();
    let (mr, mr_note) = (self.mrules.clone(), self.mrules_note());
    let (said, said_note) = (self.ownname_hits(), self.ownname_note());
    let emotes = if kind == Kind::Emotes { self.res.blocked.entries() } else { Vec::new() };
    let yours = if kind == Kind::Yours { self.res.yours.entries().to_vec() } else { Vec::new() };
    self.open_screen(Page::List);
    if let Some(s) = &mut self.screen {
      let cmds = self.ucmds.iter().map(|(n, e)| (n.to_owned(), e.to_owned())).collect();
      let mask = self.set.mod_buttons;
      s.ls = Some(Box::new(Ls {
        kind,
        hidden,
        adding: false,
        add: Line::default(),
        editing: None,
        trying: None,
        msg: String::new(),
        mr,
        mr_note,
        cmds,
        mask,
        peek: Default::default(),
        fe: Default::default(),
        emotes,
        yours,
        said,
        said_note,
      }));
    }
    if kind == Kind::Follows {
      self.fe_load();
    }
    if kind == Kind::Alerts {
      // another device may have changed them since the last read
      self.mrules_look();
    }
    if kind == Kind::Emotes {
      self.blocked_emotes_look();
    }
    if kind == Kind::Named {
      self.ownname_look();
    }
  }

  // the mention rules changed (or were read): the open list shows the new ones
  pub(super) fn list_sync(&mut self) {
    let (mr, mr_note) = (self.mrules.clone(), self.mrules_note());
    let (said, said_note) = (self.ownname_hits(), self.ownname_note());
    if let Some(l) = self.ls() {
      (l.mr, l.mr_note) = (mr, mr_note);
      (l.said, l.said_note) = (said, said_note);
    }
  }

  fn list_cmds_sync(&mut self) {
    let cmds = self.ucmds.iter().map(|(n, e)| (n.to_owned(), e.to_owned())).collect();
    if let Some(l) = self.ls() {
      l.cmds = cmds;
    }
  }

  // a word under the open list, or in the status line when no list is open
  pub(super) fn list_note(&mut self, text: String) {
    match self.ls() {
      Some(l) => l.msg = text,
      None => self.say(text),
    }
  }

  pub(super) fn ls(&mut self) -> Option<&mut Ls> {
    self.screen.as_mut()?.ls.as_deref_mut()
  }

  // what the status line said last (the slash command's own words), kept under the list
  fn said(&self) -> String {
    self.tabs.get(self.active).and_then(|t| t.view.msgs().next_back()).map(|m| m.body.to_string()).unwrap_or_default()
  }

  fn list_run(&mut self, cmd: Cmd) {
    self.filter_cmd(cmd);
    let said = self.said();
    if let Some(l) = self.ls() {
      l.msg = said;
    }
  }

  // x on the picked row
  fn list_delete(&mut self, i: usize) {
    let Some(item) = self.ls().and_then(|l| l.items().into_iter().nth(i)) else { return };
    match item.del {
      Del::Unmute(n) => self.list_run(Cmd::Unmute(n)),
      Del::Unblock(n) => self.list_run(Cmd::Unblock(n)),
      Del::AllowPings(n) => {
        self.no_pings(&n, false);
        let said = self.said();
        if let Some(l) = self.ls() {
          l.msg = said;
        }
      }
      Del::Unhide(n) => {
        self.list_run(Cmd::Hide(n.clone(), false));
        if let Some(l) = self.ls() {
          l.hidden.retain(|h| **h != *n);
        }
      }
      Del::Reason(text) => self.list_run(Cmd::Reason { add: false, text: Some(text) }),
      Del::Rule(n) => self.list_run(Cmd::Rule(RuleCmd::Del(n.to_string()))),
      Del::Alert(id) => self.mrules_remove(id),
      Del::Button(_) | Del::Said(_) => {}
      Del::Emote(e) => self.blocked_emote_free(&e, &item.text),
      Del::Yours(key) => {
        let url =
          self.res.yours.entries().iter().position(|e| e.key() == key).map(|i| self.res.yours.url(i).to_owned());
        if let Some(url) = url {
          self.yours_remove(&url);
          let said = self.said();
          self.list_note(said);
        }
      }
      Del::Command(n) => {
        let said = self.ucmd_remove(&n);
        self.list_cmds_sync();
        self.list_note(said);
      }
    }
  }

  // enter on the typed line
  fn list_add(&mut self) {
    let Some(l) = self.ls() else { return };
    let (kind, typed, editing) = (l.kind, l.add.text.trim().to_owned(), l.editing);
    if kind == Kind::Follows {
      return self.fe_enter();
    }
    if typed.is_empty() {
      return;
    }
    if kind == Kind::Yours {
      return self.list_rename(editing, &typed);
    }
    if self.ls().is_some_and(|l| l.trying.is_some()) {
      return self.alert_try_send(&typed);
    }
    if kind == Kind::Alerts {
      // kept in the box when refused, so it can be fixed
      let said = self.mrules_add(&typed);
      let sent = said.is_none();
      self.list_note(said.unwrap_or_else(|| t("settings.lists.adding_now").to_owned()));
      if let Some(l) = self.ls().filter(|_| sent) {
        l.add.set_text(String::new());
        l.add.home();
      }
      return;
    }
    if kind == Kind::Commands {
      // kept in the box when refused, so it can be fixed
      match self.ucmd_add(&typed) {
        Err(e) => return self.list_note(e),
        Ok(said) => {
          self.list_cmds_sync();
          self.list_note(said);
        }
      }
      if let Some(l) = self.ls() {
        l.add.set_text(String::new());
        l.add.home();
      }
      return;
    }
    let cmd = match kind {
      Kind::Reasons => Cmd::Reason { add: true, text: Some(typed) },
      Kind::Rules => match filtercmd::command(&format!(
        "/rule {} {typed}",
        editing.map_or("add".to_owned(), |n| format!("edit {n}"))
      )) {
        Some(c) => c,
        None => return,
      },
      Kind::People
      | Kind::Alerts
      | Kind::Commands
      | Kind::Buttons
      | Kind::Follows
      | Kind::Emotes
      | Kind::Named
      | Kind::Yours => {
        return;
      }
    };
    // a rule that would not save stays in the box, with why, so it can be fixed
    let refused = editing.is_some() && matches!(cmd, Cmd::Usage(_));
    self.list_run(cmd);
    let said = self.said();
    let kept = editing.is_some() && !said.starts_with(crate::i18n::t("mod.filter.rule_changed"));
    if refused || kept {
      return;
    }
    if let Some(l) = self.ls() {
      l.add.set_text(String::new());
      l.add.home();
      if l.editing.take().is_some() {
        l.adding = false;
        if let Some(s) = self.screen.as_mut() {
          s.typing = false;
        }
      }
    }
  }

  // enter on a saved picture: the word you type for it, typed over, enter saves; naming it what it is called clears it
  fn list_rename(&mut self, editing: Option<usize>, typed: &str) {
    let Some(at) = editing.and_then(|n| n.checked_sub(1)) else { return };
    let Some(old) = self.res.yours.entries().get(at).map(|e| e.word().to_owned()) else { return };
    self.yours_rename(&old, typed);
    let said = self.said();
    let done = self.res.yours.entries().get(at).is_some_and(|e| e.word() == typed || e.n == typed);
    if let Some(l) = self.ls() {
      l.msg = said;
      if done {
        (l.adding, l.editing) = (false, None);
        l.add.set_text(String::new());
        l.add.home();
      }
    }
    if done && let Some(s) = self.screen.as_mut() {
      s.typing = false;
    }
  }

  // e on a rule or a saved picture: its words come into the add box, enter saves them back into the same row
  fn list_edit(&mut self, i: usize) {
    if self.ls().is_some_and(|l| l.kind == Kind::Yours) {
      let Some(l) = self.ls() else { return };
      let Some(word) = l.yours.get(i).map(|e| e.word().to_owned()) else { return };
      l.editing = Some(i + 1);
      l.add.set_text(word);
      l.add.end();
      l.msg.clear();
      l.adding = true;
      if let Some(s) = self.screen.as_mut() {
        s.typing = true;
      }
      return;
    }
    let Some(l) = self.ls().filter(|l| l.kind == Kind::Rules) else { return };
    let Some(v) = filter::with(|f| f.rules().view(i)) else { return };
    l.editing = Some(i + 1);
    l.add.set_text(format!("{} {} {}", v.action, v.ty, v.value));
    l.add.end();
    l.msg.clear();
    l.adding = true;
    if let Some(s) = self.screen.as_mut() {
      s.typing = true;
    }
    self.list_preview();
  }

  // n / s / + - on a highlight rule: notify, the next sound, the volume. every one is the slash command's own path
  fn list_rule_tweak(&mut self, i: usize, key: &str) {
    let Some(v) = filter::with(|f| f.rules().view(i)) else { return };
    let n = (i + 1).to_string();
    let cmd = match key {
      "n" => RuleCmd::Notify(n, !v.notify),
      "s" => {
        // off, then each preset in turn, then off again; a file of yours is set with /rule sound
        let order = ["ping", "blip", "knock", "chime"];
        let next = match v.sound.as_deref() {
          None => order[0],
          Some(cur) => order.iter().position(|o| *o == cur).and_then(|p| order.get(p + 1)).copied().unwrap_or("off"),
        };
        RuleCmd::Sound(n, next.to_owned())
      }
      _ => {
        let now = v.volume.unwrap_or_else(|| self.set.mention_volume.percent());
        let to = if key == "+" { now.saturating_add(10).min(100) } else { now.saturating_sub(10) };
        RuleCmd::Volume(n, Some(to))
      }
    };
    self.list_run(Cmd::Rule(cmd));
  }

  // the add box while it holds a rule: how many of the lines already here it would catch (ext "matches n of the
  // last 200 messages"), from the real matcher
  pub(super) fn list_preview(&mut self) {
    const ROWS: usize = 200;
    self.fe_typed();
    let Some(l) = self.ls().filter(|l| l.kind == Kind::Rules && l.adding) else { return };
    let (typed, case) = (
      l.add.text.trim().to_owned(),
      l.editing.and_then(|n| filter::with(|f| f.rules().view(n - 1))).is_some_and(|v| v.case),
    );
    let text = if typed.is_empty() {
      String::new()
    } else {
      let parts = match filtercmd::command(&format!("/rule add {typed}")) {
        Some(Cmd::Rule(RuleCmd::Add { action, ty, value })) => Some((action, ty, value)),
        _ => None,
      };
      let tried = parts.and_then(|(a, t, v)| {
        let rows = self.tabs.get(self.active)?.view.msgs().rev().take(ROWS).collect::<Vec<_>>();
        crate::model::rules::Rules::preview(&a, &t, &v, case, rows.into_iter(), "")
      });
      match tried {
        None => t("settings.lists.try.not_rule").to_owned(),
        Some((_, 0)) => t("settings.lists.try.no_lines").to_owned(),
        Some((0, n)) => f("settings.lists.try.none", &[("n", &n.to_string())]),
        Some((h, n)) => f("settings.lists.try.some", &[("h", &h.to_string()), ("n", &n.to_string())]),
      }
    };
    if let Some(l) = self.ls() {
      l.msg = text;
    }
  }

  fn list_start_add(&mut self) {
    if let Some(s) = self.screen.as_mut()
      && let Some(l) = s.ls.as_deref_mut()
      && l.kind.addable()
    {
      (l.adding, s.typing) = (true, true);
      l.msg.clear();
    }
  }

  // enter / click on a row: a person opens their card, the add row starts typing
  pub(super) fn list_pick(&mut self, t: Target) {
    if self.ls().is_some_and(|l| l.kind == Kind::Follows) {
      return self.fe_pick(t);
    }
    match t {
      Target::AddItem => self.list_start_add(),
      Target::Item(i) => {
        if self.ls().is_some_and(|l| l.kind == Kind::Yours) {
          return self.list_edit(i);
        }
        if let Some(Del::Alert(id)) =
          self.ls().filter(|l| l.kind == Kind::Alerts).and_then(|l| l.items().into_iter().nth(i)).map(|x| x.del)
        {
          return self.mrules_toggle(id);
        }
        if let Some(Del::Said(url)) =
          self.ls().filter(|l| l.kind == Kind::Named).and_then(|l| l.items().into_iter().nth(i)).map(|x| x.del)
        {
          if let Some(url) = url {
            self.open_link(&url);
          }
          return;
        }
        if let Some(Del::Button(b)) =
          self.ls().filter(|l| l.kind == Kind::Buttons).and_then(|l| l.items().into_iter().nth(i)).map(|x| x.del)
        {
          super::modseed::mod_buttons_decided();
          self.set.mod_buttons ^= 1 << b;
          let mask = self.set.mod_buttons;
          self.set.save();
          if let Some(l) = self.ls() {
            l.mask = mask;
          }
          return self.wake();
        }
        let Some(l) = self.ls().filter(|l| l.kind == Kind::People) else { return };
        let Some(name) = l.items().into_iter().nth(i).map(|x| x.text) else { return };
        self.close_screen();
        self.user_cmd(&name);
      }
      _ => {}
    }
  }

  // the screen's keys while it shows a list. true = spent
  pub(super) fn list_key(&mut self, key: &Key<&str>, text: Option<&str>) -> bool {
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    let accepts = self.ime.accepts_key_text();
    let Some(s) = self.screen.as_mut() else { return false };
    let at = s.target();
    let Some(l) = s.ls.as_deref_mut() else { return false };
    if l.adding {
      match key {
        Key::Named(NamedKey::Escape) if l.editing.is_some() => {
          (l.adding, s.typing, l.editing) = (false, false, None);
          l.add.set_text(String::new());
          l.add.home();
          l.msg.clear();
        }
        Key::Named(NamedKey::Escape) if !l.add.text.is_empty() => {
          l.add.set_text(String::new());
          l.add.home();
        }
        Key::Named(NamedKey::Escape) => (l.adding, s.typing, l.trying) = (false, false, None),
        Key::Named(NamedKey::Enter) => self.list_add(),
        _ if super::tabs::edit_line(&mut l.add, key, ctrl) => {}
        Key::Character(_) | Key::Named(NamedKey::Space) if !ctrl && !alt => {
          if let Some(t) = text.filter(|_| accepts) {
            l.add.insert(t);
          }
        }
        _ => {}
      }
      // a typed key moves the count; enter has just said what it did, and that stays
      if *key != Key::Named(NamedKey::Enter) {
        self.list_preview();
      }
      self.peek_sync();
      return true;
    }
    if l.kind == Kind::Follows {
      return self.fe_key(key);
    }
    match key {
      Key::Character(k @ ("e" | "n" | "s" | "+" | "-" | "=")) if !ctrl && !alt && l.kind == Kind::Rules => {
        let k: &str = if *k == "=" { "+" } else { k };
        if let Some(Target::Item(i)) = s.target() {
          match k {
            "e" => self.list_edit(i),
            _ => self.list_rule_tweak(i, k),
          }
        }
      }
      Key::Character("r" | "e") if !ctrl && !alt && l.kind == Kind::Yours => {
        if let Some(Target::Item(i)) = s.target() {
          self.list_edit(i);
        }
      }
      Key::Character("c") if !ctrl && !alt && l.kind == Kind::Yours => self.yours_code(),
      Key::Character("v") if !ctrl && !alt && l.kind == Kind::Yours => self.yours_load(),
      Key::Character("x") | Key::Named(NamedKey::Delete) if !ctrl => {
        if let Some(Target::Item(i)) = s.target() {
          self.list_delete(i);
        }
      }
      Key::Character("t") if !ctrl && !alt && l.kind == Kind::Alerts => {
        if let Some(Target::Item(i)) = at
          && let Some(Del::Alert(id)) = l.items().into_iter().nth(i).map(|x| x.del)
        {
          self.alert_try_start(id);
        }
      }
      Key::Character("a") if !ctrl => self.list_start_add(),
      Key::Character("?") if l.kind.more().is_some() => l.msg = l.kind.more().unwrap_or_default().to_owned(),
      _ => return false,
    }
    true
  }
}
