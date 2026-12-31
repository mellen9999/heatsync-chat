// window + event loop glue: tabs of chat views fed by the net thread
use crate::i18n::t;
use std::rc::Rc;
use std::time::{Duration, Instant};

use softbuffer::Surface;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowId};

mod account;
mod acct;
mod adult;
mod alert_peek;
mod alert_try;
mod ax;
mod backup;
mod blocked;
mod browse;
mod builtin;
mod card;
mod cardclip;
mod cardlive;
mod chain;
mod chantools;
mod cheers;
mod chips;
mod clip;
mod complete;
mod crowd;
mod devtools;
mod devwhispers;
mod dmdel;
mod dmthread;
mod dmtyping;
mod emote;
mod emote_up;
mod engage;
mod feed;
mod feedimport;
mod filters;
mod find;
mod firstsize;
mod floodscene;
mod follow;
mod followevents;
mod following;
mod font;
mod fontpick;
mod formctl;
mod gifs;
mod heatclick;
mod held;
mod hints;
mod hold;
mod ime;
mod img_view;
mod import;
mod input;
mod inventory;
mod jump;
mod keys;
mod kickfollows;
mod kickleg;
mod layout;
mod link;
mod lists;
mod lists_emotes;
mod live_dots;
mod livepicks;
mod localsaved;
mod lock;
mod logs;
mod media_peek;
mod mentions;
mod menuink;
mod modbar;
mod mods;
mod modseed;
mod modsuite;
mod modtools;
mod modwatch;
mod mrules;
mod net_events;
mod nopings;
mod notes;
mod omni;
mod overlay;
mod own_copy;
mod own_wait;
mod ownname;
mod peek;
mod personal;
mod picker;
mod picker_search;
mod pin;
mod pings;
mod pinned;
mod platforms;
mod pointer;
mod pop;
mod pred;
mod privacy;
mod pronouns;
mod pushed;
mod quick;
mod raise;
mod react;
mod readall;
mod refuse;
mod render;
mod replay;
mod report;
mod resend;
mod resume;
mod rover;
mod rulesound;
mod saved;
mod screen;
mod scrollbar;
mod season;
mod select;
mod sendas;
mod sendto;
mod sent;
mod sitecmd;
mod stats;
mod status;
mod stream;
mod streamer;
mod suggest;
mod tabcard;
mod tabs;
mod tabseen;
mod tabsync;
mod tabwarm;
mod tagcard;
mod tags;
mod temp;
#[cfg(test)]
mod tests_adult;
#[cfg(test)]
mod tests_backup;
#[cfg(test)]
mod tests_blocks;
#[cfg(test)]
mod tests_box_vectors;
#[cfg(test)]
mod tests_boxmods;
#[cfg(test)]
mod tests_browse;
#[cfg(test)]
mod tests_cardclip;
#[cfg(test)]
mod tests_chain;
#[cfg(test)]
mod tests_chatparity;
#[cfg(test)]
mod tests_copy;
#[cfg(test)]
mod tests_deleted;
#[cfg(test)]
mod tests_emote_up;
#[cfg(test)]
mod tests_favorites;
#[cfg(test)]
mod tests_feedorder;
#[cfg(test)]
mod tests_feedviews;
#[cfg(test)]
mod tests_findbar;
#[cfg(test)]
mod tests_fold;
#[cfg(test)]
mod tests_followevents;
#[cfg(test)]
mod tests_font;
#[cfg(test)]
mod tests_fontpick;
#[cfg(test)]
mod tests_formctl;
#[cfg(test)]
mod tests_fuzz;
#[cfg(test)]
mod tests_ghost;
#[cfg(test)]
mod tests_gif;
#[cfg(test)]
mod tests_heatclick;
#[cfg(test)]
mod tests_hints;
#[cfg(test)]
mod tests_hsorigin;
#[cfg(test)]
mod tests_input;
#[cfg(test)]
mod tests_keymap;
#[cfg(test)]
mod tests_kickmod;
#[cfg(test)]
mod tests_latency;
#[cfg(test)]
mod tests_legs;
#[cfg(test)]
mod tests_links;
#[cfg(test)]
mod tests_lists;
#[cfg(test)]
mod tests_marks;
#[cfg(test)]
mod tests_mentions;
#[cfg(test)]
mod tests_modbar;
#[cfg(test)]
mod tests_mrules;
#[cfg(test)]
mod tests_nopings;
#[cfg(test)]
mod tests_nopips;
#[cfg(test)]
mod tests_nuke;
#[cfg(test)]
mod tests_omni;
#[cfg(test)]
mod tests_onelook;
#[cfg(test)]
mod tests_owner;
#[cfg(test)]
mod tests_ownline;
#[cfg(test)]
mod tests_ownlook;
#[cfg(test)]
mod tests_ownname;
#[cfg(test)]
mod tests_ownwait;
#[cfg(test)]
mod tests_parity;
#[cfg(test)]
mod tests_path;
#[cfg(test)]
mod tests_picker_memory;
#[cfg(test)]
mod tests_pickers;
#[cfg(test)]
mod tests_pin;
#[cfg(test)]
mod tests_pings;
#[cfg(test)]
mod tests_platfilter;
#[cfg(test)]
mod tests_popout;
#[cfg(test)]
mod tests_postkeys;
#[cfg(test)]
mod tests_privacy;
#[cfg(test)]
mod tests_pushed;
#[cfg(test)]
mod tests_reach;
#[cfg(test)]
mod tests_react;
#[cfg(test)]
mod tests_readall;
#[cfg(test)]
mod tests_report;
#[cfg(test)]
mod tests_resend;
#[cfg(test)]
mod tests_resilience;
#[cfg(test)]
mod tests_roomfull;
#[cfg(test)]
mod tests_rowmode;
#[cfg(test)]
mod tests_runs;
#[cfg(test)]
mod tests_screens;
#[cfg(test)]
mod tests_select;
#[cfg(test)]
mod tests_sendflash;
#[cfg(test)]
mod tests_sendfold;
#[cfg(test)]
mod tests_sendto;
#[cfg(test)]
mod tests_session;
#[cfg(test)]
mod tests_soak;
#[cfg(test)]
mod tests_sound;
#[cfg(test)]
mod tests_spin;
#[cfg(test)]
mod tests_store;
#[cfg(test)]
mod tests_streamer;
#[cfg(test)]
mod tests_tabkeys;
#[cfg(test)]
mod tests_tabs;
#[cfg(test)]
mod tests_tabseen;
#[cfg(test)]
mod tests_tags;
#[cfg(test)]
mod tests_theme;
#[cfg(test)]
mod tests_tour;
#[cfg(test)]
mod tests_typestart;
#[cfg(test)]
mod tests_typingout;
#[cfg(test)]
mod tests_ulog;
#[cfg(test)]
mod tests_unknown;
#[cfg(test)]
mod tests_usercmd;
#[cfg(test)]
mod tests_visual;
#[cfg(test)]
mod tests_vod;
#[cfg(test)]
mod tests_whisper_lines;
#[cfg(test)]
mod tests_yours;
#[cfg(test)]
mod tests_ytgone;
#[cfg(test)]
mod tests_ytmod;
#[cfg(test)]
mod tests_ytstill;
mod theme;
mod tickets;
mod tip;
mod tour;
mod typingout;
mod unseen;
mod update;
mod upload;
mod usercmd;
#[cfg(test)]
mod ux_tests;
mod visual;
mod wakes;
mod warm;
mod whispers;
mod win;
#[cfg_attr(unix, path = "app/winsys_unix.rs")]
#[cfg_attr(windows, path = "app/winsys_windows.rs")]
mod winsys;
mod yours;
mod zoom;

