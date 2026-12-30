// the one floating menu for choices that are not about an emote or a tab: the login chooser (ctrl-l)
// and, further on, the actions on a chat line. keyboard j/k/enter/esc and the mouse both drive it
use crate::i18n::{f, t};
use winit::keyboard::{Key, NamedKey};

use super::App;
use super::engage::{PostCtx, engage_rows, own_rows};
use super::overlay::Overlay;
use crate::cosmetics::id::PaintId;
use crate::model::cardlinks::Link;
use crate::model::filter::{self, DEFAULT_MUTE_MS};
use crate::model::links;
use crate::model::message::Platform;
use crate::model::modcmd::{DURATIONS, Verb};
use crate::model::report::Reason;
use crate::model::tabs::Kind;
use crate::net::Cmd;
use crate::net::auth::{Me, Provider};
use crate::ui::canvas::Rect;
use crate::ui::menu::Menu;
use crate::util::time::now_ms;

// the addresses of one line a menu lists (an open row and a copy row each)
const MAX_LINK_ROWS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
  Login(Provider),
  // attach another platform to the account we're signed in as
  Link(Provider),
  // ask youtube for the extra permission to post chat as the user (opt-in, never at sign-in)
  AllowYoutubePosting,
  // ask twitch for the automod permission (the hold queue in rooms you moderate)
  AllowAutomod,
  Logout,
  // sign in with a platform only to send there (no heatsync account), and end that
  Device(Provider),
  DeviceOut(Platform),
  // pin this line for everyone / clear the room's pin (a line that is the pin), and "yes" to the
  // pin bar's "unpin for everyone?"
  Pin,
  Unpin,
  UnpinYes,
  // "yes" to /nuke's "nuke n messages…?"
  NukeYes,
  // the sign-in question about this device's saved emotes: bring them to the account, or keep them here
  YoursBring,
  YoursKeep,
  // allow (true) / deny the selected automod hold
  Held(bool),
  // the room's twitch blocked terms (mods)
  BlockedTerms,
  // follow (true) / unfollow them on heatsync
  Follow(bool),
  // stop this channel's went-live / game / offline lines (the server holds the list)
  HideEvents,
  // /warn typed for them (the reason goes after), and a twitch shoutout
  Warn,
  Shoutout,
  // the broadcaster's vip (true = give, false = take) and moderator grants
  Vip(bool),
  Mod(bool),
  // a mod action on the person the menu was opened for
  Do(Verb),
  // the answers to "ban bob?"
  Yes,
  // the ban with the nth of the ban reasons (the ext's reason chips)
  Why(u8),
  No,
  Reply,
  // the message box's right-click menu, and a drag-picked stretch of chat copied
  BoxCut,
  BoxCopy,
  BoxPaste,
  BoxSelectAll,
  PickCopy,
  CopyName,
  CopyMessage,
  // the whole reply chain, oldest first
  CopyThread,
  CopyLink,
  // the nth address in the selected line: open it, or copy it
  OpenUrl(u8),
  CopyUrl(u8),
  // the message's words into the box
  Quote,
  // true = hide them in this tab, false = bring them back
  HideInTab(bool),
  // type /note for them, to edit
  Note,
  // flip hiding their heatsync paint
  Paint,
  // twitch's viewer card popout: report, gift a sub
  Viewer,
  // this tab shows only their lines
  FilterTo,
  // their archived lines, over this tab
  Logs,
  // the card's clip row: make a twitch clip of the live channel, then open its edit page
  Clip,
  // the person's card, and the things a card (or a line menu) does to them
  Card,
  // a page of theirs in the browser (the card's rows: heatsync profile, chatter page, a platform's page)
  Open(Link),
  Mention,
  Whisper,
  // a heatsync dm to them, begun in the box (a kick or youtube chatter is looked up first)
  Dm,
  Mute,
  Unmute,
  // no pings from them / pings allowed again
  NoPings,
  AllowPings,
  Block,
  Unblock,
  // feed posts: your vote, your bookmark, your own post's edit and delete (asked first), and a chat
  // line quoted into a new post
  Upvote,
  Bookmark,
  Edit,
  Delete,
  DeletePost,
  // someone else's post: open the reasons, and one of them picked
  Report,
  ReportWhy(Reason),
  OpToFeed,
  // the whispers line menu's "delete dm": asks first
  DmAsk,
  // "yes" to the whispers tab's "delete dm?": one of your own heatsync dms, gone for both of you
  DeleteDm,
}

// the person a line menu acts on, from the line it was opened on
#[derive(Clone, Debug)]
pub struct Subject {
  pub platform: Platform,
  // twitch login / kick slug of the room
  pub chan: Box<str>,
  pub login: Box<str>,
  pub nick: Box<str>,
  pub user_id: Box<str>,
  pub msg_id: Box<str>,
  pub color: u32,
  // one of our own accounts: no mod rows
  pub own: bool,
  // the paint their name wears (may be hidden): what the hide / show paint row flips
  pub paint: Option<PaintId>,
}

// a mod action waiting for "yes"
pub struct Todo {
  pub verb: Verb,
  pub who: Vec<Subject>,
  pub reason: Option<String>,
  // the ban reasons on offer, in row order
  pub reasons: Vec<String>,
}

pub struct Pop {
  pub(super) menu: Menu<Act>,
  pub(super) subject: Option<Subject>,
  todo: Option<Todo>,
}

