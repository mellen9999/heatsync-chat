// the settings screen (ctrl-, / /settings / the gear) and the key map (? / /keys): list screens over the
// chat built from model::schema and model::keys. j/k move, space or enter changes the row, / searches,
// esc closes. every change goes through `flip`, the same path the slash commands use
use winit::keyboard::{Key, NamedKey};

use super::App;
use super::lists::Kind;
use crate::i18n::{f, t};
use crate::model::keys::KEYS;
use crate::model::line::Line;
use crate::model::schema::{Ctl, DEFS, Def, Fx};
use crate::model::settings::{Settings, ZOOM_MAX, ZOOM_STEP, clamp_zoom};
use crate::model::vi::Mode;
use crate::ui::canvas::Rect;
use crate::ui::sheet::{self, L, State};
use crate::ui::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
  Settings,
  Keys,
  // a twitch room's blocked terms (app::blocked)
  Blocked,
  // a tab's stream stats (app::stats)
  Summary,
  // a twitch channel's stream and chat modes (app::status)
  Status,
  // a twitch room's mod tools (app::modtools)
  ModTools,
  // a twitch channel's prediction (app::pred)
  Pred,
  // who you are logged in as (app::account)
  Account,
  // who you follow is live (app::following)
  Following,
  // your twitch follows, picked into tabs (app::import)
  Import,
  // the posts you saved (app::saved)
  Saved,
  // the site's public lists: trending people… (app::browse)
  Browse,
  // ctrl-k: the site's search box (app::omni)
  Omni,
  // your heatsync emotes: slots, removed, saved sets (app::inventory)
  Inventory,
  // a list you keep: muted & blocked people, highlight words, filter rules… (app::lists)
  List,
  // the installed font families, one picked (app::fontpick)
  Fonts,
}

pub struct Screen {
  page: Page,
  pub(super) st: State,
  pub(super) q: Line,
  pub(super) typing: bool,
  // the first g of gg
  chord: bool,
  pub(super) bt: Option<Box<super::blocked::Bt>>,
  pub(super) mt: Option<Box<super::modtools::Mt>>,
  pub(super) inv: Option<Box<super::inventory::Inv>>,
  pub(super) ls: Option<Box<super::lists::Ls>>,
  // the fonts screen: every installed family, as the system listed them
  pub(super) fonts: Vec<String>,
  // the summary: whose (tab name), and its title and lines as last read
  pub(super) of: Box<str>,
  // the summary's tab by its uid: two tabs can read the same (a twitch `x` and a kick `x`)
  pub(super) of_tab: u64,
  // the settings screen is asking "reset everything to defaults?": y does it, any other key keeps
  pub(super) ask_reset: bool,
  // the same for "are you 18 or older?" before an adult switch goes on (adult.rs): the switch it is for
  pub(super) ask_age: Option<&'static Def>,
  // the same for taking the settings backup in
  pub(super) ask_import: Option<Pending>,
  pub(super) title: String,
  pub(super) shown: Vec<L>,
  // the status screen: what its rows stand for, and the stream (None = still asking, Some(None) = no answer)
  pub(super) marks: Vec<Target>,
  pub(super) info: Option<Option<crate::model::status::Info>>,
  // how many characters of a row the screen holds across, as last drawn (the key map wraps to it)
  cols: usize,
}

// a settings file that was read and fits, waiting for the y: what it leaves you with, the question that
// says what it will do, and the line that says what it did
pub(super) struct Pending {
  pub plan: crate::model::sync::backup::Plan,
  pub ask: String,
}

// what a row stands for
#[derive(Clone, Copy)]
pub(super) enum Target {
  Def(&'static Def),
  // the settings row that puts every look and behaviour back to its default (asks first)
  Reset,
  // the settings rows that write the backup file, and take it back (asks first)
  Export,
  Import,
  // blocked terms: a term (its place in the list), ask for the permission, ask again
  Term(usize),
  Allow,
  Retry,
  // the status screen: a chat mode, the stream summary, blocked terms
  Mode(crate::model::modes::Mode),
  Summary,
  BlockedTerms,
  ModTools,
  // mod tools: shield mode, an automod level (its place), an unban request (its place)
  Shield,
  Level(u8),
  Unban(usize),
  // the account screen: log in, link, log out
  Account(super::account::Step),
  // the following screen: a live person (their place in the list)
  Live(usize),
  // the import screen: a follow, a button, a way in
  Imp(super::import::Step),
  // the saved posts: a row (its place in the list)
  Saved(usize),
  // the site's lists: a row
  Browse(usize),
  // the search box's results: a row (its place among the rows)
  Omni(usize),
  // your emotes: a row of the current tab (its place in that tab's full list)
  Inv(usize),
  // the fonts screen: a family (its place in the full list), the system monospace
  Font(usize),
  FontOff,
  // a list screen: an entry (its place), the row that adds one
  Item(usize),
  AddItem,
  None,
}

// what the reset row answers to in the search, and what it says
const RESET_WORDS: &str = "reset to defaults restore default settings";
const RESET_LABEL: &str = "settings.screen.reset_label";
const RESET_TIP: &str = "settings.screen.reset_tip";
const RESET_ASK: &str = "settings.screen.reset_ask";

// what the backup rows answer to in the search, and what they say
const BACKUP_WORDS: &str = "backup export import save restore file";
pub(super) const EXPORT_LABEL: &str = "settings.screen.export_label";
pub(super) const IMPORT_LABEL: &str = "settings.screen.import_label";

// what a key asks of the app, once the screen's own state is updated
enum Do {
  Nothing,
  Close,
  Toggle,
  // l / h: set a switch on / off, or step zoom up / down
  Adjust(bool),
  Keys,
  Settings,
  // y / p on the theme row: copy the theme's code, paste one
  ThemeCopy,
  ThemePaste,
}

impl Screen {
  fn new(page: Page) -> Self {
    Screen {
      page,
      st: State::default(),
      q: Line::default(),
      typing: false,
      chord: false,
      bt: None,
      mt: None,
      inv: None,
      ls: None,
      fonts: Vec::new(),
      of: "".into(),
      of_tab: 0,
      ask_reset: false,
      ask_age: None,
      ask_import: None,
      title: String::new(),
      shown: Vec::new(),
      marks: Vec::new(),
      info: None,
      cols: 80,
    }
  }

  pub fn page(&self) -> Page {
    self.page
  }

  pub fn typing(&self) -> bool {
    self.typing
  }

  // where typed text goes: the search, or the blocked term being added
  pub fn query_mut(&mut self) -> &mut Line {
    match (self.bt.as_deref_mut(), self.inv.as_deref_mut(), self.ls.as_deref_mut()) {
      (Some(bt), ..) if bt.adding => &mut bt.add,
      (_, Some(iv), _) if iv.ask.is_some() => &mut iv.input,
      (.., Some(ls)) if ls.adding => &mut ls.add,
      _ => &mut self.q,
    }
  }

