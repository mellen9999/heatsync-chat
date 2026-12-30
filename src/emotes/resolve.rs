// THE render chokepoint: the one place a word in a chat line becomes an emote. privacy invariant: a
// word renders as a heatsync emote iff the SENDER's own inventory has it (or the line's own
// server-verified refs say so) or the line's room's STREAMER has it (their set is the room's, public by
// the owner route), and as a 7tv personal emote iff 7tv's entitlements name the SENDER's own twitch id as
// owner of the set. catalog and search caches never feed this path, and the only inputs it can see are the
// ones in `Sources` — change what a heatsync or personal emote is and it is changed here, nowhere else
use super::block::Scope;
use super::personal::Personal;
use super::{Emote, Emotes};
use crate::heatsync::senders::Senders;
use crate::model::message::{Message, Platform, flag};

// what a word may become an emote from: the channel/global catalogs, the senders' own inventories, the
// renderInventoryEmotes switch, and the senders' own 7tv personal sets (empty while their switch is off).
// built by `Res::sources`, so nothing else can reach the render path
pub struct Sources<'a> {
  pub emotes: &'a Emotes,
  pub senders: &'a mut Senders,
  pub personal: &'a mut Personal,
  pub inventory: bool,
  // the case setting (caseInsensitiveEmotes): a word nothing matched exactly is read again, folded
  pub fold: bool,
}

// url, native size (0 = unknown), zero-width overlay, where it came from
pub type Found = (Box<str>, (u16, u16), bool, Scope);

// the words of a line the way a row is laid out: split on whitespace like the tui, a run of it is one gap and the
// ends are trimmed (the ext's html does the same), each word with its body byte range. layout, its modifier read,
// history and `place_own` all walk a body through this, so a range means the same word everywhere. the body itself
// is never changed: copy, search and sending read every space the sender typed
pub fn words(body: &str) -> impl Iterator<Item = (usize, usize, &str)> {
  body.split(char::is_whitespace).filter(|w| !w.is_empty()).map(move |w| {
    let a = w.as_ptr() as usize - body.as_ptr() as usize;
    (a, a + w.len(), w)
  })
}

// our own twitch row, made from USERSTATE, carries no emote positions. this puts on it the ones twitch will mark
// for everyone else: the words that are twitch's globals or our sub / follower emotes, by exact name (the same rule
// as the OWN read in `exact`). a row that has them keeps them whatever later happens to the sets (a logout, an empty
// answer); a row made before the sets landed gains them when they do. never over a placement already there.
// true = the row changed
pub fn place_own(emotes: &Emotes, chan: &str, m: &mut Message) -> bool {
  if !m.has(flag::OWN) || m.platform != Platform::Twitch {
    return false;
  }
  let mut add = Vec::new();
  for (a, b, word) in words(&m.body) {
    let taken = m.emotes.iter().any(|(r, _)| r.start as usize == a && r.end as usize == b);
    if taken || word.is_empty() {
      continue;
    }
    if let Some(e) = emotes.twitch_global(word).or_else(|| emotes.sub(chan, word)) {
      add.push((a as u32..b as u32, e.url.clone()));
    }
  }
  if add.is_empty() {
    return false;
  }
  let mut all = std::mem::take(&mut m.emotes).into_vec();
  all.extend(add);
  all.sort_by_key(|(r, _)| r.start);
  all.truncate(crate::net::relay::MAX_EMOTES);
  m.emotes = all.into();
  true
}

// the word at body bytes a..b as an emote: twitch's own by position, else by name
pub fn find_word(src: &mut Sources, chan: &str, m: &Message, a: usize, b: usize, word: &str) -> Option<Found> {
  let sender = sender_of(m);
  // a placed emote is the platform's own (twitch tags, kick tokens, an archive's provider mirrors). a
  // heatsync inventory image never is, whoever placed it: it goes through `resolve` like any other word
  let placed = m.emotes.iter().find(|(r, _)| r.start as usize == a && r.end as usize == b);
  match placed.filter(|(_, url)| !crate::heatsync::inventory_url(url)) {
    Some((_, url)) => Some((url.clone(), (0, 0), false, Scope::Native)),
    None if word.is_empty() => None,
    None => resolve(src, chan, m, sender, word),
  }
}

fn sender_of(m: &Message) -> Option<u64> {
  let sender = (m.platform == Platform::Twitch).then(|| m.user_id.parse::<u64>().ok()).flatten();
  sender.or_else(|| m.x.as_ref().map(|x| x.sender).filter(|s| *s != 0))
}

// a word that is an emote the viewer's switches hide: what its stub says and the size of the emote it stands for.
// `find_word` answers None for it (it is a word to every read); this reads the same road with nothing skipped and
// keeps the emote it landed on, so the line can draw a stub in its place. none while heatsync has not said what is
// flagged (held, a plain word) and for every word that is no emote at all
pub fn hidden_word(src: &mut Sources, chan: &str, m: &Message, a: usize, b: usize, word: &str) -> Option<Hidden> {
  let native = m
    .emotes
    .iter()
    .any(|(r, url)| r.start as usize == a && r.end as usize == b && !crate::heatsync::inventory_url(url));
  if word.is_empty() || native {
    return None;
  }
  let (found, seen) = super::peek::through(|| resolve(src, chan, m, sender_of(m), word));
  let (cw, dims) = seen.filter(|_| found.is_some())?;
  Some(Hidden { word: crate::heatsync::content::stub_word(cw)?, dims })
}

pub struct Hidden {
  pub word: &'static str,
  // the emote's own size (0 = unknown)
  pub dims: (u16, u16),
}

