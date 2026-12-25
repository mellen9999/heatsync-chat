// the system clipboard for the app: each call runs the clipboard tools on a blocking thread and
// reports back as a status line or a `Pasted`. a tool that hangs costs a line, never a frozen window
use super::{NetEvent, Out};
use crate::util::clip::{self, Act};

// put text on the clipboard; `done` is the status line for when it worked (empty = none)
pub fn copy(text: String, done: String, out: Out) {
  tokio::task::spawn_blocking(move || match clip::copy(&text) {
    Ok(()) if done.is_empty() => {}
    Ok(()) => out.status(done),
    Err(e) => out.status(e.said(Act::Copy)),
  });
}

// a mouse selection on the primary selection: quiet, a desktop without one is not an error to the person
pub fn primary(text: String) {
  tokio::task::spawn_blocking(move || {
    let _ = clip::primary(&text);
  });
}

pub fn paste(to_picker: bool, out: Out) {
  tokio::task::spawn_blocking(move || {
    let got = clip::paste().map_err(|e| e.said(Act::Paste));
    out.send(NetEvent::Pasted { to_picker, got });
  });
}

// the clipboard as text, for `/emotes load` and the theme row's p: a picture or nothing on it says so. `answer` wraps
// the text (or why not) in the event the asker waits for
pub fn paste_code(out: Out, answer: fn(Result<String, String>) -> NetEvent) {
  tokio::task::spawn_blocking(move || {
    let got = match clip::paste() {
      Ok(clip::Paste::Text(t)) => Ok(t),
      Ok(_) => Err(crate::i18n::t("app.clip.nothing_to_paste").to_owned()),
      Err(e) => Err(e.said(Act::Paste)),
    };
    out.send(answer(got));
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  // a copy that can't go says why as a status line (too big is refused before any tool is asked)
  #[tokio::test]
  async fn a_refused_copy_comes_back_as_a_status_line() {
    let (tx, rx) = std::sync::mpsc::channel();
    copy("x".repeat(clip::MAX_TEXT + 1), "copied".into(), Out::Pipe(tx));
    let ev = tokio::task::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(5)))
      .await
      .unwrap()
      .expect("an answer");
    assert!(matches!(ev, NetEvent::Status(s) if s == "couldn't copy: too big (1MB max)"));
  }
}
