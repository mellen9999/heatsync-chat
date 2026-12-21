// the slash commands that ask heatsync.org for something or tell it something: mark every dm and whisper read,
// and the lists and lookups the site has (trending people, the hottest streams, categories, the archive search).
// a word with no use here is no command of ours and falls through to the next parser
#[derive(Debug, PartialEq, Eq)]
pub enum Cmd {
  // /readall: every dm and every whisper read, on the account (and so on every client)
  ReadAll,
  // /trending: the people with the most heat
  Trending,
  // /top: the hottest streams live now
  Top,
}

pub fn command(text: &str) -> Option<Cmd> {
  let t = text.trim();
  let (word, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
  let rest = rest.trim();
  match word.to_ascii_lowercase().as_str() {
    "/readall" if rest.is_empty() => Some(Cmd::ReadAll),
    "/trending" if rest.is_empty() => Some(Cmd::Trending),
    "/top" if rest.is_empty() => Some(Cmd::Top),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn readall_takes_no_words() {
    assert_eq!(command("/readall"), Some(Cmd::ReadAll));
    assert_eq!(command("  /ReadAll "), Some(Cmd::ReadAll));
    assert_eq!(command("/readall now"), None);
    assert_eq!(command("/read"), None);
    assert_eq!(command("readall"), None);
  }

  #[test]
  fn trending_takes_no_words() {
    assert_eq!(command("/trending"), Some(Cmd::Trending));
    assert_eq!(command(" /Trending "), Some(Cmd::Trending));
    assert_eq!(command("/trending now"), None);
    assert_eq!(command("/trend"), None);
  }

  #[test]
  fn top_takes_no_words() {
    assert_eq!(command("/top"), Some(Cmd::Top));
    assert_eq!(command("/TOP "), Some(Cmd::Top));
    assert_eq!(command("/top 5"), None);
    assert_eq!(command("/topic"), None);
  }
}
