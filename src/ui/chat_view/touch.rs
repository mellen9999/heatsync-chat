// re-laying out the lines a late arrival names: a sender's inventory, a paint, a chatter's name, a lookup
use super::*;

impl ChatView {
  // a twitch sender's heatsync inventory arrived or changed: re-resolve only their lines
  pub fn touch_sender(&mut self, uid: &str) {
    for r in self.rows.iter_mut().filter(|r| r.msg.platform == Platform::Twitch && &*r.msg.user_id == uid) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // a twitch login's id is known now: their lines that came without one (heatsync's archived
  // history) take it, so they ask for and wear the paint
  pub fn adopt_id(&mut self, login: &str, uid: &str) {
    let bare = |r: &Row| r.msg.platform == Platform::Twitch && r.msg.user_id.is_empty() && &*r.msg.login == login;
    for r in self.rows.iter_mut().filter(|r| bare(r)) {
      r.msg.user_id = uid.into();
      Self::touch(r);
      self.stale = true;
    }
  }

  // their paint or badge arrived or changed: re-lay out only the lines that name them
  pub fn touch_paint(&mut self, id: &PaintId) {
    let wears = |r: &Row| {
      PaintId::of_message(&r.msg).as_ref() == Some(id)
        || r.laid.as_ref().is_some_and(|l| l.mentions.iter().any(|n| n.paint.as_ref() == Some(id)))
    };
    for r in self.rows.iter_mut().filter(|r| wears(r)) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // something drawn before this chatter's name arrived (their picture, their heat badge): re-lay out their lines
  pub fn touch_chatter(&mut self, p: Platform, login: &str) {
    for r in self.rows.iter_mut().filter(|r| r.msg.platform == p && *r.msg.login == *login) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // a shared-chat room's channel name arrived: its lines' chips are laid out again
  pub fn touch_shared(&mut self, id: &str) {
    for r in self.rows.iter_mut().filter(|r| r.msg.x.as_ref().is_some_and(|x| *x.shared == *id)) {
      Self::touch(r);
      self.stale = true;
    }
  }

  // a lookup learned someone's color or id: lines on screen that name them are laid out again
  pub fn touch_person(&mut self, p: Platform, login: &str) {
    for r in self
      .rows
      .iter_mut()
      .filter(|r| r.msg.platform == p && r.laid.as_ref().is_some_and(|l| l.mentions.iter().any(|n| *n.login == *login)))
    {
      Self::touch(r);
      self.stale = true;
    }
  }

  // stream lines whose name color or streamer id the frame didn't give take what the app knows of them now:
  // `f` says (color, id on the line's platform) for a login. a frame's own color stays; an id seats once.
  // stream lines are rare; this runs on a lookup or a color frame, never per frame
  pub fn restyle_late(&mut self, mut f: impl FnMut(Platform, &str) -> (u32, Option<Box<str>>)) {
    for r in self.rows.iter_mut() {
      let Some((late, late_id)) = r.msg.x.as_ref().map(|x| (x.late, x.late_id)).filter(|(a, b)| *a || *b) else {
        continue;
      };
      let (color, id) = f(r.msg.platform, &r.msg.login);
      let color = if late { color } else { r.msg.color };
      let id = if late_id { id.unwrap_or_else(|| r.msg.user_id.clone()) } else { r.msg.user_id.clone() };
      if r.msg.color != color || r.msg.user_id != id {
        r.msg.color = color;
        r.msg.user_id = id;
        Self::touch(r);
        self.stale = true;
      }
    }
  }
}
