// add/edit/remove-channel rules, ported from the ext's channel-mgmt (channelAddError, the form's
// charset gates, tab-registry reserved ids). pure: no ui, no net
use super::ident;
use super::message::Platform;
use super::tab_legs::{self, MAX_LEGS, MAX_YOUTUBE_LEGS};
use crate::i18n::t;
use crate::model::line::Line;

// ids a channel may never take: the ext's page tabs, plus this app's synthetic flood tab
pub const RESERVED: [&str; 10] =
  ["feed", "discover", "whispers", "mentions", "pinned", "modlog", "live", "add", "settings", "flood"];

// site pages that sit where a channel's name does (the ext's MC_SITE_PATHS): a pasted
// twitch.tv/directory or kick.com/browse is refused, not saved as a channel called "directory"
const SITE_PATHS: &[&str] = &[
  "directory",
  "settings",
  "p",
  "downloads",
  "jobs",
  "turbo",
  "subscriptions",
  "inventory",
  "wallet",
  "drops",
  "friends",
  "messages",
  "search",
  "videos",
  "video",
  "clip",
  "clips",
  "categories",
  "category",
  "browse",
  "dashboard",
  "terms",
  "privacy",
  "community-guidelines",
  "popout",
  "embed",
  "moderator",
  "u",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Err {
  Empty,
  Invalid,
  YtHandle,
  // a link to one video: a youtube tab follows a channel, not a video
  YtVideo,
  Reserved,
  TwitchExists,
  KickExists,
  YoutubeExists,
  // more channels than a tab holds (tab_legs::MAX_LEGS), or more youtube ones than it may (MAX_YOUTUBE_LEGS)
  TooMany,
  TooManyYoutube,
}

impl Err {
  // plain words, the ext's locale strings where it has one
  pub fn msg(self) -> &'static str {
    match self {
      Err::Empty => t("chat1.chan.err.empty"),
      Err::Invalid => t("chat1.chan.err.invalid"),
      Err::YtHandle => t("chat1.chan.err.yt_handle"),
      Err::YtVideo => t("chat1.chan.err.yt_video"),
      Err::Reserved => t("chat1.chan.err.reserved"),
      Err::TwitchExists => t("chat1.chan.err.twitch_exists"),
      Err::KickExists => t("chat1.chan.err.kick_exists"),
      Err::YoutubeExists => t("chat1.chan.err.youtube_exists"),
      Err::TooMany => t("chat1.chan.err.too_many"),
      Err::TooManyYoutube => t("chat1.chan.err.too_many_youtube"),
    }
  }
}

// one tab's feeds, cleaned: twitch login, kick slug, youtube `@handle` (each empty when absent), and `more`: the
// extra channels the tab holds, in the order the tab keeps them (same cleaning, same platform gates)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
  pub twitch: String,
  pub kick: String,
  pub youtube: String,
  pub more: Vec<(Platform, String)>,
}

const ORDER: [Platform; 3] = [Platform::Twitch, Platform::Kick, Platform::Youtube];

fn after<'a>(s: &'a str, host: &str) -> Option<&'a str> {
  let i = s.to_ascii_lowercase().find(host)?;
  Some(&s[i + host.len()..])
}

fn first_segment(s: &str) -> &str {
  s.split(['/', '?', '#']).next().unwrap_or("")
}

// the word before the name in a link that is not the channel page (popout/name/chat, embed/name/chat...)
fn step_over<'a>(rest: &'a str, words: &[&str]) -> &'a str {
  match rest.split_once('/') {
    Some((head, tail)) if words.iter().any(|w| head.eq_ignore_ascii_case(w)) => tail,
    _ => rest,
  }
}

// the channel= of a player.twitch.tv/?channel=name link
fn player_channel(v: &str) -> Option<&str> {
  let rest = after(v, "player.twitch.tv/")?;
  let query = rest.strip_prefix('?')?.split('#').next()?;
  query.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case("channel")).map(|(_, n)| n))
}

// a login or a twitch.tv link (channel page, popout, embed, moderator view, dashboard, the bare
// player), lowercased
pub fn twitch_login(raw: &str) -> String {
  let v = raw.trim().trim_start_matches(['@', '#']);
  let v = match (player_channel(v), after(v, "twitch.tv/")) {
    (Some(name), _) => first_segment(name),
    (None, Some(rest)) => first_segment(step_over(rest, &["popout", "embed", "moderator", "u"])),
    (None, None) => v,
  };
  v.to_ascii_lowercase()
}

// a slug or a kick.com link (channel page, popout, embed, the player), lowercased
pub fn kick_slug(raw: &str) -> String {
  let v = raw.trim().trim_start_matches('@');
  let v = after(v, "kick.com/").map_or(v, |rest| first_segment(step_over(rest, &["popout", "embed"])));
  v.to_ascii_lowercase()
}

// a bare handle, @handle, or a youtube.com/@handle link -> `@handle` (lowercase). a channel id
// (`UC` + 22), bare or from a youtube.com/channel/UC... link, is kept as typed: it is case-sensitive and
// goes upstream as it is (the server's shared/yt-channel-id.ts). anything else that looks like one is refused
pub fn yt_key(raw: &str) -> Result<String, Err> {
  let v = raw.trim();
  if v.is_empty() {
    return Ok(String::new());
  }
  if after(v, "youtu.be/").is_some() {
    return Err(Err::YtVideo);
  }
  let v = match after(v, "youtube.com/") {
    Some(rest) => {
      let mut segs = rest.split(['/', '?', '#']);
      match (segs.next().unwrap_or(""), segs.next()) {
        (seg, _) if seg.starts_with('@') => seg,
        (kind, _) if ["watch", "live", "shorts", "embed"].iter().any(|k| kind.eq_ignore_ascii_case(k)) => {
          return Err(Err::YtVideo);
        }
        (kind, Some(id)) if kind.eq_ignore_ascii_case("channel") && ident::yt_channel_id(id) => return Ok(id.into()),
        _ => return Err(Err::YtHandle),
      }
    }
    None => v,
  };
  let name = v.trim_start_matches('@');
  if ident::yt_channel_id(name) {
    return Ok(name.into());
  }
  if !ident::yt_handle(name) {
    return Err(Err::Invalid);
  }
  if name.len() >= 22 && name.starts_with("UC") {
    return Err(Err::YtHandle);
  }
  Ok(format!("@{}", name.to_ascii_lowercase()))
}

