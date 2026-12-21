// the account's dm threads, read once to learn which is one-to-one and which is a group: the frames that name a
// thread (`dm:message`, `dm:typing`) say which only by its id. GET /api/dm/threads lists every thread with its
// members; the answer is read to a bound and only ids and kinds are kept
use super::social::call;
use super::{NetEvent, ORIGIN, Out};

// you are looking at this thread: its read time moves to now (the server never takes it past its own clock), and
// your other devices hear it
pub async fn mark_read(http: &reqwest::Client, token: &str, thread: &str) {
  let at = crate::util::time::utc_iso(crate::util::time::now_ms() + 1000);
  let req = http
    .put(format!("{ORIGIN}/api/dm/threads/{}/read", crate::util::path_seg(thread)))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .body(serde_json::json!({ "last_read_at": at }).to_string());
  let (status, _) = call(req).await;
  // still unread on the account then, and the next look says so
  if !(200..300).contains(&status) {
    eprintln!("dm read: heatsync said {status}");
  }
}

// you are typing in this thread: its other members see "name …" for a few seconds. nothing comes back worth showing
pub async fn typing(http: &reqwest::Client, token: &str, thread: &str) {
  let req = http
    .post(format!("{ORIGIN}/api/dm/threads/{}/typing", crate::util::path_seg(thread)))
    .bearer_auth(token)
    .header("content-type", "application/json")
    .timeout(std::time::Duration::from_secs(10))
    .body("{}");
  call(req).await;
}

pub async fn run(http: reqwest::Client, token: Option<String>, out: Out) {
  let Some(token) = token else { return };
  let (status, v) = call(http.get(format!("{ORIGIN}/api/dm/threads")).bearer_auth(token)).await;
  // no answer: the next frame that names an unknown thread asks again
  if status == 200 {
    let unread = crate::model::dmplace::unread_total(&v);
    out.send(NetEvent::DmThreads { list: crate::model::dmplace::directory(&v), unread });
  }
}
