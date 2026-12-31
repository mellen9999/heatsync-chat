//! one row as the chat parity check reads it back (src/app/tests_chatparity.rs): the fill it wears, the ink its name
//! is laid out in, its words with each picture turned into the id its address carries, and the people it names

use super::layout::layout_row;
use super::*;
use parley::PositionedLayoutItem;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };

pub(crate) struct Seen {
  pub fill: Option<&'static str>,
  pub ink: Option<u32>,
  pub body: String,
  pub named: Vec<String>,
}

/// the id a picture's address carries, the same rule in every client
pub(crate) fn emote_id(url: &str) -> String {
  for marker in ["/emoticons/v2/", "/emotes/", "/emote/"] {
    if let Some((_, rest)) = url.split_once(marker) {
      return rest.split(['/', '.', '?']).next().unwrap_or_default().to_string();
    }
  }
  url.to_string()
}

fn fill_name(bg: u32) -> &'static str {
  if bg == theme::fill_stream() {
    "stream"
  } else if bg == theme::fill_olive() {
    "olive"
  } else if bg == theme::fill_purple() {
    "purple"
  } else if bg == theme::fill_navy() {
    "navy"
  } else if bg == theme::fill_teal() {
    "teal"
  } else if bg == theme::fill_green() {
    "green"
  } else if bg == theme::mention_bg() {
    "red"
  } else {
    "other"
  }
}

pub(crate) fn read(res: &mut Res, chan: &str, m: &Message) -> Seen {
  let fill = fill::of(m, 0, res.look.first_row).map(|f| fill_name(f.bg));
  let l = layout_row(res, chan, m, 0, 600, NO_OPTS);
  let mut ink = None;
  for item in l.layout.lines().flat_map(|ln| ln.items().collect::<Vec<_>>()) {
    if let PositionedLayoutItem::GlyphRun(gr) = item {
      let at = gr.run().text_range();
      if !l.nick.is_empty() && at.start < l.nick.end && l.nick.start < at.end {
        ink = Some(gr.style().brush.0 & 0xff_ffff);
      }
    }
  }
  // each picture stands where its word was; an overlay's own word goes
  let mut cuts: Vec<(usize, usize, String)> = Vec::new();
  for b in l.boxes.iter().filter(|b| b.word.1 > b.word.0) {
    let id = |i| res.images.url(i).map(emote_id).unwrap_or_else(|| "?".into());
    let mut ids = vec![id(b.img)];
    ids.extend(b.zw.iter().map(|z| id(*z)));
    cuts.push((b.word.0 as usize, b.word.1 as usize, format!("{{{}}}", ids.join("+"))));
    cuts.extend(b.zw_words.iter().map(|(a, e)| (*a as usize, *e as usize, String::new())));
  }
  cuts.sort_by_key(|c| c.0);
  let mut body = String::new();
  let mut at = 0;
  for (a, e, with) in cuts {
    if a < at || e > m.body.len() {
      continue;
    }
    body.push_str(&m.body[at..a]);
    body.push_str(&with);
    at = e;
  }
  body.push_str(&m.body[at..]);
  let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
  Seen { fill, ink, body, named: l.mentions.iter().map(|x| x.login.to_string()).collect() }
}