fn bare(s: &str) -> &str {
  s.trim_start_matches('@')
}

// one typed channel, cleaned and gated for its platform. empty in = empty out
fn leg(p: Platform, raw: &str) -> Result<String, Err> {
  let site = |n: &str| SITE_PATHS.contains(&n);
  match p {
    Platform::Twitch => {
      let v = twitch_login(raw);
      if v.is_empty() || ident::twitch_room(&v) && !site(&v) { Ok(v) } else { Err(Err::Invalid) }
    }
    Platform::Kick => {
      let v = kick_slug(raw);
      if v.is_empty() || ident::kick_slug(&v) && !site(&v) { Ok(v) } else { Err(Err::Invalid) }
    }
    Platform::Youtube => yt_key(raw),
  }
}

// can this app open that channel as typed or synced (a youtube /c/ link, say, it can't)
pub fn leg_ok(p: Platform, raw: &str) -> bool {
  leg(p, raw).is_ok_and(|v| !v.is_empty())
}

// a field's channels: the first is the tab's own, the rest are extras. spaces or commas between
fn words(field: &str) -> impl Iterator<Item = &str> {
  field.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty())
}

impl Spec {
  // clean what was typed and apply the charset gates (twitch [a-z0-9_], kick adds `-`, 1-25). a field may still hold
  // several channels (words), the first is the primary: the caps and the one-tab-per-channel rule hold for all of them
  pub fn parse(twitch: &str, kick: &str, youtube: &str) -> Result<Spec, Err> {
    Self::parse_with(twitch, kick, youtube, &[])
  }

  // `parse` plus the form's extra rows, each one channel of its platform (a blank row is skipped, as the ext does).
  // an extra stays an extra even when its platform's own field is empty: saving never promotes it
  pub fn parse_with(twitch: &str, kick: &str, youtube: &str, rows: &[(Platform, &str)]) -> Result<Spec, Err> {
    let mut primary: [String; 3] = Default::default();
    let mut more = Vec::new();
    // youtube first: its refusals (a video link, a bare handle's shape) are the more helpful ones
    for i in [2, 0, 1] {
      let field = [twitch, kick, youtube][i];
      for (n, w) in words(field).enumerate() {
        let v = leg(ORDER[i], w)?;
        if n == 0 {
          primary[i] = v;
        } else if !v.is_empty() {
          more.push((ORDER[i], v));
        }
      }
      for (_, raw) in rows.iter().filter(|(p, _)| *p == ORDER[i]) {
        let v = leg(ORDER[i], raw.trim())?;
        if !v.is_empty() {
          more.push((ORDER[i], v));
        }
      }
    }
    // the groups were read youtube first: put the extras back as typed (twitch, kick, youtube)
    more.sort_by_key(|(p, _)| ORDER.iter().position(|o| o == p));
    let [twitch, kick, youtube] = primary;
    let s = Spec { twitch, kick, youtube, more };
    if s.legs().is_empty() {
      return Err(Err::Empty);
    }
    s.sound()?;
    Ok(s)
  }

  // every channel of the tab: the primaries (twitch, kick, youtube), then the extras
  pub fn legs(&self) -> Vec<(Platform, &str)> {
    let primaries = [&self.twitch, &self.kick, &self.youtube];
    let own = ORDER.into_iter().zip(primaries).filter(|(_, v)| !v.is_empty()).map(|(p, v)| (p, v.as_str()));
    own.chain(self.more.iter().map(|(p, v)| (*p, v.as_str()))).collect()
  }

  // no channel twice, within the caps
  fn sound(&self) -> Result<(), Err> {
    let legs = self.legs();
    let mut seen: Vec<String> = Vec::with_capacity(legs.len());
    for (p, v) in &legs {
      let key = tab_legs::leg_key(*p, v);
      if seen.contains(&key) {
        return Err(exists(*p));
      }
      seen.push(key);
    }
    if legs.len() > MAX_LEGS {
      return Err(Err::TooMany);
    }
    if legs.iter().filter(|(p, _)| *p == Platform::Youtube).count() > MAX_YOUTUBE_LEGS {
      return Err(Err::TooManyYoutube);
    }
    Ok(())
  }

  // the same tab with its extras in the order `was` kept them (a channel it did not have goes last): editing a
  // tab must not reshuffle the legs a person already ordered
  pub fn ordered_like(mut self, was: &Spec) -> Spec {
    let rank = |p: Platform, v: &str| {
      let key = tab_legs::leg_key(p, v);
      was.more.iter().position(|(wp, wv)| tab_legs::leg_key(*wp, wv) == key).unwrap_or(usize::MAX)
    };
    self.more.sort_by_key(|(p, v)| rank(*p, v));
    self
  }

