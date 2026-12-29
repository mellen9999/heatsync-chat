// heatsync's socket holds 50 rooms: a tab turned away says so in its own words, and the tab on screen tells the socket
// which rooms to join first
use super::*;
use crate::net::Cmd;
use crate::net::hs_ws::Cmd as HsCmd;

fn boot(tabs: &[&str]) -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, mut rx) = Net::tap();
  let mut app = App::new(net, tabs.iter().map(|t| (*t).into()).collect(), false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(520, 300);
  while rx.try_recv().is_ok() {}
  (app, rx)
}

#[test]
fn a_room_the_socket_turned_away_is_said_in_its_tab_only() {
  let (mut app, _rx) = boot(&["fo_one", "kick:x_q"]);
  let (a, b) = (crate::model::tabs::BUILTIN.len(), crate::model::tabs::BUILTIN.len() + 1);
  app.on_net(NetEvent::RoomFull(Platform::Kick, "x_q".into()));
  let said = |i: usize| app.tabs[i].view.last_msg().map(|m| m.body.to_string());
  assert_eq!(said(b).as_deref(), Some("too many rooms open: heatsync carries 50 at once"));
  assert_ne!(said(a).as_deref(), Some("too many rooms open: heatsync carries 50 at once"));
}

#[test]
fn picking_a_tab_names_its_channels_to_the_socket() {
  let (mut app, mut rx) = boot(&["fo_one", "kick:x_q"]);
  app.activate(crate::model::tabs::BUILTIN.len() + 1);
  let legs: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
    .filter_map(|c| if let Cmd::Hs(HsCmd::Front(l)) = c { Some(l) } else { None })
    .collect();
  assert_eq!(legs, [vec![(Platform::Kick, Box::<str>::from("x_q"))]]);
}
