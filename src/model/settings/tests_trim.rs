// the 12-24 settings trim: the rows that went (or folded into another one), and the clock row that took three of them
use super::*;

// the clock is one row over the three stored keys: each value writes exactly what the old rows wrote, the file keeps
// the old keys (never the row), and the old words still move the same keys
#[test]
fn the_clock_pick_drives_timestamps_format_and_seconds() {
  let d = schema::def("clock").unwrap();
  assert!(d.derived() && d.has_row(), "a row on the screen, kept nowhere");
  let mut s = Settings::default();
  assert_eq!((s.clock(), d.picked(&s)), (0, Some("off")), "no clock by default, like the ext");
  // (place, name, timestamps, 12h, seconds)
  for (i, name, ts, twelve, secs) in [
    (1, "24h", true, false, false),
    (2, "24h+s", true, false, true),
    (3, "12h", true, true, false),
    (4, "12h+s", true, true, true),
  ] {
    assert!(d.pick(&mut s, name) && s.clock() == i, "{name}");
    assert_eq!((s.timestamps, s.time_fmt == TimeFmt::H12, s.timestamp_seconds), (ts, twelve, secs), "{name}");
    let file = s.render();
    assert!(file.contains(&format!("timestamps={ts}\n")) && file.contains(&format!("timestamp_seconds={secs}\n")));
    assert!(file.contains(&format!("time_fmt={}\n", if twelve { "12h" } else { "24h" })), "{name}");
    assert!(!file.contains("clock"), "{name}: the row is never kept beside its keys");
    assert_eq!(Settings::parse(&file).clock(), i, "{name}: read back from the old keys");
  }
  // off only hides the clock: the format and the seconds stay for when it comes back
  assert!(d.pick(&mut s, "off"));
  assert_eq!((s.timestamps, s.time_fmt, s.timestamp_seconds), (false, TimeFmt::H12, true));
  s.timestamps = true;
  assert_eq!(s.clock(), 4);
  // a name that is not one, or a place past the end, changes nothing
  assert!(!d.pick(&mut s, "13h") && !d.choose(&mut s, 5) && s.clock() == 4);
  // the old words move the same three keys, and the new word is a pick like any other
  assert_eq!(local_cmd("/timestamps"), Some(Local::Toggle("timestamps")));
  assert_eq!(local_cmd("/timeformat 12h"), Some(Local::Pick("time_fmt", Some(1))));
  assert_eq!(local_cmd("/timeseconds"), Some(Local::Toggle("timestamp_seconds")));
  assert_eq!(local_cmd("/clock 12h+s"), Some(Local::Pick("clock", Some(4))));
  assert_eq!(local_cmd("/clock 9h"), Some(Local::Pick("clock", None)));
  assert_eq!(CLOCK.usage, "<off|24h|24h+s|12h|12h+s>");
  // a file that names the row is not read: only the keys are
  assert_eq!(Settings::parse("clock=12h+s\n"), Settings::default());
}

// the row reads "timestamps" now (it was "clock"); the stored keys are the same ones, so a file saved before the rename
// still shows its times, and anyone searching or typing "clock" still lands on the row
#[test]
fn the_clock_row_is_called_timestamps_and_old_files_still_show_times() {
  let d = schema::def("clock").unwrap();
  assert_eq!(d.label, "timestamps");
  assert_eq!(d.label_t(), "timestamps", "the screen's word, english");
  assert!(d.matches("clock") && d.matches("timestamps"), "both words find the row");
  let old = Settings::parse("timestamps=true\ntime_fmt=12h\ntimestamp_seconds=true\n");
  assert_eq!((old.clock(), d.picked(&old)), (4, Some("12h+s")), "an old file with times on still shows them");
  assert_eq!(Settings::parse("timestamps=true\n").clock(), 1);
  assert_eq!(local_cmd("/clock 12h"), Some(Local::Pick("clock", Some(3))), "/clock keeps working");
}

// what a removed row had saved stays in the file: (key, a value an old file holds)
const KEPT: [(&str, &str); 3] = [("line_height", "26"), ("show_weapons", "true"), ("taskbar_flash", "false")];

#[test]
fn a_removed_rows_saved_value_survives_load_and_save() {
  let has = |file: &str, line: &str| file.lines().any(|l| l == line);
  let old: String = KEPT.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
  // beside the old keys, one of every kind of thing that rewrites the file on load
  for extra in ["vi=true\n", "vi=true\nemote_size=4x\n", ""] {
    store::write("settings", &format!("{extra}{old}")).unwrap();
    let s = Settings::load();
    store::write("settings", &s.render()).unwrap();
    let file = store::read("settings").unwrap();
    for (k, v) in KEPT {
      assert!(has(&file, &format!("{k}={v}")), "{k} after {extra:?}");
    }
    assert_eq!(Settings::load(), s);
    assert!(store::take_notes().is_empty(), "not set aside");
    // reset puts the looks back, not these
    let back = s.reset().render();
    for (k, v) in KEPT {
      assert!(has(&back, &format!("{k}={v}")), "{k} after reset");
    }
  }
  for (k, _) in KEPT {
    assert!(schema::def(k).is_none() && !RETIRED.contains(&k), "{k}: no row, not cut from the file");
    // a file that never had it does not gain it
    assert!(!Settings::default().render().lines().any(|l| l.split('=').next() == Some(k)), "{k}");
  }
  assert_eq!(local_cmd("/lineheight 22"), None);
  assert_eq!(local_cmd("/weapons"), None);
}

// one switch for both lights: the old taskbar word and id are the title flash's now, and the row is gone
#[test]
fn taskbar_flash_is_title_flash_now() {
  assert!(schema::def("taskbar_flash").is_none());
  assert_eq!(local_cmd("/taskbarflash"), Some(Local::Toggle("title_flash")));
  assert_eq!(local_cmd("/TaskbarFlash off"), Some(Local::Switch("title_flash", false)));
  assert_eq!(local_cmd("/titleflash on"), Some(Local::Switch("title_flash", true)));
  assert_eq!(schema::merged_into("taskbar_flash").map(|d| d.id), Some("title_flash"));
  assert_eq!(schema::merged_into("/taskbarflash").map(|d| d.id), Some("title_flash"));
  assert_eq!(crate::model::quick::setting("taskbar_flash").map(|d| d.id), Some("title_flash"));
  assert_eq!(crate::model::quick::setting("/taskbarflash").map(|d| d.id), Some("title_flash"));
  assert_eq!(schema::merged_into("title_flash").map(|d| d.id), None, "a survivor is not a merged word");
  let d = schema::def("title_flash").unwrap();
  assert!(d.has_row() && d.label == "flash when away" && d.wire == schema::Wire::Bool("mentionTitleFlash"));
  // the stored taskbar switch moves neither the survivor nor anything else, and stays as it was written
  let s = Settings::parse("taskbar_flash=false\n");
  assert!(s.title_flash && s.render().contains("taskbar_flash=false\n"));
  let s = Settings::parse("taskbar_flash=true\ntitle_flash=false\n");
  assert!(!s.title_flash && s.render().contains("taskbar_flash=true\n"));
}
