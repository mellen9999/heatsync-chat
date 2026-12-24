// `/emotes <word>`: the commands of your list kept on this device (emotes/yours.rs, app/yours.rs). bare `/emotes` is the
// screen; any other word is no command and stays in the box
#[derive(PartialEq, Eq, Debug)]
pub enum Sub {
  // the whole list as one line of text, on the clipboard
  Code,
  // a code off the clipboard joins the list
  Load,
  // this device's list goes into the account (the answer to the sign-in question, asked again on purpose)
  Bring,
  // a saved picture's word of your own: the word it has now, the word it should have ("" = missing: usage)
  Name(String, String),
  // the last change put back, and done again
  Undo,
  Redo,
  // the pictures that left the list lately; one of them back by its word ("" = missing: usage)
  Removed,
  Restore(String),
  // named copies of the list: all of them, one made, one added to the list, one forgotten (a name "" = missing: usage)
  Sets,
  SetSave(String),
  SetUse(String),
  SetRm(String),
}

// `tail` is what follows `/emotes`, trimmed and never empty
pub fn parse(tail: &str) -> Option<Sub> {
  let (sub, rest) = tail.split_once(char::is_whitespace).unwrap_or((tail, ""));
  let rest = rest.trim();
  match sub.to_ascii_lowercase().as_str() {
    "code" if rest.is_empty() => Some(Sub::Code),
    "load" if rest.is_empty() => Some(Sub::Load),
    "bring" if rest.is_empty() => Some(Sub::Bring),
    "undo" if rest.is_empty() => Some(Sub::Undo),
    "redo" if rest.is_empty() => Some(Sub::Redo),
    "removed" if rest.is_empty() => Some(Sub::Removed),
    "sets" if rest.is_empty() => Some(Sub::Sets),
    "restore" => Some(Sub::Restore(rest.to_owned())),
    "set" => {
      let (verb, name) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
      let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
      match verb.to_ascii_lowercase().as_str() {
        "save" => Some(Sub::SetSave(name)),
        "use" => Some(Sub::SetUse(name)),
        "rm" => Some(Sub::SetRm(name)),
        _ => None,
      }
    }
    "name" => {
      let (old, new) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
      Some(Sub::Name(old.to_owned(), new.trim().to_owned()))
    }
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::super::settings::{Local, local_cmd};
  use super::*;

  #[test]
  fn the_words_after_emotes_are_the_list_commands() {
    assert_eq!(local_cmd("/emotes code"), Some(Local::EmotesDo(Sub::Code)));
    assert_eq!(local_cmd("/emotes LOAD"), Some(Local::EmotesDo(Sub::Load)));
    assert_eq!(local_cmd("/emotes bring"), Some(Local::EmotesDo(Sub::Bring)));
    assert_eq!(local_cmd("/emotes"), Some(Local::Emotes));
    // any other word, or a word with more than it takes, is no command: the box keeps it
    assert_eq!(local_cmd("/emotes code x"), None);
    assert_eq!(local_cmd("/emotes refresh"), None);
  }

  #[test]
  fn the_trail_and_the_sets_are_commands_too() {
    assert_eq!(local_cmd("/emotes undo"), Some(Local::EmotesDo(Sub::Undo)));
    assert_eq!(local_cmd("/emotes Redo"), Some(Local::EmotesDo(Sub::Redo)));
    assert_eq!(local_cmd("/emotes removed"), Some(Local::EmotesDo(Sub::Removed)));
    assert_eq!(local_cmd("/emotes sets"), Some(Local::EmotesDo(Sub::Sets)));
    assert_eq!(local_cmd("/emotes restore Kappa"), Some(Local::EmotesDo(Sub::Restore("Kappa".into()))));
    assert_eq!(local_cmd("/emotes restore"), Some(Local::EmotesDo(Sub::Restore(String::new()))));
    assert_eq!(local_cmd("/emotes set save  my   mix"), Some(Local::EmotesDo(Sub::SetSave("my mix".into()))));
    assert_eq!(local_cmd("/emotes set use mix"), Some(Local::EmotesDo(Sub::SetUse("mix".into()))));
    assert_eq!(local_cmd("/emotes set rm mix"), Some(Local::EmotesDo(Sub::SetRm("mix".into()))));
    assert_eq!(local_cmd("/emotes set"), None);
    assert_eq!(local_cmd("/emotes undo now"), None);
  }

  #[test]
  fn a_name_takes_the_old_word_and_the_new_one() {
    assert_eq!(local_cmd("/emotes name Kappa  kek"), Some(Local::EmotesDo(Sub::Name("Kappa".into(), "kek".into()))));
    assert_eq!(local_cmd("/emotes name"), Some(Local::EmotesDo(Sub::Name(String::new(), String::new()))));
    assert_eq!(local_cmd("/emotes name Kappa"), Some(Local::EmotesDo(Sub::Name("Kappa".into(), String::new()))));
  }
}
