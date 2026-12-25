// tab-complete's remote leg (ext input.js fetchRemoteEmoteMatches): when the local pools run out, heatsync's emote
// search (7tv, ffz and bttv, ranked by how many channels carry each) is asked and its answer appended to the cycle. a hit
// is only ever a candidate in the box; stepped onto, it is the draft's pick (`Registry`): the sent line vouches it
// to the room and adds it to your heatsync inventory. every response is hostile: names, ids, urls and flags are
// checked here, and a result the viewer's switches hide (or one that says nothing of its flags) is never offered
use crate::i18n::t;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::complete::Pick;
use crate::heatsync::content::emote_hidden;
use crate::images::url::allowed;

// results kept per provider out of one answer (the route's merged list is 300; one provider's is about that)
pub const PAGE: usize = 300;
// start asking this many picks before the end of the cycle
pub const LOOKAHEAD: usize = 5;
// the whole cycle, locals included
pub const MAX_MATCHES: usize = 1000;
// all-duplicate pages chased per trigger before giving up on it
pub const CHASE: u8 = 4;
// pages asked of a provider: the route answers one, whatever a parsed page's `more` says (`net/catalog.rs` answers
// nothing for another page, so asking one only ever ended a provider as failed). the paging below stays for the
// day the route has a second page: this is the one number to change
pub const PAGES: u32 = 1;
// picks one draft can hold
pub const REGISTRY_CAP: usize = 300;
// picks one sent line can carry
const MAX_PICKS: usize = 25;
const MIN_NAME: usize = 2;
const MAX_NAME: usize = 64;
// longest search sent to a third party
pub const MAX_QUERY: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
  SevenTv,
  Ffz,
  Bttv,
  // heatsync's own emote directory (the picker's `hs` chip)
  Heatsync,
}

impl Source {
  // the label a vouch carries (heatsync's emote provider names)
  pub fn provider(self) -> &'static str {
    match self {
      Source::SevenTv => "7tv",
      Source::Ffz => "ffz",
      Source::Bttv => "bttv",
      Source::Heatsync => "heatsync",
    }
  }

  fn what(self) -> &'static str {
    match self {
      Source::SevenTv => t("chat1.catalog.7tv"),
      Source::Ffz => t("chat1.catalog.ffz"),
      Source::Bttv => t("chat1.catalog.bttv"),
      Source::Heatsync => t("chat1.catalog.hs"),
    }
  }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
  pub name: Box<str>,
  pub url: Box<str>,
  pub source: Source,
  pub zero_width: bool,
}

// one provider's page: what passed the checks, and whether a next page is worth asking for
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
  pub hits: Vec<Hit>,
  pub more: bool,
}

// the ext's NAME_RE, for what a third party hands us as an emote name
fn clean_name(n: &str) -> bool {
  (MIN_NAME..=MAX_NAME).contains(&n.len())
    && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'-' | b'(' | b')'))
}

fn clean_id(id: &str) -> bool {
  (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

const FFZ_MODS: [&str; 14] = [
  "ffzx",
  "ffzy",
  "ffzw",
  "ffzwide",
  "ffztall",
  "ffzcursed",
  "ffzhyper",
  "ffzrainbow",
  "ffzbounce",
  "ffzjam",
  "ffzslide",
  "ffzarrive",
  "ffzleave",
  "ffzspin",
];

// a word worth searching the catalogs for: 2+ chars, not `@name`, not `:emoji`, not a modifier token
// (`w!`, `h!`, `c!#fff`, `ffzWide`: the grammar is the ext's src/lib/modifiers.js)
pub fn eligible(search: &str) -> bool {
  if search.chars().count() < MIN_NAME || search.len() > MAX_QUERY || search.starts_with(['@', ':']) {
    return false;
  }
  if search.chars().any(|c| c.is_control() || c.is_whitespace()) {
    return false;
  }
  let low = search.to_ascii_lowercase();
  let bang = |s: &str| s.len() == 2 && s.ends_with('!') && b"whxvyzclrps".contains(&s.as_bytes()[0]);
  let tint = low.starts_with("c!#");
  let affixed = low.get(..2).is_some_and(bang) || low.len() >= 2 && low.get(low.len() - 2..).is_some_and(bang);
  !(FFZ_MODS.contains(&low.as_str()) || tint || affixed)
}

// what the picker may search for: 2-50 of `[a-z0-9_\-:.]` (the heatsync route's own rule, so one word fits
// all three providers), lowercased. None = nothing to ask
pub fn picker_query(typed: &str) -> Option<String> {
  let q = typed.trim().to_ascii_lowercase();
  let ok = (MIN_NAME..=MAX_QUERY).contains(&q.len())
    && q.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b':' | b'.'));
  ok.then_some(q)
}

// one provider's rows in heatsync's answer (`results.<p>`), the server's own `merged` ignored. a row is offered only
// when it says what it is flagged as (`cw_cats`, empty when clean; `nsfw`) and the viewer shows all of that: an
// answer from before the route said so offers nothing, never an unchecked picture
fn rows<'a>(v: &'a Value, p: &str) -> impl Iterator<Item = &'a Value> {
  let rows = v.get("results").and_then(|r| r.get(p)).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
  rows.iter().take(PAGE).filter(|e| e.get("cw_cats").is_some_and(Value::is_array) && !emote_hidden(e))
}

