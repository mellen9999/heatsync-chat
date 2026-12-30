use std::sync::Arc;

use super::chan_emotes::same_set;
use super::{NetEvent, Out, provider_name, retry};
use crate::emotes::{Provider, Set, providers};

const DAY: std::time::Duration = std::time::Duration::from_secs(86_400);

// every global emote source, each its own retrying task: one down doesn't hold up the rest
pub(super) async fn read(http: reqwest::Client, out: Out) {
  type Parse = fn(&serde_json::Value) -> Set;
  // twitch's: the ext's list (every helix global: LUL, :P) laid over the catalog's twitch rows (the
  // event unlocks, which that list lacks). either alone is short; one failing still leaves the other,
  // so each landing sends what the two have so far
  let twitch: Arc<std::sync::Mutex<[Set; 2]>> = Arc::default();
  for (i, u) in [providers::TWITCH_GLOBAL, providers::HEATSYNC_GLOBAL].into_iter().enumerate() {
    let (http, out, twitch) = (http.clone(), out.clone(), twitch.clone());
    tokio::spawn(async move {
      let Some(v) = retry::until(&out, "twitch emotes", || true, || providers::fetch(&http, u)).await else { return };
      let mut sets = twitch.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
      sets[i] = providers::twitch_global(&v);
      // the catalog also says what heatsync flags among the other providers' globals, which they send bare
      if u == providers::HEATSYNC_GLOBAL {
        out.send(NetEvent::GlobalEmoteFlags(providers::flags(&v)));
      }
      let mut all = sets[0].clone();
      providers::merge(&mut all, sets[1].clone());
      out.send(NetEvent::Emotes(None, Provider::Twitch, all));
    });
  }
  let sets: [(Provider, &str, Parse); 3] = [
    (Provider::SevenTv, providers::SEVENTV_GLOBAL, providers::seventv),
    (Provider::Bttv, providers::BTTV_GLOBAL, providers::bttv_global),
    (Provider::Ffz, providers::FFZ_GLOBAL, providers::ffz_global),
  ];
  for (p, u, parse) in sets {
    let (http, out) = (http.clone(), out.clone());
    tokio::spawn(async move {
      let what = format!("{} emotes", provider_name(p));
      let Some(v) = retry::until(&out, &what, || true, || providers::fetch(&http, u)).await else { return };
      let set = parse(&v);
      out.send(NetEvent::Emotes(None, p, set.clone()));
      // a global set changes now and then in a long run: read again about once a day, quietly, the screen taking
      // only a changed one
      let salt = format!("global:{what}");
      retry::every(
        || true,
        |ok| retry::spaced(&salt, ok, DAY),
        None,
        set,
        |last| {
          let (http, out) = (http.clone(), out.clone());
          async move { reread(&http, u, p, parse, &out, last).await }
        },
      )
      .await;
    });
  }
}

// one more read of a global set: it replaces the one on screen only when it differs, and a provider that answers 404 or
// not at all leaves it as it was. true = the read worked
async fn reread(
  http: &reqwest::Client,
  url: &str,
  p: Provider,
  parse: fn(&serde_json::Value) -> Set,
  out: &Out,
  last: Set,
) -> (Set, bool) {
  if !super::http::cool_left().is_zero() {
    return (last, false);
  }
  let Ok(v) = providers::fetch(http, url).await else { return (last, false) };
  if v.is_null() {
    return (last, true);
  }
  let next = parse(&v);
  if !same_set(&next, &last) {
    out.send(NetEvent::Emotes(None, p, next.clone()));
  }
  (next, true)
}
