// keys of rows that are gone. kept on purpose: nothing reads them and no row shows them, but what a person saved
// stays in their settings file, word for word
use crate::model::inline::Inline;

pub const KEYS: [&str; 3] = ["line_height", "show_weapons", "taskbar_flash"];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Kept([Option<Inline<32>>; 3]);

impl Kept {
  // one line of the file; a key that is not one of these changes nothing
  pub fn read(&mut self, k: &str, v: &str) {
    if let Some(i) = KEYS.iter().position(|&x| x == k) {
      let mut t = Inline::new();
      if t.set(v) {
        self.0[i] = Some(t);
      }
    }
  }

  // the lines a file held, back into it; a file that never had one does not gain it
  pub fn write(&self, out: &mut String) {
    for (k, v) in KEYS.iter().zip(&self.0) {
      if let Some(v) = v {
        out.push_str(&format!("{k}={}\n", v.as_str()));
      }
    }
  }
}
