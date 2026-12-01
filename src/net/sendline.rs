// a chat line from the box to its feed: twitch over irc, kick and youtube through heatsync
use tokio::sync::mpsc;

use super::standing::{Refusal, Standing, hold};
use super::{Cmd, NetEvent, Out, irc, session};
use crate::model::message::Platform;

pub(super) fn send_line(
  c: Cmd,
  irc_tx: &mpsc::UnboundedSender<irc::Cmd>,
  sess_tx: &mpsc::UnboundedSender<session::Cmd>,
  standing: &Standing,
  out: &Out,
) {
  let Cmd::Send { platform, chan, text, reply, send } = c else { return };
  // no login, or one not checked yet: the leg waits here and says why, rather than reach a feed that can only
  // refuse it in its own words (which told a signed-in person to log in)
  if let Some(why) = hold(standing.get(), platform) {
    out.send(NetEvent::NotSent(Refusal { send, platform, chan, why }));
    return;
  }
  match platform {
    Platform::Twitch => {
      let _ = irc_tx.send(irc::Cmd::Send { chan, text, reply });
    }
    Platform::Kick => {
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
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &out);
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
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &out);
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
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &out);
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
      send_line(line(p, "hsc-1"), &irc_tx, &sess_tx, &me, &out);
    }
    assert!(matches!(irc_rx.try_recv(), Ok(irc::Cmd::Send { .. })));
    assert!(matches!(sess_rx.try_recv(), Ok(session::Cmd::Kick { .. })));
    assert!(held(&orx).is_empty());
  }
}