  // `lenient`'s tab plus the extras that would survive a restart (never a repeat, never past the caps)
  pub fn with_more<'a>(mut self, extras: impl IntoIterator<Item = (Platform, &'a str)>) -> Spec {
    for (p, raw) in extras {
      let Ok(v) = leg(p, raw) else { continue };
      if v.is_empty() {
        continue;
      }
      self.more.push((p, v));
      if self.sound().is_err() {
        self.more.pop();
      }
    }
    self
  }

  // what a tab is called on screen: its first feed, bare (`fo_one`, `slug`, `handle`, or the `UC…` id: nothing
  // here knows a channel's name). the platform is the lines' own tile, never a prefix. the saved form is `line`
  pub fn label(&self) -> String {
    [&self.twitch, &self.kick, &self.youtube].into_iter().find(|s| !s.is_empty()).map_or("", |s| bare(s)).to_owned()
  }

  // does `q` (lowercase, as typed) mean this tab: its label, a saved token (`kick:slug`, `yt:@handle`), or any
  // feed's key with or without its `@`
  pub fn answers_to(&self, q: &str) -> bool {
    let q = q.trim_start_matches('@');
    self.label().eq_ignore_ascii_case(q)
      || self.tokens().iter().any(|t| t.eq_ignore_ascii_case(q))
      || self.legs().iter().any(|(p, v)| bare(v).eq_ignore_ascii_case(q) || token(*p, v).eq_ignore_ascii_case(q))
  }

  // the spec of feeds already running, dropping any that would not survive a restart
  // (a heatsync link can hand over keys the form would refuse)
  pub fn lenient(twitch: &str, kick: &str, youtube: &str) -> Spec {
    let t = Spec::parse(twitch, "", "").map(|s| s.twitch).unwrap_or_default();
    let k = Spec::parse("", kick, "").map(|s| s.kick).unwrap_or_default();
    let y = Spec::parse("", "", youtube).map(|s| s.youtube).unwrap_or_default();
    Spec { twitch: t, kick: k, youtube: y, more: Vec::new() }
  }

  fn tokens(&self) -> Vec<String> {
    let primaries = [&self.twitch, &self.kick, &self.youtube];
    ORDER.into_iter().zip(primaries).filter(|(_, v)| !v.is_empty()).map(|(p, v)| token(p, v)).collect()
  }

  // the saved form of a tab's own feeds, space separated. a lone name is the old format, and a build that
  // knows no extras reads this line as the tab it was
  pub fn line(&self) -> String {
    self.tokens().join(" ")
  }

  // `line` plus each extra as a `+` word (`+name`, `+kick:slug`, `+yt:@handle`): what the app keeps in memory
  // and `store` splits into the old line and its extras file
  pub fn full_line(&self) -> String {
    let mut out = self.line();
    for (p, v) in &self.more {
      out.push_str(" +");
      out.push_str(&token(*p, v));
    }
    out
  }

  // parse a saved line, an argv word, or the words after /join. a bare word is twitch
  pub fn from_line(line: &str) -> Result<Spec, Err> {
    let (mut tw, mut ki, mut yt): (Vec<&str>, Vec<&str>, Vec<&str>) = Default::default();
    let mut extra: Vec<(Platform, &str)> = Vec::new();
    for w in line.split_whitespace() {
      if let Some(w) = w.strip_prefix('+') {
        extra.push(match w.split_once(':') {
          Some(("kick", v)) => (Platform::Kick, v),
          Some(("yt", v)) => (Platform::Youtube, v),
          Some(_) if !w.contains("://") => return Err(Err::Invalid),
          _ => (Platform::Twitch, w),
        });
        continue;
      }
      match w.split_once(':') {
        Some(("kick", v)) => ki.push(v),
        Some(("yt", v)) => yt.push(v),
        Some(_) if !w.contains("://") => return Err(Err::Invalid),
        _ => tw.push(w),
      }
    }
    // a second word of one platform is a second channel of it, as in the form
    let mut spec = Spec::parse(&tw.join(" "), &ki.join(" "), &yt.join(" "))?;
    for (p, raw) in extra {
      let v = leg(p, raw)?;
      if v.is_empty() {
        return Err(Err::Invalid);
      }
      spec.more.push((p, v));
    }
    spec.sound()?;
    Ok(spec)
  }

  // why this can't join `have` (the other tabs), or Ok. same rules the ext's channelAddError
  // keeps in one place: reserved ids first, then one tab per feed (any channel of this tab against any
  // channel of another)
  pub fn check(&self, have: &[Spec]) -> Result<(), Err> {
    let id = if self.twitch.is_empty() { &self.kick } else { &self.twitch };
    let reserved = |p: Platform, v: &str| p != Platform::Youtube && RESERVED.contains(&v);
    if !id.is_empty() && RESERVED.contains(&id.as_str()) || self.more.iter().any(|(p, v)| reserved(*p, v)) {
      return Err(Err::Reserved);
    }
    for (p, v) in self.legs() {
      let key = tab_legs::leg_key(p, v);
      if have.iter().any(|h| h.legs().iter().any(|(hp, hv)| tab_legs::leg_key(*hp, hv) == key)) {
        return Err(exists(p));
      }
    }
    Ok(())
  }
}

fn exists(p: Platform) -> Err {
  match p {
    Platform::Twitch => Err::TwitchExists,
    Platform::Kick => Err::KickExists,
    Platform::Youtube => Err::YoutubeExists,
  }
}

// a channel as the saved line writes it: twitch bare, the others prefixed
fn token(p: Platform, v: &str) -> String {
  match p {
    Platform::Twitch => v.to_owned(),
    Platform::Kick => format!("kick:{v}"),
    Platform::Youtube => format!("yt:{v}"),
  }
}

// `/join [feeds…]`, `/part`, `/watch`
#[derive(Debug, PartialEq, Eq)]
pub enum Cmd {
  // None = open the form
  Join(Option<String>),
  // None = this tab; Some = the tab of that channel
  Part(Option<String>),
  // save the temporary tab
  Keep,
  // this tab's stream, in mpv or the browser
  Watch,
  // copy the whole lineup as a heatsync.org/m/ link
  Share,
  // open the tabs of a pasted link (None = say how)
  Open(Option<String>),
}

