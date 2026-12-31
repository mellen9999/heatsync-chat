// modifier words in the message box: folded into the emote they bind to and drawn as the change they
// make, by the rule chat lines read the sent text with (ext scanAndApplyModifiersInInput, a real
// room's `Okayge p!`)

use super::*;
use crate::emotes::motion::Motion;
use crate::emotes::{Emote, Provider};
use crate::images::decode::{Decoded, Frame};
use crate::net::Cmd;
use winit::keyboard::{Key, NamedKey};

const OKAYGE: &str = "https://cdn.7tv.app/emote/01F7GJ0N4R00074A83FVHRDMDB/1x.webp";
const P: &str = "https://cdn.betterttv.net/emote/65cbe7dbaed093b2eaf87c65/1x";

// a real room: Okayge (7tv) and betterttv's global p! placeholder (an overlay)
fn kr_ex(w: u32) -> (App, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  let (net, asked) = Net::tap();
  let mut app = App::new(net, vec!["nl_demo1".into()], false);
  app.dpi = 1.0;
  app.res.set_scale(app.scale());
  app.resized(w as i32, 300);
  let ok = Emote { url: OKAYGE.into(), w: 28, h: 28, zero_width: false, season: None, cw: 0 };
  app.res.emotes.set(None, Provider::SevenTv, [("Okayge".into(), ok)].into());
  let p = Emote { url: P.into(), w: 28, h: 28, zero_width: true, season: None, cw: 0 };
  app.res.emotes.set(None, Provider::Bttv, [("p!".into(), p)].into());
  (app, asked)
}

fn space(app: &mut App) {
  app.key_insert(Key::Named(NamedKey::Space), Some(" "));
}

// the base picked with tab, as a person does: a picture in the box
fn okayge(app: &mut App) {
  app.line.insert("Oka");
  app.tab_complete(false);
  app.complete = None;
  assert!(app.line.text.ends_with("Okayge "), "{}", app.line.text);
}

// every picture asked for answers: Okayge a solid square of `rgb` (w×28), p! green
fn pictures(app: &mut App, asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>, w: u32) {
  for _ in 0..3 {
    app.input_dirty = true;
    app.redraw();
    while let Ok(c) = asked.try_recv() {
      let Cmd::Image(id, url, h) = c else { continue };
      let (w, rgb) = if url.contains("betterttv") { (28, [0, 255, 0]) } else { (w, [255, 0, 0]) };
      let px: Vec<u8> = (0..w * 28).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
      let img = Decoded { w, h: 28, frames: vec![Frame { rgba: px.into(), delay_ms: 0 }] };
      app.on_net(NetEvent::Image(id, h & 0xffff, Ok(img)));
    }
  }
}

#[test]
fn okayge_p_is_one_partying_okayge_in_the_box_never_the_placeholder() {
  let (mut app, mut asked) = kr_ex(520);
  okayge(&mut app);
  app.line.insert("p!");
  let open = app.input_chips();
  assert_eq!(open.len(), 1);
  assert_eq!(open[0].range, 0..6, "the word being typed is still text");
  assert!(open[0].fx.is_empty());
  space(&mut app);
  assert_eq!(app.line.text, "Okayge p! ", "the words sent are unchanged");
  let chips = app.input_chips();
  assert_eq!(chips.len(), 1, "p! is folded into Okayge, not a chip of its own");
  assert_eq!(chips[0].range, 0.."Okayge p!".len());
  assert_eq!(chips[0].layers.len(), 1, "no placeholder layer");
  assert_eq!(chips[0].fx.len(), 1);
  assert_eq!(chips[0].fx[0].1.motion(), Some(Motion::Party));
  pictures(&mut app, &mut asked, 28);
  let r = app.input_area();
  let green = |app: &App| {
    {
      (r.y..r.bottom()).flat_map(|y| (r.x..r.right()).map(move |x| (x, y))).filter(|&(x, y)| {
        let p = app.canvas.px[(y * app.canvas.w + x) as usize];
        p == 0x00ff00
      })
    }
    .count()
  };
  assert_eq!(green(&app), 0, "the placeholder is never drawn");
  assert!(app.input_next.is_some(), "a moving chip asks for its next frame");
}

