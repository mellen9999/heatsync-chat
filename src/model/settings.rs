// user prefs, persisted as `settings` (key=value lines). vi + auto_hide default off: a plain chat box
use crate::heatsync::content::Cat;
use crate::model::inline::Inline;
use crate::model::schema::{self, Ctl};
use crate::model::tabs::Kind;
use crate::store;
use crate::util::sound::Preset;

mod kept;
use kept::Kept;

// the longest file path a setting holds (one byte of length: 255 at most)
pub const PATH_MAX: usize = 240;
// the longest font family name: the ext's customFontName allows 64 too
pub const FONT_MAX: usize = 64;
// the longest theme code (`hs1:` + eight hex colours): the engine's own cap
pub const THEME_MAX: usize = crate::ui::theme_engine::CODE_MAX_LEN;

pub const ZOOM_MIN: u16 = 90;
pub const ZOOM_MAX: u16 = 300;
pub const ZOOM_STEP: u16 = 10;

// percent, kept whole so repeated steps never drift
pub fn clamp_zoom(pct: i32) -> u16 {
  pct.clamp(ZOOM_MIN as i32, ZOOM_MAX as i32) as u16
}

// where the tab bar sits (ext tabPosition): a row on top or bottom, a column on the left or right
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Side {
  #[default]
  Top,
  Right,
  Bottom,
  Left,
}

impl Side {
  // the ext's order, which h / l step through
  pub const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

  pub fn name(self) -> &'static str {
    match self {
      Side::Top => "top",
      Side::Right => "right",
      Side::Bottom => "bottom",
      Side::Left => "left",
    }
  }

  pub fn parse(s: &str) -> Option<Side> {
    Self::ALL.into_iter().find(|d| d.name() == s.trim())
  }

  pub fn step(self, up: bool) -> Side {
    let i = Self::ALL.iter().position(|&d| d == self).unwrap_or(0);
    Self::ALL[(i + if up { 1 } else { 3 }) % 4]
  }
}

// the number after a channel tab's name (ext tabCounter): unread since you looked, the last minute's
// messages, or nothing
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Counter {
  #[default]
  Off,
  Unread,
  Heat,
}

impl Counter {
  pub const ALL: [Counter; 3] = [Counter::Off, Counter::Unread, Counter::Heat];

  pub fn name(self) -> &'static str {
    match self {
      Counter::Off => "off",
      Counter::Unread => "unread",
      Counter::Heat => "heat",
    }
  }

  pub fn parse(s: &str) -> Option<Counter> {
    Self::ALL.into_iter().find(|d| d.name() == s.trim())
  }

  pub fn step(self, up: bool) -> Counter {
    let i = Self::ALL.iter().position(|&d| d == self).unwrap_or(0);
    Self::ALL[(i + if up { 1 } else { 2 }) % 3]
  }
}