use crate::cosmetics::id::PaintId;
use crate::fake::Fake;
use crate::model::chan::{self, Form};
use crate::model::complete::Complete;
use crate::model::feed::Feed;
use crate::model::frecency::Frecency;
use crate::model::ime::Ime;
use crate::model::line::Line;
use crate::model::mention::Mentions;
use crate::model::message::Platform;
use crate::model::picker::{Picker, Recents};
use crate::model::settings::Settings;
use crate::model::stream_events::Moments;
use crate::model::tabs::Kind;
use crate::model::vi::{Mode, Vi};
use crate::net::auth::Me;
use crate::net::irc::Chat;
use crate::net::{Net, NetEvent, Reply};
use crate::store;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::chat_view::ChatView;
use crate::ui::form::Hit;
use crate::ui::input_bar;
use crate::ui::mode_label;
use crate::ui::res::Res;
use crate::util::time::now_ms;

const FLOOD_EVERY: Duration = Duration::from_millis(50);
const FLOOD_TAB: &str = "flood";
// matches packaging/heatsync-chat.desktop (StartupWMClass) and its icon name
const APP_ID: &str = "heatsync-chat";
const SCROLLBACK: usize = 1000;
// the empty box's first words while logged out: a button
fn login_hint() -> &'static str {
  t("app.hint.login")
}
const TRIM_AFTER: Duration = Duration::from_secs(2);

struct Gfx {
  // the screen reader's adapter for this window (a11y): first, so it lets go of the window before the window goes
  ax: crate::a11y::win::Access,
  window: Rc<Window>,
  surface: Surface<Rc<Window>, Rc<Window>>,
}

struct Tab {
  // never reused while the app runs: what an open form holds its tab by (places in the list move)
  uid: u64,
  name: Box<str>,
  kind: Kind,
  view: ChatView,
  unread: bool,
  // when the newest thing that lit the tab (a line, a stream event) came, ms: a read at or after it clears the dot
  unread_at: i64,
  // a stream line (live, offline, game switch) landed while you were elsewhere: the tab reads yellow
  event: bool,
  // every feed merged into this tab: (platform, routing key)
  sources: Vec<(Platform, Box<str>)>,
  // each source's leg id (model::sendto), parallel to `sources`: a primary's is its platform's name, an extra
  // channel's its leg key (`twitch:x_q`). short or empty = every source is the tab's own (a tab made without extras)
  ids: Vec<Box<str>>,
  // the source the box speaks as (completions, the hint, watch): one of the feeds a send reaches
  target: usize,
  // which feeds a send reaches (ctrl-n and alt-t step, alt-shift-1..6 flip a chip, on tabs with several channels); synced in the tab's entry
  send: crate::model::sendto::Targets,
  // something took the tab over (a feed thread): `view` shows it, the tab's own lines wait here, still
  // filling, and the label reads `← back` until it closes
  under: Option<ChatView>,
  // the number after its name (channel tabs)
  count: crate::model::tab_count::Count,
  // its stream stats (/summary)
  stats: stats::Count,
  // the one unsaved tab: a channel opened to look at (temp.rs). never written, never synced
  temp: bool,
}

impl Tab {
  // the tab's own lines, wherever they are right now: chat lands here even while a thread covers it
  fn chat(&mut self) -> &mut ChatView {
    self.under.as_mut().unwrap_or(&mut self.view)
  }

  // both, for what every line must hear (a catalog, a paint, a width)
  fn views(&mut self) -> impl Iterator<Item = &mut ChatView> {
    std::iter::once(&mut self.view).chain(self.under.as_mut())
  }
}

