use crate::tabs::Tab;
use mallee::{
    alone::{self, Change, ChangedFile},
    notes,
    places::Worktree,
    review::Reviews,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Files,
    Changes,
    Review,
    Notes,
}

impl Section {
    pub fn name(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Changes => "Changes",
            Self::Review => "Review",
            Self::Notes => "Notes",
        }
    }
}

/// Changes' two groups: what is not committed yet, then the branch's commits since its base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Uncommitted,
    Branch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Folder(PathBuf, bool),
    File(PathBuf, Option<Change>),
    Changed(ChangedFile, Group),
    /// A group's count line, from the rows of that group.
    Count(Group),
    Finding { id: String, title: String, file: String, line: u64, state: String, severity: String, outdated: bool },
    Note { slug: String, title: String },
    /// A stop on the review's reading path, `n` from zero.
    Stop { n: usize, why: String, file: String, line: u64, read: bool },
    /// A group's heading among the review's rows, and the agent it is by.
    Heading { text: String, by: String },
    /// What must hold before merging, and what was judged of it (pass, warn, fail; empty when not yet).
    Gate { name: String, state: String, note: String },
}

impl Entry {
    pub fn description(&self) -> String {
        match self {
            Self::Folder(path, _) | Self::File(path, _) => path.display().to_string(),
            Self::Changed(f, _) => format!("{} +{} −{}", f.path.display(), f.added, f.deleted),
            Self::Count(Group::Uncommitted) => "Uncommitted".into(),
            Self::Count(Group::Branch) => "Committed".into(),
            Self::Finding { title, file, line, state, severity, outdated, .. } => {
                format!("{title} {file}:{line} {state} {severity}{}", if *outdated { " outdated" } else { "" })
            }
            Self::Note { slug, title } => format!("{title} {slug}"),
            Self::Stop { why, file, line, .. } => format!("{why} {file}:{line}"),
            Self::Heading { text, by } => format!("{text} {by}"),
            Self::Gate { name, state, note } => format!("{name} {state} {note}"),
        }
    }

    /// A row that only says something: a click or Enter does nothing on it.
    pub fn still(&self) -> bool {
        matches!(self, Self::Heading { .. } | Self::Gate { .. } | Self::Count(_))
    }

    /// The tab a click opens, its paths under the checkout at `root`. None for a folder, or a row the Review tab shows.
    pub fn tab(&self, root: &Path) -> Option<Tab> {
        match self {
            Self::Folder(..) => None,
            Self::File(path, _) => Some(Tab::File(root.join(path))),
            Self::Changed(f, Group::Branch) => Some(Tab::Committed(root.join(&f.path))),
            Self::Changed(f, Group::Uncommitted) => Some(Tab::Uncommitted(root.join(&f.path))),
            Self::Note { slug, .. } => Some(Tab::Note(slug.clone())),
            Self::Stop { .. } | Self::Finding { .. } | Self::Heading { .. } | Self::Gate { .. } | Self::Count(_) => None,
        }
    }
}

/// One section as read.
#[derive(Default)]
pub(super) struct Listing {
    pub entries: Vec<Entry>,
    /// Files' change marks, kept to mark a folder's rows when it is opened.
    pub marks: HashMap<PathBuf, Change>,
    /// Review's open findings, as mallee-review counts them.
    pub open: u64,
    /// The stops on Review's reading path.
    pub stops: usize,
}

/// The rows that fit `query`. A group's count line stays while any of its files does.
pub(super) fn filter(entries: &[Entry], query: &str) -> Vec<usize> {
    let fits: Vec<bool> = entries.iter().map(|e| mallee::fits(query, &e.description())).collect();
    (0..entries.len()).filter(|&i| match entries[i] {
        Entry::Count(group) => entries.iter().zip(&fits).any(|(e, &fit)| fit && matches!(e, Entry::Changed(_, g) if *g == group)),
        _ => fits[i],
    }).collect()
}

/// Lines added and deleted across all of Changes' rows. The status bar shows the same totals.
pub(super) fn totals<'a>(files: impl IntoIterator<Item = &'a ChangedFile>) -> (u64, u64) {
    files.into_iter().fold((0, 0), |(a, d), f| (a + f.added, d + f.deleted))
}