  pub(super) fn lines(&self, set: &Settings) -> (Vec<L>, Vec<Target>) {
    match self.page {
      Page::Keys => keys_lines(set.vi, self.cols),
      Page::Settings => settings_lines(self.q.text.trim(), set),
      Page::Blocked => self.bt.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |b| b.lines(&self.q.text)),
      Page::Summary => (self.shown.clone(), vec![Target::None; self.shown.len()]),
      Page::Status => (self.shown.clone(), self.marks.clone()),
      Page::Pred => (self.shown.clone(), vec![Target::None; self.shown.len()]),
      Page::ModTools => self.mt.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |m| m.lines(&self.q.text)),
      Page::Account | Page::Following | Page::Import | Page::Saved | Page::Browse | Page::Omni => {
        (self.shown.clone(), self.marks.clone())
      }
      Page::Inventory => self.inv.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |v| v.lines(&self.q.text)),
      Page::List => self.ls.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |l| l.lines()),
      Page::Fonts => super::fontpick::rows(&self.fonts, &self.q.text, set.font_family.as_str()),
    }
  }

  // what the picked row stands for (settings aside: their rows need the settings to list)
  pub(super) fn target(&self) -> Option<Target> {
    let (_, t) = self.lines(&Settings::default());
    t.get(self.st.at).copied()
  }
}

// how many characters of a label fit across a screen `w` px wide: the width less 6 of padding and one cell each
// side (see ui::sheet). the cell is measured over forty so a fraction of a pixel a glyph cannot add up to a
// clipped word at the end of the line
fn label_cols(text: &mut crate::ui::text::Text, w: i32) -> usize {
  let em = text.em().max(1);
  let adv = text.layout(&"0".repeat(40), &[], &[], f32::MAX).full_width() / 40.0;
  (((w - 12 - 2 * em) as f32 / adv.max(1.0)).floor() as usize).max(20)
}

// the key map: a heading per group, a row per line. a vi row says so (`vi` before its keys) and reads dim until
// vi mode is on; a group made only of them says it once, in its heading. a row that does not fit `cols`
// characters across says what it does, dim, on the lines under its keys
fn keys_lines(vi: bool, cols: usize) -> (Vec<L>, Vec<Target>) {
  let mut lines = Vec::new();
  for g in &KEYS {
    let all = g.all_vi();
    let mixed = !all && g.rows.iter().any(|r| r.vi);
    let name = t(g.name);
    lines.push(L::Head(if all { format!("{name} · vi") } else { name.to_owned() }));
    let lead = if mixed { 4 } else { 0 };
    for r in g.rows {
      let does = t(r.does);
      let a = match (mixed, r.vi) {
        (true, true) => format!("vi  {}", r.keys),
        (true, false) => format!("    {}", r.keys),
        _ => r.keys.to_owned(),
      };
      let row = |a: String, b: String| {
        if r.vi && !vi { L::Tint { a, b, ink: theme::dim() } } else { L::Row { a, b, pill: None } }
      };
      if a.chars().count() + 2 + does.chars().count() <= cols {
        lines.push(row(a, does.to_owned()));
        continue;
      }
      lines.push(row(a, String::new()));
      for part in wrap(does, cols.saturating_sub(lead + 2)) {
        lines.push(L::Tint { a: format!("{:1$}{part}", "", lead + 2), b: String::new(), ink: theme::dim() });
      }
    }
  }
  let n = lines.len();
  (lines, vec![Target::None; n])
}

// `s` cut at spaces into lines of at most `width` characters (a longer word keeps a line to itself)
fn wrap(s: &str, width: usize) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  for word in s.split_whitespace() {
    match out.last_mut() {
      Some(l) if l.chars().count() + 1 + word.chars().count() <= width => {
        l.push(' ');
        l.push_str(word);
      }
      _ => out.push(word.to_owned()),
    }
  }
  out
}

// under the key map: what the `vi` rows need
fn keys_tip(vi: bool) -> &'static str {
  if vi { t("settings.screen.keys_tip_vi") } else { t("settings.screen.keys_tip_plain") }
}

// a row whose enter opens a list of its own says so on the row itself
pub(super) const OPENS: &str = "enter \u{203a}";

fn opens(summary: String) -> String {
  format!("{summary} \u{b7} {OPENS}")
}

fn settings_lines(q: &str, set: &Settings) -> (Vec<L>, Vec<Target>) {
  let mut lines = Vec::new();
  let mut targets = Vec::new();
  let mut last = None;
  for d in DEFS.iter().filter(|d| d.has_row() && d.matches(q)) {
    if last != Some((d.cat, d.section)) {
      last = Some((d.cat, d.section));
      lines.push(L::Head(f("settings.screen.head", &[("cat", d.cat.title()), ("section", d.section_t())])));
      targets.push(Target::None);
    }
    let (b, pill) = match d.ctl {
      Ctl::Pill(..) => (String::new(), d.on(set)),
      Ctl::Zoom => (format!("{}%", set.zoom), None),
      Ctl::Side => (set.tab_side.name().to_owned(), None),
      Ctl::Counter => (set.tab_counter.name().to_owned(), None),
      Ctl::Pick(..) => (pick_shown(d, set), None),
      Ctl::Rules => {
        let n = crate::model::filter::with(|f| f.rules().len());
        (opens(if n == 0 { t("settings.screen.none").to_owned() } else { n.to_string() }), None)
      }
      Ctl::Alerts | Ctl::Events | Ctl::Commands | Ctl::BlockedEmotes | Ctl::SaidName | Ctl::Link(..) => {
        (OPENS.to_owned(), None)
      }
      Ctl::People => {
        let (m, b) = crate::model::filter::with(|f| (f.mutes().len(), f.blocks_sorted().len()));
        (
          opens(if m + b == 0 {
            t("settings.screen.nobody").to_owned()
          } else {
            f("settings.screen.muted_blocked", &[("muted", &m.to_string()), ("blocked", &b.to_string())])
          }),
          None,
        )
      }
      Ctl::Buttons(get, _) => {
        let m = get(set);
        (opens(if m == 0 { t("settings.screen.none").to_owned() } else { crate::model::modbar::labels(m) }), None)
      }
      Ctl::Reasons => {
        let n = crate::model::filter::with(|f| f.reasons().len());
        (opens(if n == 0 { t("settings.screen.none").to_owned() } else { n.to_string() }), None)
      }
      Ctl::Text(w) => {
        let v = (w.get)(set);
        let shown = if v.is_empty() { d.none_t().to_owned() } else { (w.show)(v).to_owned() };
        // the font row opens the installed families
        (if d.fx == Fx::Font { opens(shown) } else { shown }, None)
      }
    };
    lines.push(L::Row { a: d.label_t().to_owned(), b, pill });
    targets.push(Target::Def(d));
  }
  // the backup, then the reset: both touch every setting, so they sit last, away from the cursor's start
  let backup_words = format!("{BACKUP_WORDS} {} {}", t(EXPORT_LABEL), t(IMPORT_LABEL)).to_lowercase();
  if q.split_whitespace().all(|w| backup_words.contains(&w.to_lowercase())) {
    lines.push(L::Head(t("settings.screen.backup_head").into()));
    targets.push(Target::None);
    let at = crate::store::shown(crate::model::sync::backup::FILE);
    lines.push(L::Row { a: t(EXPORT_LABEL).to_owned(), b: at.clone(), pill: None });
    targets.push(Target::Export);
    lines.push(L::Row { a: t(IMPORT_LABEL).to_owned(), b: at, pill: None });
    targets.push(Target::Import);
  }
  let reset_words = format!("{RESET_WORDS} {}", t(RESET_LABEL).to_lowercase());
  if q.split_whitespace().all(|w| reset_words.contains(&w.to_lowercase())) {
    lines.push(L::Head(t("settings.screen.reset_head").into()));
    targets.push(Target::None);
    lines.push(L::Row { a: t(RESET_LABEL).to_owned(), b: t("settings.screen.enter_asks").to_owned(), pill: None });
    targets.push(Target::Reset);
  }
  (lines, targets)
}