pub struct App {
  gfx: Option<Gfx>,
  // tabs popped out into windows of their own (app/win.rs), and the swap in force while one handles an event
  pops: Vec<win::Pop>,
  cur: Option<win::Cur>,
  // a tab asked to pop out; the loop makes the window (it needs the event loop)
  pop_ask: Option<u64>,
  // each popped tab's window size and place, across runs
  book: crate::model::popwin::Book,
  // the loop's handle, for the screen reader's adapters (a11y)
  proxy: Option<winit::event_loop::EventLoopProxy<NetEvent>>,
  // bumped when the look of every line changed (size, font, theme): a window drawn before it repaints whole
  look_gen: u32,
  seen_look: u32,
  // what the main window says to a screen reader (a popped window's is in its set)
  voice: crate::a11y::win::Voice,
  // the newest line of each tab (by uid) the screen reader has been offered (app/ax.rs)
  ax_seen: std::collections::HashMap<u64, i64>,
  canvas: Canvas,
  res: Res,
  tabs: Vec<Tab>,
  active: usize,
  net: Net,
  bar_dirty: bool,
  // the chat search: is the box the search, the query last kept, its count
  find: find::FindUi,
  mods: ModifiersState,
  // vi normal: space was pressed, the next key is a chat command
  chord: Option<char>,
  fake: Fake,
  // lines the flood has made (every 6th is a special row)
  flood_n: usize,
  flood: Option<Instant>,
  prof: bool,
  // twitch room id per channel, once known (roomstate repeats on every mode change)
  rooms: Vec<(Box<str>, Box<str>)>,
  // twitch channels where our badges say we moderate (or own) the room
  mod_in: std::collections::HashSet<Box<str>>,
  // feeds whose account link a send said is missing or lapsed: left out of a merged send until the account changes
  lapsed: std::collections::HashSet<Platform>,
  // the (feed, room) pairs already told so, once per session
  link_said: std::collections::HashSet<(Platform, Box<str>)>,
  // the send and tabs that already heard why it was held back (net::standing): one line per send per tab, whatever its legs
  held_said: Vec<(Box<str>, usize)>,
  // kick slugs where our own lines wear a moderator or broadcaster badge (model::modrole)
  kick_mod: std::collections::HashSet<Box<str>>,
  // the youtube rooms (lowercase `@handle`) our own lines show we moderate
  yt_mod: std::collections::HashSet<Box<str>>,
  // each twitch room's chat modes as its ROOMSTATE says, and a mode change on its way
  modes: std::collections::HashMap<Box<str>, crate::model::modes::Modes>,
  modes_busy: bool,
  // platforms whose held login lacks permissions: ctrl-l offers the one combined ask for each (devtools.rs)
  older: Vec<Platform>,
  // twitch channels whose history just loaded, asked whether they are live and since when (stream.rs)
  live_asked: std::collections::HashSet<Box<str>>,
  // channels whose went-live line has shown and when, until they sign off (the socket and the poll both say it)
  told: std::collections::HashMap<(crate::model::message::Platform, Box<str>), i64>,
  // this device's own twitch sign-in is reading who you follow that is live (net/followrows.rs): the followed list's
  // poll leaves twitch's game switches to it
  rows_twitch: bool,
  // the id of each room's running hype train line, so its progress re-words that one line (app/stream.rs)
  train_rows: std::collections::HashMap<(crate::model::message::Platform, Box<str>), Box<str>>,
  // which open channels are live (the tab's red dot), and when to ask again
  live: crate::model::live_dots::Live,
  // the youtube feeds (lowercase key) heatsync's relay said are not on air (not live, ended): their chip in the box is struck
  yt_off: std::collections::HashSet<Box<str>>,
  live_due: Option<Instant>,
  // community mutes (a switch): the lists held per channel and when each was asked
  crowd: crowd::State,
  // when the soonest timed mute ends
  mute_due: Option<Instant>,
  // this login's device-made blocks were offered to the account
  blocks_offered: bool,
  next_anim: Option<Instant>,
  // when the redraw an animation asked for was asked: it does not ask again until that frame was drawn, or a bound passed
  anim_ask: Option<Instant>,
  // deadlines that stayed due after their tick, reported once each
  spun: wakes::Said,
  // the emote hover popup, and when its animated emote flips next
  tip: Option<crate::ui::tip::Tip>,
  tip_next: Option<Instant>,
  tabcard: tabcard::TabCard,
  // heat counts fall with the clock: the tab bar repaints each second while one shows
  heat_due: Option<Instant>,
  // a feed post's heat moved live: the redraw waits this long so a run of frames is one (react.rs)
  feed_heat_due: Option<Instant>,
  // the `new` feed room is joined (while the feed tab is shown or an inline switch is on, signed in or out: feed.rs `feed_room_sync`)
  feed_room: bool,
  // pushes that mean "ask again" (follows, blocked emotes, blocks), one request per burst (pushed.rs)
  pushed: crate::model::livegate::Gates,
  // your mention rules as the server holds them (app/mrules.rs); empty until read
  mrules: Vec<crate::model::mrules::Rule>,
  // the first answer for this login has come
  mrules_read: bool,
  // which followed channels show their event lines, as the account holds them (followevents.rs)
  fe: followevents::State,
  // the account's privacy switches as it holds them (privacy.rs); empty until read
  privacy: privacy::State,
  // the said-your-name list as the account last said it (ownname.rs)
  ownname: ownname::Held,
  // the soonest the next 24h preview may be asked (alert_peek.rs): the server's pace, or a refusal's wait
  peek_at: Option<Instant>,
  // youtube lines waiting their turn, and when the next one is due
  pacer: crate::model::pace::Pacer,
  pace_due: Option<Instant>,
  // lines of yours from another device, waiting for heatsync's word on them (own_wait.rs)
  own_wait: own_wait::OwnWait,
  // heatsync's copy of lines of yours from another device, held until the irc socket has had its say (own_copy.rs)
  own_copy: own_copy::OwnCopy,
  tickets: tickets::Tickets, // lines waiting on their emote ticket's answer, and the answers
  // heatsync refs that beat their twitch line here
  late_refs: crate::heatsync::late_refs::LateRefs,
  // picks told to a room before their line got here (heatsync::vouches)
  vouches: crate::heatsync::vouches::Vouches,
  // the tab tooltip or a suggestion list sat over the chat last frame (repaint under it)
  over_input: bool,
  // where the floating overlays (menus, cards, peeks, tips) were drawn last frame: that rect repaints under them
  over_last: Option<Rect>,
  sug: suggest::SuggestUi,
  // where the box's text was last drawn (a click places the cursor)
  input_hit: Option<input_bar::Hit>,
  // the "ctrl-l log in" button of the empty box while logged out
  login_link: Option<Rect>,
  // which button the pointer is on
  hover: pointer::Hover,
  // an animated emote in the message box changes frame
  input_next: Option<Instant>,
  // the name hover popup, when the pointer rested long enough to ask for it, and what heatsync said
  peek: Option<peek::Peek>,
  media_peek: Option<media_peek::MediaPeek>,
  peek_due: Option<Instant>,
  cards: peek::Cards,
  pronouns: crate::model::pronouns::Pronouns,
  tag: tagcard::TagUi,
  // automod holds in rooms we moderate
  held: held::Queue,
  // who you follow that is live (following.rs)
  following: following::Following,
  // your twitch follows being picked into tabs (import.rs)
  import: import::Import,
  // the site's public lists screen (browse.rs)
  browse: browse::Browse,
  // ctrl-k: the site's search box (omni.rs)
  omni: omni::Omni,
  // the posts whose thread was counted as a heat click, and when (heatclick.rs)
  heat_sent: crate::model::heatclick::Sent,
  // the saved posts screen (saved.rs)
  saved: saved::Saved,
  // hint mode: the letters over what can be pressed
  hints: Option<hints::Hints>,
  notes: crate::model::notes::Notes,
  // per-channel go-live bell and muted pings (model::pings)
  pings: crate::model::pings::Pings,
  // platforms each merged tab hides (model::platfilter): device-local, never synced
  plats: crate::model::platfilter::PlatFilter,
  // your own slash commands
  ucmds: crate::model::usercmd::Cmds,
  occluded: bool,
  damage: render::Damage,
  // pending heap trim after bursts of parsing (emote sets, history)
  trim_at: Option<Instant>,
  // the message being typed. mode: with vi keys off it is always Insert (a plain text box);
  // with them on, Chat drives the chat, Insert types, Normal is vim on the box
  line: Line,
  mode: Mode,
  vi: Vi,
  // the vi mode line last drawn: a change repaints the bar
  shown_mode: (Vec<mode_label::Seg>, String, bool, bool),
  set: Settings,
  complete: Option<Complete>,
  // replying to this line, sent with the next one
  reply: Option<Reply>,
  // last pointer position (window px), for clicks
  pointer: (i32, i32),
  // a button held in the chat or the box: a click, or a pick by drag (select.rs)
  picking: select::Picking,
  // the pointer moved since the hover work last ran (run once per event batch, or before the next event)
  hover_dirty: bool,
  input_h: i32,
  input_dirty: bool,
  me: Option<Me>,
  // settings that follow the heatsync account: what it holds, whether the heatsync socket is signed in, and
  // when the settings were last asked for
  acct: crate::model::sync::Acct,
  hs_authed: bool,
  // our heatsync user id, as the socket signed in (our own reaction frames are told apart by it)
  hs_uid: Option<Box<str>>,
  ui_get_at: Option<Instant>,
  // the adult switch waiting on the account's answer to "are you 18 or older?" (adult.rs)
  age_wait: Option<&'static crate::model::schema::Def>,
  // your channel tabs as the account holds them (tabsync.rs)
  tabsync: crate::model::tabsync::TabSync,
  // the channel tab last told to the account as read, and when (tabseen.rs)
  tab_told: Option<(Box<str>, i64)>,
  // the guessed kick legs asked of heatsync this run (kickleg.rs)
  kick_asked: std::collections::HashSet<Box<str>>,
  // the follows kept on this device while signed out (follow.rs)
  local_follows: crate::model::localfollow::List,
  // names of the last /kickfollows line that went past the lookup cap, told with the answer
  kick_over: usize,
  // channels followed by name only, for live lines (localwatch.rs)
  local_watch: crate::model::localwatch::List,
  local_saved: crate::model::localsaved::List,
  // the feed tags followed on this device while signed out (tags.rs)
  local_tags: crate::model::localtags::List,
  // the keys to the feed posts made on this device while signed out: whoever holds one can edit or delete that post
  post_keys: crate::model::postkeys::Keys,
  // who you send as where you signed in only to send (no account): see sendas.rs
  sendas: sendas::SendAs,
  // input-method composition, and the window's side of it
  ime: Ime,
  ime_win: ime::ImeWin,
  // the floating menu that is open, if any: login and line actions, the user card, the menu on an emote,
  // the menu on a right-clicked tab (overlay.rs)
  overlay: Option<overlay::Overlay>,
  // the add/edit channel form (covers the chat)
  form: Option<Form>,
  // the first-run tour card (model::tour), over the chat
  tour: Option<crate::model::tour::Tour>,
  // the first window of a run with no channels asks for one (tabs::first_run)
  welcome: bool,
  form_hover: Option<Hit>,
  // the pointer is a hand: it sits on a link
  // the pointer's look: a hand over a link, a magnifier over a picture or the open view
  cursor: winit::window::CursorIcon,
  // a picture filling the chat area
  img_view: Option<img_view::ImgView>,
  // one person's archived lines over the active tab (the tab's own lines wait in `Tab::under`)
  logs: Option<crate::model::logs::Logs>,
  // /vod: the replay over a tab, the vod asked for, and the next beat of its clock (app/replay.rs)
  replay: Option<replay::Shown>,
  vod_ask: Option<(Box<str>, i64)>,
  vod_epoch: u32,
  replay_due: Option<Instant>,
  // the archive-line room joined for the person whose logs are open (logs.rs `logs_room_sync`)
  logs_room: Option<Box<str>>,
  // the profile room joined for the open card's person (cardlive.rs `card_room_sync`)
  card_room: Option<Box<str>>,
  // a reply chain over the active tab (the tab's own lines wait in `Tab::under`)
  chain: Option<chain::Open>,
  // tab mode's cursor on the tab bar (space t)
  rover: Option<rover::Rover>,
  // our own mod actions waiting for twitch's echo, so the mod log can name who did them: (room, target, when)
  mod_by: Vec<(Box<str>, Box<str>, i64)>,
  // the mod log rows that name no moderator yet, and the frames that name one (model::modactor)
  mod_names: crate::model::modactor::Names,
  modwatch: modwatch::State,
  // alt-r row mode is on: keys drive the picked line, not the box (never set with vi, whose normal mode does)
  rows: bool,
  // the settings screen or the key map, covering the chat
  screen: Option<screen::Screen>,
  // last drawn tab rects, then the + button
  bar_hits: Vec<Rect>,
  // how many lines the tabs wrap to on a top or bottom bar (tab_bar::rows), the height layout keeps for it
  bar_rows: i32,
  // the tab index behind each drawn rect (hidden tabs have none)
  bar_map: Vec<usize>,
  upd: update::Update,
  // streamer mode: on or not, the obs look, whispers shown on purpose
  streamer: streamer::State,
  // the title flashing who @'d you while the window is away: their name, and when it next turns
  flash: Option<(Box<str>, bool)>,
  flash_due: Option<Instant>,
  // the taskbar was asked to light up for a mention and the window hasn't been looked at since
  attention: bool,
  // the font family last asked of fontconfig, and whether it was typed (a failure then takes it back); the answer
  // for any other name is stale and dropped
  font_ask: Option<(Box<str>, bool)>,
  // desktop mention popups: one per 3s, the rest counted
  notify_pace: crate::util::notify::Coalesce,
  // the same for went-live and game-switch popups
  live_pace: crate::util::notify::Coalesce,
  // display scale factor (zoom multiplies it), and smooth-wheel travel toward a zoom step
  dpi: f32,
  zoom_acc: f32,
  picker: Option<Picker>,
  // where the picker was left, for the next open (memory only)
  picker_kept: Option<crate::model::picker::Kept>,
  // when the picker's typed word has rested long enough to be searched in the catalogs
  pick_due: Option<std::time::Instant>,
  // tab-complete's work started on the key: the catalog ask out, the word it was for (app/warm.rs)
  warm: warm::Warm,
  tabwarm: tabwarm::TabWarm,
  gifs: gifs::State,
  recents: Recents,
  // how often each emote gets picked: tab ranks by it
  frecency: Frecency,
  // the pictures a line is leaving with: the favorites among them are noted as used once it has gone (emote.rs)
  fav_used: Vec<(String, String)>,
  // tab-complete's catalog search: the newest ask's number, and what was taken from it (never read by chat)
  catalog_epoch: u32,
  // the built-in path prompt (no file dialog installed), and an upload or dialog in flight
  prompt: Option<Line>,
  // the newest tab-completion asked of the path prompt; an answer to an older one is dropped
  path_seq: u64,
  uploading: bool,
  // a sign-in is waiting on the browser: esc gives it up
  login_wait: bool,
  // the pinned-lines bar and the prediction banner under the tabs
  pin_bar: pin::PinBar,
  jump: jump::Jump,
  modbar: modbar::ModBar,
  pred_bar: pred::PredBar,
  // a refusal that needs a sign-in, pinned above the box until dismissed or done
  refuse: refuse::RefuseBar,
  // why you can't chat in each room, and when the box's countdown next changes a digit
  locks: crate::model::lock::Locks,
  lock_sec: Option<Instant>,
  moments: Moments,
  // followed streamers' twitch colors (`follow:colors`), by lowercase login
  follow_colors: std::collections::HashMap<Box<str>, u32>,
  // names that ping you, and whether the window has focus (notifications only fire when it does not)
  mentions: Mentions,
  // the mentions tab's lines are written to disk at this time (debounced)
  mentions_save: Option<Instant>,
  // every live line goes to a file on disk when "save chat logs" is on (off by default)
  chatlog: crate::chatlog::ChatLog,
  // what you sent through heatsync.org lately: its echo wears [H]
  origins: crate::model::origin::Origins,
  // the lines heatsync says it sent, by message id (seed + `chat:origin`)
  heat: crate::model::hsorigin::Heat,
  // the live lines already shown, so a feed that hands one over again adds no row
  delivered: crate::model::delivered::Delivered,
  // the picture of a gif-keyboard line named before the line came (`chat:gif`)
  gif_lines: crate::model::chatgif::Ledger,
  live_picks: crate::net::livepicks::Ledger,
  // sends to several feeds, so their echoes fold into one line
  sentfold: crate::model::sentfold::Sent,
  // the last line sent to one feed alone, to give back if that feed refuses it
  solo: Option<sendto::Solo>,
  // every send, per leg, until its echo comes back: a miss gets a notice and a retry (model::pending)
  pending: crate::model::pending::Pending,
  focused: bool,
  whisper: whispers::Whispers,
  unseen: crate::model::unseen::Unseen,
  // heatsync notification rows in the mentions tab the account doesn't know are read yet
  notif_unread: bool,
  // the feed tab's posts and open thread; the text of a post in flight (put back if it fails)
  feed: Feed,
  pinned: pinned::Pinned,
  pending_post: Option<(Box<str>, String)>,
  // your own post being edited (its words are in the box), and the post a delete menu is asking about
  edit: Option<engage::Edit>,
  pending_delete: Option<Box<str>>,
  // the post a reasons menu is reporting
  pending_report: Option<Box<str>>,
}

