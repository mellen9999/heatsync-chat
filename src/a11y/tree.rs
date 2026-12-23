// the window as a screen reader sees it, built from what the app holds (a pure function of a `Snapshot`, so a test can
// read the tree back). the window has: the tabs (the main window only), the chat as a log of rows (each a focusable
// item: who said it and what), the message box with what is typed in it, and one quiet live region whose name is the
// next announcement (accessibility apis speak a live node when its name changes, polite = after the current speech)
use accesskit::{Action, Live, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};

pub const ROOT: NodeId = NodeId(1);
pub const TABS: NodeId = NodeId(2);
pub const LOG: NodeId = NodeId(3);
pub const COMPOSER: NodeId = NodeId(4);
pub const SAID: NodeId = NodeId(5);
const TAB0: u64 = 1_000;
const ROW0: u64 = 1_000_000;
// a line's seq can be zero or below (older lines slotted in before the first): shifted up so every one is its own id
const SEQ0: i64 = 1 << 40;
// rows handed to the reader: the newest ones. the rest of the scrollback is still there to move through on screen
pub const ROWS: usize = 60;

pub fn tab_id(i: usize) -> NodeId {
  NodeId(TAB0 + i as u64)
}

pub fn row_id(seq: i64) -> NodeId {
  NodeId(ROW0 + seq.saturating_add(SEQ0).clamp(0, 2 * SEQ0) as u64)
}

// what a node id the reader sent back names
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Target {
  Tab(usize),
  Row(i64),
  Composer,
  Log,
}

pub fn target(id: NodeId) -> Option<Target> {
  match id {
    COMPOSER => Some(Target::Composer),
    LOG => Some(Target::Log),
    NodeId(n) if (TAB0..ROW0).contains(&n) => Some(Target::Tab((n - TAB0) as usize)),
    NodeId(n) if n >= ROW0 => Some(Target::Row((n - ROW0) as i64 - SEQ0)),
    _ => None,
  }
}

pub struct Snapshot {
  pub title: String,
  // every tab the window shows (the main window; a popped-out one has none): name, and whether it is the open one
  pub tabs: Vec<(String, bool)>,
  pub log: String,
  // the newest lines, oldest first: their seq and the words a reader says for each
  pub rows: Vec<(i64, String)>,
  pub box_label: String,
  pub typed: String,
  // the next announcement ("" = none yet)
  pub said: String,
  pub focus: Option<Target>,
}

pub fn build(s: &Snapshot) -> TreeUpdate {
  let mut nodes: Vec<(NodeId, Node)> = Vec::with_capacity(s.rows.len() + s.tabs.len() + 6);
  let mut kids = Vec::with_capacity(4);

  if !s.tabs.is_empty() {
    let mut list = Node::new(Role::TabList);
    let mut ids = Vec::with_capacity(s.tabs.len());
    for (i, (name, open)) in s.tabs.iter().enumerate() {
      let mut tab = Node::new(Role::Tab);
      tab.set_label(name.as_str());
      tab.set_selected(*open);
      tab.add_action(Action::Click);
      tab.add_action(Action::Focus);
      nodes.push((tab_id(i), tab));
      ids.push(tab_id(i));
    }
    list.set_children(ids);
    nodes.push((TABS, list));
    kids.push(TABS);
  }

  let mut log = Node::new(Role::Log);
  log.set_label(s.log.as_str());
  log.set_live(Live::Off);
  // a platform adapter panics on a node listed twice: whatever the app hands over, each id is listed once
  let mut seen = std::collections::HashSet::with_capacity(s.rows.len());
  let mut rows = Vec::with_capacity(s.rows.len());
  for (seq, words) in &s.rows {
    if !seen.insert(row_id(*seq)) {
      continue;
    }
    let mut row = Node::new(Role::ListItem);
    row.set_label(words.as_str());
    row.add_action(Action::Focus);
    nodes.push((row_id(*seq), row));
    rows.push(row_id(*seq));
  }
  log.set_children(rows);
  nodes.push((LOG, log));
  kids.push(LOG);

  let mut input = Node::new(Role::MultilineTextInput);
  input.set_label(s.box_label.as_str());
  input.set_value(s.typed.as_str());
  input.add_action(Action::Focus);
  nodes.push((COMPOSER, input));
  kids.push(COMPOSER);

  let mut said = Node::new(Role::Label);
  // a label's name is its value: the live node's name is what the reader is told when it changes
  said.set_value(s.said.as_str());
  said.set_live(Live::Polite);
  said.set_live_atomic();
  nodes.push((SAID, said));
  kids.push(SAID);

  let mut root = Node::new(Role::Window);
  root.set_label(s.title.as_str());
  root.set_children(kids);
  nodes.push((ROOT, root));

  let has = |id: NodeId| nodes.iter().any(|n| n.0 == id);
  let focus = match s.focus {
    Some(Target::Tab(i)) if has(tab_id(i)) => tab_id(i),
    Some(Target::Row(q)) if has(row_id(q)) => row_id(q),
    Some(Target::Log) => LOG,
    _ => COMPOSER,
  };
  let mut info = TreeInfo::new(ROOT);
  info.toolkit_name = Some("heatsync-chat".into());
  TreeUpdate { nodes, tree: Some(info), tree_id: TreeId::ROOT, focus }
}

