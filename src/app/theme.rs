// the colour theme in the window: the palette follows the setting, everything drawn is laid out again, and what
// the clamp changed is said in plain words
use super::*;
use crate::model::schema::Fx;
use crate::model::sync;
use crate::ui::theme;
use crate::ui::theme_engine::Note;

// a clamp note as a sentence: the accents are told once, however many were lightened
fn say_of(notes: &[Note]) -> String {
  let mut out: Vec<&str> = Vec::new();
  for n in notes {
    let key = match n {
      Note::BgDarkened => "settings.screen.theme_note_bg",
      Note::FgLightened => "settings.screen.theme_note_fg",
      Note::AccentLightened(_) => "settings.screen.theme_note_accents",
      Note::NotAColour(_) => "settings.screen.theme_bad",
    };
    if !out.contains(&key) {
      out.push(key);
    }
  }
  out.into_iter().map(t).collect::<Vec<_>>().join(" · ")
}

impl App {
  // the palette is the setting's; every row, bar and screen reads it as it is drawn next
  pub(super) fn theme_follow(&mut self) {
    let was = theme::was();
    theme::set(&self.set.theme());
    // what rows, the prediction banner and the pinned list stored of the old palette moves to the new one
    for v in self.tabs.iter_mut().flat_map(Tab::views) {
      v.recolour(&was);
    }
    self.pred_bar.preds.recolour(&was);
    self.pinned.posts.iter_mut().for_each(|p| p.color = was.name(p.color));
    self.res.apply_look(&self.set);
    self.relayout_where(None);
    // every bar and strip draws again on the new ground, not just what changed
    self.relayout_body();
    // what the account does not hold yet goes up with the next patch (its own word, coming in, is already held)
    let wire = self.set.theme_wire();
    if self.me.is_some() && self.acct.text_synced(sync::THEME) != Some(wire.as_str()) {
      self.acct.text_queue(sync::THEME, wire, super::now_ms());
    }
  }

  // the account's theme replaced ours. false = not a theme code (ignored, counted)
  pub(super) fn theme_in(&mut self, code: &str) -> bool {
    let mut next = self.set;
    if !next.set_theme_code(code) {
      return false;
    }
    if next != self.set {
      self.set = next;
      self.applied(Fx::Theme);
      self.set.save();
    }
    true
  }

  // a code typed or pasted: false = not a code (said, nothing changed). a light or faint one is kept clamped, and says so
  pub(super) fn theme_typed(&mut self, code: &str) -> bool {
    if !code.is_empty() && crate::ui::theme_engine::parse(code).is_none() {
      self.say(t("settings.screen.theme_bad"));
      return false;
    }
    true
  }

  pub(super) fn theme_clamped(&mut self, code: &str) {
    let notes = crate::model::scheme::notes_of(code);
    if !notes.is_empty() {
      self.say(say_of(&notes));
    }
  }

  // y on the theme row: the code goes to the clipboard, ready to share
  pub(super) fn theme_copy(&mut self) {
    let code = self.set.theme_wire();
    self.copy(&code, t("settings.screen.theme_copied"));
  }

  // p on the theme row: the clipboard is read off the ui thread, then worn like `/themecode <it>`
  pub(super) fn theme_paste(&mut self) {
    self.net.send(crate::net::Cmd::PasteTheme);
  }

  // what the clipboard held: a theme code is worn (a light one kept dark, and said so), anything else is said and
  // changes nothing
  pub(super) fn on_theme_pasted(&mut self, got: Result<String, String>) {
    let text = match got {
      Ok(text) => text,
      Err(why) => return self.say(why),
    };
    let code = text.trim();
    match crate::model::schema::def("theme_code") {
      Some(d) if !code.is_empty() && crate::ui::theme_engine::parse(code).is_some() => self.text_to(d, code),
      _ => self.say(t("settings.screen.theme_bad")),
    }
  }
}
