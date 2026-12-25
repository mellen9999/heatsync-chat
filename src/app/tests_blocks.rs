// a block made here goes to the account while signed in, and the ones this machine made before the login go up
// once; a person with no platform, or no heatsync name, stays on this machine
use super::*;
use crate::model::filter;
use crate::net::auth::Me;
use crate::net::mutes::{Lists, Op};
use crate::net::{Cmd, NetEvent};

fn me() -> Me {
  Me {
    username: "me_dev".into(),
    platform: "twitch".into(),
    twitch: Some("me_dev".into()),
    twitch_id: Some(1),
    names: vec!["me_dev".into()],
    kick: None,
    youtube: None,
    packs: vec![],
  }
}

fn boot() -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, rx) = Net::tap();
  let mut a = App::new(net, vec!["fo_one".into()], false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 400);
  filter::edit(|f| *f = Default::default());
  (a, rx)
}

fn ops(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Op> {
  std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| match c {
      Cmd::Mute(op) => Some(op),
      _ => None,
    })
    .collect()
}

fn lists(blocks: &[&str], known: bool) -> Lists {
  Lists { mutes: vec![], blocks: blocks.iter().map(|b| (*b).into()).collect(), blocks_known: known, pings: None }
}

#[test]
fn a_block_and_an_unblock_made_here_go_to_the_account() {
  let (mut a, mut rx) = boot();
  a.on_net(NetEvent::Me(Some(me())));
  ops(&mut rx);
  a.block("twitch:troll");
  a.unblock("twitch:troll");
  assert_eq!(ops(&mut rx), [Op::Block("twitch:troll".into()), Op::Unblock("twitch:troll".into())]);
  // a name heatsync cannot hold, and a person with no platform, stay on this machine
  a.block("twitch:a.b");
  a.block("bare");
  assert!(ops(&mut rx).is_empty());
  assert!(filter::with(|f| f.blocked("twitch:a.b") && f.blocked("bare")));
  // a block that was already there says nothing twice
  a.block("kick:x");
  a.block("kick:x");
  assert_eq!(ops(&mut rx), [Op::Block("kick:x".into())]);
}

#[test]
fn signed_out_a_block_stays_on_this_machine_and_asks_nobody() {
  let (mut a, mut rx) = boot();
  a.block("twitch:troll");
  assert!(ops(&mut rx).is_empty());
  assert!(filter::with(|f| f.blocked("twitch:troll")));
}

#[test]
fn after_a_login_the_blocks_made_before_it_go_up_once() {
  let (mut a, mut rx) = boot();
  a.block("twitch:old");
  a.block("kick:old2");
  a.block("kick:theirs");
  a.block("bare");
  a.on_net(NetEvent::Me(Some(me())));
  ops(&mut rx);
  // the account did not answer: nothing is offered, nothing lost
  a.on_net(NetEvent::Lists(lists(&[], false)));
  assert!(ops(&mut rx).is_empty());
  // the account holds one of them already
  a.on_net(NetEvent::Lists(lists(&["kick:theirs", "twitch:new"], true)));
  assert_eq!(ops(&mut rx), [Op::Block("kick:old2".into()), Op::Block("twitch:old".into())]);
  assert!(filter::with(|f| f.blocked("twitch:new") && f.blocked("twitch:old") && f.blocked("bare")));
  // a later read of the list (another device blocked someone) offers nothing again
  a.on_net(NetEvent::Lists(lists(&["kick:theirs", "twitch:new"], true)));
  assert!(ops(&mut rx).is_empty());
  // a different login offers again
  a.filters_login_changed();
  a.block("twitch:later");
  ops(&mut rx);
  a.on_net(NetEvent::Lists(lists(&[], true)));
  assert!(ops(&mut rx).contains(&Op::Block("twitch:later".into())));
}
