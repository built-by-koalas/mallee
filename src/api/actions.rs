//! Ordered actions for both clients. Resolve a press again against current settings before applying it.
use super::{
    Backend, Reply, Result, ThreadKey,
    panes::{self, Page, Tab},
    side, stamp,
};
use crate::keys::Keys;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Where {
    pub checkout: String,
    pub thread: Option<ThreadKey>,
    pub tab: Option<Tab>,
    pub sides: u8,
    pub room: Option<panes::Room>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Menu {
    Space,
    Q,
    None,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    Everything,
    Prompt,
    Code,
    Review,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FocusChoice {
    pub mode: Focus,
    pub name: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Action {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<FocusChoice>,
    pub id: String,
    pub name: String,
    pub group: String,
    pub menu: Menu,
    pub key: String,
    pub leader: String,
    pub aliases: Vec<String>,
    pub blocked: Option<String>,
    pub screen: bool,
    pub target: Option<String>,
}

// Group, keys.toml action and visible name. No shortcuts are assigned here.
const WORKSPACE: &[(&str, &str, &str)] = &[
    ("Go to", "inbox", "Inbox"),
    ("Go to", "review", "Review"),
    ("Go to", "conversations", "Threads by state"),
    ("Go to", "projects", "Threads by project"),
    ("Go to", "worktrees", "Worktrees"),
    ("Go to", "jobs", "Jobs, servers"),
    ("Go to", "agents", "Agents, memory"),
    ("Show", "sidebar", "Sidebar"),
    ("Show", "right-sidebar", "Right side"),
    ("Show", "zoom", "Zoom this pane"),
    ("Show", "focus", "Focus on"),
    ("Show", "tools", "Tool calls"),
    ("Show", "thinking", "Thinking"),
    ("Show", "usage", "Usage"),
    ("Show", "popups", "Popups"),
    ("Agent", "agent", "Model"),
    ("Agent", "agent-commands", "Commands"),
    ("Agent", "shell", "Shell"),
    ("Agent", "terminal", "Its terminal"),
    ("Agent", "queue", "Queue"),
    ("Agent", "recover", "Old draft"),
    ("Agent", "new-worktree", "New worktree"),
    ("Agent", "stack", "Branch stack"),
    ("More", "find", "Find anything"),
    ("More", "notice", "Open the notice"),
    ("More", "enter-sidebar", "Go to the sidebar"),
    ("More", "focus-tree", "This worktree"),
    ("More", "layout", "Settings"),
    ("More", "shortcuts", "All keys"),
];
const PANES: &[(&str, &str, &str)] = &[
    ("Go to", "left", "Pane left"),
    ("Go to", "down", "Pane below"),
    ("Go to", "up", "Pane above"),
    ("Go to", "right", "Pane right"),
    ("Go to", "next-pane", "Next pane"),
    ("Go to", "next-tab", "Next tab"),
    ("Go to", "previous-tab", "Previous tab"),
    ("Go to", "notice", "The notice"),
    ("Go to", "number", "Tab by number"),
    ("Go to", "last-tab", "Last tab"),
    ("Go to", "enter-sidebar", "Sidebar"),
    ("Panes", "split-right", "Split beside"),
    ("Panes", "split-down", "Split below"),
    ("Panes", "zoom", "Zoom"),
    ("Panes", "focus", "Focus on"),
    ("Panes", "sidebar", "Sidebar on, off"),
    ("Tabs", "new-tab", "New tab"),
    ("Tabs", "close-document", "Close tab"),
    ("Tabs", "split-terminal", "Shell"),
    ("Tabs", "commands", "Find"),
];
const OTHER_Z: &[(&str, &str, &str)] = &[
    ("Do", "reconnect", "Reconnect"),
    ("Do", "turn-stats", "Turn stats"),
    ("Do", "stop-all", "Stop all agents"),
    ("Menus", "commands", "Commands"),
    ("Do", "mode", "Switch Chat / Canvas"),
    ("Do", "browser", "Open in the browser"),
];
const OTHER_Q: &[(&str, &str, &str)] = &[
    ("Do", "new-shell", "New shell tab"),
    ("Move", "browse-files", "Browse files"),
    ("Move", "focus-tree", "This worktree"),
    ("Move", "worktrees", "Worktrees"),
    ("Move", "terminal", "Agent terminal"),
    ("Move", "read", "Read thread"),
    ("Menus", "all-documents", "New tab"),
    ("Menus", "shortcuts", "All keys"),
];

pub(crate) fn help(chords: &crate::keys::Chords, panes: bool) -> Vec<(&'static str, String)> {
    let (menu, other) = if panes { (PANES, OTHER_Q) } else { (WORKSPACE, OTHER_Z) };
    menu.iter()
        .chain(other)
        .map(|&(_, action, name)| {
            let names = if action == "number" { "1–9".to_string() } else { chords.names(action).join(" / ") };
            (name, names)
        })
        .collect()
}

fn page(id: &str) -> Option<Page> {
    Some(match id {
        "workspace.inbox" => Page::Inbox,
        "workspace.review" => Page::Changes,
        "workspace.usage" => Page::Usage,
        "workspace.worktrees" => Page::Worktrees,
        "workspace.jobs" => Page::Jobs,
        "workspace.agents" => Page::Agents,
        _ => return None,
    })
}
fn catalog(at: &Where, keys: &Keys, git: bool) -> Result<Vec<Action>> {
    let mut out = Vec::new();
    for (menu, prefix, chords, items) in [
        (Menu::Space, "workspace", &keys.workspace, WORKSPACE),
        (Menu::Q, "pane", &keys.panes, PANES),
        (Menu::None, "workspace", &keys.workspace, OTHER_Z),
        (Menu::None, "pane", &keys.panes, OTHER_Q),
    ] {
        let leader = if prefix == "workspace" {
            keys.shown("ctrl-z")
        } else {
            keys.pane_prefix().map(crate::keys::label).unwrap_or_default()
        };
        for &(group, action, name) in items {
            let id = format!("{}.{}", prefix, action.replace('-', "_"));
            let mut bindings = if action == "number" { vec!["1–9".to_string()] } else { chords.names(action) };
            if matches!(action, "left" | "right" | "up" | "down") {
                bindings.reverse()
            }
            if menu == Menu::None {
                for key in &mut bindings {
                    *key = format!("{leader} {key}")
                }
            }
            let mut bindings = bindings.into_iter();
            let key = bindings.next().unwrap_or_default();
            let blocked = match action {
                "review" | "worktrees" | "new-worktree" | "stack" | "focus-tree" if !git => {
                    Some("This folder isn’t a Git repository.")
                }
                "split-right" | "split-down" if at.room.is_none() && at.sides < 2 => {
                    Some("No room for two here. Make the window wider.")
                }
                "split-right" | "split-down" | "zoom" | "close-document" if at.tab.is_none() => Some("Open a tab first."),
                "terminal" | "queue" | "agent-commands" | "recover" | "reconnect" if at.thread.is_none() => {
                    Some("Open a conversation first.")
                }
                _ if key.is_empty() || leader.is_empty() => Some("This key is turned off."),
                _ => None,
            };
            let target = if matches!(action, "close-document" | "split-right" | "split-down") {
                at.tab.as_ref().map(stamp).transpose()?
            } else {
                None
            };
            let screen = page(&id).is_none()
                && !matches!(
                    id.as_str(),
                    "workspace.conversations" | "workspace.projects" | "workspace.right_sidebar" | "pane.close_document"
                );
            let choices = if action == "focus" {
                [
                    (Focus::Everything, "Everything", "Agents and whatever is open beside them"),
                    (Focus::Prompt, "Prompt", "Only the conversation"),
                    (Focus::Code, "Code", "Only the terminal, with a line to the agent"),
                    (Focus::Review, "Review", "nvim on what changed, file by file"),
                ]
                .into_iter()
                .map(|(mode, name, note)| FocusChoice {
                    mode,
                    name: name.into(),
                    note: note.into(),
                })
                .collect()
            } else {
                Vec::new()
            };
            out.push(Action {
                choices,
                id,
                name: name.into(),
                group: group.into(),
                menu,
                key,
                leader: leader.clone(),
                aliases: bindings.collect(),
                blocked: blocked.map(String::from),
                screen,
                target,
            });
        }
    }
    // Keep the original lowercase shortcut and respect a custom binding on V.
    if !out.iter().any(|a| a.menu == Menu::Space && (a.key == "V" || a.aliases.iter().any(|k| k == "V")))
        && let Some(review) = out.iter_mut().find(|a| a.id == "workspace.review" && a.key == "v") {
        review.aliases.push("V".into());
    }
    Ok(out)
}
impl Backend {
    pub fn actions(&mut self, at: &Where) -> Result<Vec<Action>> {
        if !matches!(at.sides, 1 | 2) {
            return Err("Expected one or two sides.".into());
        }
        if at.thread.as_ref().is_some_and(|t| t.cwd != at.checkout) {
            return Err("Choose a thread in this checkout.".into());
        }
        // Use the same checkout and feature checks as pane writes.
        let (panes, _) = self.panes(&at.checkout, None)?;
        let git = at.checkout != "koala" && crate::notes::repo_dir_in(Path::new(&at.checkout)).is_some();
        let mut list = catalog(at, &Keys::read().0, git)?;
        if let Some(mode) = list.iter_mut().find(|a| a.id == "workspace.mode") {
            mode.screen = false;
            mode.target = Some(if crate::web::current_layout()["mode"] == "chat" { "canvas" } else { "chat" }.into());
        }
        if let Some(right) = list.iter_mut().find(|a| a.id == "workspace.right_sidebar") {
            right.target = Some(if panes.right_open { "closed" } else { "open" }.into());
        }
        if let (Some(tab), Some(room)) = (&at.tab, at.room) {
            for a in &mut list {
                let split = match a.id.as_str() {
                    "pane.split_right" => panes::Split::Beside,
                    "pane.split_down" => panes::Split::Below,
                    _ => continue,
                };
                a.screen = false;
                if a.blocked.is_none() {
                    a.blocked = panes.can_split(tab, split, room).err()
                }
            }
        }
        Ok(list)
    }
    pub fn perform(&mut self, at: &Where, id: &str, target: Option<&str>) -> Result<Reply> {
        let action = self.actions(at)?.into_iter().find(|a| a.id == id).ok_or("Unknown action.")?;
        if action.screen {
            return Err("This is done in the client.".into());
        }
        if let Some(reason) = action.blocked {
            return Err(reason);
        }
        if action.target.as_deref() != target {
            return Err(
                if id == "pane.close_document" { "Choose the tab to close." } else { "The layout changed. Try again." }.into()
            );
        }
        let change = match id {
            "workspace.conversations" | "workspace.projects" => {
                let group = if id == "workspace.projects" { side::Group::Project } else { side::Group::State };
                side::set(Some(group), None)?;
                return Ok(Reply::Side(self.side(group)?));
            }
            "workspace.mode" => {
                let mode = target.ok_or("Choose Canvas or Chat.")?;
                let (panes, stale) = self.panes(&at.checkout, None)?;
                super::workspace::Action::SaveLayout { settings: [("mode".into(), mode.into())].into() }.execute(&self.root)?;
                return Ok(Reply::Panes { panes, stale });
            }
            "workspace.right_sidebar" => panes::Action::Right { open: target == Some("open") },
            "pane.split_right" | "pane.split_down" => panes::Action::Split {
                tab: at.tab.clone().ok_or("Choose a tab.")?,
                split: if id == "pane.split_right" { panes::Split::Beside } else { panes::Split::Below },
                room: at.room.ok_or("Send the available pane size.")?,
            },
            "pane.close_document" => panes::Action::Close { tab: at.tab.clone().ok_or("Choose a tab.")? },
            _ => panes::Action::Open { tab: Tab::Page { page: page(id).ok_or("Unknown page.")? } },
        };
        Ok(Reply::Panes { panes: self.pane_action(&at.checkout, change)?, stale: false })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menus_are_ordered_unique_and_follow_remaps() {
        let at = Where { checkout: "/shop".into(), thread: None, tab: None, sides: 1, room: None };
        let (keys, errors) = Keys::configured("", true);
        assert!(errors.is_empty());
        let actions = catalog(&at, &keys, false).unwrap();
        assert!(actions.iter().any(|a| a.id == "workspace.review" && a.aliases.iter().any(|k| k == "V")));
        for (menu, expected) in [
            (Menu::Space, "x v l p w j g b i z F t h % u a / $ o q d n s Space Enter e f , ?"),
            (Menu::Q, "h j k l o n p a 1–9 ; e | - z F b c X T :"),
        ] {
            let mut seen = std::collections::HashSet::new();
            let mut order = Vec::new();
            for a in actions.iter().filter(|a| a.menu == menu) {
                order.push(a.key.as_str());
                for key in std::iter::once(&a.key).chain(&a.aliases) {
                    assert!(seen.insert(key), "{key}")
                }
            }
            assert_eq!(order.join(" "), expected);
        }
        for id in ["workspace.new_worktree", "workspace.stack", "pane.split_right"] {
            assert!(actions.iter().find(|a| a.id == id).unwrap().blocked.is_some())
        }
        let (keys, errors) = Keys::configured("[workspace]\ninbox='J'", true);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(catalog(&at, &keys, true).unwrap()[0].key, "J");
        assert!(!Keys::configured("[workspace]\ninbox='F'", true).1.is_empty());
    }
}
