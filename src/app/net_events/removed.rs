use super::{Message, Platform, f, now_ms, t, theme};
use crate::model::runs::Penalty;

// what a moderator took away, as the ext's notice row words it (irc.js CLEARCHAT/CLEARMSG): a timeout
// green, a ban, a wipe or a deletion red. the line itself stays, dimmed
pub(in crate::app) enum Removed<'a> {
  Line(&'a str),
  // who, what was done, and the moderator's name ("" when the frame names none)
  User(&'a str, Penalty, &'a str),
  All,
}

// "<what happened> by <mod>" when the frame names the moderator, as the site's notice rows read
fn by_mod(text: String, by: &str) -> String {
  if by.is_empty() { text } else { format!("{text} {}", f("app.net.by_mod", &[("by", by)])) }
}

// a timeout's length the way the site words it: the two biggest units, "10m", "2h30m", "1d", "45s". kick's length is
// its expiry minus its start, which can be a second off a round number: within 2s of a whole minute is that minute
fn mod_duration(secs: u32) -> String {
  let mut s = secs.max(1);
  let near = (s + 30) / 60 * 60;
  if s >= 120 && s.abs_diff(near) <= 2 {
    s = near;
  }
  for (unit, n, unit2, n2) in [("d", 86_400, "h", 3_600), ("h", 3_600, "m", 60), ("m", 60, "s", 1)] {
    if s < n {
      continue;
    }
    let rest = s % n / n2;
    return format!("{}{unit}{}", s / n, if rest > 0 { format!("{rest}{unit2}") } else { String::new() });
  }
  format!("{s}s")
}

pub(in crate::app) fn removed(p: Platform, what: Removed) -> Message {
  let (text, ink) = match what {
    Removed::Line("") => (t("app.net.removed_line").to_owned(), theme::red()),
    Removed::Line(who) => (f("app.net.removed_line_of", &[("who", who)]), theme::red()),
    Removed::User(who, Penalty::Timeout(Some(s)), by) => {
      (by_mod(f("app.net.timed_out_for", &[("who", who), ("dur", &mod_duration(s))]), by), theme::green())
    }
    Removed::User(who, Penalty::Timeout(None), by) => {
      (by_mod(f("app.net.timed_out_open", &[("who", who)]), by), theme::green())
    }
    Removed::User(who, Penalty::Ban, by) => (by_mod(f("app.net.banned", &[("who", who)]), by), theme::red()),
    Removed::All => (t("app.net.cleared").to_owned(), theme::red()),
  };
  let run = match what {
    Removed::User(who, penalty, _) => Some(Box::new(crate::model::runs::Run::new(who, &text, penalty == Penalty::Ban))),
    _ => None,
  };
  let mut m = Message::system(now_ms(), p, text);
  m.color = ink;
  m.x = run.map(|run| Box::new(crate::model::message::Extra { run: Some(run), ..Default::default() }));
  m
}

// a ban or timeout lifted, as the ext's notice row words it: "bob was unbanned (by mod)"
pub(in crate::app) fn unbanned(p: Platform, who: &str, by: &str) -> Message {
  Message::system(now_ms(), p, by_mod(f("mod.log.unbanned", &[("target", who)]), by))
}

#[cfg(test)]
mod tests {
  use super::*;

  // what a removal says: the action the frame names, the length when there is one, "by <mod>" when named
  #[test]
  fn a_removal_row_names_the_action_the_length_and_the_moderator() {
    let words = |p, by| removed(Platform::Kick, Removed::User("bob", p, by));
    let (a, b, c, d) = (
      words(Penalty::Timeout(Some(60)), ""),
      words(Penalty::Timeout(None), ""),
      words(Penalty::Ban, "mod"),
      words(Penalty::Timeout(None), "mod"),
    );
    assert_eq!(&*a.body, "bob timed out for 1m");
    assert_eq!((&*b.body, b.color), ("bob timed out", theme::green()), "no length is still a timeout, never red");
    assert_eq!((&*c.body, c.color), ("bob was permanently banned by mod", theme::red()));
    assert_eq!(&*d.body, "bob timed out by mod");
    // and a run counts it as the timeout it is
    assert!(!b.x.as_ref().and_then(|x| x.run.as_ref()).unwrap().red());
    assert!(c.x.as_ref().and_then(|x| x.run.as_ref()).unwrap().red());
  }
}
