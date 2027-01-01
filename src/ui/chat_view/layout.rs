// a line becomes a row: its text, spans, emote boxes and the links, mentions and paints inside it

use super::fill;
use super::words::body;
use super::{EmoteBox, Frame, Laid, MARK_W, Mention, Opts, PaintedName, room};
use crate::cosmetics::id::PaintId;
use crate::emotes::only::BIG_SCALE;
use crate::heatsync::content;
use crate::i18n::{f, t};
use crate::images::ImgId;
use crate::images::logo;
use crate::model::find::Find;
use crate::model::links::Link;
use crate::model::mark::Mark;
use crate::model::markup::Style;
use crate::model::message::{Kind, Message, Notice, Platform, Seg, flag};
use crate::model::preview::{Kind as PreviewKind, Preview};
use crate::model::video;
use crate::model::{chatgif, filter};
use crate::ui::name_art;
use crate::ui::res::{AVATAR_PX, BADGE_PX, CARD_PX, EMBED_PX, EMOJI_MUL, MEDIA_MULTI_PX, MEDIA_PX, Res};
use crate::ui::text::{Ink, Span};
use crate::ui::{badge_text, embed, theme};
use crate::util::time::clock;
use parley::{Cluster, InlineBox, InlineBoxKind, VerticalAlign};
use std::sync::Arc;

pub(super) fn seg(s: &mut String, spans: &mut Vec<Span>, g: &Seg) {
  let a = s.len();
  s.push_str(&g.text);
  spans.push(Span { range: a..s.len(), ink: Ink(g.ink), bold: g.bold });
}

// ": words" after `head`, cut with … so the two fit one line `w` wide. control chars become spaces and a run of
// spaces shows as one, the ends trimmed (the words of the row below do the same)
pub(super) fn one_line(res: &mut Res, head: &str, words: &str, w: f32) -> String {
  let mut out = String::from(": ");
  let flat: String = crate::util::blank(words).collect();
  out.push_str(&flat.split_whitespace().collect::<Vec<_>>().join(" "));
  let full = format!("{head}{out}");
  let l = res.text.layout(&full, &[], &[], f32::MAX);
  if l.full_width() <= w {
    return out;
  }
  let ell = res.text.layout("…", &[], &[], f32::MAX).full_width();
  let y = res.text.line_px / 2.0;
  let at = Cluster::from_point(&l, (w - ell).max(0.0), y).map_or(full.len(), |c| c.0.text_range().start);
  let keep = at.saturating_sub(head.len()).min(out.len());
  let keep = (0..=keep).rev().find(|&i| out.is_char_boundary(i)).unwrap_or(0);
  out.truncate(keep);
  out.truncate(out.trim_end().len());
  out.push('…');
  out
}

// the ext's words over a first message

// a small word in a 1px box of its own color, a space after it (ext's ::before chips)
fn chip(
  s: &mut String,
  spans: &mut Vec<Span>,
  frames: &mut Vec<(std::ops::Range<usize>, Frame)>,
  word: &str,
  ink: u32,
  bold: bool,
) {
  let a = s.len();
  s.push(' ');
  s.push_str(word);
  s.push(' ');
  spans.push(Span { range: a..s.len(), ink: Ink(ink), bold });
  frames.push((a..s.len(), Frame::Chip(ink)));
  s.push(' ');
}