fn zero_width(e: &Value) -> bool {
  e.get("zeroWidth").and_then(Value::as_bool) == Some(true)
}

// `GET /api/emote-search` -> `results.7tv[{id, name, zeroWidth, cw_cats, nsfw}]`. the url is built here on 7tv's
// cdn from the id, never read from the answer
pub fn parse_7tv(v: &Value) -> Page {
  let hits = rows(v, "7tv")
    .filter_map(|e| {
      let id = e.get("id")?.as_str().filter(|i| clean_id(i))?;
      let name = e.get("name")?.as_str().filter(|n| clean_name(n))?;
      Some(Hit {
        name: name.into(),
        url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
        source: Source::SevenTv,
        zero_width: zero_width(e),
      })
    })
    .collect();
  Page { hits, more: false }
}

// `results.ffz[{name, url, cw_cats, nsfw}]`, the url the server picked (animated art over the static first frame),
// on the image allowlist
pub fn parse_ffz(v: &Value) -> Page {
  let hits = rows(v, "ffz")
    .filter_map(|e| {
      let name = e.get("name")?.as_str().filter(|n| clean_name(n))?;
      let u = e.get("url")?.as_str()?;
      let url = u.strip_prefix("//").map_or_else(|| u.to_string(), |rest| format!("https://{rest}"));
      allowed(&url).then(|| Hit { name: name.into(), url: url.into(), source: Source::Ffz, zero_width: false })
    })
    .collect();
  Page { hits, more: false }
}

// `results.bttv[{id, name, zeroWidth, cw_cats, nsfw}]`: the catalog's bttv emotes (bttv's own search needs a login the
// app has not got). the url is built here on bttv's cdn from the id (a 24 hex-digit id, bttv's own shape), never
// read from the answer
pub fn parse_bttv(v: &Value) -> Page {
  let hits = rows(v, "bttv")
    .filter_map(|e| {
      let id = e.get("id")?.as_str().filter(|i| i.len() == 24 && i.bytes().all(|b| b.is_ascii_hexdigit()))?;
      let name = e.get("name")?.as_str().filter(|n| clean_name(n))?;
      Some(Hit {
        name: name.into(),
        url: format!("https://cdn.betterttv.net/emote/{id}/1x.webp").into(),
        source: Source::Bttv,
        zero_width: zero_width(e),
      })
    })
    .collect();
  Page { hits, more: false }
}

// `results.hs[{name, url, id, animated, pop, cw_cats, nsfw}]`: heatsync's own uploads. names must be legal emote
// names, urls on the image allowlist
pub fn parse_hs(v: &Value) -> Page {
  let hits = rows(v, "hs")
    .filter_map(|e| {
      let name = e.get("name")?.as_str().filter(|n| n.chars().count() >= MIN_NAME && crate::heatsync::valid_name(n))?;
      let url = e.get("url")?.as_str().filter(|u| allowed(u))?;
      Some(Hit { name: name.into(), url: url.into(), source: Source::Heatsync, zero_width: false })
    })
    .collect();
  Page { hits, more: false }
}

// what the next page asks for
#[derive(Debug, PartialEq)]
pub struct Ask {
  pub page: u32,
  pub stv: bool,
  pub ffz: bool,
  pub bttv: bool,
}

// what one answer did to the cycle
#[derive(Debug, Default, PartialEq)]
pub struct Step {
  pub added: usize,
  // the cycle had no pick and now has: show the first at once
  pub first: bool,
  // nothing new but more to page through: ask again
  pub chase: bool,
}

// what an answer adds to a list: the hits whose name holds `low` (the search, lowercased), one result per name,
// the first to come (the emote law: a look-alike never sits in a list; the picker's search is where another picture
// of a name is picked on purpose). `have` holds the names the list already has (and takes the ones added); `skip`
// vetoes a name that already means something here, and what is blocked. the exact name leads, the rest keep the
// order they came in
pub fn novel(
  low: &str,
  incoming: impl Iterator<Item = Hit>,
  have: &mut HashSet<Box<str>>,
  skip: impl Fn(&str, &str) -> bool,
) -> Vec<Hit> {
  let mut add: Vec<Hit> = Vec::new();
  for h in incoming {
    if !h.name.to_lowercase().contains(low) || have.contains(&h.name) || skip(&h.name, &h.url) {
      continue;
    }
    have.insert(h.name.clone());
    add.push(h);
  }
  add.sort_by_key(|h| !h.name.eq_ignore_ascii_case(low));
  add
}

// a catalog hit as a candidate in a list: nothing is picked by arriving (`Registry`)
pub fn pick_of(h: &Hit) -> Pick {
  Pick { name: h.name.clone(), what: h.source.what(), emote: true, code: None, pic: Some(Rec::of(h)), mark: None }
}