/// A Changes group's count line from its own rows: the file count and line totals, a zero count
/// left out. None when nothing changed in it.
pub(super) fn summary(entries: &[Entry], group: Group) -> Option<(String, Option<String>, Option<String>)> {
    let files: Vec<_> = entries.iter().filter_map(|e| match e {
        Entry::Changed(f, g) if *g == group => Some(f),
        _ => None,
    }).collect();
    let (added, deleted) = totals(files.iter().copied());
    let files = files.len();
    if files == 0 {
        return None;
    }
    let noun = if files == 1 { "file" } else { "files" };
    let dot = if added + deleted > 0 { " ·" } else { "" };
    Some((format!("{files} {noun}{dot}"), (added > 0).then(|| format!("+{added}")), (deleted > 0).then(|| format!("−{deleted}"))))
}

/// Where the rows inside the folder at `at` end.
pub(super) fn folder_end(entries: &[Entry], at: usize) -> usize {
    let Some(Entry::Folder(folder, _)) = entries.get(at) else { return at + 1 };
    let inside = |e: &&Entry| matches!(e, Entry::Folder(p, _) | Entry::File(p, _) if p.starts_with(folder));
    at + 1 + entries[at + 1..].iter().take_while(inside).count()
}

/// The rows below `dir`, a folder in `expanded` followed by its own.
pub(super) fn tree_rows(
    root: &Path, dir: &Path, expanded: &HashSet<PathBuf>, marks: &HashMap<PathBuf, Change>,
) -> Result<Vec<Entry>, String> {
    let mut rows = vec![];
    let mut pending = alone::checkout_children(root, dir)?;
    pending.reverse();
    while let Some((path, folder)) = pending.pop() {
        let mark = marks.get(&path).copied();
        if folder {
            if expanded.contains(&path) {
                pending.extend(alone::checkout_children(root, &path)?.into_iter().rev());
            }
            rows.push(Entry::Folder(path, mark.is_some()));
        } else {
            rows.push(Entry::File(path, mark));
        }
    }
    Ok(rows)
}

