//! a #tag in a chat line is the site's rule and nothing more: plain magenta words, no underline, no fill, and
//! never inside a link or a person's name. (the colour is one span push in layout.rs; the rule is
//! model/tagcard.rs, the cases in its tests are the site's)

use super::layout::layout_row;
use super::*;
use crate::ui::res::Res;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None };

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
