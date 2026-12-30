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
const KEYS: [&str; 3] = ["fo_one", "x_q", "@lofi"];
const ME: [&str; 3] = ["me_dev", "me_dev2", "@me_devpvp"];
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
  // per send: the legs the case has filed so far, the legs the server named, the highest count it announced
  filed: HashMap<(i64, bool), BTreeSet<usize>>,
  named: HashMap<(i64, bool), BTreeSet<usize>>,
  top: HashMap<(i64, bool), u8>,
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
    let tab = [room[0].then_some("fo_one"), room[1].then_some("kick:x_q"), room[2].then_some("yt:@lofi")]
      .into_iter()
      .flatten()
      .collect::<Vec<_>>()
      .join(" ");
    let (net, _rx) = Net::tap();
    let first: Box<str> = crate::model::chan::Spec::from_line(&tab).unwrap().label().into();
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
    Run {
      a,
      persona,
      room,
      plain,
      fed: HashMap::new(),
      filed: HashMap::new(),
      named: HashMap::new(),
      top: HashMap::new(),
      tab,
    }
  }

  fn login(&self, l: &Line) -> &'static str {
    let names = if l.stranger { STRANGER } else { ME };
    if self.plain && !l.stranger { ["me_dev", "me_dev", "@me_dev"][l.leg] } else { names[l.leg] }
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

  // the server's frame for these legs of one send, each naming how many chats the send went to
  fn frame(&mut self, l: &Line, legs: &[usize], count: u8) {
    for &leg in legs {
      let id = format!("{}{}{}", leg, l.send, if l.stranger { "s" } else { "m" });
      let ids = vec![(id.into(), l.send_id().into(), count, 0)];
      self.a.on_net(NetEvent::HsOrigin { platform: platform(leg), key: KEYS[leg].into(), ids });
    }
  }

  // the server posted these legs of a send: it names each with how many chats the send went to (`legs` when the case
  // says, else the legs filed so far in the case). when the count rises it names the earlier legs again with the new one
  fn origin(&mut self, l: &Line, said: Option<i64>, own: &[usize], always: bool) {
    let g = l.group();
    let filed = self.filed.entry(g).or_default();
    filed.extend(own);
    let count = said.map_or(filed.len() as u8, |n| n as u8);
    let named = self.named.entry(g).or_default();
    let earlier: Vec<usize> = named.iter().copied().filter(|e| !own.contains(e)).collect();
    named.extend(own);
    let top = self.top.entry(g).or_default();
    let rose = count > *top;
    *top = (*top).max(count);
    self.frame(l, own, count);
    if rose || always {
      self.frame(l, &earlier, count);
    }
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
        self.a.fan_out(&legs, "hi", None, &send.send_id(), &Registry::default(), &[]);
      }
      "echo" => {
        only(s, &["at", "in", "leg", "send", "by", "sid", "said", "words"], kind);
        self.echo(&line(s));
      }
      "origin" => {
        only(s, &["at", "in", "leg", "send", "by", "legs"], kind);
        let l = line(s);
        self.origin(&l, num(s, "legs"), &[l.leg], false);
      }
      "tag" => {
        only(s, &["at", "in", "send", "by", "words"], kind);
        self.a.on_net(NetEvent::Origin(text(s, "words").unwrap_or("hi").into()));
      }
      "seed" => {
        only(s, &["at", "in", "send", "by", "sees", "legs"], kind);
        let sees: Vec<usize> = s["sees"]
          .as_array()
          .expect("sees is a list")
          .iter()
          .map(|p| leg_of(p.as_str().expect("a platform")))
          .collect();
        let mut o = Map::new();
        for k in ["send", "by"] {
          if let Some(v) = s.get(k) {
            o.insert(k.into(), v.clone());
          }
        }
        // the answer names every leg it sees, and every leg announced before, each with the send's count
        o.insert("leg".into(), "twitch".into()); // only the send's number and whose it is are read from it
        self.origin(&line(&o), num(s, "legs"), &sees, true);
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

  // a line of yours from another device waits a moment for heatsync's word (own_wait.rs): the contract's rows are
  // what is on screen once that wait is over, so a look is taken after it
  fn wait_over(&mut self) {
    self.a.own_wait_over();
  }

  // the rows the tab shows, top to bottom: (mark, legs it stands for, whose name)
  fn rows(&self) -> Rows {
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
        (
          mark.into(),
          legs.into_iter().map(Into::into).collect(),
          if me { "me" } else { "stranger" }.into(),
          m.body.to_string(),
        )
      })
      .collect()
  }
}