#[test]
fn a_betterttv_modifier_before_the_emote_folds_forward() {
  let (mut app, _asked) = kr_ex(520);
  app.line.insert("w! ");
  okayge(&mut app);
  let chips = app.input_chips();
  assert_eq!(chips.len(), 1);
  assert_eq!(chips[0].range, 0.."w! Okayge".len());
  assert_eq!(chips[0].w, 2 * chips[0].h, "w! is twice as wide");
}

#[test]
fn tab_on_a_modifier_settles_it_and_never_completes_the_placeholder() {
  let (mut app, mut asked) = kr_ex(520);
  okayge(&mut app);
  while asked.try_recv().is_ok() {}
  app.line.insert("p!");
  app.tab_complete(false);
  assert_eq!(app.line.text, "Okayge p! ");
  assert!(app.complete.is_none(), "no cycle opens");
  let catalog = std::iter::from_fn(|| asked.try_recv().ok()).filter(|c| matches!(c, Cmd::Catalog { .. })).count();
  assert_eq!(catalog, 0, "the catalogs are not asked for p!");
  assert_eq!(app.input_chips().len(), 1);
  // a bare letter after a picture is its modifier
  app.line.set_text("Okayge p".into());
  app.line.chips.insert("Okayge".into());
  app.line.cursor = app.line.text.len();
  app.tab_complete(false);
  assert_eq!(app.line.text, "Okayge p! ");
}

#[test]
fn a_stretched_chip_stays_inside_the_box_and_the_caret_in_view() {
  let (mut app, mut asked) = kr_ex(320);
  app.line.insert("w! ");
  okayge(&mut app);
  pictures(&mut app, &mut asked, 200);
  let (r, caret) = (app.input_area(), app.ime_win.area.expect("caret"));
  assert!(caret.x >= r.x && caret.right() <= r.right(), "caret {caret:?} in {r:?}");
}

// the site's chip is `w! Kappa` / `Kappa ffzX` (hsModChipText): the box holds those very words, each modifier
// bound to the emote the chat line will bind it to, so a modifier never lands on its neighbour
#[test]
fn the_words_of_a_modifier_are_the_chips_words_and_each_binds_to_its_own_emote() {
  let (mut app, _asked) = kr_ex(520);
  app.line.insert("w! ");
  okayge(&mut app);
  assert_eq!(app.line.text, "w! Okayge ", "betterttv's word goes before its emote, as typed");
  let binds = app.line.mod_binds();
  assert_eq!(binds, vec![(0..2, 3..9)], "w! changes Okayge");
  // a second emote after it is its own
  okayge(&mut app);
  assert_eq!(app.line.text, "w! Okayge Okayge ");
  assert_eq!(app.line.mod_binds(), vec![(0..2, 3..9)], "the second Okayge is untouched");
  // frankerfacez's word follows the emote it changes
  app.line.set_text("Okayge ffzX ".into());
  app.line.chips.insert("Okayge".into());
  assert_eq!(app.line.mod_binds(), vec![(7..11, 0..6)], "ffzX changes the Okayge before it");
}

// an emoji in the box is a box as tall as an emote's, drawn centred in it, so the emoji and the emote beside it are
// one size (it was the text's 15px, half an emote, and a bigger glyph on the text's baseline grew the whole box)
#[test]
fn an_emoji_in_the_box_is_as_tall_as_an_emote_and_the_box_does_not_move() {
  let (mut app, mut asked) = kr_ex(520);
  let settle = |app: &mut App| {
    app.input_dirty = true;
    app.redraw();
    app.input_area().h
  };
  app.line.set_text("hi there".into());
  app.line.cursor = app.line.text.len();
  let plain = settle(&mut app);
  assert!(app.input_chips().is_empty(), "no emoji, no box");
  // an emoji in the middle of the words
  app.line.set_text("hi \u{1f600} there".into());
  app.line.cursor = app.line.text.len();
  let with = settle(&mut app);
  assert_eq!(with, plain, "the box is as tall with an emoji in it");
  let chips = app.input_chips();
  assert_eq!(chips.len(), 1);
  assert_eq!(chips[0].range, 3..3 + "\u{1f600}".len());
  assert_eq!(chips[0].glyph.as_deref(), Some("\u{1f600}"));
  assert_eq!((chips[0].layers.len(), chips[0].over.len()), (0, 0), "a plain emoji: no picture, nothing on it");
  assert_eq!(chips[0].w, chips[0].h, "a square");
  // the emote's own box, in the same bar
  app.line.set_text(String::new());
  app.line.cursor = 0;
  okayge(&mut app);
  pictures(&mut app, &mut asked, 28);
  let emote = app.input_chips()[0].h;
  assert_eq!(chips[0].h, emote, "the emoji is as tall as the emote");
  assert_eq!(emote, app.res.images.px(crate::ui::res::EMOTE_PX));
  // one line holding both: still the one height, the text's words in place of the boxes' words
  app.line.set_text("\u{1f600} ".into());
  app.line.cursor = app.line.text.len();
  okayge(&mut app);
  pictures(&mut app, &mut asked, 28);
  let both = app.input_chips();
  assert_eq!(both.len(), 2);
  assert_eq!(both[0].h, both[1].h, "an emoji and an emote of one line are one height");
  assert_eq!(settle(&mut app), plain, "and the box has not grown");
  // what is sent is what was typed
  assert_eq!(app.line.text, "\u{1f600} Okayge ");
}

