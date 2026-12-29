// the user card (ext profile-card.js): click a name, or `c` on a selected line. name, what heatsync
// knows (one request, shown when it lands), what they said here this session, and actions (mention,
// whisper, mute, block, and the mod actions when you moderate the room). esc closes
use crate::i18n::t;
use winit::keyboard::{Key, NamedKey};

use super::App;
use super::cardclip::Clip;
mod reach;
use super::overlay::Overlay;
use super::pop::{Act, Subject};
use crate::cosmetics::id::PaintId;
use crate::model::card::{Info, shadow_id};
use crate::model::cardlinks::{self, Link};
use crate::model::message::Platform;
use crate::model::tabs::Kind;
use crate::net::{Cmd, social};
use crate::ui::canvas::Rect;
use crate::ui::card as view;
use crate::ui::menu::Menu;
use crate::util::time::hhmm;

const RECENT: usize = 6;

pub(super) enum Load {
  Loading,
  Done(Info),
  Failed(&'static str),
}

// what a card says in place of rows while there are none to show
pub(super) fn note_of(l: &Load) -> Option<&'static str> {
  match l {
    Load::Loading => Some(t("app.card.looking_up")),
    Load::Failed(why) => Some(why),
    Load::Done(i) if !i.registered => Some(t("app.card.not_registered")),
    Load::Done(_) => None,
  }
}

// the card's own keys (the shared card model's hotkeys: follow f, whisper w, mute m, block b, clip c). a key runs
// its row while the row's words show it underlined
fn hotkey(a: &Act) -> Option<char> {
  match a {
    Act::Follow(_) => Some('f'),
    Act::Whisper => Some('w'),
    Act::Dm => Some('d'),
    Act::Mute | Act::Unmute => Some('m'),
    Act::Block | Act::Unblock => Some('b'),
    Act::Clip => Some('c'),
    Act::Open(Link::Profile) => Some('h'),
    Act::Open(Link::Chatter) => Some('p'),
    Act::Open(Link::Page(Platform::Twitch)) => Some('t'),
    Act::Open(Link::Page(Platform::Kick)) => Some('i'),
    Act::Open(Link::Page(Platform::Youtube)) => Some('y'),
    _ => None,
  }
}

pub struct Card {
  pub(super) who: Subject,
  info: Load,
  recent: Vec<(i64, Box<str>)>,
  pub(super) menu: Menu<Act>,
  // the clip row's state (cardclip.rs)
  pub(super) clip: Clip,
  // where it was last drawn: a click outside it closes it
  rect: Rect,
}

// the sub words a card or popup shows after the name ("heatsync sub · 14 months", dim): the
// line's own id, else the twitch id the lookup found (a card opened from an @name)
impl App {
  pub(super) fn sub_line(&mut self, p: Platform, uid: &str, twitch: Option<u64>) -> Option<(String, u32)> {
    let id = PaintId::of(p.name(), uid).or(twitch.map(PaintId::Twitch))?;
    let since = self.res.cosmetics.plus(&id)?;
    let months = crate::cosmetics::plus::months(since, crate::util::time::now_ms());
    Some((crate::cosmetics::plus::words(months), crate::ui::theme::dim()))
  }
}

impl Card {
  // their heatsync user id, once heatsync has said (a real account only)
  pub(super) fn profile_id(&self) -> Option<&str> {
    match &self.info {
      Load::Done(i) => i.profile_id.as_deref(),
      _ => None,
    }
  }

  fn twitch_id(&self) -> Option<u64> {
    let info = match &self.info {
      Load::Done(i) => Some(i),
      _ => None,
    };
    super::pronouns::twitch_id(self.who.platform, &self.who.user_id, info)
  }
}

pub(super) fn tag(p: Platform) -> (&'static str, u32) {
  let mk = crate::model::mark::Mark::from(p);
  (mk.tag_sp(), mk.ink())
}