impl Pop {
  pub fn confirm(head: String, at: (i32, i32), todo: Todo) -> Self {
    Self::confirm_as(head, at, (Act::Yes, t("app.pop.yes_ban").to_owned()), todo)
  }

  // the same question with its own "yes" row
  pub fn confirm_as(head: String, at: (i32, i32), yes: (Act, String), todo: Todo) -> Self {
    let mut rows = vec![yes];
    // the first nine answer to their digit
    for (i, r) in todo.reasons.iter().enumerate() {
      let r = match r.char_indices().nth(REASON_SHOWN) {
        Some((cut, _)) => format!("{}\u{2026}", &r[..cut]),
        None => r.clone(),
      };
      rows.push((Act::Why(i as u8), if i < 9 { format!("{} {r}", i + 1) } else { r }));
    }
    rows.push((Act::No, t("app.cancel").to_owned()));
    Pop { menu: Menu::new(rows, at).titled(head), subject: None, todo: Some(todo) }
  }

  // rows with no title: the message box's menu
  pub fn plain(rows: Vec<(Act, String)>, at: (i32, i32)) -> Self {
    Pop { menu: Menu::new(rows, at), subject: None, todo: None }
  }

  // a question with its own rows (delete post?)
  pub fn ask(head: String, at: (i32, i32), rows: Vec<(Act, String)>) -> Self {
    Pop { menu: Menu::new(rows, at).titled(head), subject: None, todo: None }
  }

  // a menu of a chat line: its rows wear their action's colour (menuink.rs)
  pub fn inked(mut self) -> Self {
    self.menu = self.menu.inked(super::menuink::ink);
    self
  }
}

// how much of a long ban reason its row shows
const REASON_SHOWN: usize = 60;

// "logged in as alice (kick)"
fn account_head(me: &Me) -> String {
  if me.platform.is_empty() {
    f("app.logged_in_as", &[("name", &me.username)])
  } else {
    f("app.logged_in_as_on", &[("name", &me.username), ("platform", &me.platform)])
  }
}

// the signed-in menu: a link row for each platform not linked yet, the youtube posting opt-in once
// youtube is linked, the automod permission while you moderate a room without it, then log out
fn account_rows(me: &Me, mods: bool) -> Vec<(Act, String)> {
  let linked = [
    (Provider::Twitch, me.twitch.is_some()),
    (Provider::Kick, me.kick.is_some()),
    (Provider::Youtube, me.youtube.is_some()),
  ];
  let mut rows: Vec<(Act, String)> = linked
    .into_iter()
    .filter(|(_, on)| !on)
    .map(|(p, _)| (Act::Link(p), f("app.pop.link", &[("platform", p.name())])))
    .collect();
  if me.youtube.is_some() {
    rows.push((Act::AllowYoutubePosting, t("app.pop.allow_youtube").to_owned()));
  }
  if mods && me.twitch.is_some() && !me.has_pack("automod") {
    rows.push((Act::AllowAutomod, t("app.pop.allow_automod").to_owned()));
  }
  rows.push((Act::Logout, t("app.account.logout").to_owned()));
  rows
}

// what the line menu's rows depend on, so the order and the gates are one tested function
pub struct Who {
  pub platform: Platform,
  pub own: bool,
  // the room is known
  pub chan: bool,
  pub nick: String,
  pub noted: bool,
}

pub struct Ctx {
  // None: the line has no person we can act on
  pub who: Option<Who>,
  pub can_reply: bool,
  // a channel tab (not mentions)
  pub chat_tab: bool,
  // their paint: None = none, Some(hidden)
  pub paint: Option<bool>,
  // the line is a feed post and you are signed in: its rows
  pub post: Option<PostCtx>,
  // a chat line you could post to the feed
  pub op: bool,
  // the line has a public heatsync log permalink
  pub link: bool,
  // we may pin in this line's room: Some(true) = the line IS the pin (offer unpin)
  pub pin: Option<bool>,
  // the line is in a reply chain of 2+ lines
  pub thread: bool,
}

type Rows = Vec<(Act, String)>;

// where a row sits in the line menu: the one order every heatsync app keeps (the site's docs/MENUS.md): the
// room (mod rows, pin), talk, copies, the person, then card / logs / filter / note. a feed post's rows and
// anything else with no place here follow, in the order they were built. this menu draws no separators, so
// the groups are told apart by their words alone
fn place(a: Act) -> u16 {
  use Act::*;
  match a {
    Held(true) => 0,
    Held(false) => 1,
    Do(Verb::Delete) => 2,
    Do(Verb::Timeout(_)) => 3,
    Do(Verb::Purge) => 4,
    Do(Verb::Ban) => 5,
    Do(Verb::Unban) => 6,
    Warn => 7,
    Shoutout => 8,
    BlockedTerms => 9,
    Vip(true) => 13,
    Vip(false) => 14,
    Mod(true) => 15,
    Mod(false) => 16,
    Pin => 17,
    Unpin => 18,
    Reply => 100,
    Mention => 101,
    Whisper => 102,
    Dm => 103,
    CopyName => 200,
    CopyMessage => 201,
    CopyLink => 202,
    OpenUrl(_) | CopyUrl(_) => 203,
    CopyThread => 204,
    Quote => 205,
    OpToFeed => 206,
    Follow(_) => 300,
    Block | Unblock => 301,
    Mute | Unmute => 302,
    NoPings | AllowPings => 303,
    HideInTab(_) => 304,
    Paint => 305,
    Card => 400,
    Logs => 401,
    FilterTo => 402,
    Viewer => 403,
    Note => 404,
    _ => 900,
  }
}

