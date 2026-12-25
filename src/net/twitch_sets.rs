// your twitch emotes off twitch itself, for the twitch login chat runs on: GLOBALUSERSTATE names the emote sets
// you may use (your subs', bits, turbo, prime…) and helix's Get Emote Sets reads them. it needs no scope past the
// chat ones a send-only login holds, so a login with no heatsync account gets its sub emotes too (heatsync reads
// them for an account, net/emote_ops.rs). only set ids go, to twitch; every answer is hostile and bounded
use super::{NetEvent, Out, http};
use crate::emotes::{Emote, MAX_SET, Set, twitch_url, valid_name};

const HELIX: &str = "https://api.twitch.tv/helix";
// twitch takes 25 ids per ask; a person with every sub there is stays far under this
const PER_ASK: usize = 25;
const MAX_SETS: usize = 250;
const MAX_BODY: usize = 2 << 20;

// the ids in a GLOBALUSERSTATE `emote-sets` tag, checked: twitch's own sets are digits or uuids
fn ok(s: &str) -> bool {
  (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn ids(tag: &str) -> Vec<Box<str>> {
  let mut v: Vec<Box<str>> = tag.split(',').filter(|s| ok(s)).map(Into::into).collect();
  v.sort_unstable();
  v.dedup();
  v.truncate(MAX_SETS);
  v
}

pub async fn load(token: String, app: &'static str, sets: Vec<Box<str>>, out: Out) {
  let Ok(client) = http::sealed_client() else { return };
  if let Some(set) = read(&client, HELIX, &token, app, &sets).await {
    out.send(NetEvent::TwitchSubEmotes(set));
  }
}

// None = an ask went unanswered: nothing is replaced, the next connect asks again
async fn read(client: &reqwest::Client, base: &str, token: &str, app: &str, sets: &[Box<str>]) -> Option<Set> {
  let mut out = Set::new();
  for chunk in sets.chunks(PER_ASK) {
    // ids are checked to letters, digits and dashes (`ids`): nothing in them needs escaping
    let q: Vec<String> = chunk.iter().filter(|s| ok(s)).map(|s| format!("emote_set_id={s}")).collect();
    let url = format!("{base}/chat/emotes/set?{}", q.join("&"));
    let r = client.get(url).bearer_auth(token).header("client-id", app).send().await;
    let v = http::capped_json(r, MAX_BODY).await.ok()?;
    let rows = v.get("data")?.as_array()?;
    for r in rows {
      if out.len() >= MAX_SET {
        break;
      }
      let s = |k: &str| r.get(k).and_then(serde_json::Value::as_str).unwrap_or("");
      // twitch's globals are offered as globals already; the rest is yours
      if matches!(s("emote_type"), "globals" | "smilies") {
        continue;
      }
      let (name, id) = (s("name"), s("id"));
      if !valid_name(name) || id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        continue;
      }
      let e = Emote { url: twitch_url(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
      out.entry(name.into()).or_insert(e);
    }
  }
  Some(out)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::{Arc, Mutex};
  use tokio::io::{AsyncReadExt, AsyncWriteExt};

  async fn serve(replies: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    tokio::spawn(async move {
      for r in replies {
        let Ok((mut s, _)) = l.accept().await else { return };
        let mut buf = [0u8; 4096];
        let n = s.read(&mut buf).await.unwrap_or(0);
        seen.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).into_owned());
        let _ = s.write_all(r.as_bytes()).await;
      }
    });
    (base, asked)
  }

  fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}", body.len())
  }

  fn client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::new()
  }

  #[test]
  fn the_tag_gives_set_ids_and_nothing_else() {
    let got = ids("0,33,19194,a1b2c3d4-e5f6-7890-abcd-ef1234567890,bad id,,../x,33");
    let got: Vec<&str> = got.iter().map(|s| &**s).collect();
    assert_eq!(got, ["0", "19194", "33", "a1b2c3d4-e5f6-7890-abcd-ef1234567890"]);
    assert_eq!(
      ids(&vec!["1"; 999].iter().enumerate().map(|(i, _)| i.to_string()).collect::<Vec<_>>().join(",")).len(),
      MAX_SETS
    );
  }

  // nl_demo1's kr_exBird comes back as yours; twitch's globals stay globals; a hostile row is dropped
  #[tokio::test]
  async fn a_set_answer_is_your_emotes_by_name_with_twitchs_own_picture() {
    let body = r#"{"data":[
      {"id":"29174","name":"kr_exBird","emote_type":"subscriptions","emote_set_id":"19194"},
      {"id":"25","name":"Kappa","emote_type":"globals","emote_set_id":"0"},
      {"id":"../../x","name":"Evil","emote_type":"subscriptions"},
      {"id":"emotesv2_ab12","name":"bad name","emote_type":"subscriptions"}
    ],"template":"x"}"#;
    let (base, asked) = serve(vec![ok(body)]).await;
    let sets: Vec<Box<str>> = vec!["0".into(), "19194".into()];
    let got = read(&client(), &base, "tok", "appid", &sets).await.unwrap();
    let names: Vec<&str> = got.keys().map(|k| &**k).collect();
    assert_eq!(names, ["kr_exBird"]);
    assert_eq!(&*got["kr_exBird"].url, "https://static-cdn.jtvnw.net/emoticons/v2/29174/default/dark/1.0");
    let req = asked.lock().unwrap()[0].to_lowercase();
    assert!(req.starts_with("get /chat/emotes/set?emote_set_id=0&emote_set_id=19194 "), "{req}");
    assert!(req.contains("authorization: bearer tok") && req.contains("client-id: appid"), "{req}");
  }

  #[tokio::test]
  async fn no_answer_replaces_nothing_and_ids_go_25_to_an_ask() {
    let (base, asked) = serve(vec![ok(r#"{"data":[]}"#), "HTTP/1.1 500 x\r\ncontent-length: 0\r\n\r\n".into()]).await;
    let sets: Vec<Box<str>> = (0..30).map(|i| i.to_string().into()).collect();
    assert!(read(&client(), &base, "tok", "appid", &sets).await.is_none());
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].matches("emote_set_id=").count(), 25);
    assert_eq!(asked[1].matches("emote_set_id=").count(), 5);
  }
}
