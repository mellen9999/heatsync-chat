// all network io lives on one background thread running a current-thread tokio runtime.
// the ui talks to it through `Net` and hears back through winit user events
mod age;
pub mod auth;
mod avatars;
pub mod blocked;
pub mod bring;
pub mod browse;
pub(crate) mod catalog;
mod chan_emotes;
pub mod chantools;
mod cheermotes;
mod clip;
mod cosmetics;
mod crowd;
pub mod device;
mod devmod;
pub mod devtools;
pub mod devwhispers;
pub mod dmdel;
mod dmthreads;
pub mod dupe;
pub mod emote_ops;
mod eventsub;
pub mod followevents;
pub mod following;
pub mod followrows;
mod font;
mod global_emotes;
pub mod grant;
pub mod heatclick;
pub mod held;
pub mod hs_ws;
mod hsids;
pub mod http;
mod imgfetch;
pub mod import;
pub mod inventory;
pub mod irc;
mod joins;
mod kick;
mod kickdirect;
mod kickfollows;
mod kickleg;
mod kickroom;
mod kicksend;
mod lanes;
mod links;
mod live_dots;
pub mod livepicks;
pub mod marks;
pub mod modact;
pub mod modes;
mod modlogwatch;
pub mod modsuite;
pub mod modtools;
pub mod mrules;
pub mod mutes;
pub mod omni;
mod origin;
mod origins;
mod owner;
pub mod ownname;
mod personal;
pub mod pin;
pub mod pinact;
pub mod pred;
pub mod privacy;
mod pulse;
pub mod pushed;
pub mod readall;
mod recent;
pub mod relay;
mod replay;
pub(crate) mod retry;
mod roomname;
pub mod savedlocal;
mod senders;
mod sendline;
mod session;
pub mod seventv;
pub mod social;
pub mod standing;
pub mod tabcard;
pub mod tags;
pub mod ticketmint;
pub mod tickets;
mod title_room;
pub mod twclip;
mod twitch_sets;
pub mod update;
pub mod upload;
mod variants;
mod whispersend;
mod youtube;
pub(crate) mod ytdel;

use crate::i18n::{f, t};
use crate::model::ident;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Semaphore, mpsc};
use winit::event_loop::EventLoopProxy;

use crate::badges::{self, Source, TwitchSet, UserBadges};
use crate::emotes::{Leg, Provider, Set, providers};
use crate::heatsync::senders::Set as SenderSet;
use crate::images::{ImgId, decode};
use crate::model::message::{Message, Platform};
use irc::Chat;

pub const USER_AGENT: &str = concat!("heatsync-chat/", env!("CARGO_PKG_VERSION"));
pub const ORIGIN: &str = "https://heatsync.org";

impl From<accesskit_winit::Event> for NetEvent {
  fn from(e: accesskit_winit::Event) -> Self {
    NetEvent::Access(Box::new(e))
  }
}

