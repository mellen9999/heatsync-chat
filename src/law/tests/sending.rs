//! the message box read against the law's send cases.
//!
//! `emotes::draft::Draft::word` is the one place a word in the box becomes the emote it will send: the chip,
//! the vouch and the kick wire all ask it. like `find_word` it is built on the app's own stores, so the law
//! passing its vectors says nothing about the box. here each step of each session case is staged in those
//! stores, with the step's picks as the draft's, and every word of its line is asked of `Draft::word`: the
//! chips must be the law's. what the app has no way to say yet is counted, by reason, exactly.

use super::drawing::{SENDER, TS, alias, emote, provider, sets_of, stage_owner, stage_third, url};
use super::*;
use crate::emotes::block::Blocked;
use crate::emotes::draft::Draft;
use crate::emotes::list::{Entry, Prov};
use crate::emotes::personal::{Ev, Personal};
use crate::emotes::yours::Yours;
use crate::emotes::{Emotes, Set};
use crate::heatsync::senders::{Senders, parse_set};
use crate::model::catalog::{Rec, Registry};
use crate::model::message::Platform as Feed;
use std::sync::atomic::{AtomicUsize, Ordering};

// why a send step is one the box cannot say
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Cannot {
  // editing a sent chat line: the app edits posts only, and a post has no room
  Edit,
  // heatsync's own global emotes are not a set the app loads
  HsGlobal,
  // a kick emote that is yours alone (a sub's) outranking the room's ffz/7tv/bttv of its name: the app
  // holds one free set per kick channel, and it ranks as the room's
  KickOwn,
  // a line too long for kick in kick's format goes out as words: the box still shows the chips
  KickOverflow,
  // a word the law refuses to rewrite (its real name is taken by another picture of the line) is plain text with no
  // chip; the box chips a word by what it means alone, before the line is read whole
  Refused,
}

type Chips = Vec<(String, String)>;

// picks the real send let out, over every step: a check that never saw one proves nothing
static TOLD: AtomicUsize = AtomicUsize::new(0);
// steps whose shipped text and used names were compared
static SHIPPED: AtomicUsize = AtomicUsize::new(0);
// steps with no room whose refs were compared
static ROOMLESS: AtomicUsize = AtomicUsize::new(0);

