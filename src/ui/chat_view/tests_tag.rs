//! a #tag in a chat line is the site's rule and nothing more: plain magenta words, no underline, no fill, and
//! never inside a link or a person's name. (the colour is one span push in layout.rs; the rule is
//! model/tagcard.rs, the cases in its tests are the site's)

use super::layout::layout_row;
use super::*;
use crate::model::message::{Extra, Seg};
use crate::ui::res::Res;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };

fn said(body: &str) -> Message {
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.login = "bob".into();
  m.nick = "bob".into();
  m.body = body.into();
  m
}

fn tags_of(body: &str) -> Vec<String> {
  let mut res = Res::new(1.0);
  let lay = layout_row(&mut res, "c", &said(body), 0, 600, NO_OPTS);
  assert!(lay.unders.is_empty(), "a tag is never underlined: {body}");
  lay.tags.iter().map(|(_, t)| t.to_string()).collect()
}

#[test]
fn a_hashtag_in_a_line_is_found_by_the_sites_rule() {
  assert_eq!(tags_of("go #Rust_2 (#ab) done#tag ok"), ["Rust_2", "ab", "tag"]);
  assert_eq!(tags_of("#tagé"), ["tag"]);
  assert!(tags_of("#a #1abc #_ab").is_empty());
}

#[test]
fn a_hashtag_that_is_part_of_a_link_stays_the_link() {
  assert_eq!(tags_of("see https://example.com/a#frag and #real"), ["real"]);
}

#[test]
fn a_tag_in_a_went_live_title_is_a_plated_magenta_run_and_a_game_or_chat_line_makes_none() {
  let mut res = Res::new(1.0);
  let title = |what: &str| {
    let mut m = Message::system(1, Platform::Twitch, "");
    m.kind = Kind::Event;
    m.login = "x_q".into();
    m.nick = "x_q".into();
    let seg = |text: &str, ink| Seg { text: text.into(), ink, bold: false };
    m.x = Some(Box::new(Extra {
      tail: vec![seg(" ● went live — Chess", theme::green()), seg(" · ", theme::dim()), seg(what, theme::fg())].into(),
      hideable: true,
      ..Extra::default()
    }));
    m
  };
  let lay = layout_row(&mut res, "c", &title("ranked #BUNGULATE tonight"), 0, 600, NO_OPTS);
  let cut: Vec<&str> = lay.plates.iter().map(|r| &lay.text[r.clone()]).collect();
  assert_eq!(cut, ["#BUNGULATE"]);
  // a game's own name in the label run is not a title
  let lay = layout_row(&mut res, "c", &title("no tags here"), 0, 600, NO_OPTS);
  assert!(lay.plates.is_empty());
  // a chat line has no plates: its tags are the words' own
  let lay = layout_row(&mut res, "c", &said("go #Rust_2"), 0, 600, NO_OPTS);
  assert!(lay.plates.is_empty() && lay.tags.len() == 1);
}
