// sending to a live youtube chat. heatsync brokers the official data api (POST /api/youtube/chat/send):
// the line comes back through the heatsync relay like everyone else's, so there is no local echo
use crate::i18n::{f, t};
use serde_json::{Value, json};

use super::ORIGIN;
use super::http::{self, Refused};

// the reply to one youtube send
const MAX_REPLY: usize = 64 << 10;

// youtube's own cap on a chat message
pub const MAX: usize = crate::model::message::Platform::Youtube.max_chars();

// the plain line shown when the user has to allow posting first

// the request body: a handle key as the tabs hold it (`@name`), and the text as typed
// the line's send id rides along, as on kick: heatsync files the youtube leg under the same send as the
// others, so every device folds the feeds' copies into one row
pub fn body(chan: &str, text: &str, send: Option<&str>) -> Value {
  let mut b = json!({ "channel": chan, "text": text });
  if let Some(id) = send {
    b["send_id"] = json!(id);
  }
  b
}

// what to tell the user for a failure, from the server's `error_code` (or the bare http status)
pub fn explain(code: Option<&str>, status: u16, detail: Option<&str>) -> String {
  match code {
    // youtube refused this line and the route carries its own reason: said as youtube said it, one line, cut short
    Some("rejected") if detail.is_some_and(|d| !d.trim().is_empty()) => {
      let d: String = detail.unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
      f("net1.yt.send_failed", &[("why", &d)])
    }
    Some("not_linked") => t("net1.yt.not_linked").into(),
    Some("needs_post_permission") => t("net1.yt.needs_permission").into(),
    Some("not_live") => t("net1.yt.not_live").into(),
    Some("chat_disabled") => t("net1.yt.chat_disabled").into(),
    Some("quota_exhausted") => t("net1.yt.quota").into(),
    Some("rate_limited") => t("net1.slow_down").into(),
    Some("rejected") => t("net1.yt.rejected").into(),
    Some("upstream") => t("net1.yt.upstream").into(),
    Some("duplicate") => t("net1.yt.duplicate").into(),
    _ => f("net1.yt.send_failed", &[("why", &http::plain_status(status))]),
  }
}

// client-side check before a round trip: None = fine to send
pub fn too_long(text: &str) -> Option<String> {
  (text.chars().count() > MAX).then(|| f("net1.yt.too_long", &[("max", &MAX.to_string())]))
}

pub async fn send(
  http: &reqwest::Client,
  token: &str,
  chan: &str,
  text: &str,
  send: Option<&str>,
) -> Result<(), Refused> {
  if let Some(why) = too_long(text) {
    return Err(Refused { why, unsent: true, link: false });
  }
  let r = http
    .post(format!("{ORIGIN}/api/youtube/chat/send"))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .body(body(chan, text, send).to_string())
    .send()
    .await
    .map_err(|e| Refused { why: http::offline("heatsync", e), unsent: false, link: false })?;
  if r.status().is_success() {
    return Ok(());
  }
  let status = r.status().as_u16();
  let v: Value = http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null);
  let code = v.get("error_code").and_then(Value::as_str);
  // a bare 401 is heatsync turning our login down; a coded one is youtube's link
  if code.is_none() {
    http::lapsed(status);
  }
  Err(Refused {
    why: explain(code, status, v.get("detail").and_then(Value::as_str)),
    unsent: never_went(code),
    link: never_went(code),
  })
}

// the refusals that leave the line unsent and its words worth giving back (the server's: a youtube that
// wants the post permission or a link first)
fn never_went(code: Option<&str>) -> bool {
  matches!(code, Some("not_linked" | "needs_post_permission"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn request_body_is_channel_text_and_the_send_id() {
    assert_eq!(body("@somebody", "gm", None), json!({ "channel": "@somebody", "text": "gm" }));
    assert_eq!(
      body("@somebody", "gm", Some("hsc-1")),
      json!({ "channel": "@somebody", "text": "gm", "send_id": "hsc-1" })
    );
  }

  #[test]
  fn only_a_missing_link_or_permission_gives_the_words_back() {
    assert!(never_went(Some("needs_post_permission")) && never_went(Some("not_linked")));
    assert!(!never_went(Some("not_live")) && !never_went(Some("upstream")) && !never_went(None));
  }

  #[test]
  fn every_server_code_has_plain_lowercase_copy() {
    for code in [
      "not_linked",
      "needs_post_permission",
      "not_live",
      "chat_disabled",
      "quota_exhausted",
      "rate_limited",
      "rejected",
      "upstream",
      "duplicate",
    ] {
      let s = explain(Some(code), 400, None);
      assert!(!s.starts_with("couldn't send"), "{code} fell through");
      assert_eq!(s, s.to_lowercase(), "{code}: lowercase");
      assert!(!s.ends_with('.'), "{code}: no trailing period");
    }
  }

  #[test]
  fn missing_permission_points_at_the_account_menu() {
    assert_eq!(
      explain(Some("needs_post_permission"), 403, None),
      "youtube needs permission to post as you — press ctrl-l → allow youtube posting"
    );
  }

  #[test]
  fn unknown_failures_stay_plain() {
    assert_eq!(explain(None, 401, None), "couldn't send: you're logged out, log in again (ctrl-l)");
    assert_eq!(explain(Some("???"), 500, None), "couldn't send: heatsync is having trouble, try again soon");
    assert_eq!(explain(None, 502, None), "couldn't send: heatsync is having trouble, try again soon");
  }

  // youtube's own reason for a line it refused (a blocked word, members only, a ban) is what the person needs
  #[test]
  fn a_refused_line_says_youtubes_own_reason_when_the_route_gives_one() {
    assert_eq!(explain(Some("rejected"), 400, Some("Subscribers-only mode")), "couldn't send: Subscribers-only mode");
    // none, empty or a runaway reason: the plain refusal, the words never dumped whole
    let plain = explain(Some("rejected"), 400, None);
    assert_eq!(explain(Some("rejected"), 400, Some("  ")), plain);
    assert!(explain(Some("rejected"), 400, Some(&"x".repeat(400))).chars().count() < 140);
    // a reason rides only a refusal: a known code keeps its own sentence
    assert_eq!(explain(Some("not_live"), 400, Some("whatever")), explain(Some("not_live"), 400, None));
  }

  // the same send came twice: the route says it is already going out, and that is no failure of the line
  #[test]
  fn a_duplicate_send_says_it_is_already_going_out() {
    assert_eq!(explain(Some("duplicate"), 409, None), "that line is already going out");
    assert!(!never_went(Some("duplicate")));
  }

  #[test]
  fn length_is_counted_in_characters() {
    assert!(too_long(&"é".repeat(MAX)).is_none());
    assert!(too_long(&"é".repeat(MAX + 1)).is_some());
  }
}
