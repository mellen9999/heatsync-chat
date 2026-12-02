// holiday emotes first: ask heatsync for the season's own picture of some emote names (one ask of at most 100,
// anonymous: the season and the names, nothing of yours). the answer is bounded and checked in
// `model::season_variants` before the app keeps it. an ask that fails answers with nothing: the names wait a
// minute and are asked again
use std::time::Duration;

use super::{NetEvent, ORIGIN, Out};
use crate::law::Season;
use crate::model::season_variants::{BATCH, parse, valid_name};

// 100 rows of a name, a url and a few flags
const MAX_BODY: usize = 256 << 10;
const TIMEOUT: Duration = Duration::from_secs(8);

fn url(season: Season, names: &[Box<str>]) -> String {
  format!("{ORIGIN}/api/emotes/season-variants?season={}&names={}", season.as_str(), names.join(","))
}

pub async fn run(http: reqwest::Client, season: Season, names: Vec<Box<str>>, out: Out) {
  // checked again here: this is what leaves the machine
  if names.is_empty() || names.len() > BATCH || !names.iter().all(|n| valid_name(n)) {
    return;
  }
  let r = http.get(url(season, &names)).timeout(TIMEOUT).send().await;
  let found = match super::http::capped(r, MAX_BODY).await {
    Ok(b) => serde_json::from_slice(&b).map(|v| parse(&v, &names)).unwrap_or_default(),
    Err(_) => Vec::new(),
  };
  out.send(NetEvent::Variants { season, found });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_ask_names_the_season_and_the_names_and_nothing_else() {
    assert_eq!(
      url(Season::Christmas, &["KEKW".into(), "Pog".into()]),
      "https://heatsync.org/api/emotes/season-variants?season=christmas&names=KEKW,Pog"
    );
  }
}
