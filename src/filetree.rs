//! A list of changed files as a folder tree, folders first, folded and filtered.
//! Used by the terminal review, the right sidebar, and the desktop panel.
use std::collections::HashSet;

/// A file's change kind as git names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Added,
    #[default]
    Modified,
    Deleted,
}

impl Kind {
    /// From git's status letter ("A", "D", else modified).
    pub fn from_letter(s: &str) -> Self {
        match s {
            "A" => Self::Added,
            "D" => Self::Deleted,
            _ => Self::Modified,
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
        }
    }
}

/// One file given to the tree: its path, kind, line counts, open comments and read state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub path: String,
    pub kind: Kind,
    pub added: u64,
    pub removed: u64,
    pub comments: u64,
    pub read: bool,
}

/// One row of the built tree: a folder (with its file count and sums) or a file (with its index in the list given).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub depth: usize,
    /// Display name, stripped of the shared `prefix`; compacted when a folder holds only one folder.
    pub name: String,
    /// Full path (including any shared `prefix`), used as the key in `folded`.
    pub path: String,
    /// Index in the slice passed to `build`; `None` for a folder row.
    pub file: Option<usize>,
    /// Files inside this folder (including deep subfolders); `1` for a file row.
    pub files: usize,
    pub added: u64,
    pub removed: u64,
    pub comments: u64,
    pub folded: bool,
}

/// A built tree, plus the shared leading folder (with trailing `/`) if every file sits inside one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    /// e.g. `"packages/"` when every file is inside `packages/`, empty otherwise.
    pub prefix: String,
    pub rows: Vec<Entry>,
    /// Files matching the filter (before folding).
    pub matched: usize,
    /// Total files passed to `build`.
    pub total: usize,
    pub added: u64,
    pub removed: u64,
    pub comments: u64,
    pub read: usize,
}

/// A path's place in the tree: each folder before the files beside it, case-insensitive.
pub fn order(path: &str) -> Vec<(u8, String, String)> {
    let parts: Vec<&str> = path.split('/').collect();
    parts
        .iter()
        .enumerate()
        .map(|(k, p)| (u8::from(k + 1 == parts.len()), p.to_lowercase(), (*p).to_string()))
        .collect()
}

/// The longest directory prefix shared by all items, ending with `/` (empty if none).
fn common_prefix(items: &[Item]) -> String {
    let mut iter = items.iter().map(|i| {
        let parts: Vec<&str> = i.path.split('/').collect();
        parts[..parts.len().saturating_sub(1)].to_vec()
    });
    let Some(mut prefix) = iter.next() else { return String::new() };
    for dirs in iter {
        let same = prefix.iter().zip(&dirs).take_while(|(a, b)| a == b).count();
        prefix.truncate(same);
        if prefix.is_empty() {
            return String::new();
        }
    }
    if prefix.is_empty() { String::new() } else { format!("{}/", prefix.join("/")) }
}

/// Builds the folder tree from `items` without changing their order.
/// A folder holding only one folder is compacted onto one row (`web-api/src`).
/// When `filter` is non-empty, matching files and their ancestor folders are kept even if folded.
pub fn build(items: &[Item], folded: &HashSet<String>, filter: &str) -> Tree {
    let prefix = common_prefix(items);
    let filtering = !filter.trim().is_empty();
    let mut matched: Vec<(usize, &Item)> = items
        .iter()
        .enumerate()
        .filter(|(_, f)| !filtering || crate::fits(filter, &f.path))
        .collect();
    matched.sort_by_cached_key(|(_, f)| order(&f.path));

    let added = matched.iter().map(|(_, f)| f.added).sum();
    let removed = matched.iter().map(|(_, f)| f.removed).sum();
    let comments = matched.iter().map(|(_, f)| f.comments).sum();
    let read = matched.iter().filter(|(_, f)| f.read).count();

    let mut out: Vec<Entry> = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    for &(i, f) in &matched {
        let rel = f.path.strip_prefix(&prefix).unwrap_or(&f.path);
        let parts: Vec<&str> = rel.split('/').collect();
        let dirs = &parts[..parts.len() - 1];
        let same = open.iter().zip(dirs).take_while(|(a, b)| a == b).count();
        for k in same..dirs.len() {
            out.push(Entry {
                depth: k,
                name: dirs[k].to_string(),
                path: format!("{prefix}{}", dirs[..=k].join("/")),
                file: None,
                files: 0,
                added: 0,
                removed: 0,
                comments: 0,
                folded: false,
            });
        }
        open = dirs.to_vec();
        out.push(Entry {
            depth: dirs.len(),
            name: parts[parts.len() - 1].to_string(),
            path: f.path.clone(),
            file: Some(i),
            files: 1,
            added: f.added,
            removed: f.removed,
            comments: f.comments,
            folded: false,
        });
    }

    // A folder whose only child is a folder takes it in, and what is under them moves up a level.
    let mut k = 0;
    while k + 1 < out.len() {
        let d = out[k].depth;
        let lone = out[k].file.is_none()
            && out[k + 1].file.is_none()
            && out[k + 1].depth == d + 1
            && !out[k + 2..].iter().take_while(|e| e.depth > d).any(|e| e.depth == d + 1);
        if lone {
            let child = out.remove(k + 1);
            out[k].name = format!("{}/{}", out[k].name, child.name);
            out[k].path = child.path;
            for e in out[k + 1..].iter_mut().take_while(|e| e.depth > d) {
                e.depth -= 1;
            }
        } else {
            k += 1;
        }
    }

    // Sum every folder's files, lines and open comments across all descendants before folding hides them.
    for k in 0..out.len() {
        if out[k].file.is_some() {
            continue;
        }
        let d = out[k].depth;
        let (mut files, mut add, mut rem, mut com) = (0usize, 0u64, 0u64, 0u64);
        for e in out[k + 1..].iter().take_while(|e| e.depth > d) {
            if e.file.is_some() {
                files += 1;
                add += e.added;
                rem += e.removed;
                com += e.comments;
            }
        }
        out[k].files = files;
        out[k].added = add;
        out[k].removed = rem;
        out[k].comments = com;
    }

    if !filtering && !folded.is_empty() {
        for e in &mut out {
            if e.file.is_none() && folded.contains(&e.path) {
                e.folded = true;
            }
        }
        out.retain(|e| !folded.iter().any(|d| e.path.starts_with(&format!("{d}/"))));
    }

    Tree { prefix, rows: out, matched: matched.len(), total: items.len(), added, removed, comments, read }
}

