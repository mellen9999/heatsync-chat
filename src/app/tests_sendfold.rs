// the send fold law (`send-fold.vectors.json`, the site's shared/send-fold.vectors.json vendored byte for byte): one
// send is one row for every viewer. each case's timeline is fed through this app's real paths (twitch irc, the
// relay, `chat:origin`, the seed, history, the youtube replay, your own send) on a clock the case moves by hand, and
// the rows the tab ends with must be the case's. a kind, field, persona or value this runner does not know fails
use std::collections::{BTreeSet, HashMap};

use serde_json::{Map, Value};

use super::*;
use crate::model::catalog::Registry;
use crate::model::mark::Mark;
use crate::model::message::{Kind as MsgKind, Message};
use crate::util::time::set_now;

const FILE: &str = include_str!("../model/send-fold.vectors.json");
const T0: i64 = 1_800_000_000_000;
const KEYS: [&str; 3] = ["forsen", "xqc", "@lofi"];
const ME: [&str; 3] = ["mellen", "mellen2", "@mellenpvp"];
const STRANGER: [&str; 3] = ["amy", "amy", "@amy"];

fn leg_of(s: &str) -> usize {
  match s {
    "twitch" => 0,
    "kick" => 1,
    "youtube" => 2,
    p => panic!("a platform this runner does not know: {p}"),
  }
}

fn platform(i: usize) -> Platform {
  [Platform::Twitch, Platform::Kick, Platform::Youtube][i]
}

fn only(o: &Map<String, Value>, allowed: &[&str], what: &str) {
  for k in o.keys() {
    assert!(allowed.contains(&k.as_str()), "{what}: a field this runner does not know: {k}");
  }
}

fn num(o: &Map<String, Value>, k: &str) -> Option<i64> {
  o.get(k).map(|v| v.as_i64().unwrap_or_else(|| panic!("{k} is not a number")))
}

fn text<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
  o.get(k).map(|v| v.as_str().unwrap_or_else(|| panic!("{k} is not text")))
}

// one line the case feeds in: which feed, whose, which send
struct Line {
  leg: usize,
  send: i64,
  stranger: bool,
  sid: bool,
  said: i64,
  words: String,
}

impl Line {
  fn of(o: &Map<String, Value>, at: i64) -> Line {
    Line {
      leg: leg_of(text(o, "leg").expect("a line names its feed")),
      send: num(o, "send").unwrap_or(1),
      stranger: match text(o, "by") {
        None | Some("me") => false,
        Some("stranger") => true,
        Some(b) => panic!("a by this runner does not know: {b}"),
      },
      sid: match o.get("sid") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => panic!("sid is not a flag"),
      },
      said: num(o, "said").unwrap_or(at),
      words: text(o, "words").unwrap_or("hi").to_owned(),
    }
  }

  // the id every step that names this line agrees on
  fn id(&self) -> String {
    format!("{}{}{}", self.leg, self.send, if self.stranger { "s" } else { "m" })
  }

  fn group(&self) -> (i64, bool) {
    (self.send, self.stranger)
  }

  fn send_id(&self) -> String {
    format!("hsc-{}", self.send)
  }
}

struct Run {
  a: App,
  persona: String,
  room: [bool; 3],
  plain: bool,
  // every line fed in: id → (feed, group)
  fed: HashMap<String, (usize, (i64, bool))>,
  tab: usize,
}

impl Run {
  fn new(case: &Map<String, Value>) -> Run {
    only(case, &["name", "room", "who", "account", "steps", "rows"], "case");
    set_now(T0);
    let _ = std::fs::remove_dir_all(store::folder());
    let mut room = [false; 3];
    for p in case["room"].as_array().expect("room is a list") {
      room[leg_of(p.as_str().expect("a room names platforms"))] = true;
    }
    let tab = [room[0].then_some("forsen"), room[1].then_some("kick:xqc"), room[2].then_some("yt:@lofi")]
      .into_iter()
      .flatten()
      .collect::<Vec<_>>()
      .join(" ");
    let (net, _rx) = Net::tap();
    let first: Box<str> = tab.split(' ').next().unwrap_or_default().into();
    let mut a = App::new(net, vec![tab.into()], false);
    a.dpi = 1.0;
    a.res.set_scale(a.scale());
    a.resized(720, 400);
    let persona = text(case, "who").expect("a case names its viewer").to_owned();
    match persona.as_str() {
      "sender" | "other-device" => a.mentions.set(ME),
      "viewer" | "anon" => {}
      p => panic!("a viewer this runner does not know: {p}"),
    }
    let plain = match text(case, "account") {
      None | Some("merged") => false,
      Some("plain") => true,
      Some(x) => panic!("an account this runner does not know: {x}"),
    };
    let tab = a.tabs.iter().position(|t| t.name == first).expect("the case's tab");
    Run { a, persona, room, plain, fed: HashMap::new(), tab }
  }

