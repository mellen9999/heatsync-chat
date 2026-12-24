// /vod: a twitch vod's chat over the channel's tab, drawn as chat and paced by a clock of our own. the tab
// is the channel's (so its emotes load as they do live), taken over like the logs: esc / q goes back. space
// pauses, h l seek, [ ] change the speed, g jumps to a time, o plays the video. data and clock: model::replay
use std::time::{Duration, Instant};

use winit::keyboard::{Key, NamedKey};

use super::{App, now_ms};
use crate::i18n::{f, t};
use crate::model::message::{Message, Platform};
use crate::model::replay::{self, Bucket, CAP, Replay, Vod, clock_text};
use crate::net::{Cmd, social};
use crate::ui::chat_view::ChatView;

const BEAT: Duration = Duration::from_millis(250);

pub(super) struct Shown {
  pub r: Replay,
  // an answer asked for by a replay since closed is dropped
  epoch: u32,
  // the second the hint last showed
  drawn: i64,
  // `g`: the time being typed
  jump: Option<String>,
}

impl App {
  // /vod <id or link> [time]
  pub(super) fn vod_command(&mut self, rest: &str) {
    let mut it = rest.split_whitespace();
    let named = it.next().and_then(replay::vod_ref);
    let time = it.next().map(replay::offset);
    let Some((id, linked)) = named.filter(|_| time != Some(None) && it.next().is_none()) else {
      return self.usage_of("/vod");
    };
    let at = time.flatten().or(linked).unwrap_or(0);
    self.vod_ask = Some((id.clone(), at));
    self.net.send(Cmd::Social(social::Cmd::Vod(id)));
    self.say(t("app.vod.loading"));
  }

  pub(super) fn on_vod(&mut self, id: &str, res: Result<Vod, u16>) {
    let Some((_, at)) = self.vod_ask.take_if(|a| *a.0 == *id) else { return };
    let vod = match res {
      Ok(v) => v,
      Err(404) => return self.say(t("app.vod.gone")),
      Err(_) => return self.say(t("app.vod.failed")),
    };
    if !vod.broadcast {
      return self.say(t("app.vod.only_stream"));
    }
    self.takeover_close();
    let channel = vod.channel.clone();
    self.open_channel(Platform::Twitch, &channel);
    let has = |t: &super::Tab| t.sources.iter().any(|s| s.0 == Platform::Twitch && s.1 == channel);
    // no tab could be made: open_channel said why
    if !self.tabs.get(self.active).is_some_and(has) {
      return;
    }
    let width = self.body().w;
    let Some(tab) = self.tabs.get_mut(self.active) else { return };
    let mut v = ChatView::new(CAP, channel);
    v.glow = false;
    v.timestamps = false;
    v.resize(width);
    tab.under = Some(std::mem::replace(&mut tab.view, v));
    self.vod_epoch = self.vod_epoch.wrapping_add(1);
    let r = Replay::new(vod, at, now_ms());
    self.replay = Some(Shown { r, epoch: self.vod_epoch, drawn: -1, jump: None });
    self.bar_dirty = true;
    self.replay_tick();
  }

  pub(super) fn on_vod_chat(&mut self, epoch: u32, bucket: i64, res: Option<Bucket>) {
    let Some(s) = self.replay.as_mut().filter(|s| s.epoch == epoch) else { return };
    s.r.landed(bucket, res, now_ms());
    s.drawn = -1;
    self.replay_tick();
  }

  // the replay while it is on screen
  pub(super) fn replay_shown(&self) -> Option<&Shown> {
    self.replay.as_ref().filter(|_| self.takeover_tab() == Some(self.active))
  }

  // one beat of the clock: ask for what is missing, draw what it crossed
  pub(super) fn replay_tick(&mut self) {
    self.replay_due = None;
    let (Some(i), Some(s)) = (self.takeover_tab(), self.replay.as_mut()) else { return };
    let now = now_ms();
    let step = s.r.tick(now);
    for bucket in step.ask {
      let ask = social::Cmd::VodChat { epoch: s.epoch, channel: s.r.vod.channel.clone(), bucket, start: s.r.vod.start };
      self.net.send(Cmd::Social(ask));
    }
    let note = s.r.note(now);
    let second = s.r.pos(now) / 1000;
    let turned = std::mem::replace(&mut s.drawn, second) != second;
    if s.r.playing() || note.is_some() {
      self.replay_due = Some(Instant::now() + BEAT);
    }
    let v = &mut self.tabs[i].view;
    v.set_empty(note.unwrap_or_default());
    let mut drew = turned;
    if let Some(lines) = step.reset {
      v.clear();
      lines.into_iter().for_each(|m| v.push(m));
      v.scroll_to_bottom();
      drew = true;
    }
    drew |= !step.append.is_empty();
    step.append.into_iter().for_each(|m: Message| v.push(m));
    if drew && i == self.active {
      self.input_dirty = true;
      self.wake();
    }
  }

