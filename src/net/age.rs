// the account records the 18+ yes: POST /api/user/age-verify, the site's own step (users.age_verified_at). a refusal
// says why in the server's words (no birth year on file, under 18); no answer says so
use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use serde_json::Value;

// the server's words are shown whole up to this many characters
const MAX_WHY: usize = 200;

// the account cannot be verified, as the site reads its settings (`age_blocked && !age_verified`: under 18 or no usable
// birth year, and not already verified). None = the server said nothing usable: unknown
pub fn blocked(v: &Value) -> Option<bool> {
  if v.get("age_verified").and_then(Value::as_bool) == Some(true) {
    return Some(false);
  }
  v.get("age_blocked").and_then(Value::as_bool)
}

// what the settings read says about age (`ok` = it answered 200): a blocked account first (it wins over this
// device's yes), then a verified one. a failed read or a missing field is told as unknown
pub fn told(ok: bool, v: &Value, out: &Out) {
  out.send(match blocked(v).filter(|_| ok) {
    Some(b) => NetEvent::AgeBlocked(b),
    None => NetEvent::AgeUnknown,
  });
  if ok && v.get("age_verified").and_then(Value::as_bool) == Some(true) {
    out.send(NetEvent::AgeKnown);
  }
}

pub async fn verify(http: &reqwest::Client, token: Option<&str>, out: &Out) {
  let Some(t) = token else {
    out.send(NetEvent::AgeVerified(Err(crate::i18n::t("app.feed.login_first").into())));
    return;
  };
  let req = http
    .post(format!("{ORIGIN}/api/user/age-verify"))
    .bearer_auth(t)
    .header("content-type", "application/json")
    .timeout(std::time::Duration::from_secs(15))
    .body("{}");
  let (status, v) = call(req).await;
  let res = if status == 200 && v.get("success").and_then(Value::as_bool) == Some(true) {
    Ok(())
  } else {
    let said = v.get("error").and_then(Value::as_str).map(|e| crate::util::blank(e).take(MAX_WHY).collect::<String>());
    Err(match said.filter(|e| !e.trim().is_empty()) {
      Some(e) => e.trim().into(),
      None => crate::i18n::t("net2.http.no_answer").into(),
    })
  };
  out.send(NetEvent::AgeVerified(res));
}

#[cfg(test)]
mod tests {
  use super::blocked;
  use serde_json::json;

  // the site's own rule (settings safety: `age_blocked && !age_verified`): under 18 or no usable birth year, and not
  // already verified; a word the server did not say is no word
  #[test]
  fn the_account_is_blocked_as_the_site_reads_it() {
    assert_eq!(blocked(&json!({"age_blocked": true, "age_verified": false})), Some(true));
    assert_eq!(blocked(&json!({"age_blocked": true})), Some(true));
    assert_eq!(blocked(&json!({"age_blocked": true, "age_verified": true})), Some(false));
    assert_eq!(blocked(&json!({"age_blocked": false, "age_verified": false})), Some(false));
    assert_eq!(blocked(&json!({"age_verified": true})), Some(false), "verified is never blocked, the field or not");
    assert_eq!(blocked(&json!({"age_verified": false})), None, "an older server says nothing: unknown");
    assert_eq!(blocked(&json!({"age_blocked": "yes"})), None);
    assert_eq!(blocked(&json!(null)), None);
  }
}
