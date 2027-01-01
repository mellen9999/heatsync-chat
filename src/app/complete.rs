// tab / shift-tab in the message box: the first press gathers candidates for the word around the
// cursor, the next ones cycle them in place, and a tooltip over the box names the shown one
use super::App;
use crate::emotes::Provider;
use crate::emotes::draft::{Pic, Src};
use crate::emotes::mods;
use crate::i18n::{f, t};
use crate::law;
use crate::model::catalog::{self, Cycle, Page, Rec, Registry};
use crate::model::complete::{Complete, MAX, MIN_WORD, Pick, commands, emoji, people};
use crate::model::settings::ColonList;
use crate::model::slash;
use crate::net::Cmd;
use crate::net::emote_ops::EmoteCmd;
use crate::net::hs_ws::Vouch;
use crate::util::time::now_ms;

// people who spoke in this tab lately lead a bare word (ext RECENCY_WINDOW_MS / RECENCY_MAX)
const RECENT_MS: i64 = 10 * 60 * 1000;
const RECENT_MAX: usize = 150;

// the cycle tooltip's "where it's from · who sees it"
fn what(channel: bool, p: Provider) -> &'static str {
  match (channel, p) {
    (true, Provider::SevenTv) => t("app.complete.channel_7tv"),
    (true, Provider::Bttv) => t("app.complete.channel_bttv"),
    (true, Provider::Ffz) => t("app.complete.channel_ffz"),
    (true, Provider::Twitch) => t("app.complete.channel_twitch"),
    // kick only ever sits in a channel scope (a merged tab's kick channel)
    (_, Provider::Kick) => t("app.complete.channel_kick"),
    (false, Provider::SevenTv) => t("app.complete.global_7tv"),
    (false, Provider::Bttv) => t("app.complete.global_bttv"),
    (false, Provider::Ffz) => t("app.complete.global_ffz"),
    (false, Provider::Twitch) => t("app.complete.global_twitch"),
  }
}

// one of the law's candidates as tab shows it: its name, its own picture, where it is from, and who sees it
fn offered(c: &law::Candidate<Pic>, mark: Option<char>) -> Pick {
  let e = c.emote;
  // a copy of a name twitch marks itself: offered, but twitch will draw its own there
  let what = match e.src {
    _ if c.shadowed => t("app.complete.wont_show"),
    Src::Owner => t("app.complete.channel_hs"),
    Src::Channel(p) => what(true, p),
    Src::Global(p) => what(false, p),
    Src::Inventory | Src::Device => t("app.complete.your_inventory"),
    Src::Personal => t("app.complete.your_set"),
    Src::Sub => t("app.complete.your_sub"),
    Src::Follower => t("app.complete.your_follower"),
    Src::Favorite | Src::Pick => t("app.complete.favorite"),
    Src::Season => t("app.complete.holiday"),
  };
  let pic = Rec { url: e.url.into(), zero_width: e.zw, provider: e.p };
  Pick { name: e.name.into(), what, emote: true, code: None, pic: Some(pic), mark }
}

impl App {
  // your own commands that start with what's typed, ahead of the built-in ones (a built-in's name is its own)
  fn own_commands(&self, word: &str) -> Vec<Pick> {
    let low = word.to_lowercase();
    self
      .ucmds
      .iter()
      .map(|(n, _)| format!("/{n}"))
      .filter(|n| n.starts_with(&low) && !super::usercmd::builtin(&n[1..]))
      .map(|n| Pick {
        name: n.into(),
        what: t("app.complete.your_command"),
        emote: false,
        code: None,
        pic: None,
        mark: None,
      })
      .collect()
  }

  // everyone heard in any tab (the ext's username cache), for `@` and the names after a bare word's emotes
  fn everyone(&self) -> Vec<&str> {
    let mut seen = std::collections::HashSet::new();
    self.tabs.iter().flat_map(|t| t.view.chatters()).filter(|n| seen.insert(n.to_lowercase())).collect()
  }

  // the emote law's offer for `q` in the room this line goes to (docs/emote-law.md, offer): the exact name,
  // the names you use, the room's, yours, the globals. a name is the one picture typing it would send, so
  // that picture is the one tile of it. with the two places people may join
  pub(super) fn offer(&self, q: &str, limit: Option<usize>) -> (Vec<Pick>, usize, usize) {
    self.offer_at(q, limit, now_ms())
  }

  // the season in force at a moment: only with "holiday emotes first" on, and only in a month a season has
  pub(super) fn season_at(&self, ms: i64) -> Option<law::Season> {
    if !self.set.holiday_first {
      return None;
    }
    // the calendar is asked once a minute: the season ends with the year on the device's own clock, nothing else
    let minute = ms.div_euclid(60_000);
    let (at, season) = self.season_memo.get();
    if at == minute {
      return season;
    }
    let season = crate::util::time::Local::of(ms).and_then(|t| law::seasons::season_of(t.mo));
    self.season_memo.set((minute, season));
    season
  }

  // `offer` at a given moment: the clock is a parameter so a test can be in december
  pub(super) fn offer_at(&self, q: &str, limit: Option<usize>, ms: i64) -> (Vec<Pick>, usize, usize) {
    let d = self.draft();
    let mut w = d.world(&self.res.blocked, self.res.favorites.list());
    let season = self.season_at(ms);
    w.season = season;
    // the season's fetched pictures: the law is handed none until one is learned, so nothing changes before
    let pics = season.filter(|&s| self.res.variants.any(s)).map(|s| self.variant_pics(s));
    if let Some((s, pics)) = season.zip(pics.as_ref()) {
      w.tag_season(s, pics);
    }
    let usage = |n: &str| self.frecency.score(n, d.now);
    let hidden = |k: &str| w.hidden.contains(k);
    let variant = |n: &str| pics.as_ref().and_then(|m| m.get(n));
    let ctx = law::OfferCtx {
      room: w.room.as_ref(),
      own: &w.own,
      globals: &w.globals,
      catalog: &[],
      emoji: &[],
      usage: Some(&usage),
      pop: None,
      blocked: (!w.hidden.is_empty()).then_some(&hidden),
      suggest_own: self.set.suggest_inventory,
      favorites: &w.favorites,
      // the emoji are not in this offer (`candidates` sets them in), so the law's "emoji first" has nothing to move
      emoji_first: false,
      emoji_only: false,
      emoji_exact: false,
      season,
      variants: pics.is_some().then_some(&variant),
    };
    // one name, one picture, one tile: a copy of a name the room answers with another picture is not offered
    // (law::mark), so the groups end that much sooner. asked for the whole list, so the cap counts what is left
    let o = law::offer_seams(q, &ctx, None);
    let judge = w.judge();
    let (mut list, mut exact, mut room) = (Vec::new(), 0, 0);
    for (i, c) in o.list.iter().enumerate() {
      if limit.is_some_and(|n| n > 0 && list.len() >= n) {
        break;
      }
      let says = judge.says(c.emote, c.tier.as_str());
      if says.offered {
        exact += usize::from(i < o.exact);
        room += usize::from(i < o.room);
        list.push(offered(c, says.mark));
      }
    }
    (list, exact, room)
  }

  // Tab's list, and everything but the `:` list: the law's one order
  pub(super) fn candidates(&self, word: &str, slash: bool) -> Vec<Pick> {
    self.candidates_in(word, slash, None)
  }

