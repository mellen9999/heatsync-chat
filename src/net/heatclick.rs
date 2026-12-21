// POST /api/heat/click/<id>: one heat click for a post whose thread was opened. fire and forget: the answer
// (a rate limit, your own post, a post that is gone) changes nothing here
use super::ORIGIN;
use super::social::call;

pub async fn run(http: reqwest::Client, token: Option<String>, id: Box<str>) {
  let Some(t) = token else { return };
  if !crate::model::heatclick::id(&id) {
    return;
  }
  let req = http
    .post(format!("{ORIGIN}/api/heat/click/{id}"))
    .bearer_auth(&t)
    .header("content-type", "application/json")
    .timeout(std::time::Duration::from_secs(10))
    .body("{}");
  call(req).await;
}
