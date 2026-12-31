// which fill a row wears (heatsync shared/brand/tokens.json; ext styles/21-brand-rows.css + fill-family.js).
// a notification row is a solid fill from the dim set, the dim twin of its meaning: olive stream notes, a darker yellow for went live / switched,
// purple new people, navy support, green mod anniversaries, teal channel points + the broadcaster's voice, red for-you. plain chat
// never gets one. a filled row skips zebra, keeps its label's own colour and writes everything else white
use crate::model::filter;
use crate::model::message::{Kind, Message, Notice, flag};
use crate::ui::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Fill {
  pub bg: u32,
  // the row's label (system line, first-message words, chips): the fill's own colour
  pub label: u32,
}

fn olive() -> Fill {
  Fill { bg: theme::fill_olive(), label: theme::label_olive() }
}
fn stream() -> Fill {
  Fill { bg: theme::fill_stream(), label: theme::label_stream() }
}
fn purple() -> Fill {
  Fill { bg: theme::fill_purple(), label: theme::label_purple() }
}
fn navy() -> Fill {
  Fill { bg: theme::fill_navy(), label: theme::label_navy() }
}
fn green() -> Fill {
  Fill { bg: theme::fill_green(), label: theme::label_green() }
}
fn teal() -> Fill {
  Fill { bg: theme::fill_teal(), label: theme::label_teal() }
}
fn red() -> Fill {
  Fill { bg: theme::mention_bg(), label: theme::label_red() }
}

// the ext's order (rowFill): for-you, a rule, new people, the broadcaster's voice, support, then a stream
// line (went live / switched: the stream fill, its label white; the other stream notes: olive, its label yellow)
// `first`: twitch's first message ever in the channel wears its purple row (the first-message switch)
pub(super) fn of(m: &Message, look: u8, first: bool) -> Option<Fill> {
  let x = m.x.as_deref();
  if m.has(flag::ALERT) || x.is_some_and(|x| x.held.is_some()) {
    return Some(red());
  }
  if look & filter::MARKED != 0 {
    return Some(Fill { bg: theme::rule_fill(filter::mark_slot(look)), label: theme::label_red() });
  }
  let n = m.notice();
  if (first && m.has(flag::FIRST)) || n == Notice::Raid || x.is_some_and(|x| x.intro) {
    return Some(purple());
  }
  if m.has(flag::HIGHLIGHTED) || matches!(n, Notice::Announce | Notice::Redeem) || x.is_some_and(|x| !x.fx.is_empty()) {
    return Some(teal());
  }
  if n == Notice::ModAnniv {
    return Some(green());
  }
  if n != Notice::Plain {
    return Some(navy());
  }
  // a went-live or switched line (it carries its beat) wears the stream fill, every other stream note the olive
  (m.kind == Kind::Event).then(|| if x.is_some_and(|x| x.beat.is_some()) { stream() } else { olive() })
}