impl App {
  pub fn new(net: Net, channels: Vec<Box<str>>, flood: bool) -> Self {
    let mut tabs: Vec<Tab> = Vec::new();
    let mut specs = Vec::new();
    for line in channels {
      // a saved line, or an argv word: `fo_one`, `kick:slug`, `yt:@handle`, or several merged
      let Ok(spec) = chan::Spec::from_line(&line) else { continue };
      if spec.check(&specs).is_err() {
        continue;
      }
      tabs.push(tabs::make_tab(&net, &spec));
      specs.push(spec);
    }
    if flood {
      tabs.push(Tab::new(FLOOD_TAB.into(), Kind::Chat, ChatView::new(SCROLLBACK, FLOOD_TAB.into()), Vec::new()));
      // every line wears its platform tag, so the [K] and [Y] lines show as a merged tab's do
      if let Some(t) = tabs.last_mut() {
        t.view.tags = true;
      }
    }
    // no channel to open (a first run, or nothing saved): the add-channel form greets the window
    let welcome = tabs.is_empty();
    let mut set = Settings::load();
    // an adult switch the file holds without this device's yes is put off (model::adult)
    crate::model::adult::hold(&mut set);
    crate::i18n::apply(set.language as usize);
    crate::ui::theme::set(&set.theme());
    let acct = crate::model::sync::Acct::new(&set);
    crate::heatsync::content::set_shown(crate::model::adult::content(&set));
    crate::model::filter::edit(|f| {
      *f = crate::model::filter::Filters::load();
      (f.bots, f.cmds, f.dupes) = (set.hide_bots, set.hide_cmds, set.hide_dupes);
    });
    let mute_due = crate::model::filter::with(|f| f.next_expiry(now_ms()))
      .map(|at| Instant::now() + Duration::from_millis((at - now_ms()).max(0) as u64 + 50));
    // the ext's strip: feed, whispers, mentions, then your channels. you land on the first channel
    let active = if tabs.is_empty() { 0 } else { crate::model::tabs::BUILTIN.len() };
    tabs.splice(0..0, builtin::make_all());
    let mut res = Res::new(1.0);
    res.cosmetics.on = set.paints;
    res.cosmetics.hs_on = set.hs_paints;
    res.cosmetics.hidden = crate::cosmetics::hidden::Hidden::load();
    for t in &tabs {
      tabs::seat_hosts(&mut res.chatters, &t.sources);
    }
    // each channel a tab is: its streamer's own heatsync emotes, asked for beside the channel's others
    for l in res.emotes.route_owner(tabs.iter().flat_map(tabs::rooms)).0 {
      net.send(crate::net::Cmd::LegEmotes(l.clone(), true));
      net.send(crate::net::Cmd::Owner(l, true));
    }
    res.personal.set_on(set.personal_emotes);
    if flood {
      crate::fake::seed_paints(&mut res.cosmetics);
      crate::fake::seed_badges(&mut res.badges);
      res.heats.mute();
      res.flairs.mute();
    }
    let streamer = streamer::State::boot(&set);
    res.previews.hush = streamer.on || !set.link_previews;
    res.media = set.media && !streamer.on;
    res.apply_look(&set);
    res.links = set.links;
    let mut book = crate::model::popwin::Book::load();
    let lines: Vec<String> = tabs.iter().filter(|t| !t.sources.is_empty()).map(|t| tabs::spec_of(t).line()).collect();
    if book.keep_only(lines.iter().map(String::as_str)) {
      book.save();
    }
    let mut app = Self {
      gfx: None,
      pops: Vec::new(),
      cur: None,
      pop_ask: None,
      book,
      proxy: None,
      look_gen: 0,
      seen_look: 0,
      voice: Default::default(),
      ax_seen: Default::default(),
      canvas: Canvas::new(0, 0),
      res,
      tabs,
      active,
      net,
      bar_dirty: true,
      find: Default::default(),
      mods: ModifiersState::empty(),
      chord: None,
      fake: Fake::new(0x5eed),
      flood_n: 0,
      flood: flood.then(Instant::now),
      prof: std::env::var_os("HSC_PROF").is_some(),
      rooms: Vec::new(),
      mod_in: Default::default(),
      lapsed: Default::default(),
      link_said: Default::default(),
      held_said: Vec::new(),
      kick_mod: Default::default(),
      yt_mod: Default::default(),
      modes: Default::default(),
      live_asked: Default::default(),
      told: Default::default(),
      rows_twitch: false,
      train_rows: Default::default(),
      live: Default::default(),
      yt_off: Default::default(),
      live_due: Some(Instant::now() + std::time::Duration::from_secs(2)),
      crowd: crowd::State::default(),
      modes_busy: false,
      older: Vec::new(),
      mute_due,
      blocks_offered: false,
      next_anim: None,
      anim_ask: None,
      spun: Default::default(),
      tip: None,
      tip_next: None,
      tabcard: Default::default(),
      heat_due: None,
      feed_heat_due: None,
      feed_room: false,
      pushed: Default::default(),
      mrules: Vec::new(),
      mrules_read: false,
      fe: followevents::State::kept(),
      privacy: Default::default(),
      ownname: Default::default(),
      peek_at: None,
      pacer: Default::default(),
      pace_due: None,
      own_wait: Default::default(),
      own_copy: Default::default(),
      late_refs: Default::default(),
      tickets: Default::default(),
      vouches: Default::default(),
      input_next: None,
      input_hit: None,
      login_link: None,
      hover: Default::default(),
      over_input: false,
      over_last: None,
      sug: Default::default(),
      peek: None,
      media_peek: None,
      peek_due: None,
      cards: peek::Cards::default(),
      pronouns: Default::default(),
      tag: Default::default(),
      held: Default::default(),
      following: Default::default(),
      import: Default::default(),
      browse: Default::default(),
      omni: Default::default(),
      heat_sent: Default::default(),
      saved: Default::default(),
      hints: None,
      notes: crate::model::notes::Notes::load(),
      pings: crate::model::pings::Pings::load(),
      plats: crate::model::platfilter::PlatFilter::load(),
      ucmds: crate::model::usercmd::Cmds::load(),
      occluded: false,
      damage: Default::default(),
      trim_at: None,
      line: Line::default(),
      mode: if set.vi { Mode::Normal } else { Mode::Insert },
      vi: Vi::default(),
      shown_mode: Default::default(),
      set,
      complete: None,
      reply: None,
      pointer: (0, 0),
      picking: select::Picking::default(),
      hover_dirty: false,
      input_h: 0,
      input_dirty: true,
      me: None,
      acct,
      hs_authed: false,
      hs_uid: None,
      tabsync: Default::default(),
      tab_told: None,
      kick_asked: Default::default(),
      sendas: sendas::SendAs::default(),
      local_follows: store::read(follow::LOCAL).map(|t| crate::model::localfollow::List::parse(&t)).unwrap_or_default(),
      kick_over: 0,
      local_watch: store::read(follow::WATCH).map(|t| crate::model::localwatch::List::parse(&t)).unwrap_or_default(),
      local_saved: localsaved::load(),
      local_tags: tags::load(),
      post_keys: store::read_capped(crate::model::postkeys::FILE, crate::model::postkeys::FILE_MAX)
        .map(|t| crate::model::postkeys::Keys::parse(&t))
        .unwrap_or_default(),
      ui_get_at: None,
      age_wait: None,
      ime: Ime::default(),
      ime_win: Default::default(),
      overlay: None,
      form: None,
      tour: None,
      welcome,
      form_hover: None,
      cursor: winit::window::CursorIcon::Default,
      img_view: None,
      logs: None,
      logs_room: None,
      replay: None,
      vod_ask: None,
      vod_epoch: 0,
      replay_due: None,
      card_room: None,
      chain: None,
      rover: None,
      mod_by: Vec::new(),
      mod_names: Default::default(),
      modwatch: Default::default(),
      rows: false,
      screen: None,
      bar_hits: Vec::new(),
      bar_rows: 1,
      bar_map: Vec::new(),
      streamer,
      upd: update::Update { release: None, installing: false, due: Some(Instant::now() + update::FIRST_CHECK) },
      flash: None,
      flash_due: None,
      attention: false,
      font_ask: None,
      notify_pace: Default::default(),
      live_pace: crate::util::notify::Coalesce::stream_updates(),
      dpi: 1.0,
      zoom_acc: 0.0,
      picker: None,
      picker_kept: None,
      pick_due: None,
      warm: warm::Warm::default(),
      tabwarm: tabwarm::TabWarm::default(),
      gifs: Default::default(),
      recents: Recents::load(),
      frecency: Frecency::load(&Recents::load().names().map(Into::into).collect::<Vec<Box<str>>>(), now_ms()),
      fav_used: Vec::new(),
      catalog_epoch: 0,
      prompt: None,
      path_seq: 0,
      uploading: false,
      login_wait: false,
      pin_bar: Default::default(),
      jump: Default::default(),
      modbar: Default::default(),
      pred_bar: Default::default(),
      refuse: Default::default(),
      locks: Default::default(),
      lock_sec: None,
      moments: Moments::default(),
      follow_colors: Default::default(),
      mentions: Mentions::default(),
      mentions_save: None,
      chatlog: crate::chatlog::ChatLog::new(set.chat_logs),
      origins: Default::default(),
      heat: Default::default(),
      delivered: Default::default(),
      gif_lines: Default::default(),
      live_picks: Default::default(),
      sentfold: Default::default(),
      solo: None,
      pending: Default::default(),
      focused: true,
      whisper: Default::default(),
      unseen: Default::default(),
      notif_unread: false,
      feed: Feed::default(),
      pinned: Default::default(),
      pending_post: None,
      edit: None,
      pending_delete: None,
      pending_report: None,
    };
    // the saved font family is looked up now; until it answers, the system monospace
    app.font_follow(false);
    app.sync_plats();
    app.modlog_restore();
    app.sent_restore();
    app.following_arm();
    if flood {
      app.flood_scene();
    }
    app
  }

