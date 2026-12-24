// the slash commands that ask heatsync.org for something or tell it something: mark every dm and whisper read,
// and the lists and lookups the site has (trending people, the hottest streams, categories, the archive search).
// a word with no use here is no command of ours and falls through to the next parser
// the feedback board: the site's page, opened in the browser (where feedback is written and answered)
pub const FEEDBACK: &str = "https://heatsync.org/feedback";

#[derive(Debug, PartialEq, Eq)]
pub enum Cmd {
  // /readall: every dm and every whisper read, on the account (and so on every client)
  ReadAll,
  // /trending: the people with the most heat
  Trending,
  // /top: the hottest streams live now
  Top,
  // /cats: what is live by category
  Cats,
  // /search <words>: chat lines of the archive; empty words = how it is used
  Search(String),
  // /searchposts <words>: feed posts; empty words = how it is used
  Posts(String),
  // /feedback: the board, in the browser
  Feedback,
  // /tag <name> and /untag <name>: follow or stop following a feed tag (the word as typed; empty = how it is used)
  Tag(String),
  Untag(String),
  // /tags: the tags you follow
  Tags,
  // /vod <id or link> [time]: a twitch vod's chat, replayed (app/replay.rs)
  Vod(String),
}

pub fn command(text: &str) -> Option<Cmd> {
  let t = text.trim();
  let (word, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
  let rest = rest.trim();
  match word.to_ascii_lowercase().as_str() {
    "/readall" if rest.is_empty() => Some(Cmd::ReadAll),
    "/trending" if rest.is_empty() => Some(Cmd::Trending),
    "/top" if rest.is_empty() => Some(Cmd::Top),
    "/cats" if rest.is_empty() => Some(Cmd::Cats),
    "/search" => Some(Cmd::Search(super::browse::query(rest).unwrap_or_default())),
    "/tag" => Some(Cmd::Tag(rest.to_owned())),
    "/untag" => Some(Cmd::Untag(rest.to_owned())),
    "/tags" if rest.is_empty() => Some(Cmd::Tags),
    "/feedback" if rest.is_empty() => Some(Cmd::Feedback),
    "/vod" => Some(Cmd::Vod(rest.to_owned())),
    "/searchposts" => Some(Cmd::Posts(super::browse::query(rest).unwrap_or_default())),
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

  #[test]
  fn cats_takes_no_words() {
    assert_eq!(command("/cats"), Some(Cmd::Cats));
    assert_eq!(command("/CATS "), Some(Cmd::Cats));
    assert_eq!(command("/cats irl"), None);
    assert_eq!(command("/cat"), None);
  }

  #[test]
  fn search_takes_its_words_as_one_line() {
    assert_eq!(command("/search  hello \t world "), Some(Cmd::Search("hello world".into())));
    assert_eq!(command("/searchposts the app"), Some(Cmd::Posts("the app".into())));
    assert_eq!(command("/search"), Some(Cmd::Search(String::new())));
    assert_eq!(command("/searches"), None);
  }

  #[test]
  fn feedback_takes_no_words_and_is_a_link_the_browser_door_takes() {
    assert_eq!(command("/feedback"), Some(Cmd::Feedback));
    assert_eq!(command(" /Feedback "), Some(Cmd::Feedback));
    assert_eq!(command("/feedback the app is great"), None);
    assert_eq!(command("/feedbacks"), None);
    assert!(FEEDBACK.starts_with("https://heatsync.org/") && !FEEDBACK.contains(char::is_whitespace));
  }

  #[test]
  fn tag_takes_its_word_as_typed() {
    assert_eq!(command("/tag  #Gaming "), Some(Cmd::Tag("#Gaming".into())));
    assert_eq!(command("/untag irl"), Some(Cmd::Untag("irl".into())));
    assert_eq!(command("/tag"), Some(Cmd::Tag(String::new())));
    assert_eq!(command("/tags"), Some(Cmd::Tags));
    assert_eq!(command("/tags irl"), None);
    assert_eq!(command("/tagx"), None);
  }
}
