// the screen reader's side of the app: what is announced and when (announce), the window as a tree (tree), and the
// adapters that hand that tree to the operating system's accessibility api (win)
pub mod announce;
pub mod tree;
pub mod win;
