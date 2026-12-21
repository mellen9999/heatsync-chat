// your mention rules through heatsync (ext multichat/mention-rules.js): GET / POST /api/mention-rules and
// PUT / DELETE /api/mention-rules/<id>, and POST /api/mention-rules/preview (a rule tried on the last day). the answer is read as hostile json (model::mrules). the heatsync
// session's token is the only credential; it never reaches a log or a screen
use crate::i18n::t;
use reqwest::Method;
use serde_json::{Value, json};

use super::{NetEvent, ORIGIN, Out};
use crate::model::mrules::{self, Body, Peek, Rule};

// 100 rules of 200 chars and a few scope lists, with room for the json around them
const MAX_BODY: usize = 2 << 20;

pub enum Op {
  List,
  Add(Body),
  Toggle { id: u64, on: bool },
  Remove(u64),
  // what a rule being typed would have caught in the last day (the site's own preview ask)
  Peek(Body),
  // one line tried on a rule: would it alert (POST /api/mention-rules/test)
  Try { rule: Body, line: String },
}

pub enum Got {
  List(Vec<Rule>),
  // added, switched or removed: the list is read again
  Changed,
  // the preview of `body`: its own answer, never the list's, so a refusal of it changes nothing else
  Peek { body: Body, res: Result<Peek, Fail> },
  // the line tried: its own answer too (true = the rule would alert on it), so a refusal of it changes nothing else
  Tried(Result<bool, Fail>),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Fail {
  // logged out, or the heatsync session lapsed
  Auth,
  // the server's own reason (the cap for your account, a regex it will not take)
  Said(String),
  // the rule is gone already
  Gone,
  Limited,
  Other,
}

pub fn words(f: &Fail) -> String {
  match f {
    Fail::Auth => t("net2.mrules.auth").into(),
    Fail::Said(s) => s.clone(),
    Fail::Gone => t("net2.mrules.gone").into(),
    Fail::Limited => t("net2.mrules.limited").into(),
    Fail::Other => t("net2.mrules.misc").into(),
  }
}

pub async fn run(http: reqwest::Client, token: Option<String>, op: Op, out: Out) {
  let res = match (token, op) {
    (t, Op::Peek(body)) => {
      let res = match t {
        None => Err(Fail::Auth),
        Some(t) => peek(&http, ORIGIN, &t, &body).await,
      };
      Ok(Got::Peek { body, res })
    }
    (t, Op::Try { rule, line }) => Ok(Got::Tried(match t {
      None => Err(Fail::Auth),
      Some(t) => try_line(&http, ORIGIN, &t, &rule, &line).await,
    })),
    (None, _) => Err(Fail::Auth),
    (Some(t), op) => ask(&http, &t, op).await,
  };
  out.send(NetEvent::MentionRules(res));
}

// one authed call: the answer's json (hostile), or why not. the body is read to a bound
async fn send(req: reqwest::RequestBuilder, token: &str) -> Result<Value, Fail> {
  let mut r = req.bearer_auth(token).send().await.map_err(|_| Fail::Other)?;
  let status = r.status().as_u16();
  let mut buf = Vec::new();
  if r.content_length().is_none_or(|n| n <= MAX_BODY as u64) {
    while let Ok(Some(c)) = r.chunk().await {
      if buf.len() + c.len() > MAX_BODY {
        return Err(Fail::Other);
      }
      buf.extend_from_slice(&c);
    }
  }
  let v: Value = serde_json::from_slice(&buf).unwrap_or(Value::Null);
  classify(status, &v)?;
  Ok(v)
}

async fn ask(http: &reqwest::Client, token: &str, op: Op) -> Result<Got, Fail> {
  let url = format!("{ORIGIN}/api/mention-rules");
  let one = |id: u64| format!("{url}/{id}");
  let req = match &op {
    Op::List => http.get(&url),
    Op::Add(b) => {
      http.request(Method::POST, &url).header("content-type", "application/json").body(b.json().to_string())
    }
    Op::Toggle { id, on } => http
      .request(Method::PUT, one(*id))
      .header("content-type", "application/json")
      .body(json!({ "enabled": on }).to_string()),
    Op::Remove(id) => http.request(Method::DELETE, one(*id)),
    // `run` sends a preview to `peek`, whose answer is its own
    Op::Peek(_) | Op::Try { .. } => return Err(Fail::Other),
  };
  let v = send(req, token).await?;
  match op {
    Op::List => mrules::list(&v).map(Got::List).ok_or(Fail::Other),
    _ => Ok(Got::Changed),
  }
}

// POST /api/mention-rules/preview: free for any signed-in account, and the server meters it (20 asks, one more
// every 3 s), so the app paces itself (app/alert_peek.rs). `base` is the site (a test points it at itself)
async fn peek(http: &reqwest::Client, base: &str, token: &str, rule: &Body) -> Result<Peek, Fail> {
  let req = http
    .post(format!("{base}/api/mention-rules/preview"))
    .header("content-type", "application/json")
    .body(rule.peek_json().to_string());
  mrules::peek(&send(req, token).await?).ok_or(Fail::Other)
}

// POST /api/mention-rules/test: would this rule alert on this line. a regex the server will not run is its own
// sentence (a 400), said as it is
async fn try_line(http: &reqwest::Client, base: &str, token: &str, rule: &Body, line: &str) -> Result<bool, Fail> {
  let req = http
    .post(format!("{base}/api/mention-rules/test"))
    .header("content-type", "application/json")
    .body(rule.test_json(line).to_string());
  send(req, token).await?.get("matched").and_then(Value::as_bool).ok_or(Fail::Other)
}

pub fn classify(status: u16, v: &Value) -> Result<(), Fail> {
  if (200..300).contains(&status) {
    return Ok(());
  }
  Err(match status {
    401 => Fail::Auth,
    404 => Fail::Gone,
    429 => Fail::Limited,
    // the cap (403 plus_required, 400 alert_limit) and a bad rule (400): the server says why
    400 | 403 => mrules::said(v).map_or(Fail::Other, Fail::Said),
    _ => Fail::Other,
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn answers_like_the_server_gives_them() {
    assert_eq!(classify(200, &json!({"rules": []})), Ok(()));
    assert_eq!(classify(401, &json!({"error": "unauthorized"})), Err(Fail::Auth));
    assert_eq!(classify(404, &json!({"error": "rule not found"})), Err(Fail::Gone));
    assert_eq!(classify(429, &Value::Null), Err(Fail::Limited));
    let cap = json!({"error": "free accounts run 5 alerts; plus runs 50", "error_code": "plus_required", "limit": 5});
    assert_eq!(classify(403, &cap), Err(Fail::Said("free accounts run 5 alerts; plus runs 50".into())));
    assert_eq!(classify(400, &json!({"error": "invalid regex: nope"})), Err(Fail::Said("invalid regex: nope".into())));
    // a refusal with no reason, or a server that is down, says nothing it could be blamed for
    assert_eq!(classify(400, &json!({"details": {"a": 1}})), Err(Fail::Other));
    assert_eq!(classify(403, &Value::Null), Err(Fail::Other));
    assert_eq!(classify(502, &Value::Null), Err(Fail::Other));
  }

  // reqwest here has no crypto provider of its own: the app installs one at start
  fn client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::new()
  }

  // a local server: answers the one request with `reply`, and hands back the whole request it got
  async fn serve(reply: String) -> (String, tokio::task::JoinHandle<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let got = tokio::spawn(async move {
      let (mut s, _) = l.accept().await.unwrap();
      let mut buf = Vec::new();
      let mut chunk = [0u8; 2048];
      // the head, then as many body bytes as it promises
      loop {
        let n = s.read(&mut chunk).await.unwrap_or(0);
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
          if n == 0 {
            break;
          }
          continue;
        };
        let want = head
          .lines()
          .find_map(|l| {
            l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))
          })
          .unwrap_or(0);
        if body.len() >= want || n == 0 {
          break;
        }
      }
      let _ = s.write_all(reply.as_bytes()).await;
      String::from_utf8_lossy(&buf).into_owned()
    });
    (base, got)
  }

  fn reply(status: &str, body: &str) -> String {
    format!(
      "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
      body.len()
    )
  }

  #[tokio::test]
  async fn the_preview_asks_the_sites_endpoint_with_the_token_and_the_bare_rule() {
    let body = r#"{"hits":2,"samples":[{"platform":"twitch","channel":"xqc","username":"bob","display_name":null,"message":"pog","message_id":"m","timestamp":"t"}],"hours":24,"exact":true}"#;
    let (base, got) = serve(reply("200 OK", body)).await;
    let rule = mrules::parse_add("pog #xqc").unwrap();
    let p = peek(&client(), &base, "tok", &rule).await.unwrap();
    assert_eq!((p.hits, p.hours, p.exact, p.samples.len()), (2, 24, true, 1));
    let req = got.await.unwrap();
    assert!(req.starts_with("POST /api/mention-rules/preview HTTP/1.1"), "{req}");
    assert!(req.to_ascii_lowercase().contains("authorization: bearer tok"), "{req}");
    let sent: Value = serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(sent, json!({"rule_type": "word", "pattern": "pog", "channels": ["xqc"]}));
  }

  #[tokio::test]
  async fn a_line_is_tried_on_the_sites_endpoint_and_the_answer_is_matched_or_not() {
    let (base, got) = serve(reply("200 OK", r#"{"matched":true}"#)).await;
    let rule = mrules::parse_add("gg").unwrap();
    assert_eq!(try_line(&client(), &base, "tok", &rule, "gg wp").await, Ok(true));
    let req = got.await.unwrap();
    assert!(req.starts_with("POST /api/mention-rules/test HTTP/1.1"), "{req}");
    assert!(req.to_ascii_lowercase().contains("authorization: bearer tok"), "{req}");
    let sent: Value = serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(sent, json!({"message": "gg wp", "rule_type": "word", "pattern": "gg", "case_sensitive": false}));
    let (base, _) = serve(reply("200 OK", r#"{"matched":false}"#)).await;
    assert_eq!(try_line(&client(), &base, "tok", &rule, "hello").await, Ok(false));
    let (base, _) = serve(reply("200 OK", r#"{"nope":1}"#)).await;
    assert_eq!(try_line(&client(), &base, "tok", &rule, "hello").await, Err(Fail::Other), "no answer is no guess");
    let (base, _) = serve(reply("400 Bad Request", r#"{"error":"that regex is too long"}"#)).await;
    assert_eq!(try_line(&client(), &base, "tok", &rule, "x").await, Err(Fail::Said("that regex is too long".into())));
  }

  #[tokio::test]
  async fn the_previews_refusals_come_back_as_what_they_are() {
    let rule = mrules::parse_add("regex ^(").unwrap();
    let cases = [
      (reply("401 Unauthorized", r#"{"error":"unauthorized"}"#), Fail::Auth),
      (reply("429 Too Many Requests", r#"{"error":"slow down","error_code":"rate_limited"}"#), Fail::Limited),
      (reply("400 Bad Request", r#"{"error":"invalid regex: nope"}"#), Fail::Said("invalid regex: nope".into())),
      (reply("500 Internal Server Error", r#"{"error":"preview failed"}"#), Fail::Other),
      // a 200 that is not a preview says nothing it could be blamed for
      (reply("200 OK", r#"{"hits":"many"}"#), Fail::Other),
    ];
    for (r, want) in cases {
      let (base, _got) = serve(r).await;
      assert_eq!(peek(&client(), &base, "tok", &rule).await.unwrap_err(), want);
    }
    // nothing listening: the same plain failure
    assert_eq!(peek(&client(), "http://127.0.0.1:1", "tok", &rule).await.unwrap_err(), Fail::Other);
  }

  #[test]
  fn every_failure_has_plain_words() {
    for f in [Fail::Auth, Fail::Gone, Fail::Limited, Fail::Other, Fail::Said("x".into())] {
      assert!(!words(&f).is_empty() && words(&f) == words(&f).to_lowercase());
    }
  }
}
