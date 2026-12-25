// mod actions on a sign-in made to send: what is asked of the platform, with what, and what is said back. a local
// server stands in for each platform; heatsync's own address points nowhere, so any call to it would fail the test
use super::*;
use crate::net::device::testkit::{grant, keep};
use crate::util::time::now_ms;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// a local server that answers each connection in turn with the next scripted (status, body), and hands back every
// request it was sent
async fn script(answers: Vec<(&'static str, &'static str)>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
  let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let origin = format!("http://{}", l.local_addr().unwrap());
  let task = tokio::spawn(async move {
    let mut seen = Vec::new();
    for (status, body) in answers {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = vec![0u8; 8192];
      let mut n = 0;
      loop {
        n += s.read(&mut buf[n..]).await.unwrap();
        let head = String::from_utf8_lossy(&buf[..n]).into_owned();
        let want = head
          .to_lowercase()
          .split("content-length: ")
          .nth(1)
          .and_then(|r| r.split("\r\n").next().and_then(|x| x.parse::<usize>().ok()))
          .unwrap_or(0);
        if let Some(at) = head.find("\r\n\r\n")
          && n >= at + 4 + want
        {
          break;
        }
      }
      seen.push(String::from_utf8_lossy(&buf[..n]).into_owned());
      let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
      let _ = s.write_all(reply.as_bytes()).await;
    }
    seen
  });
  (origin, task)
}

const DEAD: &str = "http://127.0.0.1:1";
const BANS: &str = "moderator:manage:banned_users";

