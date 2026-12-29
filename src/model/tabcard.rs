// the card a channel tab shows when the pointer rests on it (the site's tab live card, tab-live-card.js): for each live
// channel the tab reads its picture, title, category, viewers and uptime, one block per leg in the tab's order; the
// legs that are not live are one dim line, with what they last said. the words come from one lookup per leg
// (`/api/live/info`, twitch's own page for uptime), kept a minute: a hover asks only when what it holds is older.
// pure: no ui, no net
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::following::{compact, uptime};
use super::message::Platform;
use super::{ident, status};
use crate::images::url;

// the pointer rests this long on a tab before its card comes up (the site: 350ms)
pub const DELAY: Duration = Duration::from_millis(350);
// ...and this long when a card was up a moment ago: moving from tab to tab reads them one after another
pub const WARM: Duration = Duration::from_millis(80);
const WARM_WINDOW: Duration = Duration::from_millis(600);
// what a leg's lookup is kept for, how long an ask is waited on, and how soon a failed one is asked again
const FRESH: Duration = Duration::from_secs(60);
const WAIT: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_secs(10);
// legs kept (open tabs are few; a hostile name list cannot grow it), pictures kept decoded
const MAX_LEGS: usize = 64;
pub const MAX_THUMBS: usize = 6;
const MAX_URL: usize = 512;
const MAX_VIEWERS: u64 = 100_000_000;
// twitch redraws a channel's preview every few minutes under one address: the picture asked for is of this window
const THUMB_WINDOW_MS: i64 = 300_000;

// where the pointer stands, and what the card does about it. a card is asked of one tab at a time
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
  Off,
  // resting on the tab, the card due at
  Wait(usize, Instant),
  Show(usize),
  // the card was sent away (a click, a key, a scroll): it stays away until the pointer has left the tab
  Held(usize),
}

pub struct Dwell {
  stand: Stand,
  // a card was up until this long ago: the next tab's card does not wait the whole delay
  warm_until: Option<Instant>,
}

impl Default for Dwell {
  fn default() -> Self {
    Dwell { stand: Stand::Off, warm_until: None }
  }
}

impl Dwell {
  // the pointer is on this tab (None: on no tab that has a card)
  pub fn over(&mut self, tab: Option<usize>, now: Instant) {
    match (self.stand, tab) {
      (Stand::Wait(a, _) | Stand::Show(a) | Stand::Held(a), Some(b)) if a == b => {}
      (Stand::Off, None) | (Stand::Held(_), None) => self.stand = Stand::Off,
      (s, None) => {
        self.closed(s, now);
        self.stand = Stand::Off;
      }
      (s, Some(b)) => {
        self.closed(s, now);
        let wait = if self.warm_until.is_some_and(|t| now < t) { WARM } else { DELAY };
        self.stand = Stand::Wait(b, now + wait);
      }
    }
  }

  fn closed(&mut self, was: Stand, now: Instant) {
    if matches!(was, Stand::Show(_)) {
      self.warm_until = Some(now + WARM_WINDOW);
    }
  }

  // the card is sent away: a click, a key, a scroll, a menu opening
  pub fn cancel(&mut self, now: Instant) {
    match self.stand {
      Stand::Wait(a, _) | Stand::Show(a) => {
        self.closed(self.stand, now);
        self.stand = Stand::Held(a);
      }
      Stand::Held(_) | Stand::Off => {}
    }
  }

  // when the card is due; None = nothing waits
  pub fn due(&self) -> Option<Instant> {
    match self.stand {
      Stand::Wait(_, at) => Some(at),
      _ => None,
    }
  }

  // the clock reached the due time: true when the card just came up
  pub fn tick(&mut self, now: Instant) -> bool {
    match self.stand {
      Stand::Wait(a, at) if now >= at => {
        self.stand = Stand::Show(a);
        true
      }
      _ => false,
    }
  }

  // the tab whose card is up
  pub fn shown(&self) -> Option<usize> {
    match self.stand {
      Stand::Show(a) => Some(a),
      _ => None,
    }
  }
}

// a small least-recently-used list: `put` hands back what it pushed out, so the caller can let that go
pub struct Lru<K, V> {
  cap: usize,
  items: Vec<(K, V)>,
}