// drawn: the emoji's colour fills about the emote's height (30px of font in a 32px slot), where it was 17px.
// only where the machine has a colour emoji font
#[test]
fn a_drawn_emoji_in_the_box_stands_as_tall_as_the_emote_slot() {
  let (mut app, _asked) = kr_ex(520);
  app.line.set_text("\u{1f600}".into());
  app.line.cursor = app.line.text.len();
  for _ in 0..2 {
    app.input_dirty = true;
    app.redraw();
  }
  let slot = app.input_chips()[0].h as i32;
  let r = app.input_area();
  let warm = |p: u32| {
    let (r, g, b) = ((p >> 16) & 255, (p >> 8) & 255, p & 255);
    r > 200 && g > 150 && b < 100
  };
  let rows: Vec<i32> = (r.y..r.bottom())
    .filter(|&y| (r.x..r.x + 200).any(|x| warm(app.canvas.px[(y * app.canvas.w + x) as usize])))
    .collect();
  if rows.is_empty() {
    let _ = std::io::Write::write_all(&mut std::io::stderr(), b"SKIPPED: no colour emoji font on this machine\n");
    return;
  }
  let ink = rows[rows.len() - 1] - rows[0] + 1;
  assert!((slot - 4..=slot + 4).contains(&ink), "the emoji is {ink}px tall in a {slot}px emote slot");
}

// a two-frame Okayge (red, then green, a minute each: the clock cannot move a test's frame): every picture asked
// for answers with it
fn two_frames(app: &mut App, asked: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
  for _ in 0..3 {
    app.input_dirty = true;
    app.redraw();
    while let Ok(c) = asked.try_recv() {
      let Cmd::Image(id, _, h) = c else { continue };
      let frame = |rgb: [u8; 3]| Frame {
        rgba: (0..28 * 28).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect::<Vec<u8>>().into(),
        delay_ms: 60_000,
      };
      let img = Decoded { w: 28, h: 28, frames: vec![frame([255, 0, 0]), frame([0, 255, 0])] };
      app.on_net(NetEvent::Image(id, h & 0xffff, Ok(img)));
    }
  }
}

// an animated emote in the box moves as it does in a chat row (the same frames off the one clock) while the
// animate emotes setting is on, and holds its first frame, asking for no more, when it is off
#[test]
fn an_animated_emote_in_the_box_moves_with_the_setting_and_holds_still_without_it() {
  let (mut app, mut asked) = kr_ex(520);
  okayge(&mut app);
  two_frames(&mut app, &mut asked);
  assert!(app.res.look.animate_emotes, "animations are on by default");
  assert!(app.input_next.is_some(), "a moving chip asks for its next frame");
  app.res.look.animate_emotes = false;
  app.input_dirty = true;
  app.redraw();
  assert!(app.input_next.is_none(), "a held chip asks for nothing");
  let r = app.input_area();
  let red = (r.y..r.bottom())
    .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
    .filter(|&(x, y)| app.canvas.px[(y * app.canvas.w + x) as usize] == 0xff0000)
    .count();
  assert!(red > 0, "the first frame is what shows");
  app.res.look.animate_emotes = true;
  app.input_dirty = true;
  app.redraw();
  assert!(app.input_next.is_some(), "and it moves again when the setting does");
}
