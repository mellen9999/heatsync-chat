// the case switch from the settings screen: a line drawn before it was flipped is drawn again by it
use super::App;
use crate::emotes::{Emote, Provider};
use crate::model::message::{Kind, Message, Platform};
use crate::model::schema::{Fx, def};
use crate::net::Net;

#[test]
fn flipping_the_switch_redraws_the_lines_already_on_screen() {
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["forsen".into()], false);
  let kekw =
    Emote { url: "https://cdn.7tv.app/emote/K/1x.webp".into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(None, Provider::SevenTv, [("KEKW".into(), kekw)].into());
  let mut m = Message::system(1, Platform::Twitch, "kekw");
  m.kind = Kind::Chat;
  let word = |app: &mut App| {
    crate::emotes::resolve::find_word(&mut app.res.sources(), "forsen", &m, 0, 4, "kekw").map(|f| f.0.to_string())
  };
  assert_eq!(word(&mut app), None);
  app.tabs[app.active].chat().push(m.clone());
  app.redraw();
  let d = def("fold_emotes").unwrap();
  // the row's effect is the look: every view is laid out again (Fx::Look -> relayout_where), reading the new answer
  assert_eq!(d.fx, Fx::Look);
  app.set_switch(d, true);
  assert!(app.res.look.fold_emotes);
  assert!(word(&mut app).is_some_and(|u| u.contains("/K/")));
  app.set_switch(d, false);
  assert_eq!(word(&mut app), None);
}
