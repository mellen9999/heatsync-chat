// the feed tags a person follows on the account (/tag, /untag, /tags): a tag's name as the site takes it, and the
// list read back. the answer is a stranger's json: bad names are left out and the count is capped
use serde_json::Value;

// the most tags one list keeps (the server's own cap on a read)
pub const MAX: usize = 1000;
// the most tags /tags says in one line
pub const SHOWN: usize = 25;

// a tag as the site takes it: letters, digits and _, starting with a letter, 2 to 30 long, lower case. what a
// person types may lead with # and any case. None = not a tag
pub fn tag(word: &str) -> Option<String> {
  let t = word.trim().trim_start_matches('#').to_ascii_lowercase();
  let mut c = t.chars();
  let first = c.next()?;
  let ok = first.is_ascii_lowercase()
    && (2..=30).contains(&t.len())
    && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
  ok.then_some(t)
}

// `GET /api/tags/following`: `tags[{name}]`, newest follow first. None = no list in the answer
pub fn read(v: &Value) -> Option<Vec<String>> {
  let list = v.get("tags")?.as_array()?;
  Some(list.iter().filter_map(|t| tag(t.get("name")?.as_str()?)).take(MAX).collect())
}

// the line /tags says: the first tags with #, and a … when there are more
pub fn line(tags: &[String]) -> String {
  let mut s = tags.iter().take(SHOWN).map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ");
  if tags.len() > SHOWN {
    s.push_str(" …");
  }
  s
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_tag_is_what_the_site_takes() {
    assert_eq!(tag("Gaming").as_deref(), Some("gaming"));
    assert_eq!(tag(" #speed_run2 ").as_deref(), Some("speed_run2"));
    assert_eq!(tag("##x"), None, "one # only");
    for bad in ["", "#", "a", "2fast", "_x", "a b", "a-b", "é", "a/b", "../x", &"a".repeat(31)] {
      assert_eq!(tag(bad), None, "{bad:?}");
    }
    assert!(tag(&"a".repeat(30)).is_some());
  }

  #[test]
  fn the_list_keeps_the_good_names_and_none_of_the_rest() {
    let v = json!({"tags": [{"name": "gaming"}, {"name": "A B"}, {"nom": "x"}, {"name": 5}, {"name": "irl"}]});
    assert_eq!(read(&v), Some(vec!["gaming".to_owned(), "irl".to_owned()]));
    assert_eq!(read(&json!({"tags": []})), Some(vec![]));
    assert_eq!(read(&json!({"error": "x"})), None);
    assert_eq!(read(&json!({"tags": "x"})), None);
  }

  #[test]
  fn the_line_is_cut_at_a_screenful() {
    assert_eq!(line(&["a1".into(), "b2".into()]), "#a1 #b2");
    let many: Vec<String> = (0..30).map(|i| format!("t{i}")).collect();
    let l = line(&many);
    assert!(l.ends_with(" …") && l.matches('#').count() == SHOWN, "{l}");
  }
}
