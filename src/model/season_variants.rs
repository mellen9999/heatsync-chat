// holiday emotes first, the fetched half: the season's own picture of an emote name (the santa-hat KEKW that is
// also called KEKW), asked of heatsync's `GET /api/emotes/season-variants` and kept for the session. asked only
// while the setting is on and a season is in force, never waited for: an answer that lands late joins the offer
// the way a catalog answer does. the law reads what is kept here through its `variants` ctx field. every answer
// is hostile: names and addresses are checked here before anything keeps them
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::images::url::allowed;
use crate::law::Season;

// the route's own bound on names per ask
pub const BATCH: usize = 100;
// names warmed once per room and season, after the ones the word typed is about
pub const WARM: usize = 300;
// a name asked and not answered waits this long before it is asked again
const COOL_MS: i64 = 60_000;
// what an emote name may hold (the route's own alphabet)
const MAX_NAME: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
  pub name: Box<str>,
  pub url: Box<str>,
  pub zero_width: bool,
}

#[derive(Default)]
pub struct Variants {
  // `None` = asked, this name has none
  known: HashMap<(Season, Box<str>), Option<Variant>>,
  cooling: HashMap<(Season, Box<str>), i64>,
  // seasons something was learned for: the law is handed no `variants` before that, so nothing changes
  learned: HashSet<Season>,
  // rooms whose names were already warmed this season
  warmed: HashSet<(Season, Box<str>)>,
}

pub fn valid_name(n: &str) -> bool {
  (1..=MAX_NAME).contains(&n.len())
    && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
}

impl Variants {
  pub fn any(&self, season: Season) -> bool {
    self.learned.contains(&season)
  }

  // every picture kept for the season, by its name
  pub fn all(&self, season: Season) -> impl Iterator<Item = &Variant> {
    self.known.iter().filter(move |((s, _), _)| *s == season).filter_map(|(_, v)| v.as_ref())
  }

  // is `url` the season's own picture of `name`, in any season, kept or not in force now? a pick of it is the line's
  // pick only: toggling the setting or the season ending never makes it a saved emote
  pub fn holds(&self, name: &str, url: &str) -> bool {
    self.known.iter().any(|((_, n), v)| &**n == name && v.as_ref().is_some_and(|v| &*v.url == url))
  }

  // is `url` a picture this season fetched as a season's own, whatever name asked for it
  pub fn holds_url(&self, url: &str) -> bool {
    self.known.values().flatten().any(|v| &*v.url == url)
  }

  // the same for one season: a pick of it is live only while that season is in force
  pub fn holds_url_in(&self, season: Season, url: &str) -> bool {
    self.known.iter().any(|((s, _), v)| *s == season && v.as_ref().is_some_and(|v| &*v.url == url))
  }

  // the names nothing is known about yet (and not asked a minute ago), in asks of at most `BATCH`
  pub fn due<'a>(&mut self, season: Season, names: impl IntoIterator<Item = &'a str>, now: i64) -> Vec<Vec<Box<str>>> {
    let mut seen = HashSet::new();
    let mut todo: Vec<Box<str>> = Vec::new();
    for n in names {
      let k = (season, Box::<str>::from(n));
      if !valid_name(n)
        || self.known.contains_key(&k)
        || self.cooling.get(&k).is_some_and(|&t| t > now)
        || !seen.insert(n)
      {
        continue;
      }
      self.cooling.insert(k, now + COOL_MS);
      todo.push(n.into());
    }
    todo.chunks(BATCH).map(<[_]>::to_vec).collect()
  }

  // the room's names are warmed once per season: true the first time
  pub fn warm(&mut self, season: Season, room: &str) -> bool {
    self.warmed.insert((season, room.into()))
  }

  // an answer: true when it taught something (a name with a picture), so the caller offers again
  pub fn learn(&mut self, season: Season, found: Vec<(Box<str>, Option<Variant>)>) -> bool {
    let mut new = false;
    for (name, v) in found {
      new |= v.is_some();
      self.cooling.remove(&(season, name.clone()));
      self.known.insert((season, name), v);
    }
    if new {
      self.learned.insert(season);
    }
    new
  }
}