fn want(rows: &Value) -> Rows {
  rows
    .as_array()
    .expect("rows is a list")
    .iter()
    .map(|r| {
      let o = r.as_object().expect("a row is an object");
      only(o, &["mark", "legs", "who", "words"], "row");
      let legs =
        o["legs"].as_array().expect("legs is a list").iter().map(|l| l.as_str().expect("a leg").to_owned()).collect();
      (
        o["mark"].as_str().expect("mark").to_owned(),
        legs,
        o["who"].as_str().expect("who").to_owned(),
        o.get("words").map_or(String::new(), |w| w.as_str().expect("words").to_owned()),
      )
    })
    .collect()
}

type Rows = Vec<(String, Vec<String>, String, String)>;

// the ways this app may draw differently, as the contract names them (the site's docs/send-fold.md, "ways a client
// may draw differently"). nothing else changes the compare. the third is the wait of own_wait.rs: a look is taken once
// a line of yours from another device has waited for heatsync's word (`Run::wait_over`), as the extension's does
// a line you sent that no platform has answered is not in the list (this app draws no local copy): rows with no legs are left out
const PENDING_ELSEWHERE: bool = true;
// a live line lands where it arrived, not by the platform's clock: rows compare as a set, the count still has to match
const ARRIVAL_ORDER: bool = true;

fn same(got: &Rows, want: &Rows) -> bool {
  // the words are compared only when the case names them (it has several texts)
  let words = want.iter().any(|r| !r.3.is_empty());
  let mut want = want.clone();
  if PENDING_ELSEWHERE {
    want.retain(|r| !r.1.is_empty());
  }
  let mut got = got.clone();
  if !words {
    got.iter_mut().for_each(|r| r.3.clear());
  }
  if ARRIVAL_ORDER {
    got.sort();
    want.sort();
  }
  got == want
}

fn play(case: &Map<String, Value>) -> Result<(), String> {
  let mut r = Run::new(case);
  for s in case["steps"].as_array().expect("steps is a list") {
    let s = s.as_object().expect("a step is an object");
    r.step(s);
    if text(s, "in") == Some("look") {
      r.wait_over();
      let (got, want) = (r.rows(), want(&s["rows"]));
      if !same(&got, &want) {
        return Err(format!("at {}ms: {got:?} not {want:?}", num(s, "at").unwrap_or(0)));
      }
    }
  }
  r.wait_over();
  let (got, want) = (r.rows(), want(&case["rows"]));
  if same(&got, &want) { Ok(()) } else { Err(format!("{got:?} not {want:?}")) }
}

// every case that does not match, by name
fn judge() -> Vec<String> {
  let file: Value = serde_json::from_str(FILE).expect("the vector file is json");
  assert_eq!(file["version"], 2, "a version this runner does not know");
  let cases = file["cases"].as_array().expect("cases");
  assert_eq!(cases.len(), 249, "the vendored file's case count");
  let mut bad = Vec::new();
  for c in cases {
    let c = c.as_object().expect("a case is an object");
    if let Err(e) = play(c) {
      bad.push(format!("{}: {e}", c["name"].as_str().expect("a name")));
    }
  }
  bad
}

#[test]
fn one_send_is_one_row_as_the_vectors_say() {
  let bad = judge();
  assert!(bad.is_empty(), "{} cases fail:\n{}", bad.len(), bad.join("\n"));
}

// the runner is only worth its green if it goes red when a fold is off
#[test]
fn the_vectors_go_red_when_a_fold_is_off() {
  use crate::model::hsorigin::{BROKEN, ECHOES_OFF, SENDS_OFF};
  for (off, least) in [(SENDS_OFF, 40), (ECHOES_OFF, 10)] {
    BROKEN.set(off);
    let red = judge().len();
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