pub fn command(text: &str) -> Option<Cmd> {
  let t = text.trim();
  let (head, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
  match head.to_ascii_lowercase().as_str() {
    "/join" | "/j" => Some(Cmd::Join((!rest.trim().is_empty()).then(|| rest.trim().to_owned()))),
    "/part" | "/leave" | "/close" => Some(Cmd::Part((!rest.trim().is_empty()).then(|| rest.trim().to_owned()))),
    "/keep" if rest.trim().is_empty() => Some(Cmd::Keep),
    "/watch" if rest.trim().is_empty() => Some(Cmd::Watch),
    // the ext's names; /share and /open stay as aliases
    "/sharelayout" | "/sl" | "/share" if rest.trim().is_empty() => Some(Cmd::Share),
    "/layout" | "/open" => Some(Cmd::Open((!rest.trim().is_empty()).then(|| rest.trim().to_owned()))),
    _ => None,
  }
}

// where the form's focus can stand, in tab order: a platform's field, its + , the extra rows under it; then the controls
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
  Field(usize),
  Plus(usize),
  Extra(usize),
  // one control of the rows under the fields (`Form::ctls`, counted across the rows)
  Ctl(usize),
  // one row of the live-now list (first-run form only), between the fields and the controls
  Live(usize),
}

// what a control under the fields does, as the ext's edit panel has them: it acts at once and the form stays open
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctl {
  // show or hide one platform's lines on a merged tab
  Show(Platform),
  // send to one platform's channel, or not
  Send(Platform),
  // one place along the strip (down = later): the same reorder as tab mode's JK
  Move(bool),
  // its go-live toast (default, on, off)
  Bell,
  // muted pings
  Mute,
  // that platform's subscribe page, in the browser
  Sub(Platform),
}

pub struct CtlItem {
  pub ctl: Ctl,
  pub text: String,
  // a toggle that is on (drawn bright); a plain button is never on
  pub on: bool,
}

// a label and its controls: `show T K Y`, `move [move left] [move right]`; a row with no label is the sub links
pub struct CtlRow {
  pub label: String,
  pub items: Vec<CtlItem>,
}

// the add/edit form: a field per platform (twitch, kick, youtube) with a + at its end that adds a row under it for
// one more channel of that platform, which stop has focus, the last error
pub struct Form {
  pub fields: [Line; 3],
  // the extra rows: (platform index, the row), kept in platform order, a new one last in its platform
  pub extras: Vec<(usize, Line)>,
  // an index into `stops()`: move it with `go`
  pub focus: usize,
  pub err: Option<&'static str>,
  // the first window of a run with no channels: a title and a line that say what to do
  pub welcome: bool,
  // Some(the tab's uid) while editing: a place in the list moves under an open form, a uid does not
  pub edit: Option<u64>,
  // edit only: the rows of controls under the fields (show, send to, move, go-live toast, mute, sub links)
  pub ctls: Vec<CtlRow>,
  // first run only: who is live now, from the site's public list, for someone who knows no streamer. never more than
  // LIVE_MAX rows, each a channel that can be opened
  pub live: Vec<crate::model::browse::Row>,
}

// the most rows of the live-now list
pub const LIVE_MAX: usize = 4;

fn line_of(text: &str) -> Line {
  let mut l = Line::default();
  l.set_text(text.to_owned());
  l.end();
  l
}

impl Form {
  pub fn new(edit: Option<u64>, spec: &Spec) -> Self {
    let fields = [&spec.twitch, &spec.kick, &spec.youtube].map(|v| line_of(v));
    let mut extras = Vec::new();
    for (i, p) in ORDER.into_iter().enumerate() {
      extras.extend(spec.more.iter().filter(|(mp, _)| *mp == p).map(|(_, v)| (i, line_of(v))));
    }
    Self { fields, extras, focus: 0, err: None, welcome: false, edit, ctls: Vec::new(), live: Vec::new() }
  }

  pub fn stops(&self) -> Vec<Stop> {
    let mut v = Vec::with_capacity(6 + self.extras.len() + self.ctl_count());
    for p in 0..3 {
      v.push(Stop::Field(p));
      v.push(Stop::Plus(p));
      v.extend(self.extras.iter().enumerate().filter(|(_, e)| e.0 == p).map(|(k, _)| Stop::Extra(k)));
    }
    v.extend((0..self.live.len()).map(Stop::Live));
    v.extend((0..self.ctl_count()).map(Stop::Ctl));
    v
  }

  // the live-now rows an answer holds: the ones that open a channel, the first LIVE_MAX. focus stays where it was
  pub fn set_live(&mut self, rows: Vec<crate::model::browse::Row>) {
    let at = self.at();
    self.live =
      rows.into_iter().filter(|r| matches!(r.act, crate::model::browse::Act::Room(..))).take(LIVE_MAX).collect();
    self.go(at);
  }

  // the channel a live row opens: where it is and its key
  pub fn live_room(&self, i: usize) -> Option<(Platform, Box<str>)> {
    match &self.live.get(i)?.act {
      crate::model::browse::Act::Room(p, k) => Some((*p, k.clone())),
      _ => None,
    }
  }

  pub fn ctl_count(&self) -> usize {
    self.ctls.iter().map(|r| r.items.len()).sum()
  }

  // the control at a flat index
  pub fn ctl(&self, i: usize) -> Option<&CtlItem> {
    self.ctls.iter().flat_map(|r| r.items.iter()).nth(i)
  }

  pub fn at(&self) -> Stop {
    let s = self.stops();
    s[self.focus.min(s.len() - 1)]
  }

  pub fn go(&mut self, to: Stop) {
    if let Some(i) = self.stops().iter().position(|s| *s == to) {
      self.focus = i;
    }
  }

  pub fn cycle(&mut self, back: bool) {
    let n = self.stops().len();
    self.focus = (self.focus + if back { n - 1 } else { 1 }) % n;
  }

