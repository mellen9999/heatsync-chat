// the logged-in heatsync session: token on disk (0600), who we are, the twitch irc credential it
// brokers, and kick sends. one task, so login/logout/renewal never race each other
use crate::i18n::{f, t};
use std::time::Duration;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{Instant, sleep_until};

use super::auth::{self, Chat, Check, Provider};
use super::device::Keep;
use super::emote_ops::{self, EmoteCmd};
use super::grant;
use super::hs_ws;
use super::http::Refused;
use super::irc::{self, Creds};
use super::lanes::Lanes;
use super::standing::{Standing, Who};
use super::upload;
use super::{NetEvent, Out};
use crate::model::message::{Message, Platform};
use crate::store;
use crate::util::time::now_ms;

mod grants;

const TOKEN: &str = "token";
// /api/auth/check slides the session once <24h is left; checking this often keeps it alive forever
const RENEW: Duration = Duration::from_secs(6 * 3600);
// a burst of 401s (a feed load, a few clicks) asks for one check, not one each
const PROBE_GAP: Duration = Duration::from_secs(60);

// when a step that failed is tried again: ~16s, ~32s, then about a minute, never a hot loop
// (`fails` counts the failures in a row, ≥1)
fn retry_in(fails: u32) -> Duration {
  super::backoff(fails.saturating_add(3))
}

// how long to wait after a step: the slow renewal when it worked, `retry_in` when it didn't
fn next_in(ok: bool, fails: u32) -> Duration {
  if ok { RENEW } else { retry_in(fails) }
}

// what a youtube posting link did, once the account says: google lets the link through with its posting box
// unticked and nothing is granted. an older server that does not say gets the plain "linked"
fn posting_said(can_post: Option<bool>) -> String {
  match can_post {
    Some(true) => t("net1.session.yt_post_allowed").into(),
    Some(false) => t("net1.session.yt_post_unticked").into(),
    None => f("net1.session.linked", &[("name", auth::Provider::Youtube.name())]),
  }
}