impl App {
  pub(super) fn open_card(&mut self, who: Subject) {
    let Some(t) = self.tabs.get(self.active) else { return };
    let recent = t.view.recent_by(&who.login, RECENT);
    // the room it was opened from: followage is "since when do they follow this channel". a fresh
    // answer from a hover is reused (ext _cardCache), else ask
    let channel = (who.platform == Platform::Twitch).then(|| who.chan.clone());
    let info = match self.cards.get(who.platform, &who.login) {
      Some(Load::Done(i)) => Load::Done(i.clone()),
      Some(Load::Loading) => Load::Loading,
      _ => {
        if self.cards.want(who.platform, &who.login) {
          self.net.send(Cmd::Social(social::Cmd::Card { platform: who.platform, login: who.login.clone(), channel }));
        }
        Load::Loading
      }
    };
    let clip = Clip::default();
    // the card's actions wear the line menu's colours (menuink.rs)
    let menu = Menu::new(self.card_rows(&who, &info, &clip), (0, 0))
      .hotkeys(hotkey)
      .inked(super::menuink::ink)
      .naming(who.nick.to_string());
    self.hide_peek();
    self.overlay = Some(Overlay::Card(Card { who, info, recent, menu, clip, rect: Rect::new(0, 0, 0, 0) }));
    self.want_pronouns(self.card_twitch_id());
    self.card_changed();
  }

  fn follows_now(&self, i: &crate::model::card::Info, who: &Subject) -> Option<bool> {
    if self.me.is_some() {
      return i.follow.or_else(|| shadow_id(who.platform, &who.user_id).map(|_| false));
    }
    let id = i.profile_id.clone().or_else(|| shadow_id(who.platform, &who.user_id))?;
    Some(self.local_follows.has(&id))
  }

  // the ext's card has its logs cell first, then follow / unfollow once heatsync says which
  fn card_rows(&self, who: &Subject, info: &Load, clip: &Clip) -> Vec<(Act, String)> {
    let mut rows = vec![(Act::Logs, t("app.card.chat_logs").to_owned())];
    if let Load::Done(i) = info
      && !who.own
      // follow unknown (no account to ask about): a kick or youtube chatter can still be followed. signed out the
      // follow is the one this device keeps
      && let Some(f) = self.follows_now(i, who)
    {
      rows.push((Act::Follow(!f), if f { t("app.card.unfollow") } else { t("app.card.follow") }.into()));
    }
    rows.extend(self.person_rows(who));
    // their pages: heatsync profile, chatter page, then each platform they are on
    let known = if let Load::Done(i) = info { Some(i) } else { None };
    rows.extend(
      cardlinks::links(who.platform, &who.login, &who.user_id, known)
        .into_iter()
        .map(|l| (Act::Open(l), t(l.label()).to_owned())),
    );
    rows.extend(self.clip_row(who, info, clip));
    rows
  }

  // a page of theirs in the browser: the address is built again from the card's checked names
  pub(super) fn open_page(&mut self, link: Link, who: &Subject) {
    let known = match self.cards.get(who.platform, &who.login) {
      Some(Load::Done(i)) => Some(i),
      _ => None,
    };
    let Some(url) = cardlinks::url(link, who.platform, &who.login, &who.user_id, known) else { return };
    if let Err(e) = crate::util::open::open_url(&url) {
      self.say(crate::i18n::f("app.pop.cant_open_browser", &[("why", &e.to_string())]));
    }
  }

  // the open card read again from the cache (a follow changed it): its facts and its rows
  pub(super) fn card_refresh(&mut self, platform: Platform, login: &str) {
    if self.card().is_none_or(|c| c.who.platform != platform || *c.who.login != *login) {
      return;
    }
    let info = match self.cards.get(platform, login) {
      Some(Load::Done(i)) => Load::Done(i.clone()),
      Some(Load::Failed(why)) => Load::Failed(why),
      _ => Load::Loading,
    };
    if let Some(c) = self.card_mut() {
      c.info = info;
    }
    self.card_rows_refresh();
  }