// the route's answer for the names asked: a name a `partial` answer does not mention is left out (asked again
// later); in a whole answer it has none (the site answers `{ "variants": {} }` while no time zone is in the
// season). one it answers with null, or with anything that is not a 7tv picture of that exact name on the image
// allowlist, has none
pub fn parse(v: &Value, asked: &[Box<str>]) -> Vec<(Box<str>, Option<Variant>)> {
  let Some(map) = v.get("variants").and_then(Value::as_object) else { return Vec::new() };
  let partial = v.get("partial").and_then(Value::as_bool) == Some(true);
  asked
    .iter()
    .filter_map(|n| {
      let Some(row) = map.get(&**n) else { return (!partial).then(|| (n.clone(), None)) };
      let one = || {
        let url = row.get("url")?.as_str().filter(|u| allowed(u))?;
        (row.get("name")?.as_str()? == &**n && row.get("provider")?.as_str()? == "7tv").then(|| Variant {
          name: n.clone(),
          url: url.into(),
          zero_width: row.get("zeroWidth").and_then(Value::as_bool).unwrap_or(false),
        })
      };
      Some((n.clone(), one()))
    })
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  const X: Season = Season::Christmas;

  fn asked(n: &[&str]) -> Vec<Box<str>> {
    n.iter().map(|&s| s.into()).collect()
  }

  #[test]
  fn a_good_row_is_kept_and_everything_else_is_a_name_with_none() {
    let url = "https://cdn.7tv.app/emote/01ABC/1x.webp";
    let v = json!({ "partial": true, "variants": {
      "KEKW": { "name": "KEKW", "url": url, "provider": "7tv", "id": "01ABC", "animated": false, "zeroWidth": true },
      "Pog": null,
      "Wrong": { "name": "Other", "url": url, "provider": "7tv" },
      "Evil": { "name": "Evil", "url": "https://evil.example/x.webp", "provider": "7tv" },
      "Odd": { "name": "Odd", "url": url, "provider": "bttv" },
    }});
    let got = parse(&v, &asked(&["KEKW", "Pog", "Wrong", "Evil", "Odd", "Left"]));
    assert_eq!(got.len(), 5, "a name the route did not mention is left out, to be asked again");
    assert_eq!(got[0].1, Some(Variant { name: "KEKW".into(), url: url.into(), zero_width: true }));
    assert!(got[1..].iter().all(|(_, v)| v.is_none()));
    assert!(parse(&json!({ "variants": 3 }), &asked(&["KEKW"])).is_empty());
    assert!(parse(&Value::Null, &asked(&["KEKW"])).is_empty());
  }

  #[test]
  fn an_empty_whole_answer_is_plain_for_every_name_and_never_asked_again() {
    let mut s = Variants::default();
    let got = parse(&json!({ "variants": {} }), &asked(&["KEKW", "Pog"]));
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|(_, v)| v.is_none()));
    assert!(!s.learn(X, got), "nothing to offer, no error");
    assert!(s.due(X, ["KEKW", "Pog"], 10_000_000).is_empty(), "known as none: no retry");
    assert!(
      parse(&json!({ "variants": {}, "partial": true }), &asked(&["KEKW"])).is_empty(),
      "a partial one asks again"
    );
  }

  #[test]
  fn names_are_asked_once_in_hundreds_and_never_with_a_bad_character() {
    let mut s = Variants::default();
    let names: Vec<String> = (0..250).map(|i| format!("n{i}")).collect();
    let all: Vec<&str> = names.iter().map(String::as_str).chain(["bad name", "n1", "a,b"]).collect();
    let b = s.due(X, all.iter().copied(), 0);
    assert_eq!(b.iter().map(Vec::len).collect::<Vec<_>>(), [100, 100, 50]);
    assert!(s.due(X, ["n1", "n2"], 1000).is_empty(), "a minute's wait before the same name is asked again");
    assert_eq!(s.due(X, ["n1"], 61_000).len(), 1);
  }

  #[test]
  fn a_learned_name_is_never_asked_again_and_a_none_still_counts_as_known() {
    let mut s = Variants::default();
    let url: Box<str> = "https://cdn.7tv.app/emote/01ABC/1x.webp".into();
    assert!(!s.any(X));
    assert!(!s.learn(X, vec![("Pog".into(), None)]), "a name with none teaches nothing to offer");
    assert!(!s.any(X));
    assert!(s.learn(X, vec![("KEKW".into(), Some(Variant { name: "KEKW".into(), url, zero_width: false }))]));
    assert!(s.any(X) && !s.any(Season::Halloween));
    assert!(s.due(X, ["KEKW", "Pog"], 10_000_000).is_empty());
    assert_eq!(s.all(X).count(), 1);
  }

  #[test]
  fn a_room_is_warmed_once_per_season() {
    let mut s = Variants::default();
    assert!(s.warm(X, "twitch:a") && !s.warm(X, "twitch:a") && s.warm(Season::Halloween, "twitch:a"));
  }
}