  // tab on a text field in the first-run form: straight to the next row's field (or live row), not to the + at the end of this one
  // (the + is still one arrow away, and tab on it goes on as before). shift goes back the same way
  pub fn cycle_fields(&mut self, back: bool) {
    let stops = self.stops();
    let n = stops.len();
    let on_field = |s: &Stop| matches!(s, Stop::Field(_) | Stop::Extra(_) | Stop::Live(_));
    let mut at = self.focus;
    for _ in 0..n {
      at = (at + if back { n - 1 } else { 1 }) % n;
      if on_field(&stops[at]) {
        self.focus = at;
        return;
      }
    }
  }

  // the focused text field (a platform's own or an extra row); none while focus is on a + or a button
  pub fn field_mut(&mut self) -> Option<&mut Line> {
    match self.at() {
      Stop::Field(i) => self.fields.get_mut(i),
      Stop::Extra(k) => self.extras.get_mut(k).map(|e| &mut e.1),
      _ => None,
    }
  }

  // on a + or a control: letters are keys here, not text
  pub fn on_button(&self) -> bool {
    matches!(self.at(), Stop::Plus(_) | Stop::Ctl(_) | Stop::Live(_))
  }

  // can platform `p` take one more row: a tab holds MAX_LEGS channels in all and MAX_YOUTUBE_LEGS youtube ones
  // (counted as the ext does: a filled field, plus every extra row)
  pub fn full(&self, p: usize) -> Option<Err> {
    let on =
      |q: usize| usize::from(!self.fields[q].text.trim().is_empty()) + self.extras.iter().filter(|e| e.0 == q).count();
    if (0..3).map(on).sum::<usize>() >= MAX_LEGS {
      Some(Err::TooMany)
    } else if p == 2 && on(2) >= MAX_YOUTUBE_LEGS {
      Some(Err::TooManyYoutube)
    } else {
      None
    }
  }

  // the cap that stops a + now, for the line under the rows
  pub fn cap(&self) -> Option<Err> {
    (0..3).find_map(|p| self.full(p))
  }

  // + : a new empty row under platform `p`'s rows, focused. false at the cap
  pub fn add_extra(&mut self, p: usize) -> bool {
    if self.full(p).is_some() {
      return false;
    }
    let at = self.extras.iter().rposition(|e| e.0 <= p).map_or(0, |k| k + 1);
    self.extras.insert(at, (p, Line::default()));
    self.go(Stop::Extra(at));
    true
  }

  // x (or backspace in an empty row): the row goes, focus lands on the row above it, or the platform's own field
  pub fn drop_extra(&mut self, k: usize) {
    if k >= self.extras.len() {
      return;
    }
    let p = self.extras.remove(k).0;
    match self.extras.iter().enumerate().rev().find(|(i, e)| e.0 == p && *i < k) {
      Some((i, _)) => self.go(Stop::Extra(i)),
      None => self.go(Stop::Field(p)),
    }
  }

  pub fn spec(&self) -> Result<Spec, Err> {
    let rows: Vec<(Platform, &str)> = self.extras.iter().map(|(p, l)| (ORDER[*p], l.text.as_str())).collect();
    Spec::parse_with(&self.fields[0].text, &self.fields[1].text, &self.fields[2].text, &rows)
  }