  // the open card's rows built again from what it holds (its facts or its clip changed)
  pub(super) fn card_rows_refresh(&mut self) {
    let Some(c) = self.card() else { return };
    let rows = self.card_rows(&c.who, &c.info, &c.clip);
    if let Some(c) = self.card_mut() {
      c.menu.at = c.menu.at.min(rows.len().saturating_sub(1));
      c.menu.items = rows;
    }
    self.card_changed();
  }

  pub(super) fn card_twitch_id(&self) -> Option<u64> {
    self.card().and_then(Card::twitch_id)
  }

  pub(super) fn on_card(&mut self, platform: Platform, login: &str, res: Result<Info, u16>) {
    if let Ok(i) = &res {
      self.note_sync(platform, login, i);
    }
    self.learn_card(platform, login, res);
    self.card_refresh(platform, login);
    self.want_pronouns(self.card_twitch_id());
  }

  pub(super) fn card_changed(&mut self) {
    if let Some(t) = self.tabs.get_mut(self.active) {
      t.view.invalidate();
    }
    self.wake();
  }

  // a click on a name opens the card. true = it was a name
  pub(super) fn name_press(&mut self) -> bool {
    if !matches!(self.tabs.get(self.active).map(|t| t.kind), Some(Kind::Chat)) {
      return false;
    }
    let (x, y) = self.pointer;
    let chat = self.chat_area();
    if !chat.contains(x, y) {
      return false;
    }
    let res = &mut self.res;
    let Some(t) = self.tabs.get_mut(self.active) else { return false };
    let Some(hit) = t.view.who_at(chat, x, y, res) else { return false };
    t.view.select_at(chat, y, res);
    let Some(m) = self.tabs.get(self.active).and_then(|t| t.view.message(hit.seq)) else { return false };
    let who = match &hit.mention {
      None => self.subject_of(m),
      Some(n) => self.subject_for(m, &n.login, &n.login, "", n.color, ""),
    };
    match who {
      Some(who) => {
        self.open_card(who);
        true
      }
      None => false,
    }
  }

  // `c` on a selected line
  pub(super) fn card_selected(&mut self) {
    let who = self.tabs.get(self.active).and_then(|t| t.view.selected()).and_then(|m| self.subject_of(m));
    if let Some(w) = who {
      self.open_card(w);
    }
  }

  pub(super) fn card_key(&mut self, key: Key<&str>) {
    let Some(Overlay::Card(c)) = &mut self.overlay else { return };
    match key {
      Key::Character("j") | Key::Named(NamedKey::ArrowDown) => c.menu.step(1),
      Key::Character("k") | Key::Named(NamedKey::ArrowUp) => c.menu.step(-1),
      Key::Named(NamedKey::Enter) => return self.card_pick(),
      // the ext's hotkey for its clip button
      Key::Character("c") => return self.clip_press(),
      // their chatter page: its words may not hold a `p` to underline in every language, so the key is its own
      Key::Character("p") if !self.mods.control_key() && !self.mods.alt_key() => {
        let Some(i) = c.menu.items.iter().position(|(a, _)| *a == Act::Open(Link::Chatter)) else { return };
        c.menu.at = i;
        return self.card_pick();
      }
      Key::Named(NamedKey::Escape) | Key::Character("q") => self.close_card(),
      Key::Character(k) if !self.mods.control_key() && !self.mods.alt_key() => {
        let Some(i) = k.chars().next().and_then(|ch| c.menu.key_row(ch)).filter(|_| k.chars().count() == 1) else {
          return;
        };
        c.menu.at = i;
        return self.card_pick();
      }
      _ => return,
    }
    self.card_changed();
  }

  fn card_pick(&mut self) {
    // the clip row keeps the card up: it shows `clipping…`, then `url copied`
    if self.card().and_then(|c| c.menu.chosen()) == Some(Act::Clip) {
      return self.clip_press();
    }
    let Some(c) = self.take_card() else { return };
    self.card_changed();
    if let Some(act) = c.menu.chosen() {
      self.act(act, Some(c.who), None);
    }
  }

  pub(super) fn card_click(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    let Some(Overlay::Card(c)) = &mut self.overlay else { return };
    if let Some(i) = c.menu.row_at(x, y, line) {
      c.menu.at = i;
      return self.card_pick();
    }
    // inside the box but not on a row: stay; outside: close
    if !c.rect.contains(x, y) {
      self.close_card();
    }
    self.card_changed();
  }

