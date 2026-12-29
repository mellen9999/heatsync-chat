// the edit panel's rows under the fields, like the ext's: show and send to (a letter per platform) on a tab that
// merges platforms, move, mute, a subscribe link per platform. each acts at once and the panel stays open
use super::*;
use crate::model::chan::{Ctl, Stop};
use winit::keyboard::{Key, NamedKey};

fn app_of(tabs: &[&str]) -> App {
  let _ = std::fs::remove_dir_all(store::folder());
  let (net, _rx) = Net::tap();
  let mut a = App::new(net, tabs.iter().map(|t| (*t).into()).collect(), false);
  a.dpi = 1.0;
  a.res.set_scale(a.scale());
  a.resized(720, 500);
  a
}

fn at(a: &App, name: &str) -> usize {
  a.tabs.iter().position(|t| &*t.name == name).expect(name)
}

fn rows(a: &App) -> Vec<(String, Vec<String>)> {
  let f = a.form.as_ref().expect("the panel is open");
  f.ctls.iter().map(|r| (r.label.clone(), r.items.iter().map(|i| i.text.clone()).collect())).collect()
}

// walk to a control by its row's label and its text, press enter
fn press(a: &mut App, label: &str, text: &str) {
  let f = a.form.as_mut().unwrap();
  let mut n = 0;
  let mut found = None;
  for r in &f.ctls {
    for it in &r.items {
      if r.label == label && it.text == text {
        found = Some(n);
      }
      n += 1;
    }
  }
  f.go(Stop::Ctl(found.unwrap_or_else(|| panic!("{label}/{text} in the rows"))));
  a.form_key(Key::Named(NamedKey::Enter), None);
}

#[test]
fn a_merged_tab_has_the_ext_rows_in_the_ext_order() {
  let mut a = app_of(&["fo_one kick:x_q", "po_demo1"]);
  a.open_form(Some(at(&a, "fo_one")));
  let r = rows(&a);
  let labels: Vec<&str> = r.iter().map(|r| r.0.as_str()).collect();
  assert_eq!(labels, ["show", "send to", "move", "go-live toast", "mute sound and alerts here", ""], "{r:?}");
  assert_eq!(r[0].1, ["T", "K"], "both showing: bright capitals");
  assert_eq!(r[2].1, ["move right"], "the first tab has nowhere to go left");
  assert_eq!(r[3].1, ["default"]);
  assert_eq!(r[4].1, ["off"]);
  assert_eq!(r[5].1, ["sub — twitch", "sub — kick"]);
}

#[test]
fn a_one_platform_tab_has_no_show_or_send_rows_and_a_tab_with_extras_has_no_send_row() {
  let mut a = app_of(&["po_demo1", "fo_one kick:x_q +b"]);
  a.open_form(Some(at(&a, "po_demo1")));
  let one: Vec<String> = rows(&a).into_iter().map(|r| r.0).collect();
  assert_eq!(one, ["move", "go-live toast", "mute sound and alerts here", ""]);
  a.open_form(Some(at(&a, "fo_one")));
  let l: Vec<String> = rows(&a).into_iter().map(|r| r.0).collect();
  assert!(
    l.contains(&"show".to_string()) && !l.contains(&"send to".to_string()),
    "the strip picks send channels: {l:?}"
  );
}

#[test]
fn show_flips_in_place_and_the_panel_stays_open() {
  let mut a = app_of(&["fo_one kick:x_q", "po_demo1"]);
  let i = at(&a, "fo_one");
  a.open_form(Some(i));
  press(&mut a, "show", "K");
  assert!(a.form.is_some(), "the panel stays open");
  assert_ne!(a.tab_hides(i) & crate::model::platfilter::bit(Platform::Kick), 0, "kick is hidden now");
  assert_eq!(rows(&a)[0].1, ["T", "k"], "kick reads lower case, dim");
  assert!(!a.form.as_ref().unwrap().ctl(1).unwrap().on);
  press(&mut a, "show", "k");
  assert_eq!(a.tab_hides(i), 0);
  // twitch last showing: the last one cannot go
  press(&mut a, "show", "K");
  press(&mut a, "show", "T");
  assert_eq!(rows(&a)[0].1, ["T", "k"], "twitch stays");
}

