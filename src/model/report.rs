// reporting a feed post (the site's report menu): the seven reasons, the english word the report route
// takes for each whatever the language, and the body it is sent as
use serde_json::{Value, json};

use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
  Spam,
  Harassment,
  Csam,
  Ncii,
  Impersonation,
  Doxxing,
  Other,
}

// the site's order
pub const ALL: [Reason; 7] =
  [Reason::Spam, Reason::Harassment, Reason::Csam, Reason::Ncii, Reason::Impersonation, Reason::Doxxing, Reason::Other];

impl Reason {
  // what POST /api/report takes (its enum)
  pub fn word(self) -> &'static str {
    match self {
      Self::Spam => "spam",
      Self::Harassment => "harassment",
      Self::Csam => "csam",
      Self::Ncii => "ncii",
      Self::Impersonation => "impersonation",
      Self::Doxxing => "doxxing",
      Self::Other => "other",
    }
  }

  // what the menu row reads, in the user's language
  pub fn label(self) -> &'static str {
    match self {
      Self::Spam => t("app.engage.report_spam"),
      Self::Harassment => t("app.engage.report_harassment"),
      Self::Csam => t("app.engage.report_csam"),
      Self::Ncii => t("app.engage.report_ncii"),
      Self::Impersonation => t("app.engage.report_impersonation"),
      Self::Doxxing => t("app.engage.report_doxxing"),
      Self::Other => t("app.engage.report_other"),
    }
  }
}

// POST /api/report: a feed post is a message; the site's menu sends no details, and the route takes none
pub fn body(id: &str, reason: Reason) -> Value {
  json!({ "content_id": id, "content_type": "message", "reason": reason.word(), "details": "" })
}