// rows laid out on this thread (tests count them)
#[cfg(test)]
thread_local!(pub(crate) static LAYOUTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

// `look`: the filters' verdict on the line (model::filter), which picks muting and a rule's fill
pub(super) fn layout_row(res: &mut Res, chan: &str, m: &Message, look: u8, width: i32, o: Opts) -> Laid {
  #[cfg(test)]
  LAYOUTS.with(|n| n.set(n.get() + 1));
  let Opts { ts, tags, find, yt } = o;
  let muted = look & filter::MUTED != 0;
  // a filled row writes its words white and its chips in the fill's label colour
  let fill = fill::of(m, look, res.look.first_row);
  let ink_of = |c: u32| fill.map_or(c, |f| f.label);
  let dim_ink = if fill.is_some() { theme::fg() } else { theme::dim() };
  let (ts, tags) = (ts && res.look.timestamps, tags && res.look.tags);
  // a line from someone who was timed out or banned
  let cleared = m.has(flag::CLEARED) && res.look.dim_timeouts;
  let mut s = String::with_capacity(m.nick.len() + m.body.len() + 16);
  let mut spans = Vec::with_capacity(4);
  let mut reply = None;
  // the `↪@name words` line of a reply: a click on it opens the chain
  let mut hdr = 0..0;
  // a line copied into another tab (mentions) still resolves against its own room
  let x = m.x.as_deref();
  let chan = room(m, chan);
  // your own line on kick or youtube wears the look your twitch self has in this room (model::own_look)
  let own = res.senders.own_twitch(m).and_then(|(_, id)| res.own.get(chan).map(|o| (id, o.clone())));
  let color = own.as_ref().map_or(m.color, |(_, o)| o.color);
  let dim = |s: &mut String, spans: &mut Vec<Span>, t: &str| {
    let a = s.len();
    s.push_str(t);
    // dim text (the time first of all) lifts to the lighter gray on a zebra stripe, where #808080 sinks into it
    let ink = if dim_ink == theme::dim() { dim_ink | Ink::LIFT } else { dim_ink };
    spans.push(Span { range: a..s.len(), ink: Ink(ink), bold: false });
  };
  let event = fill.filter(|_| m.notice() != Notice::Plain).map(|f| f.label);
  let mut frames = Vec::new();
  // an announcement opens with the ext's `announce` chip (::before on the row)
  if m.notice() == Notice::Announce {
    chip(&mut s, &mut spans, &mut frames, t("ui.chat.chip_announce"), ink_of(theme::yellow()), true);
  }
  // the twitch tags the row wears as chips before everything else (ext ::before): `new here` for an intro,
  // `fx:name` for a message effect, `shared` / `shared:name` for a line said in a partner's room
  if let Some(x) = x {
    if x.intro {
      chip(&mut s, &mut spans, &mut frames, t("ui.chat.chip_new_here"), ink_of(theme::magenta()), true);
    }
    if !x.fx.is_empty() {
      chip(&mut s, &mut spans, &mut frames, &f("ui.chat.chip_fx", &[("name", &x.fx)]), ink_of(theme::magenta()), false);
    }
    if !x.shared.is_empty() {
      let named = res.rooms.login(&x.shared).map(|n| f("ui.chat.chip_shared_in", &[("room", n)]));
      chip(
        &mut s,
        &mut spans,
        &mut frames,
        named.as_deref().unwrap_or(t("ui.chat.chip_shared")),
        ink_of(theme::cyan()),
        false,
      );
    }
  }
  // the time opens the first line of every row (as the extension and the terminal do): before a sub's headline, and
  // before the first-message label; a reply's `↪@name` line is the one thing above it, the time then opens the line under
  let mut stamped = false;
  if ts && m.system.is_some() {
    dim(&mut s, &mut spans, &clock(m.ts, res.look.twelve, res.look.seconds));
    s.push(' ');
    stamped = true;
  }
  if let Some(sys) = &m.system {
    match event {
      Some(ink) => {
        let a = s.len();
        s.push_str(sys);
        spans.push(Span { range: a..s.len(), ink: Ink(ink), bold: false });
      }
      None => dim(&mut s, &mut spans, sys),
    }
    s.push('\n');
  }
  let mut ib = Vec::new();
  let mut boxes = Vec::new();
  // a picture mark that links (youtube's): its box and where a click on it goes
  let mut mark_links: Vec<(u64, Box<str>)> = Vec::new();
  let mut mark_names: Vec<(u64, &'static str)> = Vec::new();
  if let Some(parent) = m.reply_to.as_ref().filter(|_| !muted) {
    let r0 = s.len();
    dim(&mut s, &mut spans, theme::REPLY_MARK);
    // the parent is always an `@name`: the same person (color, paint, lookup, hover) as one in the words
    let a = s.len();
    s.push('@');
    s.push_str(parent);
    let found = crate::model::chatters::names(&s[a..]);
    if let [f] = &found[..]
      && f.full == (0..s.len() - a)
      && let Some(p) = res.chatters.person(m.platform, &s[a + f.name.start..], true)
    {
      let login = parent.to_ascii_lowercase().into();
      let uid = p.paint.clone();
      reply = Some(Mention { range: a..s.len(), login, color: p.color, paint: p.paint, art: None, hang: false });
      if let Some(uid) = uid {
        // the parent's sub badge sits before their @name, their picked badge after it
        super::marks::sub(res, &uid, &s[..a], &mut ib, &mut boxes);
        super::marks::after_name(res, &uid, &mut s, &mut spans, &mut ib);
      }
    } else {
      spans.push(Span { range: a..s.len(), ink: Ink(dim_ink), bold: false });
    }
    // then the parent's words, dim, cut to the one line (ext's reply snippet)
    if let Some(t) = m.reply_text.as_deref().filter(|t| !t.trim().is_empty()) {
      let line0 = s.rfind('\n').map_or(0, |i| i + 1);
      let words = one_line(res, &s[line0..], t, (width - MARK_W) as f32 - 2.0 * theme::PAD_X);
      dim(&mut s, &mut spans, &words);
    }
    // the reply line's dim stays readable on a zebra stripe
    for sp in spans.iter_mut().filter(|sp| sp.range.start >= r0 && sp.ink.0 == theme::dim()) {
      sp.ink.0 |= Ink::LIFT;
    }
    hdr = r0..s.len();
    s.push('\n');
  }
  if ts && !stamped {
    dim(&mut s, &mut spans, &clock(m.ts, res.look.twelve, res.look.seconds));
    s.push(' ');
  }
  // twitch's first message in this channel says so in its ring's color (ext .hs-mc-first-label)
  if res.look.first_row && m.has(flag::FIRST) && m.kind.said() {
    let a = s.len();
    s.push_str(t("ui.chat.first_message"));
    spans.push(Span { range: a..s.len(), ink: Ink(ink_of(theme::magenta())), bold: true });
    s.push('\n');
  }
  // a row of two or more legs of one send says so even where platform tags are off (ext: [H] is never the host)
  let hs = x.is_some_and(|x| x.multi);
  // so does a stream line of kick or youtube (went live, switched game…), whatever the tab: the ext tags
  // them unless the platform is the host's, and twitch is the host here
  let off_host = m.kind == Kind::Event && !m.login.is_empty() && m.platform != Platform::Twitch;
  // a tab that reads several channels of a platform numbers that platform's mark (`[T2]`), tags setting or not:
  // the number is which channel, not decoration
  let tile = x.map_or(0, |x| x.tile);
  // a go-live or switch that more than one platform told is one row wearing a mark each, [T][K], always
  let also = x.map_or(&[][..], |x| &x.also[..]);
  if let Some(mk) =
    Mark::worn(m).filter(|_| (tags && !x.is_some_and(|x| x.branded)) || hs || off_host || tile > 0 || !also.is_empty())
  {
    let marks: Vec<Mark> = if also.is_empty() {
      Mark::drawn(m)
    } else {
      crate::model::joinrow::marks(m.platform, also).into_iter().map(Mark::from).collect()
    };
    let base = mk;
    let mut lettered = false;
    for mk in marks {
      let n = if mk == base { tile } else { 0 };
      // twitch, kick and youtube are their own logos, a picture at the full badge height
      // and its own width; a leg number rides after the picture as text. youtube's is drawn only where it can
      // link (logo::youtube_href: the line's video, the tab's live video, the channel's page): a click on it opens
      // that; a line with none of them keeps [Y]
      let href = (mk == Mark::Youtube).then(|| yt_link(m, yt)).flatten();
      if logo::url(mk).is_some() && (mk != Mark::Youtube || href.is_some()) {
        let at = push_logo(res, mk, n, &mut s, &mut spans, &mut ib, &mut boxes);
        mark_links.extend(href.map(|h| (at as u64, Box::<str>::from(h))));
        mark_names.push((at as u64, mk.name()));
        continue;
      }
      lettered = true;
      let (t, c) = (mk.tile(n), mk.ink());
      let a = s.len();
      s.push_str(&t);
      spans.push(Span { range: a..s.len(), ink: Ink(c), bold: true });
    }
    // ext: 3px after a lettered tag, not a whole monospace cell
    if lettered {
      ib.push(gap(s.len(), res.images.px(3)));
    }
  }
  if let Some(x) = x.filter(|x| !x.chan.is_empty() && m.kind != Kind::System) {
    dim(&mut s, &mut spans, &format!("#{} ", x.chan));
  }
  let mut links = Vec::new();
  let mut link_runs = Vec::new();
  // the links in a stream line's title, in bytes of the row's text
  let mut title_links: Vec<(std::ops::Range<usize>, String)> = Vec::new();
  let mut unders: Vec<std::ops::Range<usize>> = Vec::new();
  let mut painted = None;
  let mut hang = false;
  // a mention in the words wears a plate: its lines take the plate's 1px above and below too
  let mut hang_line = false;
  let mut cut = 0;
  let mut mentions = Vec::new();
  let mut embed = None;
  let mut nick = 0..0;
  let mut vote = 0..0;
  let mut thread = 0..0;
  let mut media = 0..0;
  let mut reveal = 0..0;
  let (mut allow, mut deny) = (0..0, 0..0);
  let mut refs = Vec::new();
  let mut tags = Vec::new();
  let mut plates = Vec::new();
  let mut pics = Vec::new();
  let mut chips = Vec::new();
  let mut plays = Vec::new();
  // where the words sit in the text, for search hits
  let mut words_at = 0..0;
  // the line is only pictures, so they are drawn big
  let mut big = false;
  // the width of the words: the row's, less its edge and padding
  let avail = (width - MARK_W) as f32 - 2.0 * theme::PAD_X;
  if m.kind == Kind::System {
    // an event says itself in its color; stream lines carry theirs (red live, yellow game switch); notices
    // stay dim
    if let Some(ink) = event {
      let a = s.len();
      s.push_str(&m.body);
      spans.push(Span { range: a..s.len(), ink: Ink(ink), bold: false });
    } else if m.color == 0 {
      dim(&mut s, &mut spans, &m.body);
    } else {
      let a = s.len();
      s.push_str(&m.body);
      spans.push(Span { range: a..s.len(), ink: Ink(m.color), bold: false });
    }
  } else {
    for g in x.map_or(&[][..], |x| &x.head) {
      let a = s.len();
      seg(&mut s, &mut spans, g);
      if g.text.starts_with(">>") {
        thread = a..a + g.text.trim_end().len();
      }
    }
    // a cheer's amount (ext .hs-mc-bits-badge): twitch-colored words in a 1px twitch-colored box
    if let Some(n) = x.map(|x| x.bits).filter(|&n| n > 0) {
      let a = s.len();
      s.push_str(&f("ui.chat.bits", &[("n", &n.to_string())]));
      spans.push(Span { range: a..s.len(), ink: Ink(theme::TWITCH), bold: true });
      frames.push((a..s.len(), Frame::Bits));
      s.push(' ');
    }
    badges(
      res,
      chan,
      m,
      own.as_ref().filter(|(_, o)| !o.badges.is_empty()),
      &mut s,
      &mut spans,
      &mut ib,
      &mut boxes,
      &mut frames,
    );
    // a filled row sets the name on a black plate (drawn behind it); its pad is room in the text. a row
    // with no name (a 7tv set edit) has no plate: nothing to cut out
    let plate = fill.is_some() && !m.nick.is_empty();
    if plate {
      cut = res.images.px(theme::CUT_PAD_X) as i32;
    }
    // a name over a scene wears a plate that reaches past it (the ext's 4px each side, 1px above and below):
    // its row keeps that room, so the plate never lands on a badge or the colon. a filled row's black plate
    // already has the width. every other row is untouched
    painted = PaintId::of_message(m).and_then(|uid| {
      let paint = res.cosmetics.paint(&uid)?;
      Some((uid, paint))
    });
    hang =
      !m.nick.is_empty() && painted.as_ref().is_some_and(|(_, p)| p.fx.as_ref().is_some_and(|f| f.scene.is_some()));
    let side = if plate {
      cut as u32
    } else if hang {
      res.images.px(theme::CUT_PAD_X)
    } else {
      0
    };
    // the plate opens over the 2px the mark or badge before it already leaves (the ext's cutout, margin-left -2px and
    // padding-left 2px): logo, 2px, badge, 2px, name as on a chat line, that 2px black. only a name that hangs over a
    // scene keeps the room of its own before it
    if hang && side > 0 {
      ib.push(gap(s.len(), side));
    }
    let n0 = s.len();
    s.push_str(&m.nick);
    // a name left open on an override ends with the name, not the row
    s.push_str(&crate::util::bidi_closers(&m.nick));
    nick = n0..s.len();
    if side > 0 {
      ib.push(gap(s.len(), side));
    }
    // a painted name's glyphs are drawn from the shaded bitmap instead (paints: names only)
    let tag = if painted.is_some() { Ink::PAINTED } else { 0 };
    let name_ink = res.look.ink(color);
    spans.push(Span { range: n0..s.len(), ink: Ink(name_ink | tag), bold: true });
    if let Some(uid) = PaintId::of_message(m) {
      super::marks::after_name(res, &uid, &mut s, &mut spans, &mut ib);
    }
    for g in x.map_or(&[][..], |x| &x.tail) {
      let a = s.len();
      seg(&mut s, &mut spans, g);
      // a stream line's title: its links first (whole, clickable), then a #tag outside them, magenta as in every
      // line, on a plate like a name on the fill
      if x.is_some_and(|x| x.hideable) && g.ink == theme::fg() {
        if res.links {
          title_links.extend(
            crate::model::links::find(&g.text).into_iter().map(|l| (a + l.range.start..a + l.range.end, l.url)),
          );
        }
        for (r, _) in crate::model::tagcard::find(&s, a) {
          if crate::model::tagcard::in_link(&s, &r) {
            continue;
          }
          spans.push(Span { range: r.clone(), ink: Ink(theme::magenta()), bold: false });
          plates.push(r);
        }
      }
      if g.text.ends_with('▲') {
        vote = s.len() - '▲'.len_utf8()..s.len();
      }
    }
    if m.kind == Kind::Chat {
      s.push(':');
    }
    s.push(' ');
    // a muted sender's words and pictures are stripped; the name and time stay
    let (pic, fold, preview) = if muted { (None, None, None) } else { picture(res, m, width, &mut plays) };
    let b0 = s.len();
    let words_idx = spans.len();
    if !muted {
      let giant = x.is_some_and(|x| x.giant);
      // only a plain chat row (a line somebody said, on no fill) may draw its pictures big
      let may = (res.look.big_lines && fill.is_none() && m.kind.said()).then_some(avail);
      let styled;
      ((links, link_runs, mentions, styled), big) =
        body(res, chan, m, fold.as_ref(), (giant, may), &mut s, &mut ib, &mut boxes);
      // a feed post's bold and underlined runs. bold goes in first so a link's blue, a mention, the dim of a
      // cleared line draw over its ink; underline is a line drawn under the run
      for (r, st) in styled {
        match st {
          Style::Bold => spans.push(Span { range: r, ink: Ink(theme::fg()), bold: true }),
          Style::Under => unders.push(r),
          Style::Ink(c) => spans.push(Span { range: r, ink: Ink(c), bold: true }),
        }
      }
      unders.sort_by_key(|r| r.start);
      unders.dedup_by(|b, a| {
        let join = b.start <= a.end;
        if join {
          a.end = a.end.max(b.end);
        }
        join
      });
      for (r, url) in title_links {
        links.push(Link { range: 0..0, url });
        link_runs.push((r, links.len() - 1));
      }
      // a link's words are drawn in link blue
      // (white and underlined on a fill, where blue would sink)
      let plain_link = fill.is_some() || x.is_some_and(|x| x.words != 0);
      for (r, _) in &link_runs {
        spans.push(Span {
          range: r.clone(),
          ink: Ink(if plain_link { theme::fg() } else { theme::blue() }),
          bold: false,
        });
        if plain_link {
          unders.push(r.clone());
        }
      }
    }
    // and the words left open end with the words
    if !muted {
      s.push_str(&crate::util::bidi_closers(&m.body));
    }
    let ink = match (cleared, m.kind) {
      // a cleared line's dim reads on a zebra stripe the way the reply line's does
      (true, _) => Some(if dim_ink == theme::dim() { dim_ink | Ink::LIFT } else { dim_ink }),
      (_, Kind::Action) => Some(if fill.is_some() { theme::fg() } else { name_ink }),
      _ => None,
    };
    if let Some(c) = ink {
      spans.push(Span { range: b0..s.len(), ink: Ink(c), bold: false });
    } else if let Some(c) = x.map(|x| x.words).filter(|&w| w != 0) {
      // a whisper or dm row: its words in the one ink it carries, under the link, mention and tag runs (a later span wins)
      spans.insert(words_idx.min(spans.len()), Span { range: b0..s.len(), ink: Ink(c), bold: false });
    }
    words_at = b0..s.len();
    refs = post_refs(&s, b0);
    for (r, _) in &refs {
      spans.push(Span { range: r.clone(), ink: Ink(theme::yellow()), bold: false });
    }
    // magenta #tags (ext .hs-hashtag), never inside a link or a person's name
    if !cleared {
      let taken = |r: &std::ops::Range<usize>| {
        link_runs
          .iter()
          .map(|l| &l.0)
          .chain(mentions.iter().map(|n| &n.range))
          .any(|x| x.start < r.end && r.start < x.end)
          || crate::model::tagcard::in_link(&s, r)
      };
      tags = crate::model::tagcard::find(&s, b0);
      tags.retain(|(r, _)| r.end <= words_at.end && !taken(r));
      for (r, _) in &tags {
        spans.push(Span { range: r.clone(), ink: Ink(theme::magenta()), bold: false });
      }
    }
    let in_header = usize::from(reply.is_some());
    mentions.splice(0..0, reply);
    // people named in the words wear their color, bold, over the line's ink; a painted one is drawn
    // from its own bitmap. a deleted line stays dim
    if cleared {
      mentions.clear();
    }
    // on a filled row the name keeps its color and paint and sits on a black plate (draw.rs), as the sender's does
    for (i, n) in mentions.iter_mut().enumerate() {
      // the reply line's parent stays white on a fill, as the ext's reply context does
      let plain = fill.is_some() && i < in_header;
      n.color = if plain { theme::fg() } else { res.look.ink(n.color) };
      n.art = n.paint.as_ref().filter(|_| !plain).and_then(|id| res.cosmetics.paint(id));
      let tag = if n.art.is_some() { Ink::PAINTED } else { 0 };
      spans.push(Span { range: n.range.clone(), ink: Ink(n.color | tag), bold: true });
      // a name in the words over a scene keeps the plate's room like a sender's name does (the site's margin
      // on every painted name, mentions too): 4px before and after, so the plate never lands on the words
      // beside it
      n.hang = n.art.as_ref().is_some_and(|p| p.fx.as_ref().is_some_and(|f| f.scene.is_some()));
      if n.hang {
        let side = res.images.px(theme::CUT_PAD_X);
        ib.push(gap(n.range.start, side));
        ib.push(gap(n.range.end, side));
        hang_line = true;
      }
    }
    if hang_line {
      // the gaps went in out of order: boxes sit in the text's order
      ib.sort_by_key(|b| b.index);
    }
    if let Some(p) = x.and_then(|x| x.pic.as_deref()).filter(|_| !muted) {
      s.push(' ');
      let a = s.len();
      s.push_str(&p.tag);
      spans.push(Span { range: a..s.len(), ink: Ink(theme::cyan()), bold: false });
      media = a..s.len();
      if p.inline {
        post_media(
          res,
          p,
          width,
          &mut s,
          &mut spans,
          &mut ib,
          &mut boxes,
          (&mut reveal, &mut frames, &mut pics, &mut plays),
        );
      }
    }
    // the picture sits on its own line under the text once its size is known
    if let Some(id) = pic {
      embed = Some(id);
      if let Some((w, h)) = res.images.dims(id) {
        s.push('\n');
        ib.push(inline(boxes.len(), s.len(), w, h));
        boxes.push(EmoteBox {
          img: id,
          zw: Vec::new(),
          zw_words: Vec::new(),
          mods: Vec::new(),
          bg: None,
          word: (0, 0),
          blocked: false,
          stub: None,
          stand_in: None,
          glyph: None,
          glyph_word: (0, 0),
          over: Vec::new(),
          over_words: Vec::new(),
          fx: Vec::new(),
        });
      }
    }
    if let Some(c) = &preview {
      card(res, c, width, &mut s, &mut spans, &mut ib, &mut boxes, &mut frames, (&mut links, &mut link_runs));
    }
    if let Some(h) = x.and_then(|x| x.held.as_deref()) {
      (allow, deny) = held_row(h, &mut s, &mut spans, &mut frames);
    }
  }
  if let Some(f) = find {
    // a painted name is drawn from its own bitmap: leave it be
    let name = if painted.is_some() { 0..0 } else { nick.clone() };
    let words = if !m.kind.said() { 0..s.len() } else { words_at.clone() };
    hits(f, &s, &name, words, &mut spans);
  }
  // a plate's 1px above and below take their own room in each line of its row
  let line = res.text.line_px.round() + if hang || hang_line { 2.0 * res.images.px(1) as f32 } else { 0.0 };
  // a unicode emoji is drawn as tall as an emote's slot, and a big line's as tall as its big emotes
  let emoji = (words_at.clone(), f32::from(if big { EMOJI_MUL * BIG_SCALE } else { EMOJI_MUL }));
  let room = avail;
  // a post's reaction chips: after its last word when they fit, else one more line at most
  if let Some(x) = x.filter(|x| !x.react.is_empty() && !muted && m.kind != Kind::System) {
    let base = (s.len(), spans.len(), ib.len(), boxes.len());
    // lines the row takes with `k` chips (None: without any)
    let lines =
      |res: &mut Res, k: Option<usize>, s: &mut String, spans: &mut Vec<Span>, ib: &mut Vec<_>, boxes: &mut Vec<_>| {
        s.truncate(base.0);
        spans.truncate(base.1);
        ib.truncate(base.2);
        boxes.truncate(base.3);
        if let Some(k) = k {
          super::react::chips(res, &x.react, k, s, spans, ib, boxes);
        }
        res.text.layout_at(s, spans, ib, room, line, (emoji.0.clone(), emoji.1)).len()
      };
    let own = lines(res, None, &mut s, &mut spans, &mut ib, &mut boxes);
    // the most chips that keep the row within one extra line (the `+N` is counted)
    let (mut lo, mut hi) = (0, x.react.len());
    while lo < hi {
      let mid = (lo + hi).div_ceil(2);
      if lines(res, Some(mid), &mut s, &mut spans, &mut ib, &mut boxes) <= own + 1 {
        lo = mid;
      } else {
        hi = mid - 1;
      }
    }
    s.truncate(base.0);
    spans.truncate(base.1);
    ib.truncate(base.2);
    boxes.truncate(base.3);
    chips = super::react::chips(res, &x.react, lo, &mut s, &mut spans, &mut ib, &mut boxes);
  }
  let layout = res.text.layout_at(&s, &spans, &ib, room, line, emoji);
  let mut names = Vec::new();
  if let Some((uid, paint)) = painted
    && let Some((x, w, baseline)) = name_art::place::painted_run(&layout, &nick)
  {
    names.push(PaintedName { uid, nick: m.nick.clone(), color: res.look.ink(color), paint, x, w, baseline, hang });
  }
  for n in &mentions {
    if let (Some(uid), Some(paint)) = (&n.paint, &n.art)
      && let Some((x, w, baseline)) = name_art::place::painted_run(&layout, &n.range)
    {
      let text = s.get(n.range.clone()).unwrap_or("").into();
      // drawn whole when the row kept the plate's room for it, flush when it has no scene
      names.push(PaintedName {
        uid: uid.clone(),
        nick: text,
        color: n.color,
        paint: paint.clone(),
        x,
        w,
        baseline,
        hang: n.hang,
      });
    }
  }
  let at = ib.iter().filter(|b| b.id != u64::MAX).map(|b| (b.index, b.id)).collect();
  Laid {
    layout,
    text: s.into(),
    at,
    cut,
    lead: if hang { cut } else { res.images.px(theme::CUT_LEAD_X) as i32 },
    nick,
    vote,
    thread,
    hdr,
    media,
    reveal,
    allow,
    deny,
    refs,
    tags,
    plates,
    frames,
    chips,
    pics,
    plays,
    boxes,
    names,
    mentions,
    embed,
    links,
    link_runs,
    mark_links,
    mark_names,
    unders,
  }
}

// `>>4a` in the words from `from` on: a whole word, 1-6 base36 chars, read as the server's padded id
pub(super) fn post_refs(s: &str, from: usize) -> Vec<(std::ops::Range<usize>, Box<str>)> {
  let mut out = Vec::new();
  let mut at = from;
  while let Some(i) = s[at..].find(">>") {
    let a = at + i;
    let tail = &s[a + 2..];
    let n = tail.bytes().take_while(|b| b.is_ascii_digit() || b.is_ascii_lowercase()).count();
    let end = a + 2 + n;
    let starts = a == from || s[..a].ends_with([' ', '\n']);
    let ends = s[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
    if starts && ends && (1..=6).contains(&n) && out.len() < 8 {
      out.push((a..end, format!("{:0>6}", &tail[..n]).into()));
    }
    at = end.max(a + 2);
  }
  out
}

// an automod hold's last line: allow / deny (after why the last try failed), or where it stands
pub(super) fn held_row(
  h: &crate::model::held::Row,
  s: &mut String,
  spans: &mut Vec<Span>,
  frames: &mut Vec<(std::ops::Range<usize>, Frame)>,
) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
  use crate::model::held::State;
  let mut text = |s: &mut String, t: &str, ink: u32| {
    let a = s.len();
    s.push_str(t);
    spans.push(Span { range: a..s.len(), ink: Ink(ink), bold: false });
    a..s.len()
  };
  s.push('\n');
  match &h.state {
    State::Busy => {
      text(s, t("ui.chat.resolving"), theme::yellow());
    }
    State::Ended(e) => {
      text(s, &e.text(), theme::yellow());
    }
    State::Open | State::Failed(_) => {
      if let State::Failed(why) = &h.state {
        text(s, why, theme::red());
        s.push(' ');
      }
      let allow = text(s, t("ui.chat.allow"), theme::fg());
      s.push(' ');
      let deny = text(s, t("ui.chat.deny"), theme::fg());
      frames.push((allow.clone(), Frame::Hold));
      frames.push((deny.clone(), Frame::Hold));
      return (allow, deny);
    }
  }
  (0..0, 0..0)
}

pub(super) type Spots<'a> = (
  &'a mut std::ops::Range<usize>,
  &'a mut Vec<(std::ops::Range<usize>, Frame)>,
  &'a mut Vec<ImgId>,
  &'a mut Vec<(ImgId, Box<str>)>,
);

// an open thread's media under the words: the held box and its button, or the pictures (each on the
// row's width, wrapping) with a hide over them once a held one is shown
#[allow(clippy::too_many_arguments)]
pub(super) fn post_media(
  res: &mut Res,
  p: &crate::model::message::Pic,
  width: i32,
  s: &mut String,
  spans: &mut Vec<Span>,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
  (reveal, frames, pics, plays): Spots,
) {
  let button = |s: &mut String, spans: &mut Vec<Span>, frames: &mut Vec<_>, b: &str| {
    let a = s.len();
    s.push(' ');
    s.push_str(b);
    s.push(' ');
    spans.push(Span { range: a..s.len(), ink: Ink(theme::fg()), bold: false });
    frames.push((a..s.len(), Frame::Button));
    a..s.len()
  };
  if let Some(h) = &p.hidden {
    s.push('\n');
    let a = s.len();
    s.push(' ');
    s.push_str(h);
    s.push(' ');
    spans.push(Span { range: a..s.len(), ink: Ink(theme::fg()), bold: false });
    frames.push((a..s.len(), Frame::Held));
    if let Some(b) = &p.button {
      s.push(' ');
      *reveal = button(s, spans, frames, b);
    }
    return;
  }
  if let Some(b) = &p.button {
    s.push('\n');
    *reveal = button(s, spans, frames, b);
  }
  if !res.media {
    return;
  }
  let avail = ((width - MARK_W) as f32 - 2.0 * theme::PAD_X).max(1.0) as u32;
  let px = if p.items.len() > 1 { MEDIA_MULTI_PX } else { MEDIA_PX };
  let mut first = true;
  for (url, video, named) in &p.items {
    let id = res.images.id_fit(url, px, avail);
    if res.images.failed(id) {
      continue;
    }
    pics.push(id);
    if let Some(v) = video {
      plays.push((id, v.clone()));
    }
    // the size the server named holds the box before the file decodes, so the row does not jump when it lands
    let Some((w, h)) = res.images.dims(id).or_else(|| reserve(res, *named, px, avail)) else { continue };
    if first {
      s.push('\n');
      first = false;
    } else {
      ib.push(gap(s.len(), res.images.px(3)));
    }
    ib.push(inline(boxes.len(), s.len(), w, h));
    boxes.push(EmoteBox {
      img: id,
      zw: Vec::new(),
      zw_words: Vec::new(),
      mods: Vec::new(),
      bg: None,
      word: (0, 0),
      blocked: false,
      stub: None,
      stand_in: None,
      glyph: None,
      glyph_word: (0, 0),
      over: Vec::new(),
      over_words: Vec::new(),
      fx: Vec::new(),
    });
  }
}

// the box a picture will take from the size the server named: the way the decoder fits it, at most `px` high
// and `avail` wide, never bigger than it is. None = no size named
fn reserve(res: &Res, named: (u16, u16), px: u16, avail: u32) -> Option<(u32, u32)> {
  let (w, h) = (f32::from(named.0), f32::from(named.1));
  if w < 1.0 || h < 1.0 {
    return None;
  }
  let k = (res.images.px(px) as f32 / h).min(avail as f32 / w).min(1.0);
  Some((((w * k).round() as u32).max(1), ((h * k).round() as u32).max(1)))
}

// search hits in reverse video: the term wherever it sits in the name or the words; for @name, the name
pub(super) fn hits(
  f: &Find,
  s: &str,
  nick: &std::ops::Range<usize>,
  words: std::ops::Range<usize>,
  spans: &mut Vec<Span>,
) {
  let ink = Ink(theme::bg() | Ink::REVERSE);
  if f.user() {
    if !nick.is_empty() {
      spans.push(Span { range: nick.clone(), ink, bold: true });
    }
    return;
  }
  for r in [nick.clone(), words] {
    let Some(part) = s.get(r.clone()) else { continue };
    for h in f.spans(part) {
      spans.push(Span { range: r.start + h.start..r.start + h.end, ink, bold: false });
    }
  }
}

// a preview's card under a line (rich and audio answers, a video with no still, a held one): who
// asked the resolver, and what the card says
pub(super) struct Card {
  url: Box<str>,
  p: Arc<Preview>,
  // the box's words when the media is held (`[media hidden — nsfw]`)
  held: Option<Box<str>>,
}

// the line's inline picture: its slot, the link word to fold away once the picture is on screen, and
// a preview's card when the line's link is one
pub(super) fn picture(
  res: &mut Res,
  m: &Message,
  width: i32,
  plays: &mut Vec<(ImgId, Box<str>)>,
) -> (Option<ImgId>, Option<std::ops::Range<usize>>, Option<Card>) {
  if !res.media || (m.has(flag::CLEARED) && res.look.dim_timeouts) {
    return (None, None, None);
  }
  let avail = ((width - MARK_W) as f32 - 2.0 * theme::PAD_X).max(1.0) as u32;
  // a twitch gif-keyboard line draws the picture heatsync named for its caption (model::chatgif), the same way as
  // a pasted link: through the proxy, capped, and in place of the caption once it has a size. a dead picture
  // keeps the caption. it is the line's picture, so no link card
  if let Some(g) = m.x.as_deref().and_then(|x| x.gif.as_deref()) {
    let id = res.images.id_fit(&embed::proxied(&g.url), EMBED_PX, avail);
    if res.images.failed(id) {
      return (None, None, None);
    }
    let loaded = res.images.dims(id).is_some();
    return (Some(id), chatgif::fold(&m.body, &g.text, m.reply_to.is_some()).filter(|_| loaded), None);
  }
  let e = match embed::find(&m.body, res.links) {
    None => return (None, None, None),
    Some(embed::Found::Pic(e)) => e,
    Some(embed::Found::Preview(url)) => {
      let Some(p) = res.previews.get(&url) else { return (None, None, None) };
      let held =
        content::held(p.flagged.iter().map(|c| &**c)).map(|h| f("ui.chat.media_hidden", &[("what", &h.label)]).into());
      // the picture itself, or a video's still that plays it (the file when mpv can take it straight)
      let pic = match p.kind {
        _ if held.is_some() => None,
        PreviewKind::Image => p.media.as_deref().map(|u| (u, None)),
        PreviewKind::Video => p.thumb.as_deref().map(|t| {
          let file = p.media.as_deref().filter(|u| video::file(u));
          (t, Some(file.map_or_else(|| url.clone(), Into::into)))
        }),
        _ => None,
      };
      let Some((u, play)) = pic else { return (None, None, Some(Card { url, p, held })) };
      let id = res.images.id_fit(&embed::proxied(u), EMBED_PX, avail);
      if res.images.failed(id) {
        return (None, None, Some(Card { url, p, held: None }));
      }
      if let Some(v) = play {
        plays.push((id, v));
      }
      return (Some(id), None, None);
    }
  };
  let id = res.images.id_fit(&e.display, EMBED_PX, avail);
  if res.images.failed(id) {
    return (None, None, None);
  }
  let loaded = res.images.dims(id).is_some();
  if let Some(p) = e.play {
    plays.push((id, p));
  }
  (Some(id), e.word.filter(|_| loaded), None)
}

// a preview's card on its own line: the still (small), `[site]` cyan, the title white, the author dim; or
// the held box; or a quoted chat line. the whole of it is one link (a click opens it, or plays it)
#[allow(clippy::too_many_arguments)]
pub(super) fn card(
  res: &mut Res,
  c: &Card,
  width: i32,
  s: &mut String,
  spans: &mut Vec<Span>,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
  frames: &mut Vec<(std::ops::Range<usize>, Frame)>,
  (links, link_runs): (&mut Vec<Link>, &mut Vec<(std::ops::Range<usize>, usize)>),
) {
  s.push('\n');
  if let Some(h) = &c.held {
    let a = s.len();
    s.push(' ');
    s.push_str(h);
    s.push(' ');
    spans.push(Span { range: a..s.len(), ink: Ink(theme::fg()), bold: false });
    frames.push((a..s.len(), Frame::Held));
    s.push(' ');
  } else if let Some(t) = &c.p.thumb {
    let avail = ((width - MARK_W) as f32 - 2.0 * theme::PAD_X).max(1.0) as u32;
    let id = res.images.id_fit(&embed::proxied(t), CARD_PX, avail / 3);
    if !res.images.failed(id)
      && let Some((w, h)) = res.images.dims(id)
    {
      ib.push(inline(boxes.len(), s.len(), w, h));
      boxes.push(EmoteBox {
        img: id,
        zw: Vec::new(),
        zw_words: Vec::new(),
        mods: Vec::new(),
        bg: None,
        word: (0, 0),
        blocked: false,
        stub: None,
        stand_in: None,
        glyph: None,
        glyph_word: (0, 0),
        over: Vec::new(),
        over_words: Vec::new(),
        fx: Vec::new(),
      });
      s.push(' ');
    }
  }
  let a = s.len();
  let mut part = |s: &mut String, t: &str, ink: u32, bold: bool| {
    let b = s.len();
    s.push_str(t);
    spans.push(Span { range: b..s.len(), ink: Ink(ink), bold });
  };
  if c.p.kind == PreviewKind::Line {
    // ext .hs-log-embed: where and when, dim; the speaker in their color; what they said
    let when =
      if c.p.ts > 0 { format!(" {}", clock(c.p.ts, res.look.twelve, res.look.seconds)) } else { String::new() };
    part(s, &format!("{}{when} ", c.p.place), theme::dim(), false);
    let ink = if c.p.color == 0 { crate::model::color::heatsync_for(&c.p.author) } else { c.p.color };
    part(s, &c.p.author, crate::model::color::readable(ink), true);
    part(s, &format!(": {}", c.p.title), theme::fg(), false);
  } else {
    part(s, &format!("[{}]", c.p.site), theme::cyan(), false);
    if !c.p.title.is_empty() {
      part(s, &format!(" {}", c.p.title), theme::fg(), false);
    }
    if !c.p.author.is_empty() {
      part(s, &format!(" · {}", c.p.author), theme::dim(), false);
    }
  }
  links.push(Link { range: 0..0, url: c.url.to_string() });
  link_runs.push((a..s.len(), links.len() - 1));
}

pub(super) fn inline(id: usize, index: usize, w: u32, h: u32) -> InlineBox {
  InlineBox {
    id: id as u64,
    kind: InlineBoxKind::InFlow,
    index,
    width: w as f32,
    height: h as f32,
    baseline: None,
    vertical_align: VerticalAlign::MIDDLE,
  }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn badges(
  res: &mut Res,
  chan: &str,
  m: &Message,
  own: Option<&(u64, crate::model::own_look::Look)>,
  s: &mut String,
  spans: &mut Vec<Span>,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
  frames: &mut Vec<(std::ops::Range<usize>, Frame)>,
) {
  let look = res.look;
  // a role as a word (ext .hs-mc-badge, its colored fill as a 1px border in the same color: no fill behind
  // words), 2px apart
  let two = res.images.px(2);
  let mut word = |s: &mut String, spans: &mut Vec<Span>, ib: &mut Vec<InlineBox>, w: &str, ink: u32| {
    let a = s.len();
    s.push(' ');
    s.push_str(w);
    s.push(' ');
    spans.push(Span { range: a..s.len(), ink: Ink(ink), bold: true });
    frames.push((a..s.len(), Frame::Chip(ink)));
    ib.push(gap(s.len(), two));
  };
  let all = if let Some((id, o)) = own {
    // your twitch self's badges, as a twitch line of yours would draw them
    res.badges.for_badges(chan, &o.badges, Some(*id), look.third_badges)
  } else if matches!(m.platform, Platform::Kick | Platform::Youtube) {
    // kick + youtube: roles in order, each a picture (kick sub art) or its word. no per-chatter
    // twitch-id sets here: a kick id is not a twitch id
    for (role, ver) in m.badges.iter() {
      let sub = (m.platform == Platform::Kick && &**role == "subscriber")
        .then(|| ver.parse().ok().and_then(|n| res.badges.kick_sub(chan, n)))
        .flatten()
        .map(Box::<str>::from);
      if let Some(url) = sub {
        push_badge(res, &url, None, s, ib, boxes);
        continue;
      }
      if m.platform == Platform::Kick {
        if let Some((w, ink)) = badge_text::chip(role) {
          word(s, spans, ib, w, ink);
        }
        continue;
      }
      // a youtube member badge with the channel's own art draws it
      if m.platform == Platform::Youtube
        && let Some(url) = (&**role == "member").then(|| crate::badges::relay::art(ver)).flatten()
      {
        push_badge(res, url, None, s, ib, boxes);
        continue;
      }
      // youtube's owner star / moderator swords: a glyph on black, 3px either side (ext ytBadgeStyles)
      let Some((glyph, ink)) = badge_text::youtube_chip(role) else { continue };
      ib.push(gap(s.len(), res.images.px(3)));
      let a = s.len();
      s.push_str(glyph);
      spans.push(Span { range: a..s.len(), ink: Ink(ink), bold: true });
      ib.push(gap(s.len(), res.images.px(5)));
    }
    Vec::new()
  } else {
    res.badges.for_message(chan, m, look.third_badges)
  };
  let mut found: Vec<(Box<str>, Option<u32>)> = all.into_iter().map(|b| (b.url.clone(), b.bg)).collect();
  // 7tv's badge sits last, right before the name (ext order). seeing a chatter is also what
  // asks heatsync for their cosmetics: batched, cached, answered into the same slot
  if let Some(uid) = PaintId::of_message(m)
    && let Some(b) = res.cosmetics.badge(&uid)
  {
    found.push((b.url.clone(), b.bg));
  }
  for (url, bg) in found {
    push_badge(res, &url, bg, s, ib, boxes);
  }
  super::marks::marks(res, m, s, ib, boxes);
  avatar(res, m, s, ib, boxes);
}

// the badge's art at the file made for the size it is drawn at, so it is shrunk from bigger art and never
// stretched from the 18: 18 device px takes the 1x file 1:1, a zoomed or hidpi line the 2x or 4x. while that file
// fails, the one the badge came with is drawn
fn badge_pic(res: &mut Res, url: &str, px: u32) -> ImgId {
  if let Some(r) = crate::images::url::badge_rung(url, px) {
    let id = res.images.id(&r, BADGE_PX);
    if !res.images.failed(id) {
      return id;
    }
  }
  res.images.id(url, BADGE_PX)
}

// where youtube's logo on this row links: its own video, else the tab's live video, else its channel, else the tab's.
// a line of another youtube channel than the tab's never takes the tab's video
fn yt_link(m: &Message, tab: (&str, &str)) -> Option<String> {
  let (own_video, own_chan) = match m.x.as_deref() {
    Some(x) if m.platform == Platform::Youtube => (&*x.video, &*x.ytchan),
    // a row another platform told first and youtube joined: the channel that told it, no video of its own
    Some(x) if x.also.contains(&Platform::Youtube) => ("", &*x.ytchan),
    _ => ("", ""),
  };
  let same = own_chan.is_empty() || own_chan.eq_ignore_ascii_case(tab.0);
  logo::youtube_href(own_video, if same { tab.1 } else { "" }, own_chan, tab.0)
}

// a platform's logo at the end of the text so far, the leftmost badge: its own picture at the full badge height and
// its own width (youtube's is wider, never shrunk or stretched); a numbered leg's number follows as text. the
// badges' own 2px follows, nothing more. it answers the picture's box number
fn push_logo(
  res: &mut Res,
  mk: Mark,
  n: u8,
  s: &mut String,
  spans: &mut Vec<Span>,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
) -> usize {
  let at = boxes.len();
  let Some(url) = logo::url(mk) else { return at };
  let h = res.images.px(logo::LOGO_PX);
  let img = res.images.id(url, logo::LOGO_PX);
  let w = res.images.width(img, logo::native(mk));
  ib.push(inline(boxes.len(), s.len(), w, h));
  boxes.push(EmoteBox {
    img,
    zw: Vec::new(),
    zw_words: Vec::new(),
    mods: Vec::new(),
    bg: None,
    word: (0, 0),
    blocked: false,
    stub: None,
    stand_in: None,
    glyph: None,
    glyph_word: (0, 0),
    over: Vec::new(),
    over_words: Vec::new(),
    fx: Vec::new(),
  });
  if n > 0 {
    let a = s.len();
    s.push_str(&n.to_string());
    spans.push(Span { range: a..s.len(), ink: Ink(mk.ink()), bold: true });
  }
  // ext: 2px between badges
  ib.push(gap(s.len(), res.images.px(2)));
  at
}

// one badge picture at the end of the text so far, then the ext's 2px
pub(super) fn push_badge(
  res: &mut Res,
  url: &str,
  bg: Option<u32>,
  s: &str,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
) {
  let h = res.images.px(BADGE_PX);
  let img = badge_pic(res, url, h);
  let w = res.images.width(img, (18, 18));
  ib.push(inline(boxes.len(), s.len(), w, h));
  boxes.push(EmoteBox {
    img,
    zw: Vec::new(),
    zw_words: Vec::new(),
    mods: Vec::new(),
    bg,
    word: (0, 0),
    blocked: false,
    stub: None,
    stand_in: None,
    glyph: None,
    glyph_word: (0, 0),
    over: Vec::new(),
    over_words: Vec::new(),
    fx: Vec::new(),
  });
  // ext: 2px between badges (a monospace space is a whole cell)
  ib.push(gap(s.len(), res.images.px(2)));
}

// the picture before the name (ext: after the badges, 18px square, 3px after). off: no box, no ask.
// on: the square is held from the first layout so the name never moves when the picture lands; the
// first letter in a 1px box stands in until then, and stays when there is no picture
pub(super) fn avatar(res: &mut Res, m: &Message, s: &str, ib: &mut Vec<InlineBox>, boxes: &mut Vec<EmoteBox>) {
  if !res.look.avatars || m.kind == Kind::System {
    return;
  }
  let img = match res.avatars.get(m.platform, &m.login) {
    Some(url) => res.images.id(url, AVATAR_PX),
    None => ImgId::MAX,
  };
  let side = res.images.px(AVATAR_PX);
  ib.push(inline(boxes.len(), s.len(), side, side));
  boxes.push(EmoteBox {
    img,
    zw: Vec::new(),
    zw_words: Vec::new(),
    mods: Vec::new(),
    bg: None,
    word: (0, 0),
    blocked: false,
    stub: None,
    stand_in: Some(crate::avatars::tile(&m.login, &m.nick)),
    glyph: None,
    glyph_word: (0, 0),
    over: Vec::new(),
    over_words: Vec::new(),
    fx: Vec::new(),
  });
  ib.push(gap(s.len(), res.images.px(3)));
}

// an empty run of exact width: its id names no box, so drawing and hit-tests pass over it
pub(super) fn gap(index: usize, w: u32) -> InlineBox {
  InlineBox { id: u64::MAX, ..inline(0, index, w, 1) }
}