// a Pick row's value as the screen shows it: its name, and for the language its own name beside the code
fn pick_shown(d: &Def, set: &Settings) -> String {
  let name = d.picked(set).unwrap_or_default();
  match (d.id, d.at(set)) {
    ("language", Some(i)) if i > 0 && i <= crate::i18n::lang::NATIVE.len() => {
      f("settings.screen.lang_native", &[("code", name), ("name", crate::i18n::lang::NATIVE[i - 1])])
    }
    _ => name.to_owned(),
  }
}

// the status line when chat logs start: the folder, with the home folder as ~
pub(super) fn logs_said(dir: Option<std::path::PathBuf>) -> String {
  let Some(dir) = dir else { return t("settings.screen.logs_here").to_owned() };
  f("settings.screen.logs_to", &[("dir", &crate::util::dirs::show(&dir))])
}

impl App {
  // ---- changing a setting: the one path for slash commands and the screen ----

  // what a flipped switch has to redo
  pub(super) fn applied(&mut self, fx: Fx) {
    match fx {
      Fx::None => {}
      Fx::Vi => self.mode = Mode::Insert,
      Fx::Glow => {
        for v in self.tabs.iter_mut().flat_map(|t| t.views()) {
          v.glow = self.set.first_glow;
          v.invalidate();
        }
      }
      Fx::ReadLine => {
        for v in self.tabs.iter_mut().flat_map(|t| t.views()) {
          v.clear_read();
        }
      }
      Fx::Paints => {
        self.res.cosmetics.on = self.set.paints;
        self.res.cosmetics.hs_on = self.set.hs_paints;
        // the 7tv lookup of your own id follows the switch
        let id = self.me.as_ref().and_then(|m| m.twitch_id);
        self.net.send(crate::net::Cmd::SevenTvMe(super::net_events::seventv_id(id, self.set.paints)));
        self.relayout_where(None);
      }
      Fx::Personal => self.personal_switched(),
      Fx::Look => {
        self.res.apply_look(&self.set);
        self.relayout_where(None);
      }
      Fx::Links => {
        self.res.links = self.set.links;
        self.relayout_where(None);
      }
      Fx::Media => {
        self.sync_media();
        self.relayout_where(None);
      }
      Fx::Streamer => self.streamer_follow(),
      Fx::FeedRoom => self.feed_room_sync(),
      Fx::Holiday => self.warm_variants(),
      Fx::Picker => self.picker_here_follow(),
      Fx::Feed => self.feed_order_follow(),
      Fx::ChatLogs => {
        self.chatlog.set(self.set.chat_logs);
        // where they go is said once, as it starts, and never while streamer mode is up
        if self.set.chat_logs && !self.streamer_hot() {
          self.say(logs_said(crate::store::logs_dir()));
        }
      }
      Fx::Filters => {
        self.push_flags();
        self.refilter_all();
      }
      Fx::Content => {
        crate::heatsync::content::set_shown(crate::model::adult::content(&self.set));
        // the case setting's indexes hold only what was shown: built again for the switches as they are now. a
        // sender's set cut for other switches is asked for again as its lines are drawn (`Senders::lookup`)
        self.res.emotes.drop_fold();
        self.res.personal.drop_fold();
        self.input_dirty = true;
        self.relayout_where(None);
        self.feed_show();
      }
      Fx::Tab(_) => self.fix_active(),
      Fx::Ping => self.ping_preview(),
      Fx::PingFile => self.ping_file_follow(),
      Fx::SentHistory => self.sent_follow(),
      Fx::Font => self.font_follow(true),
      Fx::Theme => self.theme_follow(),
      Fx::Lang => {
        crate::i18n::apply(self.set.language as usize);
        self.res.apply_look(&self.set);
        self.refresh_empties();
        self.relayout_where(None);
      }
    }
    self.input_dirty = true;
    self.bar_dirty = true;
    self.wake();
  }

  // flip a switch and save: the change shows for itself
  pub(super) fn flip(&mut self, d: &'static Def) {
    let Some(on) = d.on(&self.set).map(|v| !v) else { return };
    // an adult switch goes on only after a yes to "are you 18 or older?" on this device (adult.rs)
    if on && d.fx == Fx::Content && !crate::model::adult::confirmed() {
      return self.ask_age(d);
    }
    d.put(&mut self.set, on);
    self.applied(d.fx);
    self.set.save();
  }

  // a Pick row to value `i`: applied and saved when it moves
  pub(super) fn pick_to(&mut self, d: &'static Def, i: usize) {
    if d.at(&self.set) != Some(i) && d.choose(&mut self.set, i) {
      self.applied(d.fx);
      self.set.save();
    }
  }

  // /pingfile <path>: a words row set as typed, case and spaces kept. nothing typed says what it is now; `off`
  // clears it. a value that is too long, or that the row's own check refuses, changes nothing
  pub(super) fn text_to(&mut self, d: &'static Def, arg: &str) {
    let Ctl::Text(w) = d.ctl else { return };
    let cmd = d.cmd.unwrap_or("/set");
    let now = (w.get)(&self.set);
    if arg.is_empty() {
      let shown = if now.is_empty() { d.none_t() } else { (w.show)(now) };
      return self.say(f(
        "settings.screen.words_now",
        &[("label", d.label_t()), ("shown", shown), ("cmd", cmd), ("usage", d.usage_t())],
      ));
    }
    let to = if matches!(arg.to_lowercase().as_str(), "off" | "none") { "" } else { arg };
    if d.fx == Fx::Theme && !self.theme_typed(to) {
      return;
    }
    let mut next = self.set;
    if !(w.put)(&mut next, to) {
      return self.say(f("settings.screen.words_bad", &[("label", d.label_t())]));
    }
    // a font that failed to load at start is still the saved one: typing it again tries again
    if next == self.set && !(d.fx == Fx::Font && self.font_stale()) {
      return self.say(f("settings.screen.words_same", &[("label", d.label_t())]));
    }
    if !to.is_empty()
      && let Err(why) = (w.check)(to)
    {
      return self.say(why);
    }
    self.set = next;
    self.applied(d.fx);
    self.set.save();
    if d.fx == Fx::Theme {
      self.theme_clamped(to);
    }
  }