// the emote law's read order (the site's docs/emote-law.md; src/law is the same rule as one pure module,
// and `law::tests` runs the site's read cases through this function). first hit wins:
//   1. on our own twitch line, twitch's own emote of the name: twitch marks it on the line it delivers
//      whatever else we hold (a platform token by position is `find_word`'s, above)
//   2. the line's pick: what the sender's app said the word is
//   3. the sender's 7tv personal set (as chatterino7 and the 7tv extension read it)
//   4. the room, the line's own platform's (a folded send's row: the twitch leg's, `room_platform`): the
//      streamer's own heatsync emotes, then the channel's ffz, 7tv, bttv, and on a kick line the tab's kick
//      channel's own emotes (a twitch or youtube line never reads those)
//   5. the sender's own heatsync emote of the name, on the sender's lines only: the server's name-match
//      on the line, then their set
//   6. the globals
// the sender's own sets are the only heatsync / personal sources (privacy invariant): nothing of the
// viewer's can reach someone else's line, because nothing of the viewer's is passed in
//
// `name0`: the word as written goes through every step first (an emote really named `name0` wins in any
// of them). only when nothing answers it is it `name` drawn as an overlay
fn resolve(src: &mut Sources, chan: &str, m: &Message, sender: Option<u64>, word: &str) -> Option<Found> {
  // a pick that was taken down is text, never a look-alike of the same name and never its overlay reading
  let gone = |w: &str| m.x.as_ref().is_some_and(|x| x.picks.iter().any(|(n, u, _)| **n == *w && u.is_empty()));
  if src.inventory && gone(word) {
    return None;
  }
  // exact literal, then the overlay reading, then (only with the case setting on) both again folded
  let base = super::overlay_base(word);
  for fold in [false, true].into_iter().take(1 + usize::from(src.fold)) {
    if let Some(found) = exact(src, chan, m, sender, word, false, fold) {
      return Some(found);
    }
    if let Some(b) = base
      && let Some((url, size, _, scope)) = exact(src, chan, m, sender, b, true, fold)
    {
      return Some((url, size, true, scope));
    }
  }
  None
}

// the platform whose room a row reads its words in: its own, unless the twitch copy of its send folded into it
// (`Extra::twitch_leg`). a send to twitch and kick comes back from both and the first echo stands, often kick's,
// so the row stands for both legs and reads in the twitch one's room: the word was typed against it, and its
// badges and colour are what the row already borrows. the one room that is not the row's own leg's, for anyone's
// folded send (the ext's lendBadges; the emote law's header names it). a view with no twitch leg folded in
// never has the flag, so it draws the line as its own platform sent it
fn room_platform(m: &Message) -> Platform {
  if m.x.as_deref().is_some_and(|x| x.twitch_leg) { Platform::Twitch } else { m.platform }
}

// one reading of the word through the read order. `stripped` = the overlay reading of a `name0`. `fold` = the
// case round: every set answers with the spelling of the word that sorts first (law::fold_best)
fn exact(
  src: &mut Sources,
  chan: &str,
  m: &Message,
  sender: Option<u64>,
  word: &str,
  stripped: bool,
  fold: bool,
) -> Option<Found> {
  let e = |e: &Emote, sc| {
    super::peek::note(e.cw, (e.w, e.h));
    (e.url.clone(), (e.w, e.h), e.zero_width, sc)
  };
  // the one gate for renderInventoryEmotes: off, nothing that came through heatsync ever draws
  let inventory = src.inventory;
  // a went-live row's title is the streamer's words, read in the streamer's room and the globals: no pick, no
  // sender, no tab's own set (emotes/title.rs). while that room loads the word stays a word
  if let Some(leg) = m.x.as_deref().and_then(|x| x.title.as_ref()) {
    return title_word(src, leg, word, fold, inventory).map(|(x, sc)| e(x, sc));
  }
  // our own echoed line carries no emote positions: twitch's globals and our sub emotes by name, there
  // only. twitch marks the exact word: `Kappa0` is never twitch's
  if !stripped
    && !fold
    && m.has(flag::OWN)
    && m.platform == Platform::Twitch
    && let Some(x) = src.emotes.twitch_global(word).or_else(|| src.emotes.sub(chan, word))
  {
    return Some(e(x, Scope::Global));
  }
  let pick = m.x.as_ref().and_then(|x| {
    if fold {
      crate::law::fold_best(word, x.picks.iter().map(|p| (&*p.0, p)))
    } else {
      x.picks.iter().find(|(w, _, _)| **w == *word)
    }
  });
  if inventory && let Some((_, u, zw)) = pick {
    // a pick that was taken down is text, never a look-alike of the same name
    if u.is_empty() {
      return None;
    }
    // a pick is a url alone: what heatsync flags that picture as is read now, so a switch turned off after the
    // send hides it too. nothing known, nothing hidden
    let cw = src.emotes.url_cw(chan, u);
    if super::peek::hides(cw) {
      return None;
    }
    super::peek::note(cw, (0, 0));
    return Some((u.clone(), (0, 0), *zw, Scope::Hs));
  }
  // a 7tv personal emote is a 7tv emote: a block files it under its 7tv id, like a channel's
  if let Some(x) = sender.and_then(|id| src.personal.lookup_as(id, word, fold)) {
    return Some(e(x, Scope::Channel));
  }
  if fold {
    // the room is one list for the fold: the spelling that sorts first, wherever it is held
    if let Some((x, own)) = src.emotes.room_fold(chan, room_platform(m), word, inventory) {
      return Some(e(x, if own { Scope::Hs } else { Scope::Channel }));
    }
  } else {
    if inventory && let Some(x) = src.emotes.owner_on(chan, room_platform(m), word) {
      return Some(e(x, Scope::Hs));
    }
    if let Some(x) = src.emotes.channel_on(chan, room_platform(m), word) {
      return Some(e(x, Scope::Channel));
    }
  }
  let said = if fold {
    crate::law::fold_best(word, m.hs.iter().map(|h| (&*h.0, h)))
  } else {
    m.hs.iter().find(|(w, _, _)| **w == *word)
  };
  if inventory && let Some((_, u, zw)) = said {
    return Some((u.clone(), (0, 0), *zw, Scope::Hs));
  }
  if let Some(x) = sender.filter(|_| inventory).and_then(|id| src.senders.lookup_as(id, word, m.ts, fold)) {
    return Some((x.url.clone(), (x.w, x.h), x.zero_width, Scope::Hs));
  }
  (if fold { src.emotes.global_fold(word) } else { src.emotes.global(word) }).map(|x| e(x, Scope::Global))
}

