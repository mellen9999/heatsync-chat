// the twitch channels you follow, for /import (the ext's "import follows", channel-mgmt.js
// renderFollowImportPicker). pure: no ui, no net. every row came from a server, so counts, logins and names
// are bounded and checked here
use serde_json::Value;

use super::ident;

// the most follows kept (the server walks up to 2000; a few hundred is a list a person can pick from)
pub const MAX_FOLLOWS: usize = 500;
// the live check takes this many names a call (the server drops the rest)
pub const BATCH: usize = 20;
const MAX_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follow {
  // lowercase, a valid twitch room
  pub login: Box<str>,
  // their own spelling, only when it says more than the login does
  pub name: Box<str>,
  pub live: bool,
  // twitch's own number for them, when the source says it ("" when it does not): what tells a heatsync account that
  // is this person from one that only shares the handle
  pub id: Box<str>,
}

impl Follow {
  // `login`, or `login (Name)` when the name is more than the login in other letters
  pub fn label(&self) -> String {
    if self.name.is_empty() { self.login.to_string() } else { format!("{} ({})", self.login, self.name) }
  }
}

fn name(raw: &str, login: &str) -> Box<str> {
  let n: String = crate::util::blank(raw).take(MAX_NAME).collect();
  let n = n.trim();
  if n.is_empty() || n.eq_ignore_ascii_case(login) { "".into() } else { n.into() }
}

// the server's follow list: None = no list in the body (that is no answer, not "follows nobody").
// rows are checked, de-duplicated and capped; the flag says the list was cut (by the server or by us)
pub fn parse(v: &Value) -> Option<(Vec<Follow>, bool)> {
  let list = v.get("channels")?.as_array()?;
  let mut cut = v.get("truncated").and_then(Value::as_bool) == Some(true);
  let mut rows: Vec<Follow> = Vec::new();
  for c in list {
    let Some(login) = c.get("login").and_then(Value::as_str).map(str::to_ascii_lowercase) else { continue };
    if !ident::twitch_login(&login) || rows.iter().any(|r| *r.login == *login) {
      continue;
    }
    if rows.len() >= MAX_FOLLOWS {
      cut = true;
      break;
    }
    let nm = name(c.get("displayName").and_then(Value::as_str).unwrap_or(""), &login);
    rows.push(Follow { login: login.into(), name: nm, live: false, id: "".into() });
  }
  Some((rows, cut))
}

