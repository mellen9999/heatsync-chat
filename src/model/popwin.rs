// where each popped-out tab's window sat last time: its size and, where the window system lets an app say it, its
// place. the tab is named by its saved feeds line (`fo_one kick:x_q`), the file is one small `line \t x \t y \t w \t h`
// per tab (`-` for a place the system never told us). a bad row, an absurd number or a stranger's tab is dropped
// or pulled in range on read: the worst a hostile file can do is open a window of a sane size
use crate::model::chan::Spec;

pub const FILE: &str = "popouts";
// a file past this is not one of ours
pub const FILE_MAX: u64 = 32 * 1024;
// tabs remembered (the oldest used goes first) and the longest feeds line one may be named by
const MAX: usize = 64;
const LINE_MAX: usize = 160;
// what a window may be, in pixels: big enough to type in, small enough to be a real window
pub const MIN: (u32, u32) = (280, 180);
pub const MAX_SIDE: u32 = 8192;
// the size of a first pop-out: a tall chat column
pub const FIRST: (u32, u32) = (460, 640);
const POS: i32 = 32_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Geo {
  pub x: Option<i32>,
  pub y: Option<i32>,
  pub w: u32,
  pub h: u32,
}

impl Geo {
  pub fn first() -> Self {
    Geo { x: None, y: None, w: FIRST.0, h: FIRST.1 }
  }

  // sizes and places held to what a window can be
  pub fn clamped(self) -> Self {
    let pos = |p: Option<i32>| p.map(|v| v.clamp(-POS, POS));
    Geo { x: pos(self.x), y: pos(self.y), w: self.w.clamp(MIN.0, MAX_SIDE), h: self.h.clamp(MIN.1, MAX_SIDE) }
  }
}

#[derive(Default, Debug)]
pub struct Book {
  // oldest used first
  rows: Vec<(String, Geo)>,
}

impl Book {
  pub fn get(&self, line: &str) -> Option<Geo> {
    self.rows.iter().find(|r| r.0 == line).map(|r| r.1)
  }

  // remember a tab's window; true = the book changed (a save is due). a line too long to be a tab is refused
  pub fn put(&mut self, line: &str, geo: Geo) -> bool {
    let geo = geo.clamped();
    if line.is_empty() || line.len() > LINE_MAX {
      return false;
    }
    if self.rows.last().is_some_and(|r| r.0 == line && r.1 == geo) {
      return false;
    }
    self.rows.retain(|r| r.0 != line);
    self.rows.push((line.to_owned(), geo));
    if self.rows.len() > MAX {
      self.rows.remove(0);
    }
    true
  }

  // a tab's feeds changed (edit): its window's place goes with it
  pub fn rename(&mut self, from: &str, to: &str) {
    if from != to
      && let Some(g) = self.get(from)
    {
      self.rows.retain(|r| r.0 != from);
      self.put(to, g);
    }
  }