pub enum NetEvent {
  Chat(Box<str>, Chat),
  // recent history for a freshly joined channel, oldest first
  Backfill(Box<str>, Vec<Chat>),
  Status(String),
  // lines that landed while a feed was down, fetched once it's back (twitch irc dropped, a youtube
  // subscription resumed): the app slots them in by time among what's shown and skips what it has
  CatchUp {
    platform: Platform,
    key: Box<str>,
    msgs: Vec<Message>,
  },
  // channel = None for globals
  Emotes(Option<Box<str>>, Provider, Set),
  // heatsync's flags on a twitch channel's 7tv / bttv / ffz emotes
  EmoteFlags(Box<str>, crate::emotes::providers::Flags),
  // heatsync's flags on the global 7tv / bttv / ffz emotes, off its catalog
  GlobalEmoteFlags(crate::emotes::providers::Flags),
  Image(ImgId, u32, Result<decode::Decoded, String>),
  TwitchBadges(Option<Box<str>>, TwitchSet),
  // a channel's own ffz mod / vip badge art
  FfzRoomBadges(Box<str>, TwitchSet),
  // a kick channel's subscriber art by months, keyed by kick slug
  KickBadges(Box<str>, Vec<(u32, Box<str>)>),
  // a kick channel's emotes (its own + kick's globals), by slug
  KickEmotes(Box<str>, Set),
  // a streamer's own heatsync emotes, by the channel a tab is
  OwnerEmotes(Leg, Set),
  // a went-live row's streamer's room (None = could not be read), by the streamer's channel
  TitleRoom(Leg, Option<crate::emotes::title::Room>),
  // a kick or youtube channel's third-party emotes, a set per provider asked
  LegEmotes(Leg, Vec<(Provider, Set)>),
  // kick/youtube lines relayed by heatsync, keyed by kick slug / youtube handle
  Relay {
    platform: Platform,
    key: Box<str>,
    msgs: Vec<Message>,
    history: bool,
  },
  // a youtube room's backlog as the relay sent it on subscribe: richer than the archive's copies of the same
  // lines (superchat amounts, member art, emoji), which it takes the place of where they already show
  Replay {
    key: Box<str>,
    msgs: Vec<Message>,
  },
  // a person removed from a relayed room: banned, or timed out (for how long, when the frame says), and by whom
  // when the frame names the moderator (cleaned, bounded; empty = unnamed)
  RelayClear {
    platform: Platform,
    key: Box<str>,
    login: Box<str>,
    penalty: crate::model::runs::Penalty,
    by: Box<str>,
  },
  // a ban or timeout lifted in a relayed room (kick's unban): the grey comes off their lines and one row says so,
  // "by <mod>" when the frame names the moderator (cleaned, bounded; empty = unnamed)
  RelayUnban {
    platform: Platform,
    key: Box<str>,
    login: Box<str>,
    by: Box<str>,
  },
  // the modes that just moved in a relayed room (kick's slow, followers-only, subs-only, emote-only): one row each,
  // in the words a twitch room's own mode change gets
  RelayModes {
    platform: Platform,
    key: Box<str>,
    sets: Vec<crate::model::modes::Set>,
  },
  // one line a mod deleted in a relayed room, by the id it arrived with (kick names no one)
  RelayDelete {
    platform: Platform,
    key: Box<str>,
    id: Box<str>,
  },
  // youtube lines a mod deleted (by id), or all a banned author said (by channel id)
  YtGone {
    key: Box<str>,
    gone: ytdel::Gone,
  },
  // a send on kick was refused for a reason that lasts, or went through (None): the box keeps saying why
  Lock(Platform, Box<str>, Option<crate::model::lock::Cause>),
  // a line that provably never went out (by its send id): its words go back in the box if it is empty
  Unsent(Box<str>),
  // a leg held back before it went anywhere: no login, or the login not checked yet (said once per send)
  NotSent(standing::Refusal),
  // a send leg answered that the account is not linked there (or needs linking again): not a refused line
  NeedsLink(Platform, Box<str>, String),
  // a heatsync send leg (kick, youtube) finished: its POST was taken or may have been (landed), or never went out
  Leg {
    send: Box<str>,
    platform: Platform,
    chan: Box<str>,
    landed: bool,
  },
  YtStatus {
    key: Box<str>,
    status: Box<str>,
  },
  // heatsync holds 50 rooms a socket and turned this one away: its tab says so (the key as the tab names it)
  RoomFull(Platform, Box<str>),
  // a twitch tab's publicly linked accounts: kick slug, youtube (handle, UC id)
  Links {
    tab: Box<str>,
    kick: Option<Box<str>>,
    yt: Option<(Box<str>, Option<Box<str>>)>,
  },
  UserBadges(Source, UserBadges),
  // heatsync inventories for twitch user ids
  // each sender's set, and the switches the answer was cut for (`include_*`)
  Senders(Vec<(u64, SenderSet)>, crate::heatsync::content::Cw),
  // what heatsync answered for a ticket
  Ticket(u32, tickets::Answer),
  // heatsync's refs for a twitch line (by its id), from the server's own copy of it
  HsRefs {
    chan: Box<str>,
    id: Box<str>,
    refs: Box<[crate::model::message::HsEmote]>,
  },
  // your own line, said on another device, as heatsync's copy of the room has it: held a moment, drawn only if the irc
  // socket never handed it over (app/own_copy.rs)
  HsOwn {
    chan: Box<str>,
    msg: Box<crate::model::message::Message>,
  },
  // a whisper or dm of yours said on the site or another device (`whisper:sent`, `dm:sent`): the person is named by
  // id alone, so the app draws it only where that person's conversation is already shown
  Echo(crate::model::whisper::Whisper),
  // a platform was linked or unlinked (or the socket came back): read the account again
  AccountChanged,
  SendersStale {
    ids: Vec<u64>,
    chans: Vec<Leg>,
    ver: Option<Box<str>>,
    removed: Option<Box<str>>,
  },
  // a chatter's app told a room we are in which emote a word of their line is (lowercase login): their
  // set is read again, and the pick is their line's (None: the emote is one this viewer keeps hidden)
  SenderUsed(Box<str>, Option<crate::model::message::HsEmote>),
  // logged in as / logged out
  Me(Option<auth::Me>),
  // a sign-in is waiting on the browser (esc gives it up) / is not any more
  LoginWait(bool),
  // a platform sign-in kept only for sending (no heatsync account): who it is, or None once it is gone
  Grant(Platform, Option<Box<str>>),
  // the server's blocked-emote hashes for this login
  BlockedHashes(Vec<Box<str>>),
  // your favorite emotes as the account holds them: at login, or pinned on another of your clients
  Favorites(Vec<crate::emotes::favorites::Fav>),
  // the account answered a pin or an unpin made here (a refusal is followed by its own list)
  FavoritesSaved(bool), // the account answered a write: true = it took it
  // your twitch sub emotes (empty: none, or logged out)
  SubEmotes(crate::emotes::Set),
  // the same, read off twitch for the twitch login chat runs on, account or none (net/twitch_sets.rs)
  TwitchSubEmotes(crate::emotes::Set),
  // a twitch room's follower emotes for you (empty: it holds none), by the tab's channel
  FollowerEmotes {
    room: Box<str>,
    set: crate::emotes::Set,
  },
  // the account refused a block or an unblock made here: the app takes the local change back. the line that
  // says so already went out as a status line
  EmoteUndone {
    block: bool,
    name: Box<str>,
    hashes: Vec<String>,
  },
  // a twitch room's cheermote art (None: nothing usable came, ask again later)
  Cheermotes {
    room: Box<str>,
    art: Option<crate::model::cheermotes::Art>,
  },
  // a twitch moderator's action in a room you moderate, with the moderator named (the mod log watch)
  ModActor(crate::model::modactor::Named),
  // a channel's community mutes (None: the ask failed, keep what was held)
  Crowd {
    platform: crate::model::message::Platform,
    room: Box<str>,
    names: Option<std::collections::HashSet<Box<str>>>,
  },
  // holiday emotes first: what the route said of the names asked (a name it left out is not here)
  Variants {
    season: crate::law::Season,
    found: Vec<(Box<str>, Option<crate::model::season_variants::Variant>)>,
  },
  // our own heatsync inventory changed (an add, or a removal of `removed`): refetch it
  Inventory {
    removed: Option<Box<str>>,
  },
  // `emotes:ver`, right after every connect: the account's emote-set counter (None = the server could not read it)
  EmoteVer(Option<u64>),
  // the set counters a batch read came back with (`vers`, by twitch id): the one that is yours is held from that answer
  SetVers(Vec<(u64, u64)>),
  // the emotes kept on this device were brought into the account: what is left here, and what to say
  Brought(bring::Brought),
  // the clipboard's text for `/emotes load`, or why it could not say
  PastedCode(Result<String, String>),
  // the same for the theme row's p
  PastedTheme(Result<String, String>),
  // the inventory screen's ask answered, or why not
  Inv {
    op: inventory::Op,
    res: Result<inventory::Got, String>,
  },
  Upload(upload::Upload),
  // what the clipboard held when asked (the key's target: the picker's search box or the line), or why
  // it couldn't say
  Pasted {
    to_picker: bool,
    got: Result<crate::util::clip::Paste, String>,
  },
  // the font a family name means, or why there is none (as a sentence); `asked` is the name it answers
  Font {
    asked: Box<str>,
    found: Result<crate::util::font::Found, String>,
  },
  // a second launch asked this window to come forward, with any channels it was given
  Raise(Vec<Box<str>>),
  // a click on a desktop popup: bring the window up at what it was about
  Clicked(crate::util::notify::Click),
  // a screen reader connected, left or asked for something (a11y::win)
  Access(Box<accesskit_winit::Event>),
  // a chatter's picture url (None = none found)
  Avatar(Platform, Box<str>, Option<Box<str>>),
  // a shared-chat room's channel name by its number (None = twitch knows no such room)
  RoomLogin(Box<str>, Option<Box<str>>),
  // 7tv paints + badges for twitch ids (None = wears nothing)
  Cosmetics(Vec<(crate::cosmetics::id::PaintId, Option<crate::cosmetics::Cosmetic>)>),
  // 7tv says this twitch user's cosmetics changed: ask again
  CosmeticsStale(crate::cosmetics::id::PaintId),
  // chatters' heat by login (an answer, or the server's push)
  Heat(Vec<(Box<str>, u32)>),
  // chatters' sub flair by twitch id (None = wears none)
  Flair(Vec<(u64, Option<crate::badges::Badge>)>),
  // heatsync says these twitch ids changed their paint: ask again
  CosmeticsChanged(Vec<crate::cosmetics::id::PaintId>),
  // a live edit of a channel's 7tv emote set
  EmoteDelta(Box<str>, crate::emotes::live::Delta),
  // 7tv personal emotes: who owns which set, a set read whole, a live edit of one
  Personal(crate::emotes::personal::Ev),
  // a channel's pinned line was set or cleared (None)
  Pin {
    platform: Platform,
    key: Box<str>,
    pin: Option<crate::model::pin::Pin>,
  },
  // went live / offline / switched game, already paired and de-duplicated
  Stream(crate::model::stream_events::Line),
  // `follow:history`: switched / offline lines of the last 15 min with their own times, oldest first
  StreamHistory(Vec<(i64, crate::model::stream_events::Line)>),
  // something you sent through heatsync.org, by its words (`chat:origin_broadcast`)
  Origin(Box<str>),
  // the picture of a twitch gif-keyboard line, by message id (`chat:gif`, model::chatgif)
  Gif(Box<crate::model::chatgif::Frame>),
  // a sender's picked emotes for a line, by message id (`chat:refs`, net::livepicks)
  Picks(Box<livepicks::Frame>),
  // lines heatsync says went through heatsync, by message id with their send ids (the room's seed, or one push)
  // a heatsync socket came back after a drop: what it missed is re-read
  HsUp,
  HsOrigin {
    platform: Platform,
    key: Box<str>,
    ids: Vec<crate::model::hsorigin::Named>,
  },
  // a chat-rate spike in a channel (text ready to show)
  Moment {
    platform: Platform,
    key: Box<str>,
    text: Box<str>,
  },
  // twitch whispers: one pushed live, or the history read when the tab first opened
  // `epoch` tags a history read with the login it was asked under (live pushes carry none)
  // where each conversation's older messages start, with every history read (the first, and each older
  // page): replaces the last list. sent before the `Whispers` it came with
  WhisperPagers {
    epoch: u32,
    pagers: Vec<crate::model::whisper::Pager>,
  },
  Whispers {
    items: Vec<crate::model::whisper::Whisper>,
    live: bool,
    epoch: Option<u32>,
  },
  // a send settled: who it went to (resolved), or why not
  // the feed: a page, why it failed (http status, 0 = no answer), a thread, a vote or a post settling,
  // and a post pushed live
  Feed(social::Page),
  FeedFailed {
    status: u16,
    view: crate::model::feed::View,
  },
  // the pinned tab's posts, or the http status (0 = no answer) that said why not
  Pinned(Result<Vec<crate::model::post::Post>, u16>),
  // your saved posts: was it a later page (a cursor was handed back), and the page or the http status
  Saved(bool, Result<crate::model::saved::Page, u16>),
  // signed out: saved posts the public read says are gone (their ids leave the device's list)
  SavedGone(Vec<Box<str>>),
  // the saved posts kept on this device that a login moved to the account (their ids leave the list)
  SavedMerged(Vec<Box<str>>),
  Thread {
    id: Box<str>,
    res: Result<(crate::model::post::Post, Vec<crate::model::post::Post>), u16>,
  },
  Media {
    id: Box<str>,
    res: Result<Box<[crate::model::post::Media]>, u16>,
  },
  // a release newer than this one is out
  Update(update::Release),
  // the install finished (restart now) or said why not
  Updated(Result<(), String>),
  Voted {
    id: Box<str>,
    res: Result<(bool, Option<u32>), u16>,
  },
  // a reaction press settled (`on` = what was asked); ok = whether the server added it
  Reacted {
    id: Box<str>,
    emote: u64,
    on: bool,
    res: Result<bool, u16>,
  },
  // a live reaction on a post of the thread open (ws `reaction:added` / `reaction:removed`), checked
  Reaction(crate::model::reaction::Frame),
  // a live vote on one (ws `vote:updated`): the post's heat, absolute
  PostHeat {
    id: Box<str>,
    heat: u32,
  },
  // who this socket is signed in as (ws `authenticated`): our own reaction frames are told apart by it
  HsUser(Box<str>),
  // a bookmark settled (`on` = what was asked), the check of which posts are bookmarked, an edit and a
  // delete of your own post settling
  Bookmarked {
    id: Box<str>,
    on: bool,
    res: Result<(), u16>,
  },
  Marks {
    ids: Vec<Box<str>>,
    res: Result<Vec<(Box<str>, bool)>, u16>,
  },
  Edited {
    id: Box<str>,
    res: Result<Box<str>, u16>,
  },
  Deleted {
    id: Box<str>,
    res: Result<(), u16>,
  },
  // a report of someone's post settled (the status when refused)
  Reported {
    res: Result<(), u16>,
  },
  // you last looked at a tab at `at` (here at login, or on another client since)
  Seen {
    surface: crate::model::unseen::Surface,
    at: i64,
  },
  // a heatsync notification for you (ws `notification:new`), checked
  Notif(crate::model::inbox::Item),
  // your settings as the account holds them (only the keys the window maps)
  UiState(crate::model::sync::Inbound),
  // the heatsync socket is signed in (or is not, again)
  HsAuth(bool),
  // the account's tab list (ws `multichat:config`), checked; the app applies the rev gate
  TabSync(crate::model::tabsync::Frame),
  // `key` = the key to the post, handed back for a post made signed out (model::postkeys)
  Posted {
    res: Result<crate::model::post::Post, u16>,
    key: Option<Box<str>>,
  },
  // a page of the chat-log viewer, or the http status that said why not (0 = no answer); `epoch` names the ask
  Vod {
    id: Box<str>,
    res: Result<crate::model::replay::Vod, u16>,
  },
  // five minutes of a replay's chat; None = not read, ask again
  VodChat {
    epoch: u32,
    bucket: i64,
    res: Option<crate::model::replay::Bucket>,
  },
  Logs {
    epoch: u32,
    res: Result<crate::model::logs::Page, u16>,
  },
  // the gifs tab's answer to the search `q` asked under `epoch`, or the http status that said why not
  Gifs {
    epoch: u32,
    q: Box<str>,
    res: Result<crate::model::gifs::Page, crate::model::gifs::Fail>,
  },
  FeedLive(crate::model::post::Post),
  // the heatsync names you follow (lowercase)
  FollowedUsers(Vec<Box<str>>),
  // a new archive line for the person whose logs are open (`user-log`'s `data`, unchecked: logs::parse_row reads it)
  UserLog(Box<serde_json::Value>),
  // lines that left the logs of a person (`user-log:removed`)
  UserLogGone(crate::model::logs::Removal),
  // a profile's data changed (`profile:updated`, to `feed:author:<id>`): their heatsync user id
  ProfileUpdated(Box<str>),
  // a mod panel was saved on one of this account's copies of it (`mod:panel-changed`)
  ModPanel(pushed::Panel),
  // your note on this heatsync user changed on another copy (`you:changed` for `notes`): their user id
  NoteChanged(Box<str>),
  // tab-complete's catalog search: one page from 7tv, ffz and bttv (None = that one failed or wasn't asked), tagged
  // with the ask it answers
  Catalog {
    epoch: u32,
    stv: Option<crate::model::catalog::Page>,
    ffz: Option<crate::model::catalog::Page>,
    bttv: Option<crate::model::catalog::Page>,
  },
  // a warm ask's answer (it comes back even when nothing was found): the word and its first page from each
  Warmed(catalog::Warmed),
  // the emote picker's catalog search: one page from 7tv, bttv, ffz and heatsync (None = failed or not asked)
  PickerSearch {
    epoch: u32,
    pages: [Option<crate::model::catalog::Page>; 4],
  },
  // followed streamers' twitch colors (lowercase login, rgb)
  FollowColors(Vec<(Box<str>, u32)>),
  // your mute / block lists on heatsync, read after a login
  Lists(mutes::Lists),
  // a mute changed on another device
  MuteSync(mutes::Sync),
  // heatsync pushes ("this changed"), already checked (net/pushed.rs)
  // a name's heatsync colour
  ProfileColor(pushed::ProfileColor),
  // a feed post another person's action took away / rewrote / renumbered / moderated
  PostHidden(Box<str>),
  // the post is deleted: its chat copy empties to "message deleted" where it stands
  PostDeleted(Box<str>),
  PostEdited(pushed::Edit),
  PostMeta(pushed::Meta),
  PostModerated(Box<str>, pushed::Mod),
  // a post bookmarked / un-bookmarked on another device
  Bookmark(Box<str>, bool),
  // a channel tab was read at `at` (on another client, or the account's own record of it)
  TabSeen(Box<str>, i64),
  // an admin restored a hidden post
  PostUnhidden(Box<str>),
  // an admin pinned (true) or unpinned a feed post: the pinned list is stale
  PinMoved(Box<str>, bool),
  // your vote on a post moved on another device
  VoteMine(Box<str>, bool),
  // the account's unread notification count after a look elsewhere
  Unread(u32),
  // your plus moved: ask again how you look
  PlusMoved,
  // the account's word on age (the settings read at login): holds the 18+ yes / is under 18 or unverifiable (true)
  AgeKnown,
  AgeBlocked(bool),
  // the read of that word failed or left it out: the last word kept for the account, else off for the session
  AgeUnknown,
  // the account's answer to a 18+ yes: taken, or why not
  AgeVerified(Result<(), Box<str>>),
  // the account's flagged-content switches, each half as said (ws `user_settings:update`, or the read at login), checked
  ContentPrefs(Vec<(crate::heatsync::content::Cat, crate::heatsync::content::Half, bool)>),
  // the follows / blocked emotes / blocks changed on another device: read them again
  Refetch(crate::model::livegate::Ask),
  // your mention rules answered: the list, or a change made / why not
  MentionRules(Result<mrules::Got, mrules::Fail>),
  // the server saw a line match one of your mention rules
  RuleHit(crate::model::mrules::Hit),
  // a user card's facts (or why not: http status, 0 = no answer)
  Card {
    platform: Platform,
    login: Box<str>,
    res: Result<crate::model::card::Info, u16>,
  },
  // a note upload to heatsync settled: the text sent, and whether it took
  NoteSaved {
    platform: Platform,
    login: Box<str>,
    text: String,
    ok: bool,
  },
  // a mod action settled
  ModDone(Box<modact::Done>),
  // a twitch clip from the card's `clip` row settled (the card's person)
  Clip {
    login: Box<str>,
    res: Result<twclip::Made, twclip::Fail>,
  },
  // a /nuke settled
  NukeDone(Box<modact::NukeDone>),
  // a pin / unpin for everyone settled
  PinDone(Box<pinact::Done>),
  // a link's preview (None: nothing to show)
  Preview(Box<str>, Option<crate::model::preview::Preview>),
  // someone's pronouns (by twitch id): Ok(words or none set), Err = no answer
  Pronouns(u64, Result<Option<Box<str>>, ()>),
  // automod held a message in a room you moderate / a hold settled (any mod, or twitch's hour ran out)
  Held(Box<crate::model::held::Hold>),
  HeldEnd {
    chan: Box<str>,
    id: Box<str>,
    end: crate::model::held::End,
  },
  // the room's automod watch answered: what twitch still holds there
  HeldWatched {
    chan: Box<str>,
    res: Result<Vec<crate::model::held::Hold>, held::Fail>,
  },
  // an allow / deny settled
  HeldActed {
    chan: Box<str>,
    id: Box<str>,
    allow: bool,
    res: Result<(), held::Fail>,
  },
  // a #tag's hover card: Ok(None) = heatsync doesn't know it, Err = no answer
  TagCard(Box<str>, Result<Option<crate::model::tagcard::Card>, ()>),
  // who you follow is live: the full answer from heatsync, the socket's catch-up on sign-in (adds only),
  // and one go-live / game switch / sign-off of a followed channel
  Following(Result<Vec<crate::model::following::Live>, following::Fail>),
  // how many people the account follows, with every full answer (None: the server did not say). 0 is
  // "follows nobody yet", which wants a way to follow, not a wait
  FollowCount(Option<u64>),
  // your twitch follows for /import
  Import(Result<import::Got, import::Fail>),
  // which of those twitch people have a heatsync account (twitch id, login); `whole` = every call was answered
  HsPeople {
    found: Vec<(Box<str>, Box<str>)>,
    whole: bool,
  },
  // a send-only sign-in is over: given or not (a given one ends its platform's "allow everything" row in ctrl-l)
  DeviceAsk {
    platform: Platform,
    ok: bool,
  },
  // one live-status answer: per platform, the channels asked and who of them is live (None: no answer)
  LiveDots {
    twitch: (crate::model::live_dots::Names, Option<crate::model::live_dots::Names>),
    kick: (crate::model::live_dots::Names, Option<crate::model::live_dots::Names>),
    youtube: (crate::model::live_dots::Names, Option<crate::model::live_dots::Names>),
    facts: crate::model::live_dots::Facts, // the games it named, for a tab's rows with no login
  },
  // twitch is being read for this device's follows (a twitch sign-in, no heatsync login): the followed list's own
  // poll leaves twitch to it
  FollowRows(bool),
  // the twitch sign-in held is older than the one login (it lacks some of its permissions): asked once, in the browser
  NeedsMore,
  // twitch's own socket carries this device's whispers (a twitch sign-in, no heatsync login), or cannot yet: the
  // sign-in lacks the permission
  DeviceWhispers(devwhispers::Dev),
  FollowSnapshot(Vec<crate::model::following::Live>),
  FollowChange(crate::model::following::Change),
  // a room's blocked terms answered (by twitch room id)
  Blocked {
    room: Box<str>,
    res: Result<blocked::Got, blocked::Fail>,
  },
  // a chat mode change settled (twitch login)
  ModesDone {
    chan: Box<str>,
    set: crate::model::modes::Set,
    res: Result<(), modact::Fail>,
  },
  // one channel of a tab's card answered (None = no answer)
  TabCard(Platform, Box<str>, Option<crate::model::tabcard::Info>),
  // a twitch channel's stream for /status (None = no answer)
  StreamInfo {
    chan: Box<str>,
    info: Option<crate::model::status::Info>,
  },
  // a kick channel's answer to "is it a streamer" (None = kick did not say), for a tab leg nobody typed
  KickLeg {
    slug: Box<str>,
    streamer: Option<bool>,
  },
  // a twitch channel's prediction (Err = no sensible answer)
  Pred {
    chan: Box<str>,
    res: Result<Option<crate::model::pred::Pred>, ()>,
  },
  // a /warn, /shoutout or /shield settled (Ok(Some(on)) = shield mode now)
  Suite {
    chan: Box<str>,
    cmd: crate::model::modsuite::Cmd,
    res: Result<Option<bool>, blocked::Fail>,
  },
  // an /announce, /vip, /mod, /color, /poll or /prediction settled
  Chan {
    chan: Box<str>,
    cmd: crate::model::chantools::Cmd,
    res: Result<chantools::Done, chantools::Oops>,
  },
  // the mod tools screen's answer (by twitch login)
  Tools {
    chan: Box<str>,
    res: Result<modtools::Got, blocked::Fail>,
  },
  // a heatsync follow / unfollow settled
  Followed {
    platform: crate::model::message::Platform,
    login: Box<str>,
    want: bool,
    res: Result<(), social::FollowFail>,
  },
  // signed out: the heatsync id a follow is kept under on this device (Err = no account behind the name)
  FollowId {
    platform: crate::model::message::Platform,
    login: Box<str>,
    id: Result<Box<str>, social::FollowFail>,
  },
  // the follows kept on this device that a login moved to the account (their ids leave the list)
  FollowsMerged(Vec<Box<str>>),
  // `/kickfollows` settled: signed out the (id, name) pairs to keep on this device; signed in the number followed
  // on the account. `watch` are names heatsync has no account for, kept by name; `had` were there already, `missed` could not be added
  KickFollows {
    found: Vec<(Box<str>, Box<str>)>,
    watch: Vec<Box<str>>,
    followed: usize,
    had: usize,
    missed: usize,
  },
  WhisperSent {
    key: u64,
    res: Result<crate::model::whisper::Who, crate::model::whisper::Fail>,
  },
  // the follow event lists: the checklist's answers and the row menu's hide
  FollowEvents(Result<followevents::Got, followevents::Fail>),
  // the account's privacy switches: the read, and a write's answer
  Privacy(Result<privacy::Got, privacy::Fail>),
  // the said-your-name list: the read
  OwnName(Result<crate::model::ownname::View, ownname::Fail>),
  // /readall: every dm and whisper marked read on the account
  ReadAll(Result<(), readall::Fail>),
  // the tags followed on this device that a login moved to the account (they leave the device list)
  TagsMerged(Vec<Box<str>>),
  // /tag, /untag, /tags: the account's followed feed tags, the ask and its answer (the list, empty for a write)
  Tags {
    op: tags::Op,
    res: Result<Vec<String>, tags::Fail>,
  },
  // a list of the site read for the browse screen: the ask's number, then its rows or the status that said why not
  Browse {
    id: u32,
    res: Result<browse::Got, u16>,
  },
  // ctrl+k search read from the site: the ask's number, then its groups or the status that said why not
  Omni {
    id: u32,
    res: Result<Vec<crate::model::omni::Group>, u16>,
  },
  // heatsync stored a dm of ours: the row `key` is that dm (digits), so it can be taken back
  DmStored {
    key: u64,
    id: Box<str>,
  },
  // our delete of a dm (digits) settled
  DmDeleted {
    id: Box<str>,
    res: Result<(), dmdel::Fail>,
  },
  // a dm was taken down by one of its two people, on any client (`dm:message-deleted`): its key in the list
  DmGone(Box<str>),
  // someone is typing a dm (`dm:typing`): the thread and their user id
  DmTyping {
    thread: Box<str>,
    user: Box<str>,
  },
  // a dm told by the thread store (`dm:message`): the site's dm page, or any thread you are in
  ThreadDm(Box<crate::model::dmplace::ThreadDm>),
  // the account's dm threads, one-to-one or group, by thread id, and how many lines the account counts unread
  DmThreads {
    list: Vec<(Box<str>, crate::model::dmplace::Place)>,
    unread: u64,
  },
  // what happened while the app was closed: heatsync notices and what your alerts caught
  Away {
    items: Vec<crate::model::inbox::Item>,
    hits: Vec<(u64, i64, crate::model::mrules::Hit)>,
  },
  // dms were read on another device or the site: everything (`inbox:read`), or one thread (`dm:read`)
  DmRead {
    all: bool,
  },
}

