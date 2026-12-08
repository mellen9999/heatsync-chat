// the font picker: the settings font row opens every family the system has (fontique's list: DirectWrite on
// windows, fontconfig elsewhere), j/k or the wheel to move, enter or a click picks, / filters, esc closes. a
// pick goes through the same path as `/font name`, so the screen's text changes at once and a family that
// can't be drawn is said and taken back. the first row is the system monospace
use super::App;
use super::screen::{Page, Target};
use crate::i18n::t;
use crate::ui::sheet::L;

// the rows the filter keeps: the system monospace (only with nothing typed), then each family whose name has every
// word typed, in the order given. `current` is the saved family ("" = the system monospace)
pub(super) fn rows(all: &[String], q: &str, current: &str) -> (Vec<L>, Vec<Target>) {
  let q = q.trim().to_lowercase();
  let mut lines = Vec::new();
  let mut marks = Vec::new();
  // the family in use wears the same [on] a switch does
  let mark = |on: bool| on.then_some(true);
  if q.is_empty() {
    lines.push(L::Row {
      a: t("settings.font_family.none").to_owned(),
      b: String::new(),
      pill: mark(current.is_empty()),
    });
    marks.push(Target::FontOff);
  }
  for (i, name) in all.iter().enumerate() {
    let hay = name.to_lowercase();
    if q.split_whitespace().all(|w| hay.contains(w)) {
      lines.push(L::Row { a: name.clone(), b: String::new(), pill: mark(name.eq_ignore_ascii_case(current)) });
      marks.push(Target::Font(i));
    }
  }
  // a filter that keeps nothing says so, on a row that can't be picked
  if marks.is_empty() {
    lines.push(L::Row { a: t("app.font.no_match").to_owned(), b: String::new(), pill: None });
    marks.push(Target::None);
  }
  (lines, marks)
}

impl App {
  // the font row's enter: the families on screen, the cursor on the one in use
  pub(super) fn fonts_open(&mut self) {
    let all = self.res.text.family_list();
    self.open_screen(Page::Fonts);
    let current = self.set.font_family.as_str().to_owned();
    let Some(s) = self.screen.as_mut() else { return };
    let (lines, marks) = rows(&all, "", &current);
    let at = marks
      .iter()
      .position(|m| match m {
        Target::Font(i) => all[*i].eq_ignore_ascii_case(&current),
        Target::FontOff => current.is_empty(),
        _ => false,
      })
      .unwrap_or(0);
    s.fonts = all;
    s.st.at = at;
    s.st.settle(&lines);
  }

  // a family picked (None = the system monospace): set as `/font` sets it, the screen stays so the next can be tried
  pub(super) fn font_pick(&mut self, i: Option<usize>) {
    let name = match i {
      Some(i) => match self.screen.as_ref().and_then(|s| s.fonts.get(i)) {
        Some(n) => n.clone(),
        None => return,
      },
      None => "off".to_owned(),
    };
    let Some(d) = crate::model::schema::DEFS.iter().find(|d| d.fx == crate::model::schema::Fx::Font) else { return };
    self.text_to(d, &name);
  }
}