  pub(super) fn card_hover(&mut self) {
    let line = self.res.text.line_px as i32;
    let (x, y) = self.pointer;
    if let Some(Overlay::Card(c)) = &mut self.overlay
      && let Some(i) = c.menu.row_at(x, y, line)
      && i != c.menu.at
    {
      c.menu.at = i;
      self.wake();
    }
  }

  // the paint the open card's name wears, by the one rule every row follows (`Cosmetics::paint`: none while its
  // wearer is hidden or the switch for its kind is off): the line's own, else what a lookup taught the chatters
  // (a card opened from an @name)
  fn card_paint(&mut self) -> Option<(PaintId, std::sync::Arc<crate::cosmetics::paint::Paint>)> {
    let c = self.card()?;
    let (platform, login, own) = (c.who.platform, c.who.login.clone(), c.who.paint.clone());
    let id = own.or_else(|| self.res.chatters.person(platform, &login, true).and_then(|p| p.paint))?;
    let paint = self.res.cosmetics.paint(&id)?;
    Some((id, paint))
  }

  pub(super) fn draw_card(&mut self) -> Option<Rect> {
    let area = self.chat_area();
    let mine = self.card().and_then(|c| self.note_of(c.who.platform, &c.who.login));
    let pronouns = self.pronouns_of(self.card_twitch_id()).map(str::to_owned);
    let sub = self.card().map(|c| (c.who.platform, c.who.user_id.clone())).and_then(|(p, uid)| {
      let twitch = self.card_twitch_id();
      self.sub_line(p, &uid, twitch)
    });
    let paint = self.card_paint();
    let Some(Overlay::Card(c)) = &mut self.overlay else { return None };
    let note = note_of(&c.info);
    let bad = matches!(c.info, Load::Failed(_));
    let rows: &[(&'static str, String)] = match &c.info {
      Load::Done(i) => &i.rows,
      _ => &[],
    };
    let recent: Vec<(String, &str)> = c.recent.iter().map(|(ts, body)| (hhmm(*ts), &**body)).collect();
    let v = view::View {
      hint: t("app.card.esc_closes"),
      nick: &c.who.nick,
      color: c.who.color,
      paint: paint.as_ref().map(|(id, p)| (id, p)),
      pronouns: pronouns.as_deref(),
      sub: sub.as_ref().map(|(w, ink)| (w.as_str(), *ink)),
      tag: tag(c.who.platform),
      rows,
      note,
      bad,
      mine: mine.as_deref(),
      recent: &recent,
    };
    let r = view::draw(&mut self.canvas, &mut self.res, area, &v, &mut c.menu);
    c.rect = r;
    Some(r)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::Net;

  fn rows(app: &App, p: Platform, uid: &str, info: Info) -> Vec<String> {
    let who = Subject {
      platform: p,
      chan: "room".into(),
      login: "kim".into(),
      nick: "kim".into(),
      user_id: uid.into(),
      msg_id: "".into(),
      color: 0,
      own: false,
      paint: None,
    };
    app.card_rows(&who, &Load::Done(info), &Clip::default()).into_iter().map(|r| r.1).collect()
  }

  #[test]
  fn a_kick_or_youtube_chatter_with_no_account_can_still_be_followed_from_the_card() {
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let has = |r: Vec<String>| r.iter().any(|l| l == t("app.card.follow"));
    let none = || Info::default();
    assert!(has(rows(&app, Platform::Kick, "123", none())), "signed out: kept on this device");
    assert!(!has(rows(&app, Platform::Twitch, "55", none())), "no id to keep it under: no row");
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
    assert!(has(rows(&app, Platform::Kick, "123", none())));
    assert!(has(rows(&app, Platform::Youtube, "UCexample000000000000002", none())));
    assert!(!has(rows(&app, Platform::Twitch, "55", none())), "twitch ids are not shadowed here");
    assert!(!has(rows(&app, Platform::Kick, "", none())), "no id on the line");
  }

  // the key of a page row shows underlined only when the row's words hold its letter: every language keeps the
  // platform's own name in them
  #[test]
  fn every_language_keeps_the_letter_of_a_page_key_in_the_words() {
    for l in 0..crate::i18n::lang::CODES.len() {
      for link in
        [Link::Profile, Link::Page(Platform::Twitch), Link::Page(Platform::Kick), Link::Page(Platform::Youtube)]
      {
        let words = crate::i18n::raw(l, link.label()).unwrap_or_default();
        let key = hotkey(&Act::Open(link)).unwrap();
        assert!(words.to_lowercase().contains(key), "{}: {words}", crate::i18n::lang::CODES[l]);
      }
    }
  }

  // a card lists its person's pages, signed out too: the chatter page and their own platform's page at once, the
  // heatsync profile and the other platforms once heatsync has said who they are
  #[test]
  fn a_card_lists_the_persons_pages() {
    let (net, _rx) = Net::tap();
    let app = App::new(net, vec!["fo_one".into()], false);
    let acts = |app: &App, info: Info| -> Vec<Act> {
      let who = Subject {
        platform: Platform::Kick,
        chan: "room".into(),
        login: "kim".into(),
        nick: "kim".into(),
        user_id: "7".into(),
        msg_id: "".into(),
        color: 0,
        own: false,
        paint: None,
      };
      app
        .card_rows(&who, &Load::Done(info), &Clip::default())
        .into_iter()
        .map(|r| r.0)
        .filter(|a| matches!(a, Act::Open(_)))
        .collect()
    };
    use Link::*;
    assert_eq!(
      acts(&app, Info::default()),
      [Act::Open(Chatter), Act::Open(Page(Platform::Kick)), Act::Open(Follow(Platform::Kick))]
    );
    let known = Info {
      registered: true,
      username: Some("kim".into()),
      pages: vec![(Platform::Twitch, "kim".into())],
      ..Info::default()
    };
    assert_eq!(
      acts(&app, known),
      [
        Act::Open(Profile),
        Act::Open(Chatter),
        Act::Open(Page(Platform::Kick)),
        Act::Open(Page(Platform::Twitch)),
        // follow where they are: kick and twitch, not youtube (no page for it)
        Act::Open(Follow(Platform::Twitch)),
        Act::Open(Follow(Platform::Kick)),
      ]
    );
  }

  // the card's name wears the paint a chat row would: gone while its wearer is hidden or the 7tv paints are off
  #[test]
  fn the_cards_name_follows_the_rows_paint_rules() {
    use crate::cosmetics::{Cosmetic, paint::Paint};
    let (net, _rx) = Net::tap();
    let mut app = App::new(net, vec!["fo_one".into()], false);
    let id = PaintId::Twitch(42);
    let paint = Paint::parse(&serde_json::json!({"id": "G", "function": "linear-gradient", "angle": 90,
      "stops": [{"at": 0, "color": 0xff0000ffu32 as i32}, {"at": 1, "color": 0x0000ffffu32 as i32}]}))
    .unwrap();
    app.res.cosmetics.seed(id.clone(), Cosmetic { paint: Some(std::sync::Arc::new(paint)), ..Default::default() });
    let who = Subject {
      platform: Platform::Twitch,
      chan: "room".into(),
      login: "kim".into(),
      nick: "kim".into(),
      user_id: "42".into(),
      msg_id: "".into(),
      color: 0,
      own: false,
      paint: Some(id.clone()),
    };
    let chat = app.tabs.iter().position(|t| &*t.name == "fo_one").unwrap();
    app.select(chat);
    app.open_card(who);
    assert!(app.card().is_some());
    assert!(app.card_paint().is_some(), "worn");
    app.res.cosmetics.hidden.toggle(&id);
    assert!(app.card_paint().is_none(), "hidden");
    app.res.cosmetics.hidden.toggle(&id);
    app.res.cosmetics.on = false;
    assert!(app.card_paint().is_none(), "7tv paints off");
  }
}