// event sink back to the ui. false = the ui is gone
#[derive(Clone)]
pub enum Out {
  Win(EventLoopProxy<NetEvent>),
  // the live probes read events off a plain channel: no event loop, no display
  #[cfg(test)]
  Pipe(std::sync::mpsc::Sender<NetEvent>),
}

impl Out {
  pub fn chat(&self, ch: Box<str>, ev: Chat) -> bool {
    self.send(NetEvent::Chat(ch, ev))
  }

  pub fn send(&self, ev: NetEvent) -> bool {
    match self {
      Out::Win(p) => p.send_event(ev).is_ok(),
      #[cfg(test)]
      Out::Pipe(p) => p.send(ev).is_ok(),
    }
  }

  pub fn status(&self, s: impl Into<String>) {
    self.send(NetEvent::Status(s.into()));
  }
}

// exponential, capped at 60s, ±20% jitter so a fleet of clients doesn't stampede
pub fn backoff(attempt: u32) -> Duration {
  let base = 2f64.powi(attempt.min(6) as i32).min(60.0);
  let jitter = 0.8 + 0.4 * (crate::util::time::now_ms() % 1000) as f64 / 1000.0;
  Duration::from_secs_f64(base * jitter)
}

// a wait in whole seconds for a status line ("trying again in 8s"), never "0s"
pub fn secs(d: Duration) -> u64 {
  d.as_secs_f64().round().max(1.0) as u64
}