// the rows of a line menu in the shared order (a stable sort: within a place the build order stays)
pub fn shared_order(mut rows: Rows) -> Rows {
  rows.sort_by_key(|r| place(r.0));
  rows
}

// `mods` are the moderator rows for a room you mod, `person` the rest of the person's rows
pub fn line_rows(c: &Ctx, mods: Vec<(Act, String)>, person: Vec<(Act, String)>) -> Vec<(Act, String)> {
  shared_order(rows_built(c, mods, person))
}

fn rows_built(c: &Ctx, mods: Vec<(Act, String)>, person: Vec<(Act, String)>) -> Vec<(Act, String)> {
  let mut rows: Vec<(Act, String)> = mods;
  if c.who.is_some() {
    rows.push((Act::Card, t("app.pop.user_card").into()));
  }
  if c.can_reply {
    rows.push((Act::Reply, t("app.pop.reply").into()));
  }
  if c.op {
    rows.push((Act::OpToFeed, t("app.pop.op_to_feed").into()));
  }
  rows.push((Act::CopyName, t("app.pop.copy_name").into()));
  rows.push((Act::CopyMessage, t("app.pop.copy_message").into()));
  if c.thread {
    rows.push((Act::CopyThread, t("app.pop.copy_thread").into()));
  }
  if c.link {
    rows.push((Act::CopyLink, t("app.pop.copy_link").into()));
  }
  rows.push((Act::Quote, t("app.pop.quote").into()));
  rows.extend(person);
  match c.pin {
    Some(false) => rows.push((Act::Pin, t("app.pop.pin").into())),
    Some(true) => rows.push((Act::Unpin, t("app.pop.unpin").into())),
    None => {}
  }
  let post = |rows: &mut Vec<(Act, String)>, f: fn(&PostCtx) -> Vec<(Act, String)>| {
    rows.extend(c.post.iter().flat_map(f));
  };
  let Some(w) = &c.who else {
    post(&mut rows, engage_rows);
    post(&mut rows, own_rows);
    return rows;
  };
  rows.push((Act::Note, if w.noted { t("app.pop.edit_note") } else { t("app.pop.add_note") }.into()));
  post(&mut rows, engage_rows);
  if let Some(hidden) = c.paint {
    let key = if hidden { "app.pop.show_paint" } else { "app.pop.hide_paint" };
    rows.push((Act::Paint, f(key, &[("nick", &w.nick)])));
  }
  if w.platform == Platform::Twitch && w.chan && !w.own {
    rows.push((Act::Viewer, t("app.pop.viewer").into()));
  }
  if c.chat_tab {
    rows.push((Act::FilterTo, f("app.pop.filter_to", &[("nick", &w.nick)])));
  }
  rows.push((Act::Logs, t("app.pop.chat_logs").into()));
  post(&mut rows, own_rows);
  rows
}

// the person is the room's own broadcaster (twitch: their login is the room; kick: their name folds to the slug)
pub(super) fn room_owner(w: &Subject) -> bool {
  match w.platform {
    Platform::Twitch => w.login.eq_ignore_ascii_case(&w.chan),
    Platform::Kick => crate::model::modrole::kick_slug(&w.login) == *w.chan,
    Platform::Youtube => false,
  }
}

// the twitch viewer card popout for a person in a room (ext: report, gift sub)
pub fn viewer_url(chan: &str, login: &str) -> String {
  let seg = |s: &str| crate::util::path_seg(&s.to_ascii_lowercase());
  format!("https://www.twitch.tv/popout/{}/viewercard/{}", seg(chan), seg(login))
}

impl App {
  // ctrl-l: logged in opens the account menu (who, link more, log out); logged out asks which platform
  pub(super) fn login(&mut self) {
    let b = self.body();
    let at = (b.x + b.w / 2 - 80, b.y);
    let menu = match &self.me {
      Some(me) => Menu::new(account_rows(me, !self.mod_in.is_empty()), at).titled(account_head(me)),
      None => Menu::new(self.login_menu(), at).titled(t("app.pop.log_in_with")).noted(t("app.pop.log_in_gives")),
    };
    self.overlay = Some(Overlay::Pop(Pop { menu, subject: None, todo: None }));
    self.pop_changed();
  }

  pub(super) fn pop_changed(&mut self) {
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    self.bar_dirty = true;
    self.wake();
  }

  fn pop_pick(&mut self) {
    let Some(p) = self.take_pop() else { return };
    self.pop_changed();
    if let Some(act) = p.menu.chosen() {
      self.act(act, p.subject, p.todo);
    }
  }

