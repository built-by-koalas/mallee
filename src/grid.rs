//! The one grid every view holds to. Columns count from 0 at the left edge of the pane they are in
//! (the sidebar, the main area, the right sidebar); only widths change with the screen.

/// The left sidebar, the rule after it not counted.
pub const SIDEBAR: u16 = 32;
/// An icon, koala's ♣ or a project's arrow, and the name after it.
pub const ICON: u16 = 1;
pub const NAME: u16 = 3;
/// A thread's row: its arrow (or the rail it hangs from), its agent's logo, its state, its title.
pub const ARROW: u16 = 2;
pub const LOGO: u16 = 4;
pub const STATE: u16 = 6;
pub const TITLE: u16 = 8;
/// How much further in each level of subs stands.
pub const SUB: u16 = 3;

/// The main area's margin at each side.
pub const MARGIN: u16 = 2;
/// The rule under the tab line, level with the sidebar's.
pub const RULE: u16 = 1;

/// Where the main area's content starts: under the rule, after a blank row where there is height for one.
pub fn top(height: u16) -> u16 {
    RULE + 1 + u16::from(height >= 16)
}