fn valid(scopes: &str) -> String {
  format!(r#"{{"client_id":"APPID123456","login":"me_dev","user_id":"77","scopes":[{scopes}]}}"#)
}

fn req(platform: Platform, verb: Verb) -> Req {
  Req {
    platform,
    chan: "fo_one".into(),
    room: Some("100".into()),
    verb,
    login: "troll_one".into(),
    user_id: Some("200".into()),
    msg_id: Some("msg-1".into()),
    reason: Some("spam".into()),
    msg_ts: None,
    msg_text: None,
  }
}

fn rig(p: Platform, token: &str) -> (reqwest::Client, Keep) {
  let _ = rustls::crypto::ring::default_provider().install_default();
  let (k, rx, _) = keep(p, Some(grant(token, now_ms() + 3_600_000)));
  std::mem::forget(rx);
  (reqwest::Client::new(), k)
}

fn hosts<'a>(helix: &'a str, kick: &'a str, twitch_id: &'a str, kick_id: &'a str) -> Hosts<'a> {
  Hosts { helix, kick, twitch_id, kick_id, heat: DEAD }
}

fn body_of(req: &str) -> Value {
  serde_json::from_str(req.split("\r\n\r\n").nth(1).unwrap()).unwrap()
}

#[tokio::test]
async fn a_chat_only_sign_in_asks_for_the_mod_permissions_and_touches_nothing_else() {
  let (c, k) = rig(Platform::Twitch, "dev-token-1");
  let (tid, check) = script(vec![("200 OK", Box::leak(valid(r#""chat:read","chat:edit""#).into_boxed_str()))]).await;
  // nothing listens on helix: any call to it would be an offline answer, not the ask
  let r = act(&c, hosts(DEAD, DEAD, &tid, DEAD), &k, &req(Platform::Twitch, Verb::Ban)).await;
  assert_eq!(r, Err(Fail::DeviceMod(Platform::Twitch)));
  assert!(check.await.unwrap()[0].starts_with("GET /validate "));
  // a delete needs the delete permission, not the ban one
  let (tid, _) = script(vec![("200 OK", Box::leak(valid(&format!("\"{BANS}\"")).into_boxed_str()))]).await;
  let r = act(&c, hosts(DEAD, DEAD, &tid, DEAD), &k, &req(Platform::Twitch, Verb::Delete)).await;
  assert_eq!(r, Err(Fail::DeviceMod(Platform::Twitch)));
}

#[tokio::test]
async fn a_twitch_ban_reaches_helix_with_the_sign_ins_own_token_and_the_apps_id() {
  let (c, k) = rig(Platform::Twitch, "dev-token-1");
  let (tid, _) = script(vec![("200 OK", Box::leak(valid(&format!("\"{BANS}\"")).into_boxed_str()))]).await;
  let (helix, seen) = script(vec![("200 OK", r#"{"data":[]}"#)]).await;
  let r = req(Platform::Twitch, Verb::Timeout(600));
  assert_eq!(act(&c, hosts(&helix, DEAD, &tid, DEAD), &k, &r).await, Ok(()));
  let seen = seen.await.unwrap();
  assert!(seen[0].starts_with("POST /moderation/bans?broadcaster_id=100&moderator_id=77 "), "{}", seen[0]);
  let low = seen[0].to_lowercase();
  assert!(low.contains("authorization: bearer dev-token-1") && low.contains("client-id: appid123456"));
  assert_eq!(body_of(&seen[0]), json!({ "data": { "user_id": "200", "duration": 600, "reason": "spam" } }));
  // a delete and an unban are twitch's own calls for them
  let (tid, _) =
    script(vec![("200 OK", Box::leak(valid(r#""moderator:manage:chat_messages""#).into_boxed_str()))]).await;
  let (helix, seen) = script(vec![("204 No Content", "")]).await;
  assert_eq!(act(&c, hosts(&helix, DEAD, &tid, DEAD), &k, &req(Platform::Twitch, Verb::Delete)).await, Ok(()));
  assert!(
    seen.await.unwrap()[0].starts_with("DELETE /moderation/chat?broadcaster_id=100&moderator_id=77&message_id=msg-1 ")
  );
  let (tid, _) = script(vec![("200 OK", Box::leak(valid(&format!("\"{BANS}\"")).into_boxed_str()))]).await;
  let (helix, seen) = script(vec![("204 No Content", "")]).await;
  assert_eq!(act(&c, hosts(&helix, DEAD, &tid, DEAD), &k, &req(Platform::Twitch, Verb::Unban)).await, Ok(()));
  assert!(
    seen.await.unwrap()[0].starts_with("DELETE /moderation/bans?broadcaster_id=100&moderator_id=77&user_id=200 ")
  );
}

#[tokio::test]
async fn not_a_mod_is_a_plain_refusal_in_the_platforms_own_terms() {
  let (c, k) = rig(Platform::Twitch, "dev-token-1");
  let (tid, _) = script(vec![("200 OK", Box::leak(valid(&format!("\"{BANS}\"")).into_boxed_str()))]).await;
  let (helix, _) =
    script(vec![("403 Forbidden", r#"{"message":"The user must be one of the broadcaster's moderators"}"#)]).await;
  let r = act(&c, hosts(&helix, DEAD, &tid, DEAD), &k, &req(Platform::Twitch, Verb::Ban)).await;
  assert_eq!(r, Err(Fail::Other(t("net2.http.not_mod").into())));
  // twitch's "missing scope" 401 is the ask, not a dead sign-in
  let (tid, _) = script(vec![("200 OK", Box::leak(valid(&format!("\"{BANS}\"")).into_boxed_str()))]).await;
  let (helix, _) =
    script(vec![("401 Unauthorized", r#"{"message":"Missing scope: moderator:manage:banned_users"}"#)]).await;
  let r = act(&c, hosts(&helix, DEAD, &tid, DEAD), &k, &req(Platform::Twitch, Verb::Ban)).await;
  assert_eq!(r, Err(Fail::DeviceMod(Platform::Twitch)));
}

#[tokio::test]
async fn a_kick_ban_goes_to_the_public_api_and_its_403_is_told_apart_by_kicks_own_scope_list() {
  let (c, k) = rig(Platform::Kick, "kick-token-1");
  let mut r = req(Platform::Kick, Verb::Timeout(300));
  r.chan = "Fo_one".into();
  let (kick, seen) = script(vec![
    ("200 OK", r#"{"data":[{"broadcaster_user_id":11}]}"#),
    ("200 OK", r#"{"data":[{"broadcaster_user_id":22}]}"#),
    ("200 OK", "{}"),
  ])
  .await;
  assert_eq!(act(&c, hosts(DEAD, &kick, DEAD, DEAD), &k, &r).await, Ok(()));
  let seen = seen.await.unwrap();
  assert!(seen[0].starts_with("GET /channels?slug=fo_one "), "{}", seen[0]);
  assert!(seen[1].starts_with("GET /channels?slug=troll-one "), "{}", seen[1]);
  assert!(seen[2].starts_with("POST /moderation/bans "), "{}", seen[2]);
  assert!(seen.iter().all(|s| s.to_lowercase().contains("authorization: bearer kick-token-1")));
  assert_eq!(body_of(&seen[2]), json!({ "broadcaster_user_id": 11, "user_id": 22, "duration": 5, "reason": "spam" }));
  // refused, and kick's list says the permission was never allowed: ask for it
  let refused = || {
    vec![
      ("200 OK", r#"{"data":[{"broadcaster_user_id":11}]}"#),
      ("200 OK", r#"{"data":[{"broadcaster_user_id":22}]}"#),
      ("403 Forbidden", r#"{"message":"forbidden"}"#),
    ]
  };
  let (kick, _) = script(refused()).await;
  let (kid, _) = script(vec![("200 OK", r#"{"data":{"active":true,"scope":"chat:write user:read"}}"#)]).await;
  let ban = req(Platform::Kick, Verb::Ban);
  assert_eq!(act(&c, hosts(DEAD, &kick, DEAD, &kid), &k, &ban).await, Err(Fail::DeviceMod(Platform::Kick)));
  // it was allowed and kick still says no: not a mod there
  let (kick, _) = script(refused()).await;
  let (kid, _) = script(vec![("200 OK", r#"{"data":{"active":true,"scope":"chat:write moderation:ban"}}"#)]).await;
  assert_eq!(act(&c, hosts(DEAD, &kick, DEAD, &kid), &k, &ban).await, Err(Fail::Other(t("net2.http.not_mod").into())));
}

#[tokio::test]
async fn no_sign_in_says_so_and_asks_nothing_of_any_platform() {
  let _ = rustls::crypto::ring::default_provider().install_default();
  let (k, rx, _) = keep(Platform::Twitch, None);
  std::mem::forget(rx);
  let r = act(&reqwest::Client::new(), hosts(DEAD, DEAD, DEAD, DEAD), &k, &req(Platform::Twitch, Verb::Ban)).await;
  assert_eq!(r, Err(Fail::Other(device::dropped(Platform::Twitch))));
  // youtube moderation is heatsync's: never here
  let r = act(&reqwest::Client::new(), hosts(DEAD, DEAD, DEAD, DEAD), &k, &req(Platform::Youtube, Verb::Ban)).await;
  assert!(matches!(r, Err(Fail::Other(_))));
}
