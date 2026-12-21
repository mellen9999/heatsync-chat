// every dm and every whisper read, on the account: POST /api/dm/mark-all-read (heatsync dms, groups too) and
// POST /api/whispers/mark-all-read (twitch whispers kept by heatsync). each tells the account's sockets
// (`inbox:read`), so every other client's dot goes too. both are asked every time; the answer is the first refusal
use super::social::call;
use super::{NetEvent, ORIGIN, Out};

pub const PATHS: [&str; 2] = ["/api/dm/mark-all-read", "/api/whispers/mark-all-read"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
  // logged out, or the session lapsed
  Auth,
  // a refusal, a rate limit, no answer
  Other,
}

pub fn fail(status: u16) -> Result<(), Fail> {
  match status {
    200..=299 => Ok(()),
    401 => Err(Fail::Auth),
    _ => Err(Fail::Other),
  }
}

pub async fn run(http: reqwest::Client, token: Option<String>, out: Out) {
  let Some(t) = token else {
    out.send(NetEvent::ReadAll(Err(Fail::Auth)));
    return;
  };
  let mut res = Ok(());
  for path in PATHS {
    let req = http
      .post(format!("{ORIGIN}{path}"))
      .bearer_auth(&t)
      .header("content-type", "application/json")
      .timeout(std::time::Duration::from_secs(15))
      .body("{}");
    let (status, _) = call(req).await;
    res = res.and(fail(status));
  }
  out.send(NetEvent::ReadAll(res));
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn each_answer_reads_as_one_result() {
    assert_eq!(fail(200), Ok(()));
    assert_eq!(fail(204), Ok(()));
    assert_eq!(fail(401), Err(Fail::Auth));
    assert_eq!(fail(429), Err(Fail::Other));
    assert_eq!(fail(0), Err(Fail::Other));
    assert_eq!(fail(500), Err(Fail::Other));
  }

  #[test]
  fn both_routes_are_asked() {
    assert_eq!(PATHS, ["/api/dm/mark-all-read", "/api/whispers/mark-all-read"]);
  }
}