// say a connection is down and when it's tried again: the first few times, then every fifth, so an
// outage is a few lines in the chat, not a wall of them
pub fn retrying(out: &Out, why: &str, attempt: u32, wait: Duration) {
  if attempt <= 3 || attempt.is_multiple_of(5) {
    out.status(f("net1.retrying", &[("why", why), ("secs", &secs(wait).to_string())]));
  }
}

// the line being answered: its platform and channel, its message id, and @nick + its words for our own echo
#[derive(Clone)]
pub struct Reply {
  // the platform the line came from: only its own leg threads the reply
  pub platform: Platform,
  // its channel: in a tab that reads several channels of a platform the reply goes to this one alone
  pub chan: Box<str>,
  pub id: Box<str>,
  pub nick: Box<str>,
  pub text: Box<str>,
}

pub enum Cmd {
  Join(Box<str>),
  // a twitch tab you just made: ask once for the kick/youtube its owner linked. never on a join, or a leg you
  // took off comes back every time the tab is joined again
  Links(Box<str>),
  Part(Box<str>),
  // roomstate told us the channel's twitch id: fetch its 7tv/bttv/ffz sets
  Room(Box<str>, Box<str>),
  Image(ImgId, Box<str>, u32),
  // heatsync relay rooms
  Hs(hs_ws::Cmd),
  Filed(Box<str>, Box<str>, Box<str>), // your twitch echo's real id, filed under its send: (room, message id, send id)
  // read a room's heatsync-origin ids again
  Seed(Platform, Box<str>),
  // recent history for a relayed source: (platform, routing key, archive key)
  Backfill(Platform, Box<str>, Box<str>),
  // twitch user id → their heatsync inventory (version set after a ws invalidation)
  Sender(u64, Option<Box<str>>),
  // an emote ticket a line carried (net::dupe::ticket): its pictures are asked of heatsync, no login
  Ticket(u32),
  // the picks of a send with no heatsync login, filed for a ticket its lines carry (net::ticketmint)
  Mint(ticketmint::Ask),
  // read (true) or stop reading (false) a channel's streamer's own heatsync emotes
  Owner(Leg, bool),
  // read a went-live row's streamer's room, once (a title's emotes)
  TitleRoom(Leg),
  // read (true) or stop reading (false) a kick or youtube channel's 7tv and bttv emotes
  LegEmotes(Leg, bool),
  // sign in with this platform
  Login(auth::Provider),
  Link(auth::Provider),
  // sign in with a platform only to send chat there: no heatsync account, the token stays on this machine
  DeviceLogin(auth::Provider, bool),
  // the same sign-in again, this time also reading who you follow (for the went-live rows), nothing imported
  DeviceFollowRows,
  // end that sign-in for a platform (twitch's token is revoked there too)
  DeviceLogout(Platform),
  // give up the sign-in that's waiting on the browser
  CancelLogin,
  // link youtube again, this time also asking to post chat as the user (the opt-in)
  AllowYoutubePosting,
  Logout,
  // a video or a stream to mpv (or the browser); mpv's failure comes back as a status line
  Play(Box<str>),
  // a link's preview, from heatsync's resolver
  Preview(Box<str>),
  // someone's pronouns through heatsync's proxy, by twitch user id
  Pronouns(u64),
  // automod holds: watch a room you moderate, allow / deny one
  Held(held::Cmd),
  // a #tag's hover card (signed in: whether you follow it)
  TagCard(Box<str>),
  // who you follow that is live (heatsync); signed out, the follows kept on this device (by id) are the ones read. the
  // channels kept by name only (model::localwatch) are read in either case
  Following(Vec<Box<str>>, Vec<(Platform, Box<str>)>),
  // your twitch follows, the live ones marked (heatsync): /import
  Import,
  // which of these twitch people (id, login) have a heatsync account: public, no login sent
  HsPeople(Vec<(Box<str>, Box<str>)>),
  // is each of these open twitch / kick channels live (the tab's red dot)
  LiveDots(Vec<Box<str>>, Vec<Box<str>>, Vec<Box<str>>),
  // a room's blocked terms (by twitch room id): list, add, remove
  Blocked(Box<str>, blocked::Op),
  // set a twitch room's chat mode (by login)
  Modes(Box<str>, crate::model::modes::Set),
  // the channels a tab reads, for its hover card
  TabCard(Vec<(Platform, Box<str>)>),
  // a twitch channel's stream, for /status
  StreamInfo(Box<str>),
  // is this kick channel a streamer (a tab's guessed kick leg)
  KickLeg(Box<str>),
  // a twitch channel's prediction, for the banner and /predictions
  Pred(Box<str>),
  // twitch's mod suite in a room (by login): warn, shoutout, shield mode
  Suite(Box<str>, crate::model::modsuite::Cmd),
  // announce, roles, color, polls and predictions (the room by login; empty for your color)
  Chan(Box<str>, crate::model::chantools::Cmd),
  // the mod tools screen: load, shield, an unban request, an automod level
  Tools(Box<str>, modtools::Op),
  Emote(emote_ops::EmoteCmd),
  // holiday emotes first: the season's own picture of these names (at most 100)
  Variants(crate::law::Season, Vec<Box<str>>),
  // a twitch room's cheermote art
  Cheermotes(Box<str>),
  // keep heatsync's mod log watch alive for a twitch room (its id) you moderate
  ModLogWatch(Box<str>),
  // a twitch or kick channel's community mutes, at this threshold
  Crowd(crate::model::message::Platform, Box<str>, u32),
  // the inventory screen: list, rename, move, remove, undo, restore, sets, share, import
  Inventory(inventory::Op),
  // bring the emotes kept on this device into the account (after the person said yes)
  Bring(Vec<crate::emotes::list::Entry>),
  // search the 7tv / ffz / bttv catalogs for tab-complete: the word, the ask's number, which page, from whom
  Catalog { q: Box<str>, epoch: u32, page: u32, stv: bool, ffz: bool, bttv: bool },
  // the same search for the word under the caret once typing rests: the tab that comes finds it (answered by `Warmed`)
  CatalogWarm(Box<str>),
  // the picker's: the same catalogs plus heatsync's directory ([7tv, bttv, ffz, hs] = which to ask)
  PickerSearch { q: Box<str>, epoch: u32, page: u32, ask: [bool; 4] },
  // upload this file / ask a file dialog for one, then upload it
  Upload(std::path::PathBuf),
  // tab-complete a path in the upload prompt, off the ui thread; `seq` tells the answer from an old one
  Complete { seq: u64, input: String, home: Option<String> },
  // a pasted picture: its own bytes (png, jpeg, webp or gif), checked like any upload
  Picture(Vec<u8>),
  // copy this to the clipboard and say `done` (empty = nothing); paste: read it, and say where for
  Copy { text: String, done: String },
  // the same text on the primary selection (a mouse selection), with no status line
  Primary(String),
  Paste { to_picker: bool },
  // read the clipboard as an emote list code (`/emotes load`)
  PasteCode,
  // read the clipboard as a theme code (p on the theme row)
  PasteTheme,
  // which installed font a family name means (fc-match, off the ui thread)
  Font(Box<str>),
  Pick,
  // a chatter's picture
  Avatar(Platform, Box<str>),
  // a shared-chat room's channel name, by its number
  RoomLogin(Box<str>),
  // chatters' 7tv paints + badges
  Cosmetics(crate::cosmetics::id::PaintId),
  // a chatter's heat badge or sub flair
  Mark(marks::Ask),
  // our own twitch id, for watching our own 7tv cosmetics
  SevenTvMe(Option<u64>),
  // 7tv personal emotes: None = off, else the twitch room ids of the open channels. no id of ours goes
  SevenTvPersonal(Option<Vec<u64>>),
  // personal sets to read whole
  PersonalSets(Vec<Box<str>>),
  // `send`: one id for every leg of one line (`hsc-<ms>`), the same the origin tag carries, so heatsync ties
  // the kick leg to the twitch one (twitch's leg goes by irc, which carries no id)
  Send { platform: Platform, chan: Box<str>, text: String, reply: Option<Reply>, send: Option<Box<str>> },
  // read the account again (heatsync said it changed)
  Recheck,
  // a 401 from heatsync while signed in: the login is checked (once a minute at most)
  Unauthorized,
  // whispers and feed calls bound to the login
  Social(social::Cmd),
  // a newer release: look, or install it
  Update(update::Cmd),
  // log in again asking for one more permission pack (twitch whispers, mod)
  Relink(&'static str),
  // a ban, timeout, delete… in a room we moderate
  Mod(modact::Req),
  // a clip of this twitch channel (the card's person, then the channel)
  Clip(Box<str>, Box<str>),
  // /nuke's deletes (paced), with the term for the summary
  Nuke(Vec<modact::Req>, String),
  // pin a line for everyone / clear the room's pin
  Pin(pinact::Op),
  // your mute list changed (synced while logged in)
  Mute(mutes::Op),
  // read the mute and block lists again (`user:blocked` / `user:unblocked`)
  Lists,
}

const IMAGE_FETCHES: usize = 6;
const POOL_IDLE: usize = 4;
const POOL_IDLE_FOR: Duration = Duration::from_secs(30);
const MAX_PREVIEW: usize = 64 << 10;
// the proxy's answer for one id is a few dozen bytes
const MAX_PRONOUNS: usize = 4 << 10;

// ask heatsync what a link is: its resolver, or its archive for a chat-log permalink (ext
// fetch_embed_resolve / logEmbed: no login, 6s, a small answer)
async fn preview(http: reqwest::Client, url: Box<str>, out: Out) {
  let res = http.get(crate::model::preview::ask(&url)).timeout(Duration::from_secs(6)).send().await;
  let p = http::capped(res, MAX_PREVIEW)
    .await
    .ok()
    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    .and_then(|v| crate::model::preview::parse(&url, &v));
  out.send(NetEvent::Preview(url, p));
}

const MAX_TAG_CARD: usize = 4 * 1024;

// a #tag's hover card (ext tag-card.js): GET /api/tags/:tag/card, with the token when signed in (the
// answer then says whether you follow it). 404 = an unknown tag, an answer too
pub(crate) async fn tag_card(http: reqwest::Client, token: Option<String>, tag: Box<str>, out: Out) {
  let ok = (2..=30).contains(&tag.len()) && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
  let res = if !ok {
    Ok(None)
  } else {
    let mut req =
      http.get(format!("{ORIGIN}/api/tags/{}/card", tag.to_ascii_lowercase())).timeout(Duration::from_secs(6));
    if let Some(t) = &token {
      req = req.bearer_auth(t);
    }
    match req.send().await {
      Ok(r) if r.status().as_u16() == 404 => Ok(None),
      r => http::capped(r, MAX_TAG_CARD)
        .await
        .map_err(drop)
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).map_err(drop))
        .map(|v| crate::model::tagcard::card(&v, crate::util::time::now_ms())),
    }
  };
  out.send(NetEvent::TagCard(tag, res));
}