  // forget every tab not in `lines` (boot, once the tabs are known): the file stays bounded by the tabs
  pub fn keep_only<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>) -> bool {
    let keep: std::collections::HashSet<&str> = lines.into_iter().collect();
    let before = self.rows.len();
    self.rows.retain(|r| keep.contains(r.0.as_str()));
    self.rows.len() != before
  }

  pub fn render(&self) -> String {
    let pos = |p: Option<i32>| p.map_or("-".to_owned(), |v| v.to_string());
    self.rows.iter().map(|(k, g)| format!("{k}\t{}\t{}\t{}\t{}\n", pos(g.x), pos(g.y), g.w, g.h)).collect()
  }

  pub fn parse(s: &str) -> Self {
    let mut book = Book::default();
    for row in s.lines() {
      let f: Vec<&str> = row.split('\t').collect();
      let [line, x, y, w, h] = f[..] else { continue };
      let pos = |v: &str| if v == "-" { Some(None) } else { v.parse::<i32>().ok().map(Some) };
      let (Some(x), Some(y), Ok(w), Ok(h)) = (pos(x), pos(y), w.parse::<u32>(), h.parse::<u32>()) else { continue };
      // the line must read back as itself: a hand-written or foreign one is no tab of ours
      if Spec::from_line(line).is_ok_and(|sp| sp.line() == line) {
        book.put(line, Geo { x, y, w, h });
      }
    }
    book
  }

  pub fn load() -> Self {
    crate::store::read_capped(FILE, FILE_MAX).map(|s| Self::parse(&s)).unwrap_or_default()
  }

  pub fn save(&self) {
    if self.rows.is_empty() {
      return crate::store::remove(FILE);
    }
    // a failed save is said once by the store
    let _ = crate::store::write(FILE, &self.render());
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn geo(x: i32, y: i32, w: u32, h: u32) -> Geo {
    Geo { x: Some(x), y: Some(y), w, h }
  }

  #[test]
  fn a_tab_remembers_its_window_and_asks_nothing_twice() {
    let mut b = Book::default();
    assert_eq!(b.get("fo_one"), None);
    assert!(b.put("fo_one", geo(10, 20, 500, 700)));
    assert_eq!(b.get("fo_one"), Some(geo(10, 20, 500, 700)));
    assert!(!b.put("fo_one", geo(10, 20, 500, 700)), "the same place is no change: no save");
    assert!(b.put("fo_one", geo(11, 20, 500, 700)));
  }

  #[test]
  fn it_survives_a_save_and_a_read_including_a_place_the_system_never_told() {
    let mut b = Book::default();
    b.put("fo_one kick:x_q", Geo { x: None, y: None, w: 480, h: 640 });
    b.put("x_q", geo(-5, 7, 300, 200));
    let back = Book::parse(&b.render());
    assert_eq!(back.get("fo_one kick:x_q"), Some(Geo { x: None, y: None, w: 480, h: 640 }));
    assert_eq!(back.get("x_q"), Some(geo(-5, 7, 300, 200)));
  }

  #[test]
  fn absurd_sizes_and_places_are_pulled_in_range() {
    let g = Geo { x: Some(i32::MAX), y: Some(i32::MIN), w: 1, h: u32::MAX }.clamped();
    assert_eq!((g.x, g.y, g.w, g.h), (Some(32_000), Some(-32_000), MIN.0, MAX_SIDE));
    let b = Book::parse("x_q\t0\t0\t0\t99999999\n");
    assert_eq!(b.get("x_q").map(|g| (g.w, g.h)), Some((MIN.0, MAX_SIDE)));
  }

  #[test]
  fn a_hostile_file_keeps_only_real_rows() {
    let junk = "not a tab line!!\t1\t1\t400\t400\nx_q\tx\t1\t400\t400\nx_q\t1\t1\t400\n\t1\t1\t400\t400\nfo_one\t1\t1\t400\t400\n";
    let b = Book::parse(junk);
    assert_eq!(b.get("fo_one"), Some(geo(1, 1, 400, 400)));
    assert_eq!(b.get("x_q"), None);
    assert_eq!(b.render().lines().count(), 1);
    assert!(!Book::default().put(&"a".repeat(LINE_MAX + 1), Geo::first()));
  }

  #[test]
  fn the_book_is_bounded_and_the_oldest_used_goes_first() {
    let mut b = Book::default();
    for n in 0..MAX + 5 {
      b.put(&format!("chan{n}"), Geo::first());
    }
    assert_eq!(b.get("chan0"), None);
    assert!(b.get("chan68").is_some());
    assert_eq!(b.render().lines().count(), MAX);
    // using one again keeps it
    b.put("chan10", geo(1, 2, 400, 400));
    for n in 0..MAX - 1 {
      b.put(&format!("more{n}"), Geo::first());
    }
    assert!(b.get("chan10").is_some());
  }

  #[test]
  fn an_edited_tab_takes_its_window_along_and_stale_ones_leave() {
    let mut b = Book::default();
    b.put("x_q", geo(1, 2, 400, 400));
    b.put("gone", geo(3, 4, 400, 400));
    b.rename("x_q", "x_q kick:x_q");
    assert_eq!(b.get("x_q"), None);
    assert_eq!(b.get("x_q kick:x_q"), Some(geo(1, 2, 400, 400)));
    assert!(b.keep_only(["x_q kick:x_q"]));
    assert_eq!(b.get("gone"), None);
    assert!(!b.keep_only(["x_q kick:x_q"]));
  }
}
