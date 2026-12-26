// heatsync's marks before a name, after the badges: the sub flair (a badge picture), the heatsync sub badge
// (the logo, its art by months subbed) for an active plus member, the heat bar. the flair and the bar are
// twitch's; the sub badge is on every platform. a line with none of them adds nothing to the text and allocates
// nothing
use super::EmoteBox;
use super::layout::{gap, push_badge};
use crate::cosmetics::id::PaintId;
use crate::cosmetics::plus;
use crate::heatsync::heat::bar;
use crate::model::message::{Message, Platform};
use crate::ui::res::{BADGE_PX, Res};
use crate::ui::text::{Ink, Span};
use parley::InlineBox;

pub(super) fn marks(
  res: &mut Res,
  m: &Message,
  s: &mut String,
  spans: &mut Vec<Span>,
  ib: &mut Vec<InlineBox>,
  boxes: &mut Vec<EmoteBox>,
) {
  let look = res.look;
  // your own kick or youtube line wears your twitch self's flair and bar: a send to several feeds keeps
  // whichever echo lands first, so the row standing for it is often not the twitch copy (ext hsMarksSelfRowHtml)
  let own = if m.kind.said() && (look.sub_flair || look.heat_bars) {
    res.senders.own_twitch(m).map(|(login, id)| (Box::<str>::from(login), id))
  } else {
    None
  };
  // someone else's kick or youtube line has neither (flair and heat are twitch's)
  let twitch = m.kind.said() && (m.platform == Platform::Twitch || own.is_some());
  let (login, uid) = match &own {
    Some((login, id)) => (&**login, Some(*id)),
    None => (&*m.login, m.user_id.parse::<u64>().ok()),
  };
  // asking is part of looking: seeing a chatter queues them for the next batch
  let flair = uid.filter(|_| twitch && look.sub_flair).and_then(|id| res.flairs.get(id)).map(|b| b.url.clone());
  if let Some(url) = flair {
    push_badge(res, &url, None, s, ib, boxes);
  }
  if let Some(id) = PaintId::of_message(m) {
    sub(res, &id, s, ib, boxes);
  }
  if twitch
    && look.heat_bars
    && let Some(bar) = bar(res.heats.get(login))
  {
    let a = s.len();
    s.push_str(bar.glyph);
    spans.push(Span { range: a..s.len(), ink: Ink(bar.ink), bold: false });
    ib.push(gap(s.len(), res.images.px(3)));
  }
}

// the heatsync sub badge at the end of `s`: for an active plus member from their first day, who someone is, so
// no switch hides it. the same data the plus tenure always came from (`/api/paints` plus_since). the picture is
// the site's, the step by whole months, the 18, 36 or 72px file nearest the device px it is drawn at (a zoom, a 2x screen), and from 5 years the animated one unless
// emotes are set not to move
pub(super) fn sub(res: &mut Res, id: &PaintId, s: &str, ib: &mut Vec<InlineBox>, boxes: &mut Vec<EmoteBox>) {
  let Some(since) = res.cosmetics.plus(id) else { return };
  let tier = plus::tier(plus::months(since, crate::util::time::now_ms()));
  let url = plus::url(tier, res.images.px(BADGE_PX), res.look.animate_emotes);
  push_badge(res, &url, None, s, ib, boxes);
}

// what trails a name: the picked heatsync badge (ext .hs-badge), on a sender and on a reply's parent, never on
// an @name in the words. one heatsync mark per name: an active plus member wears the sub badge before the name
// instead, so their pick stays quiet; the badge is colored by its catalogue entry
pub(super) fn after_name(res: &mut Res, uid: &PaintId, s: &mut String, spans: &mut Vec<Span>, ib: &mut Vec<InlineBox>) {
  if res.cosmetics.plus(uid).is_some() {
    return;
  }
  if let Some(d) = res.cosmetics.hs_badge(uid) {
    ib.push(gap(s.len(), res.images.px(4)));
    let a = s.len();
    s.push_str(d.glyph);
    spans.push(Span { range: a..s.len(), ink: Ink((d.ink)()), bold: false });
    ib.push(gap(s.len(), res.images.px(2)));
  }
}
