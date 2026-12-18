// the account's dm threads, read once to learn which is one-to-one and which is a group: the frames that name a
// thread (`dm:message`, `dm:typing`) say which only by its id. GET /api/dm/threads lists every thread with its
// members; the answer is read to a bound and only ids and kinds are kept
use super::social::call;
use super::{NetEvent, ORIGIN, Out};

pub async fn run(http: reqwest::Client, token: Option<String>, out: Out) {
  let Some(token) = token else { return };
  let (status, v) = call(http.get(format!("{ORIGIN}/api/dm/threads")).bearer_auth(token)).await;
  // no answer: the next frame that names an unknown thread asks again
  if status == 200 {
    out.send(NetEvent::DmThreads(crate::model::dmplace::directory(&v)));
  }
}