impl<K: PartialEq, V: Copy> Lru<K, V> {
  pub fn new(cap: usize) -> Self {
    Lru { cap: cap.max(1), items: Vec::new() }
  }

  // the value, now the newest
  pub fn get(&mut self, k: &K) -> Option<V> {
    let i = self.items.iter().position(|(x, _)| x == k)?;
    let it = self.items.remove(i);
    let v = it.1;
    self.items.push(it);
    Some(v)
  }

  pub fn put(&mut self, k: K, v: V) -> Vec<V> {
    if let Some(i) = self.items.iter().position(|(x, _)| *x == k) {
      self.items.remove(i);
    }
    self.items.push((k, v));
    let over = self.items.len().saturating_sub(self.cap);
    self.items.drain(..over).map(|(_, v)| v).collect()
  }

  #[cfg(test)]
  pub fn len(&self) -> usize {
    self.items.len()
  }
}

// what one leg's lookup said
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
  pub live: bool,
  pub name: Box<str>,
  pub viewers: u64,
  // when the stream began (ms), where the lookup knows it
  pub since: Option<i64>,
  pub title: Box<str>,
  pub game: Box<str>,
  // the live preview picture: an allowlisted https address
  pub thumb: Option<Box<str>>,
}

fn text(v: &Value, key: &str, max: usize) -> Box<str> {
  v.get(key).and_then(Value::as_str).map(|s| crate::util::one_line(s, max).into()).unwrap_or_default()
}

// a picture address the answer names: https, an allowlisted host, bounded; anything else is no picture
fn picture(v: Option<&str>) -> Option<Box<str>> {
  v.filter(|u| u.len() <= MAX_URL && url::allowed(u)).map(Into::into)
}

// heatsync's `/api/live/info`. None = not an answer; a channel it does not know reads as one that is not live
pub fn parse(v: &Value) -> Option<Info> {
  v.is_object().then_some(())?;
  let live =
    v.get("isLive").and_then(Value::as_bool) == Some(true) && v.get("exists").and_then(Value::as_bool) != Some(false);
  let viewers = v.get("viewerCount").and_then(Value::as_u64).unwrap_or(0).min(MAX_VIEWERS);
  Some(Info {
    live,
    name: text(v, "displayName", 40),
    viewers: if live { viewers } else { 0 },
    since: None,
    title: text(v, "title", 140),
    game: text(v, "gameName", 80),
    thumb: if live { picture(v.get("thumbnailUrl").and_then(Value::as_str)) } else { None },
  })
}

// twitch's preview of a live channel (the template its own pages use), 320x180
pub fn twitch_thumb(login: &str, now_ms: i64) -> Option<Box<str>> {
  ident::twitch_login(login).then(|| {
    let win = now_ms.max(0) / THUMB_WINDOW_MS;
    format!("https://static-cdn.jtvnw.net/previews-ttv/live_user_{}-320x180.jpg?t={win}", login.to_ascii_lowercase())
      .into()
  })
}

// twitch's own page for a channel (what /status reads) as a card's words: it knows when the stream began
pub fn from_status(login: &str, s: &status::Info, now_ms: i64) -> Info {
  let live = s.live.is_some();
  Info {
    live,
    name: s.name.clone(),
    viewers: s.live.map_or(0, |l| l.0.min(MAX_VIEWERS)),
    since: s.live.map(|l| l.1).filter(|t| *t > 0 && *t <= now_ms),
    title: s.title.clone(),
    game: s.game.clone(),
    thumb: if live { twitch_thumb(login, now_ms) } else { None },
  }
}

// the title and category a leg was last seen on while live, kept for when it is not
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
  pub title: Box<str>,
  pub game: Box<str>,
}

struct Entry {
  // not asked again before this (a fresh answer, an ask in flight, a failure's backoff)
  until: Instant,
  info: Option<Info>,
  seen: Seen,
}

// what each leg last said, by platform and channel
#[derive(Default)]
pub struct Cache {
  by: HashMap<(Platform, Box<str>), Entry>,
}

fn key(p: Platform, k: &str) -> (Platform, Box<str>) {
  (p, k.trim_start_matches('@').to_ascii_lowercase().into())
}