/// Every folder path in the unfolded tree (for folding all at once).
pub fn folders(items: &[Item]) -> Vec<String> {
    build(items, &HashSet::new(), "").rows.into_iter().filter(|e| e.file.is_none()).map(|e| e.path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, kind: Kind, added: u64, removed: u64, comments: u64, read: bool) -> Item {
        Item { path: path.into(), kind, added, removed, comments, read }
    }

    #[test]
    fn reading_order_input_gives_each_folder_once_and_keeps_indices() {
        let items = [
            item("tests/c.rs", Kind::Modified, 3, 1, 0, false),
            item("src/a.rs", Kind::Added, 10, 0, 1, false),
            item("README.md", Kind::Modified, 2, 1, 0, true),
            item("src/ui/b.rs", Kind::Deleted, 0, 5, 2, false),
        ];
        let tree = build(&items, &HashSet::new(), "");
        assert_eq!(tree.prefix, "");
        let lines: Vec<String> = tree.rows.iter().map(|e| format!("{}{}", "  ".repeat(e.depth), e.name)).collect();
        assert_eq!(lines, ["src", "  ui", "    b.rs", "  a.rs", "tests", "  c.rs", "README.md"]);
        // Each file row's index still points back to its exact slot in `items`.
        for row in &tree.rows {
            if let Some(i) = row.file {
                assert_eq!(items[i].path, row.path);
            }
        }
        assert_eq!(tree.rows.iter().filter(|e| e.file.is_none() && e.name == "src").count(), 1);
    }

    #[test]
    fn folded_folder_keeps_sums_and_open_comments_of_deep_descendants() {
        let items = [
            item("packages/app/a/x.ts", Kind::Added, 10, 0, 1, false),
            item("packages/app/a/deep/y.ts", Kind::Modified, 5, 3, 2, true),
            item("packages/app/b.ts", Kind::Deleted, 0, 7, 0, false),
            item("packages/lib/c.ts", Kind::Modified, 1, 1, 0, false),
        ];
        let shut: HashSet<String> = ["packages/app".into()].into();
        let tree = build(&items, &shut, "");
        assert_eq!(tree.prefix, "packages/");
        let app = tree.rows.iter().find(|e| e.name == "app").unwrap();
        assert!(app.folded);
        assert_eq!((app.files, app.added, app.removed, app.comments), (3, 15, 10, 3));
        assert_eq!(tree.rows.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["app", "lib", "c.ts"]);
    }

    #[test]
    fn filter_keeps_folders_of_matches_even_when_folded() {
        let items = [
            item("src/catalog/products.ts", Kind::Modified, 3, 0, 0, false),
            item("src/cart/checkout/OrderSummaryPanel.tsx", Kind::Modified, 99, 58, 0, false),
            item("src/cart/checkout/items/list.tsx", Kind::Added, 12, 0, 0, false),
        ];
        let shut: HashSet<String> = ["src/cart".into()].into();
        let tree = build(&items, &shut, "CHECK");
        assert_eq!(tree.prefix, "src/");
        assert_eq!((tree.matched, tree.total, tree.added, tree.removed), (2, 3, 111, 58));
        let lines: Vec<String> = tree.rows.iter().map(|e| format!("{}{}", "  ".repeat(e.depth), e.name)).collect();
        assert_eq!(lines, ["cart/checkout", "  items", "    list.tsx", "  OrderSummaryPanel.tsx"]);
    }
}
