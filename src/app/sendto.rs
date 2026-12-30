// a line typed in a tab that reads several channels goes to the channels the tab sends to (one until you choose
// more, model::sendto): a click on a channel's chip, ctrl-n and alt-t send to that channel alone; ctrl, shift or cmd +
// click and alt-shift-1 .. 6 flip one in or out beside the rest. the choice
// rides in the tab's synced entry (model::sendto). this file picks the channels, builds each channel's copy of the
// line and folds the echoes back into one row
use super::net_events::drawn_with;
use super::{App, Tab};
use crate::i18n::f;
use crate::model::live_dots::Live;
use crate::model::message::{Message, Platform};
use crate::model::pending::Leg;
use crate::model::sendto::{self, Targets};
use crate::model::tabs::Kind;
use crate::net::{Cmd, Reply};
use crate::ui::input_bar::LegChip;
use crate::util::time::now_ms;

// the last line that went to one feed alone: if that feed says it never took it, the words come back
pub(super) struct Solo {
  pub(super) send: Box<str>,
  pub(super) platform: Platform,
  pub(super) chan: Box<str>,
  pub(super) typed: String,
  // the picks made in it: a line handed back comes back with them
  pub(super) picks: crate::model::catalog::Registry,
}

impl App {
  // a feed refused a line that provably never went out. the words return to the box when it is empty and
  // still on that feed's tab; newer text, or another tab, is left alone (the "not sent" line says why)
  pub(super) fn give_back(&mut self, send: &str) {
    let Some(s) = self.solo.take_if(|s| &*s.send == send) else { return };
    let here = self.legs().iter().any(|(p, c)| *p == s.platform && *c == &*s.chan);
    if here && self.line.text.is_empty() {
      self.line.load(s.typed);
      let named: Vec<Box<str>> = s.picks.sent(&self.line.text).into_iter().map(|p| p.0).collect();
      self.line.chips.extend(named);
      self.line.picks = s.picks;
      self.input_dirty = true;
      self.wake();
    }
  }
}

// one piece of the box's tag: its text and ink
impl Tab {
  // the leg id of source `i` (model::sendto): a primary's platform, an extra's leg key
  pub(super) fn leg_id(&self, i: usize) -> &str {
    self.ids.get(i).map(|s| &**s).or_else(|| self.sources.get(i).map(|s| s.0.name())).unwrap_or("")
  }

  // the tab reads more than one channel: its box shows a chip for each, always, on when the line goes there
  pub(super) fn multi(&self) -> bool {
    self.sources.len() > 1
  }

  // a leg's chip: its platform's letter, numbered once the tab reads several channels of that platform
  pub(super) fn tile(&self, i: usize) -> String {
    let p = self.sources[i].0;
    let n = self.sources[..=i].iter().filter(|s| s.0 == p).count();
    let all = self.sources.iter().filter(|s| s.0 == p).count();
    let letter = crate::model::mark::Mark::from(p).letter();
    if all > 1 { format!("{letter}{n}") } else { letter.to_string() }
  }

  // the leg's number among the tab's channels of its platform, 0 when it is the only one (the digit after the letter)
  pub(super) fn tile_no(&self, i: usize) -> u8 {
    let p = self.sources[i].0;
    if self.sources.iter().filter(|s| s.0 == p).count() < 2 {
      return 0;
    }
    self.sources[..=i].iter().filter(|s| s.0 == p).count().min(255) as u8
  }

  // what a leg is called in a sentence: its platform, or its channel once the tab reads several of the platform
  pub(super) fn leg_name(&self, i: usize) -> String {
    let (p, key) = &self.sources[i];
    if self.sources.iter().filter(|s| s.0 == *p).count() > 1 {
      key.trim_start_matches('@').to_owned()
    } else {
      p.name().to_owned()
    }
  }

  // the leg id of the source that is `p`'s channel `chan`
  pub(super) fn leg_of(&self, p: Platform, chan: &str) -> Option<&str> {
    self.source_at(p, chan).map(|i| self.leg_id(i))
  }

  // the tab's legs in its order
  pub(super) fn linked(&self) -> Vec<&str> {
    (0..self.sources.len()).map(|i| self.leg_id(i)).collect()
  }

  // the legs of this tab whose stream is live now (the tab's red dot: twitch and kick by the status poll and the
  // socket, youtube while its relay is connected)
  pub(super) fn live_legs(&self, live: &Live) -> Vec<&str> {
    (0..self.sources.len())
      .filter(|&i| live.has(self.sources[i].0, &self.sources[i].1))
      .map(|i| self.leg_id(i))
      .collect()
  }

