// a tab's kick leg nobody typed, one rule for every app (shared/kick-leg.ts, vendored as kick-leg.vectors.json). the
// kick leg of a twitch tab used to be filled in with the same name whenever a kick channel of that name existed, and
// kick lets anyone hold a name: a streamer's tab grew a leg onto an empty room. a leg is GUESSED when it carries the
// twitch name and was not typed (`kickExplicit` absent); a guessed leg stays only if that kick channel is a streamer
// (/api/live/info `streamer`). a typed leg, or one whose name differs (a linked account), is never judged

use serde_json::Value;

// /api/live/info's `streamer` for a kick channel: true, false, or None when kick did not say (a maybe, never a no)
pub fn streamer(v: &Value) -> Option<bool> {
  v.get("streamer").and_then(Value::as_bool)
}

// a tab entry as far as this rule reads it
pub struct Entry<'a> {
  pub twitch: &'a str,
  pub kick: &'a str,
  pub explicit: bool,
}

// the kick leg is there, is the twitch name, and nobody asked for it
pub fn guessed(e: &Entry) -> bool {
  !e.kick.is_empty() && !e.explicit && e.kick.eq_ignore_ascii_case(e.twitch)
}

// what a guessed leg does given the channel's answer (`streamer`: None when kick did not say). adopt = the leg is
// only proposed: taken on a yes alone, never on a maybe. present = already saved: dropped on a conclusive no alone,
// never on a maybe. anything that is not a guessed leg is kept. true = keep
pub fn keep(e: &Entry, streamer: Option<bool>, adopt: bool) -> bool {
  if !adopt && !guessed(e) {
    return true;
  }
  if adopt { streamer == Some(true) } else { streamer != Some(false) }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn only_a_stated_answer_is_one() {
    assert_eq!(streamer(&json!({"streamer": true})), Some(true));
    assert_eq!(streamer(&json!({"streamer": false})), Some(false));
    assert_eq!(streamer(&json!({"isLive": false})), None);
    assert_eq!(streamer(&json!({"streamer": "no"})), None);
  }

  const FILE: &str = include_str!("kick-leg.vectors.json");

  #[test]
  fn every_kick_leg_vector_judges_the_same() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for c in cases {
      for k in c.as_object().unwrap().keys() {
        assert!(
          ["name", "entry", "streamer", "adopt", "want"].contains(&k.as_str()),
          "{}: unknown field {k}",
          c["name"]
        );
      }
      let s = |k: &str| c["entry"].get(k).and_then(Value::as_str).unwrap_or("");
      let e =
        Entry { twitch: s("twitch"), kick: s("kick"), explicit: c["entry"]["kickExplicit"].as_bool().unwrap_or(false) };
      let got =
        keep(&e, c.get("streamer").and_then(Value::as_bool), c.get("adopt").and_then(Value::as_bool).unwrap_or(false));
      assert_eq!(if got { "keep" } else { "drop" }, c["want"].as_str().unwrap(), "{}", c["name"]);
    }
  }

  #[test]
  fn the_vendored_kick_leg_vectors_are_the_ones_synced() {
    let sum = ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes());
    let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, include_str!("kick-leg.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
  }
}
