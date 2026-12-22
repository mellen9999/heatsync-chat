// the request a report goes out as. signed in it is the account's (POST /api/report, the login's bearer); signed out
// it is the site's no-account door (POST /api/report/anon, same body, no login header): every reason goes to the
// moderators' queue, and only csam and ncii take the legal path
use crate::model::report::{self, Reason};
use crate::net::ORIGIN;

pub fn build(http: &reqwest::Client, token: Option<&str>, id: &str, reason: Reason) -> reqwest::RequestBuilder {
  let body = report::body(id, reason).to_string();
  let (path, bearer) = match token {
    Some(t) => ("/api/report", Some(t)),
    None => ("/api/report/anon", None),
  };
  let req = http.post(format!("{ORIGIN}{path}")).header("content-type", "application/json").body(body);
  match bearer {
    Some(t) => req.bearer_auth(t),
    None => req,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_report_goes_to_the_account_door_signed_in_and_the_no_account_door_signed_out() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let http = reqwest::Client::new();
    for reason in report::ALL {
      let out = build(&http, None, "00004a", reason).build().unwrap();
      assert_eq!(out.url().as_str(), "https://heatsync.org/api/report/anon");
      assert!(out.headers().get("authorization").is_none(), "no login goes with it");
      let body: serde_json::Value = serde_json::from_slice(out.body().unwrap().as_bytes().unwrap()).unwrap();
      assert_eq!(body, report::body("00004a", reason));
      assert_eq!(body["reason"], reason.word());
    }
    let inn = build(&http, Some("tok"), "00004a", Reason::Doxxing).build().unwrap();
    assert_eq!(inn.url().as_str(), "https://heatsync.org/api/report");
    assert_eq!(inn.headers().get("authorization").unwrap(), "Bearer tok");
  }
}