#[test]
fn send_to_flips_in_place_and_never_drops_the_last_channel() {
  let mut a = app_of(&["fo_one kick:x_q", "po_demo1"]);
  let i = at(&a, "fo_one");
  a.open_form(Some(i));
  let before = rows(&a)[1].1.clone();
  assert_eq!(
    before.iter().filter(|t| t.chars().all(char::is_uppercase)).count(),
    1,
    "one channel until you choose more: {before:?}"
  );
  let off = before.iter().find(|t| t.chars().all(char::is_lowercase)).unwrap().clone();
  press(&mut a, "send to", &off);
  assert!(rows(&a)[1].1.iter().all(|t| t.chars().all(char::is_uppercase)), "both on now");
  press(&mut a, "send to", "T");
  press(&mut a, "send to", "K");
  assert_eq!(rows(&a)[1].1.iter().filter(|t| t.chars().all(char::is_uppercase)).count(), 1, "never the last one out");
  assert!(a.form.is_some());
}

#[test]
fn move_and_mute_act_at_once() {
  let mut a = app_of(&["fo_one", "x_q", "po_demo1"]);
  let (x, order) = (at(&a, "x_q"), |a: &App| {
    a.tabs.iter().filter(|t| t.kind == Kind::Chat).map(|t| t.name.to_string()).collect::<Vec<_>>()
  });
  a.open_form(Some(x));
  press(&mut a, "move", "move left");
  assert_eq!(order(&a), ["x_q", "fo_one", "po_demo1"]);
  assert!(a.form.is_some() && a.form_tab() == Some(at(&a, "x_q")), "the panel follows its tab");
  let r = rows(&a);
  assert_eq!(r.iter().find(|r| r.0 == "move").unwrap().1, ["move right"], "at the start now: no left");
  press(&mut a, "mute sound and alerts here", "off");
  assert!(a.pings.muted(Platform::Twitch, "x_q"));
  assert_eq!(rows(&a).iter().find(|r| r.0.starts_with("mute")).unwrap().1, ["on"]);
  press(&mut a, "mute sound and alerts here", "on");
  assert!(!a.pings.muted(Platform::Twitch, "x_q"));
}

#[test]
fn sub_links_are_the_platforms_subscribe_pages() {
  let mut a = app_of(&["fo_one kick:x_q +yt:@yyy"]);
  a.open_form(Some(at(&a, "fo_one")));
  let r = rows(&a);
  assert_eq!(r.last().unwrap().1, ["sub — twitch", "sub — kick", "sub — youtube"]);
  let f = a.form.as_ref().unwrap();
  let subs: Vec<Ctl> = f.ctls.last().unwrap().items.iter().map(|i| i.ctl).collect();
  assert_eq!(subs, [Ctl::Sub(Platform::Twitch), Ctl::Sub(Platform::Kick), Ctl::Sub(Platform::Youtube)]);
}

#[test]
fn the_panel_draws_every_control_inside_itself_in_a_narrow_window_too() {
  for w in [720, 420, 300] {
    let mut a = app_of(&["fo_one kick:x_q +yt:@yyy"]);
    a.resized(w, 700);
    a.open_form(Some(at(&a, "fo_one")));
    a.redraw();
    let g = a.form_geo();
    assert!(!g.ctls.is_empty());
    for r in &g.ctls {
      assert!(
        r.x >= g.panel.x && r.right() <= g.panel.right() && r.bottom() <= g.panel.bottom(),
        "{w}: {r:?} in {:?}",
        g.panel
      );
    }
    for (i, r) in g.ctls.iter().enumerate() {
      assert!(g.ctls[i + 1..].iter().all(|o| o.intersect(*r).w * o.intersect(*r).h == 0), "{w}: controls overlap");
    }
    assert!(g.ctls.iter().all(|c| c.bottom() <= g.err.1), "the error line comes under the controls");
  }
}
