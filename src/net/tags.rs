// the feed tags a person follows, on the account: GET /api/tags/following lists them, POST and DELETE
// /api/tags/<tag>/follow follow and unfollow one. the heatsync session's token is the only credential. the answer
// is read by model::tagfollow
use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::tagfollow;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
  List,
  // a tag's name as model::tagfollow::tag made it
  Follow(Box<str>),
  Unfollow(Box<str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the session lapsed
  Auth,
  // there is no such tag (a follow of a name nobody has used)
  Missing,
  // a refusal, a rate limit, no answer, an answer with no list
  Other,
}

pub fn fail(status: u16) -> Fail {
  match status {
    401 => Fail::Auth,
    404 => Fail::Missing,
    _ => Fail::Other,
  }
}

pub async fn run(http: reqwest::Client, token: Option<String>, op: Op, out: Out) {
  let res = match &token {
    None => Err(Fail::Auth),
    Some(t) => ask(&http, t, &op).await,
  };
  out.send(NetEvent::Tags { op, res });
}

// POST /api/tags/<tag>/follow for each tag kept on this device, oldest first. taken already (409) or never to be
// taken (400, 404: nobody has used the name) counts as moved; a lapsed login, a rate limit or no answer stops the
// run and leaves the rest for the next login. which tags are done goes back
pub async fn merge(http: reqwest::Client, token: Option<String>, tags: Vec<Box<str>>, out: Out) {
  let Some(token) = token else { return };
  let mut done: Vec<Box<str>> = Vec::new();
  for tag in tags.into_iter().take(crate::model::localtags::CAP) {
    let req = http.post(url(&tag)).header("content-type", "application/json").body("{}");
    let (status, _) = call(req.bearer_auth(&token).timeout(std::time::Duration::from_secs(15))).await;
    match status {
      0 | 401 | 429 => break,
      200..=299 | 400 | 404 | 409 => done.push(tag),
      _ => {}
    }
  }
  out.send(NetEvent::TagsMerged(done));
}

fn url(tag: &str) -> String {
  format!("{ORIGIN}/api/tags/{}/follow", crate::util::path_seg(tag))
}

async fn ask(http: &reqwest::Client, token: &str, op: &Op) -> Result<Vec<String>, Fail> {
  let timeout = std::time::Duration::from_secs(15);
  let req = match op {
    Op::List => http.get(format!("{ORIGIN}/api/tags/following")),
    Op::Follow(t) => http.post(url(t)).header("content-type", "application/json").body("{}"),
    Op::Unfollow(t) => http.delete(url(t)),
  };
  match (op, call(req.bearer_auth(token).timeout(timeout)).await) {
    (Op::List, (200, v)) => tagfollow::read(&v).ok_or(Fail::Other),
    (Op::List, (s, _)) => Err(fail(s)),
    (_, (200..=299, _)) => Ok(Vec::new()),
    (_, (s, _)) => Err(fail(s)),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn each_status_reads_as_one_failure() {
    assert_eq!(fail(401), Fail::Auth);
    assert_eq!(fail(404), Fail::Missing);
    for s in [0, 400, 429, 500, 503] {
      assert_eq!(fail(s), Fail::Other, "{s}");
    }
  }

  #[test]
  fn a_tag_is_one_path_piece() {
    assert!(url("gaming").ends_with("/api/tags/gaming/follow"));
    assert!(!url("../x").contains("/../"));
  }
}
