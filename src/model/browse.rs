// the lists the site keeps that anyone may read, drawn as rows on one screen (app/browse.rs): the people with the most
// heat, the hottest streams, the live categories and the searches. pure: no ui, no net. every row came from a
// server and every word of it is a stranger's, so a name or a line is cleaned and cut here and the count is capped
use serde_json::Value;

use super::ident;
use super::message::Platform;
use super::saved;
use crate::util::time::parse_iso;

// the most rows one list keeps
pub const MAX_ROWS: usize = 100;
const NAME: usize = 40;

// what enter does on a row
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
  // nothing to open
  None,
  // a person's card: where they were seen (platform, room: may be empty) and their login
  Who(Platform, Box<str>, Box<str>),
  // a live channel, opened as a tab: where it is and its key (a twitch or kick name, a youtube channel id)
  Room(Platform, Box<str>),
  // a category: its slug and its name (the streams live in it are asked for next)
  Cat(Box<str>, Box<str>),
  // a feed post: its id (its thread opens)
  Post(Box<str>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
  pub a: String,
  pub b: String,
  pub act: Act,
}

// one line of a stranger's words: control characters blank, runs of space one, cut to `max` characters
pub fn one_line(s: &str, max: usize) -> String {
  let s: String = crate::util::blank(s).take(max * 4).collect();
  s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
  v.get(k).and_then(Value::as_str).unwrap_or("")
}

// a login as the platforms keep it: short, no spaces or controls (the card asks the site, which checks it again)
fn login(s: &str) -> Option<Box<str>> {
  let s = s.trim();
  ((1..=40).contains(&s.chars().count()) && !s.chars().any(|c| c.is_control() || c.is_whitespace() || c == '/'))
    .then(|| s.to_ascii_lowercase().into())
}

// `GET /api/profiles/trending`: the people with the most heat, hottest first. None = no list in the answer. a
// person with no name is left out
pub fn trending(v: &Value) -> Option<Vec<Row>> {
  let list = v.get("profiles")?.as_array()?;
  let mut rows = Vec::new();
  for p in list {
    if rows.len() >= MAX_ROWS {
      break;
    }
    let name = ["displayName", "username"].into_iter().map(|k| one_line(text(p, k), NAME)).find(|n| !n.is_empty());
    let Some(name) = name else { continue };
    let heat = p
      .pointer("/stats/total_heat")
      .and_then(|h| h.as_u64().or_else(|| h.as_f64().map(|f| f.max(0.0) as u64)))
      .unwrap_or(0);
    let mut b = match heat {
      0 => String::new(),
      1..=9 => heat.to_string(),
      _ => format!("{heat}°"),
    };
    for (k, w) in [("twitch_is_live", "twitch"), ("kick_is_live", "kick")] {
      if p.get(k).and_then(Value::as_bool) == Some(true) {
        b.push_str(&format!("  ●{w}"));
      }
    }
    let act = [(Platform::Twitch, "twitch_username"), (Platform::Kick, "kick_username")]
      .into_iter()
      .find_map(|(pl, k)| login(text(p, k)).map(|l| Act::Who(pl, "".into(), l)))
      .unwrap_or(Act::None);
    rows.push(Row { a: format!("{:>2} {name}", rows.len() + 1), b: b.trim_start().to_owned(), act });
  }
  Some(rows)
}

// `GET /api/live/top`: the hottest streams live now across twitch, kick and youtube, hottest first. None = no list
// in the answer. a stream whose platform is none of ours is left out; one with no name to open is listed and opens nothing
pub fn top(v: &Value) -> Option<Vec<Row>> {
  let list = v.get("streams")?.as_array()?;
  let mut rows = Vec::new();
  for s in list {
    if rows.len() >= MAX_ROWS {
      break;
    }
    let platform = match text(s, "platform") {
      "twitch" => Platform::Twitch,
      "kick" => Platform::Kick,
      "youtube" => Platform::Youtube,
      _ => continue,
    };
    let name = ["displayName", "username"].into_iter().map(|k| one_line(text(s, k), NAME)).find(|n| !n.is_empty());
    let Some(name) = name else { continue };
    let key = match platform {
      Platform::Youtube => Some(text(s, "channelId")).filter(|c| ident::yt_channel_id(c)).map(Box::<str>::from),
      _ => login(text(s, "username")),
    };
    let viewers = s.get("viewerCount").and_then(Value::as_u64).unwrap_or(0);
    let heat = s.get("heat").and_then(Value::as_u64).unwrap_or(0);
    let mut about: Vec<String> =
      [platform.name().to_owned(), one_line(text(s, "category"), NAME), one_line(text(s, "title"), 80)]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    if heat >= 10 {
      about.insert(0, format!("{heat}°"));
    }
    rows.push(Row {
      a: format!("{viewers:>7} {name}"),
      b: about.join(" · "),
      act: key.map_or(Act::None, |k| Act::Room(platform, k)),
    });
  }
  Some(rows)
}

