// what a stranger's name and words do to the row they sit in: which way the words read, one row or two
use super::layout::layout_row;
use super::*;
use crate::ui::res::Res;
use parley::Affinity;
use parley::editing::Cursor;

const NO_OPTS: Opts = Opts { ts: false, tags: false, find: None, yt: ("", "") };

// left edge, in px, of the character that starts at byte `at` of the laid-out text
fn x_at(l: &Laid, at: usize) -> f64 {
  Cursor::from_byte_index(&l.layout, at, Affinity::Downstream).geometry(&l.layout, 1.0).x0
}

fn row(nick: &str, body: &str) -> Laid {
  let mut res = Res::new(1.0);
  let mut m = Message::system(1, Platform::Twitch, "x");
  m.kind = Kind::Chat;
  m.nick = nick.into();
  m.body = body.into();
  layout_row(&mut res, "c", &m, 0, 600, NO_OPTS)
}

// the words of a row read left to right: its first letter is left of its last
fn reads_in_order(l: &Laid, words: &str) -> bool {
  let first = l.text.find(words).unwrap();
  let last = first + words.len() - words.chars().last().unwrap().len_utf8();
  x_at(l, first) < x_at(l, last)
}

#[test]
fn a_name_or_words_left_open_on_an_override_cannot_move_the_rest_of_the_row() {
  // name ends, ": ", words: the words start right of the name's end and read left to right
  for nick in ["bob\u{202e}", "bob\u{2067}", "bob\u{202b}\u{2066}"] {
    let l = row(nick, "this is words");
    let w = l.text.find("this is words").unwrap();
    assert!(x_at(&l, w) >= x_at(&l, l.nick.end), "{nick:?}: the words start left of the name's end");
    assert!(reads_in_order(&l, "this is words"), "{nick:?}: the words read backwards");
  }
  // an override left open in the words reverses nothing after them
  let l = row("bob", "this \u{202e}is words");
  assert!(reads_in_order(&l, "this "));
}

#[test]
fn honest_lines_in_other_scripts_lay_out_as_they_did() {
  for (nick, words) in [
    ("عربي", "مرحبا بالعالم 123"),
    ("עברית", "שלום עולם 123"),
    ("ไทย", "สวัสดีชาวโลก"),
    ("हिन्दी", "नमस्ते दुनिया"),
    ("bob", "日本語 🔥 👨\u{200d}👩\u{200d}👧 ok"),
    // pasted with their own closing marks: balanced, so left alone
    ("bob", "\u{202b}مرحبا\u{202c} hi"),
  ] {
    let l = row(nick, words);
    assert!(l.text.ends_with(words), "{nick}: the words drew as sent: {:?}", l.text);
    assert_eq!(l.layout.len(), 1);
  }
}