// twitch's numbers are digits
fn twitch_id(s: &str) -> bool {
  (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

// who of `people` (twitch id, login) has a heatsync account, by the public id answer (`ids`: login -> {uid,
// paintUid}). the answer must name the SAME twitch id: a heatsync handle that equals somebody else's twitch login
// is another person, and a paint id means a kick or youtube account that only shares the name
pub fn on_heatsync(people: &[(Box<str>, Box<str>)], ids: &Value) -> Vec<(Box<str>, Box<str>)> {
  people
    .iter()
    .filter(|(id, login)| {
      ids
        .get(&**login)
        .is_some_and(|h| h.get("uid").and_then(Value::as_str) == Some(&**id) && h.get("paintUid").is_none())
    })
    .cloned()
    .collect()
}

// the logins a live-status answer says are live (checked, lowercase)
pub fn live_in(v: &Value) -> Vec<Box<str>> {
  let Some(a) = v.get("live").and_then(Value::as_array) else { return Vec::new() };
  a.iter()
    .filter_map(Value::as_str)
    .map(str::to_ascii_lowercase)
    .filter(|l| ident::twitch_login(l))
    .take(BATCH)
    .map(Into::into)
    .collect()
}

// one page of helix Get Followed Channels, for a sign-in that reads follows at twitch itself: the rows (checked,
// lowercase, in twitch's order) and the cursor of the next page. None = no list in the body (no answer)
pub fn parse_helix_page(v: &Value) -> Option<(Vec<Follow>, Option<String>)> {
  let list = v.get("data")?.as_array()?;
  let mut rows = Vec::new();
  for c in list {
    let Some(login) = c.get("broadcaster_login").and_then(Value::as_str).map(str::to_ascii_lowercase) else { continue };
    if !ident::twitch_login(&login) {
      continue;
    }
    let nm = name(c.get("broadcaster_name").and_then(Value::as_str).unwrap_or(""), &login);
    let id = c.get("broadcaster_id").and_then(Value::as_str).filter(|i| twitch_id(i)).unwrap_or("");
    rows.push(Follow { login: login.into(), name: nm, live: false, id: id.into() });
  }
  Some((rows, cursor(v)))
}

// the logins one page of helix Get Followed Streams says are live now (checked, lowercase), and the next cursor
pub fn live_helix(v: &Value) -> (Vec<Box<str>>, Option<String>) {
  let live = v
    .get("data")
    .and_then(Value::as_array)
    .map(|a| {
      a.iter()
        .filter_map(|s| s.get("user_login").and_then(Value::as_str))
        .map(str::to_ascii_lowercase)
        .filter(|l| ident::twitch_login(l))
        .map(Into::into)
        .collect()
    })
    .unwrap_or_default();
  (live, cursor(v))
}

pub(crate) fn cursor(v: &Value) -> Option<String> {
  let c = v.get("pagination")?.get("cursor")?.as_str()?;
  // a cursor goes back into a url: only what twitch's own look like (base64url-ish), never anything else
  (!c.is_empty() && c.len() <= 512 && c.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=.".contains(&b)))
    .then(|| c.to_owned())
}

// whether twitch's validate scopes include the follows read
pub fn may_read_follows(scopes: &[String]) -> bool {
  scopes.iter().any(|s| s == "user:read:follows")
}

// live ones first, then a to z
pub fn sort(rows: &mut [Follow]) {
  rows.sort_by(|a, b| b.live.cmp(&a.live).then_with(|| a.login.cmp(&b.login)));
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn helix_pages_are_checked_and_the_cursor_is_only_twitchs_own_shape() {
    let page = json!({
      "data": [
        {"broadcaster_id": "11", "broadcaster_login": "Alpha", "broadcaster_name": "Alpha"},
        {"broadcaster_login": "beta", "broadcaster_name": "Beta Prime"},
        {"broadcaster_login": "not a login"},
        {"nothing": 1}
      ],
      "pagination": {"cursor": "eyJiIjpudWxsfQ"}
    });
    let (rows, next) = parse_helix_page(&page).unwrap();
    assert_eq!(rows.iter().map(|r| &*r.login).collect::<Vec<_>>(), ["alpha", "beta"]);
    assert_eq!(&*rows[1].name, "Beta Prime");
    assert_eq!((&*rows[0].id, &*rows[1].id), ("11", ""), "twitch's number is kept when it says one");
    assert_eq!(next.as_deref(), Some("eyJiIjpudWxsfQ"));
    assert_eq!(parse_helix_page(&json!({"data": "x"})), None);
    assert_eq!(
      parse_helix_page(&json!({"data": [], "pagination": {}})).unwrap().1,
      None,
      "the last page has no cursor"
    );
    for bad in ["a&user_id=1", "a b", "../x"] {
      assert_eq!(parse_helix_page(&json!({"data": [], "pagination": {"cursor": bad}})).unwrap().1, None, "{bad}");
    }
    let (live, _) = live_helix(&json!({"data": [{"user_login": "Beta"}, {"user_login": "no no"}]}));
    assert_eq!(live.iter().map(|l| &**l).collect::<Vec<_>>(), ["beta"]);
    assert!(may_read_follows(&["chat:read".into(), "user:read:follows".into()]));
    assert!(!may_read_follows(&["chat:read".into(), "user:read:emotes".into()]));
  }

  // a heatsync account is the same person only when it names the same twitch id: a handle that equals somebody
  // else's login, or a kick / youtube account that shares the name, is not them
  #[test]
  fn a_follow_is_a_heatsync_person_only_by_the_same_twitch_id() {
    let p = |id: &str, login: &str| (Box::<str>::from(id), Box::<str>::from(login));
    let people = [p("11", "alpha"), p("12", "beta"), p("13", "gamma"), p("14", "delta")];
    let ids = json!({"ids": {
      "alpha": {"uid": "11"},
      "beta": {"uid": "99"},
      "gamma": {"uid": "13", "paintUid": "kick_13"},
    }});
    assert_eq!(on_heatsync(&people, &ids["ids"]), [p("11", "alpha")]);
    assert!(on_heatsync(&people, &Value::Null).is_empty(), "no answer names nobody");
  }

  #[test]
  fn rows_are_checked_deduped_and_named_only_when_the_name_says_more() {
    let v = json!({"channels": [
      {"login": "Big", "displayName": "Big"},
      {"login": "small", "displayName": "SmAll\u{7}\nx"},
      {"login": "big", "displayName": "dupe"},
      {"login": "bad name", "displayName": "x"},
      {"login": "", "displayName": "x"},
      {"login": 5},
      {"login": "plain"},
    ], "truncated": false});
    let (rows, cut) = parse(&v).unwrap();
    assert!(!cut);
    let got: Vec<_> = rows.iter().map(|r| (r.login.to_string(), r.label())).collect();
    assert_eq!(
      got,
      [("big".into(), "big".into()), ("small".into(), "small (SmAll  x)".into()), ("plain".into(), "plain".into())]
    );
  }

  #[test]
  fn no_list_is_no_answer_and_a_long_one_is_cut() {
    assert!(parse(&json!({})).is_none());
    assert!(parse(&json!({"channels": "x"})).is_none());
    assert_eq!(parse(&json!({"channels": []})).unwrap().0.len(), 0, "following nobody is an answer");
    let many: Vec<_> = (0..MAX_FOLLOWS + 50).map(|i| json!({"login": format!("u{i}")})).collect();
    let (rows, cut) = parse(&json!({"channels": many})).unwrap();
    assert_eq!((rows.len(), cut), (MAX_FOLLOWS, true));
    assert!(parse(&json!({"channels": [], "truncated": true})).unwrap().1, "the server's own cut counts");
    let long = "x".repeat(500);
    let (rows, _) = parse(&json!({"channels": [{"login": "a", "displayName": long}]})).unwrap();
    assert_eq!(rows[0].name.chars().count(), MAX_NAME);
  }

  #[test]
  fn live_names_are_checked_and_live_sorts_first_then_alphabetical() {
    assert_eq!(live_in(&json!({"live": ["B", "bad name", 3, "a"]})), ["b".into(), "a".into()] as [Box<str>; 2]);
    assert!(live_in(&json!({"live": "x"})).is_empty() && live_in(&json!({})).is_empty());
    let f = |l: &str, live| Follow { login: l.into(), name: "".into(), live, id: "".into() };
    let mut rows = vec![f("zed", false), f("amy", false), f("mia", true), f("bob", true)];
    sort(&mut rows);
    let order: Vec<_> = rows.iter().map(|r| &*r.login).collect();
    assert_eq!(order, ["bob", "mia", "amy", "zed"]);
  }
}