  fn login(&self, l: &Line) -> &'static str {
    let names = if l.stranger { STRANGER } else { ME };
    if self.plain && !l.stranger { ["mellen", "mellen", "@mellen"][l.leg] } else { names[l.leg] }
  }

  fn message(&mut self, l: &Line) -> Message {
    self.fed.insert(l.id(), (l.leg, l.group()));
    let who = self.login(l);
    if l.leg == 2 {
      let mut v = serde_json::json!({"user": who, "text": l.words, "id": l.id(), "timestamp": T0 + l.said});
      if l.sid {
        v["_sendId"] = l.send_id().into();
      }
      return crate::net::relay::youtube(&v).expect("a youtube line");
    }
    let mut m = Message::system(T0 + l.said, platform(l.leg), "");
    (m.kind, m.id, m.login, m.nick, m.body) =
      (MsgKind::Chat, l.id().into(), who.into(), who.into(), l.words.clone().into());
    m
  }

  fn echo(&mut self, l: &Line) {
    let m = self.message(l);
    match l.leg {
      0 => self.a.on_chat(KEYS[0], Chat::Msg(m)),
      p => self.a.on_relay(platform(p), KEYS[p], vec![m], false),
    }
  }

  fn origin(&mut self, l: &Line) {
    let ids = vec![(l.id().into(), l.send_id().into())];
    self.a.on_net(NetEvent::HsOrigin { platform: platform(l.leg), key: KEYS[l.leg].into(), ids });
  }

  fn step(&mut self, s: &Map<String, Value>) {
    let at = num(s, "at").expect("a step has a time");
    set_now(T0 + at);
    let kind = text(s, "in").expect("a step names its kind");
    let line = |o: &Map<String, Value>| Line::of(o, at);
    match kind {
      "place" => {
        only(s, &["at", "in", "send"], kind);
        assert_eq!(self.persona, "sender", "only the sender places a line");
        let send =
          Line { leg: 0, send: num(s, "send").unwrap_or(1), stranger: false, sid: false, said: at, words: "hi".into() };
        let legs: Vec<_> = (0..3).filter(|i| self.room[*i]).map(|i| (platform(i), Box::<str>::from(KEYS[i]))).collect();
        self.a.fan_out(&legs, "hi", None, &send.send_id(), &Registry::default());
      }
      "echo" => {
        only(s, &["at", "in", "leg", "send", "by", "sid", "said", "words"], kind);
        self.echo(&line(s));
      }
      "origin" => {
        only(s, &["at", "in", "leg", "send", "by"], kind);
        self.origin(&line(s));
      }
      "tag" => {
        only(s, &["at", "in", "send", "by", "words"], kind);
        self.a.on_net(NetEvent::Origin(text(s, "words").unwrap_or("hi").into()));
      }
      "seed" => {
        only(s, &["at", "in", "sees"], kind);
        for p in s["sees"].as_array().expect("sees is a list") {
          let mut o = Map::new();
          o.insert("leg".into(), p.clone());
          self.origin(&line(&o));
        }
      }
      "history" | "replay" => {
        only(s, &["at", "in", "rows"], kind);
        for r in s["rows"].as_array().expect("rows is a list") {
          let o = r.as_object().expect("a row is an object");
          only(o, &["leg", "send", "by", "sid", "said", "words"], kind);
          let l = line(o);
          let m = self.message(&l);
          match (kind, l.leg) {
            ("replay", 2) => self.a.on_net(NetEvent::Replay { key: KEYS[2].into(), msgs: vec![m] }),
            ("replay", _) => panic!("a replay is youtube's"),
            (_, 0) => self.a.on_net(NetEvent::Backfill(KEYS[0].into(), vec![Chat::Msg(m)])),
            (_, p) => self.a.on_relay(platform(p), KEYS[p], vec![m], true),
          }
        }
      }
      "look" => only(s, &["at", "in", "rows"], kind),
      k => panic!("a step kind this runner does not know: {k}"),
    }
  }

  // the rows the tab shows, top to bottom: (mark, legs it stands for, whose name)
  fn rows(&self) -> Vec<(String, Vec<String>, String)> {
    let t = &self.a.tabs[self.tab];
    let shown: Vec<&Message> = t.view.shown_msgs().collect();
    let on_screen: BTreeSet<&str> = shown.iter().map(|m| &*m.id).collect();
    shown
      .iter()
      .map(|m| {
        let mark = match Mark::of(m) {
          Mark::Heatsync => "H",
          Mark::Twitch => "T",
          Mark::Kick => "K",
          Mark::Youtube => "Y",
          Mark::Unknown => "?",
        };
        let me = ME.contains(&&*m.login);
        let group = self.fed.get(&*m.id).map(|f| f.1);
        // a leg stands under the row when its line was fed and is not a row of its own (folded away or dropped): it
        // stands under the first row of its send, the heatsync one when there is one
        let mut legs: BTreeSet<&str> = BTreeSet::new();
        legs.insert(m.platform.name());
        let first = |g: (i64, bool)| {
          let of_send = |m: &&&Message| self.fed.get(&*m.id).map(|f| f.1) == Some(g);
          shown.iter().filter(of_send).find(|m| Mark::of(m) == Mark::Heatsync).or_else(|| shown.iter().find(of_send))
        };
        for (id, (leg, g)) in &self.fed {
          if Some(*g) == group && !on_screen.contains(id.as_str()) && first(*g).is_some_and(|f| f.id == m.id) {
            legs.insert(platform(*leg).name());
          }
        }
        (mark.into(), legs.into_iter().map(Into::into).collect(), if me { "me" } else { "stranger" }.into())
      })
      .collect()
  }
}

