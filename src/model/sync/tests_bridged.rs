// the bridged settings the ext owns and we read through a codec: mentionSound, mentionSoundName
use super::tests::{NOW, one};
use super::*;
use crate::model::settings::Settings;

// there is no spacing option any more (the site and the ext dropped messageDensity too): whatever the account holds
// for it is never read, never counted as hostile, and never written back
#[test]
fn message_density_is_neither_read_nor_written() {
  let (inb, bad) = pluck(&json!({"messageDensity": "cozy"}));
  assert!(inb.is_empty() && bad == 0, "not a key of ours");
  let mut s = Settings::default();
  let mut a = Acct::new(&s);
  assert!(a.inbound(&one("messageDensity", json!("cozy")), &mut s, NOW).is_empty());
  assert_eq!((s, a.ignored), (Settings::default(), 0));
  assert!(!keys().contains(&"messageDensity"));
}

#[test]
fn the_mention_sound_and_its_file_name_travel_the_account_way() {
  use crate::model::settings::PingSound;
  let mut s = Settings::default();
  let mut a = Acct::new(&s);
  assert_eq!(a.inbound(&one("mentionSound", json!("chime")), &mut s, NOW).len(), 1);
  assert_eq!(s.ping_sound, PingSound::Chime);
  s.ping_sound = PingSound::Custom;
  a.outbound(&s, NOW + 10, true);
  assert_eq!(a.outbound(&s, NOW + 10 + DEBOUNCE_MS, true).unwrap()["mentionSound"], json!("custom"));
  // the name is free text up to the ext's 60, and ours is only ever the file's own name
  assert_eq!(text_cap(MENTION_NAME), Some(60));
  s.ping_file.set("/home/someone/sounds/a-very-long-name-\u{e9}.wav");
  assert_eq!(s.ping_name(), "a-very-long-name-\u{e9}.wav");
  s.ping_file.set(&format!("/x/{}.wav", "\u{e9}".repeat(40)));
  assert!(s.ping_name().len() <= 60 && s.ping_name().starts_with('\u{e9}'));
  s.ping_file.set("");
  assert_eq!(s.ping_name(), "");
}