impl Cache {
  // true = ask now (and the ask is marked, so a second hover does not ask again while it is out)
  pub fn want(&mut self, p: Platform, k: &str, now: Instant) -> bool {
    let k = key(p, k);
    if self.by.get(&k).is_some_and(|e| now < e.until) {
      return false;
    }
    if self.by.len() >= MAX_LEGS && !self.by.contains_key(&k) {
      let old = self.by.iter().min_by_key(|(_, e)| e.until).map(|(k, _)| k.clone());
      if let Some(o) = old {
        self.by.remove(&o);
      }
    }
    let e = self.by.entry(k).or_insert(Entry { until: now, info: None, seen: Seen::default() });
    e.until = now + WAIT;
    true
  }

  // an answer (None: the lookup failed, what was held stays and the ask comes again soon)
  pub fn put(&mut self, p: Platform, k: &str, info: Option<Info>, now: Instant) {
    let k = key(p, k);
    let Some(e) = self.by.get_mut(&k) else { return };
    match info {
      Some(i) => {
        e.until = now + FRESH;
        if i.live && (!i.title.is_empty() || !i.game.is_empty()) {
          e.seen = Seen { title: i.title.clone(), game: i.game.clone() };
        }
        e.info = Some(i);
      }
      None => e.until = now + RETRY,
    }
  }

  fn get(&self, p: Platform, k: &str) -> Option<&Entry> {
    self.by.get(&key(p, k))
  }
}

// one leg of the tab, as the card is built from it
pub struct LegIn<'a> {
  pub platform: Platform,
  pub key: &'a str,
}

// one live leg's block
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
  pub platform: Platform,
  pub name: String,
  pub title: String,
  pub game: String,
  // `1.2k watching · 3h12m`
  pub meta: String,
  pub thumb: Option<Box<str>>,
}

// the card: live blocks in the tab's order, then the legs that are not live as one line (`off`: their platforms) with
// what they last said (`last`). `state` says why a card has no block at all
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
  pub name: String,
  pub live: Vec<Block>,
  pub off: Vec<Platform>,
  pub last: String,
  pub state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
  // at least one leg is live, or every leg answered not live
  Known,
  // nothing has answered yet
  Loading,
  // asked, and nothing answered
  Unknown,
}

