// twitch cheer words drawn as their art (model/cheermotes.rs): the first cheer line of a room asks heatsync for
// that room's art, and when it lands the lines already on screen are drawn again with it
use super::App;
use crate::model::message::{Message, Platform};
use crate::net::Cmd;
use crate::util::time::now_ms;

impl App {
  // a twitch line that came with bits: its room's art is asked for, once, and again later after an empty answer
  pub(super) fn ask_cheers(&mut self, ch: &str, m: &Message) {
    if m.platform != Platform::Twitch || m.x.as_ref().is_none_or(|x| x.bits == 0) {
      return;
    }
    let room = ch.to_ascii_lowercase();
    if self.res.cheers.want(&room, now_ms()) {
      self.net.send(Cmd::Cheermotes(room.into()));
    }
  }

  pub(super) fn on_cheermotes(&mut self, room: &str, art: Option<crate::model::cheermotes::Art>) {
    if self.res.cheers.got(room, art, now_ms()) {
      self.relayout_where(None);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::net::Net;
  use crate::net::NetEvent;

  fn cheer(bits: u32) -> Message {
    let mut m = Message::system(1, Platform::Twitch, "x");
    m.body = "Cheer100".into();
    if bits > 0 {
      m.extra().bits = bits;
    }
    m
  }

  fn asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) -> Vec<Box<str>> {
    std::iter::from_fn(|| rx.try_recv().ok())
      .filter_map(|c| if let Cmd::Cheermotes(r) = c { Some(r) } else { None })
      .collect()
  }

  #[test]
  fn the_first_cheer_line_of_a_room_asks_once_and_a_plain_line_never_does() {
    let (net, mut rx) = Net::tap();
    let mut app = App::new(net, vec!["forsen".into()], false);
    let _ = asked(&mut rx);
    app.ask_cheers("Forsen", &cheer(0));
    assert!(asked(&mut rx).is_empty());
    app.ask_cheers("Forsen", &cheer(100));
    app.ask_cheers("Forsen", &cheer(100));
    assert_eq!(asked(&mut rx), ["forsen".into()]);
    // the answer: nothing usable waits, art draws what is on screen again
    app.on_net(NetEvent::Cheermotes { room: "forsen".into(), art: None });
    app.ask_cheers("Forsen", &cheer(100));
    assert!(asked(&mut rx).is_empty(), "an empty answer backs off");
    let mut other = cheer(100);
    other.platform = Platform::Kick;
    app.ask_cheers("xqc", &other);
    assert!(asked(&mut rx).is_empty(), "twitch only");
  }
}