// the catalog leg of one tab cycle
pub struct Cycle {
  pub search: Box<str>,
  // the ask whose answer is wanted; any other answer is stale
  pub epoch: u32,
  pub pending: bool,
  page: u32,
  // pages asked at most (`PAGES`; a test raises it to walk the paging)
  pub pages: u32,
  chased: u8,
  // [7tv, ffz, bttv] have no next page
  ex: [bool; 3],
  maxed: bool,
  // what this cycle added, by its place in the matches: the url and flags a pick needs when it is
  // taken. by place, not name: several emotes can share a name (a channel's IDK and another IDK)
  hits: HashMap<usize, Hit>,
}

impl Cycle {
  pub fn new(search: &str) -> Cycle {
    Cycle {
      search: search.into(),
      epoch: 0,
      pending: false,
      page: 0,
      pages: PAGES,
      chased: 0,
      ex: [false; 3],
      maxed: false,
      hits: HashMap::new(),
    }
  }

  // nothing left to page through (the cycle then wraps like any list)
  pub fn done(&self) -> bool {
    self.maxed || self.ex == [true; 3]
  }

  #[cfg(test)]
  pub fn hit(&self, at: usize) -> Option<&Hit> {
    self.hits.get(&at)
  }

  // the next page, from each provider that has one. None while one is out or when there is no more.
  // `fresh` = a trigger (resets the chase budget), not a chase
  pub fn ask(&mut self, epoch: u32, have: usize, fresh: bool) -> Option<Ask> {
    if have >= MAX_MATCHES {
      self.maxed = true;
    }
    if self.pending || self.done() {
      return None;
    }
    if fresh {
      self.chased = 0;
    }
    self.epoch = epoch;
    self.pending = true;
    self.page += 1;
    Some(Ask { page: self.page, stv: !self.ex[0], ffz: !self.ex[1], bttv: !self.ex[2] })
  }

  // an answer (None = that provider failed or was not asked: it is finished for this search). new picks
  // only ever go on the END of `matches`: what the user already cycled never moves. the first exact
  // name leads the new block. nothing is picked by arriving: a result is the draft's pick only once it
  // is stepped onto. what `skip` vetoes never surfaces (blocked, or a name that already means an emote here)
  pub fn absorb(
    &mut self,
    stv: Option<Page>,
    ffz: Option<Page>,
    bttv: Option<Page>,
    matches: &mut Vec<Pick>,
    skip: impl Fn(&str, &str) -> bool,
  ) -> Step {
    self.pending = false;
    for (i, p) in [&stv, &ffz, &bttv].into_iter().enumerate() {
      if p.as_ref().is_none_or(|p| !p.more) || self.page >= self.pages {
        self.ex[i] = true;
      }
    }
    // the emote provider priority (ext emoteProviderPriority default, the law's order): ffz, 7tv, bttv
    let incoming = ffz.into_iter().chain(stv).chain(bttv).flat_map(|p| p.hits);
    let mut have: HashSet<Box<str>> = self.hits.values().map(|h| h.name.clone()).collect();
    let mut add = novel(&self.search.to_lowercase(), incoming, &mut have, skip);
    let was_empty = matches.is_empty();
    add.truncate(MAX_MATCHES.saturating_sub(matches.len()));
    let added = add.len();
    for h in add {
      matches.push(pick_of(&h));
      self.hits.insert(matches.len() - 1, h);
    }
    if matches.len() >= MAX_MATCHES {
      self.maxed = true;
    }
    let chase = added == 0 && !self.done() && self.chased < CHASE;
    if chase {
      self.chased += 1;
    }
    Step { added, first: was_empty && added > 0, chase }
  }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
  pub url: Box<str>,
  pub zero_width: bool,
  pub provider: &'static str,
}

impl Rec {
  pub fn of(h: &Hit) -> Rec {
    Rec { url: h.url.clone(), zero_width: h.zero_width, provider: h.source.provider() }
  }
}

// the pictures picked on purpose in the message being written (tab, the picker, an emote clicked in chat),
// by name: one meaning per name in a draft (the emote law's send rule 2). a pick belongs to its draft: it
// leaves with the line, and it ends when its word has left the box. the box draws them, the sent line
// vouches them to the room, and one that is not here yet joins your inventory
#[derive(Clone, Default)]
pub struct Registry {
  order: Vec<Box<str>>,
  map: HashMap<Box<str>, Rec>,
  // a pick that is the season's own picture of its name carries the plain copy it stood beside in the offer: what a
  // send saves in its place (never the season's own). none = nothing is saved
  plains: HashMap<Box<str>, Rec>,
}

impl Registry {
  #[cfg(test)]
  pub fn track(&mut self, h: &Hit) {
    self.put(&h.name, Some(Rec::of(h)));
  }

  pub fn get(&self, name: &str) -> Option<&Rec> {
    self.map.get(name)
  }

  // the pick of a word read with the case setting: the spelling that sorts first
  pub fn get_fold(&self, name: &str) -> Option<&Rec> {
    crate::law::fold_best(name, self.map.iter().map(|(k, v)| (&**k, v)))
  }

  pub fn is_empty(&self) -> bool {
    self.map.is_empty()
  }

