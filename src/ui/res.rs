// shared render resources: fonts/glyphs, decoded images, emote catalogs, sender inventories
use crate::badges::Badges;
use crate::cosmetics::Cosmetics;
use crate::emotes::Emotes;
use crate::emotes::block::Blocked;
use crate::emotes::personal::Personal;
use crate::emotes::resolve::Sources;
use crate::heatsync::flair::Flairs;
use crate::heatsync::heat::Heats;
use crate::heatsync::senders::Senders;
use crate::images::Images;
use crate::model::chatters::Chatters;
use crate::model::color;
use crate::model::settings::{Animate, Motion, Settings, TimeFmt};

use super::logo::Logo;
use super::name_art::NameArts;
use super::text::Text;

// the emote height in chat, the message box and the picker: the extension's and the site's 32
pub const EMOTE_PX: u16 = 32;
// unicode emoji in a line's words, times the font size
pub const EMOJI_MUL: u16 = 2;
pub const BADGE_PX: u16 = 18;
// the picture beside a name (ext .hs-mc-avatar: 18px square)
pub const AVATAR_PX: u16 = 18;
// tallest inline picture in a chat line (the ext's max-height)
pub const EMBED_PX: u16 = 220;
// a feed thread's picture, and each of several in a grid (ext .hs-feed-media, .hs-feed-media-multi)
pub const MEDIA_PX: u16 = 320;
pub const MEDIA_MULTI_PX: u16 = 180;
// a link preview card's still
pub const CARD_PX: u16 = 64;

// how chat lines look, from the settings: one value, rebuilt whenever one of them moves
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
  pub timestamps: bool,
  pub twelve: bool,
  pub seconds: bool,
  pub zebra: bool,
  pub readable: bool,
  pub tags: bool,
  pub animate_emotes: bool,
  // name paints move: the paint switch on, and the emotes not held still (the emote switch holds both)
  pub paints_move: bool,
  pub dim_timeouts: bool,
  // twitch's first message ever in the channel wears its purple row and label (firstChatterGlow)
  pub first_row: bool,
  // bttv, ffz and chatterino badges per chatter
  pub third_badges: bool,
  // heatsync's own marks before a twitch name
  pub sub_flair: bool,
  pub heat_bars: bool,
  // a picture beside each name
  pub avatars: bool,
  // a line of only emotes draws them twice as big
  pub big_lines: bool,
  // emotes from a heatsync inventory draw (renderInventoryEmotes)
  pub inventory_emotes: bool,
  // a word matches an emote whatever its case (caseInsensitiveEmotes)
  pub fold_emotes: bool,
}

impl Look {
  pub fn of(s: &Settings) -> Self {
    Self {
      timestamps: s.timestamps,
      twelve: s.time_fmt == TimeFmt::H12,
      seconds: s.timestamp_seconds,
      zebra: s.zebra,
      readable: s.readable,
      tags: s.platform_tags,
      animate_emotes: s.animate_emotes != Animate::Never,
      paints_move: s.animate_emotes != Animate::Never && s.animate_paints == Motion::Always,
      dim_timeouts: s.dim_timeouts,
      first_row: s.first_glow,
      third_badges: s.third_party_badges,
      sub_flair: s.sub_flair,
      heat_bars: s.heat_bars,
      avatars: s.avatars,
      big_lines: s.big_emote_lines,
      inventory_emotes: s.render_inventory,
      fold_emotes: s.fold_emotes,
    }
  }

  // the emote box height in chat, before the display scale
  pub fn emote_px(&self) -> u16 {
    EMOTE_PX
  }

  // a name's color as drawn: lifted until it reads on black, or as the platform sent it
  pub fn ink(&self, rgb: u32) -> u32 {
    if self.readable { color::readable(rgb) } else { rgb }
  }
}

impl Default for Look {
  fn default() -> Self {
    Self::of(&Settings::default())
  }
}

