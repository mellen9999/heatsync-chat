// tab on a bare word or `@word` reaches every name the tab has seen (split from complete.rs's tests)
use super::tests::signed_in;
use crate::app::App;
use crate::net::Net;
use crate::util::time::now_ms;

// tabbing `sleepysh` never reached `sleepyshaman___` in a busy tab. a name that spoke long ago (or
// only sits in the history, behind hundreds of newer speakers) follows the room's emotes, so one more Tab gets
// it; `@` finds it first. a merged tab (twitch + kick + youtube) takes the names of every leg
#[test]
fn an_old_name_in_a_busy_tab_follows_the_emotes_and_leads_after_an_at() {
  use crate::emotes::{Emote, Provider};
  use crate::model::message::{Kind, Message, Platform};
  let (net, _rx) = Net::tap();
  let mut app = App::new(net, vec!["fo_one".into()], false);
  signed_in(&mut app);
  let e = |id: &str| Emote {
    url: format!("https://cdn.7tv.app/emote/{id}/1x.webp").into(),
    w: 28,
    h: 28,
    zero_width: false,
    season: None,
    cw: 0,
  };
  app.res.emotes.set(
    Some("fo_one"),
    Provider::SevenTv,
    [("sleepyshA".into(), e("S1")), ("sleepyshB".into(), e("S2")), ("sleepyshC".into(), e("S3"))].into(),
  );
  let now = now_ms();
  let say = |app: &mut App, nick: &str, ts: i64, platform: Platform| {
    let mut m = Message::system(ts, platform, "hi");
    m.kind = Kind::Chat;
    (m.login, m.nick) = (nick.to_lowercase().into(), nick.into());
    let at = app.active;
    app.tabs[at].view.push(m);
  };
  // the name spoke half an hour ago on kick; 400 other people (twitch, youtube) have spoken since
  say(&mut app, "sleepyshaman___", now - 30 * 60 * 1000, Platform::Kick);
  for i in 0..400 {
    let platform = if i % 2 == 0 { Platform::Twitch } else { Platform::Youtube };
    say(&mut app, &format!("viewer{i}"), now - 1000, platform);
  }
  say(&mut app, "sleepyshfan", now - 1000, Platform::Twitch);
  let names: Vec<String> = app.candidates("sleepysh", false).iter().map(|p| p.name.to_string()).collect();
  let at = |n: &str| names.iter().position(|x| x == n);
  let last_emote = ["sleepyshA", "sleepyshB", "sleepyshC"].iter().filter_map(|n| at(n)).max().expect("emotes");
  let fan = at("sleepyshfan").unwrap_or_else(|| panic!("who spoke in the last 10 min is offered: {names:?}"));
  assert!(fan > last_emote, "the room's emotes come first, as today: {names:?}");
  let old = at("sleepyshaman___").unwrap_or_else(|| panic!("the old name is offered: {names:?}"));
  assert!(old > fan, "it follows the emotes and the recent talkers: {names:?}");
  let atted: Vec<String> = app.candidates("@sleepysh", false).iter().map(|p| p.name.to_string()).collect();
  assert!(atted.iter().any(|n| n == "@sleepyshaman___"), "@ reaches it: {atted:?}");
  assert_eq!(atted[0], "@sleepyshfan");
  assert_eq!(atted.len(), 2);
  // a name beyond the newest 300 distinct speakers is still found by `@`
  let atted: Vec<String> = app.candidates("@viewer39", false).iter().map(|p| p.name.to_string()).collect();
  assert_eq!(atted.len(), 11, "@viewer39 is viewer39 and viewer390..399: {atted:?}");
}
