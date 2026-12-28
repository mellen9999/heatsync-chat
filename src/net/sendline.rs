// a chat line from the box to its feed: twitch over irc, kick and youtube through heatsync (or, with no login, twitch and
// kick straight to their own senders)
use tokio::sync::mpsc;

use super::dupe::ticket;
use super::lanes::Lanes;
use super::standing::{Refusal, Standing, Who};
use super::ticketmint::Mints;
use super::{Cmd, NetEvent, Out, irc, session};
use crate::model::message::Platform;

// what kick keeps of a line, in bytes (the ext's send-targets.js)
const KICK_BYTES: usize = 2048;

// a line's one send id and what it asked to be filed (net::ticketmint) live in `mints`; lines with no heatsync login
// leave through `lanes`, one room's lines in order, each after the ticket of its own send (never more than a
// moment's wait, and a line that has none goes out as it is)
pub(super) fn send_line(
  c: Cmd,
  irc_tx: &mpsc::UnboundedSender<irc::Cmd>,
  sess_tx: &mpsc::UnboundedSender<session::Cmd>,
  standing: &Standing,
  mints: &Mints,
  lanes: &mut Lanes,
  out: &Out,
) {
  let Cmd::Send { platform, chan, text, reply, send } = c else { return };
  // no login, or one not checked yet: the leg waits here and says why, rather than reach a feed that can only
  // refuse it in its own words (which told a signed-in person to log in)
  if let Some(why) = standing.hold(platform) {
    out.send(NetEvent::NotSent(Refusal { send, platform, chan, why }));
    return;
  }
  // a heatsync login stamps its lines itself; without one, a line may carry a ticket for its picks
  if standing.get() == Who::Out && platform != Platform::Youtube {
    let (irc_tx, sess_tx, mints) = (irc_tx.clone(), sess_tx.clone(), mints.clone());
    let key = format!("{}/{chan}", platform.name());
    lanes.run(&key, async move {
      let ticket = match &send {
        Some(id) => mints.ticket(id).await,
        None => None,
      };
      leave(platform, chan, text, reply, send, ticket, &irc_tx, &sess_tx);
    });
    return;
  }
  leave(platform, chan, text, reply, send, None, irc_tx, sess_tx);
}

// the line goes to its feed's sender, with its ticket on the end where the feed takes one
#[allow(clippy::too_many_arguments)]
fn leave(
  platform: Platform,
  chan: Box<str>,
  text: String,
  reply: Option<super::Reply>,
  send: Option<Box<str>>,
  ticket: Option<u32>,
  irc_tx: &mpsc::UnboundedSender<irc::Cmd>,
  sess_tx: &mpsc::UnboundedSender<session::Cmd>,
) {
  match platform {
    Platform::Twitch => {
      let _ = irc_tx.send(irc::Cmd::Send { chan, text, reply, ticket });
    }
    Platform::Kick => {
      // kick has no dup-bypass char: the ticket is the end of the line, if the line has room for it
      let text = match ticket.filter(|_| ticket::fits(&text, Platform::Kick.max_chars(), Some(KICK_BYTES))) {
        Some(n) => ticket::put(&text, n),
        None => text,
      };
      let _ = sess_tx.send(session::Cmd::Kick { chan, text, reply: reply.map(|r| r.id), send });
    }
    Platform::Youtube => {
      let _ = sess_tx.send(session::Cmd::Youtube { chan, text, send });
    }
  }
}

#[cfg(test)]
mod tests {
  use super::super::standing::{Who, Why};
  use super::*;

  type Rig = (
    mpsc::UnboundedSender<irc::Cmd>,
    mpsc::UnboundedReceiver<irc::Cmd>,
    mpsc::UnboundedSender<session::Cmd>,
    mpsc::UnboundedReceiver<session::Cmd>,
    Out,
    std::sync::mpsc::Receiver<NetEvent>,
  );

  fn rig() -> Rig {
    let (irc_tx, irc_rx) = mpsc::unbounded_channel();
    let (sess_tx, sess_rx) = mpsc::unbounded_channel();
    let (otx, orx) = std::sync::mpsc::channel();
    (irc_tx, irc_rx, sess_tx, sess_rx, Out::Pipe(otx), orx)
  }

  fn line(p: Platform, id: &str) -> Cmd {
    Cmd::Send { platform: p, chan: "x".into(), text: "gg".into(), reply: None, send: Some(id.into()) }
  }