// pronouns (ext fetch_pronouns) via heatsync's proxy: public, by twitch id, no token goes with it. 5s at most
async fn pronouns(http: reqwest::Client, uid: u64, out: Out) {
  let r = http
    .get(crate::model::pronouns::url(uid))
    .header("accept", "application/json")
    .timeout(Duration::from_secs(5))
    .send()
    .await;
  let res = http::capped(r, MAX_PRONOUNS)
    .await
    .ok()
    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    .ok_or(())
    .and_then(|v| crate::model::pronouns::parse(&v, uid));
  out.send(NetEvent::Pronouns(uid, res));
}

fn provider_name(p: Provider) -> &'static str {
  match p {
    Provider::SevenTv => "7tv",
    Provider::Bttv => "bttv",
    Provider::Ffz => "ffz",
    Provider::Twitch => "twitch",
    Provider::Kick => "kick",
  }
}

// the global badge sources, each tried until it answers
async fn global_badges(http: reqwest::Client, out: Out) {
  let (h, o) = (http.clone(), out.clone());
  tokio::spawn(async move {
    if let Some(s) = retry::until(&o, "twitch badges", || true, || badges::fetch::twitch_global(&h, &o)).await {
      o.send(NetEvent::TwitchBadges(None, s));
    }
  });
  type Parse = fn(&serde_json::Value) -> UserBadges;
  let third: [(Source, &str, &'static str, Parse); 3] = [
    (Source::Bttv, badges::fetch::BTTV, "bttv badges", badges::fetch::bttv),
    (Source::Chatterino, badges::fetch::CHATTERINO, "chatterino badges", badges::fetch::chatterino),
    (Source::Ffz, badges::fetch::FFZ_IDS, "ffz badges", badges::fetch::ffz),
  ];
  for (src, u, what, parse) in third {
    let (http, out) = (http.clone(), out.clone());
    tokio::spawn(async move {
      if let Some(v) = retry::until(&out, what, || true, || providers::fetch(&http, u)).await {
        out.send(NetEvent::UserBadges(src, parse(&v)));
      }
    });
  }
}

// a channel's own twitch badges, until they arrive or the tab closes
async fn channel_badges(http: reqwest::Client, ch: Box<str>, tab: retry::Watch, out: Out) {
  let what = format!("{ch}'s badges");
  if let Some(s) = retry::until(&out, &what, || tab.alive(), || badges::fetch::twitch_channel(&http, &ch, &out)).await {
    out.send(NetEvent::TwitchBadges(Some(ch), s));
  }
}

// a long-lived part of the network side; if it crashes, say so instead of going quiet
fn watch(name: &'static str, task: impl std::future::Future<Output = ()> + Send + 'static, out: Out) {
  use futures_util::FutureExt;
  tokio::spawn(async move {
    if std::panic::AssertUnwindSafe(task).catch_unwind().await.is_err() {
      out.status(format!(
        "{name} stopped after a crash: restart heatsync-chat (details in {})",
        crate::util::crash::LOG
      ));
    }
  });
}

pub struct Net {
  tx: mpsc::UnboundedSender<Cmd>,
}

impl Net {
  pub fn spawn(proxy: EventLoopProxy<NetEvent>) -> Net {
    Self::spawn_out(Out::Win(proxy))
  }

  pub(crate) fn spawn_out(out: Out) -> Net {
    let (tx, rx) = mpsc::unbounded_channel();
    let spawned = std::thread::Builder::new().name("net".into()).spawn(move || {
      let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
          eprintln!("network runtime: {e}");
          return out.status(t("net1.no_network"));
        }
      };
      let o = out.clone();
      if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(main(rx, o)))).is_err() {
        out.status(format!(
          "network stopped after a crash: restart heatsync-chat (details in {})",
          crate::util::crash::LOG
        ));
      }
    });
    if let Err(e) = spawned {
      eprintln!("net thread: {e}");
    }
    Net { tx }
  }

  pub fn send(&self, c: Cmd) {
    let _ = self.tx.send(c);
  }

  // false once the network part has stopped (a crash): nothing sent now would ever go anywhere
  pub fn alive(&self) -> bool {
    !self.tx.is_closed()
  }

  // a net that goes nowhere: what the app asks for lands in the returned receiver (offline probes)
  #[cfg(test)]
  pub(crate) fn tap() -> (Net, mpsc::UnboundedReceiver<Cmd>) {
    let (tx, rx) = mpsc::unbounded_channel();
    (Net { tx }, rx)
  }
}

