// report a feed post (the site's report menu): the line menu's report row opens the reasons, a reason sends
// the report, and the answer is one plain line. only someone else's post offers it (engage_rows)
use super::App;
use super::feed::login_first;
use super::overlay::Overlay;
use super::pop::{Act, Pop};
use crate::i18n::t;
use crate::model::report::{self, Reason};
use crate::net::Cmd;
use crate::net::social;

impl App {
  // the reasons, asked about the picked post. its id is kept now so the answer can't land on another post
  pub(super) fn report_ask(&mut self) {
    let Some(id) = self.selected_row_post_id() else { return };
    if self.me.is_none() {
      return self.say(login_first());
    }
    self.pending_report = Some(id);
    let chat = self.chat_area();
    let rows = report::ALL.iter().map(|r| (Act::ReportWhy(*r), r.label().to_owned())).collect();
    self.overlay =
      Some(Overlay::Pop(Pop::ask(t("app.engage.report").into(), (chat.x + 24, chat.y + chat.h / 4), rows)));
    self.pop_changed();
  }

  pub(super) fn report_go(&mut self, reason: Reason) {
    if let Some(id) = self.pending_report.take() {
      self.net.send(Cmd::Social(social::Cmd::Report { id, reason }));
    }
  }

  // "reported" only once the site took it, so a reporter never sees a confirmation that isn't true
  pub(super) fn on_reported(&mut self, res: Result<(), u16>) {
    match res {
      Ok(()) => self.say(t("app.engage.reported")),
      Err(401) => {
        self.lapsed();
        self.say(login_first())
      }
      Err(_) => self.say(t("app.engage.report_failed")),
    }
  }
}