  // what a chosen menu row does; shared by the line menu, the card and the login chooser
  pub(super) fn act(&mut self, act: Act, who: Option<Subject>, todo: Option<Todo>) {
    match (act, who, todo) {
      (Act::Login(provider), ..) => {
        self.say(f("app.pop.finish_login", &[("platform", provider.name())]));
        self.net.send(Cmd::Login(provider));
      }
      (Act::Link(provider), ..) => {
        self.say(f("app.pop.finish_link", &[("platform", provider.name())]));
        self.net.send(Cmd::Link(provider));
      }
      (Act::AllowYoutubePosting, ..) => {
        self.say(f("app.pop.youtube_needs", &[("allow", super::feed::allow_it())]));
        self.net.send(Cmd::AllowYoutubePosting);
      }
      (Act::AllowAutomod, ..) => {
        self.say(super::feed::needs_twitch("automod holds"));
        self.net.send(Cmd::Relink("automod"));
      }
      (Act::BlockedTerms, Some(who), _) => self.blocked_open(who.chan),
      (Act::Follow(want), Some(who), _) => self.follow(who.platform, who.login, &who.user_id, want),
      (Act::HideEvents, ..) => self.fe_hide_selected(),
      (Act::Warn, Some(who), _) => self.type_into_line(&format!("/warn {} ", who.login)),
      (Act::Shoutout, Some(who), _) => self.suite_run(who.chan, crate::model::modsuite::Cmd::Shoutout(who.login)),
      (Act::Vip(add), Some(who), _) => self.chan_tools_run(who.chan, crate::model::chantools::Cmd::Vip(who.login, add)),
      (Act::Mod(add), Some(who), _) => self.chan_tools_run(who.chan, crate::model::chantools::Cmd::Mod(who.login, add)),
      (Act::Held(allow), ..) => {
        if let Some(id) = self.held_selected() {
          self.held_act(&id, allow);
        }
      }
      (Act::Logout, ..) => self.net.send(Cmd::Logout),
      (Act::YoursBring, ..) => self.yours_bring(),
      (Act::YoursKeep, ..) => self.yours_keep(),
      (Act::Device(provider), ..) => self.net.send(Cmd::DeviceLogin(provider, false)),
      (Act::DeviceOut(p), ..) => self.net.send(Cmd::DeviceLogout(p)),
      (Act::Pin, ..) => self.pin_selected(true),
      (Act::Unpin, ..) => self.pin_selected(false),
      (Act::UnpinYes, ..) => self.pin_clear_go(),
      (Act::Do(verb), Some(who), _) => self.mod_run(verb, vec![who], None),
      (Act::Yes, _, Some(t)) => self.mod_send(t.verb, t.who, t.reason),
      (Act::NukeYes, _, Some(t)) => self.nuke_go(t.who, t.reason.unwrap_or_default()),
      (Act::Why(i), _, Some(t)) => {
        let reason = t.reasons.get(usize::from(i)).cloned().or(t.reason);
        self.mod_send(t.verb, t.who, reason)
      }
      (Act::No, ..) => self.say(t("app.pop.cancelled")),
      (Act::Reply, ..) if self.feedish() && self.selected_row_post_id().is_some() => self.feed_reply(),
      (Act::Reply, ..) => self.reply_selected(),
      (Act::Upvote, ..) => self.feed_vote(),
      (Act::Bookmark, ..) => self.feed_bookmark(),
      (Act::Edit, ..) => self.edit_begin(),
      (Act::Delete, ..) => self.delete_ask(),
      (Act::DeletePost, ..) => self.delete_go(),
      (Act::Report, ..) => self.report_ask(),
      (Act::ReportWhy(reason), ..) => self.report_go(reason),
      (Act::DmAsk, ..) => self.dm_delete_ask(),
      (Act::DeleteDm, ..) => self.dm_delete_go(),
      (Act::OpToFeed, ..) => self.op_to_feed(),
      (Act::BoxCut | Act::BoxCopy | Act::BoxPaste | Act::BoxSelectAll | Act::PickCopy, ..) => self.input_act(act),
      (Act::CopyName, ..) => self.copy_name(),
      (Act::CopyMessage, ..) => self.copy_selected(),
      (Act::CopyThread, ..) => self.copy_thread(),
      (Act::CopyLink, ..) => self.copy_link_selected(),
      (Act::OpenUrl(n), ..) => self.open_nth_link(n),
      (Act::CopyUrl(n), ..) => self.copy_nth_link(n),
      (Act::Quote, ..) => self.quote_selected(),
      (Act::HideInTab(hide), Some(who), _) => {
        self.filter_cmd(crate::model::filtercmd::Cmd::Hide(who.login.to_string(), hide))
      }
      (Act::Note, Some(who), _) => self.note_to_line(who.platform, &who.login),
      (Act::Paint, Some(who), _) => self.paint_toggle(&who),
      (Act::Viewer, Some(who), _) => self.viewer_card(&who),
      (Act::FilterTo, Some(who), _) => self.find_for(&who.login),
      (Act::Logs, Some(who), _) => self.logs_open(&who),
      (Act::Card, Some(who), _) => self.open_card(who),
      (Act::Open(link), Some(who), _) => self.open_page(link, &who),
      (Act::Mention, Some(who), _) => self.type_into_line(&format!("@{} ", who.nick)),
      (Act::Whisper, Some(who), _) if who.platform == Platform::Twitch => {
        self.type_into_line(&format!("/w {} ", who.login))
      }
      (Act::Whisper | Act::Dm, Some(who), _) => self.reach(act, who),
      (Act::Mute, Some(who), _) => {
        self.mute(&filter::ukey(Some(who.platform), &who.login), Some(now_ms() + DEFAULT_MUTE_MS))
      }
      (Act::Unmute, Some(who), _) => self.unmute(&filter::ukey(Some(who.platform), &who.login)),
      (Act::NoPings, Some(who), _) => self.no_pings(&filter::ukey(Some(who.platform), &who.login), true),
      (Act::AllowPings, Some(who), _) => self.no_pings(&filter::ukey(Some(who.platform), &who.login), false),
      (Act::Block, Some(who), _) => self.block(&filter::ukey(Some(who.platform), &who.login)),
      (Act::Unblock, Some(who), _) => self.unblock(&filter::ukey(Some(who.platform), &who.login)),
      _ => {}
    }
  }

