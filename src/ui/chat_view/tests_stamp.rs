//! the clock opens the first line of every row: a sub's headline and a first message's label come after it, never
//! before (ext: the stamp span leads the row; tui: the stamp is the first prefix)

use super::layout::layout_row;
use super::*;
use crate::i18n::t;
use crate::model::message::Notice;
use crate::ui::res::Res;
use crate::util::time::clock;

const ON: Opts = Opts { ts: true, tags: false, find: None, yt: ("", "") };
const TS: i64 = 1_700_000_000_000;

fn said(body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = body.into();
  m.ts = TS;
  m
}

fn text_of(res: &mut Res, m: &Message, o: Opts) -> String {
  layout_row(res, "c", m, 0, 600, o).text.to_string()
}

fn res_on(on: bool) -> Res {
  let mut res = Res::new(1.0);
  res.look.timestamps = on;
  res.look.tags = false;
  res
}

#[test]
fn a_subs_headline_comes_after_the_time_on_line_one() {
  let mut res = res_on(true);
  let mut m = said("hype");
  m.system = Some("amy subscribed for 5 months".into());
  m.extra().notice = Notice::Milestone;
  let stamp = clock(m.ts, res.look.twelve, res.look.seconds);
  let text = text_of(&mut res, &m, ON);
  let line1 = text.lines().next().unwrap();
  assert_eq!(line1, format!("{stamp} amy subscribed for 5 months"), "the time first, the headline after, one line");
  assert!(text.lines().nth(1).unwrap().contains("hype"), "the words are the second line, with no second time");
  assert_eq!(text.matches(&stamp).count(), 1);
}

#[test]
fn a_first_message_label_comes_after_the_time() {
  let mut res = res_on(true);
  res.look.first_row = true;
  let mut m = said("hello");
  m.flags |= flag::FIRST;
  let stamp = clock(m.ts, res.look.twelve, res.look.seconds);
  let text = text_of(&mut res, &m, ON);
  assert!(text.starts_with(&format!("{stamp} ")), "the time opens the row: {text:?}");
  assert!(text.find(&stamp).unwrap() < text.find(t("ui.chat.first_message")).unwrap());
}

#[test]
fn a_reply_keeps_its_line_above_and_the_time_opens_the_line_under() {
  let mut res = res_on(true);
  let mut m = said("sure");
  m.reply_to = Some("amy".into());
  let stamp = clock(m.ts, res.look.twelve, res.look.seconds);
  let text = text_of(&mut res, &m, ON);
  assert!(text.lines().next().unwrap().contains("@amy"));
  assert!(text.lines().nth(1).unwrap().starts_with(&format!("{stamp} ")), "{text:?}");
}

#[test]
fn timestamps_off_leave_no_time_on_any_of_them() {
  let mut res = res_on(false);
  let mut m = said("hype");
  m.system = Some("amy subscribed".into());
  let stamp = clock(m.ts, res.look.twelve, res.look.seconds);
  assert!(text_of(&mut res, &m, ON).starts_with("amy subscribed"));
  assert!(!text_of(&mut res, &m, ON).contains(&stamp));
  let mut res = res_on(true);
  assert!(!text_of(&mut res, &m, Opts { ts: false, ..ON }).contains(&stamp), "a view that never shows time");
}

// the brush the first glyphs of the row (its time) were laid out in
fn first_ink(l: &Laid) -> u32 {
  l.layout
    .lines()
    .flat_map(|ln| ln.items().collect::<Vec<_>>())
    .find_map(|item| match item {
      parley::PositionedLayoutItem::GlyphRun(gr) => Some(gr.style().brush.0),
      _ => None,
    })
    .expect("the row has glyphs")
}

// the time is the dim gray (#808080), lifted to #bcbcbc where a zebra stripe is drawn under it
#[test]
fn a_rows_time_is_the_dim_gray_that_lifts_on_a_zebra_stripe() {
  use crate::ui::text::Ink;
  let mut res = Res::new(1.0);
  res.look.timestamps = true;
  let ink = first_ink(&layout_row(&mut res, "c", &said("hi"), 0, 600, ON));
  assert_eq!(ink & 0xff_ffff, theme::dim());
  assert_ne!(ink & Ink::LIFT, 0, "the stripe draws it in dim_stripe");
  assert_eq!((theme::dim(), theme::dim_stripe()), (0x808080, 0xbcbcbc));
  // a notice row's time lifts too
  let m = Message::system(TS, Platform::Twitch, "twitch is back");
  assert_ne!(first_ink(&layout_row(&mut res, "c", &m, 0, 600, ON)) & Ink::LIFT, 0);
}