  // every pick, by name
  pub fn iter(&self) -> impl Iterator<Item = (&str, &Rec)> {
    self.map.iter().map(|(n, r)| (&**n, r))
  }

  // `name` means this picture now (None: it is a hand-typed word again). what it meant before comes back,
  // so a tab step that was only passed can leave the name as it found it
  pub fn put(&mut self, name: &str, rec: Option<Rec>) -> Option<Rec> {
    self.order.retain(|n| &**n != name);
    self.plains.remove(name);
    let Some(rec) = rec else { return self.map.remove(name) };
    self.order.push(name.into());
    let was = self.map.insert(name.into(), rec);
    while self.order.len() > REGISTRY_CAP {
      let old = self.order.remove(0);
      self.map.remove(&old);
      self.plains.remove(&old);
    }
    was
  }

  // the plain copy a season pick of `name` stood beside (set right after the pick is put)
  pub fn set_plain(&mut self, name: &str, plain: Option<Rec>) {
    match plain {
      Some(p) if self.map.contains_key(name) => self.plains.insert(name.into(), p),
      _ => self.plains.remove(name),
    };
  }

  pub fn plain(&self, name: &str) -> Option<&Rec> {
    self.plains.get(name)
  }

  // only the picks `keep` says yes to stay
  pub fn retain(&mut self, mut keep: impl FnMut(&str, &Rec) -> bool) {
    self.map.retain(|n, r| keep(n, r));
    self.order.retain(|n| self.map.contains_key(n));
    self.plains.retain(|n, _| self.map.contains_key(n));
  }

  // a pick whose word is no longer in the box is over: typing the name again is a hand-typed word
  pub fn prune(&mut self, text: &str) {
    if self.map.is_empty() {
      return;
    }
    // `name0` with no pick of its own is the pick of `name`, as an overlay: still that pick's word
    let held = |n: &str| text.split(' ').any(|w| w == n || crate::emotes::overlay_base(w) == Some(n));
    self.map.retain(|n, _| held(n));
    self.order.retain(|n| self.map.contains_key(n));
    self.plains.retain(|n, _| self.map.contains_key(n));
  }

  #[cfg(test)]
  fn len(&self) -> usize {
    self.map.len()
  }