// what a person typed to search for: one line, at most 200 characters; None when there is nothing in it
pub fn query(words: &str) -> Option<String> {
  Some(one_line(words, 200)).filter(|q| !q.is_empty())
}

// `GET /api/archive/search`: chat lines from every room the site archives, newest first. None = no list in the
// answer. a line with no words, or from a platform that is none of ours, is left out
pub fn archive(v: &Value, now: i64) -> Option<Vec<Row>> {
  let list = v.get("results")?.as_array()?;
  let mut rows = Vec::new();
  for r in list {
    if rows.len() >= MAX_ROWS {
      break;
    }
    let platform = match text(r, "platform") {
      "twitch" => Platform::Twitch,
      "kick" => Platform::Kick,
      "youtube" => Platform::Youtube,
      _ => continue,
    };
    let words = one_line(text(r, "message"), 140);
    let name = ["display_name", "username"].into_iter().map(|k| one_line(text(r, k), NAME)).find(|n| !n.is_empty());
    let (Some(name), false) = (name, words.is_empty()) else { continue };
    let channel = one_line(text(r, "channel"), NAME);
    let when = saved::age(parse_iso(text(r, "timestamp")).unwrap_or(0), now);
    rows.push(Row {
      a: format!("{when:>3} {channel} {name}"),
      b: words,
      act: login(text(r, "username")).map_or(Act::None, |l| Act::Who(platform, login(&channel).unwrap_or_default(), l)),
    });
  }
  Some(rows)
}

// `GET /api/search`: feed posts that say the words, best first. None = no list in the answer. a post with no good id
// or no words is left out
pub fn posts(v: &Value, now: i64) -> Option<Vec<Row>> {
  let list = v.get("results")?.as_array()?;
  let mut rows = Vec::new();
  for p in list {
    if rows.len() >= MAX_ROWS {
      break;
    }
    let id = text(p, "base36_id");
    let words = one_line(text(p, "content"), 140);
    let name = ["display_name", "username"].into_iter().map(|k| one_line(text(p, k), NAME)).find(|n| !n.is_empty());
    let id_ok = (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric());
    let (Some(name), true, false) = (name, id_ok, words.is_empty()) else { continue };
    let when = saved::age(parse_iso(text(p, "created_at")).unwrap_or(0), now);
    rows.push(Row { a: format!("{when:>3} {name}"), b: words, act: Act::Post(id.into()) });
  }
  Some(rows)
}