  // the same, and for the `:` list alone (`colon` = its setting colonListOrder): emoji first puts every emoji above
  // the emotes, emoji only has none, and either way an emoji named exactly what was typed stands with the exact name
  pub(super) fn candidates_in(&self, word: &str, slash: bool, colon: Option<ColonList>) -> Vec<Pick> {
    let tab = self.tabs.get(self.active);
    let chat =
      |n: Box<str>| Pick { name: n, what: t("app.complete.chatter"), emote: false, code: None, pic: None, mark: None };
    if slash {
      let mut out = self.own_commands(word);
      let builtin = commands(word, [slash::all().into_iter().map(|c| c.name).collect()]);
      out.extend(builtin);
      return out;
    }
    let recent = tab.map_or_else(Vec::new, |t| t.view.recent_chatters(now_ms() - RECENT_MS, RECENT_MAX));
    if let Some(q) = word.strip_prefix('@') {
      let all = self.everyone();
      let found = people(q, &recent, &all, false);
      return found.into_iter().map(|(n, _)| chat(format!("@{}", n.trim_start_matches('@')).into())).collect();
    }
    // `:kek` searches emotes too, then emoji shortcodes (any length, like the ext)
    let q = word.strip_prefix(':').filter(|q| q.len() >= MIN_WORD).unwrap_or(word);
    let only = colon == Some(ColonList::EmojiOnly) && word.starts_with(':');
    let (mut out, exact, room) = if only { (Vec::new(), 0, 0) } else { self.offer(q, Some(MAX)) };
    // a bare word is a name too. the law ranks emotes; people join it where it says its groups end: the
    // person typed whole after the emote of that exact name, the other recent talkers after the names you
    // use and the room's emotes, before everything else. with no emote at all, anyone heard anywhere
    if q == word {
      let low = q.to_lowercase();
      let mut who: Vec<Box<str>> = people(q, &recent, &[], false).into_iter().map(|(n, _)| n).collect();
      // everyone else seen in any tab (its history too) follows the emotes, so a name that spoke long ago, or
      // only sits in the history, is one more Tab away. with no emote at all they lead, and a name holding the
      // word anywhere joins. read here at the press, never per keystroke
      let all: Vec<&str> = self.everyone().into_iter().filter(|n| !recent.contains(n)).collect();
      let older: Vec<Box<str>> = people(q, &[], &all, out.is_empty()).into_iter().map(|(n, _)| n).collect();
      let after = !out.is_empty();
      if !after {
        who.extend(older.iter().cloned());
      }
      let (whole, rest): (Vec<_>, Vec<_>) = who.into_iter().partition(|n| n.to_lowercase() == low);
      out.splice(room..room, rest.into_iter().map(chat));
      out.splice(exact..exact, whole.into_iter().map(chat));
      if after {
        out.extend(older.into_iter().map(chat));
      }
    }
    // an emoji takes two letters after the colon: `:3` is text
    if let Some(e) = word.strip_prefix(':').filter(|e| e.len() >= MIN_WORD) {
      let mut emoji = emoji(e);
      match colon {
        Some(ColonList::Emoji) => {
          out.splice(0..0, emoji);
        }
        Some(_) => {
          // the search lists the exact shortcode first of the emoji
          let low = e.trim_matches(':').to_ascii_lowercase();
          let n = emoji.iter().take_while(|p| p.code == Some(low.as_str())).count();
          out.splice(exact..exact, emoji.drain(..n));
          out.extend(emoji);
        }
        None => out.extend(emoji),
      }
    }
    out
  }

  // the open twitch room's follower emotes, asked on first use (tab, the picker) and again once the server's
  // answer is stale: nothing signed out, nothing for a tab that is no twitch room
  pub(super) fn follower_ask(&mut self) {
    if self.me.is_none() {
      return;
    }
    if self.tabs.get(self.active).is_none() {
      return;
    }
    let chan: Box<str> = self.draft_room().into();
    let Some(id) = self.rooms.iter().find(|r| *r.0 == *chan).map(|r| r.1.clone()) else { return };
    if self.res.emotes.follower_due(&chan, now_ms()) {
      self.net.send(Cmd::Emote(crate::net::emote_ops::EmoteCmd::Followers { room: chan, id }));
    }
  }

  pub(super) fn tab_complete(&mut self, back: bool) {
    if self.complete.is_none() {
      self.follower_ask();
      let r = self.line.word_around();
      if self.settle_modifier(r.clone()) || self.settle_overlay(r.clone()) {
        return;
      }
      let word = &self.line.text[r.clone()];
      // a lone `/word` (no arguments yet) completes commands
      let slash = r.start == 0 && word.starts_with('/') && r.end == self.line.text.trim_end().len();
      if !slash && word.chars().count() < MIN_WORD {
        return;
      }
      if self.set.tab_list && !back && !slash && self.open_tab_list(r.clone()) {
        return;
      }
      let word = &self.line.text[r.clone()];
      // tab on a `:word` takes the `:` list's own order; one character (`:3`) is a word, not a search
      let colon = word.strip_prefix(':').filter(|q| q.len() >= MIN_WORD).map(|_| self.set.colon_list);
      let matches = self.candidates_in(word, slash, colon);
      // `:nyan` is nyan to the catalogs; the pick replaces the colon too
      let q = word.strip_prefix(':').unwrap_or(word);
      let remote = !slash && colon != Some(ColonList::EmojiOnly) && catalog::eligible(q);
      if matches.is_empty() && !remote {
        self.say(f("app.complete.no_match", &[("word", word)]));
        self.bar_dirty = true;
        return self.wake();
      }
      let cycle = remote.then(|| Cycle::new(q));
      // a slash word is a command: no emote, nothing to offer again
      let typed: Box<str> = if slash { "".into() } else { word.into() };
      let near: Vec<Box<str>> = matches.iter().filter(|p| p.emote).map(|p| p.name.clone()).collect();
      self.line.checkpoint(false);
      let empty = matches.is_empty();
      self.complete = Some(Complete {
        start: r.start,
        end: r.end,
        matches,
        typed: typed.clone(),
        at: usize::MAX,
        chipped: None,
        passed: None,
        remote: cycle,
      });
      // the catalogs are asked on the first tab, local matches or not (ext): their picks join the end
      // of the cycle. nothing local: the first hit lands in the box when they answer
      self.ask_catalog(true);
      // the season's own pictures of these names (holiday emotes first) join the same way, never waited for
      self.ask_variants(&typed, near);
      if empty {
        self.input_dirty = true;
        return self.wake();
      }
    }
    let Some(c) = &mut self.complete else { return };
    let n = c.matches.len();
    if n == 0 {
      return;
    }
    // forward past the last pick holds while the catalogs have more (the ext's cycle never wraps early)
    let more = c.remote.as_ref().is_some_and(|r| !r.done());
    if !back && c.at != usize::MAX && c.at + 1 == n && more {
      self.ask_catalog(true);
      self.input_dirty = true;
      return self.wake();
    }
    c.at = match (c.at, back) {
      (usize::MAX, false) => 0,
      (usize::MAX, true) => n - 1,
      (i, false) => (i + 1) % n,
      (i, true) => (i + n - 1) % n,
    };
    // nearing the end: fetch the next page now, so the cycle rarely has to wait
    if !back && c.at + catalog::LOOKAHEAD >= n {
      self.ask_catalog(true);
    }
    self.show_pick();
  }

  // a modifier word is never an emote to complete (ext findEmoteMatches): tab settles it on its emote with
  // a space, and a bare letter right after a picture (`Okayge p`) becomes its modifier (`p!`) first
  fn settle_modifier(&mut self, r: std::ops::Range<usize>) -> bool {
    let word = &self.line.text[r.clone()];
    let after_chip = || {
      let head = self.line.text[..r.start].strip_suffix(' ')?;
      let prev = &head[head.rfind(' ').map_or(0, |i| i + 1)..];
      self.line.chips.contains(prev).then_some(())
    };
    let tok = match word.len() {
      1 if after_chip().is_some() => format!("{}!", word.to_ascii_lowercase()),
      _ => word.to_owned(),
    };
    if !mods::is(&tok) {
      return false;
    }
    self.line.checkpoint(false);
    let spaced = self.line.text[r.end..].starts_with(' ');
    self.line.replace(r.clone(), &if spaced { tok.clone() } else { format!("{tok} ") });
    self.line.cursor = r.start + tok.len() + 1;
    self.chip_spaced();
    self.input_dirty = true;
    self.wake();
    true
  }

  // ask the catalogs for the cycle's next page (a trigger resets the chase budget; a chase does not)
  fn ask_catalog(&mut self, fresh: bool) {
    let Some(c) = &mut self.complete else { return };
    let Some(r) = &mut c.remote else { return };
    self.catalog_epoch = self.catalog_epoch.wrapping_add(1);
    let Some(a) = r.ask(self.catalog_epoch, c.matches.len(), fresh) else { return };
    self.net.send(Cmd::Catalog {
      q: r.search.clone(),
      epoch: self.catalog_epoch,
      page: a.page,
      stv: a.stv,
      ffz: a.ffz,
      bttv: a.bttv,
    });
  }

  // the urls of an answer's hits that never join a cycle: a name that already means an emote here keeps it (the
  // picker's search is where another picture of a name is picked on purpose), and what you blocked
  pub(super) fn catalog_held(
    &self,
    stv: &Option<Page>,
    ffz: &Option<Page>,
    bttv: &Option<Page>,
  ) -> std::collections::HashSet<Box<str>> {
    let (d, blocked) = (self.draft(), &self.res.blocked);
    let held = |h: &&catalog::Hit| blocked.contains(&h.name, &h.url) || d.word(None, &h.name).is_some();
    stv.iter().chain(ffz).chain(bttv).flat_map(|p| &p.hits).filter(held).map(|h| h.url.clone()).collect()
  }