// a title's word: a tab that is the streamer's channel reads it in the tab's own room, else the streamer's room
// of its own (loading: None, the word stays a word), then the globals
fn title_word<'a>(
  src: &'a Sources,
  leg: &(Platform, Box<str>),
  word: &str,
  fold: bool,
  owners: bool,
) -> Option<(&'a Emote, Scope)> {
  use super::title::Read;
  if let Some(room) = src.emotes.room_of(leg) {
    let hit = if fold {
      src.emotes.room_fold(room, leg.0, word, owners).map(|(x, own)| (x, if own { Scope::Hs } else { Scope::Channel }))
    } else {
      let own = owners.then(|| src.emotes.owner_on(room, leg.0, word)).flatten().map(|x| (x, Scope::Hs));
      own.or_else(|| src.emotes.channel_on(room, leg.0, word).map(|x| (x, Scope::Channel)))
    };
    if hit.is_some() {
      return hit;
    }
  } else {
    match src.emotes.titles.read(leg, word, fold, owners) {
      Read::Loading => return None,
      Read::Hit(x, own) => return Some((x, if own { Scope::Hs } else { Scope::Channel })),
      Read::Miss => {}
    }
  }
  (if fold { src.emotes.global_fold(word) } else { src.emotes.global(word) }).map(|x| (x, Scope::Global))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::emotes::Provider;
  use crate::model::message::Kind;

  struct World {
    emotes: Emotes,
    senders: Senders,
    personal: Personal,
    inventory: bool,
    fold: bool,
  }

  impl World {
    fn new() -> Self {
      let mut personal = Personal::default();
      personal.set_on(true);
      Self { emotes: Emotes::default(), senders: Senders::default(), personal, inventory: true, fold: false }
    }

    fn sources(&mut self) -> Sources<'_> {
      Sources {
        emotes: &self.emotes,
        senders: &mut self.senders,
        personal: &mut self.personal,
        inventory: self.inventory,
        fold: self.fold,
      }
    }

    // 7tv says these twitch accounts own the set `id`, and the set holds these emotes (name → 7tv id)
    fn own(&mut self, users: &[u64], id: &str, emotes: &[(&str, &str)]) {
      use crate::emotes::personal::Ev;
      self.personal.apply(Ev::Grant { users: users.to_vec(), set: id.into() });
      let set = emotes.iter().map(|(n, i)| ((*n).into(), cdn(i))).collect();
      self.personal.apply(Ev::Set(id.into(), set));
    }
  }

  fn cdn(id: &str) -> Emote {
    Emote {
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    }
  }

  fn plain(id: &str, body: &str) -> Message {
    let mut m = Message::system(1, Platform::Twitch, "x");
    m.kind = Kind::Chat;
    m.id = id.into();
    m.nick = "bob".into();
    m.body = body.into();
    m
  }

  // one send to twitch and kick comes back from both and the first echo stands, often kick's: kick's room may hold
  // no 7tv set at all, so a word typed against the twitch room read as plain text. the row stands for both legs and
  // reads its words in the twitch leg's room (`Extra::twitch_leg`, set by the fold): anyone's send, not only yours
  #[test]
  fn a_folded_sends_row_reads_the_twitch_room_whoever_sent_it() {
    let mut w = World::new();
    w.emotes.set(Some("c"), crate::emotes::Provider::SevenTv, [("MANOFSTEEL".into(), cdn("MAN"))].into());
    w.senders.set_me(Some(7));
    w.senders.set_names(Some("me_dev"), Some("me_dev"), Some("@me_dev"));
    let line = |p, who: &str, folded: bool| {
      let mut m = plain("k1", "MANOFSTEEL");
      (m.platform, m.login, m.nick) = (p, who.into(), who.into());
      m.extra().twitch_leg = folded;
      m
    };
    let got = |w: &mut World, m: &Message| drawn(w, m, "MANOFSTEEL");
    assert_eq!(got(&mut w, &line(Platform::Twitch, "bob", false)).as_deref(), Some("MAN"));
    for (p, who, whose) in [
      (Platform::Kick, "me_dev", "your kick line"),
      (Platform::Youtube, "@me_dev", "your youtube line"),
      (Platform::Kick, "bob", "a stranger's kick line"),
      (Platform::Youtube, "@bob", "a stranger's youtube line"),
    ] {
      assert_eq!(got(&mut w, &line(p, who, true)).as_deref(), Some("MAN"), "{whose}, twitch's copy folded in");
    }
  }

  // a view with no twitch leg folded in draws the copy as its own platform sent it: kick's room, whoever sent it,
  // your own line too (a send to kick alone never touched the twitch room)
  #[test]
  fn a_row_with_no_twitch_leg_folded_in_reads_its_own_room_only() {
    let mut w = World::new();
    w.emotes.set(Some("c"), crate::emotes::Provider::SevenTv, [("MANOFSTEEL".into(), cdn("MAN"))].into());
    w.senders.set_me(Some(7));
    w.senders.set_names(Some("me_dev"), Some("me_dev"), Some("@me_dev"));
    for (p, who) in [(Platform::Kick, "me_dev"), (Platform::Youtube, "@me_dev"), (Platform::Kick, "bob")] {
      let mut m = plain("k1", "MANOFSTEEL");
      (m.platform, m.login, m.nick) = (p, who.into(), who.into());
      assert_eq!(drawn(&mut w, &m, "MANOFSTEEL"), None, "{p:?} {who}");
    }
  }

  // the lent room is the twitch leg's instead of the row's own, not added to it: a name only kick's room has is
  // text on a folded row (the twitch copy of the same send read it as text too), and kick's own row still draws it
  #[test]
  fn the_twitch_room_replaces_the_rows_own_it_is_not_added_to_it() {
    let mut w = World::new();
    w.emotes.set(Some("c"), crate::emotes::Provider::SevenTv, [("TwOnly".into(), cdn("TW"))].into());
    w.emotes.set_kick("k", [("KickOnly".into(), cdn("KI"))].into());
    w.emotes.route_kick([("c", "k")]);
    let kick = |folded: bool| {
      let mut m = plain("k1", "x");
      (m.platform, m.login, m.nick) = (Platform::Kick, "bob".into(), "bob".into());
      m.extra().twitch_leg = folded;
      m
    };
    assert_eq!(drawn(&mut w, &kick(false), "KickOnly").as_deref(), Some("KI"));
    assert_eq!(drawn(&mut w, &kick(false), "TwOnly"), None);
    assert_eq!(drawn(&mut w, &kick(true), "KickOnly"), None, "the twitch room has no such emote");
    assert_eq!(drawn(&mut w, &kick(true), "TwOnly").as_deref(), Some("TW"));
  }

  // `IDK0`: nothing is named that, so it is IDK drawn as an overlay. an emote really named `IDK0` wins, in
  // any step. a taken-down pick of either name is text, never the other reading
  #[test]
  fn name0_is_the_name_as_an_overlay_unless_an_emote_is_really_called_that() {
    let mut w = World::new();
    w.emotes.set(Some("c"), Provider::SevenTv, [("IDK".into(), cdn("BASE"))].into());
    let m = plain("a", "IDK IDK0");
    let got = |w: &mut World, m: &Message, word: &str| {
      resolve(&mut w.sources(), "c", m, None, word).map(|f| (f.0.to_string(), f.2))
    };
    assert_eq!(got(&mut w, &m, "IDK"), Some((cdn("BASE").url.into(), false)));
    assert_eq!(got(&mut w, &m, "IDK0"), Some((cdn("BASE").url.into(), true)), "the overlay reading");
    assert_eq!(got(&mut w, &m, "IDK00"), None, "one 0 is stripped, once");
    assert_eq!(got(&mut w, &m, "0"), None);
    // a global really named IDK0 is lower than the room, and still wins the word as written
    w.emotes.set(None, Provider::Bttv, [("IDK0".into(), cdn("LITERAL"))].into());
    assert_eq!(got(&mut w, &m, "IDK0"), Some((cdn("LITERAL").url.into(), false)), "the literal name first");
    // the sender's app shipped a pick for IDK: IDK0 with no pick of its own is that pick, as an overlay
    let mut w = World::new();
    w.emotes.set(Some("c"), Provider::SevenTv, [("IDK".into(), cdn("BASE"))].into());
    let mut p = plain("a", "IDK0");
    p.extra().picks = vec![("IDK".into(), cdn("PICK").url, false)].into();
    assert_eq!(got(&mut w, &p, "IDK0"), Some((cdn("PICK").url.into(), true)));
    // taken down: text, under either reading
    p.extra().picks = vec![("IDK".into(), "".into(), false)].into();
    assert_eq!(got(&mut w, &p, "IDK0"), None, "a gone pick of the base name is not the room's look-alike");
    p.extra().picks = vec![("IDK0".into(), "".into(), false)].into();
    assert_eq!(got(&mut w, &p, "IDK0"), None, "a gone pick of the word itself is not its overlay reading");
  }

  // "icecreamsogood waga0" (seen in a live room): the base has a pick, the overlay has none and means nothing
  // here. each word reads alone: the base still draws as its pick and the overlay stays text. with a pick of
  // its own the overlay reads as an overlay of it
  #[test]
  fn a_base_with_a_pick_draws_beside_an_overlay_with_none() {
    let mut w = World::new();
    let mut m = plain("a", "icecreamsogood waga0");
    m.extra().picks = vec![("icecreamsogood".into(), cdn("ICE").url, false)].into();
    let got = |w: &mut World, m: &Message, word: &str| {
      resolve(&mut w.sources(), "c", m, None, word).map(|f| (f.0.to_string(), f.2))
    };
    assert_eq!(got(&mut w, &m, "icecreamsogood"), Some((cdn("ICE").url.into(), false)));
    assert_eq!(got(&mut w, &m, "waga0"), None, "nothing answers the overlay: text");
    m.extra().picks =
      vec![("icecreamsogood".into(), cdn("ICE").url, false), ("waga".into(), cdn("WAGA").url, false)].into();
    assert_eq!(got(&mut w, &m, "waga0"), Some((cdn("WAGA").url.into(), true)), "its own pick, as an overlay");
    assert_eq!(got(&mut w, &m, "icecreamsogood"), Some((cdn("ICE").url.into(), false)));
  }

  // on our own echoed twitch line twitch's Kappa is by name; `Kappa0` is never twitch's (it marks the exact
  // word), so it is the room's or our own Kappa as an overlay
  #[test]
  fn twitch_marks_the_exact_word_only() {
    let mut w = World::new();
    let tw = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
    w.emotes.set(
      None,
      Provider::Twitch,
      [("Kappa".into(), Emote { url: tw.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into(),
    );
    w.emotes.set(Some("c"), Provider::SevenTv, [("Kappa".into(), cdn("ROOM"))].into());
    let mut m = plain("a", "Kappa Kappa0");
    m.flags |= flag::OWN;
    let got =
      |w: &mut World, word: &str| resolve(&mut w.sources(), "c", &m, None, word).map(|f| (f.0.to_string(), f.2));
    assert_eq!(got(&mut w, "Kappa"), Some((tw.to_string(), false)));
    assert_eq!(got(&mut w, "Kappa0"), Some((cdn("ROOM").url.into(), true)));
  }

  // a channel's IDK and the sender's own, different IDK: a typed IDK is the channel's for everyone (the
  // law: in a room a word is the room's emote). the sender's own draws where the channel has none, and
  // over the channel's only when their app said so (a pick)
  #[test]
  fn a_typed_word_is_the_channels_and_the_senders_own_draws_where_the_channel_has_none() {
    let mut w = World::new();
    let url = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
    let e = Emote { url: url("CHAN").into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    w.emotes.set(Some("c"), Provider::SevenTv, [("IDK".into(), e)].into());
    let ts = 1_793_399_211_099;
    let row = serde_json::json!({"custom_name": "IDK", "url": url("MINE"), "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    w.senders.lookup(42, "IDK", ts);
    w.senders.put(42, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    let mut m = plain("a", "IDK");
    (m.user_id, m.ts) = ("42".into(), ts);
    let got = |w: &mut World, m: &Message, chan: &str, who: Option<u64>| {
      resolve(&mut w.sources(), chan, m, who, "IDK").map(|f| f.0.to_string())
    };
    assert_eq!(got(&mut w, &m, "c", Some(42)), Some(url("CHAN")), "typed: the channel's, their own IDK or not");
    assert_eq!(got(&mut w, &m, "c", Some(7)), Some(url("CHAN")), "someone without their own IDK");
    assert_eq!(got(&mut w, &m, "elsewhere", Some(42)), Some(url("MINE")), "a channel with no IDK: theirs");
    // the server's name-match on the line is the same emote of theirs: no more than their set
    m.hs = Box::new([("IDK".into(), url("MINE").into(), false)]);
    assert_eq!(got(&mut w, &m, "c", Some(42)), Some(url("CHAN")), "a name-match is not a pick");
    // their app said this line's IDK is theirs: that is the line's emote
    m.extra().picks = Box::new([("IDK".into(), url("MINE").into(), false)]);
    assert_eq!(got(&mut w, &m, "c", Some(42)), Some(url("MINE")), "picked: theirs, over the channel's");
    w.inventory = false;
    assert_eq!(got(&mut w, &m, "c", Some(42)), Some(url("CHAN")), "heatsync emotes off: the channel's");
    assert_eq!(got(&mut w, &m, "elsewhere", Some(42)), None, "and nothing of theirs anywhere");
  }

  // the streamer's own heatsync emote is the room's first answer: over the channel's ffz, 7tv and bttv,
  // under a pick and the sender's 7tv personal emote, and on its own platform's lines only
  #[test]
  fn the_streamers_own_emote_leads_the_room_on_its_platforms_lines() {
    let mut w = World::new();
    let url = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
    for (p, id) in [(Provider::Ffz, "FFZ"), (Provider::SevenTv, "7TV"), (Provider::Bttv, "BTTV")] {
      w.emotes.set(Some("c"), p, [("KEKW".into(), cdn(id))].into());
    }
    let leg = [(Platform::Twitch, Box::from("c"))];
    w.emotes.route_owner([("c", &leg[..])]);
    let [leg] = leg;
    assert!(w.emotes.set_owner(leg, [("KEKW".into(), cdn("OWNER")), ("Theirs".into(), cdn("ONLY"))].into()));
    let got = |w: &mut World, m: &Message, word: &str| {
      let who = m.user_id.parse().ok();
      resolve(&mut w.sources(), "c", m, who, word).map(|f| (f.0.to_string(), f.3))
    };
    let mut m = plain("a", "KEKW Theirs");
    m.user_id = "42".into();
    assert_eq!(got(&mut w, &m, "KEKW"), Some((url("OWNER"), Scope::Hs)));
    assert_eq!(got(&mut w, &m, "Theirs"), Some((url("ONLY"), Scope::Hs)), "a name only the streamer has");
    assert_eq!(got(&mut w, &m, "kekw"), None, "case is exact");
    let mut kick = m.clone();
    kick.platform = Platform::Kick;
    assert_eq!(got(&mut w, &kick, "KEKW"), None, "a kick line: not the twitch streamer's, nor the twitch channel's");
    // the sender's 7tv personal emote and a pick are facts about the line: both stay above the room
    w.own(&[42], "SET", &[("KEKW", "PERSONAL")]);
    assert_eq!(got(&mut w, &m, "KEKW").map(|f| f.0), Some(url("PERSONAL")));
    m.extra().picks = Box::new([("KEKW".into(), url("PICK").into(), false)]);
    assert_eq!(got(&mut w, &m, "KEKW").map(|f| f.0), Some(url("PICK")));
    w.inventory = false;
    assert_eq!(got(&mut w, &plain("b", "KEKW"), "KEKW").map(|f| f.0), Some(url("FFZ")), "heatsync emotes off");
    assert_eq!(got(&mut w, &plain("b", "Theirs"), "Theirs"), None);
  }

  // our own echoed line has no emote positions: our sub emotes draw by name there, nowhere else
  #[test]
  fn sub_emotes_draw_in_our_own_lines_only() {
    let mut w = World::new();
    let url = "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_x/default/dark/1.0";
    w.emotes.set_subs(
      [("delloreat".into(), Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into(),
    );
    let mut own = plain("a", "delloreat");
    own.flags |= flag::OWN;
    assert_eq!(resolve(&mut w.sources(), "c", &own, None, "delloreat").map(|f| f.0.to_string()).as_deref(), Some(url));
    assert!(
      resolve(&mut w.sources(), "c", &plain("b", "delloreat"), None, "delloreat").is_none(),
      "someone else's line"
    );
    // a kick line of ours: kick shows the word, so does the row
    let mut on_kick = own.clone();
    on_kick.platform = Platform::Kick;
    assert!(resolve(&mut w.sources(), "c", &on_kick, None, "delloreat").is_none(), "our kick line");
  }

  // twitch marks its own emote on the line it delivers, whatever the channel or our pick calls that name:
  // our own twitch row draws what everyone else will see
  #[test]
  fn on_our_own_twitch_line_twitchs_emote_of_a_name_leads() {
    let mut w = World::new();
    let tw = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
    w.emotes.set(
      None,
      Provider::Twitch,
      [("Kappa".into(), Emote { url: tw.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 })].into(),
    );
    w.emotes.set(Some("c"), Provider::SevenTv, [("Kappa".into(), cdn("CHAN"))].into());
    let mut own = plain("a", "Kappa");
    own.flags |= flag::OWN;
    own.extra().picks = Box::new([("Kappa".into(), cdn("PICK").url, false)]);
    let got = |w: &mut World, m: &Message| resolve(&mut w.sources(), "c", m, None, "Kappa").map(|f| f.0.to_string());
    assert_eq!(got(&mut w, &own).as_deref(), Some(tw));
    // someone else's untagged Kappa is an ordinary word: the channel's
    assert_eq!(got(&mut w, &plain("b", "Kappa")), Some(cdn("CHAN").url.to_string()));
    // on kick nothing marks it: our pick is what ships
    own.platform = Platform::Kick;
    assert_eq!(got(&mut w, &own), Some(cdn("PICK").url.to_string()));
  }

  // a heatsync image placed on a line by position (any producer) is not the platform's own: it goes
  // the sender's-inventory road, so a sender without it gets the plain word. a provider mirror is native
  #[test]
  fn a_placed_heatsync_image_is_not_native() {
    let mut w = World::new();
    let mut m = plain("p", "kek hi");
    m.user_id = "44".into();
    m.emotes = Box::new([(0..3, "https://heatsync.org/e/hs/abc".into())]);
    assert!(find_word(&mut w.sources(), "c", &m, 0, 3, "kek").is_none(), "not 44's");
    m.emotes = Box::new([(0..3, "https://heatsync.org/e/7tv/abc".into())]);
    assert!(matches!(find_word(&mut w.sources(), "c", &m, 0, 3, "kek"), Some((_, _, false, Scope::Native))));
  }

  fn word_of(w: &mut World, chan: &str, who: &str, kind: Platform, word: &str) -> Option<(String, Scope)> {
    let mut m = plain("p", word);
    (m.user_id, m.platform) = (who.into(), kind);
    find_word(&mut w.sources(), chan, &m, 0, word.len(), word).map(|f| (f.0.to_string(), f.3))
  }

  // PRIVACY INVARIANT: a personal emote draws on its OWNER's lines and on nobody else's: a different sender
  // typing the same word gets the plain word (or the channel's emote of that name, if it has one)
  #[test]
  fn a_personal_emote_draws_for_its_owner_only() {
    let mut w = World::new();
    w.own(&[42], "SET", &[("DonkMonk", "DONK")]);
    let on = |w: &mut World, who| word_of(w, "c", who, Platform::Twitch, "DonkMonk");
    assert_eq!(on(&mut w, "42"), Some((cdn("DONK").url.to_string(), Scope::Channel)));
    assert!(on(&mut w, "7").is_none(), "another sender, plain text");
    assert!(on(&mut w, "").is_none() && on(&mut w, "x").is_none(), "no usable sender id");
    // the channel has a DonkMonk of its own: everyone else still gets that one, never the owner's
    let chan = Emote { url: cdn("CHAN").url, w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    w.emotes.set(Some("c"), Provider::SevenTv, [("DonkMonk".into(), chan)].into());
    assert_eq!(on(&mut w, "7").map(|f| f.0), Some(cdn("CHAN").url.to_string()));
    assert_eq!(on(&mut w, "42").map(|f| f.0), Some(cdn("DONK").url.to_string()), "the owner's beats the channel's");
    // in another channel too: a personal set goes where its owner goes
    let there = word_of(&mut w, "elsewhere", "42", Platform::Twitch, "DonkMonk");
    assert_eq!(there.map(|f| f.0), Some(cdn("DONK").url.to_string()));
    // exact case, like every emote
    assert!(word_of(&mut w, "elsewhere", "42", Platform::Twitch, "donkmonk").is_none());
  }

  // only a twitch line has a sender id we look up by: a kick or youtube chatter whose id happens to equal a
  // twitch owner's gets nothing
  #[test]
  fn a_personal_emote_never_draws_on_a_kick_or_youtube_line() {
    let mut w = World::new();
    w.own(&[42], "SET", &[("DonkMonk", "DONK")]);
    for p in [Platform::Kick, Platform::Youtube] {
      assert!(word_of(&mut w, "c", "42", p, "DonkMonk").is_none(), "{p:?}");
    }
  }

  #[test]
  fn the_switch_off_draws_none() {
    let mut w = World::new();
    w.own(&[42], "SET", &[("DonkMonk", "DONK")]);
    w.personal.set_on(false);
    assert!(word_of(&mut w, "c", "42", Platform::Twitch, "DonkMonk").is_none());
  }

  // the twitch emotes a line carries by position are twitch's, whatever a personal set calls its own
  #[test]
  fn a_placed_twitch_emote_is_not_overridden_by_a_personal_one() {
    let mut w = World::new();
    w.own(&[42], "SET", &[("Kappa", "MINE")]);
    let mut m = plain("p", "Kappa");
    m.user_id = "42".into();
    m.emotes = Box::new([(0..5, "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0".into())]);
    let got = find_word(&mut w.sources(), "c", &m, 0, 5, "Kappa").unwrap();
    assert_eq!((got.0.contains("jtvnw"), got.3), (true, Scope::Native));
  }

  // order: the line's pick, the sender's 7tv personal set, the channel, the sender's own heatsync emote, globals
  #[test]
  fn pick_beats_personal_beats_channel_beats_the_senders_own_beats_global() {
    let mut w = World::new();
    let ts = 1_793_399_211_099;
    let mut m = plain("a", "IDK");
    (m.user_id, m.ts) = ("42".into(), ts);
    let id = |w: &mut World, m: &Message| find_word(&mut w.sources(), "c", m, 0, 3, "IDK").map(|f| f.0.to_string());
    w.emotes.set(None, Provider::Bttv, [("IDK".into(), cdn("GLOBAL"))].into());
    assert_eq!(id(&mut w, &m), Some(cdn("GLOBAL").url.to_string()));
    let row = serde_json::json!({"custom_name": "IDK", "url": cdn("HS").url, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    w.senders.lookup(42, "IDK", ts);
    w.senders.put(42, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    assert_eq!(id(&mut w, &m), Some(cdn("HS").url.to_string()), "their own, over a global");
    w.emotes.set(Some("c"), Provider::SevenTv, [("IDK".into(), cdn("CHAN"))].into());
    assert_eq!(id(&mut w, &m), Some(cdn("CHAN").url.to_string()), "the channel's, over their own");
    w.own(&[42], "SET", &[("IDK", "PERSONAL")]);
    assert_eq!(id(&mut w, &m), Some(cdn("PERSONAL").url.to_string()), "their 7tv personal, over the channel's");
    m.extra().picks = Box::new([("IDK".into(), cdn("PICK").url, false)]);
    assert_eq!(id(&mut w, &m), Some(cdn("PICK").url.to_string()), "the line's pick, over everything");
    // heatsync emotes off: the pick and their own set are gone, the rest stands
    w.inventory = false;
    assert_eq!(id(&mut w, &m), Some(cdn("PERSONAL").url.to_string()));
  }

  // a pick whose emote was taken down is text: no look-alike of the name steps in
  #[test]
  fn a_taken_down_pick_is_text() {
    let mut w = World::new();
    w.emotes.set(Some("c"), Provider::SevenTv, [("IDK".into(), cdn("CHAN"))].into());
    let mut m = plain("a", "IDK");
    m.extra().picks = Box::new([("IDK".into(), "".into(), false)]);
    assert!(find_word(&mut w.sources(), "c", &m, 0, 3, "IDK").is_none());
  }

  // ---- the emote rules (docs/emote-law.md), each staged with the same word W in
  // every source at once, the way the site's gate stages it ----

  const TS: i64 = 1_793_399_211_099;

  // W in the channel (ffz, 7tv, bttv), in the globals (7tv, bttv, ffz, twitch) and in `inventory` ids' own
  // sets: every one a different picture, named by where it came from
  fn collide(w: &mut World, inventory: &[u64]) {
    for (chan, p, tag) in [
      (Some("c"), Provider::Ffz, "c-ffz"),
      (Some("c"), Provider::SevenTv, "c-7tv"),
      (Some("c"), Provider::Bttv, "c-bttv"),
      (None, Provider::SevenTv, "g-7tv"),
      (None, Provider::Bttv, "g-bttv"),
      (None, Provider::Ffz, "g-ffz"),
      (None, Provider::Twitch, "g-twitch"),
    ] {
      w.emotes.set(chan, p, [("W".into(), cdn(tag))].into());
    }
    for &id in inventory {
      let row = serde_json::json!({"custom_name": "W", "url": cdn(&format!("inv{id}")).url, "width": 32,
        "height": 32, "added_at": "2026-10-30T22:26:51.099Z"});
      w.senders.lookup(id, "W", TS);
      w.senders.put(id, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    }
  }

  fn line(who: &str, body: &str) -> Message {
    let mut m = plain("r", body);
    (m.user_id, m.ts) = (who.into(), TS);
    m
  }

  fn drawn(w: &mut World, m: &Message, word: &str) -> Option<String> {
    find_word(&mut w.sources(), "c", m, 0, word.len(), word).map(|f| {
      let id = f.0.rsplit('/').nth(1).unwrap_or("").to_owned();
      if id.is_empty() { f.0.to_string() } else { id }
    })
  }

  // the stopwatch: what finding the emotes of a go-live title costs per row, the streamer's room held, loading (words),
  // against a plain chat line of the same words. ignored by default:
  // `cargo test --release title_draw_table -- --ignored --nocapture`
  #[test]
  #[ignore]
  fn title_draw_table() {
    let words = ["hello", "ZedPog", "Glob", "ZedOwn", "big", "stream", "today", "TabOnly"];
    let body = words.join(" ");
    let mut w = World::new();
    w.emotes.set(Some("c"), Provider::SevenTv, [("TabOnly".into(), cdn("tab"))].into());
    w.emotes.set(None, Provider::Bttv, [("Glob".into(), cdn("glob"))].into());
    let title = title_row(&body, "zed");
    let chat = plain("t1", &body);
    let stats = |w: &mut World, m: &Message| {
      let mut us: Vec<f64> = (0..3000)
        .map(|_| {
          let t0 = std::time::Instant::now();
          for word in words {
            std::hint::black_box(drawn(w, m, word));
          }
          t0.elapsed().as_secs_f64() * 1e6
        })
        .collect();
      us.sort_by(|a, b| a.total_cmp(b));
      (us[us.len() / 2], us[us.len() * 95 / 100])
    };
    let (m1, p1) = stats(&mut w, &chat);
    let (m2, p2) = stats(&mut w, &title); // room never asked: words
    zed_room(&mut w);
    let (m3, p3) = stats(&mut w, &title);
    println!("chat line, {} words          median {m1:>7.1}  p95 {p1:>7.1} us", words.len());
    println!("title row, loading (words)   median {m2:>7.1}  p95 {p2:>7.1} us");
    println!("title row, room held         median {m3:>7.1}  p95 {p3:>7.1} us");
  }

  // rule 1: a platform token is exact by position. nothing with the same name replaces it: not the sender's
  // inventory, not their line's refs, not the channel's or a global
  #[test]
  fn rule_1_a_platform_token_is_exact_by_position() {
    let mut w = World::new();
    collide(&mut w, &[42]);
    let tw = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
    let mut m = line("42", "W W");
    m.emotes = Box::new([(0..1, tw.into())]);
    m.extra().picks = Box::new([("W".into(), cdn("ref").url, false)]);
    let first = find_word(&mut w.sources(), "c", &m, 0, 1, "W").unwrap();
    assert_eq!((&*first.0, first.3), (tw, Scope::Native), "the token at 0..1");
    // the same word at a place no token covers is an ordinary word
    let second = find_word(&mut w.sources(), "c", &m, 2, 3, "W").unwrap();
    assert_eq!(second.3, Scope::Hs, "the line's own pick, not the token's picture");
    // a kick token is the same
    let mut k = line("42", "W");
    k.platform = Platform::Kick;
    k.emotes = Box::new([(0..1, "https://files.kick.com/emotes/777/fullsize".into())]);
    assert_eq!(find_word(&mut w.sources(), "c", &k, 0, 1, "W").unwrap().3, Scope::Native);
  }

  // rule 2: the sender's pick on the line is the line's pick, for any viewer: over their inventory's other W,
  // the channel's W and every global W
  #[test]
  fn rule_2_the_senders_ref_on_the_line_wins() {
    let mut w = World::new();
    collide(&mut w, &[42]);
    let mut m = line("42", "W");
    m.extra().picks = Box::new([("W".into(), cdn("pick").url, false)]);
    assert_eq!(drawn(&mut w, &m, "W").as_deref(), Some("pick"));
    // a sender with no inventory at all (a kick chatter, a relayed line) still has the pick honoured
    m.user_id = "".into();
    m.platform = Platform::Kick;
    assert_eq!(drawn(&mut w, &m, "W").as_deref(), Some("pick"));
    // the viewer's own W changes nothing about someone else's line
    collide(&mut w, &[1]);
    assert_eq!(drawn(&mut w, &m, "W").as_deref(), Some("pick"));
  }

  // rule 3: a bare word with no ref walks the channel (ffz, 7tv, bttv) then the globals (7tv, bttv, ffz,
  // twitch): each one that is taken away lets the next step up
  #[test]
  fn rule_3_bare_word_walks_channel_then_globals_in_fixed_order() {
    let mut w = World::new();
    collide(&mut w, &[]);
    let m = line("7", "W");
    let mut walk = Vec::new();
    for (chan, p) in [
      (Some("c"), Provider::Ffz),
      (Some("c"), Provider::SevenTv),
      (Some("c"), Provider::Bttv),
      (None, Provider::SevenTv),
      (None, Provider::Bttv),
      (None, Provider::Ffz),
      (None, Provider::Twitch),
    ] {
      walk.push(drawn(&mut w, &m, "W"));
      w.emotes.set(chan, p, Default::default());
    }
    walk.push(drawn(&mut w, &m, "W"));
    let want = ["c-ffz", "c-7tv", "c-bttv", "g-7tv", "g-bttv", "g-ffz", "g-twitch"];
    assert_eq!(walk[..7].iter().map(|x| x.as_deref()).collect::<Vec<_>>(), want.map(Some));
    assert_eq!(walk[7], None, "nothing left: the plain word");
  }

  // rule 4: your inventory never draws someone else's bare word, and owning W never hides the channel's or a
  // global W on their lines: it falls through to rule 3
  #[test]
  fn rule_4_my_inventory_never_draws_another_senders_word() {
    let mut w = World::new();
    collide(&mut w, &[1]);
    w.senders.set_me(Some(1));
    let theirs = line("7", "W");
    assert_eq!(drawn(&mut w, &theirs, "W").as_deref(), Some("c-ffz"), "the channel's, not mine");
    for p in [Provider::Ffz, Provider::SevenTv, Provider::Bttv] {
      w.emotes.set(Some("c"), p, Default::default());
    }
    assert_eq!(drawn(&mut w, &theirs, "W").as_deref(), Some("g-7tv"), "then the global");
    w.emotes.set(None, Provider::Twitch, Default::default());
    for p in [Provider::SevenTv, Provider::Bttv, Provider::Ffz] {
      w.emotes.set(None, p, Default::default());
    }
    assert_eq!(drawn(&mut w, &theirs, "W"), None, "nothing left for them: mine is still not theirs");
    // mine draws on my own line only, where no room emote takes the name
    let mine = line("1", "W");
    assert_eq!(drawn(&mut w, &mine, "W").as_deref(), Some("inv1"));
    // a second chatter who owns a different W draws their own, never mine
    collide(&mut w, &[2]);
    for p in [Provider::Ffz, Provider::SevenTv, Provider::Bttv] {
      w.emotes.set(Some("c"), p, Default::default());
    }
    assert_eq!(drawn(&mut w, &line("2", "W"), "W").as_deref(), Some("inv2"));
    // with the channel's W back, every typed W is the channel's: mine, theirs, anyone's
    collide(&mut w, &[]);
    for who in ["1", "2", "7"] {
      assert_eq!(drawn(&mut w, &line(who, "W"), "W").as_deref(), Some("c-ffz"), "{who}");
    }
  }

  // rule 5: case is exact in every source: two emotes whose names differ by case stay two
  #[test]
  fn rule_5_case_is_exact_in_every_source() {
    let mut w = World::new();
    w.emotes.set(Some("c"), Provider::Ffz, [("KEKW".into(), cdn("c-up")), ("kekw".into(), cdn("c-low"))].into());
    w.emotes.set(None, Provider::SevenTv, [("Kekw".into(), cdn("g-mix"))].into());
    let m = line("7", "x");
    let at = |w: &mut World, word: &str| drawn(w, &m, word);
    assert_eq!(at(&mut w, "KEKW").as_deref(), Some("c-up"));
    assert_eq!(at(&mut w, "kekw").as_deref(), Some("c-low"));
    assert_eq!(at(&mut w, "Kekw").as_deref(), Some("g-mix"));
    assert_eq!(at(&mut w, "kEKW"), None);
    // the sender's own and the line's ref are exact too: their kekw is not a KEKW
    let row = serde_json::json!({"custom_name": "kekw", "url": cdn("inv").url, "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    w.senders.lookup(42, "kekw", TS);
    w.senders.put(42, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    let mut theirs = line("42", "x");
    theirs.extra().picks = Box::new([("Kekw".into(), cdn("ref").url, false)]);
    assert_eq!(drawn(&mut w, &theirs, "kekw").as_deref(), Some("c-low"), "the channel's kekw, over their own");
    assert_eq!(drawn(&mut w, &theirs, "KEKW").as_deref(), Some("c-up"), "not their kekw");
    assert_eq!(drawn(&mut w, &theirs, "Kekw").as_deref(), Some("ref"), "their pick of Kekw, exact");
    w.emotes.set(Some("c"), Provider::Ffz, [("KEKW".into(), cdn("c-up"))].into());
    assert_eq!(drawn(&mut w, &theirs, "kekw").as_deref(), Some("inv"), "no channel kekw: theirs, exact");
    assert_eq!(drawn(&mut w, &theirs, "kEKW"), None);
  }

  // a went-live row's title is read in its streamer's room, never the tab that shows it. tab "c" is open here;
  // the streamer "zed" has no tab: their room is the one asked of heatsync (emotes/title.rs). words while it loads
  fn title_row(body: &str, who: &str) -> Message {
    let mut m = plain("t1", body);
    m.kind = Kind::Event;
    m.extra().title = Some((Platform::Twitch, who.into()));
    m
  }

  fn zed_room(w: &mut World) {
    use crate::emotes::title::Room;
    let leg = (Platform::Twitch, Box::<str>::from("zed"));
    assert!(w.emotes.titles.want(&leg));
    let room = Room::new(
      [("ZedOwn".into(), cdn("zown"))].into(),
      vec![(Provider::SevenTv, [("ZedPog".into(), cdn("zpog"))].into())],
    );
    assert!(w.emotes.titles.put(leg, Some(room)));
  }

  #[test]
  fn a_title_is_words_while_its_streamers_room_loads_then_draws_their_emotes_and_the_globals() {
    let mut w = World::new();
    w.emotes.set(Some("c"), Provider::SevenTv, [("TabOnly".into(), cdn("tab"))].into());
    w.emotes.set(None, Provider::Bttv, [("Glob".into(), cdn("glob"))].into());
    let m = title_row("ZedPog Glob TabOnly", "zed");
    // never asked, then asked: a room still loading borrows nothing from another, not even the globals
    assert_eq!(drawn(&mut w, &m, "ZedPog"), None);
    assert!(w.emotes.titles.want(&(Platform::Twitch, "zed".into())));
    assert_eq!(drawn(&mut w, &m, "Glob"), None, "words while it loads");
    let mut w2 = World::new();
    w2.emotes.set(Some("c"), Provider::SevenTv, [("TabOnly".into(), cdn("tab"))].into());
    w2.emotes.set(None, Provider::Bttv, [("Glob".into(), cdn("glob"))].into());
    zed_room(&mut w2);
    assert_eq!(drawn(&mut w2, &m, "ZedPog").as_deref(), Some("zpog"));
    assert_eq!(drawn(&mut w2, &m, "ZedOwn").as_deref(), Some("zown"));
    assert_eq!(drawn(&mut w2, &m, "Glob").as_deref(), Some("glob"));
    assert_eq!(drawn(&mut w2, &m, "TabOnly"), None, "the tab it sits in is not the streamer's room");
    // the heatsync emotes switch gates the streamer's own
    w2.inventory = false;
    assert_eq!(drawn(&mut w2, &m, "ZedOwn"), None);
    assert_eq!(drawn(&mut w2, &m, "ZedPog").as_deref(), Some("zpog"));
  }

  #[test]
  fn a_title_of_a_streamer_with_a_tab_reads_that_tabs_room_and_a_failed_ask_leaves_the_globals() {
    let mut w = World::new();
    w.emotes.set(Some("c"), Provider::SevenTv, [("TabPog".into(), cdn("tab"))].into());
    w.emotes.set(None, Provider::Bttv, [("Glob".into(), cdn("glob"))].into());
    w.emotes.route_owner([("c", &[(Platform::Twitch, Box::<str>::from("c"))][..])]);
    assert_eq!(drawn(&mut w, &title_row("TabPog Glob", "c"), "TabPog").as_deref(), Some("tab"));
    assert_eq!(drawn(&mut w, &title_row("TabPog Glob", "c"), "Glob").as_deref(), Some("glob"));
    // a streamer whose ask failed: no emote of anyone else's room, the globals still draw
    let leg = (Platform::Twitch, Box::<str>::from("zed"));
    w.emotes.titles.want(&leg);
    w.emotes.titles.put(leg, None);
    let m = title_row("TabPog Glob", "zed");
    assert_eq!(drawn(&mut w, &m, "TabPog"), None);
    assert_eq!(drawn(&mut w, &m, "Glob").as_deref(), Some("glob"));
  }
}