pub(super) fn read(
    tree: &Worktree, section: Section, expanded: &HashSet<PathBuf>, searching: bool,
) -> Result<Listing, String> {
    let root = Path::new(&tree.path);
    match section {
        Section::Files => {
            let mut marks = HashMap::new();
            let edits = alone::checkout_edits(root).unwrap_or_default();
            for change in alone::checkout_changes(tree).unwrap_or_default().into_iter().chain(edits) {
                for dir in change.path.ancestors().skip(1) {
                    marks.insert(dir.to_owned(), Change::Modified);
                }
                // The later edit says what the file is now, but one the branch added stays added while edited.
                let mark = marks.entry(change.path).or_insert(change.kind);
                if change.kind != Change::Modified {
                    *mark = change.kind;
                }
            }
            let entries = if searching {
                let mut files = alone::checkout_files(root)?;
                files.sort();
                files.dedup();
                files.into_iter().map(|file| {
                    let path = PathBuf::from(file);
                    let mark = marks.get(&path).copied();
                    Entry::File(path, mark)
                }).collect()
            } else {
                tree_rows(root, Path::new(""), expanded, &marks)?
            };
            Ok(Listing { entries, marks, ..Default::default() })
        }
        Section::Changes => {
            let mut entries = vec![];
            for (group, files) in [(Group::Uncommitted, alone::checkout_edits(root)?), (Group::Branch, alone::checkout_changes(tree)?)] {
                if !files.is_empty() {
                    entries.push(Entry::Count(group));
                    entries.extend(files.into_iter().map(|f| Entry::Changed(f, group)));
                }
            }
            Ok(Listing { entries, ..Default::default() })
        }
        Section::Review => {
            let Some(review) = Reviews::at(root).checkout_state().map_err(|e| e.to_string())? else {
                return Ok(Listing::default());
            };
            let mut entries: Vec<Entry> = review.path.iter().enumerate().map(|(n, s)| Entry::Stop {
                n, why: s.why.clone(), file: s.file.clone(), line: s.line, read: s.read,
            }).collect();
            let stops = entries.len();
            if stops > 0 && !review.threads.is_empty() {
                let by = review.threads.iter().find(|t| crate::review::by_agent(t)).map(|t| t.sender.clone());
                let text = if by.is_some() { "First pass" } else { "Findings" };
                entries.push(Entry::Heading { text: text.into(), by: by.unwrap_or_default() });
            }
            entries.extend(review.threads.into_iter().map(|t| Entry::Finding {
                outdated: crate::review::outdated(&t),
                id: t.id, title: t.first, file: t.file, line: t.line, state: t.standing, severity: t.severity,
            }));
            if !review.gates.is_empty() {
                entries.push(Entry::Heading { text: "Gates".into(), by: String::new() });
                entries.extend(review.gates.into_iter().map(|g| {
                    let (state, note) = g.gate.map(|j| (j.state, j.note)).unwrap_or_default();
                    Entry::Gate { name: g.name, state, note: if note.is_empty() { g.text } else { note } }
                }));
            }
            Ok(Listing { entries, open: review.verdict.open, stops, ..Default::default() })
        }
        Section::Notes => {
            let dir = notes::repo_dir_in(root).ok_or("No notes folder for this checkout.")?;
            let entries = notes::read_files(&dir)?.into_iter().map(|n| Entry::Note { slug: n.slug, title: n.title }).collect();
            Ok(Listing { entries, ..Default::default() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtering_matches_paths_finding_locations_states_and_note_titles() {
        let rows = [
            Entry::File("src/Store.rs".into(), None),
            Entry::Changed(ChangedFile { path: "tests/store.rs".into(), kind: Change::Added, added: 52, deleted: 0 }, Group::Branch),
            Entry::Finding {
                id: "t1".into(), title: "Keep the draft".into(), file: "src/store.rs".into(), line: 42,
                state: "addressed".into(), severity: "blocker".into(), outdated: true,
            },
            Entry::Note { title: "Résumé".into(), slug: "plan/storage".into() },
        ];
        assert_eq!(filter(&rows, "   "), [0, 1, 2, 3]);
        assert_eq!(filter(&rows, "sRc/StOrE"), [0, 2]);
        assert_eq!(filter(&rows, "  STORE.rs    tests/ "), [1]);
        assert_eq!(filter(&rows, "addressed  rs:42 draft blocker"), [2]);
        assert_eq!(filter(&rows, "outdated"), [2]);
        assert_eq!(filter(&rows, "plan/ RÉSUMÉ"), [3]);
        assert!(filter(&rows, "draft open").is_empty());
    }

    #[test]
    fn each_changes_group_counts_its_own_rows_and_leaves_out_zeros() {
        let changed = |path: &str, added, deleted, group| {
            Entry::Changed(ChangedFile { path: path.into(), kind: Change::Modified, added, deleted }, group)
        };
        let rows = [
            Entry::Count(Group::Uncommitted),
            changed("notes.rs", 0, 0, Group::Uncommitted),
            Entry::Count(Group::Branch),
            changed("store.rs", 38, 9, Group::Branch),
            changed("atomic.rs", 58, 3, Group::Branch),
        ];
        assert_eq!(summary(&rows, Group::Branch), Some(("2 files ·".into(), Some("+96".into()), Some("−12".into()))));
        assert_eq!(summary(&rows, Group::Uncommitted), Some(("1 file".into(), None, None)));
        assert_eq!(summary(&[changed("a", 52, 0, Group::Branch)], Group::Branch), Some(("1 file ·".into(), Some("+52".into()), None)));
        assert_eq!(summary(&rows[2..], Group::Uncommitted), None);
        // Filtering keeps a group's count line only while one of its files is shown.
        assert_eq!(filter(&rows, "store"), [2, 3]);
        assert_eq!(filter(&rows, "notes"), [0, 1]);
        assert_eq!(filter(&rows, ""), [0, 1, 2, 3, 4]);
    }
}