// the one client for every api and json fetch. https answers on http/2 where the server speaks it: one
// connection per host carries every request at once. an http/1 host keeps a few idle ones, a short while
fn main_client() -> Result<reqwest::Client, reqwest::Error> {
  reqwest::Client::builder()
    .user_agent(USER_AGENT)
    .pool_max_idle_per_host(POOL_IDLE)
    .pool_idle_timeout(POOL_IDLE_FOR)
    .connect_timeout(Duration::from_secs(8))
    .timeout(Duration::from_secs(12))
    .https_only(true)
    .redirect(http::redirects())
    .build()
}

async fn main(mut rx: mpsc::UnboundedReceiver<Cmd>, out: Out) {
  let (http, sealed) = match main_client().and_then(|c| Ok((c, http::sealed_client()?))) {
    Ok(c) => c,
    Err(e) => {
      eprintln!("http client: {e}");
      return out.status(t("net1.no_network"));
    }
  };
  let open = retry::Open::default();
  let kick_asked = kick::Asked::default();
  let (sess_tx, sess_rx) = mpsc::unbounded_channel();
  http::on_lapse(sess_tx.clone());
  let (irc_tx, irc_rx) = mpsc::unbounded_channel();
  watch("chat", irc::run(irc_rx, sess_tx.clone(), http.clone(), out.clone()), out.clone());
  watch("emotes", global_emotes::read(http.clone(), out.clone()), out.clone());
  watch("badges", global_badges(http.clone(), out.clone()), out.clone());
  let (hs_tx, hs_rx) = mpsc::unbounded_channel();
  let (pin_tx, pin_rx) = mpsc::unbounded_channel();
  watch("pins", pin::run(http.clone(), pin_rx, out.clone()), out.clone());
  watch("heatsync", hs_ws::run(hs_rx, pin_tx, sess_tx.clone(), out.clone()), out.clone());
  let hs_auth = hs_tx.clone();
  let (snd_tx, snd_rx) = mpsc::unbounded_channel();
  watch("sending", senders::run(http.clone(), snd_rx, out.clone()), out.clone());
  let standing = standing::Standing::default();
  watch(
    "login",
    session::run(http.clone(), sealed, sess_rx, irc_tx.clone(), hs_auth, standing.clone(), out.clone()),
    out.clone(),
  );
  let (cos_tx, cos_rx) = mpsc::unbounded_channel();
  watch("paints", cosmetics::run(http.clone(), cos_rx, out.clone()), out.clone());
  let (mk_tx, mk_rx) = mpsc::unbounded_channel();
  watch("marks", marks::run(http.clone(), mk_rx, out.clone()), out.clone());
  let (av_tx, av_rx) = mpsc::unbounded_channel();
  watch("avatars", avatars::run(http.clone(), av_rx, out.clone()), out.clone());
  let (rl_tx, rl_rx) = mpsc::unbounded_channel();
  watch("rooms", roomname::run(http.clone(), rl_rx, out.clone()), out.clone());
  let (stv_tx, stv_rx) = mpsc::unbounded_channel();
  watch("7tv", seventv::run(http.clone(), stv_rx, stv_tx.clone(), out.clone()), out.clone());
  let Some(dec) = imgfetch::spawn_decoder(out.clone()) else {
    return out.status(t("net1.no_decoder"));
  };
  let Some(img_http) = imgfetch::image_client() else {
    return out.status(t("net1.no_loader"));
  };
  let gate = Arc::new(Semaphore::new(IMAGE_FETCHES));
  let reads = Arc::new(Semaphore::new(personal::IN_FLIGHT));
  let (irc_send, sess_send) = (irc_tx.clone(), sess_tx.clone());
  let (mints, mut send_lanes) = (ticketmint::Mints::default(), lanes::Lanes::default());
  while let Some(cmd) = rx.recv().await {
    match cmd {
      Cmd::Join(ch) => {
        let tab = open.join(&ch);
        watch("chat history", recent::fetch(http.clone(), ch.clone(), tab.clone(), out.clone()), out.clone());
        if ident::twitch_room(&ch) {
          watch("badges", channel_badges(http.clone(), ch.clone(), tab, out.clone()), out.clone());
          let _ = hs_tx.send(hs_ws::Cmd::Join(Platform::Twitch, ch.clone()));
          watch("origins", origins::seed(http.clone(), Platform::Twitch, ch.clone(), out.clone()), out.clone());
        }
        let _ = irc_tx.send(irc::Cmd::Join(ch));
      }
      Cmd::Links(ch) => {
        if let Some(tab) = open.watch(&ch) {
          watch("linked channels", links::discover(http.clone(), ch, tab, out.clone()), out.clone());
        }
      }
      Cmd::KickLeg(slug) => watch("kick leg", kickleg::ask(http.clone(), slug, out.clone()), out.clone()),
      Cmd::Part(ch) => {
        open.part(&ch);
        let _ = stv_tx.send(seventv::Cmd::Unwatch(ch.clone()));
        let _ = hs_tx.send(hs_ws::Cmd::Leave(Platform::Twitch, ch.clone()));
        let _ = irc_tx.send(irc::Cmd::Part(ch));
      }
      Cmd::Hs(c) => {
        if let hs_ws::Cmd::Join(Platform::Kick, slug) = &c
          && ident::relay_key(slug)
        {
          // once per channel, not once per tab that merges it
          if let Some(n) = kick_asked.claim(slug, crate::util::time::now_ms()) {
            watch("kick badges", kick::sub_art(http.clone(), slug.clone(), out.clone()), out.clone());
            // `kick:` can't open a twitch room (no colon in a login): the two never share a key
            let tab = open.join(&format!("kick:{slug}"));
            let ask = (kick_asked.clone(), n);
            watch("kick emotes", kick::emotes(http.clone(), slug.clone(), tab, ask, out.clone()), out.clone());
          }
        }
        if let Some((p, key)) = origins::room_of(&c) {
          watch("origins", origins::seed(http.clone(), p, key, out.clone()), out.clone());
        }
        if let hs_ws::Cmd::Leave(Platform::Kick, slug) = &c {
          open.part(&format!("kick:{slug}"));
          kick_asked.forget(slug);
        }
        let _ = hs_tx.send(c);
      }
      Cmd::Filed(chan, id, send) => drop(sess_tx.send(session::Cmd::Filed { chan, id, send })),
      Cmd::Seed(p, key) => watch("origins", origins::seed(http.clone(), p, key, out.clone()), out.clone()),
      Cmd::Backfill(p, key, archive) => {
        watch("history", links::backfill(http.clone(), p, key, archive, out.clone()), out.clone());
      }
      Cmd::Login(p) => {
        let _ = sess_tx.send(session::Cmd::Login(p, "base"));
      }
      Cmd::Link(p) => {
        let _ = sess_tx.send(session::Cmd::Link(p, "base"));
      }
      Cmd::DeviceLogin(p, follows) => {
        let _ = sess_tx.send(session::Cmd::DeviceLogin(p, follows));
      }
      Cmd::DeviceFollowRows => {
        let _ = sess_tx.send(session::Cmd::DeviceFollowRows);
      }
      Cmd::DeviceLogout(p) => {
        let _ = sess_tx.send(session::Cmd::DeviceLogout(p));
      }
      Cmd::CancelLogin => {
        let _ = sess_tx.send(session::Cmd::CancelLogin);
      }
      Cmd::AllowYoutubePosting => {
        let _ = sess_tx.send(session::Cmd::Link(auth::Provider::Youtube, "post"));
      }
      Cmd::Lists => {
        let _ = sess_tx.send(session::Cmd::Lists);
      }
      Cmd::Mute(op) => {
        let _ = sess_tx.send(session::Cmd::Mute(op));
      }
      Cmd::Mod(r) => {
        let _ = sess_tx.send(session::Cmd::Mod(r));
      }
      Cmd::Clip(login, chan) => {
        let _ = sess_tx.send(session::Cmd::Clip(login, chan));
      }
      Cmd::Nuke(reqs, term) => {
        let _ = sess_tx.send(session::Cmd::Nuke(reqs, term));
      }
      Cmd::Pin(op) => {
        let _ = sess_tx.send(session::Cmd::Pin(op));
      }
      Cmd::Held(c) => {
        let _ = sess_tx.send(session::Cmd::Held(c));
      }
      Cmd::TagCard(tag) => {
        let _ = sess_tx.send(session::Cmd::TagCard(tag));
      }
      Cmd::Following(authors, watch) => {
        let _ = sess_tx.send(session::Cmd::Following(authors, watch));
      }
      Cmd::Import => {
        let _ = sess_tx.send(session::Cmd::Import);
      }
      Cmd::HsPeople(people) => {
        watch("heatsync lookup", hsids::run(http.clone(), people, out.clone()), out.clone());
      }
      Cmd::LiveDots(twitch, kick, youtube) => {
        watch("live dots", live_dots::ask(http.clone(), twitch, kick, youtube, out.clone()), out.clone());
      }
      Cmd::Blocked(room, op) => {
        let _ = sess_tx.send(session::Cmd::Blocked(room, op));
      }
      Cmd::Modes(chan, set) => {
        let _ = sess_tx.send(session::Cmd::Modes(chan, set));
      }
      Cmd::TabCard(legs) => {
        watch("tab card", tabcard::ask(http.clone(), legs, out.clone()), out.clone());
      }
      Cmd::StreamInfo(chan) => {
        let _ = sess_tx.send(session::Cmd::StreamInfo(chan));
      }
      Cmd::Pred(chan) => {
        let _ = sess_tx.send(session::Cmd::Pred(chan));
      }
      Cmd::Suite(chan, c) => {
        let _ = sess_tx.send(session::Cmd::Suite(chan, c));
      }
      Cmd::Chan(chan, c) => {
        let _ = sess_tx.send(session::Cmd::Chan(chan, c));
      }
      Cmd::Tools(chan, op) => {
        let _ = sess_tx.send(session::Cmd::Tools(chan, op));
      }
      Cmd::Relink(pack) => {
        let _ = sess_tx.send(session::Cmd::Login(auth::Provider::Twitch, pack));
      }
      Cmd::Social(c) => {
        let _ = sess_tx.send(session::Cmd::Social(c));
      }
      Cmd::Update(c) => {
        watch("updater", update::run(http.clone(), c, out.clone()), out.clone());
      }
      Cmd::Pronouns(uid) => {
        watch("pronouns", pronouns(http.clone(), uid, out.clone()), out.clone());
      }
      Cmd::Preview(url) => {
        watch("previews", preview(http.clone(), url, out.clone()), out.clone());
      }
      Cmd::Play(url) => {
        let o = out.clone();
        if let Err(e) = crate::util::open::play(&url, move |s| o.status(s)) {
          out.status(e);
        }
      }
      Cmd::Recheck => {
        let _ = sess_tx.send(session::Cmd::Recheck);
      }
      Cmd::Unauthorized => drop(sess_tx.send(session::Cmd::Unauthorized)),
      Cmd::Logout => {
        let _ = sess_tx.send(session::Cmd::Logout);
      }
      Cmd::Inventory(op) => {
        let _ = sess_tx.send(session::Cmd::Inventory(op));
      }
      Cmd::Bring(list) => {
        let _ = sess_tx.send(session::Cmd::Bring(list));
      }
      Cmd::Emote(c) => {
        let _ = sess_tx.send(session::Cmd::Emote(c));
      }
      Cmd::Catalog { q, epoch, page, stv, ffz, bttv } => {
        watch("emote search", catalog::run(http.clone(), q, epoch, page, (stv, ffz, bttv), out.clone()), out.clone());
      }
      Cmd::CatalogWarm(q) => watch("emote warm", catalog::warm(http.clone(), q, out.clone()), out.clone()),
      Cmd::Cheermotes(room) => watch("cheermotes", cheermotes::run(http.clone(), room, out.clone()), out.clone()),
      Cmd::ModLogWatch(room) => {
        let _ = sess_tx.send(session::Cmd::ModLogWatch(room));
      }
      Cmd::Crowd(p, room, n) => {
        watch("community mutes", crowd::run(http.clone(), p, room, n, out.clone()), out.clone())
      }
      Cmd::Variants(season, names) => {
        watch("holiday emotes", variants::run(http.clone(), season, names, out.clone()), out.clone())
      }
      Cmd::PickerSearch { q, epoch, page, ask } => {
        watch("emote search", catalog::search(http.clone(), q, epoch, page, ask, out.clone()), out.clone());
      }
      Cmd::Upload(p) => {
        let _ = sess_tx.send(session::Cmd::Upload(p));
      }
      Cmd::Complete { seq, input, home } => upload::complete(seq, input, home, out.clone()),
      Cmd::Picture(bytes) => {
        let _ = sess_tx.send(session::Cmd::Picture(bytes));
      }
      Cmd::Copy { text, done } => clip::copy(text, done, out.clone()),
      Cmd::Primary(text) => clip::primary(text),
      Cmd::Paste { to_picker } => clip::paste(to_picker, out.clone()),
      Cmd::PasteCode => clip::paste_code(out.clone(), NetEvent::PastedCode),
      Cmd::PasteTheme => clip::paste_code(out.clone(), NetEvent::PastedTheme),
      Cmd::Font(name) => font::find(name, out.clone()),
      Cmd::Pick => {
        let _ = sess_tx.send(session::Cmd::Pick);
      }
      // a line never waits on an emote add (emote rule 7): the room draws a pick from its vouch
      c @ Cmd::Send { .. } => sendline::send_line(c, &irc_send, &sess_send, &standing, &mints, &mut send_lanes, &out),
      Cmd::Mint(ask) => mints.start(http.clone(), ask),
      Cmd::Ticket(n) => watch("emote ticket", tickets::fetch(http.clone(), n, out.clone()), out.clone()),
      Cmd::Sender(id, ver) => {
        let _ = snd_tx.send((id, ver));
      }
      Cmd::Owner(leg, on) => owner::ask(&http, &open, &out, leg, on),
      Cmd::TitleRoom(leg) => title_room::ask(&http, &out, leg),
      Cmd::LegEmotes(leg, on) => chan_emotes::leg(&http, &open, &out, leg, on),
      Cmd::Avatar(p, login) => {
        let _ = av_tx.send((p, login));
      }
      Cmd::RoomLogin(id) => {
        let _ = rl_tx.send(id);
      }
      Cmd::Cosmetics(id) => {
        let _ = cos_tx.send(id);
      }
      Cmd::Mark(a) => {
        let _ = mk_tx.send(a);
      }
      Cmd::SevenTvMe(id) => {
        let _ = stv_tx.send(seventv::Cmd::Me(id));
      }
      Cmd::SevenTvPersonal(rooms) => {
        let _ = stv_tx.send(seventv::Cmd::Personal(rooms));
      }
      Cmd::PersonalSets(sets) => {
        watch("personal emotes", personal::read(http.clone(), reads.clone(), sets, out.clone()), out.clone());
      }
      Cmd::Room(ch, room) => {
        watch(
          "channel emotes",
          chan_emotes::channel_emotes(http.clone(), ch, room, stv_tx.clone(), open.clone(), out.clone()),
          out.clone(),
        );
      }
      Cmd::Image(id, u, h) => {
        tokio::spawn(imgfetch::image(img_http.clone(), gate.clone(), dec.clone(), id, u, h, out.clone()));
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // one-shot local server answering whatever it is asked with `reply`
  async fn serve(reply: String) -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = [0u8; 1024];
      let _ = s.read(&mut buf).await;
      let _ = s.write_all(reply.as_bytes()).await;
    });
    addr
  }

  // a one-shot job that panics says so instead of dying silently
  #[tokio::test]
  async fn a_panicking_job_is_reported() {
    let (tx, rx) = std::sync::mpsc::channel();
    watch("chat history", async { panic!("boom") }, Out::Pipe(tx));
    for _ in 0..50 {
      tokio::time::sleep(Duration::from_millis(10)).await;
      if let Ok(NetEvent::Status(s)) = rx.try_recv() {
        assert!(s.starts_with("chat history stopped after a crash"), "{s}");
        return;
      }
    }
    panic!("no word of the crash");
  }

  #[test]
  fn an_outage_is_a_few_plain_lines_that_say_what_happens_next() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    for attempt in 1..=10 {
      retrying(&out, "can't reach twitch", attempt, Duration::from_millis(7600));
    }
    let said: Vec<String> =
      rx.try_iter().filter_map(|e| if let NetEvent::Status(s) = e { Some(s) } else { None }).collect();
    assert_eq!(said.len(), 5, "attempts 1, 2, 3, 5 and 10: {said:?}");
    assert_eq!(said[0], "can't reach twitch, trying again in 8s");
    assert_eq!(secs(Duration::from_millis(100)), 1, "never 0s");
    for s in &said {
      assert_eq!(*s, s.to_lowercase());
    }
  }

  #[tokio::test]
  async fn the_main_client_refuses_plain_http_and_does_not_chase_a_redirect_to_it() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let c = main_client().unwrap();
    let e = c.get("http://127.0.0.1:9/").send().await.unwrap_err();
    assert!(e.is_builder(), "plain http is refused before anything is sent: {e}");
    // the same redirect policy on a client that can reach a local server: a 302 to http stays a 302
    let target = serve("HTTP/1.1 200 OK\r\ncontent-length: 8\r\nconnection: close\r\n\r\nfollowed".into()).await;
    let hop = serve(format!(
      "HTTP/1.1 302 Found\r\nlocation: http://{target}/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    ))
    .await;
    let plain = reqwest::Client::builder().redirect(http::redirects()).build().unwrap();
    let r = plain.get(format!("http://{hop}/")).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 302, "not followed");
    // the default policy would have walked right on
    let target = serve("HTTP/1.1 200 OK\r\ncontent-length: 8\r\nconnection: close\r\n\r\nfollowed".into()).await;
    let hop = serve(format!(
      "HTTP/1.1 302 Found\r\nlocation: http://{target}/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    ))
    .await;
    let r = reqwest::Client::new().get(format!("http://{hop}/")).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 200);
  }

  #[test]
  fn a_crashed_task_says_so() {
    let (tx, rx) = std::sync::mpsc::channel();
    let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
    rt.block_on(async {
      watch("chat", async { panic!("boom") }, Out::Pipe(tx.clone()));
      watch("pins", async {}, Out::Pipe(tx));
      tokio::task::yield_now().await;
      tokio::task::yield_now().await;
    });
    let said: Vec<String> =
      rx.try_iter().filter_map(|e| if let NetEvent::Status(s) = e { Some(s) } else { None }).collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("chat stopped after a crash"), "{}", said[0]);
  }
}