  // a catalog page came back. an answer to anything but the latest ask (the word moved on, the cycle
  // ended) is dropped. new picks only append, so the cycle under the user's fingers never shifts
  pub(super) fn on_catalog(&mut self, epoch: u32, stv: Option<Page>, ffz: Option<Page>, bttv: Option<Page>) {
    // a name that already means an emote here keeps it: a search look-alike never joins the cycle (the
    // picker's search is where another picture of a name is picked on purpose). nor does what you blocked
    let held = self.catalog_held(&stv, &ffz, &bttv);
    let Some(c) = &mut self.complete else { return };
    let Some(r) = c.remote.as_mut().filter(|r| r.pending && r.epoch == epoch) else { return };
    let step = r.absorb(stv, ffz, bttv, &mut c.matches, |_, u| held.contains(u));
    let (word, none, done) = (r.search.clone(), c.matches.is_empty(), r.done());
    if step.chase {
      self.ask_catalog(false);
    } else if none && done {
      self.complete = None;
      self.say(f("app.complete.no_match", &[("word", &word)]));
      self.bar_dirty = true;
    } else if step.first {
      c.at = 0;
      self.show_pick();
    }
    self.prefetch_ahead();
    self.input_dirty = true;
    self.wake();
  }

  // the picks of a line worth telling anyone (`Draft::told`): what a ticket files for a line sent with no login,
  // what `ship_picks` vouches and saves, and what your own row draws
  pub(super) fn told_picks(&self, text: &str, picks: &Registry) -> Vec<(Box<str>, crate::model::catalog::Rec)> {
    self.draft().told(&self.res.blocked, text, picks)
  }

  // a line is leaving with the picks made in it (tab, the picker, a clicked emote). a pick that is not
  // what the word would have sent anyway is told to the room (`emotes:used`, the vouches returned), so
  // everyone draws the picture you saw in the box. one that is not here yet (not yours, not the room's, not
  // a global) also joins your heatsync inventory, as on the site; another emote you own under that name is
  // swapped for the one you picked, on purpose. the line never waits on the add (rule 7): the room draws
  // from the vouch while it lands, and a swap that fails leaves your old emote in place. never what you
  // block, and never over a name twitch marks itself on twitch (twitch draws its own whatever we say)
  pub(super) fn ship_picks(&mut self, text: &str, picks: &Registry) -> Vec<Vouch> {
    if picks.is_empty() {
      return Vec::new();
    }
    let told = self.told_picks(text, picks);
    // what is saved: the season's own picture of a name is the line's pick only, and the plain copy it stood beside
    // takes its place (an add, never a swap); a plain pick is saved as it stands. read with no season's end in it:
    // the season ending changes no save (a pick taken in december and sent on jan 1 still files its plain copy)
    let ever = crate::emotes::draft::Draft { variants: None, ..self.draft() };
    let saves = self.to_save(picks, ever.told(&self.res.blocked, text, picks));
    if self.me.is_none() {
      // no account: the pick is kept on this device, and a ticket carries it (mint_ticket)
      self.save_sent(saves);
      return Vec::new();
    }
    let vouches = told
      .iter()
      .map(|(name, rec)| Vouch { name: name.clone(), url: rec.url.clone(), provider: rec.provider })
      .collect();
    let adds = self.pick_adds(&self.draft(), self.draft_room(), saves);
    for cmd in adds {
      self.net.send(Cmd::Emote(cmd));
    }
    vouches
  }

  // the picks of a line as they are to be saved, each `(name, picture, plain)`. the season's own picture of a name
  // (holiday emotes first, kept for any season: toggling or the season ending changes nothing) is never saved: the
  // plain copy it stood beside is (`plain`: an add only, never a swap of what you own), and none known = nothing
  pub(super) fn to_save(
    &self,
    picks: &crate::model::catalog::Registry,
    told: Vec<(Box<str>, crate::model::catalog::Rec)>,
  ) -> Vec<(Box<str>, crate::model::catalog::Rec, bool)> {
    let v = &self.res.variants;
    told
      .into_iter()
      .filter_map(|(name, rec)| {
        if !v.holds(&name, &rec.url) {
          return Some((name, rec, false));
        }
        let plain =
          picks.plain(&name).filter(|p| !v.holds(&name, &p.url) && !self.res.blocked.contains(&name, &p.url))?;
        Some((name, plain.clone(), true))
      })
      .collect()
  }

  // what the picks of a sent line ask of your inventory, read in the room `d` and `chan` name (none: a dm, a post):
  // a pick that is already yours, already the room's, already a global, or a name twitch marks itself is nothing;
  // one not yet yours is an add; another emote you own under that name is swapped for it. the season's own picture of
  // a name (holiday emotes first) is the line's pick only: never an add or a swap, whatever the setting says by now
  pub(super) fn pick_adds(
    &self,
    d: &crate::emotes::draft::Draft,
    chan: &str,
    told: Vec<(Box<str>, crate::model::catalog::Rec, bool)>,
  ) -> Vec<EmoteCmd> {
    let res = &self.res;
    let mut adds = Vec::new();
    for (name, rec, plain) in told {
      let owned = d.me.and_then(|id| res.senders.peek(id, &name, d.now)).map(|e| &*e.url);
      let here = |e: Option<&crate::emotes::Emote>| e.is_some_and(|e| e.url == rec.url);
      let room = d.leg.is_some_and(|p| here(res.emotes.channel_on(chan, p, &name)));
      // twitch draws its own emote of a name wherever it goes: never a heatsync emote under it
      let twitch = res.emotes.twitch_global(&name).is_some() || res.emotes.sub(chan, &name).is_some();
      // the plain copy a season copy stood beside is only ever an add: a name you own is left as it is
      if room
        || twitch
        || owned == Some(&*rec.url)
        || (owned.is_none() && here(res.emotes.global(&name)))
        || (plain && owned.is_some())
      {
        continue;
      }
      let (url, zero_width) = (rec.url, rec.zero_width);
      adds.push(match owned {
        Some(_) => EmoteCmd::Swap { name, url, zero_width },
        None => EmoteCmd::Add { name, url, hash: None, zero_width },
      });
    }
    adds
  }

  // put the cycle's current candidate in the box, followed by one space to keep typing (kept, not
  // doubled, while cycling). an emote shows as its picture; the one it replaces stops showing
  pub(super) fn show_pick(&mut self) {
    let Some(c) = &mut self.complete else { return };
    let Some((pick, pic)) = c.matches.get(c.at).map(|m| (m.name.clone(), m.pic.clone())) else { return };
    // the cycle holds the word's place in the line it began on: a line put in the box since (a history line, a
    // post to edit, a command's text) leaves that place meaningless, so the cycle is over
    let t = &self.line.text;
    if c.end > t.len() || c.start > c.end || !t.is_char_boundary(c.start) || !t.is_char_boundary(c.end) {
      self.complete = None;
      return;
    }
    if let Some(old) = c.chipped.take() {
      self.line.chips.remove(&old);
    }
    // the candidate stepped onto is this draft's pick for its name: the box draws that picture and the
    // line ships it. a step only passed gives its name back as it found it, so an earlier pick of that
    // name in the same message stays
    if let Some((name, was)) = c.passed.take() {
      self.line.picks.put(&name, was);
    }
    if let Some(rec) = pic {
      // the season's own picture of the name stands before the plain copy it is offered beside: the one a send saves
      let v = &self.res.variants;
      let plain = v.holds(&pick, &rec.url).then(|| {
        let next = c.matches.iter().skip(c.at + 1);
        next.filter(|m| m.name == pick).filter_map(|m| m.pic.clone()).find(|p| !v.holds(&pick, &p.url))
      });
      c.passed = Some((pick.clone(), self.line.picks.put(&pick, Some(rec))));
      self.line.picks.set_plain(&pick, plain.flatten());
    }
    self.line.replace(c.start..c.end, &pick);
    c.end = c.start + pick.len();
    if !self.line.text[c.end..].starts_with(' ') {
      self.line.insert(" ");
    } else {
      self.line.cursor = c.end + 1;
    }
    if let Some((name, _)) = c.emote()
      && !self.line.chips.contains(name)
    {
      self.line.chips.insert(name.into());
      c.chipped = Some(name.into());
    }
    self.input_dirty = true;
    self.prefetch_ahead();
    self.wake();
  }
}

