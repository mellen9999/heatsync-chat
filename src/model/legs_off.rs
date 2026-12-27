// `legsOff` in a synced tab: the chats (twitch, kick, youtube) a person took out of the tab on purpose. nothing
// automatic puts one back (a streamer's other chats filled in, any heal); naming it again in the edit does.
// the key rides the account's list to every app, so a chat taken out on one stays out on all:
// - an app that knows the key writes it on every entry, `[]` when none (an entry without it reads as "did not
//   look", and the server keeps its stored copy's)
// - what it holds is kept as it came: a word this app does not know rides along behind the three it does
use serde_json::{Map, Value};

type Raw = Map<String, Value>;

const KEY: &str = "legsOff";
const LEGS: [&str; 3] = ["twitch", "kick", "youtube"];

// the entry's cleared chats: the three platform words in twitch, kick, youtube order, then any other word it holds
pub fn of(raw: &Raw) -> Vec<String> {
  let held: Vec<&str> =
    raw.get(KEY).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
  let mut out: Vec<String> = LEGS.iter().filter(|l| held.contains(l)).map(|l| (*l).to_owned()).collect();
  for w in held {
    if !LEGS.contains(&w) && !out.iter().any(|o| o == w) {
      out.push(w.to_owned());
    }
  }
  out
}

pub fn put(raw: &mut Raw, off: Vec<String>) {
  raw.insert(KEY.into(), Value::Array(off.into_iter().map(Value::String).collect()));
}

// the entry as a writer sends it: the key always there, an array, in order (a malformed value reads as none)
pub fn normalize(raw: &mut Raw) {
  let off = of(raw);
  put(raw, off);
}

// the list an entry holds after an edit: `gone` (chats it had and the edit took out) are added unless `quiet`
// (a chat dropped by a check, not by a person), `back` (chats the edit has) are taken out
pub fn edited(raw: &Raw, gone: &[&str], back: &[&str], quiet: &[&str]) -> Vec<String> {
  let mut off = of(raw);
  off.retain(|l| !back.contains(&l.as_str()));
  for g in gone.iter().filter(|g| !quiet.contains(g)) {
    if !off.iter().any(|o| o == g) {
      off.push((*g).to_owned());
    }
  }
  let mut out: Vec<String> = LEGS.iter().filter(|l| off.iter().any(|o| o == *l)).map(|l| (*l).to_owned()).collect();
  out.extend(off.into_iter().filter(|o| !LEGS.contains(&o.as_str())));
  out
}