  // /modbuttons <names>: the toolbar's buttons, replaced as typed; nothing typed says what is picked
  pub(super) fn buttons_to(&mut self, d: &'static Def, arg: &str) {
    use crate::model::modbar;
    let Ctl::Buttons(get, set) = d.ctl else { return };
    let usage = t("settings.screen.modbuttons_usage");
    let cur = get(&self.set);
    if arg.is_empty() {
      let now = if cur == 0 { t("settings.screen.none").to_owned() } else { modbar::labels(cur) };
      return self.say(f("settings.screen.modbuttons_now", &[("now", &now), ("usage", usage)]));
    }
    let (mask, bad) = if matches!(arg, "off" | "none") { (0, 0) } else { modbar::parse(arg) };
    if bad > 0 && mask == 0 {
      return self.say(usage);
    }
    // a choice, even a clear: the starter set is never put back over it
    super::modseed::mod_buttons_decided();
    if mask != cur {
      set(&mut self.set, mask);
      self.set.save();
      self.wake();
    }
    let now = if mask == 0 { t("settings.screen.modbuttons_off").to_owned() } else { modbar::labels(mask) };
    self.say(if bad > 0 {
      f("settings.screen.modbuttons_bad", &[("now", &now), ("bad", &bad.to_string())])
    } else {
      f("settings.screen.modbuttons_set", &[("now", &now)])
    });
  }

  pub(super) fn set_switch(&mut self, d: &'static Def, on: bool) {
    if d.on(&self.set).is_some_and(|v| v != on) {
      self.flip(d);
    }
  }

  // every look and behaviour back to its default (the kept ones are in `Settings::reset`)
  pub(super) fn reset_settings(&mut self) {
    self.adopt(self.set.reset());
    self.say(t("settings.screen.reset_done"));
  }

  // these settings in place of the ones in use, each change applied the way flipping it would
  pub(super) fn adopt(&mut self, new: Settings) {
    let old = self.set;
    self.set = new;
    // an adult switch the new settings turn on with no yes on this device stays off, and it is said
    let held = crate::model::adult::hold(&mut self.set);
    let mut fx = Vec::new();
    for d in DEFS.iter() {
      let moved =
        d.on(&old) != d.on(&self.set) || d.picked(&old) != d.picked(&self.set) || d.texted(&old) != d.texted(&self.set);
      if moved && d.fx != Fx::None && !fx.contains(&d.fx) {
        fx.push(d.fx);
      }
    }
    let (side, counter, zoom) = (self.set.tab_side, self.set.tab_counter, self.set.zoom);
    (self.set.tab_side, self.set.tab_counter, self.set.zoom) = (old.tab_side, old.tab_counter, old.zoom);
    self.side_to(side);
    self.counter_to(counter);
    self.zoom_to(zoom);
    for f in fx {
      self.applied(f);
    }
    self.set.save();
    if held {
      self.say(t(if crate::model::adult::blocked() { crate::model::adult::why() } else { "app.adult.no" }));
    }
  }

  // /reset and the settings row: open the settings and ask first
  pub(super) fn ask_reset(&mut self) {
    if !self.screen_is(Page::Settings) {
      self.open_screen(Page::Settings);
    }
    if let Some(s) = self.screen.as_mut() {
      s.ask_reset = true;
    }
  }

  // ---- opening and closing ----

  pub(super) fn open_screen(&mut self, page: Page) {
    if self.picker.is_some() {
      self.close_picker();
    }
    self.close_prompt();
    self.overlay = None;
    let mut s = Screen::new(page);
    let (lines, _) = s.lines(&self.set);
    s.st.settle(&lines);
    self.screen = Some(s);
    self.screen_changed();
  }

  pub(super) fn close_screen(&mut self) {
    if self.screen.take().is_some() {
      self.ime.clear();
      if let Some(t) = self.tabs.get_mut(self.active) {
        t.view.invalidate();
      }
      self.screen_changed();
    }
  }

  pub(super) fn screen_is(&self, page: Page) -> bool {
    self.screen.as_ref().is_some_and(|s| s.page == page)
  }

  pub(super) fn toggle_screen(&mut self, page: Page) {
    if self.screen_is(page) {
      self.close_screen();
    } else {
      self.open_screen(page);
    }
  }

  pub(super) fn screen_changed(&mut self) {
    self.bar_dirty = true;
    self.input_dirty = true;
    self.wake();
  }

  // ---- keys and the mouse ----

  pub(super) fn screen_key(&mut self, key: Key<&str>, text: Option<&str>) {
    if let Some(s) = self.screen.as_mut() {
      s.st.reveal();
    }
    // the age question takes the next key: y is a yes, anything else is a no
    if let Some(d) = self.screen.as_mut().and_then(|s| s.ask_age.take()) {
      let plain = !self.mods.control_key() && !self.mods.alt_key();
      self.answer_age(d, plain && matches!(key, Key::Character("y")));
      return self.screen_changed();
    }
    // the reset question takes the next key: y does it, anything else keeps
    if let Some(s) = self.screen.as_mut().filter(|s| s.ask_reset) {
      s.ask_reset = false;
      if matches!(key, Key::Character("y")) {
        self.reset_settings();
      }
      return self.screen_changed();
    }
    if let Some(p) = self.screen.as_mut().and_then(|s| s.ask_import.take()) {
      if matches!(key, Key::Character("y")) {
        self.take_import(p);
      }
      return self.screen_changed();
    }
    let page = self.screen.as_ref().map(|s| s.page);
    let spent = match page {
      Some(Page::Blocked) => self.blocked_key(&key, text),
      Some(Page::ModTools) => self.tools_key(&key),
      Some(Page::Pred) => self.pred_key(&key),
      Some(Page::Following) => self.following_key(&key),
      Some(Page::Import) => self.import_key(&key),
      Some(Page::Saved) => self.saved_key(&key),
      Some(Page::Browse) => self.browse_key(&key),
      Some(Page::Omni) => self.omni_key(&key, text),
      Some(Page::Inventory) => self.inv_key(&key, text),
      Some(Page::List) => self.list_key(&key, text),
      _ => false,
    };
    if spent {
      if let Some(s) = self.screen.as_mut() {
        let (lines, _) = s.lines(&self.set);
        s.st.settle(&lines);
      }
      return self.screen_changed();
    }
    let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
    let accepts = self.ime.accepts_key_text();
    let Some(s) = self.screen.as_mut() else { return };
    let (lines, targets) = s.lines(&self.set);
    // y and p on the theme row: yank and put its code, the way the vim keys everywhere else do
    let on_theme = !ctrl && !alt && matches!(targets.get(s.st.at), Some(Target::Def(d)) if d.id == "theme");
    let chord = std::mem::take(&mut s.chord);
    let half = (self.canvas.h / self.res.text.line_px.max(1.0) as i32 / 2).max(1);
    let mut act = Do::Nothing;
    if s.typing {
      match key {
        Key::Named(NamedKey::Escape | NamedKey::Enter) => s.typing = false,
        Key::Named(NamedKey::ArrowDown) => s.st.step(&lines, 1),
        Key::Named(NamedKey::ArrowUp) => s.st.step(&lines, -1),
        _ if super::tabs::edit_line(&mut s.q, &key, ctrl) => s.st.at = 0,
        Key::Character(_) | Key::Named(NamedKey::Space) if !ctrl && !alt => {
          if let Some(t) = text.filter(|_| accepts) {
            s.q.insert(t);
            s.st.at = 0;
          }
        }
        _ => return,
      }
    } else {
      match key {
        Key::Named(NamedKey::Escape) if !s.q.text.is_empty() => {
          s.q.set_text(String::new());
          s.q.home();
          s.st.at = 0;
        }
        Key::Named(NamedKey::Escape) | Key::Character("q") => act = Do::Close,
        Key::Character("j") | Key::Named(NamedKey::ArrowDown) => s.st.step(&lines, 1),
        Key::Character("k") | Key::Named(NamedKey::ArrowUp) => s.st.step(&lines, -1),
        Key::Character("d") if ctrl => s.st.shift(&lines, half),
        Key::Character("u") if ctrl => s.st.shift(&lines, -half),
        Key::Named(NamedKey::PageDown) => s.st.shift(&lines, half * 2),
        Key::Named(NamedKey::PageUp) => s.st.shift(&lines, -half * 2),
        Key::Character("g") if chord => s.st.first(&lines),
        Key::Character("g") => s.chord = true,
        Key::Named(NamedKey::Home) => s.st.first(&lines),
        Key::Character("G") | Key::Named(NamedKey::End) => s.st.last(&lines),
        Key::Character("/")
          if matches!(
            s.page,
            Page::Settings
              | Page::Blocked
              | Page::ModTools
              | Page::Following
              | Page::Import
              | Page::Inventory
              | Page::Fonts
          ) =>
        {
          s.typing = true
        }
        Key::Character("?") if s.page == Page::Settings => act = Do::Keys,
        Key::Character("?") => act = Do::Settings,
        Key::Character("y") if on_theme => act = Do::ThemeCopy,
        Key::Character("p") if on_theme => act = Do::ThemePaste,
        Key::Named(NamedKey::Enter | NamedKey::Space) if !ctrl => act = Do::Toggle,
        Key::Character("l") | Key::Named(NamedKey::ArrowRight) => act = Do::Adjust(true),
        Key::Character("h") | Key::Named(NamedKey::ArrowLeft) => act = Do::Adjust(false),
        _ => return,
      }
    }
    s.st.settle(&lines);
    self.screen_do(act);
    self.screen_changed();
  }