// a setting with a few named values, stepped with h / l and typed as
// `/cmd value`. one row in schema.rs reads it through `Ctl::Pick`; the file stores the value's name
macro_rules! choice {
  ($(#[$doc:meta])* $name:ident { $fv:ident = $fs:literal $(, $v:ident = $s:literal)* $(,)? }) => {
    $(#[$doc])*
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum $name {
      $fv,
      $($v),*
    }

    impl $name {
      pub const ALL: &'static [$name] = &[$name::$fv, $($name::$v),*];
      pub const CHOICE: Choice = Choice { names: &[$fs, $($s),*], usage: concat!("<", $fs, $("|", $s,)* ">") };
    }

  };
}

pub struct Choice {
  pub names: &'static [&'static str],
  // `<a|b|c>`, for the slash list
  pub usage: &'static str,
}

choice! {
  // the language every word is shown in: `auto` follows the os into a reviewed language (english otherwise), the rest are the 34 of src/i18n (the index is the language's place + 1)
  Language { Auto = "auto", Ar = "ar", Bg = "bg", Cs = "cs", Da = "da", De = "de", El = "el", En = "en", Es = "es", Fi = "fi", Fr = "fr", He = "he", Hi = "hi", Hu = "hu", Id = "id", It = "it", Ja = "ja", Ko = "ko", Ms = "ms", Nl = "nl", No = "no", Pl = "pl", PtBr = "pt_br", PtPt = "pt_pt", Ro = "ro", Ru = "ru", Sk = "sk", Sv = "sv", Th = "th", Tl = "tl", Tr = "tr", Uk = "uk", Vi = "vi", ZhCn = "zh_cn", ZhTw = "zh_tw" }
}
choice! {
  // the colour theme: a preset (the same ids, in the same order, as ui::theme_engine::PRESETS) or your own eight colours
  // (`theme_custom`, an `hs1:` code). the default is the house look
  Scheme { Heatsync = "heatsync", Soft = "soft", Gruvbox = "gruvbox", Nord = "nord", Dracula = "dracula", Solarized = "solarized", Tokyonight = "tokyonight", Catppuccin = "catppuccin", Custom = "custom" }
}
choice! {
  // the clock on a timestamped line (ext timestampFormat)
  TimeFmt { H24 = "24h", H12 = "12h" }
}
// the clock row: what shows before a line, as one pick over `timestamps`, `time_fmt` and `timestamp_seconds`. those three
// stay the stored (and, for the first two, synced) keys: `clock` is how the screen and /clock read and write them
pub const CLOCK: Choice =
  Choice { names: &["off", "24h", "24h+s", "12h", "12h+s"], usage: "<off|24h|24h+s|12h|12h+s>" };

impl Settings {
  // the clock row's place now: off, or 24h / 12h with or without seconds
  pub fn clock(&self) -> usize {
    if !self.timestamps {
      return 0;
    }
    1 + 2 * usize::from(self.time_fmt == TimeFmt::H12) + usize::from(self.timestamp_seconds)
  }

  // `off` only hides the clock: the format and the seconds you picked last stay for when it comes back
  pub fn set_clock(&mut self, i: usize) {
    self.timestamps = i != 0;
    if i != 0 {
      self.time_fmt = if i >= 3 { TimeFmt::H12 } else { TimeFmt::H24 };
      self.timestamp_seconds = i.is_multiple_of(2);
    }
  }
}

choice! {
  // the mention ping's volume, percent (ext mentionSoundVolume, 0 by default: silent until turned up)
  Volume { V0 = "0", V10 = "10", V20 = "20", V30 = "30", V50 = "50", V70 = "70", V100 = "100" }
}
choice! {
  // when the mention ping sounds (ext mentionSoundWhen): only while the window is in the background, or also in front
  MentionWhen { Away = "away", Always = "always" }
}
choice! {
  // how much of the chat a screen reader says out loud (site and ext srAnnounce): every new line (coalesced, a few a
  // second), only what @s or whispers you, or nothing. chat stays readable by moving through it either way
  SrAnnounce { All = "all", Mentions = "mentions", Off = "off" }
}
choice! {
  // the sound a mention plays: the ext's four (src/util/sound.rs), or a wav file of yours (`ping_file`)
  PingSound { Ping = "ping", Blip = "blip", Knock = "knock", Chime = "chime", Custom = "custom" }
}
choice! {
  // streamer mode: hide what must not show on a stream. `auto` = while obs is running
  Streamer { Off = "off", On = "on", Auto = "auto" }
}
choice! {
  // what a right-click on an emote does (site + ext rightClickBlockMode): `menu` names the action and waits for
  // a click, `instant` just does it, `off` leaves the emote alone. the action is always the exact emote's
  RightClick { Menu = "menu", Instant = "instant", Off = "off" }
}
choice! {
  // what the `:` list puts on top (colonListOrder): `emoji` (the default) = emoji above the emotes, `emoji_only` (the account's `emojiOnly`) = no emotes. tab and search never read it
  ColonList { Emotes = "emotes", Emoji = "emoji", EmojiOnly = "emoji_only" }
}
choice! {
  // animated emotes: play, or hold their first frame (ext animateEmotes). `hover` is the extension's (move only
  // under the pointer): held as the account says it so it is never overwritten, and played as `always` here
  Animate { Always = "always", Never = "never", Hover = "hover" }
}

choice! {
  // name paint motion (ext animatePaints): `never` holds every paint on its first frame
  Motion { Always = "always", Never = "never" }
}

impl Volume {
  pub fn percent(self) -> u8 {
    [0, 10, 20, 30, 50, 70, 100][self as usize]
  }
}

impl Settings {
  // the mention sound file's name as the account holds it (mentionSoundName): the file's own name, cut to 60 bytes
  // on a character. the file itself never leaves this computer; none picked = empty
  pub fn ping_name(&self) -> String {
    let name = self.ping_file.as_str().rsplit(std::path::is_separator).next().unwrap_or("");
    let mut end = name.len().min(crate::model::sync::MENTION_NAME_MAX);
    while !name.is_char_boundary(end) {
      end -= 1;
    }
    name[..end].to_owned()
  }
}

impl PingSound {
  // the synthesized sound, or None for the file
  pub fn preset(self) -> Option<Preset> {
    [Some(Preset::Ping), Some(Preset::Blip), Some(Preset::Knock), Some(Preset::Chime), None][self as usize]
  }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
  // everything's size, percent of the display scale (100 = native)
  pub zoom: u16,
  pub tab_side: Side,
  pub tab_counter: Counter,
  // vim keys in the message box + chat-driving mode
  pub vi: bool,
  // the input bar takes no room while empty and unused
  pub auto_hide: bool,
  // with the bar hidden, a printable key opens the box with that key typed (no `i` first)
  pub type_start: bool,
  // vi normal mode, empty box: j l next tab, k h previous, like the terminal app (arrows keep the history)
  pub hjkl_tabs: bool,
  // a time before each chat line, and its clock. default off, like the ext
  pub timestamps: bool,
  pub time_fmt: TimeFmt,
  pub language: Language,
  // seconds on that clock: 16:05:09 for 16:05. default off, like the ext (it has none)
  pub timestamp_seconds: bool,
  // the #444444 stripe on every other row. default off, like twitch, 7tv and ffz
  pub zebra: bool,
  // the filter box at the top of a chat tab is always shown. default off: it takes a row nobody asked for; ctrl-f
  // (or `/` in vi normal mode) brings it up, and a kept filter keeps it up. local until the site names the key
  pub filter_bar: bool,
  // lift dim name colors until they read on black (ext hs_readable_names). default on
  pub readable: bool,
  // [T] [K] [Y] on merged and non-twitch tabs (ext showPlatformBadges). default on
  pub platform_tags: bool,
  // a picture beside each name (ext avatars). default off, like the ext
  pub avatars: bool,
  // a line of only emotes (up to 5) is drawn twice as big (bigEmoteLinesOptIn). default off: it costs rows
  pub big_emote_lines: bool,
  // the family chat is set in, an installed font by name (src/util/font.rs finds it). empty = the system
  // monospace, today's font. the ext has fontFamily + customFontName; they stay there (a font on one computer is
  // not on another)
  pub font_family: Inline<FONT_MAX>,
  // the colour theme, and the code of your own (model/scheme.rs). follows your account
  pub theme: Scheme,
  pub theme_custom: Inline<THEME_MAX>,
  pub animate_emotes: Animate,
  pub animate_paints: Motion,
  pub right_click: RightClick,
  // a timed-out or banned person's lines go dim (ext hs_dim_timeouts). default on
  pub dim_timeouts: bool,
  // a run of timeouts and bans folds into one line, "5 people timed out" (chatterino's combine). default on
  pub collapse_timeouts: bool,
  // yellow edge on someone's first line of the session (magenta for a twitch first message ever). default on, like the ext
  pub first_glow: bool,
  // a line where you stopped reading when you left the tab or the window. default on
  pub read_line: bool,
  // 7tv paints on names and 7tv badges. default on, like the ext (sevenTvPaints)
  pub paints: bool,
  // heatsync's own animated name paints, apart from 7tv's. default on, like the ext (showNamePaints)
  pub hs_paints: bool,
  // the per-chatter badge sets from bttv, ffz and chatterino, one switch for all three. a channel's own ffz
  // mod / vip art is not one of them: it stays. default on
  pub third_party_badges: bool,
  // what a twitch line wears before the name from heatsync itself: the sub flair a chatter picked there,
  // a heat bar. both default on; the ext has no key for them
  pub sub_flair: bool,
  pub heat_bars: bool,
  // pronouns beside a twitch name on the card and the name popup. default on, like the ext
  // (hs_show_pronouns). off, nobody is asked
  pub pronouns: bool,
  // stream lines: went live (on), went offline (off), game switch (on), chat-spike line (on)
  pub ev_online: bool,
  // a click on a went-live line or popup also plays the stream. default off; a desktop thing, stays on this computer
  pub live_click_watch: bool,
  // a stream event lights the channel's tab (ext streamEventTabHighlight, on)
  pub tab_light: bool,
  pub ev_offline: bool,
  pub ev_game: bool,
  // the room's raids out and gift bombs (ext hermesEvents raid / sub, both on)
  pub ev_raid: bool,
  pub ev_sub: bool,
  // other people's channel-point redeems (ext hermesEvents redeem, on)
  pub ev_redeem: bool,
  // a banner under the tabs while a prediction is open or locked (ext hermesEvents pred)
  pub ev_pred: bool,
  // a twitch room's hype train starting and ending, one line each in its tab (hermesEvents hype; on here)
  pub ev_hype: bool,
  // hide the people many others muted in a channel (the site's useCommunityMutes, off): the lists come from heatsync
  pub community_mutes: bool,
  pub moments: bool,
  // a feed post by someone you follow (or you) as a row in every chat tab, by kind: a top-level post [OP], the
  // thread starter answering in their own thread [OP], any other reply [RE] (ext inlineNotifs op, mop, re; on)
  pub feed_op: bool,
  pub feed_mop: bool,
  pub feed_re: bool,
  // a whisper or dm while you are on another tab: a toast line (default on, this device only: the extension retired whisperToast 12-22)
  pub whisper_toast: bool,
  // inline pictures under chat lines. default on, like the ext (mediaEmbedsEnabled)
  pub media: bool,
  // a preview card under a line for a link to a site heatsync previews. default on, like the ext (linkPreviewsEnabled)
  pub link_previews: bool,
  // urls in chat are links at all. default on, like the ext (linksEnabled)
  pub links: bool,
  // draw emotes from a heatsync inventory (the sender's) and suggest your own. default on, like the ext
  // (renderInventoryEmotes, suggestInventoryEmotes)
  pub render_inventory: bool,
  pub suggest_inventory: bool,
  // a typed word matches an emote whatever its case ("kekw" draws KEKW), only after nothing matched exactly.
  // default off, like the ext (caseInsensitiveEmotes)
  pub fold_emotes: bool,
  // halloween and christmas emotes lead the tab list and the picker in october and december. default off (holidayEmotesFirst)
  pub holiday_first: bool,
  // the emote picker's `here` chip: only what works in this room (the room's, the globals, yours), no catalog
  // search results. default off (pickerRoomOnly)
  pub picker_room_only: bool,
  pub colon_list: ColonList,
  // tab opens the emote list instead of completing in place (ext tabOpensEmoteList). default off
  pub tab_list: bool,
  // a 7tv subscriber's personal emotes draw in their own lines (chatterino and the 7tv extension do). default
  // on; the ext has no key for it
  pub personal_emotes: bool,
  // built-in tabs on the bar (feed, whispers, mentions on; pinned and mod log hidden until shown; /hide and /show)
  pub tab_feed: bool,
  pub tab_whispers: bool,
  pub tab_mentions: bool,
  pub tab_pinned: bool,
  pub tab_modlog: bool,
  // a desktop notification for an @mention while the window is not focused. default off, like the
  // ext's hs_notifications: nothing leaves the window unless asked
  pub notify: bool,
  // the window title flashes `@name ← heatsync` while unfocused after an @mention, and the taskbar entry lights up (the
  // window's tag turns urgent on dwl). one switch for both. default on, like the ext
  pub title_flash: bool,
  pub mention_volume: Volume,
  pub mention_sound_when: MentionWhen,
  pub sr_announce: SrAnnounce,
  // up / down in the box recall what you sent, also after a restart (ext hs_remember_sent). default on, like the ext
  pub remember_sent: bool,
  // a line sent with only a send-only sign-in files its picks with heatsync for an emote ticket (net::ticketmint),
  // so other heatsync apps draw them and the name wears [H]. off: nothing is filed, the line leaves as typed.
  // default on, like every other app; local (the terminal's `share_emotes`)
  pub share_emotes: bool,
  // which sound a mention plays, and the wav file behind `custom`. the ext has one fixed ping and a volume, so
  // neither has a key there
  pub ping_sound: PingSound,
  pub ping_file: Inline<PATH_MAX>,
  // streamer mode (src/app/streamer.rs): whisper text, link previews, popup text and sounds are held back
  pub streamer: Streamer,
  // ...and the mention ping and rule sounds still play while it is on
  pub streamer_sounds: bool,
  // look for a newer release now and then (github sees the ask). default on
  pub updates: bool,
  // every live line of every open channel is appended to a file on this machine (src/chatlog.rs). default off
  pub chat_logs: bool,
  // chat filters (ext hideBots, hideCommands, hideDuplicates): all off by default
  pub hide_bots: bool,
  // the posts feed: no anonymous posts, and latest at the bottom (both stay on this computer)
  pub hide_anon: bool,
  pub feed_oldest: bool,
  pub hide_cmds: bool,
  pub hide_dupes: bool,
  // ask before a ban goes out (the ext's modConfirmBan, off by default like the ext)
  pub confirm_ban: bool,
  // the hover toolbar's picked buttons, a mask over model::modbar::CATALOG (ext hs_mod_toolbar_buttons). none by default
  pub mod_buttons: u16,
  // copy and reply buttons on the line under the pointer (ext/site hoverReply, one switch for both). on by default
  pub hover_reply: bool,
  // flagged pictures and emotes shown, by category (ext viewer_show_*): all off by default
  pub show_nsfw: bool,
  pub show_violence: bool,
  pub show_drugs: bool,
  pub show_hate: bool,
  // what rows that are gone had saved (kept.rs)
  pub kept: Kept,
}

impl Default for Settings {
  fn default() -> Self {
    Settings {
      zoom: 100,
      tab_side: Side::Top,
      tab_counter: Counter::Off,
      vi: false,
      auto_hide: false,
      type_start: false,
      hjkl_tabs: false,
      timestamps: false,
      time_fmt: TimeFmt::H24,
      language: Language::Auto,
      timestamp_seconds: false,
      zebra: false,
      filter_bar: false,
      readable: true,
      platform_tags: true,
      avatars: false,
      big_emote_lines: false,
      font_family: Inline::new(),
      theme: Scheme::Heatsync,
      theme_custom: Inline::new(),
      animate_emotes: Animate::Always,
      animate_paints: Motion::Always,
      right_click: RightClick::Menu,
      dim_timeouts: true,
      collapse_timeouts: true,
      first_glow: true,
      read_line: true,
      paints: true,
      hs_paints: true,
      third_party_badges: true,
      sub_flair: true,
      heat_bars: true,
      pronouns: true,
      ev_online: true,
      live_click_watch: false,
      tab_light: true,
      ev_offline: false,
      ev_game: true,
      ev_raid: true,
      ev_sub: true,
      ev_redeem: true,
      ev_pred: true,
      ev_hype: true,
      community_mutes: false,
      moments: true,
      feed_op: true,
      feed_mop: true,
      feed_re: true,
      whisper_toast: true,
      media: true,
      link_previews: true,
      links: true,
      render_inventory: true,
      suggest_inventory: true,
      fold_emotes: false,
      holiday_first: false,
      picker_room_only: false,
      colon_list: ColonList::Emoji,
      tab_list: false,
      personal_emotes: true,
      tab_feed: true,
      tab_whispers: true,
      tab_mentions: true,
      tab_pinned: false,
      tab_modlog: false,
      notify: false,
      title_flash: true,
      mention_volume: Volume::V0,
      mention_sound_when: MentionWhen::Away,
      sr_announce: SrAnnounce::All,
      remember_sent: true,
      share_emotes: true,
      ping_sound: PingSound::Ping,
      ping_file: Inline::new(),
      streamer: Streamer::Off,
      streamer_sounds: false,
      updates: true,
      chat_logs: false,
      hide_bots: false,
      hide_anon: false,
      feed_oldest: false,
      hide_cmds: false,
      hide_dupes: false,
      confirm_ban: false,
      mod_buttons: 0,
      hover_reply: true,
      show_nsfw: false,
      show_violence: false,
      show_drugs: false,
      show_hate: false,
      kept: Kept::default(),
    }
  }
}

impl Settings {
  // the multiplier on the window's scale factor
  pub fn scale(&self) -> f32 {
    self.zoom as f32 / 100.0
  }

  // the content switches, for the one rule in heatsync::content
  pub fn content(&self) -> [(Cat, bool); 5] {
    [
      (Cat::Sexual, self.show_nsfw),
      (Cat::Violence, self.show_violence),
      // the server never flags weapons: no switch, never shown
      (Cat::Weapons, false),
      (Cat::Drugs, self.show_drugs),
      (Cat::Hate, self.show_hate),
    ]
  }

  // the site says a category is shown or hidden. true = this moved it
  pub fn set_content(&mut self, c: Cat, on: bool) -> bool {
    let f = match c {
      Cat::Sexual => &mut self.show_nsfw,
      Cat::Violence => &mut self.show_violence,
      // nothing holds it: a word from the site changes nothing here
      Cat::Weapons => return false,
      Cat::Drugs => &mut self.show_drugs,
      Cat::Hate => &mut self.show_hate,
    };
    std::mem::replace(f, on) != on
  }

  pub fn shown(&self, k: Kind) -> bool {
    match k {
      Kind::Chat => true,
      Kind::Feed => self.tab_feed,
      Kind::Whispers => self.tab_whispers,
      Kind::Mentions => self.tab_mentions,
      Kind::Pinned => self.tab_pinned,
      Kind::ModLog => self.tab_modlog,
    }
  }

  pub fn show(&mut self, k: Kind, on: bool) {
    match k {
      Kind::Chat => {}
      Kind::Feed => self.tab_feed = on,
      Kind::Whispers => self.tab_whispers = on,
      Kind::Mentions => self.tab_mentions = on,
      Kind::Pinned => self.tab_pinned = on,
      Kind::ModLog => self.tab_modlog = on,
    }
  }

  // every look and behaviour back to its default. kept: which built-in tabs are on the bar (a layout choice,
  // like the tabs themselves). nothing here holds a login, a token, a list or anything you wrote
  pub fn reset(&self) -> Self {
    Settings {
      tab_feed: self.tab_feed,
      tab_whispers: self.tab_whispers,
      tab_mentions: self.tab_mentions,
      tab_pinned: self.tab_pinned,
      tab_modlog: self.tab_modlog,
      kept: self.kept,
      ..Self::default()
    }
  }

  pub fn parse(s: &str) -> Self {
    let mut out = Self::default();
    // the three badge switches from before the one: on if any of them was
    let (mut old_badges, mut one_badges) = (None, false);
    let (mut counter_flipped, mut zebra_flipped, mut mention_flipped, mut colon_flipped) = (false, false, false, false);
    for l in s.lines() {
      let Some((k, v)) = l.split_once('=') else { continue };
      // a switch is `true` or `false`; anything else is no word at all and leaves the default
      let flag = match v.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
      };
      let on = flag == Some(true);
      let k = k.trim();
      if matches!(k, "bttv_badges" | "ffz_badges" | "chatterino_badges") {
        old_badges = Some(old_badges.unwrap_or(false) || on);
        continue;
      }
      one_badges |= k == "third_party_badges";
      out.kept.read(k, v);
      if schema::def(k).filter(|d| !d.derived()).is_some_and(|d| {
        flag.is_some_and(|on| d.put(&mut out, on))
          || d.pick(&mut out, v)
          || d.list_put(&mut out, v)
          || d.text_put(&mut out, v)
      }) {
        continue;
      }
      if k == "zoom"
        && let Some(z) = v.trim().parse::<f32>().ok().filter(|z| z.is_finite())
      {
        out.zoom = clamp_zoom((z * 100.0).round() as i32);
      }
      if k == "tab_side"
        && let Some(d) = Side::parse(v)
      {
        out.tab_side = d;
      }
      if k == "tab_counter"
        && let Some(d) = Counter::parse(v)
      {
        out.tab_counter = d;
      }
      if k == "tab_counter_off" {
        counter_flipped = true;
      }
      if k == "zebra_off" {
        zebra_flipped = true;
      }
      if k == "mention_off" {
        mention_flipped = true;
      }
      if k == "colon_off" {
        colon_flipped = true;
      }
    }
    // the default moved emotes -> emoji. every file written before that holds an 'emotes' nobody typed (the file
    // says every row); one the account holds comes back with the sign-in
    if !colon_flipped && out.colon_list == ColonList::Emotes {
      out.colon_list = ColonList::Emoji;
    }
    // the default moved unread -> off. Every file written before that holds an 'unread' nobody typed,
    // so it is cleared once; the marker is written from now on, and a later pick of unread stays
    if !counter_flipped && out.tab_counter == Counter::Unread {
      out.tab_counter = Counter::Off;
    }
    // the stripe's default moved on -> off: a file from before lists every switch, so its `zebra=true` is
    // nobody's word. cleared once; the marker is written from now on, and a stripe turned on after stays
    if !zebra_flipped {
      out.zebra = false;
    }
    // the mention ping's default moved 30 -> 0 (silent, like twitch, 7tv and ffz): a file from before lists
    // every switch, so its `mention_volume=30` is nobody's word. cleared once; the marker is written from now on,
    // and a volume turned up after stays
    if !mention_flipped {
      out.mention_volume = Volume::V0;
    }
    // the one switch written by an earlier run of this version wins over the old three
    if let (false, Some(any)) = (one_badges, old_badges) {
      out.third_party_badges = any;
    }
    out
  }

  pub fn render(&self) -> String {
    let mut out = String::with_capacity(256);
    for d in schema::DEFS.iter().filter(|d| !d.derived()) {
      if let Some(on) = d.on(self) {
        out.push_str(&format!("{}={on}\n", d.id));
      } else if let Some(name) = d.picked(self) {
        out.push_str(&format!("{}={name}\n", d.id));
      } else if let Some(ids) = d.listed(self) {
        out.push_str(&format!("{}={ids}\n", d.id));
      } else if let Some(words) = d.texted(self) {
        out.push_str(&format!("{}={words}\n", d.id));
      }
    }
    out.push_str(&format!(
      "zoom={}\ntab_side={}\ntab_counter={}\ntab_counter_off=1\nzebra_off=1\nmention_off=1\ncolon_off=1\n",
      self.scale(),
      self.tab_side.name(),
      self.tab_counter.name()
    ));
    self.kept.write(&mut out);
    out
  }

  // a file that names none of our settings is not ours (or is cut to nothing): it is set aside as
  // settings.bak and said so in chat, never quietly replaced
  pub fn load() -> Self {
    let Some(s) = store::read("settings") else { return Self::default() };
    if !Self::usable(&s) {
      store::set_aside("settings", None);
      return Self::default();
    }
    Self::fold_caps(&s);
    Self::parse(&s)
  }

  // the all-caps switch is a filter rule now. a file that still holds it is moved over once: if it was on, the
  // filters file gets a `caps` line (folded into the rule on its load), then the settings file is written
  // again without the line. the filters file goes first, so a crash between repeats the move and adds nothing
  fn fold_caps(s: &str) {
    let key = |l: &str| l.split_once('=').map(|(k, v)| (k.trim().to_owned(), v.trim() == "true"));
    let lines: Vec<_> = s.lines().filter_map(key).filter(|(k, _)| k == "automod_caps").collect();
    // retired switches are read once by `parse` (or dropped) and the file is written again without them
    let retired = s.lines().filter_map(key).any(|(k, _)| RETIRED.contains(&k.as_str()));
    if lines.is_empty() && !retired {
      return;
    }
    if lines.iter().any(|(_, on)| *on) {
      let mut f = store::read("filters").unwrap_or_default();
      if !f.lines().any(|l| l == "caps") {
        f.push_str("caps\n");
        if let Err(e) = store::write("filters", &f) {
          eprintln!("save filters: {e}");
          return;
        }
      }
    }
    if let Err(e) = store::write("settings", &Self::parse(s).render()) {
      eprintln!("save settings: {e}");
    }
  }

  // empty (a fresh start), or at least one line that is a setting we know
  fn usable(s: &str) -> bool {
    let known = |k: &str| {
      schema::def(k).is_some()
        || matches!(k, "zoom" | "tab_side" | "tab_counter")
        || kept::KEYS.contains(&k)
        || RETIRED.contains(&k)
    };
    s.trim().is_empty() || s.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| known(k.trim())))
  }

  // written half a second after the last change, off the ui thread (a zoom wheel is a change per notch);
  // `store::flush` on the way out writes it at once
  pub fn save(&self) {
    store::write_later("settings", &self.render());
  }
}