  // the box's hint: where the clock is and the keys
  pub(super) fn replay_hint(&self, s: &Shown) -> String {
    if let Some(typed) = &s.jump {
      return f("app.vod.jump", &[("time", typed)]);
    }
    let now = now_ms();
    let rate = s.r.rate().to_string();
    let head = f("app.vod.at", &[("at", &clock_text(s.r.pos(now))), ("total", &clock_text(s.r.vod.duration))]);
    let state = t(if s.r.playing() { "app.vod.playing" } else { "app.vod.paused" });
    let mut parts = vec![head, format!("{rate}x"), state.into()];
    parts.extend(s.r.note(now).map(String::from));
    parts.push(t("app.vod.keys").into());
    parts.join(" · ")
  }

  fn replay_change(&mut self, change: impl FnOnce(&mut Replay, i64)) {
    let Some(s) = &mut self.replay else { return };
    change(&mut s.r, now_ms());
    s.drawn = -1;
    self.replay_tick();
  }

  // j / k move the pick through the lines
  fn replay_move(&mut self, by: i32) {
    let (Some(i), h) = (self.takeover_tab(), self.chat_area().h) else { return };
    let (v, res) = (&mut self.tabs[i].view, &mut self.res);
    if v.selected().is_none() {
      v.select_start(res, h);
    } else {
      v.select_move(by, res, h);
    }
  }

  // `g`: digits and colons build a time, enter goes there, esc drops it
  fn replay_jump(&mut self, key: &Key<&str>) {
    let Some(s) = &mut self.replay else { return };
    let Some(typed) = &mut s.jump else { return };
    match key {
      Key::Named(NamedKey::Enter) => {
        let to = replay::offset(typed);
        s.jump = None;
        if let Some(to) = to {
          self.replay_change(|r, now| r.seek_to(to * 1000, now));
        }
      }
      Key::Named(NamedKey::Escape) => s.jump = None,
      Key::Named(NamedKey::Backspace) => {
        typed.pop();
      }
      Key::Character(c) if typed.len() < 8 && c.bytes().all(|b| b.is_ascii_digit() || b == b':') => typed.push_str(c),
      _ => {}
    }
  }

  // the replay's own keys, ahead of the box's while it is empty. false = not one of them
  pub(super) fn replay_key(&mut self, key: Key<&str>) -> bool {
    let Some(s) = self.replay_shown() else { return false };
    if self.mods.control_key() || self.mods.alt_key() || !self.line.text.is_empty() {
      return false;
    }
    if s.jump.is_some() {
      self.replay_jump(&key);
      self.input_dirty = true;
      self.wake();
      return true;
    }
    match key {
      Key::Named(NamedKey::Escape | NamedKey::Backspace) | Key::Character("q") => {
        self.takeover_close();
      }
      Key::Named(NamedKey::Space) => self.replay_change(Replay::toggle),
      Key::Character("h") | Key::Named(NamedKey::ArrowLeft) => self.replay_change(|r, now| r.seek_by(-5_000, now)),
      Key::Character("l") | Key::Named(NamedKey::ArrowRight) => self.replay_change(|r, now| r.seek_by(5_000, now)),
      Key::Character("H") => self.replay_change(|r, now| r.seek_by(-60_000, now)),
      Key::Character("L") => self.replay_change(|r, now| r.seek_by(60_000, now)),
      Key::Character("[") => self.replay_change(|r, now| r.speed_by(-1, now)),
      Key::Character("]") => self.replay_change(|r, now| r.speed_by(1, now)),
      Key::Character("j") | Key::Named(NamedKey::ArrowDown) => self.replay_move(1),
      Key::Character("k") | Key::Named(NamedKey::ArrowUp) => self.replay_move(-1),
      Key::Character("G") => {
        if let Some(i) = self.takeover_tab() {
          self.tabs[i].view.deselect();
          self.tabs[i].view.scroll_to_bottom();
        }
      }
      Key::Character("g") => {
        if let Some(s) = &mut self.replay {
          s.jump = Some(String::new());
        }
      }
      Key::Character("o") => {
        if let Some(s) = &self.replay {
          let url = format!("https://www.twitch.tv/videos/{}", s.r.vod.id);
          self.play(&url);
        }
      }
      _ => return false,
    }
    self.input_dirty = true;
    self.wake();
    true
  }
}