  // every feed's leg leaves with the line's one send id: a youtube leg without it was filed [H] apart from the
  // twitch and kick ones, and every other device drew the send twice
  #[test]
  fn each_feed_leg_leaves_with_its_send_id() {
    let (irc_tx, _irc_rx, sess_tx, mut sess_rx, out, _orx) = rig();
    let me = Standing::default();
    me.set(Who::In);
    for p in [Platform::Kick, Platform::Youtube] {
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &Mints::default(), &mut Lanes::default(), &out);
    }
    let kick = sess_rx.try_recv().unwrap();
    let yt = sess_rx.try_recv().unwrap();
    assert!(matches!(kick, session::Cmd::Kick { send: Some(ref s), .. } if &**s == "hsc-1"));
    assert!(matches!(yt, session::Cmd::Youtube { send: Some(ref s), .. } if &**s == "hsc-1"));
  }

  fn held(orx: &std::sync::mpsc::Receiver<NetEvent>) -> Vec<(Platform, Why)> {
    orx.try_iter().filter_map(|e| if let NetEvent::NotSent(r) = e { Some((r.platform, r.why)) } else { None }).collect()
  }

  // no login at all: nothing goes anywhere, and every leg says so under its send id (the app says it once)
  #[test]
  fn with_no_login_no_leg_leaves_and_each_is_held_for_it() {
    let (irc_tx, mut irc_rx, sess_tx, mut sess_rx, out, orx) = rig();
    let me = Standing::default();
    me.set(Who::Out);
    for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &Mints::default(), &mut Lanes::default(), &out);
    }
    assert!(irc_rx.try_recv().is_err() && sess_rx.try_recv().is_err());
    assert_eq!(held(&orx), [(Platform::Twitch, Why::Out), (Platform::Kick, Why::Out), (Platform::Youtube, Why::Out)]);
  }

  // a login in hand that heatsync has not vouched for yet is not "log in": twitch waits (irc has no chat token
  // yet), kick and youtube go out with the login they hold
  #[test]
  fn a_login_still_being_checked_holds_twitch_only() {
    let (irc_tx, mut irc_rx, sess_tx, mut sess_rx, out, orx) = rig();
    let me = Standing::default();
    me.set(Who::Checking);
    for p in [Platform::Twitch, Platform::Kick] {
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &Mints::default(), &mut Lanes::default(), &out);
    }
    assert!(irc_rx.try_recv().is_err());
    assert!(matches!(sess_rx.try_recv(), Ok(session::Cmd::Kick { .. })));
    assert_eq!(held(&orx), [(Platform::Twitch, Why::Checking)]);
  }

  // signed in: every leg goes, twitch to irc (which says "isn't linked" itself when twitch is not)
  #[test]
  fn a_signed_in_send_goes_everywhere() {
    let (irc_tx, mut irc_rx, sess_tx, mut sess_rx, out, orx) = rig();
    let me = Standing::default();
    me.set(Who::In);
    for p in [Platform::Twitch, Platform::Kick] {
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &Mints::default(), &mut Lanes::default(), &out);
    }
    assert!(matches!(irc_rx.try_recv(), Ok(irc::Cmd::Send { .. })));
    assert!(matches!(sess_rx.try_recv(), Ok(session::Cmd::Kick { .. })));
    assert!(held(&orx).is_empty());
  }

  // the whole matrix in one place: every login state x every feed. each leg either leaves exactly once by its own
  // door or is held for the one reason that names what to do ("log in" only when nothing is in hand, "checking"
  // while a sign-in is being looked at); never both, never neither
  #[tokio::test]
  async fn every_login_state_sends_each_feed_once_or_holds_it_for_its_own_reason() {
    use super::super::standing::Sendable::{self, No, Ready};
    use Platform::{Kick, Twitch, Youtube};
    #[derive(Debug, PartialEq, Clone, Copy)]
    enum Does {
      Goes,
      Held(Why),
    }
    use Does::{Goes, Held};
    // (login, twitch send-only sign-in, kick send-only sign-in) -> what twitch, kick and youtube each do
    let cells: [(Who, Sendable, Sendable, [Does; 3]); 7] = [
      (Who::In, No, No, [Goes, Goes, Goes]),
      (Who::In, Ready, Ready, [Goes, Goes, Goes]),
      (Who::Checking, No, No, [Held(Why::Checking), Goes, Goes]),
      (Who::Out, No, No, [Held(Why::Out), Held(Why::Out), Held(Why::Out)]),
      (Who::Out, Ready, No, [Goes, Held(Why::Out), Held(Why::Out)]),
      (Who::Out, No, Ready, [Held(Why::Out), Goes, Held(Why::Out)]),
      (Who::Out, Ready, Ready, [Goes, Goes, Held(Why::Out)]),
    ];
    for (who, tw, kk, want) in cells {
      for (i, p) in [Twitch, Kick, Youtube].into_iter().enumerate() {
        let (irc_tx, mut irc_rx, sess_tx, mut sess_rx, out, orx) = rig();
        let me = Standing::default();
        me.set(who);
        me.set_sendable(Twitch, tw);
        me.set_sendable(Kick, kk);
        send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &Mints::default(), &mut Lanes::default(), &out);
        // a no-account leg leaves through its lane, after the ticket its send filed (a moment at most)
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let left = std::iter::from_fn(|| irc_rx.try_recv().ok().map(|_| ())).count()
          + std::iter::from_fn(|| sess_rx.try_recv().ok().map(|_| ())).count();
        let said = held(&orx);
        let got = match said.as_slice() {
          [] => Goes,
          [(hp, why)] => {
            assert_eq!(*hp, p);
            Held(*why)
          }
          more => panic!("{who:?}/{p:?}: one refusal per leg, not {more:?}"),
        };
        assert_eq!(got, want[i], "{who:?} tw={tw:?} kk={kk:?} {p:?}");
        assert_eq!(
          left,
          usize::from(got == Goes),
          "{who:?} {p:?}: exactly one cmd leaves a leg that goes, none a held one"
        );
      }
    }
  }

  // no heatsync login but a sign-in made to send: the leg goes, each after the ticket its send filed; the ticket
  // lands on the end of a kick line and in the twitch send for irc to place before its dup-bypass char
  #[tokio::test]
  async fn with_a_send_only_sign_in_a_leg_goes_with_the_ticket_its_send_filed() {
    use super::super::standing::Sendable;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (irc_tx, mut irc_rx, sess_tx, mut sess_rx, out, orx) = rig();
    let me = Standing::default();
    me.set(Who::Out);
    me.set_sendable(Platform::Twitch, Sendable::Ready);
    me.set_sendable(Platform::Kick, Sendable::Ready);
    let (mints, mut lanes) = (Mints::default(), Lanes::default());
    mints.start(
      reqwest::Client::new(),
      super::super::ticketmint::Ask { send: "hsc-1".into(), picks: vec![], who: vec![] },
    );
    for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &mints, &mut lanes, &out);
    }
    // youtube is held (it sends only through heatsync); the other two leave, in order, with no ticket here
    // (an empty ask files none)
    let twitch = tokio::time::timeout(std::time::Duration::from_secs(3), irc_rx.recv()).await.unwrap().unwrap();
    assert!(matches!(twitch, irc::Cmd::Send { ticket: None, .. }));
    let kick = tokio::time::timeout(std::time::Duration::from_secs(3), sess_rx.recv()).await.unwrap().unwrap();
    assert!(matches!(kick, session::Cmd::Kick { ref text, .. } if text == "gg"));
    assert_eq!(held(&orx), [(Platform::Youtube, Why::Out)]);
  }

  // a ticket is put on a kick line only when the line has room, and a twitch line carries it as a number
  #[test]
  fn a_ticket_lands_on_a_kick_line_with_room_and_not_on_a_full_one() {
    let (irc_tx, mut irc_rx, sess_tx, mut sess_rx, ..) = rig();
    leave(Platform::Kick, "x".into(), "gg".into(), None, None, Some(12345), &irc_tx, &sess_tx);
    let Ok(session::Cmd::Kick { text, .. }) = sess_rx.try_recv() else { panic!("kick") };
    assert_eq!(text, ticket::put("gg", 12345));
    leave(Platform::Kick, "x".into(), "y".repeat(498), None, None, Some(12345), &irc_tx, &sess_tx);
    let Ok(session::Cmd::Kick { text, .. }) = sess_rx.try_recv() else { panic!("kick") };
    assert_eq!(text, "y".repeat(498), "no room: plain");
    leave(Platform::Twitch, "x".into(), "gg".into(), None, None, Some(7), &irc_tx, &sess_tx);
    assert!(matches!(irc_rx.try_recv(), Ok(irc::Cmd::Send { ticket: Some(7), .. })));
  }
}
