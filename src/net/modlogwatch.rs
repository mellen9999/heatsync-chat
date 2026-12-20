// the mod log watch (ext chat/mod-log-watch.js): POST /api/mod/log-watch for one twitch room you moderate, so
// heatsync names the moderator behind each action there (`modlog:action`, model::modactor). it needs the opt-in
// `modlog` twitch permission. an answer that is not ok leaves nothing to retry (not a moderator there any more, or
// the permission went): the next renewal asks again
use std::time::Duration;

use super::ORIGIN;

pub async fn run(http: reqwest::Client, token: Option<String>, room: Box<str>) {
  let Some(token) = token else { return };
  if !crate::model::modactor::room_id(&room) {
    return;
  }
  let req = http
    .post(format!("{ORIGIN}/api/mod/log-watch"))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .body(serde_json::json!({ "broadcaster_id": &*room }).to_string())
    .timeout(Duration::from_secs(10));
  let _ = super::social::call(req).await;
}
