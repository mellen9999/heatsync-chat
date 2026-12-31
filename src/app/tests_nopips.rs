// no yellow pip: a person's first line (this session, or twitch's first ever) wears no yellow of its own.
// the only yellow in a chat frame is what a line's own role, heat or event asks for. the old yellow edge on a
// session-first line is gone (flag bit 5 is free), and this keeps anything like it from coming back.
use super::*;
use crate::model::message::{Kind, Message, flag};
use crate::ui::theme;

fn said(nick: &str, color: u32, body: &str) -> Message {
  let mut m = Message::system(now_ms(), Platform::Twitch, body);
  m.kind = Kind::Chat;
  m.id = format!("id-{nick}").into();
  m.nick = nick.into();
  m.login = nick.to_lowercase().into();
  m.color = color;
  m
}

fn yellow_in_chat(app: &App) -> usize {
  let (c, r) = (&app.canvas, app.chat_area());
  (r.y..r.bottom())
    .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
    .filter(|&(x, y)| c.px[(y * c.w + x) as usize] == theme::yellow())
    .count()
}

fn frame(lines: Vec<Message>, first_glow: bool) -> App {
  let (net, _asked) = Net::tap();
  let mut app = App::new(net, vec!["x_q".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.res.look.first_row = first_glow;
  app.canvas.resize(900, 400);
  app.relayout_body();
  for m in lines {
    app.on_chat("x_q", Chat::Msg(m));
  }
  for t in &mut app.tabs {
    t.view.resize(900);
  }
  app.redraw();
  app
}

#[test]
fn a_person_seen_for_the_first_time_wears_no_yellow() {
  // green and white names: nothing of the line's own is yellow, so any yellow is a pip
  let mut real_first = said("newbie", 0x00ff00, "hi first time here");
  real_first.flags |= flag::FIRST;
  for (name, lines) in [
    ("a new person's first line", vec![said("newbie", 0x00ff00, "hello chat")]),
    ("their second line", vec![said("newbie", 0x00ff00, "hello chat"), said("newbie", 0x00ff00, "again")]),
    ("a name in the text colour", vec![said("newbie", 0xffffff, "hello chat")]),
    ("twitch's own first message", vec![real_first]),
    ("a returning person among others", vec![said("old", 0xff00ff, "yo"), said("newbie", 0x00ff00, "hello chat")]),
  ] {
    for first_glow in [true, false] {
      let app = frame(lines.clone(), first_glow);
      assert_eq!(yellow_in_chat(&app), 0, "{name} (first-message glow {first_glow}) draws a yellow pip");
    }
  }
}

#[test]
fn the_yellow_scan_sees_yellow() {
  // not blind: a yellow name is found, so the zero above means something
  let app = frame(vec![said("newbie", 0xffff00, "hello chat")], true);
  assert!(yellow_in_chat(&app) > 20, "a yellow name draws yellow");
}