fn step(
  file: &Map<String, Value>,
  c: &Map<String, Value>,
  s: &Map<String, Value>,
  seed: u32,
) -> Res<Result<(Chips, Chips), Cannot>> {
  let raw = obj(&file["worlds"][str_of(c, "world").ok_or("world")?], "world")?;
  let mut rng = Rng(seed);
  let w = build_world(file, raw, &mut rng)?;
  let expect = obj(&s["expect"], "expect")?;
  if s.get("stored").is_some_and(|v| !v.is_null()) {
    return Ok(Err(Cannot::Edit));
  }
  if expect.contains_key("wireIsText") {
    return Ok(Err(Cannot::KickOverflow));
  }
  let globals = rng.shuffled(&strs(Some(&raw["globals"])));
  let want: Chips = expect["chips"]
    .as_array()
    .ok_or("chips")?
    .iter()
    .filter_map(|d| Some((d["word"].as_str()?.to_owned(), d["emote"].as_str()?.to_owned())))
    .collect();
  for (_, a) in &want {
    if w.emote(a)?.p == "hs" && globals.iter().any(|g| g == a) {
      return Ok(Err(Cannot::HsGlobal));
    }
  }
  let who = str_of(c, "who").ok_or("who")?;
  let me = obj(&raw["people"][who], who)?;
  let native = |p: &str| strs(me.get("native").and_then(|n| n.get(p)));

  let (mut emotes, mut senders, mut personal) = (Emotes::default(), Senders::default(), Personal::default());
  personal.set_on(true);
  for (p, set) in sets_of(&w, &globals)?.ok_or("two globals of one name in one provider")? {
    if let Some(p) = provider(&p) {
      emotes.set(None, p, set);
    }
  }
  // twitch emotes that are yours to send and no global: your subs'
  let mut subs = Set::new();
  for a in native("twitch").iter().filter(|a| !globals.contains(a)) {
    subs.insert(w.emote(a)?.name.as_str().into(), emote(&w, a)?);
  }
  emotes.set_subs(subs);
  let (leg, chan) = match str_of(s, "room") {
    None => (None, ""),
    Some(id) => {
      let (p, ch) = id.split_once(':').ok_or("room id")?;
      let r = obj(&raw["rooms"][id], id)?;
      let feed = match p {
        "kick" => Feed::Kick,
        "youtube" => Feed::Youtube,
        _ => Feed::Twitch,
      };
      if !stage_owner(&w, &mut emotes, feed, ch, &rng.shuffled(&strs(r.get("owner"))))? {
        return Err("two of one name in a streamer's set".into());
      }
      let third = strs(r.get("third"));
      // a room still loading has no sets yet: the box reads without them
      if r.get("loaded").and_then(Value::as_bool) != Some(false) {
        let mut sets = Vec::new();
        for (p, set) in sets_of(&w, &rng.shuffled(&third))?.ok_or("two of one name in one provider")? {
          sets.push((provider(&p).ok_or("a third-party list holds an unknown provider")?, set));
        }
        stage_third(&mut emotes, feed, ch, sets);
      }
      if p == "kick" {
        // the app's one set for a kick channel: the channel's free emotes and kick's globals
        let mut set = Set::new();
        for a in strs(r.get("native")).iter().chain(&native("kick")) {
          set.insert(w.emote(a)?.name.as_str().into(), emote(&w, a)?);
        }
        emotes.set_kick(ch, set);
        emotes.route_kick([(ch, ch)]);
        // a kick emote the law ranks as yours, over a third-party emote of its name in the room
        let froms = expect.get("from").and_then(Value::as_object);
        let mine = |word: &str| froms.and_then(|f| f.get(word)).and_then(Value::as_str) == Some("native");
        let clash = |word: &str| third.iter().any(|a| w.emote(a).is_ok_and(|e| e.name == word));
        if want.iter().any(|(word, _)| mine(word) && clash(word)) {
          return Ok(Err(Cannot::KickOwn));
        }
      }
      (Some(feed), ch)
    }
  };
  // you: your heatsync emotes and your 7tv personal set, the winners of each name. in the device world your emotes are
  // the ones kept on this device (a name of your own, the picture's own name behind it), at the addresses the
  // vectors give them; an entry that is another alias of a picture the list holds shows the same picture
  let named = |e: &Em| w.alias(Some(e)).as_str().map(String::from).ok_or("alias");
  let device = str_of(c, "world") == Some("device");
  let mut kept = Vec::new();
  let inv = law::build_index(&w.list(&mut rng, me.get("inventory"))?, None);
  if device {
    for e in inv.values() {
      let own = match e.pic.as_ref().and_then(|k| w.alias_of.get(k).cloned()) {
        Some(a) => a,
        None => named(e)?,
      };
      let real = e.real.clone().unwrap_or_else(|| e.name.clone());
      let entry = Entry {
        p: Prov::parse(&e.p).ok_or("device provider")?,
        id: e.id.clone(),
        a: (real != e.name).then(|| e.name.clone()),
        n: real,
        z: e.zw,
      };
      kept.push((entry, url(&own)));
    }
  }
  let yours = Yours::staged(kept);
  let pers = law::build_index(&w.list(&mut rng, me.get("personal"))?, None);
  let mut rows = Vec::new();
  for e in inv.values().filter(|_| !device) {
    rows.push(json!({"custom_name": e.name, "url": url(&named(e)?), "width": 32, "height": 32,
      "zero_width": e.zw, "added_at": "2026-10-30T22:26:51.099Z"}));
  }
  senders.lookup(SENDER, "x", TS);
  senders.put(SENDER, parse_set(&Value::Array(rows)));
  let mut set = Set::new();
  for e in pers.values() {
    set.insert(e.name.as_str().into(), emote(&w, &named(e)?)?);
  }
  personal.apply(Ev::Grant { users: vec![SENDER], set: "SET".into() });
  personal.apply(Ev::Set("SET".into(), set));
  // the picks made in this draft
  let mut picks = Registry::default();
  if let Some(p) = s.get("picks").and_then(Value::as_object) {
    for (word, a) in p {
      let a = a.as_str().ok_or("pick alias")?;
      let em = w.emote(a)?;
      // a pick carries the provider of the emote it was made from: a platform's own is never a pick it can ship
      let provider = ["twitch", "kick", "youtube"].into_iter().find(|p| *p == em.p).unwrap_or("7tv");
      picks.put(word, Some(Rec { url: url(a).into(), zero_width: em.zw, provider }));
    }
  }
  let text = match s.get("textRepeat") {
    Some(r) => {
      vec![r[0].as_str().ok_or("textRepeat word")?; r[1].as_u64().ok_or("textRepeat count")? as usize].join(" ")
    }
    None => str_of(s, "text").ok_or("step without text")?.to_string(),
  };
  let d = Draft {
    emotes: &emotes,
    senders: &senders,
    personal: &personal,
    yours: &yours,
    me: Some(SENDER),
    inventory: true,
    leg,
    legs: leg.into_iter().collect(),
    chan,
    now: TS,
    fold: s.get("fold").and_then(Value::as_bool) == Some(true),
    variants: None,
    season: None,
  };
  // what ships: the picks `Draft::told` lets out are the law's refs for those words, and a word the law says is
  // text (`from` null) or the platform's own (`native`) is never one of them
  let refs = obj(&expect["refs"], "refs")?;
  let from = expect.get("from").and_then(Value::as_object);
  for (name, rec) in d.told(&Blocked::default(), &text, &picks) {
    TOLD.fetch_add(1, Ordering::Relaxed);
    let law_from = from.and_then(|f| f.get(&*name)).and_then(Value::as_str);
    let ok = refs.get(&*name).and_then(Value::as_str) == Some(&*alias(&rec.url)) && !matches!(law_from, Some("native"));
    if !ok {
      return Err(format!("{name} ships as a pick, the law says refs {:?} from {law_from:?}", refs.get(&*name)));
    }
  }
  // no room (a dm, a post): the refs the line carries are the law's, word for word. counted, so a loop that never
  // reached one cannot pass
  if leg.is_none() && str_of(s, "room").is_none() {
    let mut want: Vec<(String, String)> =
      refs.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect();
    let mut have: Vec<(String, String)> = d
      .refs(&Blocked::default(), &text, &picks)
      .into_iter()
      .map(|(name, url, _)| (name.to_string(), alias(&url)))
      .collect();
    want.sort();
    have.sort();
    ROOMLESS.fetch_add(1, Ordering::Relaxed);
    if want != have {
      return Err(format!("roomless refs: the law says {want:?}, the line carries {have:?}"));
    }
  }
  let got: Chips = text
    .split(law::is_space)
    .filter_map(|word| d.word(Some(&picks), word).map(|(f, _)| (word.to_owned(), alias(&f.0))))
    .collect();
  // what the line ships: the law's own text and the names it used
  if let Some(sent) = expect.get("sent").and_then(Value::as_str) {
    let shipped = d.ship(&Blocked::default(), &text, &picks);
    if shipped.text != sent {
      return Err(format!("the line ships {:?}, the law says {sent:?}", shipped.text));
    }
    let used: Vec<String> = strs(expect.get("used"));
    if shipped.used != used {
      return Err(format!("the line used {:?}, the law says {used:?}", shipped.used));
    }
    SHIPPED.fetch_add(1, Ordering::Relaxed);
    // the law's own text agrees: a chip the box draws that the law refuses (a real name another picture took) is the
    // one thing left to differ
    if got != want {
      return Ok(Err(Cannot::Refused));
    }
  }
  Ok(Ok((got, want)))
}

