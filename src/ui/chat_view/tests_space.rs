//! a run of spaces in a line shows as one, ends trimmed, the way the ext's html and the tui show it. display only: the
//! body keeps every space the sender typed (copy, search and sending read it whole), and the composer keeps what is typed

use super::layout::layout_row;
use super::*;
use crate::emotes::{Emote, Provider};
use crate::ui::res::Res;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };
const URL: &str = "https://cdn.7tv.app/emote/kek/1x.webp";

fn said(body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = body.into();
  m
}

fn room() -> Res {
  let mut res = Res::new(1.0);
  res.emotes.set(
    Some("c"),
    Provider::SevenTv,
    [("KEK".into(), Emote { url: URL.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into(),
  );
  res
}

// the words of the row: what follows the name's colon
fn drawn(res: &mut Res, m: &Message) -> String {
  let l = layout_row(res, "c", m, 0, 900, NO_OPTS);
  l.text.get(l.hdr.end..).unwrap_or("").trim_start_matches('\n').to_owned()
}

#[test]
fn a_live_line_shows_one_space_between_words_and_trims_the_ends() {
  let mut res = Res::new(1.0);
  assert_eq!(drawn(&mut res, &said("another   day")), "bob: another day");
  assert_eq!(drawn(&mut res, &said("  another \t day  ")), "bob: another day");
  let m = said("another   day");
  assert_eq!(&*m.body, "another   day", "the line itself is untouched");
  let l = layout_row(&mut res, "c", &m, 0, 900, NO_OPTS);
  assert!(super::select::line_words(&m, &l, 0..l.text.len()).contains("another   day"), "copy gives what was said");
}

// the row of a line, as its text and the places its emote slots sit at
fn shape(res: &mut Res, m: &Message) -> (String, Vec<usize>) {
  let l = layout_row(res, "c", m, 0, 900, NO_OPTS);
  (l.text.to_string(), l.boxes.iter().map(|b| b.word.1 as usize - b.word.0 as usize).collect())
}

#[test]
fn an_emote_neighbour_has_one_gap_not_two() {
  let mut res = room();
  let (loose, plain) = (said("so  KEK   fun"), said("so KEK fun"));
  let (l, p) = (shape(&mut res, &loose), shape(&mut res, &plain));
  assert_eq!(p.1, [3], "the emote is drawn");
  assert_eq!(l, p, "extra spaces around the emote change nothing");
  assert_eq!(layout_row(&mut res, "c", &loose, 0, 900, NO_OPTS).boxes[0].word, (4, 7), "still on its own bytes");
  let (loose, plain) = (said("   KEK  KEK  "), said("KEK KEK"));
  assert_eq!(shape(&mut res, &loose), shape(&mut res, &plain), "leading and trailing space is trimmed");
}

#[test]
fn a_reply_line_and_the_mention_row_show_one_space_too() {
  let mut res = Res::new(1.0);
  let mut m = said("@deadlockb   compare   it");
  m.reply_to = Some("deadlockb".into());
  m.reply_text = Some("  the   deck  \t  tonight ".into());
  let l = layout_row(&mut res, "c", &m, 0, 900, NO_OPTS);
  assert!(l.text[..l.hdr.end].ends_with(": the deck tonight"), "reply context: {:?}", &l.text[..l.hdr.end]);
  assert_eq!(drawn(&mut res, &m), "bob: compare it", "the parent's name is still left out");
  // the mention plate: the row of a line that names you is the same words on a fill
  let mut me = said("hey   @me_dev    look");
  me.flags |= crate::model::message::flag::HIGHLIGHTED;
  assert_eq!(drawn(&mut res, &me), "bob: hey @me_dev look");
}

#[test]
fn a_history_line_shows_one_space_and_keeps_its_emote_bytes() {
  let bucket = |body: &str| {
    let v = serde_json::json!({
      "v": 1,
      "lines": [[1_000, "bob", "bob", 0, [], body, {"twitch": {"KEK": URL}}, null, 0, "id1"]],
    });
    crate::model::replay::parse_bucket(&v, "c", 0).expect("a bucket").lines.remove(0)
  };
  let (loose, plain) = (bucket("so  KEK   fun"), bucket("so KEK fun"));
  assert_eq!(&*loose.body, "so  KEK   fun", "the line itself is untouched");
  assert_eq!(loose.emotes.len(), 1, "the emote word is found past the extra spaces");
  assert_eq!((loose.emotes[0].0.start, loose.emotes[0].0.end), (4, 7));
  let mut res = room();
  assert_eq!(shape(&mut res, &loose), shape(&mut res, &plain), "the same row as the single-spaced line");
  assert_eq!(shape(&mut res, &loose).1, [3]);
}

#[test]
fn the_composer_keeps_every_space_typed() {
  let mut line = crate::model::line::Line::default();
  line.insert("another   day ");
  assert_eq!(line.text, "another   day ");
  assert_eq!(line.take().as_deref(), Some("another   day"), "sent as typed, only the ends as before");
}