#[cfg(test)]
mod tests {
  use crate::app::App;
  use crate::model::catalog::Page;
  use crate::net::emote_ops::EmoteCmd;
  use crate::net::{Cmd, Net};
  use crate::util::time::now_ms;

  // suggestInventoryEmotes: your own inventory is offered in tab-complete, or it is not
  #[test]
  fn your_inventory_is_suggested_only_while_its_switch_is_on() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
    let row = serde_json::json!({"custom_name": "zzmine", "url": "https://cdn.7tv.app/emote/x/1x.webp", "width": 32,
      "height": 32, "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(1, "zzmine", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    let has = |app: &App| app.candidates("zzmi", false).iter().any(|p| &*p.name == "zzmine");
    assert!(has(&app));
    app.set.suggest_inventory = false;
    assert!(!has(&app));
  }

  pub(super) fn signed_in(app: &mut App) {
    app.me = Some(crate::net::auth::Me {
      username: "me_dev".into(),
      platform: "twitch".into(),
      twitch: Some("me_dev".into()),
      twitch_id: Some(1),
      names: vec!["me_dev".into()],
      kick: None,
      youtube: None,
      packs: vec![],
    });
  }

  pub(super) fn hit(name: &str, id: &str) -> crate::model::catalog::Hit {
    crate::model::catalog::Hit {
      name: name.into(),
      url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
      source: crate::model::catalog::Source::SevenTv,
      zero_width: false,
    }
  }

  fn page(hits: Vec<crate::model::catalog::Hit>, more: bool) -> Page {
    Page { hits, more }
  }

  pub(super) fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter(|c| matches!(c, Cmd::Catalog { .. } | Cmd::Emote(_) | Cmd::Hs(_) | Cmd::Send { .. }))
      .collect()
  }