// settings that are gone: a file that still holds one is rewritten without it, and a synced value is never read.
// the feed tags in chat are always shown now. no cut key is ever read back
const RETIRED: [&str; 9] = [
  "emote_size",
  "emoji_size",
  "text_badges",
  "stream_stats",
  "paint_motion",
  "inline_dm",
  "inline_op",
  "inline_mop",
  "inline_re",
];

// slash commands handled here, never sent to a platform
#[derive(PartialEq, Eq, Debug)]
pub enum Local {
  // a switch from the schema table, by id (`/vi`, `/glow`, `/hidebots`...)
  Toggle(&'static str),
  // /zebra on, /zebra off: that value, never a flip
  Switch(&'static str, bool),
  // `/zoom 1.5`; None = no usable number
  Zoom(Option<u16>),
  // `/tabs left`; None = no such side
  Side(Option<Side>),
  // `/tabcounter heat`; None = no such mode
  Counter(Option<Counter>),
  // `/emotesize 2x`: a row by id and the value's place in its names; None = no such value
  Pick(&'static str, Option<usize>),
  // `/modbuttons x 1m ban`: a button row by id and what was typed after it
  Buttons(&'static str, String),
  // `/pingfile ~/Sounds/Ding.wav`: a words row by id and what was typed after it, case and spaces kept
  Text(&'static str, String),
  // `/hide feed`, `/show mentions`; None = no such tab
  Tab(Option<Kind>, bool),
  // the settings screen, the key map
  Settings,
  // /reset: every look and behaviour back to its default (asks first)
  Reset,
  // /exportsettings, /importsettings: the settings backup file
  SettingsOut,
  SettingsIn,
  Keys,
  // /help <command>: that command's line
  Help(String),
  // /tour: the first-run tour again
  Tour,
  // /login [platform], /logout, /account: who you are
  Login(String),
  Logout,
  Account,
  // /following, /live: who you follow that is live
  Following,
  // /import: your twitch follows, picked into tabs
  Import,
  // /allowfollows (silent, never prompted for): the twitch sign-in made again with the permission that reads who you follow
  AllowFollows,
  // /emotes: your heatsync emotes, managed
  Emotes,
  // /emotes code | load | name | bring: your list kept on this device (model/emotescmd.rs)
  EmotesDo(super::emotescmd::Sub),
  // /blocked: the twitch room's blocked terms
  Blocked,
  // /summary: the tab's stream stats
  Summary,
  // /status [channel]: the twitch channel's stream and chat modes (this tab's when none is named)
  Status(Option<String>),
  // /predictions: the twitch channel's prediction
  Pred,
  // /modtools: shield, automod, unban requests, chatters
  ModTools,
  // /clearsent: forget what up / down recall
  ClearSent,
  // /lclear: empty this tab's lines (here only)
  Lclear,
  // /saved: the posts you saved
  Saved,
  // /user <name>: their card
  User(String),
  // /tab <name>: go to a tab
  Goto(String),
  // /set <setting> <value>
  Set(String, String),
  // /follow <name> (true), /unfollow <name>
  Follow(String, bool),
}

// a slash word of a setting that folded into another is that row's word now (`/taskbarflash` is `/titleflash`)
fn rename_merged(low: String) -> String {
  let word_len = low.split_whitespace().next().map_or(0, str::len);
  let now = Some(&low[..word_len]).filter(|w| w.starts_with('/')).and_then(schema::merged_into).and_then(|d| d.cmd);
  match now {
    Some(now) => format!("{now}{}", &low[word_len..]),
    None => low,
  }
}

pub fn local_cmd(text: &str) -> Option<Local> {
  let low = rename_merged(text.trim().to_ascii_lowercase());
  if let Some(rest) = low.strip_prefix("/zoom")
    && (rest.is_empty() || rest.starts_with(char::is_whitespace))
  {
    let z = rest.trim().trim_end_matches('%').parse::<f32>().ok().filter(|z| z.is_finite() && *z > 0.0);
    // 1.5 and 150 both mean 150%
    return Some(Local::Zoom(z.map(|z| clamp_zoom(if z < 10.0 { (z * 100.0).round() } else { z.round() } as i32))));
  }
  if let Some(rest) = low.strip_prefix("/tabs")
    && (rest.is_empty() || rest.starts_with(char::is_whitespace))
  {
    return Some(Local::Side(Side::parse(rest)));
  }
  if let Some(rest) = low.strip_prefix("/tabcounter")
    && (rest.is_empty() || rest.starts_with(char::is_whitespace))
  {
    return Some(Local::Counter(Counter::parse(rest)));
  }
  let (word, arg) = low.split_once(char::is_whitespace).unwrap_or((&low, ""));
  // a switch takes on / off (bare flips it); any other word is no command, and the box says how it is used
  if let Some(d) = schema::switch_for(word)
    && !arg.trim().is_empty()
  {
    return super::quick::switch(arg).map(|on| Local::Switch(d.id, on));
  }
  if let Some(d) = schema::by_cmd(word)
    && let Ctl::Pick(c, ..) = d.ctl
  {
    return Some(Local::Pick(d.id, c.names.iter().position(|n| *n == arg.trim())));
  }
  if let Some(d) = schema::by_cmd(word)
    && matches!(d.ctl, Ctl::Buttons(..))
  {
    return Some(Local::Buttons(d.id, arg.trim().to_owned()));
  }
  if let Some(d) = schema::by_cmd(word)
    && matches!(d.ctl, Ctl::Text(..))
  {
    // the words keep their case: `low` is only for finding the command
    let arg = text.trim().split_once(char::is_whitespace).map_or("", |(_, a)| a.trim());
    return Some(Local::Text(d.id, arg.to_owned()));
  }
  for (word, on) in [("/hide", false), ("/show", true)] {
    if let Some(rest) = low.strip_prefix(word)
      && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
      let kind = Kind::parse(rest);
      // `/hide bob` is the filter (hide a person in this tab), not a tab switch
      if word == "/hide" && kind.is_none() && !rest.trim().is_empty() {
        return None;
      }
      return Some(Local::Tab(kind, on));
    }
  }
  // the rest keep their case: names and values
  let (head, tail) = text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
  let tail = tail.trim();
  match head.to_ascii_lowercase().as_str() {
    "/user" | "/u" => return Some(Local::User(tail.to_owned())),
    "/follow" => return Some(Local::Follow(tail.to_owned(), true)),
    "/unfollow" => return Some(Local::Follow(tail.to_owned(), false)),
    "/tab" => return Some(Local::Goto(tail.to_owned())),
    "/login" => return Some(Local::Login(tail.to_ascii_lowercase())),
    // the built-in tabs by their own word (the terminal's), the same as /tab <name>
    "/mentions" | "/feed" | "/whispers" | "/modlog" if tail.is_empty() => {
      return Some(Local::Goto(head[1..].to_ascii_lowercase()));
    }
    "/status" | "/modes" => {
      // a channel is one twitch name; anything else is no command, and the box keeps it
      let chan = tail.trim_start_matches('#').to_ascii_lowercase();
      return match tail.is_empty() {
        true => Some(Local::Status(None)),
        false => super::ident::twitch_login(&chan).then_some(Local::Status(Some(chan))),
      };
    }
    // a command that is listed; any other word is no command, and the box keeps it
    "/help" | "/keys" | "/?" if !tail.is_empty() => {
      let name = format!("/{}", tail.trim_start_matches('/').to_ascii_lowercase());
      return super::slash::all().iter().any(|c| c.name == name).then_some(Local::Help(name));
    }
    "/emotes" if !tail.is_empty() => return super::emotescmd::parse(tail).map(Local::EmotesDo),
    "/set" => {
      let (k, v) = tail.split_once(char::is_whitespace).unwrap_or((tail, ""));
      return Some(Local::Set(k.to_owned(), v.trim().to_owned()));
    }
    _ => {}
  }
  match low.as_str() {
    "/settings" => Some(Local::Settings),
    "/reset" => Some(Local::Reset),
    "/exportsettings" => Some(Local::SettingsOut),
    "/importsettings" => Some(Local::SettingsIn),
    "/keys" | "/help" | "/?" => Some(Local::Keys),
    "/tour" => Some(Local::Tour),
    "/logout" => Some(Local::Logout),
    "/account" => Some(Local::Account),
    "/following" | "/live" => Some(Local::Following),
    "/import" => Some(Local::Import),
    "/allowfollows" => Some(Local::AllowFollows),
    "/emotes" => Some(Local::Emotes),
    "/lclear" | "/lc" => Some(Local::Lclear),
    "/saved" => Some(Local::Saved),
    "/clearsent" => Some(Local::ClearSent),
    "/blocked" => Some(Local::Blocked),
    "/summary" => Some(Local::Summary),
    "/predictions" => Some(Local::Pred),
    "/modtools" | "/unbanrequests" => Some(Local::ModTools),
    w => schema::switch_for(w).map(|d| Local::Toggle(d.id)),
  }
}

#[cfg(test)]
mod tests_trim;

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_seeded_unread_tab_number_is_cleared_once() {
    assert_eq!(Settings::parse("tab_counter=unread\n").tab_counter, Counter::Off);
    assert_eq!(Settings::parse("tab_counter=unread\ntab_counter_off=1\n").tab_counter, Counter::Unread);
    assert_eq!(Settings::parse("tab_counter=heat\n").tab_counter, Counter::Heat);
    assert!(Settings::default().render().contains("tab_counter_off=1"));
  }

  #[test]
  fn a_seeded_emotes_first_list_moves_to_emoji_once() {
    assert_eq!(Settings::parse("colon_list=emotes\n").colon_list, ColonList::Emoji);
    assert_eq!(Settings::parse("colon_list=emoji_only\n").colon_list, ColonList::EmojiOnly);
    assert_eq!(Settings::parse("colon_list=emotes\ncolon_off=1\n").colon_list, ColonList::Emotes);
    let chosen = Settings { colon_list: ColonList::Emotes, ..Settings::default() };
    assert_eq!(Settings::parse(&chosen.render()).colon_list, ColonList::Emotes);
  }

  #[test]
  fn a_seeded_stripe_is_cleared_once() {
    assert!(!Settings::parse("zebra=true\n").zebra && !Settings::parse("zebra=false\n").zebra);
    assert!(Settings::parse("zebra=true\nzebra_off=1\n").zebra);
    let on = Settings { zebra: true, ..Settings::default() };
    assert!(Settings::parse(&on.render()).zebra && !Settings::parse(&Settings::default().render()).zebra);
  }

  #[test]
  fn a_seeded_mention_volume_is_cleared_once() {
    assert_eq!(Settings::default().mention_volume, Volume::V0);
    assert_eq!(Settings::parse("mention_volume=30\n").mention_volume, Volume::V0);
    assert_eq!(Settings::parse("mention_volume=30\nmention_off=1\n").mention_volume, Volume::V30);
    let up = Settings { mention_volume: Volume::V50, ..Settings::default() };
    assert_eq!(Settings::parse(&up.render()).mention_volume, Volume::V50);
    assert_eq!(Settings::parse(&Settings::default().render()).mention_volume, Volume::V0);
  }

  #[test]
  fn defaults() {
    assert_eq!(
      Settings::default(),
      Settings {
        zoom: 100,
        tab_side: Side::Top,
        tab_counter: Counter::Off,
        vi: false,
        auto_hide: false,
        type_start: false,
        hjkl_tabs: false,
        timestamps: false,
        time_fmt: TimeFmt::H24,
        language: Language::Auto,
        timestamp_seconds: false,
        zebra: false,
        filter_bar: false,
        readable: true,
        platform_tags: true,
        avatars: false,
        big_emote_lines: false,
        font_family: Inline::new(),
        theme: Scheme::Heatsync,
        theme_custom: Inline::new(),
        animate_emotes: Animate::Always,
        animate_paints: Motion::Always,
        right_click: RightClick::Menu,
        dim_timeouts: true,
        collapse_timeouts: true,
        first_glow: true,
        read_line: true,
        paints: true,
        hs_paints: true,
        third_party_badges: true,
        sub_flair: true,
        heat_bars: true,
        pronouns: true,
        ev_online: true,
        live_click_watch: false,
        tab_light: true,
        ev_offline: false,
        ev_game: true,
        ev_raid: true,
        ev_sub: true,
        ev_redeem: true,
        ev_pred: true,
        ev_hype: true,
        community_mutes: false,
        moments: true,
        feed_op: true,
        feed_mop: true,
        feed_re: true,
        whisper_toast: true,
        media: true,
        link_previews: true,
        links: true,
        render_inventory: true,
        suggest_inventory: true,
        fold_emotes: false,
        holiday_first: false,
        picker_room_only: false,
        colon_list: ColonList::Emoji,
        tab_list: false,
        personal_emotes: true,
        tab_feed: true,
        tab_whispers: true,
        tab_mentions: true,
        tab_pinned: false,
        tab_modlog: false,
        notify: false,
        title_flash: true,
        mention_volume: Volume::V0,
        mention_sound_when: MentionWhen::Away,
        sr_announce: SrAnnounce::All,
        remember_sent: true,
        share_emotes: true,
        ping_sound: PingSound::Ping,
        ping_file: Inline::new(),
        streamer: Streamer::Off,
        streamer_sounds: false,
        updates: true,
        chat_logs: false,
        hide_bots: false,
        hide_anon: false,
        feed_oldest: false,
        hide_cmds: false,
        hide_dupes: false,
        confirm_ban: false,
        mod_buttons: 0,
        hover_reply: true,
        show_nsfw: false,
        show_violence: false,
        show_drugs: false,
        show_hate: false,
        kept: Kept::default()
      }
    );
    assert_eq!(Settings::parse(""), Settings::default());
    assert_eq!(Settings::parse("garbage\nvi\n=true\nvi=maybe"), Settings::default());
  }

  // the old "normal" preset left zebra, tags, paints, stats and emoji size as they were: a reset must not
  #[test]
  fn reset_puts_back_every_saved_setting_but_the_tabs_on_the_bar() {
    let mut s = Settings::default();
    // a derived row (the clock) only reads and writes the keys of the rows beside it, which move on their own
    for d in schema::DEFS.iter().filter(|d| !d.derived()) {
      match d.ctl {
        Ctl::Pill(get, set) => {
          let v = !get(&s);
          set(&mut s, v)
        }
        Ctl::Pick(c, get, set) => {
          let v = (get(&s) + 1) % c.names.len();
          set(&mut s, v)
        }
        Ctl::Buttons(_, set) => set(&mut s, 0b101),
        // the theme code takes a code, not words
        Ctl::Text(w) => assert!((w.put)(&mut s, if d.id == "theme_code" { "nord" } else { "Some Words.wav" })),
        _ => {}
      }
    }
    (s.zoom, s.tab_side, s.tab_counter) = (150, Side::Left, Counter::Heat);
    // the test really moved every line the file keeps
    let (was, now) = (Settings::default().render(), s.render());
    for (a, b) in was.lines().zip(now.lines()) {
      // the one-time marker for the off default is not a setting: it is written the same every time
      if a == "tab_counter_off=1" || a == "zebra_off=1" || a == "mention_off=1" || a == "colon_off=1" {
        continue;
      }
      assert_ne!(a, b, "the test left {a} alone");
    }
    let mut want = Settings::default();
    (want.tab_feed, want.tab_whispers, want.tab_mentions, want.tab_pinned, want.tab_modlog) =
      (s.tab_feed, s.tab_whispers, s.tab_mentions, s.tab_pinned, s.tab_modlog);
    assert_eq!(s.reset(), want);
    // and the same through the file
    assert_eq!(Settings::parse(&s.reset().render()), want);
  }

  // bttv, ffz and chatterino badges were three switches: the one that replaces them is on if any was, once, and
  // the old lines are never read again
  #[test]
  fn the_three_badge_switches_become_one_that_is_on_if_any_was() {
    let all = |a: bool, b: bool, c: bool| format!("vi=true\nbttv_badges={a}\nffz_badges={b}\nchatterino_badges={c}\n");
    assert!(Settings::parse(&all(false, true, false)).third_party_badges);
    assert!(Settings::parse(&all(false, false, true)).third_party_badges);
    let off = Settings::parse(&all(false, false, false));
    assert!(!off.third_party_badges && off.vi, "all three off: off, and the rest of the file is kept");
    // run twice: what is written back holds the one switch, and loading that changes nothing
    let back = Settings::parse(&off.render());
    assert_eq!(back, off);
    assert!(off.render().contains("third_party_badges=false") && !off.render().contains("bttv_badges"));
    // a file with the one switch wins over leftover old lines (an older and a newer run sharing a folder)
    assert!(!Settings::parse("third_party_badges=false\nbttv_badges=true\n").third_party_badges);
    assert!(Settings::parse("bttv_badges=false\nthird_party_badges=true\n").third_party_badges);
    // none of the four: on, the default
    assert!(Settings::parse("vi=true\n").third_party_badges);
  }

  #[test]
  fn roundtrip() {
    for (vi, auto_hide, first_glow, paints, zoom) in [
      (false, false, true, true, 100),
      (true, false, false, false, 130),
      (false, true, true, false, 90),
      (true, true, false, true, 300),
    ] {
      let s = Settings { zoom, vi, auto_hide, first_glow, paints, ev_offline: vi, ev_game: !vi, ..Settings::default() };
      assert_eq!(Settings::parse(&s.render()), s);
    }
    // unknown keys are tolerated
    assert_eq!(Settings::parse("future=1\n vi = true \n"), Settings { vi: true, ..Settings::default() });
  }

  // the all-caps switch is a filter rule now: on, it becomes one hide rule, once; off, it is just dropped
  #[test]
  fn the_old_caps_switch_moves_into_the_rules_once() {
    store::write("settings", "vi=true\nautomod_caps=true\n").unwrap();
    assert!(Settings::load().vi);
    assert!(!store::read("settings").unwrap().contains("automod_caps"));
    let rules = crate::model::filter::Filters::load();
    assert_eq!(rules.rules().len(), 1);
    // loaded again, nothing is left to move
    Settings::load();
    assert_eq!(crate::model::filter::Filters::load().rules().len(), 1);
    store::write("settings", "vi=true\nautomod_caps=false\n").unwrap();
    store::write("filters", "").unwrap();
    Settings::load();
    assert_eq!(crate::model::filter::Filters::load().rules().len(), 0);
  }

  #[test]
  fn the_cut_switches_are_ignored_and_never_written_back() {
    let old = "vi=true\nemote_size=4x\nemoji_size=4x\ntext_badges=true\nstream_stats=false\npaint_motion=false\n\
               inline_dm=true\ninline_op=false\ninline_mop=false\ninline_re=false\nzebra=false\n";
    let s = Settings::parse(old);
    // everything else kept, each cut one at today's default
    assert_eq!(s, Settings { vi: true, zebra: false, ..Settings::default() });
    let out = s.render();
    for gone in RETIRED {
      assert!(!out.lines().any(|l| l.split('=').next() == Some(gone)), "{gone}");
    }
    assert_eq!(Settings::parse(&out), s, "round trip");
    // their slash commands are no longer commands
    for c in [
      "/emotesize 2x",
      "/emojisize 4x",
      "/textbadges",
      "/streamstats",
      "/paintmotion",
      "/inlinedm",
      "/inlineop",
      "/inlinemop",
      "/inlinere",
      "/inlinefeed",
    ] {
      assert_eq!(local_cmd(c), None, "{c}");
    }
    // a file of nothing else is still ours: not set aside
    assert!(Settings::usable("text_badges=true\n"));
  }

  #[test]
  fn each_cut_switch_on_and_off_leaves_the_defaults() {
    for k in [
      "emote_size",
      "emoji_size",
      "text_badges",
      "stream_stats",
      "paint_motion",
      "inline_dm",
      "inline_op",
      "inline_mop",
      "inline_re",
    ] {
      for v in ["true", "false", "1x", "4x", "junk"] {
        assert_eq!(Settings::parse(&format!("{k}={v}\n")), Settings::default(), "{k}={v}");
      }
    }
  }

  // the move is done on load: the file is rewritten once, without the cut keys, and a second load changes nothing
  #[test]
  fn load_rewrites_the_file_without_the_cut_keys() {
    store::write("settings", "vi=true\ntext_badges=true\ninline_op=false\ninline_mop=true\nemote_size=2x\n").unwrap();
    let s = Settings::load();
    assert!(s.vi);
    let file = store::read("settings").unwrap();
    assert!(file.contains("vi=true"));
    for gone in RETIRED {
      assert!(!file.lines().any(|l| l.split('=').next() == Some(gone)), "{gone}");
    }
    assert_eq!(Settings::load(), s);
    assert_eq!(store::read("settings").unwrap(), file);
    // a file of only cut keys is rewritten too, not set aside
    store::write("settings", "paint_motion=false\n").unwrap();
    assert_eq!(Settings::load(), Settings::default());
    assert!(store::take_notes().is_empty());
    assert!(!store::read("settings").unwrap().contains("paint_motion"));
  }

  // the store's scratch folder is per test thread, so this never sees the real settings
  #[test]
  fn a_file_that_is_not_settings_is_set_aside_not_dropped() {
    store::write("settings", "this is not\na settings file\n").unwrap();
    assert_eq!(Settings::load(), Settings::default());
    let said = store::take_notes();
    assert_eq!(said, ["your settings file was unreadable; saved a copy as settings.bak and started fresh"]);
    assert_eq!(store::read("settings.bak").as_deref(), Some("this is not\na settings file\n"));
    assert!(store::read("settings").is_none(), "moved, not copied");
    // bytes that are not text at all
    std::fs::write(store::path_of("settings").unwrap(), [0xde, 0xad, 0xbe, 0xef, b'\n', 0x00]).unwrap();
    assert_eq!(Settings::load(), Settings::default());
    assert_eq!(store::take_notes().len(), 1);
    // a real file, an empty one and a missing one are not news
    Settings { vi: true, ..Settings::default() }.save();
    assert!(Settings::load().vi);
    store::write("settings", "  \n").unwrap();
    assert_eq!(Settings::load(), Settings::default());
    store::remove("settings");
    assert_eq!(Settings::load(), Settings::default());
    assert!(store::take_notes().is_empty());
  }

  #[test]
  fn tab_side_parses_saves_and_steps() {
    assert_eq!(Settings::parse("tab_side=left").tab_side, Side::Left);
    assert_eq!(Settings::parse("tab_side=sideways").tab_side, Side::Top);
    let s = Settings { tab_side: Side::Bottom, ..Settings::default() };
    assert_eq!(Settings::parse(&s.render()), s);
    assert_eq!(Side::Top.step(false), Side::Left);
    assert_eq!(Side::Left.step(true), Side::Top);
    assert_eq!(local_cmd("/tabs Right"), Some(Local::Side(Some(Side::Right))));
    assert_eq!(local_cmd("/tabs"), Some(Local::Side(None)));
    assert_eq!(Settings::parse("tab_counter=heat").tab_counter, Counter::Heat);
    assert_eq!(Settings::default().tab_counter, Counter::Off);
    let s = Settings { tab_counter: Counter::Unread, ..Settings::default() };
    assert_eq!(Settings::parse(&s.render()).tab_counter, Counter::Unread);
    assert_eq!(Counter::Off.step(false), Counter::Heat);
    assert_eq!(local_cmd("/tabcounter heat"), Some(Local::Counter(Some(Counter::Heat))));
    assert_eq!(local_cmd("/tabsy"), None);
  }

  #[test]
  fn chat_look_defaults_follow_the_ext() {
    let d = Settings::default();
    assert!(!d.timestamps && !d.zebra && d.readable && d.platform_tags && d.dim_timeouts);
    assert_eq!((d.time_fmt, d.animate_emotes), (TimeFmt::H24, Animate::Always));
  }

  #[test]
  fn chat_look_switches_parse_and_save() {
    let s = Settings::parse(
      "timestamps=true\nzebra=true\nzebra_off=1\nreadable=false\nplatform_tags=false\ndim_timeouts=false\n\
       time_fmt=12h\nanimate_emotes=never\n",
    );
    assert!(s.timestamps && s.zebra && !s.readable && !s.platform_tags && !s.dim_timeouts);
    assert_eq!((s.time_fmt, s.animate_emotes), (TimeFmt::H12, Animate::Never));
    assert_eq!(Settings::parse(&s.render()), s);
    // a value that isn't one of the names leaves the default
    let bad = Settings::parse("time_fmt=9h\nanimate_emotes=sometimes");
    assert_eq!(bad, Settings::default());
    assert_eq!(TimeFmt::CHOICE.usage, "<24h|12h>");
    assert_eq!(Animate::CHOICE.usage, "<always|never|hover>");
  }

  // two settings are gone (the emote provider pick, partial links): a file from before still loads, keeps every
  // other setting, is written back without them, and their commands are no longer commands
  #[test]
  fn the_dropped_provider_and_partial_link_settings_are_ignored_quietly() {
    let old = "vi=true\nemote_provider=bttv\npartial_links=false\nzebra=false\n";
    let s = Settings::parse(old);
    assert!(s.vi && !s.zebra);
    assert_eq!(s, Settings { vi: true, zebra: false, ..Settings::default() });
    assert!(!s.render().contains("emote_provider") && !s.render().contains("partial_links"));
    assert_eq!(local_cmd("/emoteprovider bttv"), None);
    assert_eq!(local_cmd("/partiallinks"), None);
  }

  #[test]
  fn chat_look_commands() {
    assert_eq!(local_cmd("/timestamps"), Some(Local::Toggle("timestamps")));
    assert_eq!(local_cmd("/zebra"), Some(Local::Toggle("zebra")));
    assert_eq!(local_cmd("/readable"), Some(Local::Toggle("readable")));
    assert_eq!(local_cmd("/platformtags"), Some(Local::Toggle("platform_tags")));
    assert_eq!(local_cmd("/dimtimeouts"), Some(Local::Toggle("dim_timeouts")));
    assert_eq!(local_cmd("/timeformat 12h"), Some(Local::Pick("time_fmt", Some(1))));
    assert_eq!(local_cmd("/animateemotes never"), Some(Local::Pick("animate_emotes", Some(1))));
    assert_eq!(local_cmd("/animateemotes hover"), Some(Local::Pick("animate_emotes", Some(2))));
    assert_eq!(local_cmd("/animateemotes sometimes"), Some(Local::Pick("animate_emotes", None)));
    assert_eq!(local_cmd("/pingsound chime"), Some(Local::Pick("ping_sound", Some(3))));
    assert_eq!(local_cmd("/pingsound custom"), Some(Local::Pick("ping_sound", Some(4))));
    assert_eq!(local_cmd("/pingsound bell"), Some(Local::Pick("ping_sound", None)));
  }

  // words rows keep what was typed: case, spaces, and nothing typed asks what it is now
  #[test]
  fn words_rows_keep_their_case_and_spaces() {
    let text = |id: &str, s: &str| Some(Local::Text(schema::def(id).unwrap().id, s.to_owned()));
    assert_eq!(local_cmd("/pingfile ~/My Sounds/Ding.WAV"), text("ping_file", "~/My Sounds/Ding.WAV"));
    assert_eq!(local_cmd("  /PINGFILE   /a/B c.wav  "), text("ping_file", "/a/B c.wav"));
    assert_eq!(local_cmd("/pingfile"), text("ping_file", ""));
    assert_eq!(local_cmd("/pingfile off"), text("ping_file", "off"));
  }

  // a words row is read from and written to the file as typed; a value that doesn't fit is left out
  #[test]
  fn words_rows_survive_the_file_and_a_hostile_one() {
    let mut s = Settings::default();
    let d = schema::def("ping_file").unwrap();
    assert!(d.text_put(&mut s, "/Some Dir/Ding=1.WAV"), "an equals sign is just a letter");
    assert!(s.render().contains("ping_file=/Some Dir/Ding=1.WAV\n"));
    assert_eq!(Settings::parse(&s.render()), s);
    // too long for the room, or a control character: the line is ignored, the default stays
    let long = format!("vi=true\nping_file={}\n", "x".repeat(PATH_MAX + 1));
    let got = Settings::parse(&long);
    assert!(got.vi && got.ping_file.is_empty());
    assert!(Settings::parse("ping_file=a\u{7}b\n").ping_file.is_empty());
    assert_eq!(Settings::parse("ping_file=\n").ping_file.as_str(), "");
    assert_eq!(Settings::parse("ping_sound=custom\n").ping_sound, PingSound::Custom);
    assert_eq!(Settings::parse("ping_sound=bell\n").ping_sound, PingSound::Ping);
    assert_eq!(PingSound::Chime.preset(), Some(Preset::Chime));
    assert_eq!(PingSound::Custom.preset(), None);
  }

  // a switch holds true or false: any other word in the file leaves it at its default, on or off
  #[test]
  fn a_switch_with_a_junk_word_keeps_its_default() {
    let d = Settings::default();
    assert!(!d.zebra && !d.vi);
    let got = Settings::parse("zebra=maybe\nvi=1\ntimestamps=\n");
    assert!(!got.zebra && !got.vi && !got.timestamps);
    let got = Settings::parse("zebra=true\nzebra_off=1\nvi=true\n");
    assert!(got.zebra && got.vi);
  }

  #[test]
  fn zoom_clamps_steps_and_parses() {
    assert_eq!(clamp_zoom(0), 90);
    assert_eq!(clamp_zoom(1000), 300);
    assert_eq!(clamp_zoom(130), 130);
    assert_eq!(Settings::parse("zoom=9").zoom, 300);
    assert_eq!(Settings::parse("zoom=0.1").zoom, 90);
    assert_eq!(Settings::parse("zoom=0.5").zoom, 90);
    assert_eq!(Settings::parse("zoom=nan").zoom, 100);
    assert_eq!(Settings::parse("zoom=junk").zoom, 100);
    assert_eq!(Settings::parse("zoom=1.3").zoom, 130);
    assert!((Settings { zoom: 130, ..Settings::default() }.scale() - 1.3).abs() < 1e-6);
    // ten steps up from native never drifts off the 10% grid
    let mut z = 100;
    for _ in 0..10 {
      z = clamp_zoom(z as i32 + ZOOM_STEP as i32);
    }
    assert_eq!(z, 200);
    assert_eq!(local_cmd("/zoom 1.5"), Some(Local::Zoom(Some(150))));
    assert_eq!(local_cmd("/zoom 150%"), Some(Local::Zoom(Some(150))));
    assert_eq!(local_cmd("/zoom 99"), Some(Local::Zoom(Some(99))));
    assert_eq!(local_cmd("/zoom 9"), Some(Local::Zoom(Some(300))));
    assert_eq!(local_cmd("/zoom"), Some(Local::Zoom(None)));
    assert_eq!(local_cmd("/zoom abc"), Some(Local::Zoom(None)));
    assert_eq!(local_cmd("/zoomer"), None);
  }

  #[test]
  fn tab_and_notify_commands() {
    assert_eq!(local_cmd("/hide feed"), Some(Local::Tab(Some(Kind::Feed), false)));
    assert_eq!(local_cmd("/SHOW  Mentions"), Some(Local::Tab(Some(Kind::Mentions), true)));
    assert_eq!(local_cmd("/hide"), Some(Local::Tab(None, false)));
    // a name after /hide is the user filter, handled elsewhere
    assert_eq!(local_cmd("/hide bob"), None);
    assert_eq!(local_cmd("/show nope"), Some(Local::Tab(None, true)));
    assert_eq!(local_cmd("/hidden"), None);
    assert_eq!(local_cmd("/notify"), Some(Local::Toggle("notify")));
    let mut s = Settings::default();
    s.show(Kind::Whispers, false);
    s.notify = true;
    let back = Settings::parse(&s.render());
    assert!(!back.shown(Kind::Whispers) && back.shown(Kind::Feed) && back.notify);
    assert!(back.shown(Kind::Chat));
  }

  // the notifs tab is gone: a settings file from when it was there loads clean, keeps every other
  // setting, and is written back without it. /show notifs is no tab, just the usage line
  #[test]
  fn a_saved_notifs_tab_is_ignored() {
    let old = "vi=true\ntab_notifs=false\ntab_whispers=false\nzoom=1.5\nnotifs=true\n";
    assert!(Settings::usable(old));
    let s = Settings::parse(old);
    assert!(s.vi && !s.shown(Kind::Whispers) && s.shown(Kind::Mentions) && s.zoom > 100);
    assert!(!s.render().contains("notifs"));
    assert!(!Settings::usable("tab_notifs=true\n"), "a file of only that names nothing of ours");
    assert_eq!(Kind::parse("notifs"), None);
    assert_eq!(local_cmd("/show notifs"), Some(Local::Tab(None, true)));
    assert_eq!(local_cmd("/hide notifs"), None, "a name after /hide is the user filter");
  }

  #[test]
  fn slash_commands() {
    assert_eq!(local_cmd("/vi"), Some(Local::Toggle("vi")));
    assert_eq!(local_cmd("  /AutoHide "), Some(Local::Toggle("auto_hide")));
    assert_eq!(local_cmd("/vi now"), None);
    // a switch takes on / off (its word, any case); a bare one flips; anything else is not a command
    assert_eq!(local_cmd("/zebra off"), Some(Local::Switch("zebra", false)));
    assert_eq!(local_cmd("/vi  ON "), Some(Local::Switch("vi", true)));
    assert_eq!(local_cmd("/hidebots on"), Some(Local::Switch("hide_bots", true)));
    assert_eq!(local_cmd("/zebra off now"), None);
    // /status and /modes take a channel, /help a command
    assert_eq!(local_cmd("/Mentions"), Some(Local::Goto("mentions".into())));
    assert_eq!(local_cmd("/feed"), Some(Local::Goto("feed".into())));
    assert_eq!(local_cmd("/whispers"), Some(Local::Goto("whispers".into())));
    assert_eq!(local_cmd("/modlog"), Some(Local::Goto("modlog".into())));
    assert_eq!(local_cmd("/feed x"), None);
    assert_eq!(local_cmd("/status"), Some(Local::Status(None)));
    assert_eq!(local_cmd("/Status #SomeChannel"), Some(Local::Status(Some("somechannel".into()))));
    assert_eq!(local_cmd("/modes fo_one"), Some(Local::Status(Some("fo_one".into()))));
    assert_eq!(local_cmd("/help ban"), Some(Local::Help("/ban".into())));
    assert_eq!(local_cmd("/?  /ban"), Some(Local::Help("/ban".into())));
    assert_eq!(local_cmd("/help nosuchthing"), None);
    assert_eq!(local_cmd("/status not a channel"), None);
    assert_eq!(local_cmd("/emotes refresh"), None);
    assert_eq!(local_cmd("/live x"), None);
    assert_eq!(local_cmd("vi"), None);
    assert_eq!(local_cmd("/me waves"), None);
    assert_eq!(local_cmd("/hidebots"), Some(Local::Toggle("hide_bots")));
    assert_eq!(local_cmd("/settings"), Some(Local::Settings));
    assert_eq!(local_cmd("/KEYS"), Some(Local::Keys));
    assert_eq!(local_cmd("/login"), Some(Local::Login(String::new())));
    assert_eq!(local_cmd("/login  Kick "), Some(Local::Login("kick".into())));
    assert_eq!(local_cmd("/logout"), Some(Local::Logout));
    assert_eq!(local_cmd("/ACCOUNT"), Some(Local::Account));
    assert_eq!(local_cmd("/Following"), Some(Local::Following));
    assert_eq!(local_cmd("/live"), Some(Local::Following));
    assert_eq!(local_cmd("/Import"), Some(Local::Import));
    // every switch in the table answers to its own command
    for d in &schema::DEFS {
      if let (Some(c), Ctl::Pill(..)) = (d.cmd, d.ctl) {
        assert_eq!(local_cmd(c), Some(Local::Toggle(d.id)));
      }
    }
  }
}
