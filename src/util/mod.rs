pub mod clip;
pub mod clock;
pub mod crash;
// one file per platform, same functions in each: the app never asks which os it is on
#[cfg_attr(unix, path = "dirs_unix.rs")]
#[cfg_attr(windows, path = "dirs_windows.rs")]
pub mod dirs;
pub mod font;
pub mod mem;
pub mod notify;
pub mod open;
#[cfg_attr(unix, path = "owner_unix.rs")]
#[cfg_attr(windows, path = "owner_windows.rs")]
pub mod owner;
pub mod pump;
#[cfg_attr(unix, path = "rss_unix.rs")]
#[cfg_attr(windows, path = "rss_windows.rs")]
pub mod rss;
pub mod sound;
// the unix halves (clipboard, font) run tools; windows asks the system directly
#[cfg(unix)]
pub mod spawn;
#[cfg_attr(unix, path = "stdio_unix.rs")]
#[cfg_attr(windows, path = "stdio_windows.rs")]
pub mod stdio;
pub mod time;
pub mod trace;
pub mod wav;
#[cfg(windows)]
pub mod win;

// `s` with every control character (tab, newline, escape, ...) as one space: text from outside stays one
// line. callers cut it by their own rule after (`.take(n)` chars, `clamp` bytes, ...)
pub fn blank(s: &str) -> impl Iterator<Item = char> + '_ {
  s.chars().map(|c| if c.is_control() { ' ' } else { c })
}

// `s` with every control character dropped
pub fn strip(s: &str) -> impl Iterator<Item = char> + '_ {
  s.chars().filter(|c| !c.is_control())
}

// text from outside as one trimmed line of at most `max` chars
pub fn one_line(s: &str, max: usize) -> String {
  blank(s).take(max).collect::<String>().trim().to_owned()
}

// at most `max` bytes of `s`, cut on a char boundary
pub fn clamp(s: &str, max: usize) -> &str {
  if s.len() <= max {
    return s;
  }
  let mut end = max;
  while !s.is_char_boundary(end) {
    end -= 1;
  }
  &s[..end]
}

// what closes every direction override, embedding and isolate in `s` that it leaves open, in the order they
// must close. a stranger's name or words with one left open reorder everything after them in the row (the
// colon, the words, the next name); with these after them they end where the stranger's text ends. a
// balanced line (honest right-to-left text pasted with its own closing marks) gets nothing
pub fn bidi_closers(s: &str) -> String {
  const PDF: char = '\u{202c}';
  const PDI: char = '\u{2069}';
  let mut open: Vec<char> = Vec::new();
  for c in s.chars() {
    match c {
      '\u{202a}'..='\u{202b}' | '\u{202d}'..='\u{202e}' => open.push(PDF),
      '\u{2066}'..='\u{2068}' => open.push(PDI),
      PDF => {
        // closes the nearest embedding; one opened inside an isolate is not its to close
        if let Some(i) = open.iter().rposition(|k| *k == PDF)
          && !open[i..].contains(&PDI)
        {
          open.truncate(i);
        }
      }
      PDI => {
        // closes the nearest isolate and everything opened inside it
        if let Some(i) = open.iter().rposition(|k| *k == PDI) {
          open.truncate(i);
        }
      }
      _ => {}
    }
  }
  open.into_iter().rev().collect()
}

// one url path segment, RFC 3986 unreserved bytes kept and everything else %XX
pub fn path_seg(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  for b in s.bytes() {
    if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
      out.push(b as char);
    } else {
      out.push_str(&format!("%{b:02X}"));
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_a_stranger_leaves_open_is_closed_and_what_is_balanced_is_left() {
    assert_eq!(bidi_closers("bob\u{202e}"), "\u{202c}");
    assert_eq!(bidi_closers("bob\u{2067}"), "\u{2069}");
    assert_eq!(bidi_closers("a\u{202b}b\u{2066}c"), "\u{2069}\u{202c}");
    assert_eq!(bidi_closers("a\u{202e}b\u{202c}"), "");
    assert_eq!(bidi_closers("a\u{2067}b\u{2069}"), "");
    // a closing mark with nothing open is nothing
    assert_eq!(bidi_closers("a\u{202c}\u{2069}b"), "");
    // an isolate ends what was opened inside it
    assert_eq!(bidi_closers("\u{2067}\u{202e}x\u{2069}"), "");
    // the plain direction marks open nothing
    assert_eq!(bidi_closers("a\u{200f}b\u{200e}"), "");
    // honest lines in every script need nothing
    for line in ["مرحبا بالعالم 123", "שלום עולם", "สวัสดีชาวโลก", "नमस्ते दुनिया", "日本語 🔥 👨\u{200d}👩\u{200d}👧"]
    {
      assert_eq!(bidi_closers(line), "");
    }
  }

  #[test]
  fn control_characters_blank_or_go() {
    assert_eq!(blank("a\tb\nc\u{1b}d é").collect::<String>(), "a b c d é");
    assert_eq!(strip("a\tb\nc\u{1b}d é").collect::<String>(), "abcd é");
    assert_eq!(blank("a\u{85}b").collect::<String>(), "a b", "c1 controls too");
  }

  #[test]
  fn path_segments_keep_only_unreserved() {
    assert_eq!(path_seg("ab/cd+e=="), "ab%2Fcd%2Be%3D%3D");
    assert_eq!(path_seg("01ABC-x_y.z~"), "01ABC-x_y.z~");
  }
}
