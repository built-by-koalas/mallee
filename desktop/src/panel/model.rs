use mallee::{
    alone::{self, Change, ChangedFile},
    notes::{self, Notes},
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
pub(crate) struct Anchor {
    pub review: String,
    pub line: u64,
    pub old: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Folder(PathBuf, bool),
    File(PathBuf, Option<Change>),
    Changed(ChangedFile),
    Finding { title: String, file: String, state: String, at: Anchor },
    Note { slug: String, title: String },
}

impl Entry {
    pub fn description(&self) -> String {
        match self {
            Self::Folder(path, _) | Self::File(path, _) => path.display().to_string(),
            Self::Changed(f) => format!("{} +{} −{}", f.path.display(), f.added, f.deleted),
            Self::Finding { title, file, state, at } => format!("{title} {file}:{} {state}", at.line),
            Self::Note { slug, title } => format!("{title} {slug}"),
        }
    }
}

pub(super) fn filter(entries: &[Entry], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..entries.len()).collect();
    }
    entries.iter().enumerate().filter_map(|(i, entry)| {
        let text = entry.description().to_lowercase();
        query.split_whitespace().all(|part| text.contains(part)).then_some(i)
    }).collect()
}

pub(super) fn summary(status: &Worktree, count: usize) -> (String, String, String) {
    let noun = if count == 1 { "file" } else { "files" };
    (format!("{count} {noun} ·"), format!("+{}", status.added), format!("−{}", status.deleted))
}

pub(super) fn read(
    tree: &Worktree, section: Section, expanded: &HashSet<PathBuf>, searching: bool,
) -> Result<Vec<Entry>, String> {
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
            if searching {
                let mut files = alone::checkout_files(root)?;
                files.sort();
                files.dedup();
                return Ok(files.into_iter().map(|file| {
                    let path = PathBuf::from(file);
                    let mark = marks.get(&path).copied();
                    Entry::File(path, mark)
                }).collect());
            }
            let mut rows = vec![];
            let mut pending = alone::checkout_children(root, Path::new(""))?;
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
        Section::Changes => Ok(alone::checkout_changes(tree)?.into_iter().map(Entry::Changed).collect()),
        Section::Review => {
            let review = match Reviews::at(root).state() {
                Ok(state) => state,
                Err(e) if e.message == "no review open here" => return Ok(vec![]),
                Err(e) => return Err(e.to_string()),
            };
            if !review.target.worktree.is_empty() && Path::new(&review.target.worktree) != root {
                return Ok(vec![]);
            }
            Ok(review.threads.into_iter().map(|t| Entry::Finding {
                title: t.first,
                file: t.file,
                state: t.state,
                at: Anchor { review: review.slug.clone(), line: t.line, old: t.side == "old" },
            }).collect())
        }
        Section::Notes => {
            let dir = notes::repo_dir_in(root).ok_or("No notes folder for this checkout.")?;
            if !dir.try_exists().map_err(|e| e.to_string())? {
                return Ok(vec![]);
            }
            Ok(Notes::open(&dir)?.list()?.into_iter().map(|n| Entry::Note { slug: n.slug, title: n.title }).collect())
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
                title: "Keep the draft".into(), file: "src/store.rs".into(), state: "addressed".into(),
                at: Anchor { review: "worktree".into(), line: 42, old: false },
            },
            Entry::Note { title: "Résumé".into(), slug: "plan/storage".into() },
        ];
        assert_eq!(filter(&rows, "   "), [0, 1, 2, 3]);
        assert_eq!(filter(&rows, "sRc/StOrE"), [0, 2]);
        assert_eq!(filter(&rows, "  STORE.rs    tests/ "), [1]);
        assert_eq!(filter(&rows, "addressed  rs:42 draft"), [2]);
        assert_eq!(filter(&rows, "plan/ RÉSUMÉ"), [3]);
        assert!(filter(&rows, "draft open").is_empty());
    }

    #[test]
    fn summary_uses_the_checkout_totals_and_the_unfiltered_file_count() {
        let tree = Worktree { changed: 7, added: 96, deleted: 12, ..Default::default() };
        assert_eq!(summary(&tree, 3), ("3 files ·".into(), "+96".into(), "−12".into()));
        assert_eq!(summary(&tree, 1).0, "1 file ·");
        assert_eq!(summary(&Worktree::default(), 0), ("0 files ·".into(), "+0".into(), "−0".into()));
    }
}
