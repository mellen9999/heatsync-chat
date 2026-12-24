// the two public reads of a vod replay: the vod's facts (heatsync's helix proxy) and five minutes of its
// channel's saved chat. no login rides either
use std::time::Duration;

use super::social::call;
use super::{NetEvent, ORIGIN, Out};
use crate::model::replay;

pub(super) async fn vod(http: &reqwest::Client, id: Box<str>, out: &Out) {
  let (status, v) = call(http.get(format!("{ORIGIN}/api/twitch/vod/{id}")).timeout(Duration::from_secs(12))).await;
  let res = match status {
    200 => replay::parse_vod(&v, &id).ok_or(0),
    s => Err(s),
  };
  out.send(NetEvent::Vod { id, res });
}

pub(super) async fn bucket(http: &reqwest::Client, (epoch, bucket, start): (u32, i64, i64), channel: &str, out: &Out) {
  let url = format!("{ORIGIN}{}", replay::bucket_path(channel, bucket));
  let (status, v) = call(http.get(url).timeout(Duration::from_secs(12))).await;
  let res = (status == 200).then(|| replay::parse_bucket(&v, channel, start)).flatten();
  out.send(NetEvent::VodChat { epoch, bucket, res });
}