  fn wake(&self) {
    self.wake_all();
  }

  fn kind(&self) -> Kind {
    self.tabs.get(self.active).map_or(Kind::Chat, |t| t.kind)
  }

  fn view(&mut self) -> Option<&mut ChatView> {
    self.tabs.get_mut(self.active).map(|t| &mut t.view)
  }

  fn scroll(&mut self, px: i32) {
    let res = &mut self.res;
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.scroll_by(px, res);
    }
    self.logs_edge();
    self.whispers_edge();
    self.wake();
  }

  fn select(&mut self, i: usize) {
    // a popped-out window keeps its one tab
    if i < self.tabs.len() && i != self.active && !self.in_pop() {
      self.img_close();
      self.find_clear();
      self.hide_tip();
      self.hold_leave();
      self.rover = None;
      // an edit belongs to the tab it was started in
      self.edit_end();
      self.mark_read();
      self.active = i;
      // a card or menu belongs to the tab it was opened in
      self.close_card();
      self.close_pop();
      self.tabs[i].unread = false;
      self.tabs[i].event = false;
      self.tabs[i].count.read();
      if let Some(s) = unseen::surface(self.tabs[i].kind) {
        self.unseen_clear(s);
      }
      self.tabs[i].view.invalidate();
      // the account hears the tab was read
      self.tab_read(i);
      self.bar_dirty = true;
      self.input_dirty = true;
      self.entered();
      self.wake();
    }
  }

  // ctrl-w: leave a channel; a built-in tab just hides (/show brings it back)
  fn close_tab(&mut self) {
    match self.tabs.get(self.active).map(|t| t.kind) {
      Some(Kind::Chat) => self.remove_tab(self.active),
      Some(k) => self.set_shown(k, false),
      None => {}
    }
  }

  // a catalog changed: rows in that channel (None = all) need new layouts
  fn relayout_where(&mut self, ch: Option<&str>) {
    self.look_changed();
    for t in &mut self.tabs {
      if ch.is_none_or(|c| *c == *t.name) {
        t.views().for_each(ChatView::relayout);
      }
    }
    self.box_moved();
    self.wake();
  }

  fn touch_sender(&mut self, id: u64) {
    let uid = id.to_string();
    for v in self.tabs.iter_mut().flat_map(Tab::views) {
      v.touch_sender(&uid);
    }
    self.box_moved();
    self.wake();
  }

  // an emote set, a block list or someone's own emotes changed with no keystroke: the box draws its
  // emotes by the same answers a send gives, so it is drawn again. it kept the old picture until the
  // next key, while enter shipped the new one
  fn box_moved(&mut self) {
    self.input_dirty |= !self.line.chips.is_empty();
  }

  // a paint or badge landed: redo only the lines whose name it dresses
  fn touch_paint(&mut self, id: &PaintId) {
    for v in self.tabs.iter_mut().flat_map(Tab::views) {
      v.touch_paint(id);
    }
    self.wake();
  }

  fn trim_soon(&mut self) {
    self.trim_at = Some(Instant::now() + TRIM_AFTER);
  }

  fn tabs_with(&self, p: Platform, key: &str) -> Vec<usize> {
    (0..self.tabs.len()).filter(|&i| self.tabs[i].sources.iter().any(|s| s.0 == p && *s.1 == *key)).collect()
  }

  fn touched(&mut self, i: usize) {
    if i == self.active {
      self.wake();
      return;
    }
    // the time of the newest line: a read of the tab on another client clears the dot only from after it
    self.tabs[i].unread_at = now_ms();
    if !self.tabs[i].unread {
      self.tabs[i].unread = true;
      self.bar_dirty = true;
      self.wake();
    }
  }
}