  fn screen_do(&mut self, act: Do) {
    match act {
      Do::Nothing => {}
      Do::Close => self.close_screen(),
      Do::Keys => self.open_screen(Page::Keys),
      Do::Settings => self.open_screen(Page::Settings),
      Do::Toggle => self.screen_pick(None),
      Do::Adjust(up) => self.screen_pick(Some(up)),
      Do::ThemeCopy => self.theme_copy(),
      Do::ThemePaste => self.theme_paste(),
    }
  }

  // the picked row's change: None = the row's own (flip, apply, step up, add a word), Some(up) = h / l
  pub(super) fn screen_pick(&mut self, adjust: Option<bool>) {
    let Some(s) = &self.screen else { return };
    let (_, targets) = s.lines(&self.set);
    match (targets.get(s.st.at).copied(), adjust) {
      (Some(Target::Def(d)), _) => match d.ctl {
        Ctl::Pill(..) => match adjust {
          Some(on) => self.set_switch(d, on),
          None => self.flip(d),
        },
        Ctl::Zoom => {
          let z = self.set.zoom;
          let next = match adjust {
            Some(up) => clamp_zoom(z as i32 + if up { ZOOM_STEP as i32 } else { -(ZOOM_STEP as i32) }),
            None if z >= ZOOM_MAX => 100,
            None => clamp_zoom(z as i32 + ZOOM_STEP as i32),
          };
          self.zoom_to(next);
        }
        Ctl::Side => self.side_to(self.set.tab_side.step(adjust.unwrap_or(true))),
        Ctl::Counter => self.counter_to(self.set.tab_counter.step(adjust.unwrap_or(true))),
        Ctl::Pick(c, get, _) => {
          let (n, at) = (c.names.len(), get(&self.set));
          self.pick_to(d, (at + if adjust.unwrap_or(true) { 1 } else { n - 1 }) % n);
          // custom plays a file of yours: the screen steps aside with `/pingfile ` typed, ready for the path
          if d.fx == Fx::Ping && self.set.ping_sound == crate::model::settings::PingSound::Custom {
            self.close_screen();
            self.type_into_line("/pingfile ");
          }
        }
        // a list: its own screen
        Ctl::Rules if adjust.is_none() => self.list_open(Kind::Rules),
        Ctl::Reasons if adjust.is_none() => self.list_open(Kind::Reasons),
        Ctl::People if adjust.is_none() => self.list_open(Kind::People),
        Ctl::Alerts if adjust.is_none() => self.list_open(Kind::Alerts),
        Ctl::Events if adjust.is_none() => self.list_open(Kind::Follows),
        Ctl::Commands if adjust.is_none() => self.list_open(Kind::Commands),
        Ctl::BlockedEmotes if adjust.is_none() => self.list_open(Kind::Emotes),
        Ctl::SaidName if adjust.is_none() => self.list_open(Kind::Named),
        Ctl::Link(url) if adjust.is_none() => self.open_link(url),
        Ctl::Buttons(..) if adjust.is_none() => self.list_open(Kind::Buttons),
        // the font row picks from the installed families
        Ctl::Text(..) if adjust.is_none() && d.fx == Fx::Font => self.fonts_open(),
        Ctl::Rules
        | Ctl::Reasons
        | Ctl::People
        | Ctl::Alerts
        | Ctl::Events
        | Ctl::Commands
        | Ctl::BlockedEmotes
        | Ctl::SaidName
        | Ctl::Link(..)
        | Ctl::Buttons(..)
        | Ctl::Text(..) => {}
      },
      (Some(Target::Font(i)), None) => self.font_pick(Some(i)),
      (Some(Target::FontOff), None) => self.font_pick(None),
      (Some(Target::Reset), None) => self.ask_reset(),
      (Some(Target::Export), None) => self.export_settings(),
      (Some(Target::Import), None) => self.ask_import(),
      (Some(Target::Account(step)), None) => self.account_step(step),
      (Some(Target::Live(i)), None) => self.following_pick(i),
      (Some(t @ (Target::Item(_) | Target::AddItem)), None) if s.page == Page::List => self.list_pick(t),
      (Some(Target::Imp(step)), None) => self.import_pick(step),
      (Some(Target::Saved(i)), None) => self.saved_pick(i),
      (Some(Target::Browse(i)), None) => self.browse_pick(i),
      (Some(Target::Omni(i)), None) => self.omni_pick(i),
      (Some(t @ (Target::Allow | Target::Retry | Target::Shield | Target::Level(_) | Target::Unban(_))), _)
        if s.page == Page::ModTools =>
      {
        self.tools_pick(t, adjust)
      }
      (Some(t @ (Target::Inv(_) | Target::Retry)), None) if s.page == Page::Inventory => self.inv_pick(t),
      (Some(t @ (Target::Term(_) | Target::Allow | Target::Retry)), None) => self.blocked_pick(t),
      (Some(t @ (Target::Mode(_) | Target::Summary | Target::BlockedTerms | Target::ModTools)), _) => {
        self.status_pick(t, adjust)
      }
      _ => {}
    }
  }