pub enum Cmd {
  // twitch again, this time also allowed to read your follows, for the went-live rows (nothing imported)
  DeviceFollowRows,
  // which platform to sign in with, and the twitch permission pack to ask for ("base", or
  // "whispers" to add twitch whispers; the other platforms ignore it)
  Login(Provider, &'static str),
  // attach another platform to the signed-in account; `pack` is "base", or "post" to also allow
  // sending youtube chat (the youtube opt-in)
  Link(Provider, &'static str),
  // give up a sign-in that's waiting on the browser
  CancelLogin,
  // sign in with a platform only to send there: no heatsync account (see device.rs)
  // (`true`: the follows import runs when it lands). it asks for everything, once (auth::device_url)
  DeviceLogin(Provider, bool),
  // end that sign-in
  DeviceLogout(Platform),
  // twitch irc turned this chat token down: get a fresh one
  ChatRefused(String),
  Logout,
  // heatsync says the account changed (a link or unlink): check it now, not at the next renewal
  Recheck,
  // the heatsync socket was closed for a bad token: check the login now, and sign the socket in
  // again if the token stands
  HsRejected,
  // a heatsync call came back 401 while we think we're signed in: check the login once (at most one a minute)
  Unauthorized,
  Emote(EmoteCmd),
  Inventory(super::inventory::Op),
  Bring(Vec<crate::emotes::list::Entry>),
  Upload(std::path::PathBuf),
  Picture(Vec<u8>),
  Pick,
  Kick { chan: Box<str>, text: String, reply: Option<Box<str>>, send: Option<Box<str>> },
  Youtube { chan: Box<str>, text: String, send: Option<Box<str>> },
  Filed { chan: Box<str>, id: Box<str>, send: Box<str> },
  Social(super::social::Cmd),
  Mod(super::modact::Req),
  Pin(super::pinact::Op),
  Nuke(Vec<super::modact::Req>, String),
  Clip(Box<str>, Box<str>),
  Held(super::held::Cmd),
  Following(Vec<Box<str>>, Vec<(Platform, Box<str>)>),
  Import,
  Blocked(Box<str>, super::blocked::Op),
  Modes(Box<str>, crate::model::modes::Set),
  ModLogWatch(Box<str>),
  StreamInfo(Box<str>),
  Pred(Box<str>),
  Suite(Box<str>, crate::model::modsuite::Cmd),
  Chan(Box<str>, crate::model::chantools::Cmd),
  Tools(Box<str>, super::modtools::Op),
  TagCard(Box<str>),
  Mute(super::mutes::Op),
  // your mute and block lists, read again
  Lists,
}

struct State {
  http: reqwest::Client,
  // the client for calls that carry a refresh token, a sign-in code or a verifier: follows no redirect
  sealed: reqwest::Client,
  // where signing out asks the platforms to end a sign-in
  ends: grant::Ends,
  irc: UnboundedSender<irc::Cmd>,
  // the heatsync socket signs in with the same token (whispers are pushed to signed-in sockets)
  hs: UnboundedSender<hs_ws::Cmd>,
  hs_as: Option<String>,
  out: Out,
  token: Option<String>,
  // what irc is logged in as, so a renewal that changes nothing doesn't reconnect chat
  irc_as: Option<(String, String)>,
  // a sign-in waiting on the browser, off the loop so renewals and sends carry on meanwhile
  login: Option<Waiting>,
  // the session is fine but its twitch chat login isn't in yet: only that step is retried
  chat_due: bool,
  // steps failed in a row (0 = all well): sets how long to wait before the next try
  fails: u32,
  // when heatsync last vouched for the session; the slow renewal also runs if retries drag on
  checked: Instant,
  // the chat token irc just refused: a refresh that hands back the same one is not given to irc again
  refused: Option<String>,
  refusals: u32,
  // the next step is the whole account check, even while only the chat login is being retried
  recheck: bool,
  // a youtube posting link just finished: the next check says whether google's box was ticked
  post_asked: bool,
  // when a 401 last made us check the login (see PROBE_GAP)
  probed: Option<Instant>,
  // kick + youtube sends: in order per channel, off the loop (a slow heatsync takes up to 12s)
  lanes: Lanes,
  // what sends ask before they go (see standing.rs)
  standing: Standing,
  // the sign-ins made only to send (no heatsync account), and the one waiting on the browser
  twitch_g: Keep,
  kick_g: Keep,
  dev: Option<DevWaiting>,
  // when the twitch sign-in is next checked (None = there is none to check)
  grant_next: Option<Instant>,
  grant_fails: u32,
  // irc is logged in with the twitch sign-in, and the token twitch last turned down (with when, so a token that
  // is refused again at once is dropped, not renewed in a loop)
  irc_grant: bool,
  // the heatsync login says twitch is not linked to it: a send-only twitch sign-in may carry chat
  twitch_unlinked: bool,
  grant_refused: Option<String>,
  grant_refused_at: Option<Instant>,
  // a twitch sign-in just landed: the went-live rows read its follows permission again at once
  rows_wake: std::sync::Arc<tokio::sync::Notify>,
  // the same for the device's whispers (devwhispers.rs)
  whisper_wake: std::sync::Arc<tokio::sync::Notify>,
}

// a send-only sign-in waiting on the browser
struct DevWaiting {
  provider: Provider,
  // the person pressed "import my follows": the import runs the moment the login lands
  follows: bool,
  // the follows permission was asked only for the went-live rows: nothing is imported
  rows: bool,
  task: tokio::task::JoinHandle<Result<grant::Grant, String>>,
}

// the browser's answer for it (pends forever while none is waiting)
async fn dev_result(w: &mut Option<DevWaiting>) -> Result<grant::Grant, String> {
  match w {
    Some(w) => (&mut w.task).await.unwrap_or_else(|e| {
      eprintln!("sign-in task: {e}");
      Err(t("net1.session.login_stopped").into())
    }),
    None => std::future::pending().await,
  }
}

// emote ops run in the order asked, off the loop
enum EmoteJob {
  Op(String, EmoteCmd),
}

async fn emote_worker(http: reqwest::Client, mut rx: UnboundedReceiver<EmoteJob>, out: Out) {
  while let Some(job) = rx.recv().await {
    match job {
      EmoteJob::Op(token, c) => emote_ops::run(&http, &token, c, &out).await,
    }
  }
}

// one sign-in in the browser: which, and the task holding the loopback port
struct Waiting {
  provider: Provider,
  pack: &'static str,
  link: bool,
  task: tokio::task::JoinHandle<Result<String, String>>,
}

// a plain sign-in while a login is already held is a link, never a second account: the browser flow
// would otherwise sign in as the platform's own account and the new token would replace this one (the
// other platform signed out). the app only knows it is signed in once the account check answers, so
// a chooser opened before that (boot, or just after the first sign-in) still sends `Login`.
// a wider twitch permission (`automod`) is a re-login as the same account and stays one
fn link_as(token: Option<&str>, pack: &str) -> Option<String> {
  token.filter(|_| pack == "base").map(str::to_owned)
}

// the browser sign-in's answer (pends forever while none is waiting)
async fn login_result(w: &mut Option<Waiting>) -> Result<String, String> {
  match w {
    Some(w) => (&mut w.task).await.unwrap_or_else(|e| {
      eprintln!("login task: {e}");
      Err(t("net1.session.login_stopped").into())
    }),
    None => std::future::pending().await,
  }
}

pub async fn run(
  http: reqwest::Client,
  sealed: reqwest::Client,
  mut rx: UnboundedReceiver<Cmd>,
  irc: UnboundedSender<irc::Cmd>,
  hs: UnboundedSender<hs_ws::Cmd>,
  standing: Standing,
  out: Out,
) {
  let token = store::read(TOKEN).map(|s| s.trim().to_owned()).filter(|t| auth::valid_token(t));
  let mut st = State {
    http,
    irc,
    hs,
    hs_as: None,
    out: out.clone(),
    token,
    irc_as: None,
    login: None,
    chat_due: false,
    fails: 0,
    checked: Instant::now(),
    refused: None,
    refusals: 0,
    recheck: false,
    probed: None,
    post_asked: false,
    lanes: Lanes::default(),
    twitch_g: Keep::load(Platform::Twitch, sealed.clone(), out.clone(), standing.clone()),
    kick_g: Keep::load(Platform::Kick, sealed.clone(), out.clone(), standing.clone()),
    dev: None,
    grant_next: None,
    grant_fails: 0,
    irc_grant: false,
    twitch_unlinked: false,
    grant_refused: None,
    grant_refused_at: None,
    rows_wake: Default::default(),
    whisper_wake: Default::default(),
    sealed,
    ends: grant::Ends::default(),
    standing,
  };
  st.standing.set(if st.token.is_some() { Who::Checking } else { Who::Out });
  let (emotes, emotes_rx) = tokio::sync::mpsc::unbounded_channel();
  super::watch("emotes", emote_worker(st.http.clone(), emotes_rx, st.out.clone()), st.out.clone());
  // mute changes leave through one task, so they reach heatsync in the order they were made
  let (mutes, mutes_rx) = tokio::sync::mpsc::unbounded_channel();
  super::watch("mute sync", super::mutes::run(st.http.clone(), mutes_rx, st.out.clone()), st.out.clone());
  super::watch("follow rows", st.follow_rows(), st.out.clone());
  super::watch("device whispers", st.device_whispers(), st.out.clone());
  let mut next = Instant::now();
  // irc waits for one identity answer before its first connect: no stored login is an answer now, a stored
  // one answers when its first step ends, whatever the outcome (see `settle`)
  let mut booted = st.token.is_none();
  // a sign-in made to send is checked first (twitch asks that of every app that holds a token): the answer is the
  // login irc waits for
  if booted && st.twitch_g.has() {
    st.grant_next = Some(Instant::now());
  } else if booted {
    let _ = st.irc.send(irc::Cmd::Login(None));
  }
  loop {
    tokio::select! {
      c = rx.recv() => match c {
        None => return,
        Some(Cmd::Login(provider, pack)) => st.start_login(provider, pack, link_as(st.token.as_deref(), pack)),
        Some(Cmd::Link(provider, pack)) => match st.token.clone() {
          None => st.out.status(t("net1.log_in_first")),
          Some(cur) => st.start_login(provider, pack, Some(cur)),
        },
        Some(Cmd::CancelLogin) => st.cancel_login(t("net1.session.login_cancelled")),
        Some(Cmd::DeviceLogin(provider, follows)) => st.start_device(provider, follows),
        Some(Cmd::DeviceFollowRows) => st.start_follow_rows(),
        Some(Cmd::DeviceLogout(p)) => st.device_out(p),
        Some(Cmd::ChatRefused(bad)) if st.grant_refused_by_twitch(&bad) => {}
        Some(Cmd::ChatRefused(bad)) => {
          if st.chat_refused(&bad) {
            next = Instant::now() + if st.refusals <= 1 { Duration::ZERO } else { retry_in(st.refusals) };
          }
        }
        Some(Cmd::Logout) => {
          st.cancel_login("");
          // you are out here at once; the server's side is told off to the side, and a failure is said
          if let Some(t) = st.token.take() {
            let (http, out) = (st.http.clone(), st.out.clone());
            tokio::spawn(async move {
              if let Err(why) = auth::logout(&http, &t).await {
                out.status(why);
              }
            });
          }
          st.forget(t("net1.session.logged_out"));
        }
        Some(Cmd::Emote(c)) if st.emote_upload(&c) => {}
        Some(Cmd::Emote(c)) => match &st.token {
          Some(t) => {
            let _ = emotes.send(EmoteJob::Op(t.clone(), c));
          }
          None => st.out.status(t("net1.log_in_first")),
        },
        Some(Cmd::Inventory(op)) => {
          tokio::spawn(super::inventory::run(st.http.clone(), st.token.clone(), op, st.out.clone()));
        }
        Some(Cmd::Bring(list)) => {
          tokio::spawn(super::bring::run(st.http.clone(), st.token.clone(), list, st.out.clone()));
        }
        Some(Cmd::Recheck) => {
          st.recheck = true;
          next = Instant::now();
        }
        Some(Cmd::HsRejected) => {
          st.hs_rejected();
          next = Instant::now();
        }
        Some(Cmd::Unauthorized) => {
          if st.probe_due() {
            next = Instant::now();
          }
        }
        Some(Cmd::Upload(p)) => st.upload(p),
        Some(Cmd::Picture(b)) => st.picture(b),
        Some(Cmd::Pick) => st.pick(),
        Some(Cmd::Kick { chan, text, reply, send }) => st.kick(chan, text, reply, send),
        Some(Cmd::Youtube { chan, text, send }) => st.youtube(chan, text, send),
        Some(Cmd::Filed { chan, id, send }) => st.filed(chan, id, send),
        Some(Cmd::Mute(op)) => {
          let _ = mutes.send((st.token.clone(), op));
        }
        Some(Cmd::Lists) => {
          if let Some(t) = st.token.clone() {
            tokio::spawn(super::mutes::load(st.http.clone(), t, st.out.clone()));
          }
        }
        // no heatsync login: a platform sign-in made to send does it, straight to the platform (devmod.rs)
        Some(Cmd::Mod(r)) if st.token.is_none() && st.keep_of(r.platform).is_some_and(|k| k.has()) => {
          let (tw, kk) = (st.twitch_g.clone(), st.kick_g.clone());
          tokio::spawn(super::devmod::run(st.sealed.clone(), tw, kk, r, st.out.clone()));
        }
        Some(Cmd::Mod(r)) => {
          tokio::spawn(super::modact::run(st.http.clone(), st.token.clone(), r, st.out.clone()));
        }
        Some(Cmd::Clip(login, chan)) => {
          tokio::spawn(super::twclip::run(st.http.clone(), st.token.clone(), login, chan, st.out.clone()));
        }
        Some(Cmd::Nuke(reqs, term)) if st.token.is_none() && (st.twitch_g.has() || st.kick_g.has()) => {
          let (tw, kk) = (st.twitch_g.clone(), st.kick_g.clone());
          tokio::spawn(super::devmod::nuke(st.sealed.clone(), tw, kk, reqs, term, st.out.clone()));
        }
        Some(Cmd::Nuke(reqs, term)) => {
          tokio::spawn(super::modact::nuke(st.http.clone(), st.token.clone(), reqs, term, st.out.clone()));
        }
        Some(Cmd::Pin(op)) => {
          tokio::spawn(super::pinact::run(st.http.clone(), st.token.clone(), op, st.out.clone()));
        }
        Some(Cmd::Held(c)) => {
          tokio::spawn(super::held::run(st.http.clone(), st.token.clone(), c, st.out.clone()));
        }
        Some(Cmd::TagCard(tag)) => {
          tokio::spawn(super::tag_card(st.http.clone(), st.token.clone(), tag, st.out.clone()));
        }
        Some(Cmd::Following(authors, watch)) => {
          tokio::spawn(super::following::run(st.http.clone(), st.token.clone(), authors, watch, st.out.clone()));
        }
        Some(Cmd::Import) => {
          tokio::spawn(super::import::run(st.http.clone(), st.token.clone(), st.twitch_g.clone(), st.out.clone()));
        }
        Some(Cmd::Blocked(room, op)) => {
          tokio::spawn(super::blocked::run(st.http.clone(), st.via(), room, op, st.out.clone()));
        }
        Some(Cmd::Modes(chan, set)) => {
          tokio::spawn(super::modes::run(st.http.clone(), st.via(), chan, set, st.out.clone()));
        }
        Some(Cmd::ModLogWatch(room)) => {
          tokio::spawn(super::modlogwatch::run(st.http.clone(), st.token.clone(), room));
        }
        Some(Cmd::StreamInfo(chan)) => {
          tokio::spawn(super::modes::info(st.http.clone(), chan, st.out.clone()));
        }
        Some(Cmd::Pred(chan)) => {
          tokio::spawn(super::pred::fetch(st.http.clone(), chan, st.out.clone()));
        }
        Some(Cmd::Suite(chan, c)) => {
          tokio::spawn(super::modsuite::run(st.http.clone(), st.via(), chan, c, st.out.clone()));
        }
        Some(Cmd::Chan(chan, c)) => {
          tokio::spawn(super::chantools::run(st.http.clone(), st.via(), chan, c, st.out.clone()));
        }
        Some(Cmd::Tools(chan, op)) => {
          tokio::spawn(super::modtools::run(st.http.clone(), st.token.clone(), chan, op, st.out.clone()));
        }
        // a whisper with no heatsync login goes from this machine to twitch (whispersend.rs); anything else is heatsync's
        Some(Cmd::Social(super::social::Cmd::WhisperSend { key, login, id, text })) if st.token.is_none() => {
          if st.twitch_g.has() {
            tokio::spawn(super::whispersend::run(st.sealed.clone(), st.twitch_g.clone(), key, login, id, text, st.out.clone()));
          } else {
            let c = super::social::Cmd::WhisperSend { key, login, id, text };
            tokio::spawn(super::social::run(st.http.clone(), None, c, st.out.clone()));
          }
        }
        Some(Cmd::Social(c)) => {
          tokio::spawn(super::social::run(st.http.clone(), st.token.clone(), c, st.out.clone()));
        }
      },
      res = login_result(&mut st.login), if st.login.is_some() => {
        if st.login_done(res) {
          next = Instant::now();
        }
      }
      res = dev_result(&mut st.dev), if st.dev.is_some() => st.device_done(res).await,
      _ = sleep_until(st.grant_next.unwrap_or_else(Instant::now)), if st.grant_next.is_some() => {
        st.grant_next = None;
        st.grant_tick().await;
      }
      _ = sleep_until(next), if st.token.is_some() => {
        next = Instant::now() + st.tick().await;
        if !std::mem::replace(&mut booted, true) {
          st.settle();
        }
      }
    }
  }
}

impl State {
  // uploads run on their own task: a 45MB video must not stall renewals or kick sends
  fn upload(&self, path: std::path::PathBuf) {
    match &self.token {
      Some(t) => {
        tokio::spawn(upload::run(self.http.clone(), t.clone(), path, self.out.clone()));
      }
      None => {
        self.out.send(NetEvent::Upload(upload::Upload::Failed(t("net1.log_in_upload").into())));
      }
    }
  }

  // the picker's emote upload: the file dialog, the upload, the add. each runs on its own task (a 10MB gif must not
  // hold up the emote queue). false = not one of those
  fn emote_upload(&self, c: &super::emote_ops::EmoteCmd) -> bool {
    use super::emote_ops::EmoteCmd as E;
    use super::upload::{Upload, emote};
    if !matches!(c, E::PickFile | E::Upload { .. } | E::AddKept { .. }) {
      return false;
    }
    let (http, out) = (self.http.clone(), self.out.clone());
    let Some(token) = self.token.clone() else {
      let why = t("net1.log_in_upload").to_string();
      out.send(NetEvent::Upload(Upload::EmoteFailed(emote::Failed { why, kept: None })));
      return true;
    };
    match c {
      E::PickFile => {
        tokio::spawn(async move {
          let r = tokio::task::spawn_blocking(upload::choose).await.unwrap_or(Upload::Cancelled);
          out.send(NetEvent::Upload(match r {
            Upload::Url(p) => Upload::EmotePicked(p.into()),
            other => other,
          }));
        });
      }
      E::Upload { path, name } => {
        tokio::spawn(emote::run(http, token, path.clone(), name.clone(), out));
      }
      E::AddKept { kept, name } => {
        tokio::spawn(emote::run_add(http, token, kept.clone(), name.clone(), out));
      }
      _ => {}
    }
    true
  }

  fn picture(&self, bytes: Vec<u8>) {
    match &self.token {
      Some(t) => {
        tokio::spawn(upload::run_picture(self.http.clone(), t.clone(), bytes, self.out.clone()));
      }
      None => {
        self.out.send(NetEvent::Upload(upload::Upload::Failed(t("net1.log_in_upload").into())));
      }
    }
  }

  // the dialog blocks, so it gets a blocking thread; its pick is then uploaded like a drop
  fn pick(&self) {
    let (http, token, out) = (self.http.clone(), self.token.clone(), self.out.clone());
    tokio::spawn(async move {
      let r = tokio::task::spawn_blocking(upload::choose).await.unwrap_or(upload::Upload::Cancelled);
      match (r, token) {
        (upload::Upload::Url(p), Some(t)) => {
          out.status(crate::i18n::t("net1.session.uploading"));
          upload::run(http, t, p.into(), out).await
        }
        (upload::Upload::Url(_), None) => {
          out.send(NetEvent::Upload(upload::Upload::Failed(t("net1.log_in_upload").into())));
        }
        (other, _) => {
          out.send(NetEvent::Upload(other));
        }
      }
    });
  }

  // the boot answer for irc when the first step ended without sending one (offline, unlinked, expired)
  fn settle(&mut self) {
    if self.irc_as.is_none() {
      let _ = self.irc.send(irc::Cmd::Login(None));
    }
  }

  fn forget(&mut self, why: &str) {
    self.token = None;
    self.chat_due = false;
    self.fails = 0;
    self.refused = None;
    self.refusals = 0;
    store::remove(TOKEN);
    self.standing.set(Who::Out);
    if self.irc_as.take().is_some() {
      let _ = self.irc.send(irc::Cmd::Login(None));
    }
    self.irc_grant = false;
    self.twitch_unlinked = false;
    self.back_to_grant();
    if self.hs_as.take().is_some() {
      let _ = self.hs.send(hs_ws::Cmd::Auth(None));
    }
    self.out.send(NetEvent::Me(None));
    self.out.status(why);
  }

  // open the browser and wait for it off to the side. one at a time: a sign-in still waiting is
  // dropped first, which closes its loopback port
  fn start_login(&mut self, provider: Provider, pack: &'static str, link_as: Option<String>) {
    self.cancel_login("");
    let link = link_as.is_some();
    let name = provider.name();
    self.out.status(if link {
      f("net1.session.finish_linking", &[("name", name)])
    } else {
      f("net1.session.finish_login", &[("name", name)])
    });
    eprintln!("login: opening the browser");
    let http = self.sealed.clone();
    let task = tokio::spawn(async move { auth::login(&http, provider, pack, link_as.as_deref()).await });
    self.login = Some(Waiting { provider, pack, link, task });
    self.out.send(NetEvent::LoginWait(true));
  }

  // stop a sign-in that's waiting (`say` is what the user hears; "" = nothing)
  fn cancel_login(&mut self, say: &str) {
    let dev = self.dev.take();
    let w = self.login.take();
    if let Some(d) = &dev {
      d.task.abort();
    }
    if let Some(w) = &w {
      w.task.abort();
    }
    if dev.is_none() && w.is_none() {
      return;
    }
    self.out.send(NetEvent::LoginWait(false));
    if let Some(platform) = dev.as_ref().and_then(|d| d.provider.platform()) {
      self.out.send(NetEvent::DeviceAsk { platform, ok: false });
    }
    if dev.as_ref().is_some_and(|d| d.follows) {
      self.out.send(NetEvent::Import(Err(super::import::Fail::Scope)));
    }
    if !say.is_empty() {
      self.out.status(say);
    }
  }

  // the login to disk; a save that fails is said (the store keeps its own once-only note too)
  fn save(&self, token: &str) {
    if let Err(e) = store::write_secret(TOKEN, token) {
      eprintln!("saving the login: {e}");
      self.out.status(crate::i18n::t("net1.session.not_saved"));
    }
  }

  // the browser came back (or gave up). true = check the new session now
  fn login_done(&mut self, res: Result<String, String>) -> bool {
    let Some(w) = self.login.take() else { return false };
    self.out.send(NetEvent::LoginWait(false));
    match res {
      Ok(t) => {
        // a link keeps the same account, refreshed: the re-check picks up the new link (twitch chat
        // logs in by itself)
        // on disk before anything else is asked of heatsync: a login it issued is the newest truth, and a slow or
        // failed check (or a window closed meanwhile) must not lose it
        self.save(&t);
        self.token = Some(t);
        self.fresh();
        // twitch chat is not in (a first login, or a refused one): sends wait as "checking", they are not refused
        if self.irc_as.is_none() {
          self.standing.set(Who::Checking);
        }
        if w.link {
          // a youtube posting link says nothing yet: google's box may have been left unticked, and only the
          // account check after this knows (see `posting_said`)
          self.post_asked = w.pack == "post";
          if !self.post_asked {
            self.out.status(f("net1.session.linked", &[("name", w.provider.name())]));
          }
        }
        true
      }
      Err(e) => {
        eprintln!("login failed: {e}");
        self.out.status(if w.link {
          f("net1.session.link_failed", &[("name", w.provider.name()), ("why", &e)])
        } else {
          f("net1.session.login_failed", &[("why", &e)])
        });
        false
      }
    }
  }

  // the socket threw our token out: it is signed out there, so the next check sends it again if it
  // still passes (a dead token ends the login there instead)
  fn hs_rejected(&mut self) {
    self.hs_as = None;
    self.recheck = true;
  }

  // a 401 while signed in: true = check the login now (not within PROBE_GAP of the last such check)
  fn probe_due(&mut self) -> bool {
    if self.token.is_none()
      || self.probed.is_some_and(|at| crate::util::clock::now().saturating_duration_since(at.into_std()) < PROBE_GAP)
    {
      return false;
    }
    self.probed = Some(Instant::now());
    self.recheck = true;
    true
  }

  // a new session: nothing carried over from an earlier one's troubles
  fn fresh(&mut self) {
    self.chat_due = false;
    self.fails = 0;
    self.refused = None;
    self.refusals = 0;
  }

  // irc turned the chat token down. true = it was the one we handed over, so ask for another
  fn chat_refused(&mut self, bad: &str) -> bool {
    if self.irc_as.as_ref().is_none_or(|(t, _)| t != bad) {
      return false;
    }
    // irc reads anonymously now; the next token gets it signed in again
    self.irc_as = None;
    self.standing.set(Who::Checking);
    self.refused = Some(bad.to_owned());
    self.refusals += 1;
    self.chat_due = true;
    true
  }

  // the next step only retries the twitch chat login (the session itself was vouched for lately, and
  // heatsync didn't say the account changed)
  fn chat_only(&mut self) -> bool {
    !std::mem::take(&mut self.recheck) && self.chat_due && self.checked.elapsed() < RENEW
  }

  // one scheduled step; how long until the next. a failed step comes back soon, a good one in hours
  async fn tick(&mut self) -> Duration {
    // retries only redo the twitch step, but the session itself is still vouched for on schedule
    let res = if self.chat_only() { self.link_chat().await } else { self.check().await };
    match res {
      Ok(()) => {
        self.fails = 0;
        next_in(true, 0)
      }
      Err(why) => {
        self.fails = self.fails.saturating_add(1);
        let wait = next_in(false, self.fails);
        // the first tries just say it's coming back; a stubborn one says what else to try. a long
        // outage is a few lines, not one a minute
        let why = if self.fails >= 3
          && (why == t("net1.session.chat_login_refused") || why == t("net1.session.chat_login_failed"))
        {
          f("net1.session.chat_login_hint", &[("why", &why)])
        } else {
          why
        };
        super::retrying(&self.out, &why, self.fails, wait);
        wait
      }
    }
  }

  // Err = what went wrong in plain words; the caller retries
  async fn check(&mut self) -> Result<(), String> {
    let Some(t) = self.token.clone() else { return Ok(()) };
    let (me, who) = match auth::check(&self.http, &t).await {
      Ok(Check::Ok(me, renewed, can_post, id)) => {
        if std::mem::take(&mut self.post_asked) {
          self.out.status(posting_said(can_post));
        }
        let t = renewed.unwrap_or(t);
        self.save(&t);
        self.token = Some(t);
        self.checked = Instant::now();
        // a renewal is a clean slate for twitch's refusals too
        self.refusals = 0;
        (me, id)
      }
      Ok(Check::Expired) => {
        self.post_asked = false;
        self.forget(crate::i18n::t("net1.logged_out_again"));
        return Ok(());
      }
      Err(e) => return Err(super::http::offline("heatsync", &e)),
    };
    if self.hs_as != self.token {
      self.hs_as = self.token.clone();
      let _ = self.hs.send(hs_ws::Cmd::Auth(self.token.clone()));
    }
    // the account id first: what this device keeps per account (the age word) is keyed by it
    if let Some(id) = who {
      self.out.send(NetEvent::HsUser(id));
    }
    self.out.send(NetEvent::Me(Some(me)));
    if let Some(t) = &self.token {
      tokio::spawn(emote_ops::load_blocked(self.http.clone(), t.clone(), self.out.clone()));
      tokio::spawn(emote_ops::load_favorites(self.http.clone(), t.clone(), self.out.clone()));
      tokio::spawn(super::mutes::load(self.http.clone(), t.clone(), self.out.clone()));
    }
    self.link_chat().await
  }

  // one heatsync login covers every linked platform: ask for the twitch chat token whichever
  // provider signed in, and let heatsync say whether twitch is linked
  async fn link_chat(&mut self) -> Result<(), String> {
    let Some(t) = self.token.as_deref() else { return Ok(()) };
    let got = auth::chat_token(&self.http, t).await;
    self.chat_answer(chat_step(got, self.refused.as_deref()))
  }

  fn chat_answer(&mut self, step: Step) -> Result<(), String> {
    match step {
      Step::Login(token, nick) => {
        self.irc_grant = false;
        self.twitch_unlinked = false;
        let now = Some((token.clone(), nick.clone()));
        if self.irc_as != now {
          self.irc_as = now;
          let _ = self.irc.send(irc::Cmd::Login(Some(Creds { token, nick })));
        }
        self.refused = None;
        self.chat_due = false;
        self.standing.set(Who::In);
        Ok(())
      }
      Step::Unlinked => {
        // no twitch linked: drop a twitch login left from before (a sign-in made to send, if there is one, takes over)
        if self.irc_as.take().is_some() {
          let _ = self.irc.send(irc::Cmd::Login(None));
        }
        self.irc_grant = false;
        self.twitch_unlinked = true;
        self.back_to_grant();
        self.chat_due = false;
        self.standing.set(Who::In);
        Ok(())
      }
      Step::Expired => {
        self.forget(crate::i18n::t("net1.logged_out_again"));
        Ok(())
      }
      Step::Retry(why) => {
        self.chat_due = true;
        Err(why)
      }
    }
  }

  // each channel's sends go out one after another on their own lane, so a slow one holds up neither the
  // login loop nor another channel
  fn youtube(&mut self, chan: Box<str>, text: String, send: Option<Box<str>>) {
    let job = youtube_job(self.http.clone(), self.token.clone(), chan.clone(), text, send, self.out.clone());
    self.lanes.run(&format!("youtube/{chan}"), job);
  }

  // a twitch line of ours seen with its real id: heatsync is told which send it was, so every device folds it
  fn filed(&mut self, chan: Box<str>, id: Box<str>, send: Box<str>) {
    if let Some(token) = self.token.clone() {
      tokio::spawn(super::origin::file(self.http.clone(), token, chan, id, send));
    }
  }

  fn kick(&mut self, chan: Box<str>, text: String, reply: Option<Box<str>>, send: Option<Box<str>>) {
    // no heatsync login but a sign-in made to send: the line goes straight to kick
    if self.token.is_none() && self.kick_g.has() {
      let job =
        kick_direct_job(self.http.clone(), self.kick_g.clone(), chan.clone(), text, reply, send, self.out.clone());
      return self.lanes.run(&format!("kick/{chan}"), job);
    }
    let job = kick_job(self.http.clone(), self.token.clone(), chan.clone(), text, reply, send, self.out.clone());
    self.lanes.run(&format!("kick/{chan}"), job);
  }
}

// a heatsync send leg is over: the app learns whether its POST may be in chat (never posted again) or never went out
fn leg_done(out: &Out, send: Option<&str>, platform: Platform, chan: &str, refused: Option<&Refused>) {
  if let Some(id) = send {
    let landed = refused.is_none_or(|r| !r.unsent);
    out.send(NetEvent::Leg { send: id.into(), platform, chan: chan.into(), landed });
  }
}

// like kick: success shows up through the relay, a refusal is a system line in the tab
async fn youtube_job(
  http: reqwest::Client,
  token: Option<String>,
  chan: Box<str>,
  text: String,
  send: Option<Box<str>>,
  out: Out,
) {
  let refused = match &token {
    None => Some(Refused { why: t("net1.log_in_send").to_owned(), unsent: true, link: false }),
    Some(t) => super::youtube::send(&http, t, &chan, &text, send.as_deref()).await.err(),
  };
  leg_done(&out, send.as_deref(), Platform::Youtube, &chan, refused.as_ref());
  youtube_told(&out, send, chan, &text, refused);
}

// what a youtube send that did not land tells the app. a red row in the tab every time, with the typed words and the
// short reason, even when another feed carried the line. a login that is not there is also a known state: the app
// leaves the feed out of merged sends after that (NeedsLink), but the row is never withheld
fn youtube_told(out: &Out, send: Option<Box<str>>, chan: Box<str>, text: &str, refused: Option<Refused>) {
  let Some(Refused { why, unsent, link }) = refused else { return };
  if let Some(id) = send.filter(|_| unsent) {
    out.send(NetEvent::Unsent(id));
  }
  let line = f("net1.session.not_sent_youtube", &[("why", &why)]);
  let m = Message::refused(now_ms(), Platform::Youtube, &line, text);
  out.send(NetEvent::Relay { platform: Platform::Youtube, key: chan.clone(), msgs: vec![m], history: false });
  if link {
    out.send(NetEvent::NeedsLink(Platform::Youtube, chan, why));
  }
}

async fn kick_job(
  http: reqwest::Client,
  token: Option<String>,
  chan: Box<str>,
  text: String,
  reply: Option<Box<str>>,
  send: Option<Box<str>>,
  out: Out,
) {
  let refused = match &token {
    None => Some(Refused { why: t("net1.log_in_send").to_owned(), unsent: true, link: false }),
    Some(t) => super::kicksend::send(&http, t, &chan, &text, reply.as_deref(), send.as_deref()).await.err(),
  };
  let mins = followers_mins(&http, &chan, refused.as_ref()).await;
  kick_done(&out, send, chan, refused, mins);
}

// a kick line straight to kick, for a person with no heatsync account
async fn kick_direct_job(
  http: reqwest::Client,
  keep: Keep,
  chan: Box<str>,
  text: String,
  reply: Option<Box<str>>,
  send: Option<Box<str>>,
  out: Out,
) {
  let refused = super::kickdirect::send(&http, &keep, &chan, &text, reply.as_deref()).await.err();
  let mins = followers_mins(&http, &chan, refused.as_ref()).await;
  kick_done(&out, send, chan, refused, mins);
}

// the room's followers-only minimum, asked only when kick turned this line down for followers-only
async fn followers_mins(http: &reqwest::Client, chan: &str, refused: Option<&Refused>) -> Option<u32> {
  let r = refused?;
  if crate::model::lock::from_kick(&r.why) != Some(crate::model::lock::Cause::Followers) {
    return None;
  }
  super::kickroom::follow_mins(http, chan).await
}

// kick's refusal as the row says it: for a room that takes only followers, the way to follow (its page, a link
// in the row) comes after the words
fn kick_refusal_words(why: String, room: &str, followers: bool) -> String {
  match followers {
    true => crate::model::cardlinks::follow_words(Platform::Kick, room)
      .map_or_else(|| why.clone(), |w| format!("{why} · {w}")),
    false => why,
  }
}

// what a kick leg's end means to the app, whichever way it went out. `mins`: the room's followers-only minimum
fn kick_done(out: &Out, send: Option<Box<str>>, chan: Box<str>, refused: Option<Refused>, mins: Option<u32>) {
  // asked of kick's own words, before they are re-said with the minimum (the page to follow on goes after them)
  let followers = refused
    .as_ref()
    .is_some_and(|r| crate::model::lock::from_kick(&r.why) == Some(crate::model::lock::Cause::Followers));
  // a followers-only refusal says how long the room asks to have followed, when that is known
  let refused = refused.map(|mut r| {
    r.why = crate::model::lock::kick_told(&r.why, mins).0;
    r
  });
  leg_done(out, send.as_deref(), Platform::Kick, &chan, refused.as_ref());
  // a line that got through frees the box; a refusal only speaks when its words name a lasting reason
  let told = match refused.as_ref() {
    None => Some(None),
    Some(r) => crate::model::lock::kick_told(&r.why, mins).1.map(Some),
  };
  let lasting = matches!(told, Some(Some(_)));
  if let Some(cause) = told {
    out.send(NetEvent::Lock(Platform::Kick, chan.clone(), cause));
  }
  if let Some(Refused { why, unsent, link }) = refused {
    // not in chat and no lasting lock to explain it: the words go back in the box
    if let Some(id) = send.filter(|_| unsent && !lasting) {
      out.send(NetEvent::Unsent(id));
    }
    if link {
      out.send(NetEvent::NeedsLink(Platform::Kick, chan, why));
      return;
    }
    let why = kick_refusal_words(why, &chan, followers);
    let m = Message::system(now_ms(), Platform::Kick, f("net1.session.not_sent_kick", &[("why", &why)]));
    out.send(NetEvent::Relay { platform: Platform::Kick, key: chan, msgs: vec![m], history: false });
  }
}

// what the chat-token answer means for twitch chat
#[derive(Debug, PartialEq)]
enum Step {
  Login(String, String),
  // no twitch linked
  Unlinked,
  // heatsync dropped the session
  Expired,
  // try again soon; the plain reason
  Retry(String),
}

// `refused` = a token irc just turned down: handing it back would loop
fn chat_step(got: Result<Chat, String>, refused: Option<&str>) -> Step {
  match got {
    Ok(Chat::Ready(t, _)) if refused == Some(&t) => {
      Step::Retry(crate::i18n::t("net1.session.chat_login_refused").into())
    }
    Ok(Chat::Ready(t, n)) => Step::Login(t, n),
    Ok(Chat::Unlinked) => Step::Unlinked,
    Ok(Chat::Expired) => Step::Expired,
    Err(e) => {
      eprintln!("twitch chat token: {e}");
      Step::Retry(t("net1.session.chat_login_failed").into())
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::atomic::{AtomicBool, Ordering};
  use tokio::sync::mpsc::unbounded_channel;

  // a kick room that takes only followers says where to follow after its words; any other refusal is as it was
  #[test]
  fn a_followers_only_refusal_from_kick_names_the_page_to_follow_on() {
    assert_eq!(
      kick_refusal_words("followers only chat is on (403)".into(), "Zq-7", true),
      "followers only chat is on (403) · follow on kick: https://kick.com/zq-7"
    );
    for other in ["you are banned (403)", "slow mode (429)", "subscribers only (403)"] {
      assert_eq!(kick_refusal_words(other.into(), "zq-7", false), other);
    }
    assert_eq!(
      kick_refusal_words("followers only (403)".into(), "a/b", true),
      "followers only (403)",
      "a hostile room: no page"
    );
  }

  pub(super) type Rig = (State, std::sync::mpsc::Receiver<NetEvent>, UnboundedReceiver<irc::Cmd>);

  pub(super) fn rig() -> Rig {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (itx, irx) = unbounded_channel();
    let (htx, _hrx) = unbounded_channel();
    let (otx, orx) = std::sync::mpsc::channel();
    let standing = Standing::default();
    let st = State {
      http: reqwest::Client::new(),
      sealed: crate::net::http::sealed_builder().build().unwrap(),
      ends: grant::Ends::default(),
      irc: itx,
      hs: htx,
      hs_as: None,
      out: Out::Pipe(otx.clone()),
      token: Some("a.b.c".into()),
      irc_as: None,
      login: None,
      chat_due: false,
      fails: 0,
      checked: Instant::now(),
      refused: None,
      refusals: 0,
      recheck: false,
      probed: None,
      post_asked: false,
      lanes: Lanes::default(),
      twitch_g: Keep::load(
        Platform::Twitch,
        crate::net::http::sealed_builder().build().unwrap(),
        Out::Pipe(otx.clone()),
        standing.clone(),
      ),
      kick_g: Keep::load(
        Platform::Kick,
        crate::net::http::sealed_builder().build().unwrap(),
        Out::Pipe(otx.clone()),
        standing.clone(),
      ),
      dev: None,
      grant_next: None,
      grant_fails: 0,
      irc_grant: false,
      twitch_unlinked: false,
      grant_refused: None,
      grant_refused_at: None,
      rows_wake: Default::default(),
      whisper_wake: Default::default(),
      standing,
    };
    (st, orx, irx)
  }

  // account:changed: the next step reads the whole account again, even mid chat-login retries
  // the socket closed on our token: the next step is a whole check, and it signs the socket in again
  #[test]
  fn a_boot_that_ended_without_a_login_answers_irc_anonymous_once() {
    let (mut st, _out, mut irc) = rig();
    st.settle();
    assert!(matches!(irc.try_recv(), Ok(irc::Cmd::Login(None))));
    st.irc_as = Some(("t".into(), "n".into()));
    st.settle();
    assert!(irc.try_recv().is_err(), "a signed-in irc already had its answer");
  }

  #[test]
  fn a_socket_that_threw_the_token_out_gets_it_checked_and_resent() {
    let (mut st, _out, _irc) = rig();
    st.hs_as = st.token.clone();
    st.chat_due = true;
    st.hs_rejected();
    assert!(st.hs_as.is_none(), "the next check sends the token to the socket again");
    assert!(!st.chat_only(), "the whole account is checked, not just the chat login");
  }

  #[test]
  fn a_401_checks_the_login_once_a_minute_and_only_while_signed_in() {
    let (mut st, _out, _irc) = rig();
    assert!(st.probe_due(), "the first 401 asks");
    assert!(st.recheck);
    st.recheck = false;
    assert!(!st.probe_due(), "a burst of 401s is one check");
    assert!(!st.recheck);
    crate::util::clock::age_by(PROBE_GAP + Duration::from_secs(1));
    assert!(st.probe_due(), "a minute on, it may ask again");
    st.probed = None;
    st.token = None;
    assert!(!st.probe_due(), "signed out: nothing to check");
  }

  #[test]
  fn a_youtube_posting_link_says_what_google_gave() {
    assert_eq!(posting_said(Some(true)), t("net1.session.yt_post_allowed"));
    assert_eq!(posting_said(Some(false)), t("net1.session.yt_post_unticked"));
    assert_eq!(posting_said(None), f("net1.session.linked", &[("name", "youtube")]));
    assert!(t("net1.session.yt_post_unticked").contains("tick"), "the english tells what to do");
  }

  #[test]
  fn a_changed_account_is_checked_whole() {
    let (mut st, _out, _irc) = rig();
    st.chat_due = true;
    st.recheck = true;
    assert!(!st.chat_only(), "the account first");
    assert!(st.chat_only(), "then back to the chat retries");
  }

  pub(super) fn said(rx: &std::sync::mpsc::Receiver<NetEvent>) -> Vec<String> {
    rx.try_iter().filter_map(|e| if let NetEvent::Status(s) = e { Some(s) } else { None }).collect()
  }

  // a youtube send that did not land is always a red row in the tab with the words and the reason, whatever the
  // reason (not linked included, which also stops the box naming the feed) and whether or not another feed sent
  #[test]
  fn every_refused_youtube_send_is_a_red_row_with_the_words() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::Pipe(tx);
    for link in [false, true] {
      for _ in 0..2 {
        let why = "link youtube at heatsync.org first".to_owned();
        youtube_told(&out, Some("s1".into()), "@x".into(), "hello there", Some(Refused { why, unsent: true, link }));
      }
    }
    let evs: Vec<NetEvent> = rx.try_iter().collect();
    let rows: Vec<&Message> = evs
      .iter()
      .filter_map(
        |e| if let NetEvent::Relay { platform: Platform::Youtube, msgs, .. } = e { msgs.first() } else { None },
      )
      .collect();
    assert_eq!(rows.len(), 4, "a row every time, not once per room");
    for m in rows {
      assert_eq!(m.color, crate::ui::theme::red());
      assert_eq!(&*m.body, "✗ not sent to youtube: link youtube at heatsync.org first · \"hello there\"");
    }
    assert_eq!(evs.iter().filter(|e| matches!(e, NetEvent::NeedsLink(..))).count(), 2);
  }

  #[test]
  fn a_failed_chat_token_asks_again_soon_not_in_six_hours() {
    // the old step said "all fine" here and left chat read-only until the next renewal
    let step = chat_step(Err("http 503".into()), None);
    assert_eq!(step, Step::Retry(t("net1.session.chat_login_failed").into()));
    assert!(matches!(chat_step(Err("x".into()), Some("tok")), Step::Retry(_)));
    for fails in 1..=8 {
      let wait = next_in(false, fails);
      assert!(wait >= Duration::from_secs(10) && wait <= Duration::from_secs(75), "{fails}: {wait:?}");
      assert!(wait < RENEW / 100);
    }
    assert_eq!(next_in(true, 0), RENEW);
    // the first retry is quicker than the last, and it never goes quiet for long
    assert!(next_in(false, 1) < next_in(false, 4));
  }

  #[test]
  fn the_chat_answer_maps_to_a_plain_next_step() {
    let ready = || Ok(Chat::Ready("tok".into(), "me".into()));
    assert_eq!(chat_step(ready(), None), Step::Login("tok".into(), "me".into()));
    assert_eq!(chat_step(ready(), Some("older")), Step::Login("tok".into(), "me".into()));
    assert_eq!(chat_step(Ok(Chat::Unlinked), None), Step::Unlinked);
    assert_eq!(chat_step(Ok(Chat::Expired), None), Step::Expired);
    // the very token twitch just turned down is not handed back
    assert!(matches!(chat_step(ready(), Some("tok")), Step::Retry(_)));
  }

  #[tokio::test]
  async fn twitch_refusing_the_login_gets_a_fresh_token_and_never_loops() {
    let (mut st, _out, _irc) = rig();
    st.irc_as = Some(("tok".into(), "me".into()));
    // a refusal of some older token is none of our business
    assert!(!st.chat_refused("older"));
    assert!(st.irc_as.is_some() && !st.chat_due);
    // the one irc is using: irc reads anonymously now, the session fetches another
    assert!(st.chat_refused("tok"));
    assert!(st.irc_as.is_none() && st.chat_due);
    assert_eq!((st.refused.as_deref(), st.refusals), (Some("tok"), 1));
    // and if heatsync hands back the same one, it waits instead of logging irc in with it again
    assert!(matches!(chat_step(Ok(Chat::Ready("tok".into(), "me".into())), st.refused.as_deref()), Step::Retry(_)));
    // a second refusal waits longer
    st.irc_as = Some(("tok2".into(), "me".into()));
    assert!(st.chat_refused("tok2"));
    assert_eq!(st.refusals, 2);
  }

  struct Flag(std::sync::Arc<AtomicBool>);
  impl Drop for Flag {
    fn drop(&mut self) {
      self.0.store(true, Ordering::SeqCst);
    }
  }

  #[tokio::test]
  async fn a_sign_in_waiting_on_the_browser_can_be_cancelled() {
    let (mut st, out, _irc) = rig();
    let dropped = std::sync::Arc::new(AtomicBool::new(false));
    let held = Flag(dropped.clone());
    let task = tokio::spawn(async move {
      let _held = held;
      std::future::pending::<Result<String, String>>().await
    });
    st.login = Some(Waiting { provider: Provider::Twitch, pack: "base", link: false, task });
    st.cancel_login(t("net1.session.login_cancelled"));
    assert!(st.login.is_none());
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;
    assert!(dropped.load(Ordering::SeqCst), "the waiting task (and its loopback port) is gone");
    let events: Vec<String> = out
      .try_iter()
      .map(|e| match e {
        NetEvent::LoginWait(on) => format!("wait {on}"),
        NetEvent::Status(s) => s,
        _ => "?".into(),
      })
      .collect();
    assert_eq!(events, ["wait false", "login cancelled"]);
    // nothing waiting: nothing to say
    st.cancel_login(t("net1.session.login_cancelled"));
    assert!(said(&out).is_empty());
  }

  #[tokio::test]
  async fn a_finished_sign_in_is_taken_or_explained() {
    let (mut st, out, _irc) = rig();
    let waiting = |link| Waiting {
      provider: Provider::Kick,
      pack: "base",
      link,
      task: tokio::spawn(std::future::pending::<Result<String, String>>()),
    };
    st.login = Some(waiting(false));
    assert!(st.login_done(Ok("x.y.z".into())), "a good token is checked at once");
    assert_eq!(st.token.as_deref(), Some("x.y.z"));
    st.login = Some(waiting(true));
    assert!(st.login_done(Ok("x.y.z".into())));
    assert!(said(&out).contains(&"linked kick".to_string()));
    st.login = Some(waiting(false));
    assert!(!st.login_done(Err("login timed out".into())));
    assert_eq!(said(&out), ["couldn't log in: login timed out"]);
    assert!(!st.login_done(Ok("late.token.here".into())), "a stray answer with no sign-in waiting is ignored");
  }

  // the token a login just got is on disk before anything else is asked of heatsync: a check that is slow, fails,
  // or ends with the window closed must not lose a login the server already issued
  #[tokio::test]
  async fn a_login_is_saved_the_moment_the_server_issues_it() {
    let (mut st, _out, _irc) = rig();
    store::remove(TOKEN);
    st.login = Some(Waiting {
      provider: Provider::Twitch,
      pack: "base",
      link: false,
      task: tokio::spawn(std::future::pending::<Result<String, String>>()),
    });
    assert!(st.login_done(Ok("n.e.w".into())));
    assert_eq!(store::read(TOKEN).as_deref(), Some("n.e.w"), "saved before the first check answers");
  }

  // what a send is told about who you are follows the login: out with none, checking while one is in hand and not
  // yet vouched for (never "log in"), in once twitch chat is decided one way or the other
  #[tokio::test]
  async fn the_standing_follows_the_login() {
    let (mut st, _out, _irc) = rig();
    let waiting = || Waiting {
      provider: Provider::Twitch,
      pack: "base",
      link: false,
      task: tokio::spawn(std::future::pending::<Result<String, String>>()),
    };
    st.login = Some(waiting());
    assert!(st.login_done(Ok("n.e.w".into())));
    assert_eq!(st.standing.get(), Who::Checking, "a login just made is not yet checked");
    // heatsync answering badly changes nothing: the login is still in hand
    assert_eq!(st.chat_answer(Step::Retry("slow".into())), Err("slow".into()));
    assert_eq!(st.standing.get(), Who::Checking);
    assert!(st.chat_answer(Step::Unlinked).is_ok());
    assert_eq!(st.standing.get(), Who::In, "signed in, twitch simply not linked: today's words");
    // twitch turning its chat token down is a login being redone, not a signed-out person
    st.irc_as = Some(("tok".into(), "me".into()));
    assert!(st.chat_refused("tok"));
    assert_eq!(st.standing.get(), Who::Checking);
    assert!(st.chat_answer(Step::Login("t2".into(), "me".into())).is_ok());
    assert_eq!(st.standing.get(), Who::In);
    // a renewal while twitch chat is in and working never makes sends wait
    st.login = Some(waiting());
    assert!(st.login_done(Ok("n.e.w2".into())));
    assert_eq!(st.standing.get(), Who::In);
    st.forget("bye");
    assert_eq!(st.standing.get(), Who::Out);
  }

  #[tokio::test]
  async fn starting_another_sign_in_drops_the_old_one() {
    let (mut st, out, _irc) = rig();
    let dropped = std::sync::Arc::new(AtomicBool::new(false));
    let held = Flag(dropped.clone());
    let task = tokio::spawn(async move {
      let _held = held;
      std::future::pending::<Result<String, String>>().await
    });
    st.login = Some(Waiting { provider: Provider::Twitch, pack: "base", link: false, task });
    // what start_login does first (it would go on to open a browser, which a test must not)
    st.cancel_login("");
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;
    assert!(dropped.load(Ordering::SeqCst));
    assert!(said(&out).is_empty(), "replacing a sign-in is quiet");
  }

  // twitch then youtube (and the reverse) on one login: the second sign-in links onto the first's account
  // and the refreshed token on disk is the only one; a reload still holds both
  #[tokio::test]
  async fn the_second_platform_links_and_both_survive_a_reload() {
    for (first, second) in [(Provider::Twitch, Provider::Youtube), (Provider::Youtube, Provider::Twitch)] {
      let (mut st, _out, _irc) = rig();
      st.token = None;
      assert_eq!(link_as(st.token.as_deref(), "base"), None, "the first sign-in is a plain login");
      st.login =
        Some(Waiting { provider: first, pack: "base", link: false, task: tokio::spawn(std::future::pending()) });
      assert!(st.login_done(Ok("aaa.bbb.one".into())));
      // the account check has not answered yet (me is still empty in the app): the second sign-in must link
      let cur = link_as(st.token.as_deref(), "base");
      assert_eq!(cur.as_deref(), Some("aaa.bbb.one"), "{first:?} then {second:?}: a link, not a new account");
      assert_eq!(link_as(st.token.as_deref(), "automod"), None, "a wider twitch permission is a re-login");
      st.login =
        Some(Waiting { provider: second, pack: "base", link: true, task: tokio::spawn(std::future::pending()) });
      assert!(st.login_done(Ok("aaa.bbb.two".into())));
      let on_disk = store::read(TOKEN).map(|s| s.trim().to_owned());
      assert_eq!(on_disk.as_deref(), Some("aaa.bbb.two"));
      assert_eq!(st.token, on_disk, "memory and disk agree: a restart signs in as the same account");
    }
  }
}
