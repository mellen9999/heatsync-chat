use super::*;
use serde_json::json;

const START: i64 = 1_798_000_200_000;

fn vod() -> Vod {
  Vod { id: "1".into(), channel: "fo_one".into(), start: START, duration: 3_600_000, broadcast: true }
}

fn wire(t: i64, text: &str) -> Value {
  json!([t, "bob", "Bob", "#ff0000", [{"name": "subscriber", "version": "3"}], text, null, null, 1, format!("id{t}")])
}

fn bucket(lines: Vec<Value>) -> Option<Bucket> {
  parse_bucket(&json!({"v": 1, "lines": lines, "events": [], "saved": {"day": true}}), "fo_one", START)
}

#[test]
fn a_vod_is_named_by_id_or_link() {
  let got = |s| vod_ref(s).map(|(i, t)| (i.to_string(), t));
  assert_eq!(got("123"), Some(("123".into(), None)));
  assert_eq!(got("v123"), Some(("123".into(), None)));
  assert_eq!(got("https://www.twitch.tv/videos/123?t=1h2m3s"), Some(("123".into(), Some(3723))));
  assert_eq!(got("twitch.tv/videos/123?filter=a&t=90s"), Some(("123".into(), Some(90))));
  for bad in ["", "abc", "https://evil.example/videos/1", "twitch.tv/fo_one", "twitch.tv/videos/", "1234567890123456"] {
    assert_eq!(got(bad), None, "{bad}");
  }
}

#[test]
fn times_read_both_ways() {
  assert_eq!(offset("1:02:03"), Some(3723));
  assert_eq!(offset("2:03"), Some(123));
  assert_eq!(offset("45"), Some(45));
  assert_eq!(offset("1h3s"), Some(3603));
  for bad in ["", ":", "1:2:3:4", "3s1h", "1h2", "-1", "1.5"] {
    assert_eq!(offset(bad), None, "{bad}");
  }
  assert_eq!(clock_text(3_723_000), "1:02:03");
  assert_eq!(clock_text(-5), "0:00");
}

#[test]
fn the_vod_answer_is_checked() {
  let v =
    json!({"channel_login": "Fo_one", "created_at": "2026-12-22T10:00:00Z", "duration_seconds": 90, "type": "archive"});
  let got = parse_vod(&v, "5").unwrap();
  assert_eq!((&*got.channel, got.duration, got.broadcast), ("fo_one", 90_000, true));
  assert!(
    !parse_vod(&json!({"channel": "a", "started_at": "2026-12-22T10:00:00Z", "type": "highlight"}), "5")
      .unwrap()
      .broadcast
  );
  assert_eq!(parse_vod(&json!({"channel_login": "a/../b", "created_at": "2026-12-22T10:00:00Z"}), "5"), None);
  assert_eq!(parse_vod(&json!({"channel_login": "a"}), "5"), None);
}

#[test]
fn a_bucket_path_is_the_five_minute_mark() {
  let b = bucket_start(parse_iso("2026-12-22T15:43:10Z").unwrap());
  assert_eq!(bucket_path("fo_one", b), "/api/replay/twitch/fo_one/2026-12-22T15:40Z");
}

#[test]
fn lines_carry_their_stamp_emotes_badges_and_flags() {
  let url = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
  let mut l = wire(START + 61_000, "hi Kappa");
  l[6] = json!({"twitch": {"Kappa": url, "hi": "https://evil.example/x.png"}});
  let b = bucket(vec![l, wire(START + 62_000, "\u{1}ACTION waves\u{1}"), json!([1]), json!("x")]).unwrap();
  assert_eq!(b.lines.len(), 2);
  let m = &b.lines[0];
  assert_eq!(&*m.x.as_ref().unwrap().head[0].text, "1:01 ");
  assert_eq!(&*m.emotes, [(3..8, Box::from(url))]);
  assert_eq!(&*m.badges, [("subscriber".into(), "3".into())]);
  assert!(m.has(flag::FIRST));
  assert_eq!((b.lines[1].kind, &*b.lines[1].body), (Kind::Action, "waves"));
}

#[test]
fn events_sit_among_the_lines() {
  let v = json!({"v": 1, "saved": {"day": true}, "lines": [wire(START + 2000, "after")],
    "events": [[START + 1000, "redeem", "al", "Al", "hydrate", "now", 500]]});
  let b = parse_bucket(&v, "fo_one", START).unwrap();
  assert_eq!(b.lines[0].kind, Kind::System);
  assert_eq!(b.lines[0].notice(), Notice::Redeem);
  assert_eq!(&*b.lines[0].body, "0:01 Al redeemed hydrate (500) — now");
}

#[test]
fn an_unreadable_bucket_is_not_an_empty_one() {
  assert!(parse_bucket(&json!({"v": 1, "unavailable": true, "lines": []}), "a", 0).is_none());
  assert!(parse_bucket(&json!({"lines": []}), "a", 0).is_none());
  assert!(parse_bucket(&Value::Null, "a", 0).is_none());
}

fn bodies(m: &[Message]) -> Vec<&str> {
  m.iter().map(|m| &*m.body).collect()
}

#[test]
fn the_clock_plays_pauses_seeks_and_changes_speed() {
  let mut r = Replay::new(vod(), 10, 0);
  assert_eq!(r.pos(1000), 11_000);
  r.toggle(1000);
  assert_eq!(r.pos(9000), 11_000);
  r.toggle(9000);
  r.speed_by(2, 9000);
  assert_eq!(r.pos(10_000), 15_000);
  r.seek_by(-60_000, 10_000);
  assert_eq!(r.pos(10_000), 0);
  r.seek_to(i64::MAX, 10_000);
  assert_eq!(r.pos(20_000), 3_600_000, "never past the end");
}

#[test]
fn a_jump_shows_what_came_before_and_play_adds_what_is_crossed() {
  let b0 = bucket_start(START);
  let mut r = Replay::new(vod(), 10, 0);
  assert_eq!(r.tick(0).ask, [b0]);
  assert!(r.tick(0).ask.is_empty(), "asked once");
  r.landed(b0, bucket(vec![wire(START + 1000, "a"), wire(START + 10_500, "b")]), 0);
  assert_eq!(bodies(&r.tick(0).reset.unwrap()), ["a"]);
  assert_eq!(bodies(&r.tick(1000).append), ["b"]);
  assert!(r.tick(2000).append.is_empty());
  r.seek_to(5000, 2000);
  assert_eq!(bodies(&r.tick(2000).reset.unwrap()), ["a"]);
}

#[test]
fn a_missing_bucket_is_waited_for_and_retried() {
  let b0 = bucket_start(START);
  let mut r = Replay::new(vod(), 299, 0);
  assert_eq!(r.tick(0).ask, [b0, b0 + BUCKET_MS], "the next one early");
  r.landed(b0, bucket(vec![]), 0);
  r.landed(b0 + BUCKET_MS, None, 0);
  r.tick(0);
  assert!(r.tick(2000).ask.is_empty(), "not at once");
  assert_eq!(r.note(2000), Some("couldn't read this part of the chat, retrying"));
  assert_eq!(r.tick(4000).ask, [b0 + BUCKET_MS]);
  r.landed(b0 + BUCKET_MS, bucket(vec![wire(b0 + BUCKET_MS + 500, "late")]), 4000);
  assert_eq!(bodies(&r.tick(4000).append), ["late"]);
}
