// a tab that reads several channels is its first channel's name alone on the bar; resting the pointer on it lists them
// all, a small card beside the pointer (ext: the tab's hover title). a tab of one channel shows nothing. it is drawn from
// the pointer's tab alone (`hover.tab`), so it holds no state of its own and costs nothing while the pointer is still
use super::App;
use crate::model::mark::Mark;
use crate::model::message::Platform;
use crate::ui::canvas::Rect;
use crate::ui::card::View;
use crate::ui::{peek, theme};

// one row per channel, in the tab's order: its platform's mark and its name. None = the tab reads one channel
pub(super) fn rows(sources: &[(Platform, Box<str>)]) -> Option<Vec<(&'static str, String)>> {
  (sources.len() > 1)
    .then(|| sources.iter().map(|(p, k)| (Mark::from(*p).tag(), k.trim_start_matches('@').to_string())).collect())
}

impl App {
  // does the tab at this place in the bar read several channels (so its card comes and goes with the pointer)
  pub(super) fn bar_tab_is_merged(&self, at: Option<usize>) -> bool {
    at.and_then(|p| self.bar_map.get(p)).and_then(|&i| self.tabs.get(i)).is_some_and(|t| t.sources.len() > 1)
  }

  pub(super) fn draw_tab_peek(&mut self) -> Option<Rect> {
    if !self.tip_free() {
      return None;
    }
    let t = self.tabs.get(*self.bar_map.get(self.hover.tab?)?)?;
    let rows = rows(&t.sources)?;
    let name = t.name.clone();
    let v = View {
      hint: "",
      nick: &name,
      color: theme::fg(),
      paint: None,
      pronouns: None,
      sub: None,
      tag: ("", theme::fg()),
      rows: &rows,
      note: None,
      bad: false,
      mine: None,
      recent: &[],
    };
    let bounds = self.chat_area();
    Some(peek::draw(&mut self.canvas, &mut self.res.text, bounds, self.pointer, &v, None, 0))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn s(p: Platform, k: &str) -> (Platform, Box<str>) {
    (p, k.into())
  }

  #[test]
  fn a_tab_of_several_channels_lists_them_all_and_one_channel_lists_nothing() {
    assert_eq!(rows(&[s(Platform::Twitch, "nl_kripp")]), None);
    assert_eq!(
      rows(&[s(Platform::Twitch, "nl_kripp"), s(Platform::Youtube, "@kripp")]),
      Some(vec![("[T]", "nl_kripp".to_string()), ("[Y]", "kripp".to_string())])
    );
    let three = rows(&[s(Platform::Twitch, "nl_kripp"), s(Platform::Kick, "kripp"), s(Platform::Youtube, "@kripp")]);
    assert_eq!(three.map(|r| r.len()), Some(3));
    let two_twitch =
      rows(&[s(Platform::Twitch, "nl_kripp"), s(Platform::Twitch, "other"), s(Platform::Youtube, "@kripp")]);
    assert_eq!(
      two_twitch.map(|r| r.iter().map(|x| x.1.clone()).collect::<Vec<_>>()),
      Some(vec!["nl_kripp".into(), "other".into(), "kripp".into()])
    );
  }
}