pub struct Res {
  pub text: Text,
  pub images: Images,
  pub emotes: Emotes,
  pub badges: Badges,
  pub senders: Senders,
  // the 7tv personal sets 7tv says each chatter owns (their own lines only, see emotes/personal.rs)
  pub personal: Personal,
  pub heats: Heats,
  pub flairs: Flairs,
  pub cosmetics: Cosmetics,
  pub avatars: crate::avatars::Avatars,
  // shared chat's partner rooms by number
  pub rooms: crate::model::rooms::Rooms,
  pub arts: NameArts,
  pub blocked: Blocked,
  // the emotes you pinned: the account's list, here while you are logged in
  pub favorites: crate::emotes::favorites::Favorites,
  // the emotes kept on this device (emotes/yours.rs)
  pub yours: crate::emotes::yours::Yours,
  // holiday emotes first: the season's own picture of a name, as heatsync answered for it this session
  pub variants: crate::model::season_variants::Variants,
  // who the names in message text mean (their color, paint)
  pub chatters: Chatters,
  // twitch cheer words drawn as their art, per room (model/cheermotes.rs)
  pub cheers: crate::model::cheermotes::Cheers,
  pub logo: Logo,
  pub look: Look,
  // your own twitch look per room, lent to your kick and youtube lines
  pub own: crate::model::own_look::Own,
  // link previews under chat lines, per link
  pub previews: crate::model::preview::Previews,
  // inline pictures under chat lines (ext mediaEmbedsEnabled)
  pub media: bool,
  // urls are links at all (ext linksEnabled)
  pub links: bool,
}

impl Res {
  pub fn new(scale: f32) -> Self {
    let text = Text::new(scale);
    Self {
      logo: Logo::new(text.line_px as u32),
      look: Look::default(),
      own: Default::default(),
      text,
      images: Images::new(scale),
      emotes: Emotes::default(),
      badges: Badges::default(),
      senders: Senders::default(),
      personal: Personal::default(),
      heats: Heats::default(),
      flairs: Flairs::default(),
      cosmetics: Cosmetics::default(),
      avatars: Default::default(),
      rooms: Default::default(),
      arts: NameArts::default(),
      blocked: Blocked::load(),
      favorites: crate::emotes::favorites::Favorites::kept(),
      yours: crate::emotes::yours::Yours::load(),
      variants: Default::default(),
      chatters: Chatters::default(),
      cheers: Default::default(),
      previews: Default::default(),
      media: true,
      links: true,
    }
  }

  // the settings that shape drawing
  pub fn apply_look(&mut self, s: &Settings) {
    self.look = Look::of(s);
    // the case setting's indexes are held only while it is on
    if !s.fold_emotes {
      self.emotes.drop_fold();
      self.personal.drop_fold();
      self.senders.drop_fold();
    }
    self.text.language(crate::i18n::current());
    // name paints move or hold still: their own switch, and the emotes' too
    self.arts.set_motion(self.look.paints_move);
  }

  // what a word may become an emote from (`emotes::resolve`, the one render chokepoint)
  pub fn sources(&mut self) -> Sources<'_> {
    Sources {
      emotes: &self.emotes,
      senders: &mut self.senders,
      personal: &mut self.personal,
      inventory: self.look.inventory_emotes,
      fold: self.look.fold_emotes,
    }
  }

  pub fn set_scale(&mut self, scale: f32) {
    self.text.set_scale(scale);
    self.images.set_scale(scale);
    self.fit_logo();
  }

  // the picker button's mark is two thirds of the message box's row, so the button looks full without crowding
  // it; drawn again only when the row changes (a zoom, a new font), never per key
  pub fn fit_logo(&mut self) {
    let row = self.text.row(self.images.px(EMOTE_PX));
    let h = (row * 2 / 3).max(16) as u32;
    if self.logo.h != h {
      self.logo = Logo::new(h);
    }
  }
}