  // validate against the other tabs
  pub fn submit(&self, others: &[Spec]) -> Result<Spec, Err> {
    let s = self.spec()?;
    s.check(others)?;
    Ok(s)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn sp(t: &str, k: &str, y: &str) -> Spec {
    Spec::parse(t, k, y).unwrap()
  }

  #[test]
  fn cleans_names_and_links() {
    assert_eq!(twitch_login("  @X_Q "), "x_q");
    assert_eq!(twitch_login("#x_q"), "x_q");
    assert_eq!(twitch_login("https://www.twitch.tv/popout/X_q/chat?x=1"), "x_q");
    assert_eq!(kick_slug("https://kick.com/Some-One/clips"), "some-one");
    assert_eq!(yt_key("https://www.youtube.com/@Handle/live"), Ok("@handle".into()));
    assert_eq!(yt_key("handle"), Ok("@handle".into()));
    assert_eq!(yt_key(""), Ok(String::new()));
  }

  // a video link is the likeliest thing a newcomer pastes: it is told so, not "needs the @handle or its url"
  #[test]
  fn a_video_link_is_told_it_is_one() {
    for v in [
      "https://www.youtube.com/watch?v=jfKfPfyJRdk",
      "youtube.com/live/jfKfPfyJRdk",
      "https://youtu.be/jfKfPfyJRdk",
      "https://www.youtube.com/shorts/abc",
    ] {
      assert_eq!(yt_key(v), Err(Err::YtVideo), "{v}");
    }
    assert_eq!(yt_key("https://www.youtube.com/c/oldname"), Err(Err::YtHandle), "other links keep their message");
    assert!(Err::YtVideo.msg().contains("video") && !Err::YtVideo.msg().contains("chat1."));
  }

  #[test]
  fn links_that_are_not_the_channel_page_give_their_channel() {
    for (link, want) in [
      ("https://www.twitch.tv/popout/x_q/chat?popout=", "x_q"),
      ("https://www.twitch.tv/embed/x_q/chat?parent=x", "x_q"),
      ("https://www.twitch.tv/moderator/x_q", "x_q"),
      ("https://dashboard.twitch.tv/u/x_q/stream-manager", "x_q"),
      ("https://player.twitch.tv/?channel=x_q&parent=example.com", "x_q"),
      ("player.twitch.tv/?parent=example.com&channel=x_q", "x_q"),
      ("https://www.twitch.tv/x_q", "x_q"),
    ] {
      assert_eq!(Spec::parse(link, "", "").map(|s| s.twitch), Ok(want.into()), "{link}");
    }
    for (link, want) in [
      ("https://kick.com/popout/Sxb/chat", "sxb"),
      ("https://kick.com/embed/sxb", "sxb"),
      ("kick.com/sxb/chatroom", "sxb"),
      ("https://player.kick.com/sxb", "sxb"),
    ] {
      assert_eq!(Spec::parse("", link, "").map(|s| s.kick), Ok(want.into()), "{link}");
    }
  }

  #[test]
  fn a_link_to_a_site_page_is_refused() {
    for link in [
      "https://www.twitch.tv/directory",
      "twitch.tv/videos/2301234567",
      "https://www.twitch.tv/popout",
      "https://www.twitch.tv/settings/profile",
      "https://player.twitch.tv/?channel=directory",
      "directory",
    ] {
      assert_eq!(Spec::parse(link, "", ""), Err(Err::Invalid), "{link}");
    }
    for link in ["https://kick.com/browse", "kick.com/category/just-chatting", "https://kick.com/popout", "categories"]
    {
      assert_eq!(Spec::parse("", link, ""), Err(Err::Invalid), "{link}");
    }
    // a real name beside one of those words is its own name
    assert!(Spec::parse("videosgames", "clipsy", "").is_ok());
  }

  #[test]
  fn charset_gates() {
    assert_eq!(Spec::parse("", "", ""), Err(Err::Empty));
    // a space is a second channel now, not a bad name
    assert_eq!(Spec::parse("a b", "", "").map(|s| s.more), Ok(vec![(Platform::Twitch, "b".into())]));
    assert_eq!(Spec::parse("a b!", "", ""), Err(Err::Invalid));
    assert_eq!(Spec::parse("a-b", "", ""), Err(Err::Invalid));
    assert!(Spec::parse("", "a-b", "").is_ok());
    assert_eq!(Spec::parse(&"a".repeat(26), "", ""), Err(Err::Invalid));
    assert_eq!(Spec::parse("", "", "ab"), Err(Err::Invalid));
    // a channel id is kept exactly, bare or from its link; the near misses are refused
    const UC: &str = "UCexample000000000000002";
    for typed in [
      UC,
      &format!("@{UC}"),
      &format!("https://www.youtube.com/channel/{UC}"),
      &format!("youtube.com/Channel/{UC}/live?x=1"),
    ] {
      assert_eq!(yt_key(typed), Ok(UC.into()), "{typed}");
    }
    assert_eq!(Spec::parse("", "", UC).unwrap().label(), UC, "no channel name known: the id");
    assert_eq!(Spec::parse("", "", UC).unwrap().line(), format!("yt:{UC}"), "saved as it was");
    assert_eq!(Spec::from_line(&format!("yt:{UC}")), Spec::parse("", "", UC));
    assert_eq!(Spec::parse("", "", "UCabcdefghijklmnopqrstuvw"), Err(Err::YtHandle), "25 chars");
    assert_eq!(Spec::parse("", "", "UCabcdefghijklmnopqrstu"), Err(Err::YtHandle), "23 chars");
    assert_eq!(Spec::parse("", "", "https://youtube.com/channel/UCx"), Err(Err::YtHandle));
    assert_eq!(Spec::parse("", "", "https://youtube.com/channel/"), Err(Err::YtHandle));
    assert_eq!(Spec::parse("", "", "https://youtube.com/c/name"), Err(Err::YtHandle));
    let id = Spec::parse("", "", UC).unwrap();
    assert_eq!(id.check(std::slice::from_ref(&id)), Err(Err::YoutubeExists), "one tab per channel");
  }

  #[test]
  fn reserved_and_duplicates() {
    let have = vec![sp("fo_one", "fo_one", ""), sp("", "", "@somebody")];
    assert_eq!(sp("live", "", "").check(&have), Err(Err::Reserved));
    assert_eq!(sp("", "modlog", "").check(&have), Err(Err::Reserved));
    assert_eq!(sp("fo_one", "", "").check(&have), Err(Err::TwitchExists));
    assert_eq!(sp("", "fo_one", "").check(&have), Err(Err::KickExists));
    assert_eq!(sp("", "", "somebody").check(&have), Err(Err::YoutubeExists));
    assert_eq!(sp("x_q", "x_q", "newone").check(&have), Ok(()));
    // reserved only bites the id, not a youtube handle
    assert_eq!(sp("", "", "livelive").check(&have), Ok(()));
  }

  #[test]
  fn a_tab_reads_as_a_bare_name_while_its_saved_line_keeps_the_prefixes() {
    const UC: &str = "UCexample000000000000002";
    let cases = [
      (sp("fo_one", "", ""), "fo_one", "fo_one"),
      (sp("", "slug", ""), "slug", "kick:slug"),
      (sp("", "", "@dr_example_1"), "dr_example_1", "yt:@dr_example_1"),
      (sp("", "", UC), UC, "yt:UCexample000000000000002"),
      // merged: the first feed names it, the line keeps all three
      (sp("a", "b", "@cde"), "a", "a kick:b yt:@cde"),
      (sp("", "b", "@cde"), "b", "kick:b yt:@cde"),
    ];
    for (s, label, line) in cases {
      assert_eq!((s.label().as_str(), s.line().as_str()), (label, line));
      assert_eq!(Spec::from_line(line), Ok(s), "the saved form still loads");
    }
    assert_eq!(Spec::default().label(), "");
  }

  #[test]
  fn a_tab_answers_to_its_bare_name_and_to_every_saved_token() {
    let m = sp("a", "b", "@cde");
    for q in ["a", "b", "cde", "@cde", "kick:b", "yt:@cde", "A"] {
      assert!(m.answers_to(q), "{q}");
    }
    assert!(!m.answers_to("kick:a") && !m.answers_to("zzz"));
  }

  #[test]
  fn line_roundtrip() {
    for s in [sp("fo_one", "", ""), sp("", "x_q", ""), sp("a", "b", "@c33"), sp("", "k", "@yy_y"), sp("", "", "@abc")] {
      assert_eq!(Spec::from_line(&s.line()), Ok(s.clone()));
    }
    assert_eq!(sp("a", "b", "@cde").line(), "a kick:b yt:@cde");
    // old saved tabs are single words
    assert_eq!(Spec::from_line("fo_one"), Ok(sp("fo_one", "", "")));
    assert_eq!(Spec::from_line("kick:x_q"), Ok(sp("", "x_q", "")));
    assert_eq!(Spec::from_line("yt:handle"), Ok(sp("", "", "@handle")));
    assert_eq!(Spec::from_line("nope:x"), Err(Err::Invalid));
    assert_eq!(Spec::from_line("a a"), Err(Err::TwitchExists), "the same channel twice");
    assert_eq!(Spec::from_line("a b kick:k"), Ok(plus("a b", "k", "")), "a second word is a second channel");
  }

  fn plus(t: &str, k: &str, y: &str) -> Spec {
    sp(t, k, y)
  }

  #[test]
  fn extra_channels_are_words_after_the_first_and_keep_their_order() {
    let s = plus("a B, c", "k1 k2", "@yone");
    assert_eq!((s.twitch.as_str(), s.kick.as_str(), s.youtube.as_str()), ("a", "k1", "@yone"));
    let more: Vec<_> = s.more.iter().map(|(p, v)| format!("{}:{v}", p.name())).collect();
    assert_eq!(more, ["twitch:b", "twitch:c", "kick:k2"]);
    assert_eq!(s.legs().len(), 6);
  }

  #[test]
  fn a_tab_holds_six_channels_and_two_youtube() {
    assert!(Spec::parse("a b c d e f", "", "").is_ok());
    assert_eq!(Spec::parse("a b c d e f g", "", ""), Err(Err::TooMany));
    assert_eq!(Spec::parse("a", "k", "@yone @ytwo @ythree"), Err(Err::TooManyYoutube));
    assert!(Spec::parse("a", "k", "@yone @ytwo").is_ok());
    assert!(!Err::TooMany.msg().contains("chat1.") && !Err::TooManyYoutube.msg().contains("chat1."));
  }

  #[test]
  fn the_same_channel_twice_is_refused_however_it_is_written() {
    assert_eq!(Spec::parse("a A", "", ""), Err(Err::TwitchExists));
    assert_eq!(Spec::parse("", "k https://kick.com/K", ""), Err(Err::KickExists));
    assert_eq!(Spec::parse("", "", "@hhh https://www.youtube.com/@HHH"), Err(Err::YoutubeExists));
    // the same name on two platforms is two channels
    assert!(Spec::parse("a", "a", "").is_ok());
  }

  #[test]
  fn extras_ride_the_in_memory_line_and_stay_out_of_the_saved_one() {
    let s = plus("a b", "k1 k2", "@yone @ytwo");
    assert_eq!(s.line(), "a kick:k1 yt:@yone", "an older build reads this as the tab's own feeds");
    assert_eq!(s.full_line(), "a kick:k1 yt:@yone +b +kick:k2 +yt:@ytwo");
    assert_eq!(Spec::from_line(&s.full_line()), Ok(s.clone()));
    assert_eq!(Spec::from_line(&s.line()).map(|t| t.more), Ok(vec![]));
    assert_eq!(Spec::from_line("a +a"), Err(Err::TwitchExists));
    assert_eq!(Spec::from_line("a +nope:x"), Err(Err::Invalid));
    assert_eq!(Spec::from_line("+b"), Err(Err::Empty), "extras need a tab to ride on");
  }

  #[test]
  fn a_channel_of_this_tab_clashes_with_any_channel_of_another() {
    let have = vec![plus("fo_one x_q", "", ""), plus("", "k1 k2", "")];
    assert_eq!(sp("x_q", "", "").check(&have), Err(Err::TwitchExists));
    assert_eq!(plus("new other", "", "").check(&have), Ok(()));
    assert_eq!(plus("new fo_one", "", "").check(&have), Err(Err::TwitchExists));
    assert_eq!(sp("", "k2", "").check(&have), Err(Err::KickExists));
    assert_eq!(plus("new live", "", "").check(&have), Err(Err::Reserved), "an extra is no reserved id either");
  }

  #[test]
  fn an_edit_keeps_the_order_the_extras_were_in() {
    let was = plus("a c b", "", "");
    let typed = plus("a b d c", "", "");
    let got: Vec<_> = typed.ordered_like(&was).more.into_iter().map(|(_, v)| v).collect();
    assert_eq!(got, ["c", "b", "d"]);
  }

  #[test]
  fn a_tab_answers_to_its_extras_too() {
    let s = plus("a b", "k1 k2", "");
    for q in ["b", "kick:k2", "k2", "B"] {
      assert!(s.answers_to(q), "{q}");
    }
    assert!(!s.answers_to("kick:b"));
  }

  #[test]
  fn the_form_shows_extras_under_their_platform_and_reads_them_back() {
    let s = plus("a b", "k1 k2", "@yyy");
    let f = Form::new(Some(1), &s);
    assert_eq!(f.fields[0].text, "a");
    assert_eq!(f.fields[1].text, "k1");
    assert_eq!(f.fields[2].text, "@yyy");
    let rows: Vec<_> = f.extras.iter().map(|(p, l)| (*p, l.text.as_str())).collect();
    assert_eq!(rows, [(0, "b"), (1, "k2")]);
    assert_eq!(f.spec(), Ok(s));
  }

  // a saved tab opens as it was kept: the primaries in their fields, every extra in a row, saved unchanged
  #[test]
  fn an_old_tab_opens_and_saves_unchanged() {
    for line in ["fo_one", "fo_one kick:fo_one yt:@fors", "a kick:k1 +b +kick:k2 +yt:@yyy", "kick:k1 +x_q"] {
      let s = Spec::from_line(line).unwrap();
      let f = Form::new(Some(1), &s);
      assert_eq!(f.spec(), Ok(s.clone()), "{line}");
      assert_eq!(f.spec().unwrap().full_line(), s.full_line(), "{line}");
    }
    // an extra whose platform has no field of its own stays an extra
    let s = Spec::from_line("kick:k1 +x_q").unwrap();
    let f = Form::new(Some(1), &s);
    assert_eq!(f.fields[0].text, "");
    assert_eq!(f.extras.len(), 1);
    assert_eq!(f.spec().unwrap().more, s.more);
  }

  #[test]
  fn plus_adds_a_row_under_its_platform_and_reads_back() {
    let mut f = Form::new(None, &sp("a", "k1", ""));
    assert!(f.add_extra(0));
    assert_eq!(f.at(), Stop::Extra(0), "the new row has focus");
    f.field_mut().unwrap().insert("B_2");
    assert!(f.add_extra(1));
    f.field_mut().unwrap().insert("k2");
    assert!(f.add_extra(0));
    f.field_mut().unwrap().insert("c");
    let s = f.spec().unwrap();
    assert_eq!(
      s.more,
      [(Platform::Twitch, "b_2".into()), (Platform::Twitch, "c".into()), (Platform::Kick, "k2".into())]
    );
    // a blank row is skipped, not an error
    assert!(f.add_extra(2));
    assert_eq!(f.spec().unwrap().more.len(), 3);
    // tab order: a platform's field, its +, its rows
    let t = f.stops();
    assert_eq!(&t[..4], [Stop::Field(0), Stop::Plus(0), Stop::Extra(0), Stop::Extra(1)]);
  }

  #[test]
  fn plus_stops_at_the_caps_and_x_takes_a_row_away() {
    let mut f = Form::new(None, &sp("a", "k1", "@yyy"));
    for _ in 0..3 {
      assert!(f.add_extra(0));
    }
    assert_eq!(f.full(0), Some(Err::TooMany));
    assert!(!f.add_extra(0), "six channels is the most");
    f.drop_extra(2);
    assert_eq!(f.extras.len(), 2);
    assert_eq!(f.at(), Stop::Extra(1), "focus lands on the row above");
    f.drop_extra(0);
    f.drop_extra(0);
    assert_eq!(f.at(), Stop::Field(0), "or the platform's own field");
    let mut y = Form::new(None, &sp("", "", "@yyy"));
    assert!(y.add_extra(2));
    assert_eq!(y.full(2), Some(Err::TooManyYoutube));
    assert!(!y.add_extra(2));
  }

  #[test]
  fn saved_tabs_survive_a_restart() {
    let tabs = [sp("fo_one", "fo_one", "@fors"), sp("", "x_q", "")];
    let lines: Vec<Box<str>> = tabs.iter().map(|t| t.line().into()).collect();
    crate::store::save_tabs(&lines);
    let back: Vec<Spec> = crate::store::load_tabs().iter().filter_map(|l| Spec::from_line(l).ok()).collect();
    assert_eq!(back, tabs);
  }

  #[test]
  fn typed_commands() {
    assert_eq!(command("/join"), Some(Cmd::Join(None)));
    assert_eq!(command(" /JOIN  fo_one kick:x "), Some(Cmd::Join(Some("fo_one kick:x".into()))));
    assert_eq!(command("/part"), Some(Cmd::Part(None)));
    assert_eq!(command("/part  Fo_one "), Some(Cmd::Part(Some("Fo_one".into()))));
    assert_eq!(command("/j fo_one"), Some(Cmd::Join(Some("fo_one".into()))));
    assert_eq!(command("/leave"), Some(Cmd::Part(None)));
    assert_eq!(command("/CLOSE x_q"), Some(Cmd::Part(Some("x_q".into()))));
    assert_eq!(command("/keep"), Some(Cmd::Keep));
    assert_eq!(command("/watch"), Some(Cmd::Watch));
    assert_eq!(command("/share"), Some(Cmd::Share));
    assert_eq!(command("/sharelayout"), Some(Cmd::Share));
    assert_eq!(command("/sl"), Some(Cmd::Share));
    assert_eq!(command("/layout"), Some(Cmd::Open(None)));
    assert_eq!(command("/share now"), None);
    assert_eq!(command("/open"), Some(Cmd::Open(None)));
    assert_eq!(command("/OPEN t:x_q"), Some(Cmd::Open(Some("t:x_q".into()))));
    assert_eq!(command("/part now"), Some(Cmd::Part(Some("now".into()))), "a word after /part is the channel to leave");
    assert_eq!(command("/joined"), None);
    assert_eq!(command("hello /join"), None);
  }

  #[test]
  fn form_validates() {
    let mut f = Form::new(None, &Spec::default());
    assert_eq!(f.submit(&[]), Err(Err::Empty));
    f.fields[0].insert("Fo_one");
    assert_eq!(f.submit(&[sp("fo_one", "", "")]), Err(Err::TwitchExists));
    assert_eq!(f.submit(&[]), Ok(sp("fo_one", "", "")));
    f.cycle(true);
    assert_eq!(f.at(), Stop::Plus(2), "back from the first field wraps to the last stop");
    f.cycle(false);
    assert_eq!(f.at(), Stop::Field(0));
  }

  #[test]
  fn tab_in_the_first_run_form_goes_field_to_field_and_skips_the_plus() {
    let mut f = Form::new(None, &Spec::default());
    f.add_extra(0);
    f.go(Stop::Field(0));
    f.cycle_fields(false);
    assert_eq!(f.at(), Stop::Extra(0), "the next row under it, not its +");
    f.cycle_fields(false);
    assert_eq!(f.at(), Stop::Field(1));
    f.cycle_fields(false);
    assert_eq!(f.at(), Stop::Field(2));
    f.cycle_fields(false);
    assert_eq!(f.at(), Stop::Field(0), "round to the start");
    f.cycle_fields(true);
    assert_eq!(f.at(), Stop::Field(2), "shift goes back the same way");
    f.cycle_fields(true);
    f.cycle_fields(true);
    assert_eq!(f.at(), Stop::Extra(0));
  }
}
