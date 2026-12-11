// a kick line through heatsync (POST /api/kick/chat/send); it comes back through the relay like everyone's.
// there is no idempotency key, so a try is repeated only when it provably never landed (the ext's rule):
// kick refused it with a 4xx, or the connection never opened. a 5xx or a timeout after connecting may well
// be in chat, and is never posted twice
use crate::i18n::t;
use serde_json::{Value, json};
use std::time::Duration;

use super::ORIGIN;
use super::http::{self, Refused};

const MAX_REPLY: usize = 64 << 10;

// the waits before the second and the third try
pub(super) const BACKOFF: [Duration; 2] = [Duration::from_millis(750), Duration::from_millis(1500)];

pub async fn send(
  http: &reqwest::Client,
  token: &str,
  chan: &str,
  text: &str,
  reply: Option<&str>,
  send: Option<&str>,
) -> Result<(), Refused> {
  let mut body = json!({ "channel": chan, "text": text });
  if let Some(id) = reply {
    body["reply_to_message_id"] = json!(id);
  }
  // the line's send id, the same on every try: heatsync records this kick leg under the same send as the twitch one
  if let Some(id) = send {
    body["send_id"] = json!(id);
  }
  let body = body.to_string();
  retrying(&BACKOFF, || once(http, token, &body)).await
}

// one go: Err(why, whether a second go could help)
pub(super) type Go = Result<(), (Refused, bool)>;

// `again` until it lands, gives up, or may have landed, waiting between tries
pub(super) async fn retrying<F, Fut>(waits: &[Duration], mut again: F) -> Result<(), Refused>
where
  F: FnMut() -> Fut,
  Fut: Future<Output = Go>,
{
  let mut tried = 0;
  loop {
    match again().await {
      Ok(()) => return Ok(()),
      Err((_, true)) if tried < waits.len() => {
        tokio::time::sleep(waits[tried]).await;
        tried += 1;
      }
      Err((r, _)) => return Err(r),
    }
  }
}

async fn once(http: &reqwest::Client, token: &str, body: &str) -> Go {
  let r = match http
    .post(format!("{ORIGIN}/api/kick/chat/send"))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .body(body.to_owned())
    .send()
    .await
  {
    Ok(r) => r,
    // never connected: nothing reached heatsync. any other failure (a reset or a timeout mid-way) may have
    Err(e) => {
      let never = e.is_connect();
      return Err((Refused { why: http::offline("heatsync", e), unsent: never, link: false }, never));
    }
  };
  if r.status().is_success() {
    return Ok(());
  }
  let code = r.status().as_u16();
  let v: Value = http::read_json(r, MAX_REPLY).await.unwrap_or(Value::Null);
  // a bare 401 is heatsync turning our login down; a coded one is kick's link
  if v.get("error_code").is_none() {
    http::lapsed(code);
  }
  Err(turned_down(code, &v))
}

// heatsync's answer to a line it did not take: what to tell, and whether a second go could help
fn turned_down(code: u16, v: &Value) -> (Refused, bool) {
  let error_code = v.get("error_code").and_then(Value::as_str);
  let error = v.get("error").and_then(Value::as_str).unwrap_or("");
  let (why, policy) = match error_code {
    Some("not_linked") => (t("net1.session.kick_not_linked").into(), false),
    Some("scope_missing") => (t("net1.session.kick_scope").into(), false),
    Some("token_expired") => (t("net1.session.kick_expired").into(), false),
    Some("rate_limited") => (t("net1.slow_down").into(), false),
    // kick turned the line down itself: its words, not heatsync's
    Some("rejected") => refusal(code, error),
    // kick itself is down (heatsync passes its raw body along): plain words, never the body
    Some("upstream") => (http::plain_status(code), false),
    _ => (
      match http::server_words(error) {
        w if w.is_empty() => http::plain_status(code),
        w => w,
      },
      false,
    ),
  };
  // a 4xx is kick turning the line down: not in chat. only a refusal that could pass on a second go is tried
  // again; one that needs the user (link, scope, login) or is the room's rule (links, ban, followers-only,
  // subs-only: the same words are refused again, and heatsync allows five a half minute) will not
  let unsent = (400..500).contains(&code);
  let needs_user = matches!(error_code, Some("not_linked" | "scope_missing" | "token_expired"));
  (Refused { why, unsent, link: needs_user }, unsent && !needs_user && !policy)
}

// kick's own refusal of a line, from the body heatsync passes along (cut at 200 chars, so often not whole json):
// its words in ours, plus whether it is the room's rule. an unreadable body is the bare status line
pub(super) fn refusal(status: u16, raw: &str) -> (String, bool) {
  let said = kick_said(raw);
  if said.is_empty() {
    return (http::plain_status(status), false);
  }
  let lock = crate::model::lock::from_kick(&said).is_some();
  if !lock && names_links(&said) {
    return (t("net1.kick.links_off").into(), true);
  }
  (format!("{said} ({status})"), lock)
}

// a chatroom that refuses links says so in its own message (link / url / hyperlink)
fn names_links(said: &str) -> bool {
  said
    .split(|c: char| !c.is_alphanumeric())
    .any(|w| matches!(w, "link" | "links" | "url" | "urls" | "hyperlink" | "hyperlinks"))
}