#[test]
fn the_box_agrees_with_the_law_on_every_send_step_it_can_say() {
  let f = file();
  let (mut said, mut cannot, mut failed) = (0, HashMap::<Cannot, usize>::new(), Vec::new());
  for c in f["cases"].as_array().unwrap().iter().filter(|c| c["kind"] == "session") {
    let c = c.as_object().unwrap();
    for (i, s) in c["steps"].as_array().unwrap().iter().enumerate() {
      let s = s.as_object().unwrap();
      for seed in SHUFFLES {
        match step(&f, c, s, seed) {
          Ok(Err(why)) => {
            *cannot.entry(why).or_default() += 1;
            break;
          }
          Ok(Ok((got, want))) if got == want => {}
          Ok(Ok((got, want))) => {
            failed.push(format!("{} step {i} (shuffle {seed})\n  want {want:?}\n  got  {got:?}", c["name"]));
            break;
          }
          Err(e) => {
            failed.push(format!("{} step {i}: {e}", c["name"]));
            break;
          }
        }
        if seed == SHUFFLES[SHUFFLES.len() - 1] {
          said += 1;
        }
      }
    }
  }
  let mut why: Vec<(String, usize)> = cannot.iter().map(|(k, n)| (format!("{k:?}"), *n)).collect();
  why.sort();
  println!("the box: {said} send steps agree under every shuffle; cannot say: {why:?}");
  assert!(failed.is_empty(), "{} step(s) differ:\n{}", failed.len(), failed.join("\n"));
  // exact, so a quietly shrinking set fails. each reason is a gap with a name: closing one moves its
  // steps into `said`
  let n = |k| cannot.get(&k).copied().unwrap_or(0);
  let split =
    (said, n(Cannot::Edit), n(Cannot::HsGlobal), n(Cannot::KickOwn), n(Cannot::KickOverflow), n(Cannot::Refused));
  assert_eq!(split, (43, 9, 0, 1, 1, 5), "the sending split moved");
  assert!(SHIPPED.load(Ordering::Relaxed) > 0, "no step compared a shipped text: the rewrite check saw nothing");
  assert!(ROOMLESS.load(Ordering::Relaxed) > 0, "no roomless step reached: the refs check saw nothing");
  assert!(TOLD.load(Ordering::Relaxed) > 0, "no step let a pick ship: the send check saw nothing");
}