  // the picks a sent line names, in the line's order, each once
  pub fn sent(&self, text: &str) -> Vec<(Box<str>, Rec)> {
    let mut out: Vec<(Box<str>, Rec)> = Vec::new();
    for w in text.split_whitespace() {
      if out.len() >= MAX_PICKS {
        break;
      }
      // the word's own pick, else (a `name0`) the pick of the name it overlays: filed under that name
      let pick = |n: &str| self.map.get(n).map(|rec| (n.into(), rec.clone()));
      let Some((name, rec)): Option<(Box<str>, Rec)> =
        pick(w).or_else(|| crate::emotes::overlay_base(w).and_then(pick))
      else {
        continue;
      };
      if !out.iter().any(|o| o.0 == name) {
        out.push((name, rec));
      }
    }
    out
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn hit(name: &str, source: Source) -> Hit {
    Hit {
      name: name.into(),
      url: format!("https://cdn.7tv.app/emote/{name}/1x.webp").into(),
      source,
      zero_width: false,
    }
  }

  fn page(names: &[&str], more: bool) -> Page {
    Page { hits: names.iter().map(|n| hit(n, Source::Ffz)).collect(), more }
  }

  fn names(m: &[Pick]) -> Vec<&str> {
    m.iter().map(|p| &*p.name).collect()
  }

  #[test]
  fn which_words_are_searched() {
    assert!(eligible("pog") && eligible("Pog:") && eligible("kek-w"));
    assert!(!eligible("p") && !eligible("@bob") && !eligible(":joy") && !eligible(""));
    assert!(!eligible("w!") && !eligible("kappaw!") && !eligible("h!kappa") && !eligible("c!#ff0000"));
    assert!(!eligible("ffzWide") && !eligible("FFZrainbow"));
    assert!(eligible("ffzfoo") && eligible("show") && eligible("kek!"));
    assert!(!eligible(&"a".repeat(MAX_QUERY + 1)) && !eligible("a\u{7}b") && !eligible("a b"));
  }

  fn answer(p: &str, rows: Value) -> Value {
    json!({"results": {p: rows}, "merged": [{"name": "merged", "url": "https://cdn.7tv.app/emote/M/1x.webp", "cw_cats": []}]})
  }

  #[test]
  fn seventv_rows_are_checked_and_the_url_is_ours() {
    crate::heatsync::content::set_shown([]);
    let v = answer(
      "7tv",
      json!([
        {"id": "01ABCXYZ", "name": "Sadge", "zeroWidth": true, "url": "https://evil.example/x.webp", "cw_cats": [], "nsfw": false},
        {"id": "01ABCXYY", "name": "PepeLaugh", "cw_cats": []},
        {"id": "../evil", "name": "Bad", "cw_cats": []},
        {"id": "01ABCXYW", "name": "has space", "cw_cats": []},
        {"id": "01ABCXYV", "name": "x", "cw_cats": []},
        {"id": "01ABCXYU", "name": "a/b", "cw_cats": []},
        {"id": 7, "name": "Num", "cw_cats": []},
        {"name": "NoId", "cw_cats": []},
        "junk", null
      ]),
    );
    let p = parse_7tv(&v);
    let got: Vec<_> = p.hits.iter().map(|h| (&*h.name, &*h.url, h.zero_width)).collect();
    assert_eq!(
      got,
      [
        ("Sadge", "https://cdn.7tv.app/emote/01ABCXYZ/1x.webp", true),
        ("PepeLaugh", "https://cdn.7tv.app/emote/01ABCXYY/1x.webp", false)
      ]
    );
    assert!(!p.more, "the route has one page");
    for junk in [json!(null), json!({}), json!({"results": null}), json!({"results": {"7tv": 5}}), json!([1])] {
      assert_eq!(parse_7tv(&junk), Page::default());
    }
    let many: Vec<_> =
      (0..PAGE + 40).map(|i| json!({"id": format!("I{i}"), "name": format!("Em{i}"), "cw_cats": []})).collect();
    assert_eq!(parse_7tv(&answer("7tv", json!(many))).hits.len(), PAGE, "bounded");
  }

  #[test]
  fn ffz_rows_keep_the_servers_order_and_check_hosts() {
    crate::heatsync::content::set_shown([]);
    let v = answer(
      "ffz",
      json!([
        {"name": "loud", "url": "https://cdn.frankerfacez.com/emote/2/animated/1", "cw_cats": []},
        {"name": "quiet", "url": "//cdn.frankerfacez.com/emote/1/1", "cw_cats": []},
        {"name": "evil", "url": "https://evil.example/x.png", "cw_cats": []},
        {"name": "sneaky", "url": "https://cdn.frankerfacez.com@evil.example/x", "cw_cats": []},
        {"name": "http", "url": "http://cdn.frankerfacez.com/emote/3/1", "cw_cats": []},
        {"name": "js", "url": "javascript:alert(1)", "cw_cats": []},
        {"name": "bad name!", "url": "https://cdn.frankerfacez.com/emote/5/1", "cw_cats": []},
        {"name": "nourl", "cw_cats": []},
        7, null
      ]),
    );
    let p = parse_ffz(&v);
    let got: Vec<_> = p.hits.iter().map(|h| (&*h.name, &*h.url)).collect();
    assert_eq!(
      got,
      [
        ("loud", "https://cdn.frankerfacez.com/emote/2/animated/1"),
        ("quiet", "https://cdn.frankerfacez.com/emote/1/1")
      ]
    );
    for junk in [json!(null), json!({}), json!({"results": {"ffz": "x"}}), json!([])] {
      assert_eq!(parse_ffz(&junk), Page::default());
    }
  }

  // gap: a flagged emote came back from search as an ordinary picture. now a result is offered only when it says what
  // it is flagged as and the viewer shows all of it; one that says nothing is not offered at all
  #[test]
  fn a_flagged_result_is_offered_only_to_a_viewer_who_shows_it() {
    use crate::heatsync::content::{Cat, set_shown};
    let v = json!({"results": {
      "7tv": [
        {"id": "01CLEAN", "name": "Clean", "cw_cats": [], "nsfw": false},
        {"id": "01KK2NC0BQ", "name": "agagao", "cw_cats": ["sexual"], "nsfw": true},
        {"id": "01SEVENTV", "name": "SevenFlag", "cw_cats": [], "nsfw": true},
        {"id": "01F6YS91EG", "name": "JointTime", "cw_cats": ["drugs"], "nsfw": false},
        {"id": "01UNSAID", "name": "Unsaid"},
        {"id": "01NULL", "name": "NullCats", "cw_cats": null},
        {"id": "01NEVER", "name": "Never", "cw_cats": ["self_harm"]},
      ],
      "ffz": [
        {"name": "WHYGOD", "url": "https://cdn.frankerfacez.com/emote/9/1", "cw_cats": ["sexual"]},
        {"name": "FfzOk", "url": "https://cdn.frankerfacez.com/emote/8/1", "cw_cats": []},
      ],
      "hs": [
        {"name": "hsGore", "url": "https://cdn.heatsync.org/e/g.webp", "cw_cats": ["gore"]},
        {"name": "hsOk", "url": "https://cdn.heatsync.org/e/o.webp", "cw_cats": []},
      ]
    }});
    let names = |p: Page| p.hits.into_iter().map(|h| h.name.to_string()).collect::<Vec<_>>();
    set_shown([]);
    assert_eq!(names(parse_7tv(&v)), ["Clean"], "every flag hidden, and a row that says nothing is not offered");
    assert_eq!(names(parse_ffz(&v)), ["FfzOk"]);
    assert_eq!(names(parse_hs(&v)), ["hsOk"]);
    set_shown([(Cat::Sexual, true)]);
    assert_eq!(names(parse_7tv(&v)), ["Clean", "agagao", "SevenFlag"]);
    assert_eq!(names(parse_ffz(&v)), ["WHYGOD", "FfzOk"]);
    set_shown([
      (Cat::Sexual, true),
      (Cat::Violence, true),
      (Cat::Weapons, true),
      (Cat::Drugs, true),
      (Cat::Hate, true),
    ]);
    assert_eq!(names(parse_7tv(&v)), ["Clean", "agagao", "SevenFlag", "JointTime"], "never what nobody opts in to");
    assert_eq!(names(parse_hs(&v)), ["hsGore", "hsOk"]);
    set_shown([]);
  }

  #[test]
  fn picker_queries_follow_the_routes_rule() {
    assert_eq!(picker_query(" KEKw ").as_deref(), Some("kekw"));
    assert_eq!(picker_query("a_b-c:d.e").as_deref(), Some("a_b-c:d.e"));
    for bad in ["", "k", "a b", "kek!", "@bob", "a\u{7}b", "é", &"a".repeat(51)] {
      assert!(picker_query(bad).is_none(), "{bad:?}");
    }
  }

  #[test]
  fn heatsync_rows_are_checked_and_merged_is_ignored() {
    crate::heatsync::content::set_shown([]);
    let v = answer(
      "hs",
      json!([
        {"name": "hsKek", "url": "https://cdn.heatsync.org/e/abc.webp", "id": "abc", "animated": true, "pop": 3, "cw_cats": []},
        {"name": "evil", "url": "https://evil.example/x.png", "cw_cats": []},
        {"name": "bad name", "url": "https://cdn.heatsync.org/e/d.webp", "cw_cats": []},
        {"name": "/me", "url": "https://cdn.heatsync.org/e/d.webp", "cw_cats": []},
        {"name": "x", "url": "https://cdn.heatsync.org/e/d.webp", "cw_cats": []},
        {"name": "ctl\u{7}", "url": "https://cdn.heatsync.org/e/d.webp", "cw_cats": []},
        {"name": "http", "url": "http://cdn.heatsync.org/e/d.webp", "cw_cats": []},
        {"url": "https://cdn.heatsync.org/e/d.webp", "cw_cats": []}, 5, null
      ]),
    );
    let p = parse_hs(&v);
    assert_eq!(p.hits.len(), 1);
    assert_eq!((&*p.hits[0].name, p.hits[0].source, p.more), ("hsKek", Source::Heatsync, false));
    for junk in [json!(null), json!({}), json!({"results": {"hs": 4}}), json!({"results": []})] {
      assert_eq!(parse_hs(&junk), Page::default());
    }
  }

  fn pick(n: &str) -> Pick {
    Pick { name: n.into(), what: "x", emote: true, code: None, pic: None, mark: None }
  }

  #[test]
  fn merge_only_appends_exact_first_dedupes_and_filters() {
    let mut cy = Cycle::new("sad");
    let mut m = vec![pick("sadge"), pick("Other")];
    let a = cy.ask(1, m.len(), true).unwrap();
    assert_eq!(a, Ask { page: 1, stv: true, ffz: true, bttv: true });
    assert!(cy.ask(2, m.len(), true).is_none(), "one in flight");
    let blocked = |n: &str, _: &str| n == "SadBlocked";
    let s = cy.absorb(
      Some(Page {
        hits: vec![hit("NotSad", Source::SevenTv), hit("SADGE", Source::SevenTv), hit("SadSub", Source::SevenTv)],
        more: true,
      }),
      Some(page(&["SadSub", "SAD", "nothing", "SadBlocked", "sadsub"], true)),
      None,
      &mut m,
      blocked,
    );
    // what was there stays put; the exact name leads the new block, then ffz before 7tv. another spelling
    // is another name (SADGE beside the local sadge, sadsub beside SadSub); a name comes once (7tv's SadSub
    // after ffz's does not)
    assert_eq!(names(&m), ["sadge", "Other", "SAD", "SadSub", "sadsub", "NotSad", "SADGE"]);
    assert_eq!(m[2].pic.as_ref().map(|r| r.provider), Some("ffz"), "a result carries its own picture");
    assert_eq!(s, Step { added: 5, first: false, chase: false });
    assert_eq!(cy.hit(2).map(|h| h.source), Some(Source::Ffz));
    assert!(cy.hit(0).is_none() && cy.hit(1).is_none(), "local picks aren't the catalog's");
    assert!(!cy.pending);
  }

  // the catalog's bttv rows: the address is built here on bttv's cdn from a 24 hex-digit id, never read from the
  // answer, and a row with no flags, a bad id or a bad name is never offered
  #[test]
  fn bttv_rows_are_checked_and_the_url_is_ours() {
    crate::heatsync::content::set_shown([]);
    let v = answer(
      "bttv",
      json!([
        {"id": "5f1b0186cf6d2144653d2970", "name": "monkaS", "url": "https://evil.example/x.webp", "cw_cats": [], "nsfw": false},
        {"id": "5e76d338d6581c3724c0f0b2", "name": "WideBoi", "zeroWidth": true, "cw_cats": []},
        {"id": "5f1b0186cf6d2144653d297", "name": "ShortId", "cw_cats": []},
        {"id": "5f1b0186cf6d2144653d29zz", "name": "NotHex", "cw_cats": []},
        {"id": "../../etc/passwd/000000000", "name": "Path", "cw_cats": []},
        {"id": "5f1b0186cf6d2144653d2971", "name": "has space", "cw_cats": []},
        {"id": "5f1b0186cf6d2144653d2972", "name": "NoFlags"},
        {"id": "5f1b0186cf6d2144653d2973", "name": "Flagged", "cw_cats": ["sexual"]},
        {"name": "NoId", "cw_cats": []},
        5
      ]),
    );
    let p = parse_bttv(&v);
    let got: Vec<(&str, &str, bool)> = p.hits.iter().map(|h| (&*h.name, &*h.url, h.zero_width)).collect();
    assert_eq!(
      got,
      [
        ("monkaS", "https://cdn.betterttv.net/emote/5f1b0186cf6d2144653d2970/1x.webp", false),
        ("WideBoi", "https://cdn.betterttv.net/emote/5e76d338d6581c3724c0f0b2/1x.webp", true),
      ]
    );
    assert!(p.hits.iter().all(|h| h.source == Source::Bttv && allowed(&h.url)) && !p.more);
    // the other providers' rows are not bttv's, and junk answers are nothing
    assert!(
      parse_bttv(&answer("7tv", json!([{"id": "5f1b0186cf6d2144653d2970", "name": "Sadge", "cw_cats": []}])))
        .hits
        .is_empty()
    );
    for junk in [json!(null), json!({}), json!({"results": null}), json!({"results": {"bttv": 5}}), json!([1])] {
      assert!(parse_bttv(&junk).hits.is_empty());
    }
    let many: Vec<Value> =
      (0..PAGE + 40).map(|i| json!({"id": format!("{i:024x}"), "name": format!("b{i}"), "cw_cats": []})).collect();
    assert_eq!(parse_bttv(&answer("bttv", json!(many))).hits.len(), PAGE, "bounded");
  }

  // tab asks bttv beside 7tv and ffz, and a bttv hit comes after the same name from ffz or 7tv (the law's order)
  #[test]
  fn tab_cycles_bttv_after_ffz_and_7tv() {
    let mut cy = Cycle::new("pog");
    let mut m: Vec<Pick> = Vec::new();
    assert_eq!(cy.ask(1, 0, true), Some(Ask { page: 1, stv: true, ffz: true, bttv: true }));
    let bttv = Page { hits: vec![hit("PogB", Source::Bttv), hit("PogOnlyB", Source::Bttv)], more: false };
    let stv = Page { hits: vec![hit("PogB", Source::SevenTv)], more: false };
    let s = cy.absorb(Some(stv), Some(page(&["PogF"], false)), Some(bttv), &mut m, |_, _| false);
    assert_eq!(names(&m), ["PogF", "PogB", "PogOnlyB"]);
    assert_eq!(s.added, 3);
    assert_eq!(cy.hit(1).map(|h| h.source), Some(Source::SevenTv), "7tv's PogB, not bttv's");
    assert_eq!(cy.hit(2).map(|h| h.source), Some(Source::Bttv));
    assert_eq!(m[2].pic.as_ref().map(|r| r.provider), Some("bttv"), "a bttv pick vouches as bttv");
    assert!(cy.done());
  }

  #[test]
  fn ffz_leads_the_new_block() {
    let run = || {
      let mut cy = Cycle::new("sad");
      let mut m: Vec<Pick> = Vec::new();
      cy.ask(1, 0, true).unwrap();
      let stv = Page { hits: vec![hit("SadA", Source::SevenTv), hit("SadDup", Source::SevenTv)], more: false };
      let ffz = Page { hits: vec![hit("SadB", Source::Ffz), hit("SadDup", Source::Ffz)], more: false };
      cy.absorb(Some(stv), Some(ffz), None, &mut m, |_, _| false);
      (names(&m).into_iter().map(String::from).collect::<Vec<_>>(), cy.hit(1).map(|h| h.source))
    };
    assert_eq!(run(), (["SadB", "SadDup", "SadA"].map(String::from).to_vec(), Some(Source::Ffz)));
  }

  // the channel has IDK: a search result of that name is a look-alike and never joins the cycle, so the
  // name typed in full stays the channel's. two results of one new name are one candidate, the first
  #[test]
  fn a_look_alike_of_a_name_that_means_something_here_is_never_offered() {
    let mut cy = Cycle::new("IDK");
    let mut m = vec![pick("IDK")];
    cy.ask(1, m.len(), true).unwrap();
    let here = |n: &str, _: &str| n == "IDK";
    let other = Hit { url: "https://cdn.7tv.app/emote/IDKmore2/1x.webp".into(), ..hit("IDKmore", Source::SevenTv) };
    let s = cy.absorb(
      Some(Page { hits: vec![hit("IDK", Source::SevenTv), hit("IDKmore", Source::SevenTv), other], more: false }),
      None,
      None,
      &mut m,
      here,
    );
    assert_eq!(names(&m), ["IDK", "IDKmore"]);
    assert_eq!(s.added, 1);
    assert!(cy.hit(1).is_some_and(|h| h.url.contains("/IDKmore/")), "the first to come is the one");
  }

  // a draft's picks: a name means one picture, a passed step gives the name back as it was, a pick whose
  // word left the box is over, and a sent line hands over the picks it names
  #[test]
  fn a_pick_is_its_drafts() {
    let mut reg = Registry::default();
    let rec = |id: &str| Rec {
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      zero_width: false,
      provider: "7tv",
    };
    assert_eq!(reg.put("W", Some(rec("A"))), None);
    let was = reg.put("W", Some(rec("B")));
    assert_eq!(was, Some(rec("A")), "the step onto B knows what W meant");
    reg.put("W", was);
    assert_eq!(reg.get("W"), Some(&rec("A")), "passed: W is A again");
    reg.put("Kept", Some(rec("K")));
    reg.prune("hello Kept w");
    assert!(reg.get("W").is_none() && reg.get("Kept").is_some() && reg.len() == 1, "exact words only");
    reg.put("Kept", None);
    assert!(reg.is_empty());
  }

  #[test]
  fn first_hit_when_there_were_no_locals_and_chasing_dupes() {
    let mut cy = Cycle::new("kek");
    cy.pages = 99;
    let mut m: Vec<Pick> = Vec::new();
    cy.ask(1, 0, true).unwrap();
    let s = cy.absorb(None, Some(page(&["Kekw"], true)), None, &mut m, |_, _| false);
    assert_eq!(s, Step { added: 1, first: true, chase: false });
    assert!(cy.ex == [true, false, true] && !cy.done(), "a failed provider is finished, the other pages on");
    assert_eq!(cy.ask(2, 1, true), Some(Ask { page: 2, stv: false, ffz: true, bttv: false }));
    // an all-duplicate page chases, up to the budget
    let mut chased = 0;
    loop {
      let s = cy.absorb(None, Some(page(&["Kekw"], true)), None, &mut m, |_, _| false);
      if !s.chase {
        break;
      }
      chased += 1;
      cy.ask(10, m.len(), false).unwrap();
    }
    assert_eq!(chased, CHASE as usize);
    assert!(!cy.done());
    // a short last page ends it
    cy.ask(11, m.len(), true).unwrap();
    cy.absorb(None, Some(page(&[], false)), None, &mut m, |_, _| false);
    assert!(cy.done() && cy.ask(12, m.len(), true).is_none());
  }

  // the route answers one page and the net leg answers nothing for another: a provider that says `more` is still
  // never asked for page 2 (it used to be, and the answer was "failed", which ended the provider with no message)
  #[test]
  fn the_route_has_one_page_so_no_second_is_asked() {
    let mut cy = Cycle::new("kek");
    let mut m: Vec<Pick> = Vec::new();
    assert_eq!(cy.ask(1, 0, true).map(|a| a.page), Some(1));
    let s = cy.absorb(
      Some(page(&["Kek1"], true)),
      Some(page(&["Kek2"], true)),
      Some(page(&["Kek3"], true)),
      &mut m,
      |_, _| false,
    );
    assert_eq!(s, Step { added: 3, first: true, chase: false });
    assert!(cy.done() && cy.ask(2, m.len(), true).is_none(), "done after the one page");
  }

  #[test]
  fn the_cycle_is_capped() {
    let mut cy = Cycle::new("em");
    let mut m: Vec<Pick> = (0..MAX_MATCHES - 2).map(|i| pick(&format!("loc{i}"))).collect();
    cy.ask(1, m.len(), true).unwrap();
    let s = cy.absorb(None, Some(page(&["Em1", "Em2", "Em3", "Em4"], true)), None, &mut m, |_, _| false);
    assert_eq!((m.len(), s.added), (MAX_MATCHES, 2));
    assert!(cy.done());
  }

  #[test]
  fn registry_is_bounded_and_names_the_picks_a_line_sends() {
    let mut reg = Registry::default();
    for i in 0..REGISTRY_CAP + 20 {
      reg.track(&hit(&format!("emote{i}"), Source::SevenTv));
    }
    assert_eq!(reg.len(), REGISTRY_CAP);
    assert!(reg.get("emote0").is_none() && reg.get("emote319").is_some());
    reg.track(&hit("emote20", Source::SevenTv));
    let got = reg.sent("hi emote20 emote20 emote30 nope");
    assert_eq!(got.iter().map(|g| &*g.0).collect::<Vec<_>>(), ["emote20", "emote30"]);
    assert!(reg.sent("EMOTE25 emote 25").is_empty(), "exact words only");
    // `name0` with no pick of its own is the pick of `name` (the overlay reading), filed under that name
    let over: Vec<Box<str>> = reg.sent("emote3190 emote319").into_iter().map(|(n, _)| n).collect();
    assert_eq!(over, ["emote319".into()], "one pick, once, under the name it overlays");
    let mut held = Registry::default();
    held.put("catJAM", Some(Rec { url: "u".into(), zero_width: false, provider: "7tv" }));
    held.prune("hi catJAM0");
    assert_eq!(held.len(), 1, "its overlay word keeps the pick");
    held.prune("hi catJAM00");
    assert_eq!(held.len(), 0, "any other word ends it");
  }
}
