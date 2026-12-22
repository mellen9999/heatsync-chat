// the account records the 18+ yes: POST /api/user/age-verify, the site's own step (users.age_verified_at). a refusal
// says why in the server's words (no birth year on file, under 18); no answer says so
use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use serde_json::Value;

// the server's words are shown whole up to this many characters
const MAX_WHY: usize = 200;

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