  pub(super) fn screen_hover(&mut self) {
    let (x, y) = self.pointer;
    let Some(s) = &mut self.screen else { return };
    if let Some(i) = s.st.hit(x, y)
      && i != s.st.at
    {
      s.st.point(i);
      self.wake();
    }
  }

  pub(super) fn screen_click(&mut self) {
    let (x, y) = self.pointer;
    let Some(s) = &mut self.screen else { return };
    if let Some(i) = s.st.hit(x, y) {
      s.st.point(i);
      self.screen_pick(None);
    }
    self.screen_changed();
  }

  // 3 lines a notch, the way the chat scrolls; up (px > 0) goes toward the top. it moves the view and leaves the
  // pick where it is: only a key scrolls to the pick
  pub(super) fn screen_wheel(&mut self, px: i32) {
    let Some(s) = &mut self.screen else { return };
    s.st.wheel(px, self.res.text.line_px as i32);
    self.wake();
  }

  pub(super) fn draw_screen(&mut self) -> Option<Rect> {
    self.account_refresh();
    self.following_refresh();
    self.import_refresh();
    self.saved_refresh();
    self.browse_refresh();
    self.summary_refresh();
    self.status_refresh();
    let area = self.chat_area();
    let s = self.screen.as_mut()?;
    s.cols = label_cols(&mut self.res.text, area.w);
    let (lines, targets) = s.lines(&self.set);
    s.st.settle(&lines);
    let tip = match targets.get(s.st.at) {
      _ if s.ask_age.is_some() => t("app.adult.ask"),
      _ if s.ask_reset => t(RESET_ASK),
      _ if s.ask_import.is_some() => s.ask_import.as_ref().map_or("", |p| p.ask.as_str()),
      Some(Target::Export) => t("settings.screen.export_tip"),
      Some(Target::Import) => t("settings.screen.import_tip"),
      // an adult row under an account the site calls under 18 says why it is off, where the switch is
      Some(Target::Def(d)) if d.fx == Fx::Content && crate::model::adult::blocked() => t(crate::model::adult::why()),
      Some(Target::Def(d)) => d.tip_t(),
      Some(Target::Reset) => t(RESET_TIP),
      // a refused privacy flip says so where the switch is, instead of its tip
      Some(Target::Account(super::account::Step::Privacy(_))) if !self.privacy.msg.is_empty() => self.privacy.msg,
      Some(Target::Account(step)) => step.tip(),
      _ if s.page == Page::Following => self.following.tip(match targets.get(s.st.at) {
        Some(Target::Live(i)) => Some(*i),
        _ => None,
      }),
      _ => "",
    };
    let shown = s.marks.iter().filter(|t| matches!(t, Target::Live(_))).count();
    let imp_title = self.import.title();
    let sv_title = self.saved.title();
    let br_title = self.browse.title();
    let fol_title =
      self.following.title(self.me.is_some() || !self.local_follows.is_empty(), !s.q.text.trim().is_empty(), shown);
    let bt_title = s.bt.as_ref().map(|b| b.title(&s.q.text)).unwrap_or_default();
    let mt_title = s.mt.as_ref().map(|m| f("settings.screen.mt_title", &[("chan", &m.chan)])).unwrap_or_default();
    let inv_title = s.inv.as_ref().map(|v| v.title()).unwrap_or_default();
    let ls_title = s.ls.as_ref().map(|l| l.title()).unwrap_or_default();
    let ls_mark = s.ls.as_ref().map(|l| l.prompt()).unwrap_or_default();
    let keys_title = f("settings.screen.keys_title", &[("version", env!("CARGO_PKG_VERSION"))]);
    let (title, search, keys) = match (s.page, s.bt.as_deref()) {
      (Page::Blocked, Some(b)) => (
        bt_title.as_str(),
        Some(if b.adding {
          (b.add.text.as_str(), true, "", "+ ")
        } else {
          (s.q.text.as_str(), s.typing, t("settings.screen.prompt_filter_add"), "/ ")
        }),
        if b.adding {
          t("settings.screen.hint_add_term")
        } else if s.typing {
          t("settings.screen.hint_filter")
        } else if b.confirm.is_some() {
          t("settings.screen.hint_blocked_confirm")
        } else {
          t("settings.screen.hint_blocked")
        },
      ),
      (Page::Settings, _) => (
        t("settings.screen.title_settings"),
        Some((s.q.text.as_str(), s.typing, t("settings.screen.prompt_search"), "/ ")),
        if s.typing { t("settings.screen.hint_settings_typing") } else { t("settings.screen.hint_settings") },
      ),
      (Page::Inventory, _) => match s.inv.as_deref() {
        Some(v) => (
          inv_title.as_str(),
          Some(match v.ask {
            Some(a) => (v.input.text.as_str(), true, "", a.mark()),
            None => (s.q.text.as_str(), s.typing, t("settings.screen.prompt_filter"), "/ "),
          }),
          v.keys(s.typing),
        ),
        None => (t("settings.screen.title_emotes"), None, t("settings.screen.hint_esc_closes")),
      },
      (Page::List, _) => match s.ls.as_deref() {
        Some(l) => (ls_title.as_str(), l.adding.then_some((l.add.text.as_str(), true, "", ls_mark.as_str())), l.keys()),
        None => (t("settings.screen.title_list"), None, t("settings.screen.hint_esc_closes")),
      },
      (Page::Fonts, _) => (
        t("settings.font_family.label"),
        Some((s.q.text.as_str(), s.typing, t("settings.screen.prompt_filter"), "/ ")),
        if s.typing { t("settings.screen.hint_filter") } else { t("settings.screen.hint_account") },
      ),
      (Page::Pred, _) => (s.title.as_str(), None, t("settings.screen.hint_pred")),
      (Page::Account, _) => (t("settings.screen.title_account"), None, t("settings.screen.hint_account")),
      (Page::Following, _) => (
        fol_title.as_str(),
        Some((s.q.text.as_str(), s.typing, t("settings.screen.prompt_filter"), "/ ")),
        if s.typing { t("settings.screen.hint_filter") } else { t("settings.screen.hint_following") },
      ),
      (Page::Import, _) => (
        imp_title.as_str(),
        Some((s.q.text.as_str(), s.typing, t("settings.screen.prompt_filter"), "/ ")),
        if s.typing { t("settings.screen.hint_filter") } else { t("settings.screen.hint_import") },
      ),
      (Page::Saved, _) => (sv_title.as_str(), None, t("settings.screen.hint_saved")),
      (Page::Browse, _) => (br_title.as_str(), None, t("settings.screen.hint_browse")),
      (Page::Omni, _) => {
        (self.omni.title(), Some((s.q.text.as_str(), s.typing, t("app.omni.title"), "/ ")), t("app.omni.hint"))
      }
      (Page::Summary, _) => (s.title.as_str(), None, t("settings.screen.hint_summary")),
      (Page::ModTools, _) => (
        mt_title.as_str(),
        Some((s.q.text.as_str(), s.typing, t("settings.screen.prompt_filter"), "/ ")),
        if s.typing {
          t("settings.screen.hint_filter")
        } else if s.mt.as_ref().is_some_and(|m| m.confirm.is_some()) {
          t("settings.screen.hint_modtools_confirm")
        } else {
          t("settings.screen.hint_modtools")
        },
      ),
      (Page::Status, _) if s.marks.iter().any(|t| matches!(t, Target::BlockedTerms)) => {
        (s.title.as_str(), None, t("settings.screen.hint_status_blocked"))
      }
      (Page::Status, _) => (s.title.as_str(), None, t("settings.screen.hint_status")),
      _ => (keys_title.as_str(), None, t("settings.screen.hint_keys")),
    };
    let tip = match (s.bt.as_deref(), s.mt.as_deref()) {
      (Some(b), _) if s.page == Page::Blocked => b.msg.as_str(),
      (_, Some(m)) if s.page == Page::ModTools => m.msg.as_str(),
      _ if s.page == Page::Keys => keys_tip(self.set.vi),
      _ if s.page == Page::Inventory => s.inv.as_deref().map_or("", |v| v.tip()),
      _ if s.page == Page::Import => self.import.msg.as_str(),
      _ if s.page == Page::Saved => self.saved.tip(),
      _ if s.page == Page::Browse => self.browse.tip(),
      _ if s.page == Page::List => s.ls.as_deref().map_or("", |l| l.tip()),
      _ => tip,
    };
    // the typed text the box shows is one of these lines: the one whose stretch ctrl-a picked is drawn reversed
    let pick = match (s.page, s.bt.as_deref(), s.inv.as_deref(), s.ls.as_deref()) {
      (Page::Blocked, Some(b), ..) if b.adding => b.add.selection(),
      (Page::Inventory, _, Some(v), _) if v.ask.is_some() => v.input.selection(),
      (Page::List, _, _, Some(l)) if l.adding => l.add.selection(),
      _ => s.q.selection(),
    };
    let v = sheet::View {
      title,
      badge: if s.page == Page::Keys { "beta" } else { "" },
      search,
      pick,
      lines: &lines,
      tip,
      keys,
      col: None,
    };
    sheet::draw(&mut self.canvas, &mut self.res.text, area, &v, &mut s.st);
    Some(area)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_setting_has_a_row_under_its_section_heading() {
    let (lines, targets) = settings_lines("", &Settings::default());
    assert_eq!(lines.len(), targets.len());
    let rows = targets.iter().filter(|t| matches!(t, Target::Def(_))).count();
    assert_eq!(rows, DEFS.iter().filter(|d| d.has_row()).count());
    // reset sits last, away from where the cursor starts
    assert!(!matches!(&lines[0], L::Head(h) if h == "reset"));
    assert!(matches!(&lines[lines.len() - 2], L::Head(h) if h == "reset"));
    assert!(matches!(targets.last(), Some(Target::Reset)));
    assert!(lines.iter().any(|l| matches!(l, L::Head(h) if h == "filters · messages")));
    // headings never come twice in a row and never end the list
    assert!(matches!(lines.last(), Some(L::Row { .. })));
    assert!(lines.windows(2).all(|w| !(matches!(w[0], L::Head(_)) && matches!(w[1], L::Head(_)))));
  }

  // settings that went into another row or to a slash command have no row of their own, and the one they joined does
  #[test]
  fn folded_settings_have_no_row_of_their_own() {
    let (_, targets) = settings_lines("", &Settings::default());
    let on_screen = |id: &str| targets.iter().any(|t| matches!(t, Target::Def(d) if d.id == id));
    for gone in ["streamer_sounds", "timestamps", "time_fmt", "timestamp_seconds", "ping_file", "theme_code"] {
      assert!(!on_screen(gone), "{gone}");
    }
    for kept in ["streamer", "clock", "ping_sound", "theme"] {
      assert!(on_screen(kept), "{kept}");
    }
  }

  // the clock row steps off, 24h, 24h+s, 12h, 12h+s and round to off. each step is the three stored keys and the chat
  // look, saved the way the old rows saved them
  #[test]
  fn the_clock_row_steps_the_three_stored_keys() {
    use crate::model::settings::TimeFmt;
    let (net, _asked) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.set = Settings::default();
    app.res.apply_look(&app.set);
    app.open_screen(Page::Settings);
    let at = {
      let (_, targets) = app.screen.as_ref().unwrap().lines(&app.set);
      targets.iter().position(|t| matches!(t, Target::Def(d) if d.id == "clock")).unwrap()
    };
    app.screen.as_mut().unwrap().st.at = at;
    // (timestamps, 12h, seconds) after each l; the last is off again, with the format and seconds kept
    let steps =
      [(true, false, false), (true, false, true), (true, true, false), (true, true, true), (false, true, true)];
    for (ts, twelve, secs) in steps {
      app.screen_pick(Some(true));
      let s = app.set;
      assert_eq!((s.timestamps, s.time_fmt == TimeFmt::H12, s.timestamp_seconds), (ts, twelve, secs));
      let look = app.res.look;
      assert_eq!((look.timestamps, look.twelve, look.seconds), (ts, twelve, secs), "the chat look follows");
      assert_eq!(Settings::parse(&s.render()), s, "saved as the old keys, read back whole");
    }
    // h steps back round the other way (off to the last), and the slash words land on the same keys
    app.screen_pick(Some(false));
    assert_eq!(app.set.clock(), 4);
    app.set_cmd("clock", "24h+s");
    assert_eq!((app.set.clock(), app.res.look.seconds, app.res.look.twelve), (2, true, false));
    app.local(crate::model::settings::Local::Toggle("timestamps"));
    assert_eq!(app.set.clock(), 0);
  }

  // the mention sound is one row: the pick shows by name, there is no row for the file, and picking custom (enter or
  // l / h) steps the screen aside with `/pingfile ` typed, ready for the path. any other value leaves the screen up
  #[test]
  fn picking_custom_in_the_mention_sound_row_opens_the_file_pick() {
    use crate::model::settings::PingSound;
    let value = |q: &str, set: &Settings| {
      let (lines, _) = settings_lines(q, set);
      lines.iter().find_map(|l| if let L::Row { b, .. } = l { Some(b.clone()) } else { None }).unwrap()
    };
    let mut set = Settings::default();
    assert_eq!(value("ping_sound", &set), "ping");
    set.ping_sound = PingSound::Custom;
    assert_eq!(value("ping_sound", &set), "custom");
    let (lines, targets) = settings_lines("", &Settings::default());
    assert!(!targets.iter().any(|t| matches!(t, Target::Def(d) if d.id == "ping_file")), "no row for the file");
    assert!(!lines.iter().any(|l| matches!(l, L::Tint { .. })), "no dim row waiting on custom either");
    let (net, _asked) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.set = Settings::default();
    app.open_screen(Page::Settings);
    let at = {
      let (_, targets) = app.screen.as_ref().unwrap().lines(&app.set);
      targets.iter().position(|t| matches!(t, Target::Def(d) if d.id == "ping_sound")).unwrap()
    };
    app.screen.as_mut().unwrap().st.at = at;
    // ping -> blip: a plain pick, the screen stays
    app.screen_pick(Some(true));
    assert!(app.screen.is_some() && app.set.ping_sound == PingSound::Blip && app.line.text.is_empty());
    // h back to ping, then h again wraps to custom
    app.screen_pick(Some(false));
    assert_eq!(app.set.ping_sound, PingSound::Ping);
    assert!(app.screen.is_some(), "ping is a plain pick too");
    app.screen_pick(Some(false));
    assert_eq!(app.set.ping_sound, PingSound::Custom);
    assert!(app.screen.is_none(), "the screen steps aside");
    assert_eq!(app.line.text, "/pingfile ");
    // the same on enter, from chime
    app.line.load(String::new());
    app.set.ping_sound = PingSound::Chime;
    app.open_screen(Page::Settings);
    app.screen.as_mut().unwrap().st.at = at;
    app.screen_pick(None);
    assert!(app.screen.is_none() && app.line.text == "/pingfile ");
  }

  // every row whose enter opens a list of its own says so on the row, and no other row does
  #[test]
  fn list_rows_wear_an_enter_marker() {
    let (lines, targets) = settings_lines("", &Settings::default());
    let mut lists = 0;
    for (l, t) in lines.iter().zip(&targets) {
      let (Target::Def(d), L::Row { b, .. } | L::Tint { b, .. }) = (t, l) else { continue };
      let opens = matches!(
        d.ctl,
        Ctl::Rules
          | Ctl::Reasons
          | Ctl::People
          | Ctl::Alerts
          | Ctl::Events
          | Ctl::Commands
          | Ctl::BlockedEmotes
          | Ctl::SaidName
          | Ctl::Buttons(..)
          | Ctl::Link(..)
      ) || d.fx == Fx::Font;
      assert_eq!(b.ends_with(OPENS), opens, "{}: {b:?}", d.id);
      lists += usize::from(opens);
    }
    assert_eq!(lists, 13, "the nine lists, the font picker, the paint builder's page and the two account doors");
  }

  #[test]
  fn search_keeps_matching_rows_and_their_headings_only() {
    let (lines, targets) = settings_lines("hide", &Settings::default());
    let ids: Vec<&str> =
      targets.iter().filter_map(|t| if let Target::Def(d) = t { Some(d.id) } else { None }).collect();
    assert!(ids.contains(&"hide_bots") && ids.contains(&"filter_rules") && !ids.contains(&"vi"));
    assert!(matches!(&lines[0], L::Head(_)));
    let (none, _) = settings_lines("zzzz", &Settings::default());
    assert!(none.is_empty());
    // the reset row answers to its own words
    let (p, t) = settings_lines("reset defaults", &Settings::default());
    assert!(t.iter().any(|t| matches!(t, Target::Reset)) && p.len() == 2);
  }

  // the old "normal" preset left these changed while still reading as active; the reset asks first, then
  // puts back all of them, and leaves the bar's tabs and the saved lists alone
  #[test]
  fn reset_asks_first_then_restores_the_defaults_and_keeps_the_lists() {
    let (net, _asked) = crate::net::Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    crate::model::filter::edit(|f| _ = f.block("troll"));
    app.set = Settings::default();
    app.set.zebra = true;
    app.set.platform_tags = false;
    app.set.hs_paints = false;
    app.set.dim_timeouts = false;
    app.set.tab_feed = false;
    app.open_screen(Page::Settings);
    app.ask_reset();
    assert!(app.screen.as_ref().unwrap().ask_reset);
    // anything but y keeps what you have
    app.screen_key(Key::Character("n"), None);
    assert!(!app.screen.as_ref().unwrap().ask_reset && app.set.zebra);
    app.ask_reset();
    app.screen_key(Key::Character("y"), None);
    assert!(!app.set.zebra && app.set.platform_tags && app.set.hs_paints && app.set.dim_timeouts);
    assert!(!app.set.tab_feed, "the tabs on the bar stay as they were");
    assert!(crate::model::filter::with(|f| f.blocked("troll")));
  }

  #[test]
  fn the_key_map_lists_every_group() {
    let (lines, targets) = keys_lines(false, 80);
    assert_eq!(lines.iter().filter(|l| matches!(l, L::Head(_))).count(), KEYS.len());
    assert!(targets.iter().all(|t| matches!(t, Target::None)));
  }

  #[test]
  fn a_narrow_key_map_wraps_what_the_keys_do_and_loses_none_of_it() {
    let words = |lines: &[L]| -> Vec<String> {
      lines
        .iter()
        .flat_map(|l| match l {
          L::Row { a, b, .. } | L::Tint { a, b, .. } => {
            format!("{a} {b}").split_whitespace().map(str::to_owned).collect()
          }
          L::Head(_) => Vec::new(),
        })
        .collect()
    };
    let (wide, _) = keys_lines(true, 200);
    for cols in [40, 46, 60, 100] {
      let (lines, targets) = keys_lines(true, cols);
      assert_eq!(lines.len(), targets.len());
      for l in &lines {
        if let L::Row { a, b, .. } | L::Tint { a, b, .. } = l {
          let w = a.chars().count() + if b.is_empty() { 0 } else { 2 + b.chars().count() };
          assert!(w <= cols, "{cols} columns: {a:?} {b:?}");
        }
      }
      assert_eq!(words(&lines), words(&wide), "{cols} columns: every word is still there, in order");
    }
    assert_eq!(wrap("a bb ccc dddd", 6), ["a bb", "ccc", "dddd"]);
    assert_eq!(wrap("toolongaword x", 4), ["toolongaword", "x"]);
  }

  // the screen's own measure: no row of the key map is cut with a … at the default window or a narrower one
  #[test]
  fn no_key_map_row_is_clipped_at_the_default_width() {
    for scale in [1.0] {
      let mut text = crate::ui::text::Text::new(scale);
      for w in [360, 420] {
        let cols = label_cols(&mut text, w);
        let em = text.layout("0", &[], &[], f32::MAX).full_width().ceil() as i32;
        let room = w - 12 - 2 * em;
        for l in keys_lines(true, cols).0 {
          if let L::Row { a, b, .. } | L::Tint { a, b, .. } = l {
            let (a, b) = (a.as_str(), b.as_str());
            // the sheet draws the value apart from the label, so a row with a value must fit label + value
            let whole = if b.is_empty() { a.to_owned() } else { format!("{a}  {b}") };
            assert_eq!(text.elide(&whole, room), whole, "{w}px at {scale}x clips {whole:?}");
          }
        }
      }
    }
  }
}