impl App {
  // makes the window and its pixel surface; false (and the app exits) when either can't be had
  fn open_window(&mut self, el: &ActiveEventLoop, size: winit::dpi::Size) -> bool {
    let Some(gfx) = self.new_gfx(el, size, None, mentions::TITLE) else {
      el.exit();
      return false;
    };
    self.dpi = gfx.window.scale_factor() as f32;
    self.res.set_scale(self.scale());
    let size = gfx.window.inner_size();
    self.gfx = Some(gfx);
    self.occluded = false;
    self.resize(size.width, size.height);
    true
  }

  // the loop's handle, which the screen reader's adapters send their events by
  pub fn set_proxy(&mut self, proxy: winit::event_loop::EventLoopProxy<NetEvent>) {
    self.proxy = Some(proxy);
  }
}

impl App {
  fn hover_flush(&mut self) {
    if !std::mem::take(&mut self.hover_dirty) {
      return;
    }
    self.menu_hover();
    self.tab_menu_hover();
    self.pop_hover();
    self.card_hover();
    self.screen_hover();
    self.form_hover_move();
    if self.tour.is_some() {
      self.wake();
    }
    self.bar_hover();
    self.picker_hover();
    self.cursor_sync();
    self.tip_hover();
    self.input_hover();
    self.jump_hover();
    self.pred_hover();
    self.refuse_hover();
    self.modbar_hover();
    self.chat_hover();
    self.hold_pointer();
    self.suggest_hover();
  }
}

