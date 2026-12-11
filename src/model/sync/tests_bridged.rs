// the bridged settings the ext owns and we read through a codec: messageDensity, mentionSound, mentionSoundName
use super::tests::{NOW, one};
use super::*;
use crate::model::settings::Settings;

// the ext's two-step messageDensity over our three line heights: a cozy that arrives never moves a 26 to a 22,
// and a change between 22 and 26 says nothing new to the account
#[test]
fn message_density_reads_the_ext_s_two_steps_over_our_three() {
  use crate::model::settings::LineHeight;
  let mut s = Settings::default();
  let mut a = Acct::new(&s);
  assert!(a.inbound(&one("messageDensity", json!("cozy")), &mut s, NOW).len() == 1);
  assert_eq!(s.line_height, LineHeight::L22, "the first of ours that says cozy");
  s.line_height = LineHeight::L26;
  assert!(a.outbound(&s, NOW + 1000, true).is_none(), "26 is still cozy to the account");
  assert!(a.inbound(&one("messageDensity", json!("cozy")), &mut s, NOW + 2000).is_empty());
  assert_eq!(s.line_height, LineHeight::L26);
  assert!(a.inbound(&one("messageDensity", json!("compact")), &mut s, NOW + 3000).len() == 1);
  assert_eq!(s.line_height, LineHeight::L20);
  s.line_height = LineHeight::L22;
  a.outbound(&s, NOW + 4000, true);
  assert_eq!(a.outbound(&s, NOW + 4000 + DEBOUNCE_MS, true).unwrap()["messageDensity"], json!("cozy"));
  // a word that is not one of the ext's is ignored
  assert!(a.inbound(&one("messageDensity", json!("20")), &mut s, NOW + 5000).is_empty());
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
