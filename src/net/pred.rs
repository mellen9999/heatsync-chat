// a channel's prediction from twitch's public web gql, no login, 5s at most (ext fetchPrediction)
use super::{NetEvent, Out};
use crate::badges::gql;
use crate::model::ident;

const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const MAX_BODY: usize = 256 << 10;

pub async fn fetch(http: reqwest::Client, chan: Box<str>, out: Out) {
  // a twitch login: nothing that could bend the query (it is a variable anyway)
  let res = if ident::twitch_login(&chan) { ask(&http, &chan, &out).await } else { Err(()) };
  out.send(NetEvent::Pred { chan, res });
}

// no equivalent on heatsync's server: with the gql shut the banner is simply not there (the poll keeps
// its own slow-down, and a shut door answers at once without a request)
async fn ask(http: &reqwest::Client, chan: &str, out: &Out) -> Result<Option<crate::model::pred::Pred>, ()> {
  let body = crate::model::pred::query(chan).to_string();
  let v = gql::ask(http, body, TIMEOUT, MAX_BODY, out).await.map_err(|_| ())?;
  crate::model::pred::parse(&v, crate::util::time::now_ms()).ok_or(())
}
