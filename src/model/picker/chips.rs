// the search chips against the tiles of a picker (model side): see Prefs::shows
use super::*;

fn names(p: &Picker) -> Vec<&str> {
  (0..p.len()).map(|i| &*p.item(i).unwrap().name).collect()
}

fn on(sec: Sec, name: &str, url: &str) -> Item {
  Item { sec, name: name.into(), url: url.into(), w: 28, h: 28, verdict: Verdict::Unjudged }
}

// a search with a chip off hides every tile of that provider, yours, the room's and the globals alike (with hs off it
// once still showed an H emote you hold). twitch and kick have no chip. nothing typed is browse: no chip applies
#[test]
fn a_chip_that_is_off_hides_its_providers_tiles_in_every_section() {
  let mine = vec![on(Sec::Mine, "pogHeld", "https://cdn.heatsync.org/uploads/a.webp")];
  let chan = vec![
    on(Sec::Channel, "pogSeven", "https://cdn.7tv.app/emote/A/1x.webp"),
    on(Sec::Channel, "pogFfz", "https://cdn.frankerfacez.com/emote/9/1"),
    on(Sec::Channel, "pogBttv", "https://cdn.betterttv.net/emote/5/1x.webp"),
    on(Sec::Channel, "pogRoomH", "https://cdn.heatsync.org/uploads/b.webp"),
  ];
  let glob = vec![
    on(Sec::Global, "pogTwitch", "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0"),
    on(Sec::Global, "pogKick", "https://files.kick.com/emotes/1/fullsize"),
    on(Sec::Global, "pogGlobSeven", "https://cdn.7tv.app/emote/B/1x.webp"),
  ];
  let mut p = Picker::new(mine, chan, glob, &Recents::default());
  let mut at = |chips: [bool; 4], exact: bool, q: &str| {
    p.prefs.on = chips;
    p.prefs.exact = exact;
    p.query = q.into();
    p.refilter();
    let mut n: Vec<String> = names(&p).into_iter().map(str::to_owned).collect();
    n.sort();
    n
  };
  let native = ["pogKick", "pogTwitch"];
  let hs = ["pogHeld", "pogRoomH"];
  let seven = ["pogSeven", "pogGlobSeven"];
  let want = |lists: &[&[&str]]| {
    let mut n: Vec<String> = native.iter().chain(lists.iter().copied().flatten()).map(|s| s.to_string()).collect();
    n.sort();
    n
  };
  assert_eq!(at([true; 4], false, "pog"), want(&[&hs, &seven, &["pogFfz", "pogBttv"]]));
  assert_eq!(at([false, true, true, true], false, "pog"), want(&[&hs, &["pogFfz", "pogBttv"]]), "7tv off");
  assert_eq!(at([true, true, false, true], false, "pog"), want(&[&hs, &seven, &["pogBttv"]]), "ffz off");
  assert_eq!(at([true, false, true, true], false, "pog"), want(&[&hs, &seven, &["pogFfz"]]), "bttv off");
  assert_eq!(
    at([true, true, true, false], false, "pog"),
    want(&[&seven, &["pogFfz", "pogBttv"]]),
    "hs off: no H emote, held or the room's"
  );
  assert_eq!(at([false, false, false, true], false, "pog"), want(&[&hs]));
  assert_eq!(at([false; 4], false, "pog"), want(&[]), "all off: only what has no chip");
  // exact is still the whole name, and a chip off still hides it
  assert_eq!(at([true; 4], true, "pogheld"), ["pogHeld"]);
  assert_eq!(at([true, true, true, false], true, "pogheld"), Vec::<String>::new());
  assert_eq!(at([false; 4], true, "pogtwitch"), ["pogTwitch"]);
  // nothing typed: browse, whatever the chips say
  assert_eq!(at([false; 4], false, "").len(), 8);
}