  // hide or show their heatsync paint everywhere: the name wears its plain color while hidden
  fn paint_toggle(&mut self, who: &Subject) {
    let Some(id) = &who.paint else { return };
    let cos = &mut self.res.cosmetics;
    let was = cos.hidden.has(id);
    if cos.hidden.toggle(id) == was {
      return self.say(t("app.pop.too_many_paints"));
    }
    cos.hidden.save();
    self.paints_edited();
    self.relayout_where(None);
    self.say(if was {
      format!("{}\u{2019}s paint is back", who.nick)
    } else {
      format!("{}\u{2019}s paint hidden", who.nick)
    });
  }

  // twitch's viewer card (report, gift a sub) in the browser, where twitch's own login lives
  fn viewer_card(&mut self, who: &Subject) {
    let url = viewer_url(&who.chan, &who.login);
    if let Err(e) = crate::util::open::open_url(&url) {
      self.say(f("app.pop.cant_open_browser", &[("why", &e.to_string())]));
    }
  }

  // start (or add to) the message with some text and put the cursor in the box
  pub(super) fn type_into_line(&mut self, text: &str) {
    self.line.enter(text);
    self.complete = None;
    self.enter_insert();
    self.input_dirty = true;
    self.wake();
  }

  // the rows for a person: the filters first, then what a moderator can do. shared by the line menu and the card
  pub(super) fn person_rows(&self, w: &Subject) -> Vec<(Act, String)> {
    let (mods, mut rows) = self.person_split(w);
    rows.extend(mods);
    rows
  }

  // the same rows in two lists: what a moderator can do (and the broadcaster's grants), and the rest
  pub(super) fn person_split(&self, w: &Subject) -> (Rows, Rows) {
    let mut rows: Vec<(Act, String)> = Vec::new();
    let mut mods: Vec<(Act, String)> = Vec::new();
    if w.own {
      return (mods, rows);
    }
    rows.push((Act::Mention, t("app.pop.mention").into()));
    // whispers and dms are account things; a kick or youtube chatter is reached through the account behind them
    // a twitch whisper also goes with this machine's twitch sign-in alone (no heatsync login)
    if self.me.is_some() || (w.platform == Platform::Twitch && self.can_whisper()) {
      rows.push((Act::Whisper, t("app.pop.whisper").into()));
    }
    if self.me.is_some() {
      rows.push((Act::Dm, t("app.pop.dm").into()));
    }
    let key = filter::ukey(Some(w.platform), &w.login);
    let (muted, blocked, quiet) =
      filter::with(|f| (f.muted(&key, now_ms()), f.blocked(&key), f.no_pings().has(w.platform, &w.login)));
    rows.push(if muted { (Act::Unmute, t("app.pop.unmute").into()) } else { (Act::Mute, t("app.pop.mute").into()) });
    let who = [("user", &*w.nick)];
    rows.push(if quiet {
      (Act::AllowPings, f("app.pop.allow_pings", &who))
    } else {
      (Act::NoPings, f("app.pop.no_pings", &who))
    });
    rows.push(if blocked {
      (Act::Unblock, t("app.emote.unblock").into())
    } else {
      (Act::Block, t("app.emote.block").into())
    });
    if self.kind() == Kind::Chat {
      let hidden = self.tabs.get(self.active).is_some_and(|t| t.view.hidden_user(&w.login));
      rows.push(if hidden {
        (Act::HideInTab(false), t("app.pop.unhide_in_tab").into())
      } else {
        (Act::HideInTab(true), t("app.pop.hide_in_tab").into())
      });
    }
    if self.can_mod(w.platform, &w.chan) {
      // the room's own broadcaster is nobody's to act on: twitch refuses a delete, timeout or ban of the
      // streamer, kick a timeout or ban (a kick delete is left, nothing says it fails)
      let owner = room_owner(w);
      let twitch_streamer = owner && w.platform == Platform::Twitch;
      if !w.msg_id.is_empty() && !twitch_streamer {
        mods.push((Act::Do(Verb::Delete), t("app.pop.delete_message").into()));
      }
      if !owner {
        for (label, secs) in DURATIONS {
          mods.push((Act::Do(Verb::Timeout(secs)), f("app.pop.timeout", &[("duration", label)])));
        }
        // kick's shortest timeout is a minute, so a purge there would only be a timeout
        if w.platform == Platform::Twitch {
          mods.push((Act::Do(Verb::Purge), t("app.pop.purge").into()));
        }
        mods.push((Act::Do(Verb::Ban), t("app.pop.ban").into()));
        mods.push((Act::Do(Verb::Unban), t("app.pop.unban").into()));
        if w.platform == Platform::Twitch {
          mods.push((Act::Warn, t("app.pop.warn").into()));
          mods.push((Act::Shoutout, t("app.pop.shoutout").into()));
        }
      }
      if w.platform == Platform::Twitch {
        mods.push((Act::BlockedTerms, t("app.pop.blocked_terms").into()));
      }
    }
    if w.platform == Platform::Twitch && self.is_caster(&w.chan) {
      mods.push((Act::Vip(true), t("app.pop.vip").into()));
      mods.push((Act::Vip(false), t("app.pop.unvip").into()));
      mods.push((Act::Mod(true), t("app.pop.mod").into()));
      mods.push((Act::Mod(false), t("app.pop.unmod").into()));
    }
    (mods, rows)
  }

