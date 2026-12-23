// ctrl+k search: the site's one search route, read with no login (the same ask the site's search box makes):
// GET /api/search?q=..&mode=all&limit=50, five ranked groups in one answer. every answer is hostile json, read in
// model/omni.rs; an answer with no groups in it is a failure, never an empty list. the answer carries the ask's
// number back so a slow answer for words already changed is dropped
use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::omni::{self, Group};

// the ask's route: the words are one encoded piece
pub fn route(q: &str) -> String {
  format!("/api/search?q={}&mode=all&limit=50", crate::util::path_seg(q))
}

// ok, or the status that said why not (0 = no answer, 1 = an answer with no groups in it)
pub async fn run(http: reqwest::Client, id: u32, q: String, out: Out) {
  let req = http.get(format!("{ORIGIN}{}", route(&q))).timeout(std::time::Duration::from_secs(15));
  let res: Result<Vec<Group>, u16> = match call(req).await {
    (200, v) => omni::parse(&v, crate::util::time::now_ms()).ok_or(1),
    (s, _) => Err(s),
  };
  out.send(NetEvent::Omni { id, res });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_words_are_asked_as_one_encoded_piece_on_the_sites_route() {
    assert_eq!(route("amy"), "/api/search?q=amy&mode=all&limit=50");
    assert_eq!(route("a&b c#d=1"), "/api/search?q=a%26b%20c%23d%3D1&mode=all&limit=50");
  }
}