// `watching` words the viewer count ("1.2k watching")
pub fn build(
  name: &str,
  legs: &[LegIn],
  cache: &Cache,
  since: &dyn Fn(Platform, &str) -> Option<i64>,
  now_ms: i64,
  watching: &dyn Fn(&str) -> String,
) -> Card {
  let mut card =
    Card { name: name.into(), live: Vec::new(), off: Vec::new(), last: String::new(), state: State::Loading };
  let mut answered = false;
  let mut asked = false;
  for l in legs {
    let Some(e) = cache.get(l.platform, l.key) else { continue };
    asked = true;
    let Some(i) = &e.info else { continue };
    answered = true;
    if i.live {
      let mut meta = Vec::new();
      if i.viewers > 0 {
        meta.push(watching(&compact(i.viewers)));
      }
      meta.extend(uptime(now_ms, i.since.or_else(|| since(l.platform, l.key))));
      let head = if i.name.is_empty() { l.key.trim_start_matches('@') } else { &i.name };
      card.live.push(Block {
        platform: l.platform,
        name: head.to_owned(),
        title: i.title.to_string(),
        game: i.game.to_string(),
        meta: meta.join(" · "),
        thumb: i.thumb.clone(),
      });
    } else {
      card.off.push(l.platform);
      if card.last.is_empty() {
        let title = if i.title.is_empty() { &e.seen.title } else { &i.title };
        let seen = [
          (!title.is_empty()).then(|| format!("\"{title}\"")),
          (!e.seen.game.is_empty()).then(|| e.seen.game.to_string()),
        ];
        card.last = seen.into_iter().flatten().collect::<Vec<_>>().join(" · ");
      }
    }
  }
  card.state = match (answered, asked) {
    (true, _) => State::Known,
    (false, true) => State::Unknown,
    (false, false) => State::Loading,
  };
  card
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn at(s: u64) -> Instant {
    static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *BASE.get_or_init(Instant::now) + Duration::from_secs(s)
  }

  fn live(name: &str, viewers: u64, title: &str, game: &str) -> Info {
    Info {
      live: true,
      name: name.into(),
      viewers,
      since: None,
      title: title.into(),
      game: game.into(),
      thumb: Some("https://static-cdn.jtvnw.net/previews-ttv/live_user_x-320x180.jpg".into()),
    }
  }

  fn off(title: &str) -> Info {
    Info { title: title.into(), ..Info::default() }
  }

  fn filled(rows: &[(Platform, &str, Option<Info>)]) -> Cache {
    let mut c = Cache::default();
    for (p, k, i) in rows {
      assert!(c.want(*p, k, at(0)));
      c.put(*p, k, i.clone(), at(0));
    }
    c
  }

  fn card(c: &Cache, legs: &[(Platform, &str)]) -> Card {
    let legs: Vec<LegIn> = legs.iter().map(|(p, k)| LegIn { platform: *p, key: k }).collect();
    build("kripp", &legs, c, &|_, _| None, 1_000_000_000_000, &|n| format!("{n} watching"))
  }

  #[test]
  fn one_live_channel_is_one_block_with_its_words() {
    let mut i = live("Kripp", 12_345, "ranked", "Chess");
    i.since = Some(1_000_000_000_000 - 3 * 3_600_000 - 12 * 60_000);
    let c = filled(&[(Platform::Twitch, "kripp", Some(i))]);
    let k = card(&c, &[(Platform::Twitch, "kripp")]);
    assert_eq!(k.state, State::Known);
    assert!(k.off.is_empty() && k.last.is_empty());
    assert_eq!(k.live.len(), 1);
    let b = &k.live[0];
    assert_eq!(
      (b.platform, b.name.as_str(), b.title.as_str(), b.game.as_str()),
      (Platform::Twitch, "Kripp", "ranked", "Chess")
    );
    assert_eq!(b.meta, "12k watching · 3h12m");
    assert!(b.thumb.is_some());
  }

  #[test]
  fn a_merged_tab_has_one_block_per_live_leg_in_its_order_and_one_line_for_the_rest() {
    let c = filled(&[
      (Platform::Twitch, "kripp", Some(live("Kripp", 900, "t twitch", "Chess"))),
      (Platform::Kick, "kripp", Some(off("kick's last title"))),
      (Platform::Youtube, "@kripp", Some(live("", 40, "t yt", ""))),
    ]);
    let k = card(&c, &[(Platform::Twitch, "kripp"), (Platform::Kick, "kripp"), (Platform::Youtube, "@kripp")]);
    let order: Vec<_> = k.live.iter().map(|b| (b.platform, b.title.as_str())).collect();
    assert_eq!(order, [(Platform::Twitch, "t twitch"), (Platform::Youtube, "t yt")]);
    // a youtube block with no display name is named by its handle, no `@`
    assert_eq!(k.live[1].name, "kripp");
    assert_eq!(k.live[1].meta, "40 watching");
    assert_eq!(k.off, [Platform::Kick]);
    assert_eq!(k.last, "\"kick's last title\"");
  }

  #[test]
  fn not_live_at_all_is_the_name_offline_and_what_it_last_said() {
    // seen live before, offline now: the title and category it had come from what was kept
    let mut c = filled(&[(Platform::Twitch, "kripp", Some(live("Kripp", 5, "ranked", "Chess")))]);
    c.put(Platform::Twitch, "kripp", Some(off("")), at(100));
    let k = card(&c, &[(Platform::Twitch, "kripp")]);
    assert!(k.live.is_empty());
    assert_eq!(k.off, [Platform::Twitch]);
    assert_eq!(k.last, "\"ranked\" · Chess");
    assert_eq!(k.state, State::Known);
    // never seen live and no title: nothing to say after "offline"
    let c = filled(&[(Platform::Kick, "x", Some(off("")))]);
    assert_eq!(card(&c, &[(Platform::Kick, "x")]).last, "");
  }

  #[test]
  fn unknown_is_loading_before_an_ask_and_unknown_after_one_with_no_answer() {
    let mut c = Cache::default();
    assert_eq!(card(&c, &[(Platform::Twitch, "a")]).state, State::Loading);
    assert!(c.want(Platform::Twitch, "a", at(0)));
    assert_eq!(card(&c, &[(Platform::Twitch, "a")]).state, State::Unknown);
    c.put(Platform::Twitch, "a", Some(off("")), at(1));
    assert_eq!(card(&c, &[(Platform::Twitch, "a")]).state, State::Known);
    // the followed list's start time stands in for a lookup that has none
    let c = filled(&[(Platform::Kick, "a", Some(live("A", 3, "t", "g")))]);
    let legs = [LegIn { platform: Platform::Kick, key: "a" }];
    let k = build("a", &legs, &c, &|_, _| Some(1_000_000_000_000 - 90_000), 1_000_000_000_000, &|n| format!("{n} w"));
    assert_eq!(k.live[0].meta, "3 w · 1m");
  }

  #[test]
  fn a_leg_is_asked_again_only_when_what_it_holds_is_older_than_a_minute() {
    let mut c = Cache::default();
    assert!(c.want(Platform::Twitch, "A", at(0)), "cold: ask");
    assert!(!c.want(Platform::Twitch, "a", at(5)), "an ask in flight is waited on, whatever the case");
    c.put(Platform::Twitch, "a", Some(off("")), at(6));
    assert!(!c.want(Platform::Twitch, "a", at(60)), "fresh");
    assert!(c.want(Platform::Twitch, "a", at(66)), "stale: ask");
    // a lookup that failed is asked again soon, and what was held stays
    c.put(Platform::Twitch, "a", None, at(67));
    assert!(!c.want(Platform::Twitch, "a", at(70)));
    assert!(c.want(Platform::Twitch, "a", at(78)));
    assert_eq!(card(&c, &[(Platform::Twitch, "a")]).state, State::Known);
    assert!(c.want(Platform::Kick, "a", at(70)), "another platform is another channel");
  }

  #[test]
  fn the_cache_holds_a_bounded_number_of_legs() {
    let mut c = Cache::default();
    for i in 0..MAX_LEGS + 20 {
      c.want(Platform::Twitch, &format!("c{i}"), at(i as u64));
    }
    assert_eq!(c.by.len(), MAX_LEGS);
  }

  #[test]
  fn the_server_answer_is_read_bounded_and_its_picture_checked() {
    let v = json!({"isLive": true, "exists": true, "viewerCount": 1234, "title": "a\ntitle", "gameName": "Chess",
      "displayName": "Kripp", "thumbnailUrl": "https://images.kick.com/video_thumbnails/x/720.webp"});
    let i = parse(&v).unwrap();
    assert_eq!((i.live, i.viewers, &*i.title, &*i.game, &*i.name), (true, 1234, "a title", "Chess", "Kripp"));
    assert_eq!(i.thumb.as_deref(), Some("https://images.kick.com/video_thumbnails/x/720.webp"));
    // a picture from anywhere else, or not https, is no picture
    for bad in ["https://evil.example/x.jpg", "http://static-cdn.jtvnw.net/x.jpg", "https://kick.com:@evil.com/x.jpg"] {
      assert_eq!(parse(&json!({"isLive": true, "thumbnailUrl": bad})).unwrap().thumb, None, "{bad}");
    }
    // not live, or a channel it does not know, is just not live; junk is no answer
    assert!(!parse(&json!({"isLive": false, "viewerCount": 9})).unwrap().live);
    assert!(!parse(&json!({"isLive": true, "exists": false})).unwrap().live);
    assert_eq!(parse(&json!([1])), None);
    assert_eq!(parse(&json!({"isLive": true, "viewerCount": 9_999_999_999_999u64})).unwrap().viewers, MAX_VIEWERS);
  }

  #[test]
  fn twitchs_own_page_gives_the_uptime_and_the_preview_of_its_time_window() {
    let s = status::Info {
      name: "Kripp".into(),
      live: Some((77, 1_000_000)),
      title: "t".into(),
      game: "g".into(),
      lang: "en".into(),
    };
    let i = from_status("Kripp", &s, 2_000_000);
    assert_eq!((i.viewers, i.since), (77, Some(1_000_000)));
    assert_eq!(i.thumb.as_deref(), Some("https://static-cdn.jtvnw.net/previews-ttv/live_user_kripp-320x180.jpg?t=6"));
    // the picture's address changes with each window, so a cached one is never older than it
    assert_ne!(twitch_thumb("kripp", 2_000_000), twitch_thumb("kripp", 2_000_000 + THUMB_WINDOW_MS));
    assert_eq!(twitch_thumb("a/b", 0), None);
    let gone = from_status("kripp", &status::Info { live: None, ..s.clone() }, 2_000_000);
    assert!(!gone.live && gone.thumb.is_none());
    // a start time in the future is no start time
    assert_eq!(from_status("kripp", &status::Info { live: Some((1, 9_000_000)), ..s }, 2_000_000).since, None);
  }

  #[test]
  fn the_card_waits_the_delay_and_a_move_inside_a_tab_does_not_start_it_over() {
    let mut d = Dwell::default();
    d.over(Some(2), at(0));
    assert_eq!(d.due(), Some(at(0) + DELAY));
    assert!(!d.tick(at(0) + DELAY - Duration::from_millis(1)));
    // the pointer moves within the tab: the same wait
    d.over(Some(2), at(0) + Duration::from_millis(200));
    assert_eq!(d.due(), Some(at(0) + DELAY));
    assert!(d.tick(at(0) + DELAY));
    assert_eq!((d.shown(), d.due()), (Some(2), None));
    assert!(!d.tick(at(5)), "up already: nothing comes up twice");
    // leaving takes it down
    d.over(None, at(6));
    assert_eq!(d.shown(), None);
  }

  #[test]
  fn sweeping_across_tabs_shows_nothing_and_a_card_just_closed_makes_the_next_quick() {
    let mut d = Dwell::default();
    for (i, ms) in [0u64, 60, 120, 180].into_iter().enumerate() {
      d.over(Some(i), at(0) + Duration::from_millis(ms));
      assert_eq!(d.shown(), None);
    }
    // the last tab's wait is its own: from the moment the pointer reached it
    assert_eq!(d.due(), Some(at(0) + Duration::from_millis(180) + DELAY));
    assert!(d.tick(at(1)));
    // from one tab's card to the next
    d.over(Some(7), at(2));
    assert_eq!((d.shown(), d.due()), (None, Some(at(2) + WARM)));
    // long after, it is the whole delay again
    d.tick(at(3));
    d.over(None, at(10));
    d.over(Some(1), at(20));
    assert_eq!(d.due(), Some(at(20) + DELAY));
  }

  #[test]
  fn a_click_sends_the_card_away_until_the_pointer_has_left_the_tab() {
    let mut d = Dwell::default();
    d.over(Some(3), at(0));
    d.tick(at(1));
    d.cancel(at(2));
    assert_eq!((d.shown(), d.due()), (None, None));
    d.over(Some(3), at(3));
    assert_eq!((d.shown(), d.due()), (None, None), "still on the tab: it does not come back");
    d.over(None, at(4));
    d.over(Some(3), at(5));
    assert!(d.due().is_some(), "left and came back: a new card");
    // cancelling while waiting also holds
    d.cancel(at(5));
    assert_eq!(d.due(), None);
    // nothing to cancel is nothing
    let mut e = Dwell::default();
    e.cancel(at(0));
    assert_eq!(e.due(), None);
  }

  #[test]
  fn the_picture_list_is_bounded_and_hands_back_what_it_drops() {
    let mut l: Lru<&str, u32> = Lru::new(3);
    assert!(l.put("a", 1).is_empty() && l.put("b", 2).is_empty() && l.put("c", 3).is_empty());
    // a read makes it the newest: b is now the oldest
    assert_eq!(l.get(&"a"), Some(1));
    assert_eq!(l.put("d", 4), [2]);
    assert_eq!(l.get(&"b"), None);
    // the same key again replaces, never doubles
    assert!(l.put("d", 5).is_empty());
    assert_eq!(l.len(), 3);
    assert_eq!(l.get(&"d"), Some(5));
    assert_eq!(l.put("e", 6), [3]);
    assert_eq!(l.put("f", 7), [1]);
  }
}