  // the menu for the selected line: its own actions, then mod actions when we moderate the room
  pub(super) fn open_line_menu(&mut self, at: (i32, i32)) {
    // a line in the chat logs has no reply and no mod rows: they would act on an old line
    if self.logs_shown().is_some() {
      return;
    }
    if self.kind() == Kind::Whispers {
      return self.dm_line_menu(at);
    }
    let Some(t) = self.tabs.get(self.active).filter(|t| matches!(t.kind, Kind::Chat | Kind::Mentions | Kind::Feed))
    else {
      return;
    };
    // a went-live / game / offline line has one thing to do: stop that channel's event lines
    if t.view.selected_event().is_some() {
      if let Some(label) = self.hide_events_label() {
        let channel = t.view.selected_event().map(|m| m.login.trim_start_matches('@').to_owned()).unwrap_or_default();
        let menu = Menu::new(vec![(Act::HideEvents, label)], at).inked(super::menuink::ink).naming(channel);
        self.overlay = Some(Overlay::Pop(Pop { menu, subject: None, todo: None }));
        self.pop_changed();
      }
      return;
    }
    let Some(m) = t.view.selected().filter(|m| m.kind.said()) else { return };
    let (chat_tab, head) = (t.kind == Kind::Chat, m.nick.to_string());
    // a whisper or dm line: the person's card, a private reply, the copies. no room action can reach it
    if self.whisper_line_of(&m.id).is_some() {
      let who = self.subject_of(m);
      let words = |k: &str| crate::i18n::t(k).to_owned();
      let mut rows = Vec::new();
      if who.is_some() {
        rows.push((Act::Card, words("app.pop.user_card")));
      }
      rows.push((Act::Reply, words("app.pop.reply")));
      rows.push((Act::CopyName, words("app.pop.copy_name")));
      rows.push((Act::CopyMessage, words("app.pop.copy_message")));
      let menu = Menu::new(rows, at).inked(super::menuink::ink).naming(head.clone()).titled(head);
      self.overlay = Some(Overlay::Pop(Pop { menu, subject: who, todo: None }));
      self.pop_changed();
      return;
    }
    // a feed post: its rows, and (in the feed, a thread) the reply that answers the thread. in a chat
    // tab its id is no platform message id, so there is no reply to send
    let post = self.row_post(m);
    let can_reply = match post {
      Some(_) => self.feedish(),
      None => !m.id.is_empty() && t.kind == Kind::Chat,
    };
    let op = post.is_none() && !m.body.is_empty();
    let post = post.and_then(|p| self.post_ctx(p));
    let who = self.subject_of(m);
    let (mods, person) = who.as_ref().map(|w| self.person_split(w)).unwrap_or_default();
    let paint = who.as_ref().and_then(|w| w.paint.as_ref()).and_then(|id| {
      let hidden = self.res.cosmetics.hidden.has(id);
      self.res.cosmetics.has_paint(id).then_some(hidden)
    });
    let ctx = Ctx {
      who: who.as_ref().map(|w| Who {
        platform: w.platform,
        own: w.own,
        chan: !w.chan.is_empty(),
        nick: w.nick.to_string(),
        noted: self.notes.get(w.platform, &w.login).is_some(),
      }),
      can_reply,
      chat_tab,
      paint,
      post,
      op,
      link: self.link_of(m).is_some(),
      pin: self.pin_menu(m),
      thread: t.kind == Kind::Chat && self.chain_of(&m.id).is_some_and(|f| f.lines.len() >= 2),
    };
    let mut rows = line_rows(&ctx, mods, person);
    // each address in the line (the first five): open it, or copy it
    if self.set.links {
      let at = rows.iter().position(|r| r.0 == Act::Quote).unwrap_or(rows.len());
      let found = links::first(&m.body, MAX_LINK_ROWS);
      let each = found.iter().enumerate().flat_map(|(i, u)| {
        let (host, i) = (links::host(u), i as u8);
        [
          (Act::OpenUrl(i), f("app.pop.open_host", &[("host", &host)])),
          (Act::CopyUrl(i), f("app.pop.copy_host", &[("host", &host)])),
        ]
      });
      rows.splice(at..at, each.collect::<Vec<_>>());
    }
    // an automod hold: allow / deny first
    if self.held_selected().is_some() {
      rows.splice(
        0..0,
        [
          (Act::Held(true), crate::i18n::t("app.pop.allow").to_owned()),
          (Act::Held(false), crate::i18n::t("app.pop.deny").to_owned()),
        ],
      );
    }
    // each action's words bold in its colour, the person's name in a row dim (menuink.rs)
    let menu = Menu::new(rows, at).inked(super::menuink::ink).naming(head.clone()).titled(head);
    self.overlay = Some(Overlay::Pop(Pop { menu, subject: who, todo: None }));
    self.pop_changed();
  }

  // right-click on a line (not an emote): select it and open its menu
  pub(super) fn line_right_click(&mut self) {
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    if !chat.contains(x, y) {
      return;
    }
    if self.pick_menu() {
      return;
    }
    let res = &mut self.res;
    if self.tabs.get_mut(self.active).is_some_and(|t| t.view.select_at(chat, y, res)) {
      self.open_line_menu((x, y));
    }
  }

  // `m` on a selected line
  pub(super) fn line_menu_key(&mut self) {
    let chat = self.chat_area();
    self.open_line_menu((chat.x + 24, chat.y + chat.h / 4));
  }

