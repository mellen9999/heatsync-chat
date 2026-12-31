// one chat line, platform-neutral. body is the user's text; emote spans index into it
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
  Twitch,
  Kick,
  Youtube,
}

impl Platform {
  // the most characters one line may carry there (ext send-targets.js CHAT_MAX_LEN)
  pub const fn max_chars(self) -> usize {
    match self {
      Platform::Twitch | Platform::Kick => 500,
      Platform::Youtube => 200,
    }
  }

  // "twitch" | "kick" | "youtube" ("yt" too): how the server and the lists spell a platform
  pub fn from_name(s: &str) -> Option<Self> {
    match s {
      "twitch" => Some(Platform::Twitch),
      "kick" => Some(Platform::Kick),
      "youtube" | "yt" => Some(Platform::Youtube),
      _ => None,
    }
  }

  pub fn name(self) -> &'static str {
    match self {
      Platform::Twitch => "twitch",
      Platform::Kick => "kick",
      Platform::Youtube => "youtube",
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  Chat,
  // /me — body takes the name color
  Action,
  // server/system line (timeouts, subs, raids, notices)
  System,
  // a stream line (went live, switched game, offline): drawn under the streamer's name like a /me,
  // but nobody said it, so it is never picked, replied to, moderated, logged or counted as chat
  Event,
}

impl Kind {
  // a person's line, as opposed to a notice or a stream line
  pub fn said(self) -> bool {
    matches!(self, Kind::Chat | Kind::Action)
  }
}

pub mod flag {
  pub const CLEARED: u16 = 1;
  pub const FIRST: u16 = 1 << 1;
  pub const HIGHLIGHTED: u16 = 1 << 2;
  pub const HISTORY: u16 = 1 << 3;
  // our own line, echoed from USERSTATE (no emote positions: resolve twitch globals by name)
  pub const OWN: u16 = 1 << 4;
  // bit 5 is free: it marked a person's first line this session (the yellow edge, gone); an old saved file may still carry it
  // the dim red fill: the line mentions you (the ext's mention tint) or a send that failed
  pub const ALERT: u16 = 1 << 6;
  // white edge: something you sent (whispers), as the extension draws it
  pub const BRAND: u16 = 1 << 7;
  // with CLEARED: the grey is a deleted line (stays grey), not a ban or timeout (an unban lifts it)
  pub const DELETED: u16 = 1 << 8;
  // the app's own words about what you just did (`Message::status`), or a room's 7tv set edit: no platform
  // said it, so no mark
  pub const STATUS: u16 = 1 << 9;
  // a line enter presses (the feed's views line and its "more" line): it can be picked like a person's line
  pub const ACTION: u16 = 1 << 10;
}

// what kind of event a notice row is (ext main.js noticeKind): its words take the kind's color, bold,
// and the row the same color down its left (the ext's ring). the ui owns the colors
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notice {
  #[default]
  Plain,
  // sub, resub, gifts (twitch and kick)
  Sub,
  Raid,
  // a bits badge tier, a charity gift, kick's KICKs
  Bits,
  // a mod's anniversary (twitch modiversary)
  ModAnniv,
  Announce,
  Streak,
  Milestone,
  // someone's line sent with a channel-point reward
  Redeem,
}

// a run of text with its own ink, drawn around the name (feed ids/heat, whisper arrows)
#[derive(Clone, Debug)]
pub struct Seg {
  pub text: Box<str>,
  pub ink: u32,
  pub bold: bool,
}

/// `have` and `more` as one list of chats, each once, in twitch, kick, youtube order
pub fn union_legs(have: &[Platform], more: &[Platform]) -> Box<[Platform]> {
  [Platform::Twitch, Platform::Kick, Platform::Youtube]
    .into_iter()
    .filter(|p| have.contains(p) || more.contains(p))
    .collect()
}

// what only some lines carry, boxed so ordinary chat pays one pointer
#[derive(Clone, Debug, Default)]
pub struct Extra {
  // the room the line came from (mentions tab): resolves its emotes/badges and shows as a tag
  pub chan: Box<str>,
  // a tab that reads several channels of this line's platform stamps where it came from: the channel (what mod
  // actions and replies act on), the emote room an extra channel reads against (empty for the tab's own channel of
  // the platform: the tab's room), and the tile number its mark wears (`[T2]`; 0 = none)
  pub src: Box<str>,
  pub leg: Box<str>,
  pub tile: u8,
  // drawn before the name / between the name and the colon
  pub head: Box<[Seg]>,
  pub tail: Box<[Seg]>,
  // left edge color when no flag asks for one (feed posts: the heat tier); 0 = none
  pub edge: u32,
  // whose paint the name wears when the line's own platform/user_id can't say (a feed post by a kick author)
  pub paint: Option<crate::cosmetics::id::PaintId>,
  // a feed post's media (model::post::pic)
  pub pic: Option<Box<Pic>>,
  // a feed post's reaction chips, drawn on a line of their own under it (model::reaction)
  pub react: Box<[crate::model::reaction::Reaction]>,
  // a stream line whose name color the frame didn't give: it follows what the app learns of them later
  pub late: bool,
  // the same line's streamer id (paint, `+`, badges) still unknown: it is filled in when a lookup lands
  pub late_id: bool,
  // an automod hold's row: its allow / deny, or how it ended
  pub held: Option<Box<crate::model::held::Row>>,
  // the event a notice row tells of (its system line's color)
  pub notice: Notice,
  // a cheer: the `N bits` chip before the badges
  pub bits: u32,
  // what the sender's own app said a word of this line is (their pick: tab, the picker). it draws over the
  // room's emote of that name. an empty url is a pick that was taken down: the word stays a word
  pub picks: Box<[HsEmote]>,
  // the emote ticket the line carried (net::dupe::ticket): its sender's picks wait behind it at heatsync until looked up
  pub ticket: Option<u32>,
  // the row stands for two or more legs of one send (your own fan-out, or copies folded into it): it wears the logo
  // of each chat it is known to be in (`legs`). one chat's line never does, however it was sent (model::mark)
  pub multi: bool,
  // the chats a `multi` row is known to be in: your own send's chats, and each chat whose copy folded into it. the
  // server only counts a send's legs, it never names them, so another person's line it counts alone leaves this
  // short and the row draws no logo (never a wrong one)
  pub legs: Box<[Platform]>,
  // a youtube line's video id as the server said it (checked where it is used): youtube's logo links to it
  pub video: Box<str>,
  // the youtube feed the line came from (its UC id or handle, as the relay named it): youtube's logo links to the
  // channel's page when no video is known
  pub ytchan: Box<str>,
  // a went-live or switched line that more than one platform told (one row, a mark each): the platforms besides
  // the line's own, in the order they told it (model::joinrow)
  pub also: Box<[Platform]>,
  // the go-live or switch row's own name (the row's `id` stays empty, as a live stream row's always was): a later
  // platform's telling of it finds the row by this and marks it where it stands (model::joinrow)
  pub row: Box<str>,
  // a went-live (true) or switch (false) line of a stream, with the game it names in lowercase: what tells a switch
  // that only echoes the go-live beside it (model::stream_events::echoed)
  pub beat: Option<(bool, Box<str>)>,
  // the send id heatsync gave the line (`chat:origin`): rows of one send on several feeds share it
  pub send: Box<str>,
  // the twitch copy of this line's send folded into this row (another platform's copy stood): the row stands for
  // both legs, so its words read in the twitch room, the one whose badges and colour it already borrows. set on
  // the view's own row, never on the message another view holds (ext lendBadges, the emote law's header)
  pub twitch_leg: bool,
  // the ink the whole body is drawn in (a whisper or dm row: cyan words, a link white and underlined); 0 = the row's own
  pub words: u32,
  // the head already wears the row's one mark (a whisper's [T]/[H], a notification's [H]): no platform tag over it
  pub branded: bool,
  // whose heatsync emotes the row's words may read as, when the row carries no twitch id of its own (your own
  // whisper rows: you are the sender, your name shows "you"); 0 = none
  pub sender: u64,
  // the line it answers and the first line of its chain (model::chain); empty = none
  pub parent: Box<str>,
  pub root: Box<str>,
  // a went-live line: a click or enter on it opens its channel (its tab, else the temp tab)
  pub opens: bool,
  // a went-live line with a title: the channel that title is read in (its emotes are that streamer's own,
  // whichever tab shows the row; emotes/title.rs)
  pub title: Option<(Platform, Box<str>)>,
  // a went-live / switched / offline line: its row menu can stop that channel's event lines (followevents.rs)
  pub hideable: bool,
  // twitch shared chat: the room the line was said in when that is not this one (its numeric room id),
  // and the line's id there. every room in a session gets the same line under the same source id
  pub shared: Box<str>,
  pub source: Box<str>,
  // a power-up: the message effect's name (`simmer`), and a gigantified last emote
  pub fx: Box<str>,
  pub giant: bool,
  // msg-id=user-intro (someone introducing themselves: the `new here` chip) and returning-chatter=1
  pub intro: bool,
  pub returning: bool,
  // a person timed out or banned: the row joins the run of them just above it (model::runs)
  pub run: Option<Box<crate::model::runs::Run>>,
  // a feed post's bold and underlined runs, in bytes of the body (model::markup)
  pub marks: Box<[crate::model::markup::Mark]>,
  // a twitch gif-keyboard line: the picture heatsync named for its caption (`chat:gif`, model::chatgif)
  pub gif: Option<Box<crate::model::chatgif::Picture>>,
}

impl Extra {
  // the row stands for the chat `own` it was said in and the chat `other` whose copy folded into it: both are
  // known legs now. true when that added one the row did not know
  pub fn stand_for(&mut self, own: Platform, other: Platform) -> bool {
    let had = self.legs.len();
    let mut legs = self.legs.to_vec();
    for p in [own, other] {
      if !legs.contains(&p) {
        legs.push(p);
      }
    }
    self.legs = legs.into();
    self.legs.len() != had
  }
}

// one picture (a video's still), the video it plays, and the size the server named for it ((0, 0) = none)
pub type PicItem = (Box<str>, Option<Box<str>>, (u16, u16));

// a feed post's media as its row shows it: a tag after the words, and in an open thread the pictures
// under them, or the held box with its button
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pic {
  // `[img]` `[gif]` `[vid]` `[3 img]`
  pub tag: Box<str>,
  // what the tag peeks on hover; None = nothing to peek (still in moderation, or withheld)
  pub peek: Option<Box<str>>,
  // drawn under the words (an open thread); else the tag alone
  pub inline: bool,
  pub items: Box<[PicItem]>,
  // the held box's words (`[media hidden — nsfw]`); None = in the clear
  pub hidden: Option<Box<str>>,
  // its button: show, hide, retry, …; None = no button (csam)
  pub button: Option<Box<str>>,
}

// a reply keeps this much of its parent's words (one line of it shows)
pub const REPLY_TEXT: usize = 300;

// image url for a byte range of the body
pub type Placed = (Range<u32>, Box<str>);
// (word, url, zero-width)
pub type HsEmote = (Box<str>, Box<str>, bool);

#[derive(Clone, Debug)]
pub struct Message {
  pub id: Box<str>,
  pub ts: i64,
  pub platform: Platform,
  pub kind: Kind,
  pub flags: u16,
  pub login: Box<str>,
  pub user_id: Box<str>,
  pub nick: Box<str>,
  pub color: u32,
  pub body: Box<str>,
  // platform-native emotes by byte range of body → image url (twitch tag, kick tokens, yt emoji)
  pub emotes: Box<[Placed]>,
  // heatsync emotes the server matched to the SENDER's words by name, from their own inventory: word →
  // (url, zero-width). a name-match is not a pick: it draws only where the room has no emote of that name
  // (a pick is `Extra::picks`). a feed post's refs are here too: a post has no room, so the two read alike
  pub hs: Box<[HsEmote]>,
  // (set, version) pairs from the twitch `badges=` tag
  pub badges: Box<[(Box<str>, Box<str>)]>,
  // `@name` the message replies to, and the start of that line's words
  pub reply_to: Option<Box<str>>,
  pub reply_text: Option<Box<str>>,
  // usernotice system text shown above the user's part (sub/raid/announcement)
  pub system: Option<Box<str>>,
  pub x: Option<Box<Extra>>,
}

impl Message {
  // a chat row as one string: what is before the name, the name, what is after it, then the words (tests)
  #[cfg(test)]
  pub fn line_text(&self) -> String {
    let segs = |g: Option<&[Seg]>| g.unwrap_or(&[]).iter().map(|s| s.text.to_string()).collect::<String>();
    let x = self.x.as_deref();
    format!("{}{}{}: {}", segs(x.map(|x| &*x.head)), self.nick, segs(x.map(|x| &*x.tail)), self.body)
  }

