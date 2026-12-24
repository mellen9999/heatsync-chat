// when whispers go straight to twitch (whisperdirect.rs): only with a twitch sign-in on this machine and no
// heatsync login that carries whispers. one path at a time, so nothing is seen twice
use super::State;
use crate::net::social;
use crate::net::{NetEvent, whisperdirect};

impl State {
  // a heatsync token we have not heard about yet counts as carrying them: its socket may
  pub(super) fn direct_allowed(&self) -> bool {
    self.twitch_g.has() && (self.token.is_none() || self.account_whispers == Some(false))
  }

  // start or stop the reader to match. one that ended on its own (no permission) stays ended until a new sign-in
  pub(super) fn direct_sync(&mut self) {
    if !self.direct_allowed() {
      return self.direct_stop();
    }
    if self.direct.is_none() {
      let job =
        whisperdirect::read(self.sealed.clone(), self.direct_ends.clone(), self.twitch_g.clone(), self.out.clone());
      self.direct = Some(tokio::spawn(job));
    }
  }

  pub(super) fn direct_stop(&mut self) {
    if let Some(task) = self.direct.take() {
      task.abort();
      self.out.send(NetEvent::WhisperDirect(None));
    }
  }

  // a whisper to send with no heatsync login carrying them; anything else is handed back
  pub(super) fn direct_send(&self, c: social::Cmd) -> Option<social::Cmd> {
    match c {
      social::Cmd::WhisperSend { key, login, id, text } if self.direct_allowed() => {
        let (http, ends, keep, out) =
          (self.sealed.clone(), self.direct_ends.clone(), self.twitch_g.clone(), self.out.clone());
        tokio::spawn(async move {
          let res = whisperdirect::send(&http, &ends, &keep, &login, id, &text).await;
          out.send(NetEvent::WhisperSent { key, res });
        });
        None
      }
      other => Some(other),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::super::tests::rig;
  use crate::net::grant::Grant;
  use crate::net::social::Cmd;
  use crate::util::time::now_ms;

  fn whisper() -> Cmd {
    Cmd::WhisperSend { key: 1, login: "zed".into(), id: None, text: "hi".into() }
  }

  fn tok() -> Grant {
    Grant {
      access: "access-token-1".into(),
      refresh: "refresh-token-1".into(),
      expires: now_ms() + 3_600_000,
      login: "mellen".into(),
      user_id: "7".into(),
    }
  }

  // one path at a time: no sign-in here, a heatsync login carrying whispers, or one not heard from yet = the
  // heatsync way (or none), and no reader
  #[tokio::test]
  async fn whispers_go_straight_to_twitch_only_when_no_heatsync_login_carries_them() {
    let (mut st, _out, _irc) = rig();
    st.token = None;
    st.direct_sync();
    assert!(st.direct.is_none() && st.direct_send(whisper()).is_some(), "no twitch sign-in");
    st.twitch_g.put(tok()).await;
    st.direct_sync();
    assert!(st.direct.is_some() && st.direct_send(whisper()).is_none());
    for account in [None, Some(true)] {
      st.token = Some("a.b.c".into());
      st.account_whispers = account;
      st.direct_sync();
      assert!(st.direct.is_none() && st.direct_send(whisper()).is_some(), "{account:?}");
    }
    st.account_whispers = Some(false);
    st.direct_sync();
    assert!(st.direct.is_some(), "a heatsync login without the permission carries none");
    // a heatsync login appearing mid-run stops the reader at once
    st.login = Some(super::super::Waiting {
      provider: crate::net::auth::Provider::Twitch,
      pack: "base",
      link: false,
      task: tokio::spawn(std::future::pending()),
    });
    st.token = None;
    assert!(st.login_done(Ok("d.e.f".into())));
    assert!(st.direct.is_none());
  }
}
