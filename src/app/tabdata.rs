// one tab's state: what the bar draws, what the box speaks as, what an open form holds it by
use super::stats;
use crate::model::message::Platform;
use crate::model::tabs::Kind;
use crate::ui::chat_view::ChatView;

pub(super) struct Tab {
  // never reused while the app runs: what an open form holds its tab by (places in the list move)
  pub(super) uid: u64,
  pub(super) name: Box<str>,
  pub(super) kind: Kind,
  pub(super) view: ChatView,
  pub(super) unread: bool,
  // when the newest thing that lit the tab (a line, a stream event) came, ms: a read at or after it clears the dot
  pub(super) unread_at: i64,
  // a stream line (live, offline, game switch) landed while you were elsewhere: the tab reads yellow
  pub(super) event: bool,
  // every feed merged into this tab: (platform, routing key)
  pub(super) sources: Vec<(Platform, Box<str>)>,
  // each source's leg id (model::sendto), parallel to `sources`: a primary's is its platform's name, an extra
  // channel's its leg key (`twitch:x_q`). short or empty = every source is the tab's own (a tab made without extras)
  pub(super) ids: Vec<Box<str>>,
  // the source the box speaks as (completions, the hint, watch): one of the feeds a send reaches
  pub(super) target: usize,
  // which feeds a send reaches (ctrl-n and alt-t step, alt-shift-1..6 flip a chip, on tabs with several channels); synced in the tab's entry
  pub(super) send: crate::model::sendto::Targets,
  // something took the tab over (a feed thread): `view` shows it, the tab's own lines wait here, still
  // filling, and the label reads `← back` until it closes
  pub(super) under: Option<ChatView>,
  // the number after its name (channel tabs)
  pub(super) count: crate::model::tab_count::Count,
  // its stream stats (/summary)
  pub(super) stats: stats::Count,
  // the one unsaved tab: a channel opened to look at (temp.rs). never written, never synced
  pub(super) temp: bool,
}

impl Tab {
  // the tab's own lines, wherever they are right now: chat lands here even while a thread covers it
  pub(super) fn chat(&mut self) -> &mut ChatView {
    self.under.as_mut().unwrap_or(&mut self.view)
  }

  // both, for what every line must hear (a catalog, a paint, a width)
  pub(super) fn views(&mut self) -> impl Iterator<Item = &mut ChatView> {
    std::iter::once(&mut self.view).chain(self.under.as_mut())
  }
}