// the words a reader says for one chat line: what is above the name (a sub, a raid), who, and what they said
pub fn say(system: Option<&str>, nick: &str, body: &str, said_by_a_person: bool) -> String {
  let mut out = String::new();
  if let Some(sys) = system.filter(|s| !s.trim().is_empty()) {
    out.push_str(sys.trim());
    out.push_str(". ");
  }
  match (said_by_a_person && !nick.is_empty(), body.trim()) {
    (true, "") => out.push_str(nick),
    (true, b) => {
      out.push_str(nick);
      out.push_str(": ");
      out.push_str(b);
    }
    (false, b) => out.push_str(b),
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn snap() -> Snapshot {
    Snapshot {
      title: "heatsync chat".into(),
      tabs: vec![("forsen".into(), true), ("xqc".into(), false)],
      log: "forsen".into(),
      rows: vec![(7, "ann: hello".into()), (8, "bob: hi ann".into())],
      box_label: "message".into(),
      typed: "draft".into(),
      said: "ann: hello".into(),
      focus: None,
    }
  }

  fn find(u: &TreeUpdate, id: NodeId) -> &Node {
    &u.nodes.iter().find(|n| n.0 == id).unwrap_or_else(|| panic!("no node {id:?}")).1
  }

  #[test]
  fn the_window_has_tabs_a_log_of_named_rows_a_box_and_a_polite_voice() {
    let u = build(&snap());
    assert_eq!(find(&u, ROOT).role(), Role::Window);
    assert_eq!(find(&u, ROOT).children(), [TABS, LOG, COMPOSER, SAID]);
    assert_eq!(find(&u, TABS).role(), Role::TabList);
    assert_eq!(find(&u, tab_id(0)).label(), Some("forsen"));
    assert_eq!(find(&u, tab_id(0)).is_selected(), Some(true));
    assert_eq!(find(&u, tab_id(1)).is_selected(), Some(false));
    let log = find(&u, LOG);
    assert_eq!((log.role(), log.label(), log.live()), (Role::Log, Some("forsen"), Some(Live::Off)));
    assert_eq!(log.children(), [row_id(7), row_id(8)]);
    let row = find(&u, row_id(8));
    assert_eq!((row.role(), row.label()), (Role::ListItem, Some("bob: hi ann")));
    assert!(row.supports_action(Action::Focus), "a row can take the reader's focus");
    let b = find(&u, COMPOSER);
    assert_eq!((b.label(), b.value()), (Some("message"), Some("draft")));
    let said = find(&u, SAID);
    assert_eq!((said.live(), said.value()), (Some(Live::Polite), Some("ann: hello")));
    assert_eq!(u.tree.as_ref().map(|t| t.root), Some(ROOT));
  }

  #[test]
  fn a_popped_window_has_no_tab_list_and_every_node_hangs_off_the_root() {
    let mut s = snap();
    s.tabs.clear();
    let u = build(&s);
    assert_eq!(find(&u, ROOT).children(), [LOG, COMPOSER, SAID]);
    // every node but the root is somebody's child
    let kids: std::collections::HashSet<NodeId> = u.nodes.iter().flat_map(|n| n.1.children().iter().copied()).collect();
    for (id, _) in &u.nodes {
      assert!(*id == ROOT || kids.contains(id), "{id:?} hangs from nothing");
    }
  }

  #[test]
  fn focus_is_the_box_unless_it_names_something_that_is_there() {
    let mut s = snap();
    assert_eq!(build(&s).focus, COMPOSER);
    s.focus = Some(Target::Row(8));
    assert_eq!(build(&s).focus, row_id(8));
    s.focus = Some(Target::Row(99));
    assert_eq!(build(&s).focus, COMPOSER, "a line that scrolled away is not focused");
    s.focus = Some(Target::Tab(1));
    assert_eq!(build(&s).focus, tab_id(1));
  }

  // what broke on a real reader: lines slotted in before the first have a seq of zero and below, and two nodes with
  // one id made the platform adapter panic and the app with it
  #[test]
  fn lines_numbered_zero_and_below_each_get_an_id_and_a_repeat_is_listed_once() {
    let mut s = snap();
    s.rows = vec![(-2, "a".into()), (-1, "b".into()), (0, "c".into()), (1, "d".into()), (1, "d again".into())];
    let u = build(&s);
    let ids: Vec<NodeId> = find(&u, LOG).children().to_vec();
    assert_eq!(ids.len(), 4, "five lines, one of them a repeat");
    assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 4);
    assert_eq!(target(row_id(-2)), Some(Target::Row(-2)));
    assert_eq!(target(row_id(0)), Some(Target::Row(0)));
    assert_eq!(find(&u, row_id(1)).label(), Some("d"));
  }

  #[test]
  fn a_node_id_names_what_it_was_built_from() {
    assert_eq!(target(tab_id(3)), Some(Target::Tab(3)));
    assert_eq!(target(row_id(42)), Some(Target::Row(42)));
    assert_eq!(target(COMPOSER), Some(Target::Composer));
    assert_eq!(target(SAID), None);
  }

  #[test]
  fn a_line_reads_as_who_said_what_with_the_event_text_first() {
    assert_eq!(say(None, "ann", "hello", true), "ann: hello");
    assert_eq!(say(Some("ann subscribed"), "ann", "so good", true), "ann subscribed. ann: so good");
    assert_eq!(say(None, "", "stream went live", false), "stream went live");
    assert_eq!(say(None, "ann", "", true), "ann");
  }
}