  pub(super) fn pop_key(&mut self, key: Key<&str>) {
    let Some(Overlay::Pop(p)) = &mut self.overlay else { return };
    match key {
      Key::Character("j") | Key::Named(NamedKey::ArrowDown) => p.menu.step(1),
      Key::Character("k") | Key::Named(NamedKey::ArrowUp) => p.menu.step(-1),
      Key::Named(NamedKey::Enter) => return self.pop_pick(),
      // "unpin for everyone? y / enter, esc to cancel"
      Key::Character("y") if p.menu.items.first().is_some_and(|r| r.0 == Act::UnpinYes) => {
        p.menu.go(0);
        return self.pop_pick();
      }
      // a ban's reasons answer to their digit
      Key::Character(d) if p.todo.is_some() && d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
        match usize::from(d.as_bytes()[0] - b'0') {
          n @ 1..=9 if n < p.menu.items.len() && matches!(p.menu.items[n].0, Act::Why(_)) => p.menu.go(n),
          _ => return,
        }
        return self.pop_pick();
      }
      Key::Named(NamedKey::Escape) => self.close_pop(),
      _ => return,
    }
    self.pop_changed();
  }

  pub(super) fn pop_click(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    let row = self.pop().and_then(|p| p.menu.row_at(x, y, line));
    match (row, &mut self.overlay) {
      (Some(i), Some(Overlay::Pop(p))) => {
        p.menu.at = i;
        self.pop_pick();
      }
      _ => {
        self.close_pop();
        self.pop_changed();
      }
    }
  }

  pub(super) fn pop_hover(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    if let Some(Overlay::Pop(p)) = &mut self.overlay
      && let Some(i) = p.menu.row_at(x, y, line)
      && i != p.menu.at
    {
      p.menu.at = i;
      self.wake();
    }
  }

  pub(super) fn draw_pop(&mut self) -> Option<Rect> {
    let bounds = self.menu_room();
    let Some(Overlay::Pop(p)) = &mut self.overlay else { return None };
    Some(p.menu.draw(&mut self.canvas, &mut self.res.text, bounds))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn me(platform: &str, twitch: bool, kick: bool, youtube: bool) -> Me {
    let n = |on: bool| on.then(|| "me_dev".into());
    Me {
      platform: platform.into(),
      username: "me_dev".into(),
      twitch: n(twitch),
      twitch_id: None,
      names: vec![],
      kick: n(kick),
      youtube: n(youtube),
      packs: vec![],
    }
  }

  fn labels(m: &Me) -> Vec<String> {
    account_rows(m, false).into_iter().map(|r| r.1).collect()
  }

  #[test]
  fn kick_only_account_offers_twitch_and_youtube() {
    let m = me("kick", false, true, false);
    assert_eq!(account_head(&m), "logged in as me_dev (kick)");
    assert_eq!(labels(&m), ["link twitch", "link youtube", "log out"]);
    assert_eq!(account_rows(&m, false)[0].0, Act::Link(Provider::Twitch));
  }

  #[test]
  fn fully_linked_account_only_logs_out() {
    assert_eq!(labels(&me("twitch", true, true, true)), ["allow youtube posting", "log out"]);
    assert_eq!(labels(&me("twitch", true, false, true)), ["link kick", "allow youtube posting", "log out"]);
  }

  #[test]
  fn posting_is_offered_only_with_youtube_linked() {
    assert_eq!(labels(&me("kick", false, true, false)), ["link twitch", "link youtube", "log out"]);
    let m = me("youtube", false, false, true);
    assert_eq!(labels(&m), ["link twitch", "link kick", "allow youtube posting", "log out"]);
    assert_eq!(account_rows(&m, false)[2].0, Act::AllowYoutubePosting);
  }

  #[test]
  fn head_without_a_known_platform() {
    assert_eq!(account_head(&me("", true, false, false)), "logged in as me_dev");
  }

  fn who(platform: Platform, own: bool, noted: bool) -> Option<Who> {
    Some(Who { platform, own, chan: true, nick: "Bob".into(), noted })
  }

  fn rows(c: &Ctx) -> Vec<String> {
    let person = vec![(Act::Mute, "mute".into()), (Act::HideInTab(true), "hide in tab".into())];
    line_rows(c, Vec::new(), person).into_iter().map(|r| r.1).collect()
  }

  // M12 / M01: in a room you mod, the mod rows open the menu
  #[test]
  fn mod_rows_come_first_when_you_mod_the_room() {
    let c = Ctx {
      who: who(Platform::Twitch, false, false),
      can_reply: true,
      chat_tab: true,
      paint: None,
      post: None,
      op: false,
      link: false,
      pin: None,
      thread: false,
    };
    let mods = vec![(Act::Do(Verb::Delete), "delete".into()), (Act::Do(Verb::Ban), "ban".into())];
    let r: Vec<String> = line_rows(&c, mods, vec![(Act::Mute, "mute".into())]).into_iter().map(|r| r.1).collect();
    assert_eq!(&r[..2], ["delete", "ban"], "{r:?}");
    assert_eq!(r[2], "reply", "{r:?}");
  }

  #[test]
  fn a_twitch_line_in_a_channel_tab_has_every_row_in_the_shared_order() {
    let c = Ctx {
      who: who(Platform::Twitch, false, false),
      can_reply: true,
      chat_tab: true,
      paint: Some(false),
      post: None,
      op: false,
      link: true,
      pin: None,
      thread: false,
    };
    assert_eq!(
      rows(&c),
      [
        "reply",
        "copy name",
        "copy message",
        "copy link",
        "copy \u{2192} input",
        "mute",
        "hide in tab",
        "hide Bob\u{2019}s paint",
        "user card",
        "chat logs",
        "filter to Bob",
        "report / gift sub",
        "add note"
      ]
    );
  }

  #[test]
  fn kick_has_no_twitch_viewer_card_and_mentions_has_no_filter() {
    let c = Ctx {
      who: who(Platform::Kick, false, true),
      can_reply: false,
      chat_tab: false,
      paint: Some(true),
      post: None,
      op: false,
      link: false,
      pin: None,
      thread: false,
    };
    let r = rows(&c);
    assert!(r.contains(&"edit note".to_owned()) && r.contains(&"show Bob\u{2019}s paint".to_owned()));
    assert!(!r.iter().any(|l| l.starts_with("report") || l.starts_with("filter") || l == "reply"));
  }

  #[test]
  fn no_paint_no_paint_row_and_own_lines_keep_the_copies_and_the_note() {
    let c = Ctx {
      who: who(Platform::Twitch, true, false),
      can_reply: true,
      chat_tab: true,
      paint: None,
      post: None,
      op: false,
      link: false,
      pin: None,
      thread: false,
    };
    let r = line_rows(&c, Vec::new(), Vec::new()).into_iter().map(|r| r.1).collect::<Vec<_>>();
    assert_eq!(
      r,
      [
        "reply",
        "copy name",
        "copy message",
        "copy \u{2192} input",
        "user card",
        "chat logs",
        "filter to Bob",
        "add note"
      ]
    );
  }

  #[test]
  fn a_line_with_no_person_still_copies() {
    let c = Ctx {
      who: None,
      can_reply: false,
      chat_tab: true,
      paint: None,
      post: None,
      op: false,
      link: false,
      pin: None,
      thread: false,
    };
    assert_eq!(
      rows(&c),
      ["copy name", "copy message", "copy \u{2192} input", "mute", "hide in tab"],
      "no person, no logs"
    );
  }

  fn post(own: bool, voted: bool, marked: bool, left: Option<i64>) -> Option<PostCtx> {
    Some(PostCtx { out: false, own, voted, marked, left })
  }

  #[test]
  fn a_post_of_someone_else_offers_upvote_bookmark_and_report() {
    let c = Ctx {
      who: None,
      can_reply: true,
      chat_tab: false,
      paint: None,
      post: post(false, false, false, None),
      op: false,
      link: false,
      pin: None,
      thread: false,
    };
    assert_eq!(
      rows_of(&c),
      ["reply", "copy name", "copy message", "copy \u{2192} input", "upvote", "bookmark", "report"]
    );
    let c = Ctx { post: post(false, true, true, None), ..c };
    let r = rows_of(&c);
    assert_eq!(&r[r.len() - 3..], ["remove upvote", "remove bookmark", "report"]);
  }

  #[test]
  fn your_own_post_has_no_upvote_but_edit_with_its_clock_and_delete_last() {
    let who = who(Platform::Twitch, true, false);
    let c = Ctx {
      who,
      can_reply: true,
      chat_tab: false,
      paint: None,
      post: post(true, false, false, Some(412_000)),
      op: false,
      link: false,
      pin: None,
      thread: false,
    };
    let r = rows_of(&c);
    assert!(!r.iter().any(|l| l.contains("upvote")));
    assert_eq!(r[r.len() - 3..], ["bookmark", "edit (6:52)", "delete"]);
    assert!(r.contains(&"bookmark".to_owned()), "you can bookmark your own");
    let c = Ctx { post: post(true, false, false, None), ..c };
    assert!(rows_of(&c).contains(&"edit (expired)".to_owned()));
  }

  #[test]
  fn logged_out_a_post_has_no_post_rows_and_a_chat_line_no_op_to_feed() {
    let c = Ctx {
      who: None,
      can_reply: false,
      chat_tab: false,
      paint: None,
      post: None,
      op: false,
      link: false,
      pin: None,
      thread: false,
    };
    assert_eq!(rows_of(&c), ["copy name", "copy message", "copy \u{2192} input"]);
  }

  #[test]
  fn a_chat_line_offers_quote_to_feed_last_of_the_copies() {
    let c = Ctx {
      who: None,
      can_reply: true,
      chat_tab: true,
      paint: None,
      post: None,
      op: true,
      link: false,
      pin: None,
      thread: false,
    };
    assert_eq!(rows_of(&c), ["reply", "copy name", "copy message", "copy \u{2192} input", "quote to feed"]);
  }

  fn rows_of(c: &Ctx) -> Vec<String> {
    line_rows(c, Vec::new(), Vec::new()).into_iter().map(|r| r.1).collect()
  }

  #[test]
  fn copy_thread_shows_only_when_the_line_has_a_thread() {
    let c = Ctx {
      who: None,
      can_reply: false,
      chat_tab: true,
      paint: None,
      post: None,
      op: false,
      link: false,
      pin: None,
      thread: true,
    };
    assert_eq!(rows_of(&c), ["copy name", "copy message", "copy thread", "copy \u{2192} input"]);
  }

  #[test]
  fn the_viewer_card_url_is_lowercase_and_encoded() {
    assert_eq!(viewer_url("SomeChan", "Bob_1"), "https://www.twitch.tv/popout/somechan/viewercard/bob_1");
    assert_eq!(viewer_url("a/b", "x?y"), "https://www.twitch.tv/popout/a%2Fb/viewercard/x%3Fy");
  }
}

#[cfg(test)]
mod caps_tests;