// the message text of kick's json body, or a short plain-text body: one line, lowercase, no trailing period,
// at most 80 chars. never raw json, never markup. empty when it said nothing usable
fn kick_said(raw: &str) -> String {
  let body = serde_json::from_str::<Value>(raw).ok();
  let text = match &body {
    Some(b) => [b.get("message"), b.pointer("/status/message"), b.get("error")]
      .into_iter()
      .flatten()
      .find_map(Value::as_str)
      .unwrap_or(""),
    None if !raw.trim().starts_with(['<', '{', '[']) => raw,
    None => "",
  };
  let line: String = crate::util::blank(text).take(400).collect();
  let said: String = line.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().chars().take(80).collect();
  said.trim_end_matches('.').trim_end().to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::cell::Cell;

  fn refused(unsent: bool, again: bool) -> Go {
    Err((Refused { why: "no".into(), unsent, link: false }, again))
  }

  async fn runs(answers: Vec<Go>) -> (usize, Result<(), Refused>) {
    let calls = Cell::new(0);
    let mut answers = answers.into_iter();
    let got = retrying(&[Duration::ZERO; 2], || {
      calls.set(calls.get() + 1);
      std::future::ready(answers.next().unwrap())
    })
    .await;
    (calls.get(), got)
  }

  #[tokio::test]
  async fn a_refusal_that_never_landed_is_tried_three_times_then_given_up() {
    let (n, got) = runs(vec![refused(true, true), refused(true, true), refused(true, true)]).await;
    assert_eq!(n, 3);
    assert!(got.is_err_and(|r| r.unsent));
  }

  #[tokio::test]
  async fn a_second_try_that_lands_ends_it() {
    let (n, got) = runs(vec![refused(true, true), Ok(())]).await;
    assert_eq!((n, got.is_ok()), (2, true));
  }

  #[tokio::test]
  async fn an_unsure_or_user_bound_failure_is_not_posted_again() {
    // a 5xx or a drop after connecting may be in chat; a missing link or scope no second go fixes
    let (n, got) = runs(vec![refused(false, false)]).await;
    assert_eq!(n, 1);
    assert!(got.is_err_and(|r| !r.unsent));
    // a 4xx that needs the user is a refusal (the line is not in chat) with no second go
    let (n, got) = runs(vec![refused(true, false)]).await;
    assert_eq!(n, 1);
    assert!(got.is_err_and(|r| r.unsent));
  }

  fn body(error: &str) -> Value {
    json!({ "error": error, "error_code": "rejected" })
  }

  #[test]
  fn a_links_off_room_is_told_in_plain_words_and_never_tried_again() {
    for raw in [
      r#"{"status":{"error":true,"message":"Links are not allowed in this chatroom"}}"#,
      r#"{"message":"URLs are disabled."}"#,
      "hyperlinks blocked",
    ] {
      let (r, again) = turned_down(400, &body(raw));
      assert_eq!(r.why, "links are off in this chat", "{raw}");
      assert!(r.unsent && !again && !r.link, "the line goes back in the box, no second go: {raw}");
    }
  }

  #[test]
  fn kicks_own_words_reach_the_row_lowercase_one_line_with_the_status() {
    let (r, again) = turned_down(400, &body(r#"{"message":"Message contains\n  invalid characters."}"#));
    assert_eq!(r.why, "message contains invalid characters (400)");
    assert!(r.unsent && again, "a refusal that is not the room's rule still gets its second go");
    let (r, _) = turned_down(422, &body("Emote only mode"));
    assert_eq!(r.why, "emote only mode (422)");
  }

  #[test]
  fn a_lasting_reason_keeps_its_words_for_the_lock_and_is_not_tried_again() {
    for (raw, cause) in [
      ("You are banned from this channel", Some(crate::model::lock::Cause::Banned)),
      (r#"{"message":"Only followers can chat. Links need a follow"}"#, Some(crate::model::lock::Cause::Followers)),
    ] {
      let (r, again) = turned_down(400, &body(raw));
      assert_eq!(crate::model::lock::from_kick(&r.why), cause, "{raw}");
      assert!(r.unsent && !again, "{raw}");
    }
  }

  #[test]
  fn an_unreadable_or_hostile_body_is_the_bare_status_line_never_raw_text() {
    for raw in ["", "   ", "<html>teapot</html>", r#"{"message":"cut off by the 200 char cap, so not json at"#, "[1,2]"]
    {
      let (r, again) = turned_down(400, &body(raw));
      assert_eq!(r.why, http::plain_status(400), "{raw:?}");
      assert!(r.unsent && again, "{raw:?}");
    }
    // control characters and a runaway message stay one short line
    let long = format!(r#"{{"message":"{}\u001b[31m\r\nred"}}"#, "x".repeat(500));
    let (r, _) = turned_down(400, &body(&long));
    assert!(!r.why.contains(['\n', '\r', '\u{1b}', '{']) && r.why.chars().count() <= 86, "{}", r.why);
  }

  #[test]
  fn heatsyncs_own_codes_keep_their_copy_and_the_login_ones_are_never_tried_again() {
    let (r, again) = turned_down(403, &json!({ "error": "x", "error_code": "scope_missing" }));
    assert_eq!(r.why, t("net1.session.kick_scope"));
    assert!(r.link && r.unsent && !again);
    let (r, again) = turned_down(429, &json!({ "error": "sending too fast", "error_code": "rate_limited" }));
    assert_eq!(r.why, t("net1.slow_down"));
    assert!(!r.link && again);
    let (r, again) = turned_down(502, &json!({ "error": "send failed", "error_code": "upstream" }));
    assert!(!r.unsent && !again, "a 5xx may be in chat: never posted twice");
    // kick's own broken page is never shown as it came
    let (r, _) = turned_down(502, &json!({ "error": r#"{"errors":{"detail":"boom"}}"#, "error_code": "upstream" }));
    assert_eq!(r.why, http::plain_status(502));
  }
}
