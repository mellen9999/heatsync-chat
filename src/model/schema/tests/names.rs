use super::super::*;

// the screen lists the pages in the extension's order, each page's sections once, and says the canon names (the
// same words as the extension and the terminal app); a changed name leaves the old one and the old command as search words
#[test]
fn the_screen_runs_page_by_page_and_section_by_section() {
  let pages = [Cat::Display, Cat::Chat, Cat::Notifs, Cat::Mod, Cat::Filters, Cat::System];
  let at = |c: Cat| pages.iter().position(|p| *p == c).unwrap();
  let mut seen: Vec<(Cat, &str)> = Vec::new();
  for d in DEFS.iter().filter(|d| d.has_row()) {
    if let Some(last) = seen.last() {
      assert!(at(last.0) <= at(d.cat), "{} sits after a later page", d.id);
    }
    if seen.last() != Some(&(d.cat, d.section)) {
      assert!(!seen.contains(&(d.cat, d.section)), "{}: section {} comes back", d.id, d.section);
      seen.push((d.cat, d.section));
    }
  }
  assert_eq!(def("language").map(|d| (d.cat, d.section)), Some((Cat::System, "language")));
  assert_eq!(def("ev_sub").map(|d| d.label), Some("gift subs"));
  assert_eq!(def("ev_redeem").map(|d| d.label), Some("channel point redeems"));
  assert!(def("ev_sub").unwrap().alias.contains("gift bombs") && def("ev_sub").unwrap().cmd == Some("/giftbombs"));
  assert!(def("ev_redeem").unwrap().alias.contains("redeems") && def("ev_redeem").unwrap().cmd == Some("/redeems"));
}
