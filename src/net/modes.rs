// a twitch room's chat modes through heatsync (ext chat-modes.js): POST /api/mod/chat-settings with
// helix's names. the server's helix call is the moderator check; twitch echoes the change back as a
// ROOMSTATE, which is what the status screen shows
use crate::i18n::t;
use crate::model::ident;
use serde_json::json;
use std::time::Duration;

use super::devtools::Via;
use super::modact::{Fail, classify};
use super::{NetEvent, ORIGIN, Out};
use crate::model::modes::Set;

pub async fn run(http: reqwest::Client, via: Option<Via>, chan: Box<str>, set: Set, out: Out) {
  let res = match via {
    None => Err(Fail::Auth),
    // a twitch login: nothing that could bend the body
    Some(_) if !ident::twitch_login(&chan) => Err(Fail::Other(t("net2.modact.not_twitch").into())),
    Some(t) => ask(&http, &t, &chan, set).await,
  };
  out.send(NetEvent::ModesDone { chan, set, res });
}

async fn ask(http: &reqwest::Client, via: &Via, chan: &str, set: Set) -> Result<(), Fail> {
  let body = json!({ "platform": "twitch", "channel": chan, "settings": set.body() });
  let (status, v) = via.send(http, reqwest::Method::POST, "/api/mod/chat-settings", Some(body)).await;
  classify(status, &v)
}

// /status's stream half: twitch's public web gql (3s at most), else heatsync's own live lookup (no start time,
// no language: the page says what it has). None = no channel by that name, or neither answered
pub async fn info(http: reqwest::Client, chan: Box<str>, out: Out) {
  let body = crate::model::status::query(&chan).to_string();
  let info = match crate::badges::gql::ask(&http, body, Duration::from_secs(3), 256 << 10, &out).await {
    Ok(v) => crate::model::status::parse(&v),
    Err(_) => from_server(&http, &chan).await,
  };
  out.send(NetEvent::StreamInfo { chan, info });
}

async fn from_server(http: &reqwest::Client, chan: &str) -> Option<crate::model::status::Info> {
  let req = http
    .get(format!("{ORIGIN}/api/live/info?platform=twitch&channel={}", crate::util::path_seg(chan)))
    .timeout(Duration::from_secs(4));
  let v = super::http::capped_json(req.send().await, 64 << 10).await.ok()?;
  crate::model::status::parse_server(&v)
}
