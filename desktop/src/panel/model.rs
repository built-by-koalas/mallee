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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Folder(PathBuf, bool),
    File(PathBuf, Option<Change>),
    Changed(ChangedFile),
    Finding { title: String, file: String, line: u64, state: String, severity: String },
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
            Self::Changed(f) => format!("{} +{} −{}", f.path.display(), f.added, f.deleted),
            Self::Finding { title, file, line, state, severity } => format!("{title} {file}:{line} {state} {severity}"),
            Self::Note { slug, title } => format!("{title} {slug}"),
            Self::Stop { why, file, line, .. } => format!("{why} {file}:{line}"),
            Self::Heading { text, by } => format!("{text} {by}"),
            Self::Gate { name, state, note } => format!("{name} {state} {note}"),
        }
    }

    /// The tab a click opens, its paths under the checkout at `root`. None for a folder or a general finding.
    pub fn tab(&self, root: &Path) -> Option<Tab> {
        match self {
            Self::Folder(..) => None,
            Self::File(path, _) => Some(Tab::File(root.join(path))),
            Self::Changed(f) => Some(Tab::Diff(root.join(&f.path))),
            Self::Finding { file, .. } if file.is_empty() => None,
            Self::Finding { file, .. } => Some(Tab::Diff(root.join(file))),
            Self::Note { slug, .. } => Some(Tab::Note(slug.clone())),
            Self::Stop { .. } | Self::Heading { .. } | Self::Gate { .. } => None,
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

pub(super) fn filter(entries: &[Entry], query: &str) -> Vec<usize> {
    (0..entries.len()).filter(|&i| mallee::fits(query, &entries[i].description())).collect()
}

/// The Changes header from its own rows: the file count and line totals, a zero count left out.
/// None when nothing changed.
pub(super) fn summary(entries: &[Entry]) -> Option<(String, Option<String>, Option<String>)> {
    let (mut files, mut added, mut deleted) = (0, 0, 0);
    for entry in entries {
        if let Entry::Changed(f) = entry {
            (files, added, deleted) = (files + 1, added + f.added, deleted + f.deleted);
        }
    }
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
            for change in alone::checkout_changes(tree).unwrap_or_default() {
                for dir in change.path.ancestors().skip(1) {
                    marks.insert(dir.to_owned(), Change::Modified);
                }
                marks.insert(change.path, change.kind);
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
        Section::Changes => Ok(Listing {
            entries: alone::checkout_changes(tree)?.into_iter().map(Entry::Changed).collect(),
            ..Default::default()
        }),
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
                title: t.first, file: t.file, line: t.line, state: t.state, severity: t.severity,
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
            Entry::Changed(ChangedFile { path: "tests/store.rs".into(), kind: Change::Added, added: 52, deleted: 0 }),
            Entry::Finding {
                title: "Keep the draft".into(), file: "src/store.rs".into(), line: 42,
                state: "addressed".into(), severity: "blocker".into(),
            },
            Entry::Note { title: "Résumé".into(), slug: "plan/storage".into() },
        ];
        assert_eq!(filter(&rows, "   "), [0, 1, 2, 3]);
        assert_eq!(filter(&rows, "sRc/StOrE"), [0, 2]);
        assert_eq!(filter(&rows, "  STORE.rs    tests/ "), [1]);
        assert_eq!(filter(&rows, "addressed  rs:42 draft blocker"), [2]);
        assert_eq!(filter(&rows, "plan/ RÉSUMÉ"), [3]);
        assert!(filter(&rows, "draft open").is_empty());
    }

    #[test]
    fn the_changes_header_counts_its_own_rows_and_leaves_out_zeros() {
        let changed = |added, deleted| Entry::Changed(ChangedFile { path: "a".into(), kind: Change::Modified, added, deleted });
        assert_eq!(summary(&[changed(38, 9), changed(58, 3)]), Some(("2 files ·".into(), Some("+96".into()), Some("−12".into()))));
        assert_eq!(summary(&[changed(52, 0)]), Some(("1 file ·".into(), Some("+52".into()), None)));
        assert_eq!(summary(&[changed(0, 0)]), Some(("1 file".into(), None, None)));
        assert_eq!(summary(&[]), None);
    }
}