  // the sources a send reaches, in the tab's order. `skip` = platforms or legs this account is known not to send
  // on; `reply` = the leg of the line being answered
  pub(super) fn legs(&self, skip: &[&str], live: &Live, reply: Option<&str>) -> Vec<usize> {
    let on = self.send.resolve(&self.linked(), skip, &self.live_legs(live), reply);
    (0..self.sources.len()).filter(|&i| on.iter().any(|l| l == self.leg_id(i))).collect()
  }

  // the source the box speaks as: the one last picked while it still gets the send, else the first that does
  pub(super) fn focus(&self, live: &Live) -> usize {
    let legs = self.legs(&[], live, None);
    if legs.contains(&self.target) { self.target } else { legs.first().copied().unwrap_or(0) }
  }

  // the source /watch and space w play: the send focus while its stream is live, else the first live one in the
  // tab's order, else the focus (a stream that is not on has no better answer than the one the box speaks as)
  pub(super) fn watch_leg(&self, live: &Live) -> usize {
    let focus = self.focus(live);
    let on = |i: usize| self.sources.get(i).is_some_and(|s| live.has(s.0, &s.1));
    if on(focus) { focus } else { (0..self.sources.len()).find(|&i| on(i)).unwrap_or(focus) }
  }
}

// what one feed is sent: twitch takes /me itself, kick and youtube get the bare words; a reply threads on its
// own platform only, and youtube (no threading) opens its copy with the author's @name
pub(super) fn leg_line(p: Platform, chan: &str, text: &str, reply: Option<&Reply>) -> (String, Option<Reply>) {
  let bare = || text.strip_prefix("/me ").map_or(text, str::trim_start);
  // a reply threads in its own channel only: another channel of the same platform has no such line
  let mine = reply.filter(|r| r.platform == p && (r.chan.is_empty() || *r.chan == *chan)).map(|r| Reply {
    platform: p,
    chan: r.chan.clone(),
    id: r.id.clone(),
    nick: r.nick.clone(),
    text: r.text.clone(),
  });
  match p {
    Platform::Twitch => (text.to_owned(), mine),
    Platform::Kick => (bare().to_owned(), mine),
    Platform::Youtube => (reply.map_or_else(|| bare().to_owned(), |r| sendto::yt_reply_text(bare(), &r.nick)), None),
  }
}