  // your twitch sub emotes (dellor's delloreat) are tab-completed and shown in the box
  #[test]
  fn sub_emotes_tab_complete() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let url = "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_x/default/dark/1.0";
    let e = crate::emotes::Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set_subs([("delloreat".into(), e)].into());
    let c = app.candidates("delloreat", false);
    assert!(c.iter().any(|p| &*p.name == "delloreat" && p.what == "your sub emote · all twitch"), "{:?}", c.len());
    assert!(app.candidates(":dellore", false).iter().any(|p| &*p.name == "delloreat"));
    assert_eq!(app.box_url("delloreat").as_deref(), Some(url));
  }

  // nl_demo1's room: typed all lowercase, your sub emote of that exact name comes first, ahead of the room's 7tv
  // emote that only starts with it (kr_exbird gave kr_exBirdge alone)
  #[test]
  fn a_lowercase_word_tabs_to_your_sub_emote_of_that_name_before_a_longer_room_emote() {
    use crate::emotes::Provider;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["nl_demo1".into()], false);
    let e = |u: &str| crate::emotes::Emote { url: u.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    let sub = "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_bird/default/dark/1.0";
    app.res.emotes.set(
      Some("nl_demo1"),
      Provider::SevenTv,
      [("kr_exBirdge".into(), e("https://cdn.7tv.app/emote/B1/1x.webp"))].into(),
    );
    // a twitch login with no heatsync account: the list comes off twitch (net/twitch_sets.rs), not the account
    app.on_net(crate::net::NetEvent::TwitchSubEmotes([("kr_exBird".into(), e(sub))].into()));
    let names: Vec<String> = app.candidates("kr_exbird", false).iter().map(|p| p.name.to_string()).collect();
    assert_eq!(names.first().map(String::as_str), Some("kr_exBird"), "{names:?}");
    assert!(names.iter().any(|n| n == "kr_exBirdge"), "{names:?}");
    app.line.insert("kr_exbird");
    app.tab_complete(false);
    assert_eq!(app.line.text.trim_end(), "kr_exBird");
  }

  // a follower emote is tab-completed in its own room and nowhere else
  #[test]
  fn follower_emotes_tab_complete_in_their_room_only() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let url = "https://static-cdn.jtvnw.net/emoticons/v2/9/static/dark/3.0";
    let e = crate::emotes::Emote { url: url.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set_followers("elsewhere", [("ChanHey".into(), e.clone())].into());
    assert!(
      app.candidates("ChanHey", false).iter().all(|p| &*p.name != "ChanHey"),
      "another room's is plain text here"
    );
    app.res.emotes.set_followers("fo_one", [("ChanHey".into(), e)].into());
    let c = app.candidates("ChanHey", false);
    assert!(
      c.iter().any(|p| &*p.name == "ChanHey" && p.what == "your follower emote · this room only"),
      "{:?}",
      c.len()
    );
    assert_eq!(app.box_url("ChanHey").as_deref(), Some(url));
  }

  // setting tab_list: tab on a bare word opens the emote list instead of completing in place (ext 1de19fe5)
  #[test]
  fn tab_opens_the_emote_list_only_when_the_setting_is_on() {
    use winit::keyboard::{Key, NamedKey};
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    let rows: Vec<_> = ["zzlistA", "zzlistB"]
      .iter()
      .map(|n| {
        serde_json::json!({"custom_name": n, "url": "https://cdn.7tv.app/emote/x/1x.webp", "width": 32,
        "height": 32, "added_at": "2026-10-30T22:26:51.099Z"})
      })
      .collect();
    app.res.senders.lookup(1, "zzlistA", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!(rows)));
    // off (the default): the classic tab completes in place and opens no list
    app.line.insert("say zzli");
    app.tab_complete(false);
    assert!(app.sug.list.is_none() && app.line.text.starts_with("say zzlist"), "{}", app.line.text);
    // on: the first tab lists, the text is untouched, down moves, enter inserts
    app.complete = None;
    app.line = Default::default();
    app.set.tab_list = true;
    app.line.insert("say zzli");
    app.tab_complete(false);
    let s = app.sug.list.as_ref().expect("the list is open");
    assert_eq!((s.items.len(), s.sel, app.line.text.as_str()), (2, 0, "say zzli"));
    app.sync_suggest();
    assert!(app.sug.list.is_some(), "nothing typed keeps it open");
    assert!(app.suggest_key(&Key::Named(NamedKey::ArrowDown)));
    assert!(app.suggest_key(&Key::Named(NamedKey::Enter)));
    assert!(app.sug.list.is_none() && app.line.text.starts_with("say zzlist"), "{}", app.line.text);
    // esc closes without touching the text
    app.complete = None;
    app.line = Default::default();
    app.line.insert("say zzli");
    app.tab_complete(false);
    assert!(app.suggest_key(&Key::Named(NamedKey::Escape)));
    assert_eq!((app.sug.list.is_none(), app.line.text.as_str()), (true, "say zzli"));
    // one letter is no word; a word nothing matches falls back to the classic tab
    for typed in ["z", "qqxxnothing"] {
      app.complete = None;
      app.line = Default::default();
      app.line.insert(typed);
      app.tab_complete(false);
      assert!(app.sug.list.is_none(), "{typed}");
    }
  }

  // the first tab asks the catalogs even with a local match, and `:word` asks for the word
  #[test]
  fn first_tab_searches_the_catalogs_with_or_without_a_colon() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    // more local matches than the cycle's lookahead, so only the first-tab ask can reach the catalogs
    let rows: Vec<_> = ["zzcatHere"]
      .into_iter()
      .chain((0..20).map(|_| ""))
      .enumerate()
      .map(|(i, n)| {
        let name = if n.is_empty() { format!("zzcatHere{i}") } else { n.into() };
        serde_json::json!({"custom_name": name, "url": format!("https://cdn.7tv.app/emote/x{i}/1x.webp"),
        "width": 32, "height": 32, "added_at": "2026-10-30T22:26:51.099Z"})
      })
      .collect();
    signed_in(&mut app);
    app.res.senders.lookup(1, "zzcatHere", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!(rows)));
    for typed in ["zzcat", ":zzcat"] {
      app.complete = None;
      app.line = Default::default();
      app.line.insert(&format!("say {typed}"));
      app.tab_complete(false);
      assert!(
        matches!(asked(&mut rx).as_slice(), [Cmd::Catalog { q, .. }] if &**q == "zzcat"),
        "{typed} asks the catalogs for zzcat"
      );
      assert_eq!(app.line.text, "say zzcatHere ", "{typed}: the local match shows meanwhile");
    }
  }

  // the route's real answer for `vi_exarrive` (tests/fixtures) goes through the real parse and the real cycle:
  // signed out, lowercase typed, no such emote in the room, the exact name is the first pick
  #[test]
  fn a_lowercase_word_tabs_to_the_catalogs_exact_emote() {
    use crate::net::NetEvent;
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    crate::heatsync::content::set_shown([]);
    app.line.insert("say vi_exarrive");
    app.tab_complete(false);
    let epoch = match asked(&mut rx).as_slice() {
      [Cmd::Catalog { q, epoch, stv: true, .. }] if &**q == "vi_exarrive" => *epoch,
      _ => panic!("one catalog ask for vi_exarrive"),
    };
    let v: serde_json::Value =
      serde_json::from_str(include_str!("../../tests/fixtures/emote_search_vi_exarrive.json")).unwrap();
    app.on_net(NetEvent::Catalog { epoch, stv: Some(crate::model::catalog::parse_7tv(&v)), ffz: None, bttv: None });
    let c = app.complete.as_ref().expect("the cycle is open");
    let names: Vec<&str> = c.matches.iter().map(|p| &*p.name).collect();
    assert_eq!(names.first(), Some(&"Vi_exArrive"), "{names:?}");
    assert_eq!(app.line.text, "say Vi_exArrive ");
  }

  // IDK means an emote here; the catalogs hold another IDK. tab never offers the look-alike (the name typed
  // in full keeps its one meaning), and the picker's search is where the other one is picked on purpose:
  // the box shows it, and sending it puts it in your inventory (swapping out an IDK you already had)
  #[test]
  fn another_emote_of_a_name_is_never_in_tab_and_is_picked_on_purpose_in_the_picker() {
    use crate::emotes::{Emote, Provider};
    use crate::model::catalog::Rec;
    use crate::net::NetEvent;
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    let url = |id: &str| format!("https://cdn.7tv.app/emote/{id}/1x.webp");
    let e = |id: &str| Emote { url: url(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(None, Provider::SevenTv, [("IDK".into(), e("CHAN"))].into());
    for (owned, swap) in [(None, false), (Some("OLD"), true)] {
      if let Some(o) = owned {
        let row = serde_json::json!({"custom_name": "IDK", "url": url(o), "width": 32, "height": 32,
          "added_at": "2026-10-30T22:26:51.099Z"});
        app.res.senders.lookup(1, "IDK", 0);
        app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
      }
      (app.complete, app.line) = (None, Default::default());
      app.line.insert("lol IDK");
      app.tab_complete(false);
      let epoch = match asked(&mut rx).as_slice() {
        [Cmd::Catalog { epoch, .. }] => *epoch,
        _ => panic!("one catalog ask"),
      };
      let before: Vec<Box<str>> = app.complete.as_ref().unwrap().matches.iter().map(|p| p.name.clone()).collect();
      app.on_net(NetEvent::Catalog {
        epoch,
        stv: Some(page(vec![hit("IDK", "CHAN"), hit("IDK", "OTHER"), hit("IDKnew", "NEW")], false)),
        ffz: None,
        bttv: None,
      });
      let names: Vec<&str> = app.complete.as_ref().unwrap().matches.iter().map(|p| &*p.name).collect();
      assert_eq!(names.len(), before.len() + 1, "only the name nothing here answers joined: {names:?}");
      assert_eq!(names.last(), Some(&"IDKnew"));
      // the picker's tile of the other IDK: the box shows it
      (app.complete, app.line) = (None, Default::default());
      app.insert_pick("IDK", Rec::of(&hit("IDK", "OTHER")));
      assert_eq!(app.box_url("IDK").as_deref(), Some(&*url("OTHER")));
      app.send();
      let sent = asked(&mut rx);
      let cmd =
        sent.iter().find_map(|c| if let Cmd::Emote(e) = c { Some(e) } else { None }).expect("an inventory change");
      match (swap, cmd) {
        (false, EmoteCmd::Add { name, url: u, .. }) | (true, EmoteCmd::Swap { name, url: u, .. }) => {
          assert_eq!((&**name, &**u), ("IDK", &*url("OTHER")))
        }
        _ => panic!("wrong inventory change (swap expected: {swap})"),
      }
    }
  }

  // tab with nothing local asks the catalogs, a stale answer is dropped, the live one fills the cycle
  // (box only), and sending the tabbed name adds it to your inventory exactly once
  #[test]
  fn catalog_tab_search_cycle_and_the_pick_is_added_on_send() {
    use crate::net::NetEvent;
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    app.line.insert("say zzcat");
    app.tab_complete(false);
    let ask = asked(&mut rx);
    let (epoch, page_no) = match ask.as_slice() {
      [Cmd::Catalog { q, epoch, page, stv: true, ffz: true, bttv: true }] if &**q == "zzcat" => (*epoch, *page),
      _ => panic!("one catalog ask"),
    };
    assert_eq!(page_no, 1);
    assert_eq!(app.complete.as_ref().and_then(|c| c.tip()).as_deref(), Some("searching 7tv · ffz…"));
    assert_eq!(app.line.text, "say zzcat", "nothing in the box yet");
    // tab while waiting does nothing and asks nothing more
    app.tab_complete(false);
    assert!(asked(&mut rx).is_empty());
    // an answer to some other ask is dropped
    app.on_net(NetEvent::Catalog {
      epoch: epoch.wrapping_add(9),
      stv: Some(page(vec![hit("zzcatStale", "S1")], false)),
      ffz: None,
      bttv: None,
    });
    assert!(app.complete.as_ref().unwrap().matches.is_empty());
    let hits = vec![hit("zzcatLol", "A1"), hit("zzcat", "A2"), hit("zzcatWide", "A3")];
    app.on_net(NetEvent::Catalog { epoch, stv: Some(page(hits, false)), ffz: None, bttv: None });
    // the exact name leads, and the first hit went into the box with its picture
    let c = app.complete.as_ref().unwrap();
    assert_eq!(c.matches.iter().map(|p| &*p.name).collect::<Vec<_>>(), ["zzcat", "zzcatLol", "zzcatWide"]);
    assert_eq!(app.line.text, "say zzcat ");
    assert!(app.line.chips.contains("zzcat"));
    assert_eq!(app.box_url("zzcat").as_deref(), Some("https://cdn.7tv.app/emote/A2/1x.webp"));
    assert!(app.complete.as_ref().unwrap().tip().unwrap().starts_with("1/3 zzcat · catalog · 7tv"));
    // chat never sees it: the render path only knows the channel's sets and senders' inventories
    assert!(app.res.emotes.channel("fo_one", "zzcat").is_none() && app.res.emotes.global("zzcat").is_none());
    assert!(app.res.senders.peek(1, "zzcat", now_ms()).is_none());
    // cycle on: the catalog is exhausted (a short page), so it wraps and asks nothing
    app.tab_complete(false);
    assert_eq!(app.line.text, "say zzcatLol ");
    assert!(!app.line.chips.contains("zzcat"), "the chip follows the pick");
    app.tab_complete(false);
    app.tab_complete(false);
    assert_eq!(app.line.text, "say zzcat ");
    assert!(asked(&mut rx).is_empty());
    // end the cycle on zzcatLol and send: it is the one that gets added, once. zzcatWide was only passed
    // on the way round, so typed by hand it is a word (a step you only passed is no pick)
    app.tab_complete(false);
    app.complete = None;
    assert!(app.line.picks.get("zzcatLol").is_some());
    assert!(app.line.picks.get("zzcat").is_none() && app.line.picks.get("zzcatWide").is_none());
    app.line.insert("zzcatLol hello zzcatLol zzcatWide zzcatNever");
    app.send();
    let sent = asked(&mut rx);
    let adds: Vec<_> = sent
      .iter()
      .filter_map(|c| match c {
        Cmd::Emote(EmoteCmd::Add { name, url, hash, zero_width }) => {
          Some((&**name, &**url, hash.is_none(), *zero_width))
        }
        _ => None,
      })
      .collect();
    assert_eq!(
      adds,
      [("zzcatLol", "https://cdn.7tv.app/emote/A1/1x.webp", true, false)],
      "only the name the cycle ended on, once"
    );
    assert!(sent.iter().any(|c| matches!(c, Cmd::Send { text, .. } if text.contains("zzcatLol hello"))));
    // rule 7: the line never waits on those adds, and the room is told what was picked, once per room
    let vouched: Vec<_> = sent
      .iter()
      .filter_map(|c| match c {
        Cmd::Hs(crate::net::hs_ws::Cmd::Used(p, chan, v)) => {
          Some((*p, chan.to_string(), v.iter().map(|e| (e.name.to_string(), e.provider)).collect::<Vec<_>>()))
        }
        _ => None,
      })
      .collect();
    assert_eq!(
      vouched,
      [(crate::model::message::Platform::Twitch, "fo_one".to_string(), vec![("zzcatLol".to_string(), "7tv")])]
    );
    assert!(app.line.picks.is_empty(), "the picks left with their message");
    app.line.insert("zzcatLol");
    app.send();
    let again = asked(&mut rx);
    assert!(
      again.iter().all(|c| !matches!(c, Cmd::Emote(_) | Cmd::Hs(crate::net::hs_ws::Cmd::Used(..)))),
      "added once, vouched once"
    );
  }

  // a name you own, block or get as a global is never added; logged out adds nothing; blocked names
  // never surface from the catalog
  #[test]
  fn a_sent_pick_skips_owned_blocked_and_logged_out() {
    use crate::emotes::block::Scope;
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let url = |i: &str| format!("https://cdn.7tv.app/emote/{i}/1x.webp");
    let mut picks = crate::model::catalog::Registry::default();
    for (n, i) in [("aaown", "1"), ("aablk", "2"), ("aaok", "3")] {
      picks.track(&hit(n, i));
    }
    assert!(app.ship_picks("aaok", &picks).is_empty());
    assert!(asked(&mut rx).is_empty(), "logged out");
    signed_in(&mut app);
    let row = serde_json::json!({"custom_name": "aaown", "url": url("1"), "width": 32, "height": 32,
      "added_at": "2026-10-30T22:26:51.099Z"});
    app.res.senders.lookup(1, "aaown", 0);
    app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    app.res.blocked.block("aablk", &url("2"), Scope::Hs);
    let vouched = app.ship_picks("aaown aablk aaok", &picks);
    assert_eq!(
      vouched.iter().map(|v| &*v.name).collect::<Vec<_>>(),
      ["aaok"],
      "the pick of what the word already is says nothing"
    );
    let names: Vec<_> = asked(&mut rx)
      .into_iter()
      .filter_map(|c| match c {
        Cmd::Emote(EmoteCmd::Add { name, .. }) => Some(name),
        _ => None,
      })
      .collect();
    assert_eq!(names, ["aaok".into()]);
    // a blocked name is filtered out of a catalog page
    let mut cy = crate::model::catalog::Cycle::new("aa");
    let mut m = Vec::new();
    cy.ask(1, 0, true);
    let blocked = |n: &str, u: &str| app.res.blocked.contains(n, u);
    cy.absorb(Some(page(vec![hit("aablk", "2"), hit("aafine", "4")], false)), None, None, &mut m, blocked);
    assert_eq!(m.iter().map(|p| &*p.name).collect::<Vec<_>>(), ["aafine"]);
  }

  // local hits first; nearing the end asks for the next page, the cycle holds at the end until it
  // lands, the new picks append behind what was cycled
  #[test]
  fn catalog_page_comes_in_near_the_end_and_holds_there() {
    use crate::emotes::{Emote, Provider};
    use crate::net::NetEvent;
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let e = |i: &str| Emote {
      url: format!("https://cdn.7tv.app/emote/{i}/1x.webp").into(),
      w: 28,
      h: 28,
      zero_width: false,
      season: None,
      cw: 0,
    };
    app.res.emotes.set(None, Provider::SevenTv, [("qqone".into(), e("L1")), ("qqtwo".into(), e("L2"))].into());
    app.line.insert("qq");
    app.tab_complete(false);
    let first = asked(&mut rx);
    let epoch = match first.as_slice() {
      [Cmd::Catalog { epoch, page: 1, .. }] => *epoch,
      _ => panic!("two local hits is within the lookahead: the first page is asked at once"),
    };
    assert_eq!(app.line.text, "qqone ");
    app.tab_complete(false);
    assert_eq!(app.line.text, "qqtwo ");
    // at the end with an ask out: held, not wrapped
    app.tab_complete(false);
    assert_eq!(app.line.text, "qqtwo ");
    assert!(asked(&mut rx).is_empty());
    assert!(app.complete.as_ref().unwrap().tip().unwrap().contains("searching"));
    app.on_net(NetEvent::Catalog {
      epoch,
      stv: Some(page(vec![hit("qqone", "L1"), hit("qqthree", "R2")], true)),
      ffz: None,
      bttv: None,
    });
    assert_eq!(app.complete.as_ref().unwrap().matches.len(), 3, "the very emote a local already is, is dropped");
    assert_eq!(app.line.text, "qqtwo ", "the pick under the cursor did not move");
    app.tab_complete(false);
    assert_eq!(app.line.text, "qqthree ");
    // 7tv said it has more, but the route has one page: nothing is asked again
    app.tab_complete(false);
    assert!(asked(&mut rx).is_empty(), "no page 2");
  }

  fn url7(id: &str) -> String {
    format!("https://cdn.7tv.app/emote/{id}/1x.webp")
  }

  // the same word W in every source at once, for the composer rules below: the channel's ffz, a global 7tv,
  // and (when `own`) W in your own inventory
  fn w_everywhere(app: &mut App, own: bool) {
    everywhere(app, "W", own);
  }

  // holidayEmotesFirst: a season's emotes lead their bucket only with the setting on and in the season's month
  #[test]
  fn holiday_emotes_first_needs_the_setting_and_the_month() {
    use crate::emotes::{Emote, Provider};
    use crate::util::time::parse_iso;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let e = |id: &str, season| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season, cw: 0 };
    let tagged = Some(crate::law::Season::Christmas);
    app.res.emotes.set(
      Some("fo_one"),
      Provider::SevenTv,
      [("pepe".into(), e("A", None)), ("pepeSad".into(), e("B", tagged)), ("pepeXmas".into(), e("C", None))].into(),
    );
    let names = |app: &App, at: &str| -> Vec<String> {
      let ms = parse_iso(at).unwrap();
      app.offer_at("pep", None, ms).0.iter().map(|p| p.name.to_string()).collect()
    };
    let (dec, jun) = ("2026-12-15T12:00:00Z", "2026-06-15T12:00:00Z");
    let plain = ["pepe", "pepeSad", "pepeXmas"];
    assert_eq!(names(&app, dec), plain, "setting off: december changes nothing");
    app.set.holiday_first = true;
    assert_eq!(names(&app, jun), plain, "setting on, no season in june: unchanged");
    assert_eq!(names(&app, dec), ["pepeSad", "pepeXmas", "pepe"], "setting on in december: a tag and a name lead");
    assert_eq!(
      app.offer_at("pepe", None, parse_iso(dec).unwrap()).0[0].name.as_ref(),
      "pepeXmas",
      "the season's twin of the word leads the exact name"
    );
    assert_eq!(app.season_at(parse_iso("2026-10-15T12:00:00Z").unwrap()), Some(crate::law::Season::Halloween));
  }

  // the season's twin of the typed word stands ahead of the exact name, and the exact seam (where the `:` list
  // splices the exact emoji, and a whole name of a person) falls after both
  #[test]
  fn the_season_twin_leads_and_the_exact_seam_follows_it() {
    use crate::emotes::{Emote, Provider};
    use crate::util::time::parse_iso;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(
      Some("fo_one"),
      Provider::SevenTv,
      [("cat".into(), e("A")), ("catXmas".into(), e("B")), ("catJAM".into(), e("C"))].into(),
    );
    app.set.holiday_first = true;
    let (list, exact, _) = app.offer_at("cat", None, parse_iso("2026-12-15T12:00:00Z").unwrap());
    let names: Vec<&str> = list.iter().map(|p| p.name.as_ref()).collect();
    assert_eq!((names.as_slice(), exact), (["catXmas", "cat", "catJAM"].as_slice(), 2));
    let (list, exact, _) = app.offer_at("cat", None, parse_iso("2026-06-15T12:00:00Z").unwrap());
    assert_eq!((list[0].name.as_ref(), exact), ("cat", 1), "out of season: no twin");
  }

  // colonListOrder: "emoji first" puts every emoji above the emotes after a colon; a bare word ignores it,
  // and inside each part the law's order stays (the room's emote still leads the emotes)
  #[test]
  fn emoji_first_reorders_the_colon_list_and_never_a_bare_word() {
    use crate::emotes::{Emote, Provider};
    use crate::model::settings::ColonList;
    use crate::model::suggest::Kind;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let e = Emote { url: url7("CATJAM").into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(Some("fo_one"), Provider::Ffz, [("catJAM".into(), e)].into());
    let names = |app: &App, colon: Option<ColonList>| -> Vec<String> {
      app.candidates_in(":cat", false, colon).iter().map(|p| p.name.to_string()).collect()
    };
    let (emotes_first, emoji_first) = (names(&app, None), names(&app, Some(ColonList::Emoji)));
    assert_eq!(emotes_first[0], "catJAM", "emotes first: the room's emote leads");
    assert_eq!(emoji_first[0], "🐱", "emoji first: the cat leads");
    let (j, c) =
      (emoji_first.iter().position(|n| n == "catJAM").unwrap(), emoji_first.iter().position(|n| n == "🐱").unwrap());
    assert!(c < j && emoji_first[..j].iter().all(|n| n != "catJAM"), "{emoji_first:?}");
    let mut a = emotes_first.clone();
    let mut b = emoji_first.clone();
    a.sort();
    b.sort();
    assert_eq!(a, b, "the same candidates, reordered");
    // the list reads the setting; Tab's candidates never do
    app.set.colon_list = ColonList::Emoji;
    app.line.insert(":cat");
    app.sync_suggest();
    let s = app.sug.list.as_ref().expect("the `:` list is open");
    assert_eq!((s.kind, &*s.items[0].name), (Kind::Emote, "🐱"));
    assert_eq!(&*app.candidates("cat", false)[0].name, "catJAM", "a bare word keeps the law's order");
  }

  // after a colon an emoji named exactly what was typed stands with the exact name, after nothing
  #[test]
  fn the_colon_list_leads_with_the_exact_emoji() {
    use crate::emotes::{Emote, Provider};
    use crate::model::settings::ColonList;
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(Some("fo_one"), Provider::Ffz, [("catJAM".into(), e("CATJAM"))].into());
    let list = |app: &App, colon: Option<ColonList>, w: &str| -> Vec<String> {
      app.candidates_in(w, false, colon).iter().map(|p| p.name.to_string()).collect()
    };
    let colon = Some(ColonList::Emotes);
    assert_eq!(list(&app, colon, ":cat")[0], "🐱", "the exact emoji leads the `:` list");
    assert_eq!(list(&app, colon, ":cat")[1], "catJAM");
    assert_eq!(list(&app, None, ":cat")[0], "catJAM", "tab's candidates never carry it");
    let t = list(&app, None, ":cat");
    assert!(
      t.iter().position(|n| n == "catJAM") < t.iter().position(|n| n == "🐱"),
      "the emoji stay last there: {t:?}"
    );
    assert_eq!(list(&app, colon, ":ca")[0], "catJAM", "no emoji of that exact name: the emoji stay last");
    // the room's emote of that exact name keeps the lead; the emoji of the name follows it
    app.res.emotes.set(
      Some("fo_one"),
      Provider::Ffz,
      [("cat".into(), e("CAT")), ("catJAM".into(), e("CATJAM"))].into(),
    );
    let l = list(&app, colon, ":cat");
    assert_eq!((l[0].as_str(), l[1].as_str(), l[2].as_str()), ("cat", "🐱", "catJAM"), "{l:?}");
    // the list itself reads it from the setting
    app.set.colon_list = ColonList::Emotes;
    app.line.insert(":cat");
    app.sync_suggest();
    assert_eq!(&*app.sug.list.as_ref().unwrap().items[0].name, "cat");
  }

  // `:night` with nothing set: the two night emoji lead the list, the emotes follow, and Tab takes the top row
  #[test]
  fn the_colon_list_leads_with_emoji_unless_told_otherwise() {
    use crate::emotes::{Emote, Provider};
    use winit::keyboard::{Key, NamedKey};
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(
      Some("fo_one"),
      Provider::Ffz,
      [("nightBot".into(), e("NIGHT")), (":3".into(), e("CAT"))].into(),
    );
    app.line.insert(":night");
    app.sync_suggest();
    let top: Vec<&str> = app.sug.list.as_ref().unwrap().items.iter().take(3).map(|p| &*p.name).collect();
    assert_eq!(top, ["🌃", "🌉", "nightBot"]);
    app.on_key(Key::Named(NamedKey::Tab), None);
    assert_eq!(app.line.text.trim_end(), "🌃", "tab takes the top row");
    // ":3" is a word: tab puts the emote of that name
    app.line.load(":3".into());
    app.sync_suggest();
    app.on_key(Key::Named(NamedKey::Tab), None);
    assert_eq!(app.line.text.trim_end(), ":3");
    // the list shut: tab takes the same first row
    app.line.load(":night".into());
    app.complete = None;
    app.sug.list = None;
    app.tab_complete(false);
    assert_eq!(app.line.text.trim_end(), "🌃");
    // a bare word has no emoji
    app.line.load("night".into());
    app.complete = None;
    app.sug.list = None;
    app.tab_complete(false);
    assert_eq!(app.line.text.trim_end(), "nightBot");
  }

  #[test]
  fn tab_leaves_a_one_letter_colon_word_as_text() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let mut tab = |w: &str| {
      app.line.load(w.into());
      app.complete = None;
      app.tab_complete(false);
      app.line.text.trim_end().to_string()
    };
    assert_eq!(tab(":3"), ":3");
    assert_eq!(tab(":)"), ":)");
    let ni = tab(":ni");
    assert!(ni != ":ni" && !ni.is_ascii(), "{ni}");
  }

  fn everywhere(app: &mut App, name: &str, own: bool) {
    use crate::emotes::{Emote, Provider};
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(Some("fo_one"), Provider::Ffz, [(name.into(), e("CHANFFZ"))].into());
    app.res.emotes.set(None, Provider::SevenTv, [(name.into(), e("GLOBAL7"))].into());
    if own {
      let row = serde_json::json!({"custom_name": name, "url": url7("INV"), "width": 32, "height": 32,
        "added_at": "2026-10-30T22:26:51.099Z"});
      app.res.senders.lookup(1, name, 0);
      app.res.senders.put(1, crate::heatsync::senders::parse_set(&serde_json::json!([row])));
    }
  }

  // the emote law's send order in the box: the chip is exactly what sends. a pick, else the channel's, else
  // yours, else a global: a typed word is the room's emote even where you own a copy of the name, and tab
  // offers that one picture of the name, not yours or the global's
  #[test]
  fn the_chip_shows_what_sends_pick_then_channel_then_yours_then_globals() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    w_everywhere(&mut app, true);
    let chip = |app: &App| app.box_url("W").map(|u| u.to_string());
    app.line.picks.track(&hit("W", "PICK"));
    assert_eq!(chip(&app), Some(url7("PICK")), "the pick");
    app.line.picks.put("W", None);
    assert_eq!(chip(&app), Some(url7("CHANFFZ")), "hand-typed: the channel's, over your own copy");
    let copies: Vec<(&str, String)> = app
      .candidates("W", false)
      .iter()
      .filter(|p| &*p.name == "W")
      .map(|p| (p.what, p.pic.as_ref().unwrap().url.to_string()))
      .collect();
    assert_eq!(copies, [("channel · ffz users", url7("CHANFFZ"))], "tab's W is the one typing it sends, once");
    app.res.emotes.set(Some("fo_one"), crate::emotes::Provider::Ffz, Default::default());
    assert_eq!(chip(&app), Some(url7("INV")), "the channel has none: yours");
    app.res.senders.stale(1, Some("W"));
    assert_eq!(chip(&app), Some(url7("GLOBAL7")), "then the globals");
    assert_eq!(chip_case(&app, "w"), None, "case is exact");
  }

  // the law's headline: the chip in the box and the row that comes back are one answer. hand-typed, both
  // are the channel's emote (never your own copy of the name); picked, both are the pick, which the row
  // gets from the vouch
  #[test]
  fn the_chip_and_the_row_that_comes_back_are_the_same_picture() {
    use crate::model::message::{Kind, Message, Platform, flag};
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    w_everywhere(&mut app, true);
    let row = |app: &mut App, pick: Option<&str>| {
      let mut m = Message::system(now_ms(), Platform::Twitch, "W");
      (m.kind, m.user_id, m.login) = (Kind::Chat, "1".into(), "me_dev".into());
      m.flags |= flag::OWN;
      if let Some(u) = pick {
        m.extra().picks = vec![("W".into(), u.into(), false)].into();
      }
      crate::emotes::resolve::find_word(&mut app.res.sources(), "fo_one", &m, 0, 1, "W").map(|f| f.0.to_string())
    };
    let chip = app.box_url("W").map(|u| u.to_string());
    assert_eq!(chip, Some(url7("CHANFFZ")));
    assert_eq!(row(&mut app, None), chip, "hand-typed: the row is the chip");
    app.line.picks.track(&hit("W", "PICK"));
    let chip = app.box_url("W").map(|u| u.to_string());
    assert_eq!(chip, Some(url7("PICK")));
    assert_eq!(row(&mut app, chip.as_deref()), chip, "picked: the vouched row is the chip");
  }

  // tab offers one picture of a name, the one typing it sends, so there is no second copy to step onto. a
  // picture of that name put in on purpose (an emote clicked in a chat line, a favorite) is the draft's pick:
  // the box shows it and the room is told. a pick whose word left the box is over once anything is typed
  #[test]
  fn tab_offers_the_one_wide_and_a_picture_put_in_on_purpose_is_vouched() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    everywhere(&mut app, "Wide", true);
    app.line.insert("Wide");
    app.tab_complete(false);
    assert_eq!(app.box_url("Wide").as_deref(), Some(&*url7("CHANFFZ")));
    app.tab_complete(false);
    assert_eq!(app.box_url("Wide").as_deref(), Some(&*url7("CHANFFZ")), "yours and the global's are not offered");
    let pick = app.line.picks.get("Wide").map(|r| r.url.to_string());
    assert_eq!(pick, Some(url7("CHANFFZ")), "tab onto the one Wide: its pick, which is what the word sends anyway");
    app.complete = None;
    app.line.take();
    let rec = app.pick_of("Wide", &url7("INV"));
    app.insert_pick("Wide", rec);
    assert_eq!(app.box_url("Wide").as_deref(), Some(&*url7("INV")), "yours, put in on purpose");
    app.send();
    let sent = asked(&mut rx);
    let vouched: Vec<String> = sent
      .iter()
      .filter_map(|c| match c {
        Cmd::Hs(crate::net::hs_ws::Cmd::Used(_, _, v)) => Some(v.iter().map(|e| e.url.to_string()).collect::<Vec<_>>()),
        _ => None,
      })
      .flatten()
      .collect();
    assert_eq!(vouched, [url7("INV")], "the room is told which Wide this line means");
    assert!(sent.iter().all(|c| !matches!(c, Cmd::Emote(_))), "it is already yours: nothing is added or swapped");
    // the channel's own Wide, picked: it is what the word sends anyway, so nothing is said
    app.line.insert("Wide");
    app.tab_complete(false);
    app.complete = None;
    asked(&mut rx);
    app.send();
    assert!(asked(&mut rx).iter().all(|c| matches!(c, Cmd::Send { .. } | Cmd::Hs(crate::net::hs_ws::Cmd::Origin(..)))));
    // a pick whose word left the box ends with the next thing typed
    app.line.picks.track(&hit("W", "PICK"));
    app.line.picks.prune("hello ");
    assert!(app.line.picks.is_empty());
  }

  // people are not emotes: the law ranks the emotes and says where its groups end. the person typed whole
  // follows the emote of that exact name, the other recent talkers follow the room's emotes, and what is
  // only yours or global comes after them
  #[test]
  fn people_join_tab_after_the_exact_name_and_after_the_rooms_emotes() {
    use crate::emotes::{Emote, Provider};
    use crate::model::message::{Kind, Message, Platform};
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    let e = |id: &str| Emote { url: url7(id).into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
    app.res.emotes.set(
      Some("fo_one"),
      Provider::SevenTv,
      [("zorp".into(), e("Z1")), ("zorpRoom".into(), e("Z2"))].into(),
    );
    app.res.emotes.set(None, Provider::Bttv, [("zorpGlobal".into(), e("Z3"))].into());
    for nick in ["Zorp", "zorpTalker"] {
      let mut m = Message::system(now_ms(), Platform::Twitch, "hi");
      m.kind = Kind::Chat;
      (m.login, m.nick) = (nick.to_lowercase().into(), nick.into());
      let at = app.active;
      app.tabs[at].view.push(m);
    }
    let names: Vec<String> = app.candidates("zorp", false).iter().map(|p| p.name.to_string()).collect();
    assert_eq!(names, ["zorp", "Zorp", "zorpRoom", "zorpTalker", "zorpGlobal"]);
    let at: Vec<String> = app.candidates("@zorp", false).iter().map(|p| p.name.to_string()).collect();
    assert!(at.iter().all(|n| n.starts_with('@')) && at.len() == 2, "@ is people only: {at:?}");
  }

  fn chip_case(app: &App, w: &str) -> Option<String> {
    app.box_url(w).map(|u| u.to_string())
  }

  // rule 7: a pick you don't own is added and the message goes out in the same breath (no hold, the room is
  // vouched for it); a pick on top of a different W you own swaps on purpose; a W you own and did not pick
  // again is never touched
  fn echo_of(body: &str) -> crate::model::message::Message {
    use crate::model::message::{Kind as MsgKind, Message, Platform};
    let mut m = Message::system(crate::util::time::now_ms(), Platform::Twitch, "x");
    (m.kind, m.login, m.nick, m.body) = (MsgKind::Chat, "me_dev".into(), "me_dev".into(), body.into());
    m
  }

  fn picked(m: &crate::model::message::Message) -> Vec<String> {
    m.x.iter().flat_map(|x| x.picks.iter()).map(|p| format!("{}={}", p.0, p.1)).collect()
  }

  // an xmas gachiW picked in the box once came back as the room's plain one. a line you send draws what you
  // picked in it from its first frame, off the send itself; the same words typed by hand later are the room's
  #[test]
  fn the_echo_of_your_line_wears_the_pick_you_made_in_it() {
    use crate::model::message::Platform;
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    app.mentions.set(["me_dev"]);
    app.line.picks.track(&hit("W", "PICK"));
    app.line.insert("W");
    app.send();
    let _ = asked(&mut rx);
    let mut echo = echo_of("W");
    app.hs_origin(Platform::Twitch, "fo_one", &mut echo);
    assert_eq!(picked(&echo), ["W=https://cdn.7tv.app/emote/PICK/1x.webp"]);
    // the same word typed by hand next (no pick this time): its echo is the room's
    app.line.insert("W");
    app.send();
    let _ = asked(&mut rx);
    let mut plain = echo_of("W");
    app.hs_origin(Platform::Twitch, "fo_one", &mut plain);
    assert!(picked(&plain).is_empty(), "a hand-typed word is the room's");
    // somebody else saying W has no send of ours behind it
    let mut other = echo_of("W");
    (other.login, other.nick) = ("amy".into(), "amy".into());
    app.hs_origin(Platform::Twitch, "fo_one", &mut other);
    assert!(picked(&other).is_empty());
  }

  #[test]
  fn rule_7_a_pick_joins_the_inventory_without_holding_the_message() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    signed_in(&mut app);
    // no W of mine: the pick is an add, the line goes, the room is vouched
    app.line.picks.track(&hit("W", "PICK"));
    app.line.insert("W");
    app.send();
    let sent = asked(&mut rx);
    let kinds: Vec<&str> = sent
      .iter()
      .map(|c| match c {
        Cmd::Emote(EmoteCmd::Add { .. }) => "add",
        Cmd::Emote(EmoteCmd::Swap { .. }) => "swap",
        Cmd::Send { .. } => "send",
        Cmd::Hs(crate::net::hs_ws::Cmd::Used(..)) => "vouch",
        Cmd::Hs(crate::net::hs_ws::Cmd::Origin(..)) => "origin",
        Cmd::Hs(crate::net::hs_ws::Cmd::Pending(..)) => "ahead",
        _ => "other",
      })
      .collect();
    assert_eq!(
      kinds,
      ["add", "origin", "vouch", "ahead", "send"],
      "the room hears the pick before either leg goes, and the leg's own words are told right before its write"
    );
    // a different W of mine: the pick replaces it on purpose, in one swap
    w_everywhere(&mut app, true);
    app.line.picks.track(&hit("W", "PICK"));
    app.line.insert("W");
    app.send();
    assert!(asked(&mut rx).iter().any(|c| matches!(c, Cmd::Emote(EmoteCmd::Swap { name, .. }) if &**name == "W")));
    // the same W again, no pick: nothing is added, swapped or vouched
    app.line.insert("W");
    app.send();
    let again = asked(&mut rx);
    assert!(
      again.iter().all(|c| matches!(c, Cmd::Send { .. } | Cmd::Hs(crate::net::hs_ws::Cmd::Origin(..)))),
      "just the line, and the word to heatsync that it went"
    );
  }
}

#[cfg(test)]
mod tests_season;
#[cfg(test)]
mod tests_tab_names;