impl ApplicationHandler<NetEvent> for App {
  fn resumed(&mut self, el: &ActiveEventLoop) {
    if self.gfx.is_some() {
      return;
    }
    crate::util::pump::start(el);
    let first = self.open_window(el, firstsize::fit(firstsize::screen(el)).into());
    if first {
      self.first_run();
    }
  }

  // a turn is what the compositor's socket is read for when it runs late (util/pump.rs)
  fn new_events(&mut self, _: &ActiveEventLoop, _: winit::event::StartCause) {
    crate::util::pump::turn();
  }

  fn exiting(&mut self, _: &ActiveEventLoop) {
    crate::util::pump::stop();
  }

  fn user_event(&mut self, el: &ActiveEventLoop, ev: NetEvent) {
    match ev {
      NetEvent::Raise(open) => self.raise(el, &open),
      NetEvent::Access(ev) => self.on_access(*ev),
      NetEvent::Clicked(c) => {
        self.raise(el, &[]);
        self.popup_clicked(c);
      }
      ev => self.on_net(ev),
    }
  }

  fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
    self.route_event(el, id, ev);
  }

  fn about_to_wait(&mut self, el: &ActiveEventLoop) {
    self.loop_idle(el);
  }
}

impl App {
  // one window's event, by the code that has only one window in mind
  fn main_event(&mut self, el: &ActiveEventLoop, ev: WindowEvent) {
    // anything but a move sees the hover state the pointer's last move implies
    if !matches!(ev, WindowEvent::CursorMoved { .. }) {
      self.hover_flush();
    }
    match ev {
      WindowEvent::CloseRequested => {
        self.pops_save();
        self.flush_to_disk();
        // the socket is another thread: a patch queued just now gets a moment to leave before the process ends
        if self.ui_state_flush() {
          std::thread::sleep(std::time::Duration::from_millis(250));
        }
        el.exit()
      }
      WindowEvent::Resized(s) => self.resize(s.width, s.height),
      WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
        self.dpi = scale_factor as f32;
        self.apply_scale();
      }
      WindowEvent::RedrawRequested => {
        let t = Instant::now();
        self.redraw();
        if self.prof {
          eprintln!("frame {:.3}ms img {}KB", t.elapsed().as_secs_f64() * 1e3, self.res.images.bytes() >> 10);
        }
      }
      WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
      WindowEvent::Focused(f) => self.on_window_focus(f),
      WindowEvent::Occluded(o) => {
        self.occluded = o;
        if !o {
          self.damage.expose = true;
          self.wake();
        }
      }
      WindowEvent::CursorMoved { position, .. } => {
        self.pointer_to(position.x as i32, position.y as i32);
      }
      WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => self.press(),
      WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => self.release(),
      WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => self.right_click(),
      WindowEvent::Ime(ev) => self.on_ime(ev),
      WindowEvent::DroppedFile(p) => self.upload_file(p),
      WindowEvent::CursorLeft { .. } => {
        self.hide_tip();
        if self.hover.tab.is_some() {
          self.hover.tab = None;
          self.tabcard_left();
          self.bar_dirty = true;
          self.wake();
        }
        self.modbar_leave();
        self.hold_leave();
        self.bar_leave();
      }
      WindowEvent::MouseWheel { delta, .. } => {
        self.hide_tip();
        let px = match delta {
          MouseScrollDelta::LineDelta(_, y) => (y * self.res.text.line_px * 3.0) as i32,
          MouseScrollDelta::PixelDelta(p) => p.y as i32,
        };
        let lines = match delta {
          MouseScrollDelta::LineDelta(_, y) => Some(y),
          MouseScrollDelta::PixelDelta(_) => None,
        };
        if self.zoom_wheel(lines, px as f32) || self.form.is_some() {
          return;
        }
        if self.menu_wheel(px) {
          return self.wake();
        }
        if self.screen.is_some() {
          self.screen_wheel(px);
        } else if self.img_view.is_some() {
          self.img_wheel(px);
        } else if self.picker.is_some() {
          self.picker_wheel(px);
        } else {
          self.scroll(px);
        }
      }
      WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.on_key_event(&event),
      _ => {}
    }
  }

  fn loop_idle(&mut self, el: &ActiveEventLoop) {
    self.hover_flush();
    self.sync_ime();
    self.pop_idle(el);
    self.ax_tick();
    self.say_store_notes();
    let now = Instant::now();
    if let Some(next) = self.flood
      && now >= next
    {
      let m = self.fake.message(now_ms());
      self.on_chat(FLOOD_TAB, Chat::Msg(m));
      // every 6th line is one of the kinds plain chat cannot make (fake::special)
      self.flood_n += 1;
      if self.flood_n.is_multiple_of(6) {
        for c in self.fake.special(now_ms(), self.flood_n / 6) {
          self.on_chat(FLOOD_TAB, c);
        }
      }
      self.flood = Some(now + FLOOD_EVERY);
    }
    if self.replay_due.is_some_and(|t| t <= now) {
      self.replay_tick();
    }
    if self.trim_at.is_some_and(|t| t <= now) {
      self.trim_at = None;
      crate::util::mem::trim();
    }
    // animations sleep while the window is hidden
    let anim = self.next_anim.filter(|_| !self.occluded);
    let anim_due = anim.is_some_and(|t| t <= now);
    if anim_due && self.anim_ask.is_none_or(|a| now >= a + wakes::FLOOR) {
      self.anim_ask = Some(now);
      self.wake();
    }
    self.pick_tick(now);
    if self.mute_due.is_some_and(|t| t <= now) {
      self.mute_tick();
    }
    if self.tag_due().is_some_and(|t| t <= now) {
      self.tag_fire();
    }
    if self.peek_due.is_some_and(|t| t <= now) {
      self.peek_fire();
    }
    if self.gifs.due().is_some_and(|t| t <= now) {
      self.gifs_tick(now);
    }
    self.omni_tick(now);
    if self.pick_due.is_some_and(|t| t <= now) {
      self.picker_search_tick();
    }
    if self.warm.due.is_some_and(|t| t <= now) {
      self.warm_tick();
    }
    if self.tabwarm.due.is_some_and(|t| t <= now) {
      self.tabwarm_tick();
    }
    if self.top_up_due().is_some_and(|t| t <= now) {
      self.top_up_tick();
    }
    if self.peek_due().is_some_and(|t| t <= now) {
      self.peek_tick();
    }
    if self.upd.due.is_some_and(|t| t <= now) {
      self.update_check();
    }
    if self.pace_due.is_some_and(|t| t <= now) {
      self.pace_tick();
    }
    self.waits_tick(now);
    if self.flash_due.is_some_and(|t| t <= now) {
      self.flash_tick();
    }
    if self.resend_due(now).is_some_and(|t| t <= now) {
      self.resend_tick(now_ms());
    }
    self.streamer_tick(now);
    self.notify_pace_tick(now);
    self.live_pace_tick(now);
    self.mentions_save_tick(now);
    if self.held.due().is_some_and(|t| t <= now) {
      self.held_tick();
    }
    self.hold_tick(now);
    // an upload of ours that failed (the mirror had not synced it yet) is asked for again on a short clock
    if self.res.images.own_due().is_some_and(|t| t <= now) {
      self.res.images.own_tick();
      self.wake();
    }
    if self.pred_bar.sec.is_some_and(|t| t <= now) {
      self.pred_second();
    }
    if self.lock_sec.is_some_and(|t| t <= now) {
      self.lock_second();
    }
    if self.pred_due(now).is_some_and(|t| t <= now) {
      self.pred_tick(now);
    }
    if self.following_due().is_some_and(|t| t <= now) {
      self.following_tick(now);
    }
    if self.live_due().is_some_and(|t| t <= now) {
      self.live_tick(now);
    }
    if self.crowd_due().is_some_and(|t| t <= now) {
      self.crowd_tick(now);
    }
    if self.modwatch_due().is_some_and(|t| t <= now) {
      self.modwatch_sweep();
    }
    if self.pushed_due().is_some_and(|t| t <= now) {
      self.pushed_tick(now);
    }
    if self.typing_due().is_some_and(|t| t <= now) {
      self.typing_tick(now);
    }
    self.ui_state_tick();
    if self.heat_due.is_some_and(|t| t <= now) {
      self.heat_due = None;
      self.bar_dirty = true;
      self.wake();
    }
    if self.feed_heat_due.is_some_and(|t| t <= now) {
      self.feed_heat_tick();
    }
    let wake = self.next_wake(now, anim, anim_due);
    el.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
  }
}

pub fn persist(channels: &[Box<str>]) {
  store::save_tabs(channels);
}

impl App {
  // a save that failed, a file set aside: said once, in the chat on screen
  fn say_store_notes(&mut self) {
    for note in store::take_notes() {
      self.say(note);
    }
  }
}