impl App {
  // the feeds you are known not to send on: one a send found unlinked, or one with no way to send. signed in, that
  // is a platform your account is not on; signed out, a platform you have no sign-in to send on (youtube has none:
  // it sends only through an account). none when signed out with no sign-in at all (nothing sends then, every feed
  // reads alike and the send says how to log in)
  pub(super) fn unable(&self) -> Vec<&'static str> {
    [Platform::Twitch, Platform::Kick, Platform::Youtube]
      .into_iter()
      .filter(|p| {
        self.lapsed.contains(p)
          || match &self.me {
            Some(me) => me.name_on(*p).is_none(),
            None => self.sendas.any() && self.sendas.on(*p).is_none(),
          }
      })
      .map(Platform::name)
      .collect()
  }

  // the feeds the box sends to: one of the tab's, or the ones you chose, plus the line being answered's own
  pub(super) fn legs(&self) -> Vec<(Platform, &str)> {
    let Some(t) = self.tabs.get(self.active) else { return Vec::new() };
    // a reply is answered in the channel of its line: its leg, else (a line from elsewhere) its platform
    t.legs(&self.unable(), &self.live, self.reply_leg(t))
      .into_iter()
      .map(|i| (t.sources[i].0, &*t.sources[i].1))
      .collect()
  }

  // a send answered that the account is not linked on `p` (or needs linking again). kick says so once per room per
  // session; after that the feed is left out of merged sends without a line, and the box's tag stops naming it.
  // a room that has no other feed to carry the line still says why, as ever
  pub(super) fn needs_link(&mut self, p: Platform, chan: &str, why: &str) {
    self.lapsed.insert(p);
    let unable = self.unable();
    let first = self.link_said.insert((p, chan.into()));
    let alone = !self.tabs_with(p, chan).into_iter().any(|i| {
      self.tabs[i].legs(&unable, &self.live, None).iter().any(|&l| !self.lapsed.contains(&self.tabs[i].sources[l].0))
    });
    // youtube's red row comes with the refusal itself, every time, with the words (net::session)
    if (first || alone) && p != Platform::Youtube {
      let m = Message::system(now_ms(), p, f("net1.session.not_sent_kick", &[("why", why)]));
      self.on_relay(p, chan, vec![m], false);
    }
    self.input_dirty = true;
    self.wake();
  }

  // a chip per channel of a tab that reads more than one, in the tab's order, each as the row's own tile (`[T]`,
  // `[K]`, `[T1] [T2]` when the tab has two twitch channels): lit when a send reaches it, dim when not
  // (the chip's words, a send reaches it, the line cannot go there: the box strikes it through. that is a platform this
  // account cannot send on, or a youtube channel the relay said is not on air (the site's rule, ytLegOff: not live or
  // ended; a feed with no answer yet is not struck). read from that word, which moves when it comes, never on a key)
  pub(super) fn leg_chips(&self) -> Vec<LegChip> {
    let Some(t) = self.tabs.get(self.active).filter(|t| t.kind == Kind::Chat && t.multi()) else {
      return Vec::new();
    };
    let unable = self.unable();
    let on = t.legs(&unable, &self.live, self.reply_leg(t));
    (0..t.sources.len())
      .map(|i| {
        let (p, key) = (t.sources[i].0, &*t.sources[i].1);
        let off_air = p == Platform::Youtube && self.yt_off.contains(&*key.to_ascii_lowercase());
        (format!("[{}]", t.tile(i)), on.contains(&i), unable.contains(&p.name()) || off_air, (p, t.tile_no(i)))
      })
      .collect()
  }

  // the leg of the line being answered, in `t`
  fn reply_leg<'t>(&self, t: &'t Tab) -> Option<&'t str> {
    self.reply.as_ref().map(|r| t.leg_of(r.platform, &r.chan).unwrap_or(r.platform.name()))
  }

  // ctrl-n, alt-t: the next leg alone, wrapping. false when the tab has only one channel
  pub(super) fn cycle_send(&mut self) -> bool {
    let Some(t) = self.tabs.get(self.active).filter(|t| t.kind == Kind::Chat && t.sources.len() > 1) else {
      return false;
    };
    let (linked, unable, live) = (t.linked(), self.unable(), t.live_legs(&self.live));
    if let Some(next) = t.send.next_leg(&linked, &unable, &live) {
      let next = Targets::only(&linked, &next);
      self.set_send(next);
    }
    true
  }

  // alt-shift-1 .. 6, a channel's chip: that channel in or out of the send, never the last one out. false when the
  // tab has no such channel
  pub(super) fn toggle_leg(&mut self, i: usize) -> bool {
    self.toggle_leg_of(self.active, i)
  }

  // the same for tab `at`'s channel `i` (the edit form's send to row)
  pub(super) fn toggle_leg_of(&mut self, at: usize, i: usize) -> bool {
    let Some(t) = self.tabs.get(at).filter(|t| t.kind == Kind::Chat && t.sources.len() > 1) else {
      return false;
    };
    if i >= t.sources.len() {
      return false;
    }
    let (linked, unable, live) = (t.linked(), self.unable(), t.live_legs(&self.live));
    let leg = t.leg_id(i);
    let on = !t.send.resolve(&linked, &unable, &live, None).iter().any(|l| l == leg);
    match t.send.toggled(&linked, &unable, &live, leg, on) {
      Some(next) => self.set_send_on(at, next),
      None => {
        let name = t.leg_name(i);
        self.say(f("app.sendto.last", &[("platform", &name)]))
      }
    }
    true
  }

  // a click on channel chip `i`. plain: the line goes to that channel alone (the ones that were on go off); ctrl, shift
  // or cmd held: that channel in or out beside the rest, as alt-shift-1 .. 6 do, never the last one out. a struck chip
  // (no way to send there, or youtube not on air) is switched in or out as it always was, held keys or not
  pub(super) fn press_leg(&mut self, i: usize) -> bool {
    let add = self.mods.control_key() || self.mods.shift_key() || self.mods.super_key();
    if add || self.leg_chips().get(i).is_none_or(|c| c.2) {
      return self.toggle_leg(i);
    }
    let Some(t) = self.tabs.get(self.active).filter(|t| t.kind == Kind::Chat && i < t.sources.len()) else {
      return false;
    };
    let (linked, unable, live) = (t.linked(), self.unable(), t.live_legs(&self.live));
    let leg = t.leg_id(i);
    // the only one on already: nothing moves, nothing is said
    if t.send.resolve(&linked, &unable, &live, None) != [leg] {
      let next = Targets::only(&linked, leg);
      self.set_send(next);
    }
    true
  }

  // why a struck chip cannot be sent on, in plain words: a youtube channel off air says so; a platform the account
  // is not on says how to link it (words that already exist, in every locale)
  fn struck_why(&self, t: &Tab, i: usize) -> String {
    let (p, key) = (t.sources[i].0, &*t.sources[i].1);
    if p == Platform::Youtube && self.yt_off.contains(&*key.to_ascii_lowercase()) && !self.unable().contains(&p.name())
    {
      return crate::i18n::t("app.net.yt_not_live").to_owned();
    }
    f("app.input.not_linked", &[("platform", p.name())])
  }

  // what resting on chip `i` says: the channel and what a click does there; on a struck chip, why the line cannot go there
  pub(super) fn leg_hint(&self, i: usize) -> Option<(String, String)> {
    let t = self.tabs.get(self.active).filter(|t| t.kind == Kind::Chat && t.multi())?;
    let chips = self.leg_chips();
    let (_, on, struck, _) = chips.get(i)?;
    if *struck {
      return Some((t.leg_name(i), self.struck_why(t, i)));
    }
    let alone = chips.iter().filter(|c| c.1).count() == 1;
    let key = match (*on, alone) {
      (true, true) => "app.sendto.hint_only",
      (true, false) => "app.sendto.hint_remove",
      _ => "app.sendto.hint_add",
    };
    Some((t.leg_name(i), crate::i18n::t(key).to_owned()))
  }

  // the pointer on a chip: its card (the emote popup's text-only form). true = the card is for a chip
  pub(super) fn leg_hover(&mut self) -> bool {
    let Some((name, word)) = self.tip_free().then(|| self.over_leg()).flatten().and_then(|i| self.leg_hint(i)) else {
      return false;
    };
    if self.tip.as_ref().is_some_and(|t| t.is(&name, "", &[], &[]) && t.says(&word)) {
      return true;
    }
    self.hide_tip();
    self.tip = Some(crate::ui::tip::Tip::hidden(&name, &word, self.pointer));
    self.tip_repaint();
    true
  }

  // the tab's own channel of a platform, as a chip key would pick it (tests and the old by-platform switch)
  #[cfg(test)]
  pub(super) fn toggle_send(&mut self, p: Platform) -> bool {
    let Some(i) = self.tabs.get(self.active).and_then(|t| t.sources.iter().position(|s| s.0 == p)) else {
      return false;
    };
    self.toggle_leg(i)
  }

  fn set_send(&mut self, next: Targets) {
    self.set_send_on(self.active, next)
  }

  fn set_send_on(&mut self, at: usize, next: Targets) {
    let Some(t) = self.tabs.get_mut(at) else { return };
    t.send = next;
    t.target = t.legs(&[], &self.live, None).first().copied().unwrap_or(0);
    self.send_targets_up();
    self.input_dirty = true;
    self.wake();
  }

  // send `text` to each feed in `legs`, each its own copy; several feeds' echoes will fold into one row
  pub(super) fn fan_out(
    &mut self,
    legs: &[(Platform, Box<str>)],
    text: &str,
    reply: Option<Reply>,
    send: &str,
    picks: &crate::model::catalog::Registry,
    ahead: &[crate::net::hs_ws::Vouch],
  ) {
    // the line was answered once, against its first feed (the emote law): a word that means another emote
    // there goes to kick as a bare word, never as kick's look-alike of the name
    let d = self.draft();
    let means = |w: &str| d.word(Some(picks), w).is_some_and(|(f, _)| !f.0.starts_with("https://files.kick.com/"));
    let other: std::collections::HashSet<Box<str>> = text.split(' ').filter(|w| means(w)).map(Into::into).collect();
    let mut tracked = Vec::with_capacity(legs.len());
    for (platform, chan) in legs {
      let (mut text, reply) = leg_line(*platform, chan, text, reply.as_ref());
      if *platform == Platform::Kick {
        text = self.res.emotes.kickify(chan, &text, |w| other.contains(w));
      }
      tracked.push(Leg::new(*platform, chan.clone(), text.clone(), reply.clone()));
      // the picks of this leg's exact line reach the room first (a kick leg's text is its own wire form)
      if !ahead.is_empty() && matches!(*platform, Platform::Twitch | Platform::Kick) {
        self.net.send(Cmd::Hs(crate::net::hs_ws::Cmd::Pending(
          *platform,
          chan.clone(),
          text.as_str().into(),
          ahead.to_vec(),
        )));
      }
      self.net.send(Cmd::Send { platform: *platform, chan: chan.clone(), text, reply, send: Some(send.into()) });
    }
    self.pending.track(now_ms(), send, tracked);
    let bare = text.strip_prefix("/me ").unwrap_or(text);
    // its echo finds its picks and send id here, and wears [H] at once when the send went to two or more chats
    self.origins.note_send(now_ms(), bare.trim().into(), send.into(), legs.iter().map(|(p, _)| *p).collect());
    if legs.len() > 1 {
      self.sentfold.track(now_ms(), bare, reply.is_some());
    }
  }

  // the line you just sent, told to heatsync once (`chat:origin_tag`, as the site does): it wears `[H]` for your
  // other devices and keeps your picks on it. the room named is the twitch one, else kick, else youtube
  pub(super) fn tell_origin(
    &mut self,
    legs: &[(Platform, Box<str>)],
    text: &str,
    send: &str,
    picks: &[crate::net::hs_ws::Vouch],
  ) {
    let chan = [Platform::Twitch, Platform::Kick, Platform::Youtube]
      .iter()
      .find_map(|want| legs.iter().find(|(p, _)| p == want).map(|(_, c)| c.clone()));
    let Some(chan) = chan else { return };
    // the words the platform echoes: a /me line is its bare body
    let bare = text.strip_prefix("/me ").unwrap_or(text);
    let each =
      picks.iter().map(|v| crate::net::hs_ws::Vouch { name: v.name.clone(), url: v.url.clone(), provider: v.provider });
    self.net.send(Cmd::Hs(crate::net::hs_ws::Cmd::Origin(chan, bare.into(), send.into(), each.collect())));
  }

  // the picks of a line you just sent that went out as vouches, as a row draws a pick: (name, picture, overlay)
  pub(super) fn own_picks(
    &self,
    text: &str,
    picked: &crate::model::catalog::Registry,
    vouched: &[crate::net::hs_ws::Vouch],
  ) -> Box<[crate::model::message::HsEmote]> {
    picked
      .sent(text)
      .into_iter()
      .filter(|(name, _)| vouched.iter().any(|v| v.name == *name))
      .map(|(name, rec)| (name, rec.url, rec.zero_width))
      .collect()
  }

  // the picks in a line you just sent, told to each room it went to
  pub(super) fn vouch(&mut self, legs: &[(Platform, Box<str>)], picks: Vec<crate::net::hs_ws::Vouch>) {
    if picks.is_empty() {
      return;
    }
    for (platform, chan) in legs {
      let each = picks.iter().map(|v| crate::net::hs_ws::Vouch {
        name: v.name.clone(),
        url: v.url.clone(),
        provider: v.provider,
      });
      self.net.send(Cmd::Hs(crate::net::hs_ws::Cmd::Used(*platform, chan.clone(), each.collect())));
    }
  }

  // one of your own lines came back from `p`: true when it is another feed's copy of a send already shown
  pub(super) fn echo_folded(&mut self, p: Platform, key: &str, m: &Message) -> bool {
    m.kind.said()
      && self.mentions.mine(m)
      && self.sentfold.folds(now_ms(), p, key, &m.body, drawn_with(&self.tabs, p, key))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn reply(p: Platform) -> Reply {
    Reply { platform: p, chan: "".into(), id: "abc".into(), nick: "bob".into(), text: "hey".into() }
  }

  #[test]
  fn each_feed_gets_its_own_copy_of_a_reply() {
    let r = reply(Platform::Kick);
    let (t, rep) = leg_line(Platform::Twitch, "c", "gg", Some(&r));
    assert_eq!((t.as_str(), rep.is_none()), ("gg", true), "twitch can't thread a kick line");
    let (t, rep) = leg_line(Platform::Kick, "c", "gg", Some(&r));
    assert_eq!((t.as_str(), rep.map(|r| r.id)), ("gg", Some("abc".into())));
    let (t, rep) = leg_line(Platform::Youtube, "c", "gg", Some(&r));
    assert_eq!((t.as_str(), rep.is_none()), ("@bob gg", true), "youtube has no threads: an @name");
  }

  #[test]
  fn a_me_line_is_bare_off_twitch() {
    assert_eq!(leg_line(Platform::Twitch, "c", "/me waves", None).0, "/me waves");
    assert_eq!(leg_line(Platform::Kick, "c", "/me waves", None).0, "waves");
    assert_eq!(leg_line(Platform::Youtube, "c", "/me waves", None).0, "waves");
    assert_eq!(leg_line(Platform::Kick, "c", "/mean", None).0, "/mean");
  }
}