// a category slug as the site keeps it: lowercase letters, digits and dashes
fn slug(s: &str) -> Option<Box<str>> {
  ((1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
    .then(|| s.into())
}

// `GET /api/live/categories`: what is live by category, the most watched first. None = no list in the answer. a
// category with no usable slug is listed and opens nothing
pub fn cats(v: &Value) -> Option<Vec<Row>> {
  let list = v.get("categories")?.as_array()?;
  let mut rows = Vec::new();
  for c in list {
    if rows.len() >= MAX_ROWS {
      break;
    }
    let name = one_line(text(c, "name"), NAME);
    if name.is_empty() {
      continue;
    }
    let n = |k: &str| c.get(k).and_then(Value::as_u64).unwrap_or(0).to_string();
    rows.push(Row {
      b: crate::i18n::f("app.browse.cat_row", &[("viewers", &n("viewers")), ("streams", &n("streams"))]),
      act: slug(text(c, "slug")).map_or(Act::None, |s| Act::Cat(s, name.as_str().into())),
      a: name,
    });
  }
  Some(rows)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn trending_is_the_servers_order_with_heat_and_where_they_are_live() {
    let v = json!({"profiles": [
      {"displayName": "Amy", "username": "amy", "twitch_username": "Amy", "stats": {"total_heat": 1200},
       "twitch_is_live": true, "kick_is_live": true},
      {"displayName": null, "username": "bob", "kick_username": "bob_k", "stats": {"total_heat": 7}, "kick_is_live": true},
      {"displayName": "Cat", "stats": {"total_heat": 0}, "twitch_is_live": false},
      {"stats": {"total_heat": 5}},
      {"displayName": "Dan", "stats": {}},
    ]});
    let r = trending(&v).unwrap();
    let lines: Vec<String> = r.iter().map(|r| format!("{}|{}", r.a, r.b)).collect();
    assert_eq!(lines, [" 1 Amy|1200°  ●twitch  ●kick", " 2 bob|7  ●kick", " 3 Cat|", " 4 Dan|"]);
    assert_eq!(r[0].act, Act::Who(Platform::Twitch, "".into(), "amy".into()));
    assert_eq!(r[1].act, Act::Who(Platform::Kick, "".into(), "bob_k".into()));
    assert_eq!(r[2].act, Act::None, "no platform name: nothing to open");
  }

  #[test]
  fn a_stranger_is_cleaned_and_cut_and_the_list_is_capped() {
    let v = json!({"profiles": [
      {"displayName": " a\u{1b}[31m  b\nc ", "stats": {"total_heat": 3}},
      {"displayName": "x".repeat(200), "twitch_username": "a/b", "stats": {"total_heat": 3.9}},
    ]});
    let r = trending(&v).unwrap();
    assert_eq!(r[0].a, " 1 a [31m b c");
    assert_eq!(r[1].a.chars().count(), 3 + NAME);
    assert_eq!(r[1].b, "3", "a fraction is a whole number");
    assert_eq!(r[1].act, Act::None, "a name with a slash is not a login");
    let many: Vec<Value> = (0..MAX_ROWS + 20).map(|i| json!({"username": format!("u{i}")})).collect();
    assert_eq!(trending(&json!({ "profiles": many })).unwrap().len(), MAX_ROWS);
  }

  #[test]
  fn the_hottest_streams_list_who_watches_and_what_is_on_and_open_as_rooms() {
    let v = json!({"streams": [
      {"platform": "youtube", "username": "ucabc", "displayName": "Big Yt", "title": "a\u{1b}live  show", "category": "",
       "viewerCount": 75730, "channelId": "UCexample000000000000001", "heat": 439},
      {"platform": "twitch", "username": "St_demo", "displayName": "St_demo", "title": "hi", "category": "Just Chatting",
       "viewerCount": 7780, "heat": 5},
      {"platform": "kick", "username": "k/x", "displayName": "Kx", "viewerCount": 3},
      {"platform": "myspace", "username": "x", "viewerCount": 9},
      {"platform": "twitch", "viewerCount": 9},
    ]});
    let r = top(&v).unwrap();
    let lines: Vec<String> = r.iter().map(|r| format!("{}|{}", r.a, r.b)).collect();
    assert_eq!(
      lines,
      ["  75730 Big Yt|439° · youtube · a live show", "   7780 St_demo|twitch · Just Chatting · hi", "      3 Kx|kick"]
    );
    assert_eq!(r[0].act, Act::Room(Platform::Youtube, "UCexample000000000000001".into()));
    assert_eq!(r[1].act, Act::Room(Platform::Twitch, "st_demo".into()));
    assert_eq!(r[2].act, Act::None, "a name with a slash opens nothing");
  }

  #[test]
  fn categories_list_who_watches_and_open_into_their_streams() {
    let v = json!({"categories": [
      {"name": "Just Chatting", "slug": "just-chatting", "viewers": 265555, "streams": 223, "heat": 15837},
      {"name": " Slots\n& Casino ", "slug": "slots-casino", "viewers": 9, "streams": 1},
      {"name": "Bad", "slug": "../x", "viewers": 1, "streams": 1},
      {"name": "", "slug": "none"},
    ]});
    let r = cats(&v).unwrap();
    let lines: Vec<String> = r.iter().map(|r| format!("{}|{}", r.a, r.b)).collect();
    assert_eq!(
      lines,
      ["Just Chatting|265555 watching · 223 live", "Slots & Casino|9 watching · 1 live", "Bad|1 watching · 1 live"]
    );
    assert_eq!(r[0].act, Act::Cat("just-chatting".into(), "Just Chatting".into()));
    assert_eq!(r[2].act, Act::None, "a slug that is no slug opens nothing");
    for bad in [json!(null), json!({"categories": "x"}), json!({"streams": []})] {
      assert!(cats(&bad).is_none(), "{bad}");
    }
  }

  const NOW: i64 = 1_800_000_000_000;

  #[test]
  fn the_archive_lists_each_line_with_how_long_ago_and_where_and_opens_the_speaker() {
    let at = |ago: i64| crate::util::time::utc_iso(NOW - ago);
    let v = json!({"results": [
      {"platform": "twitch", "channel": "sy_one", "username": "x_example", "display_name": "x_eXample",
       "message": "HELLO  FROM\u{1b} THE OTHER SIDE", "timestamp": at(3 * 3_600_000)},
      {"platform": "kick", "channel": "a", "username": "b/c", "display_name": "Odd", "message": "hi", "timestamp": at(30_000)},
      {"platform": "twitch", "channel": "x", "username": "u", "display_name": "U", "message": "  ", "timestamp": at(0)},
      {"platform": "myspace", "channel": "x", "username": "u", "message": "hi"},
    ]});
    let r = archive(&v, NOW).unwrap();
    let lines: Vec<String> = r.iter().map(|r| format!("{}|{}", r.a, r.b)).collect();
    assert_eq!(lines, [" 3h sy_one x_eXample|HELLO FROM THE OTHER SIDE", "    a Odd|hi"]);
    assert_eq!(r[0].act, Act::Who(Platform::Twitch, "sy_one".into(), "x_example".into()));
    assert_eq!(r[1].act, Act::None);
    for bad in [json!(null), json!({"results": 1}), json!({"error": "x"})] {
      assert!(archive(&bad, NOW).is_none() && posts(&bad, NOW).is_none(), "{bad}");
    }
  }

  #[test]
  fn posts_list_who_said_what_and_open_their_thread() {
    let v = json!({"results": [
      {"base36_id": "00007c", "display_name": "wo_one", "username": "wo_one", "content": "posting\nfrom the app.",
       "created_at": crate::util::time::utc_iso(NOW - 2 * 86_400_000)},
      {"base36_id": "../x", "display_name": "bad", "content": "no"},
      {"base36_id": "00007d", "display_name": "", "username": "", "content": "no name"},
      {"base36_id": "00007e", "display_name": "Anonymous", "content": ""},
    ]});
    let r = posts(&v, NOW).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].a.as_str(), r[0].b.as_str()), (" 2d wo_one", "posting from the app."));
    assert_eq!(r[0].act, Act::Post("00007c".into()));
  }

  #[test]
  fn a_search_is_one_line_of_at_most_two_hundred_characters() {
    assert_eq!(query("  two\n words \u{1b}"), Some("two words".into()));
    assert_eq!(query(" \n "), None);
    assert_eq!(query(&"x".repeat(500)).unwrap().chars().count(), 200);
  }

  #[test]
  fn a_hostile_stream_list_is_bounded_and_no_list_is_no_answer() {
    let many: Vec<Value> =
      (0..MAX_ROWS + 5).map(|i| json!({"platform": "twitch", "username": format!("u{i}")})).collect();
    assert_eq!(top(&json!({ "streams": many })).unwrap().len(), MAX_ROWS);
    for bad in [json!(null), json!({"streams": 3}), json!({"error": "x"})] {
      assert!(top(&bad).is_none(), "{bad}");
    }
    let odd =
      json!({"streams": [null, 3, "x", {"platform": 5}, {"platform": "twitch", "username": "a", "viewerCount": -1}]});
    assert_eq!(top(&odd).unwrap().len(), 1);
  }

  #[test]
  fn an_answer_with_no_list_is_no_answer_and_an_empty_list_is_empty() {
    for bad in [json!(null), json!({"error": "x"}), json!({"profiles": "no"}), json!([])] {
      assert!(trending(&bad).is_none(), "{bad}");
    }
    assert_eq!(trending(&json!({"profiles": []})), Some(Vec::new()));
  }
}