#[cfg(test)]
mod live {
  use super::*;
  use crate::cosmetics::id::PaintId;

  // real network, no window and no event loop: join a busy channel, wait for a painted chatter's backfilled line, ask for
  // their cosmetics the way the ui does, expect the heatsync paint back
  #[test]
  #[ignore]
  fn live_en_demo1_paint_arrives_through_net() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (tx, rx) = std::sync::mpsc::channel();
    let net = Net::spawn_out(Out::Pipe(tx));
    net.send(Cmd::Join("nl_demo1".into()));
    let (deadline, id) = (std::time::Instant::now() + Duration::from_secs(40), PaintId::Twitch(10000003));
    let (mut asked, mut painted, mut log) = (false, None, Vec::new());
    while painted.is_none() && std::time::Instant::now() < deadline {
      match rx.recv_timeout(Duration::from_millis(250)) {
        Ok(NetEvent::Backfill(_, evs)) if !asked => {
          let hit = evs.iter().any(|e| matches!(e, Chat::Msg(m) if PaintId::of_message(m).as_ref() == Some(&id)));
          log.push(format!("backfill {} lines, en_demo1 among them: {hit}", evs.len()));
          if hit {
            asked = true;
            net.send(Cmd::Cosmetics(id.clone()));
          }
        }
        Ok(NetEvent::Cosmetics(got)) => {
          log.push(format!("cosmetics {:?}", got.iter().map(|(i, c)| (i.wire(), c.is_some())).collect::<Vec<_>>()));
          painted = Some(got.iter().any(|(i, c)| *i == id && c.as_ref().is_some_and(|c| c.paint.is_some())));
        }
        Ok(NetEvent::Status(s)) => log.push(format!("status {s}")),
        _ => {}
      }
    }
    eprintln!("{}", log.join("\n"));
    assert_eq!(painted, Some(true));
  }
}