  // a went-live / game / offline line: its channel's event lines can be turned off from its menu
  pub fn hideable(&self) -> bool {
    self.x.as_ref().is_some_and(|x| x.hideable)
  }

  pub fn system(ts: i64, platform: Platform, text: impl Into<Box<str>>) -> Self {
    Message {
      id: "".into(),
      ts,
      platform,
      kind: Kind::System,
      flags: 0,
      login: "".into(),
      user_id: "".into(),
      nick: "".into(),
      color: 0,
      body: text.into(),
      emotes: Box::new([]),
      hs: Box::new([]),
      badges: Box::new([]),
      reply_to: None,
      reply_text: None,
      system: None,
      x: None,
    }
  }

  // a line of yours that did not land: a red row saying why and quoting the words, so they are not lost
  pub fn refused(ts: i64, platform: Platform, why: &str, words: &str) -> Self {
    let cut: String = words.chars().take(60).collect();
    let words = if cut.len() < words.len() { format!("{cut}…") } else { cut };
    let mut m = Message::system(ts, platform, format!("✗ {why} · \"{words}\""));
    m.color = crate::ui::theme::red();
    m
  }

  // a row made by `refused`: red words about a line of yours that did not land
  pub fn is_refusal(&self) -> bool {
    self.kind == Kind::System && self.body.starts_with('✗') && self.color == crate::ui::theme::red()
  }

  // a status line: what the app itself says about what you just did or why it didn't work (App::say). it is
  // not a chat row: no platform said it and heatsync did not carry it, so it wears no mark (model::mark).
  // `Platform::Twitch` is only the field's placeholder here
  pub fn status(ts: i64, text: impl Into<Box<str>>) -> Self {
    let mut m = Self::system(ts, Platform::Twitch, text);
    m.flags |= flag::STATUS;
    m
  }

  pub fn has(&self, f: u16) -> bool {
    self.flags & f != 0
  }

  // the Extra, made when a line first needs one
  pub fn extra(&mut self) -> &mut Extra {
    self.x.get_or_insert_with(Box::default)
  }

  pub fn notice(&self) -> Notice {
    self.x.as_ref().map_or(Notice::Plain, |x| x.notice)
  }

  // a youtube line learns the feed it came from (its UC id or handle as the relay named it): youtube's logo links to
  // that channel's page when the line names no video. a key that is no relay key is not kept
  pub fn stamp_feed(&mut self, key: &str) {
    if self.platform == Platform::Youtube && super::ident::relay_key(key) {
      self.extra().ytchan = key.into();
    }
  }
}
