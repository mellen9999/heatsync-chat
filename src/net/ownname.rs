// the said-your-name list through heatsync: read with GET /api/own-name, and "I looked" is POST /api/own-name/seen
// with an empty body (the unread count restarts, here and on every other client). the heatsync session's token is
// the only credential. an answer is hostile json (model::ownname::read)
use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::ownname;

pub enum Op {
  Load,
  Seen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the session lapsed
  Auth,
  Limited,
  Other,
}

fn fail(status: u16) -> Fail {
  match status {
    401 => Fail::Auth,
    429 => Fail::Limited,
    _ => Fail::Other,
  }
}

pub async fn run(http: reqwest::Client, token: Option<String>, op: Op, out: Out) {
  let Some(t) = token else {
    out.send(NetEvent::OwnName(Err(Fail::Auth)));
    return;
  };
  let timeout = std::time::Duration::from_secs(15);
  match op {
    Op::Load => {
      let res = match call(http.get(format!("{ORIGIN}/api/own-name")).bearer_auth(&t).timeout(timeout)).await {
        (200, v) => ownname::read(&v).ok_or(Fail::Other),
        (s, _) => Err(fail(s)),
      };
      out.send(NetEvent::OwnName(res));
    }
    // no answer to show: the push that follows (`own-name:changed`) says the count moved, and a refusal leaves
    // the count where it was until the next read
    Op::Seen => {
      let req = http
        .post(format!("{ORIGIN}/api/own-name/seen"))
        .bearer_auth(&t)
        .header("content-type", "application/json")
        .timeout(timeout)
        .body("{}");
      call(req).await;
    }
  }
}
