// a mod tool with no heatsync account runs on this machine's twitch sign-in (net/devtools.rs). the first use
// of a tool asks twitch for its one permission, and what was asked for runs when it is given
use super::App;
use super::blocked::Asking;
use crate::i18n::f;
use crate::model::message::Platform;
use crate::model::modes::Set;
use crate::net::Cmd as NetCmd;
use crate::net::blocked::Op;
use crate::net::devtools::Tool;

// what was asked for, to run again once twitch says yes
pub(super) enum Again {
  Send(NetCmd),
  Modes(Box<str>, Set),
  Blocked(Asking, Op),
}

impl App {
  // neither a heatsync account nor a twitch sign-in of this machine's own
  pub(super) fn no_mod_login(&self) -> bool {
    self.me.is_none() && self.sendas.on(Platform::Twitch).is_none()
  }

  // a permission was missing. false = an account's to sort out (the caller relinks it)
  pub(super) fn ask_tool(&mut self, tool: Tool, words: &str, again: Again) -> bool {
    if self.me.is_some() {
      return false;
    }
    // given a moment ago and still refused: said once, never a browser window in a loop
    if self.tool_retried.take() == Some(tool) {
      self.say(f("mod.tool.off", &[("what", words)]));
      return true;
    }
    self.say(f("mod.tool.ask", &[("what", words)]));
    self.tool_pending = Some((tool, again));
    self.net.send(NetCmd::DeviceTool(tool));
    true
  }

  pub(super) fn on_device_tool(&mut self, tool: Tool, ok: bool) {
    if self.tool_pending.as_ref().is_none_or(|p| p.0 != tool) {
      return;
    }
    let Some((_, again)) = self.tool_pending.take() else { return };
    if !ok {
      self.say(f("mod.tool.off", &[("what", tool.words())]));
      self.wake();
      return;
    }
    self.tool_retried = Some(tool);
    match again {
      Again::Send(cmd) => self.net.send(cmd),
      Again::Modes(chan, set) => self.modes_set(chan, set),
      Again::Blocked(asking, op) => self.blocked_again(asking, op),
    }
  }
}