fn want(rows: &Value) -> Vec<(String, Vec<String>, String)> {
  rows
    .as_array()
    .expect("rows is a list")
    .iter()
    .map(|r| {
      let o = r.as_object().expect("a row is an object");
      only(o, &["mark", "legs", "who"], "row");
      let legs =
        o["legs"].as_array().expect("legs is a list").iter().map(|l| l.as_str().expect("a leg").to_owned()).collect();
      (o["mark"].as_str().expect("mark").to_owned(), legs, o["who"].as_str().expect("who").to_owned())
    })
    .collect()
}

type Rows = Vec<(String, Vec<String>, String)>;

// the cases this app does not meet, by what it does differently. a case that fails for any other reason fails the
// run, and so does a listed difference that no case shows any more, so the list can only shrink
struct Gap {
  why: &'static str,
  // is this failure that difference: (what the tab shows, what the case wants)
  is: fn(&Rows, &Rows) -> bool,
}

const GAPS: &[Gap] = &[
  // no row until a platform's echo comes back: this app draws no local copy of a line you sent (nothing in it
  // pretends a line is in chat before the platform says so)
  Gap { why: "a placeholder row stands before any echo", is: |_, want| want.iter().any(|r| r.1.is_empty()) },
  // a live line lands at the bottom in the order it arrives (a youtube poll trails by seconds; the 2026-10-07 call)
  // and the vectors sort rows by the platform's own time
  Gap {
    why: "rows sit in the order they arrive, not the order the platforms said them",
    is: |got, want| {
      let key = |r: &Rows| {
        let mut k = r.clone();
        k.sort();
        k
      };
      got != want && key(got) == key(want)
    },
  },
];

fn play(case: &Map<String, Value>) -> Result<(), (String, Rows, Rows)> {
  let mut r = Run::new(case);
  for s in case["steps"].as_array().expect("steps is a list") {
    let s = s.as_object().expect("a step is an object");
    r.step(s);
    if text(s, "in") == Some("look") {
      let (got, want) = (r.rows(), want(&s["rows"]));
      if got != want {
        return Err((format!("at {}ms: {got:?} not {want:?}", num(s, "at").unwrap_or(0)), got, want));
      }
    }
  }
  let (got, want) = (r.rows(), want(&case["rows"]));
  if got == want { Ok(()) } else { Err((format!("{got:?} not {want:?}"), got, want)) }
}

// every case: the ones that fail for a reason no gap names, and the gaps no case shows
fn judge() -> (Vec<String>, Vec<&'static str>) {
  let file: Value = serde_json::from_str(FILE).expect("the vector file is json");
  assert_eq!(file["version"], 1, "a version this runner does not know");
  let (mut unexpected, mut used) = (Vec::new(), vec![false; GAPS.len()]);
  for c in file["cases"].as_array().expect("cases") {
    let c = c.as_object().expect("a case is an object");
    if let Err((e, got, want)) = play(c) {
      match GAPS.iter().position(|g| (g.is)(&got, &want)) {
        Some(i) => used[i] = true,
        None => unexpected.push(format!("{}: {e}", c["name"].as_str().expect("a name"))),
      }
    }
  }
  let healed: Vec<&str> = GAPS.iter().zip(&used).filter(|(_, u)| !**u).map(|(g, _)| g.why).collect();
  (unexpected, healed)
}

#[test]
fn one_send_is_one_row_as_the_vectors_say() {
  let (bad, healed) = judge();
  assert!(healed.is_empty(), "no case shows these differences now, take them off the list: {healed:?}");
  assert!(bad.is_empty(), "{} cases fail:\n{}", bad.len(), bad.join("\n"));
}

// the runner is only worth its green if it goes red when a fold is off
#[test]
fn the_vectors_go_red_when_a_fold_is_off() {
  use crate::model::hsorigin::{BROKEN, ECHOES_OFF, SENDS_OFF};
  for (off, least) in [(SENDS_OFF, 40), (ECHOES_OFF, 10)] {
    BROKEN.set(off);
    let red = judge().0.len();
    BROKEN.set(0);
    assert!(red >= least, "with fold {off} off only {red} cases went red");
  }
}

#[test]
fn the_vendored_send_fold_vectors_are_the_ones_synced() {
  let sum = ring::digest::digest(&ring::digest::SHA256, FILE.as_bytes());
  let hex: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
  assert_eq!(hex, include_str!("../model/send-fold.vectors.sha256").trim(), "run scripts/sync-emote-vectors.sh");
}
