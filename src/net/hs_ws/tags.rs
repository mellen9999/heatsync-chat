// `chat:origin_tag` frames (and the `emotes:used` vouches of the same send) the socket must not lose. a tag sent before the socket is signed in (the app just
// started, a socket just came back) or refused because it was not (`auth_required`, `session_expired`) used to
// vanish: the server dropped it without a word and this app never read the refusal, so that one send showed
// twice on every other device. held here until the socket says it is signed in, then sent once
use serde_json::Value;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

// a send holds its tag and one vouch per room it went to: a few sends' worth
const MAX_HELD: usize = 12;
// a tag older than this describes a send nobody is still waiting on
const MAX_AGE: Duration = Duration::from_secs(30);
// a refusal answers the tag sent just before it
const REFUSAL_WINDOW: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Tags {
  held: VecDeque<(Value, Instant)>,
  last: Option<(Value, Instant)>,
}

impl Tags {
  // a tag that cannot go yet
  pub fn hold(&mut self, f: Value, now: Instant) {
    if self.held.len() == MAX_HELD {
      self.held.pop_front();
    }
    self.held.push_back((f, now));
  }

  // a tag that went: remembered, in case the server says it was refused
  pub fn sent(&mut self, f: &Value, now: Instant) {
    self.last = Some((f.clone(), now));
  }

  // the server refused (not signed in): the tag it answers goes back to be sent after the next sign-in
  pub fn refused(&mut self, now: Instant) {
    if let Some((f, at)) = self.last.take()
      && now.duration_since(at) < REFUSAL_WINDOW
    {
      self.hold(f, at);
    }
  }

  // what to send now: nothing until the socket is signed in, then everything held that is still fresh, in order
  pub fn due(&mut self, signed_in: bool, now: Instant) -> Vec<Value> {
    if !signed_in {
      return Vec::new();
    }
    let out: Vec<Value> =
      self.held.drain(..).filter(|(_, at)| now.duration_since(*at) < MAX_AGE).map(|(f, _)| f).collect();
    if let Some(f) = out.last() {
      self.last = Some((f.clone(), now));
    }
    out
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn tag(id: &str) -> Value {
    json!({"type": "chat:origin_tag", "sendId": id})
  }

  #[test]
  fn a_tag_held_goes_once_when_the_socket_is_signed_in_and_not_before() {
    let (mut t, now) = (Tags::default(), Instant::now());
    t.hold(tag("a"), now);
    assert!(t.due(false, now).is_empty());
    assert_eq!(t.due(true, now), [tag("a")]);
    assert!(t.due(true, now).is_empty(), "never twice");
  }

  #[test]
  fn held_tags_keep_their_order_and_a_stale_one_is_dropped() {
    let (mut t, now) = (Tags::default(), Instant::now());
    t.hold(tag("old"), now);
    let later = now + Duration::from_secs(31);
    t.hold(tag("1"), later);
    t.hold(tag("2"), later);
    assert_eq!(t.due(true, later), [tag("1"), tag("2")]);
  }

  #[test]
  fn only_the_newest_few_are_held() {
    let (mut t, now) = (Tags::default(), Instant::now());
    for i in 0..(MAX_HELD + 3) {
      t.hold(tag(&i.to_string()), now);
    }
    let got = t.due(true, now);
    assert_eq!(got.len(), MAX_HELD);
    assert_eq!(got[0], tag("3"), "the oldest three went");
  }

  #[test]
  fn a_refusal_puts_the_tag_just_sent_back() {
    let (mut t, now) = (Tags::default(), Instant::now());
    t.sent(&tag("a"), now);
    t.refused(now + Duration::from_secs(1));
    assert_eq!(t.due(true, now + Duration::from_secs(2)), [tag("a")]);
    // a refusal of something older than the window answers some other frame, not this tag
    t.sent(&tag("b"), now);
    t.refused(now + Duration::from_secs(9));
    assert!(t.due(true, now + Duration::from_secs(10)).is_empty());
  }
}
