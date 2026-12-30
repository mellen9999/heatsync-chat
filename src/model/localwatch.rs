// channels followed on this device for live lines only, with no heatsync account behind them: a twitch login or a kick
// slug (`/follow` on a channel heatsync has no account for, the twitch follows a login lists, the line `/kickfollows`
// takes). the went-live and switched rows read them like any follow (net/following.rs); nothing about a channel is kept
// but its name, only on this machine, and a login to heatsync never takes one off (they have no heatsync id to move).
// one line a channel in the file: `platform<TAB>login`
use super::ident;
use super::message::Platform;

// the same cap as the follows kept on this device
pub const CAP: usize = super::localfollow::CAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Add {
  Added,
  Have,
  Full,
  Bad,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct List(Vec<(Platform, Box<str>)>);

// a name this list may hold: twitch and kick only (a youtube channel has no public live check here)
fn ok(p: Platform, login: &str) -> bool {
  match p {
    Platform::Twitch => ident::twitch_room(login),
    Platform::Kick => ident::kick_slug(login),
    Platform::Youtube => false,
  }
}

impl List {
  // whatever the file held: only well-formed, unique entries survive, oldest first, no more than the cap
  pub fn parse(text: &str) -> List {
    let mut l = List::default();
    for line in text.lines() {
      let Some((p, login)) = line.split_once('\t') else { continue };
      let p = match p {
        "twitch" => Platform::Twitch,
        "kick" => Platform::Kick,
        _ => continue,
      };
      l.add(p, login.trim());
    }
    l
  }

  pub fn text(&self) -> String {
    self.0.iter().map(|(p, l)| format!("{}\t{l}\n", p.name())).collect()
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn entries(&self) -> &[(Platform, Box<str>)] {
    &self.0
  }

  pub fn has(&self, p: Platform, login: &str) -> bool {
    self.0.iter().any(|(q, l)| *q == p && l.eq_ignore_ascii_case(login))
  }

  pub fn add(&mut self, p: Platform, login: &str) -> Add {
    let login = login.to_ascii_lowercase();
    if !ok(p, &login) {
      return Add::Bad;
    }
    if self.has(p, &login) {
      return Add::Have;
    }
    if self.0.len() >= CAP {
      return Add::Full;
    }
    self.0.push((p, login.into()));
    Add::Added
  }

  pub fn remove(&mut self, p: Platform, login: &str) -> bool {
    let n = self.0.len();
    self.0.retain(|(q, l)| !(*q == p && l.eq_ignore_ascii_case(login)));
    self.0.len() != n
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn junk_in_the_file_is_dropped_and_the_rest_keeps_its_order() {
    let l =
      List::parse("twitch\tShroud\nkick\tsome-slug\nyoutube\t@x\ntwitch\tbad name\nnope\nkick\tsome-slug\ntwitch\t\n");
    assert_eq!(l.entries(), [(Platform::Twitch, "shroud".into()), (Platform::Kick, "some-slug".into())]);
    assert!(List::parse("").is_empty());
  }

  #[test]
  fn add_remove_and_the_cap() {
    let mut l = List::default();
    assert_eq!(l.add(Platform::Kick, "Xqc"), Add::Added);
    assert_eq!(l.add(Platform::Kick, "xqc"), Add::Have);
    assert_eq!(l.add(Platform::Twitch, "xqc"), Add::Added, "the same name on another platform is another channel");
    assert_eq!(l.add(Platform::Twitch, "../x"), Add::Bad);
    assert_eq!(l.add(Platform::Youtube, "@x"), Add::Bad);
    assert!(l.remove(Platform::Kick, "XQC") && !l.remove(Platform::Kick, "xqc"));
    for i in 0..CAP {
      l.add(Platform::Twitch, &format!("u{i}"));
    }
    assert_eq!(l.entries().len(), CAP);
    assert_eq!(l.add(Platform::Twitch, "one_more"), Add::Full);
    assert_eq!(List::parse(&l.text()), l);
  }
}
