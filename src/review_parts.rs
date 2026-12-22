//! Groups a review's changed files into named reading parts (by the agent's path when it wrote
//! one, else by folder). Pure data: no drawing, no git, no disk.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::filetree;

const MAX_PARTS: usize = 9;
const SPLIT_AT: usize = 20;
const CRUMB: usize = 2;

/// One changed file passed to [`parts`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// Git's status letter (`"A"`, `"M"`, `"D"`, `"R"`).
    pub status: String,
    pub added: u64,
    pub removed: u64,
    pub read: bool,
    pub open_findings: u64,
}

/// One stop on a reading path (agent-written or drafted).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stop {
    pub file: String,
    /// Empty continues the part of the stop before it.
    pub part: String,
    pub why: String,
}

/// One named part holding indices into the `files` slice passed to [`parts`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    /// Shared folder for this part's files, or `"all over"` when they share none.
    pub folder: String,
    pub files: Vec<usize>,
    pub by_agent: bool,
    pub added: u64,
    pub removed: u64,
    pub read: usize,
    pub open_findings: u64,
}

fn dir_segments(path: &str) -> Vec<&str> {
    match path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => dir.split('/').collect(),
        _ => vec![],
    }
}

fn is_test(path: &str) -> bool {
    let (dir, base) = path.rsplit_once('/').unwrap_or((".", path));
    dir.split('/').any(|d| matches!(d, "tests" | "test" | "__tests__" | "testdata"))
        || base.ends_with("_test.go")
        || base.starts_with("test_")
        || base.ends_with("_test.py")
        || base.contains(".test.")
        || base.contains(".spec.")
}

fn shared_dir(files: &[File], idxs: &[usize]) -> Vec<String> {
    let mut shared: Option<Vec<String>> = None;
    for &i in idxs {
        let segs: Vec<String> = dir_segments(&files[i].path).into_iter().map(String::from).collect();
        shared = Some(match shared {
            None => segs,
            Some(mut s) => {
                let n = s.iter().zip(&segs).take_while(|(a, b)| a == b).count();
                s.truncate(n);
                s
            }
        });
    }
    shared.unwrap_or_default()
}

fn folder_label(files: &[File], idxs: &[usize]) -> String {
    let segs = shared_dir(files, idxs);
    if segs.is_empty() { "all over".into() } else { segs.join("/") }
}

fn finish(mut p: Part, files: &[File], sort_by_path: bool) -> Part {
    if sort_by_path {
        p.files.sort_by_cached_key(|&i| filetree::order(&files[i].path));
    }
    p.folder = folder_label(files, &p.files);
    p.added = p.files.iter().map(|&i| files[i].added).sum();
    p.removed = p.files.iter().map(|&i| files[i].removed).sum();
    p.read = p.files.iter().filter(|&&i| files[i].read).count();
    p.open_findings = p.files.iter().map(|&i| files[i].open_findings).sum();
    p
}

fn desc_score(files: &[File], stops: &[Stop], p: &Part, words: &HashSet<String>) -> usize {
    if words.is_empty() {
        return 0;
    }
    let why_by_file: HashMap<&str, &str> = stops.iter().map(|s| (s.file.as_str(), s.why.as_str())).collect();
    let mut score = 0;
    for &i in &p.files {
        let path = files[i].path.as_str();
        let text = format!("{path} {}", why_by_file.get(path).copied().unwrap_or("")).to_lowercase();
        let hit: HashSet<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| words.contains(*w)).collect();
        score += hit.len();
    }
    score
}

/// Groups `files` into deterministic reading parts (folder parts capped at nine; agent parts kept as named).
/// Each file appears in exactly one part, and part sums equal the review's totals.
pub fn parts(files: &[File], stops: &[Stop], stops_by_agent: bool, description: &str) -> Vec<Part> {
    if files.is_empty() {
        return vec![];
    }
    let has_agent_parts = stops_by_agent && stops.iter().any(|s| !s.part.trim().is_empty());
    let mut out = if has_agent_parts {
        agent_parts(files, stops)
    } else {
        folder_parts(files, stops, description)
    };
    if !has_agent_parts {
        cap_parts(&mut out, files);
        // If every folder was a crumb and only "The rest" remains, show no parts at all.
        if out.len() == 1 && out[0].name == "The rest" {
            return vec![];
        }
    }
    out.into_iter().map(|p| finish(p, files, !has_agent_parts)).collect()
}

fn agent_parts(files: &[File], stops: &[Stop]) -> Vec<Part> {
    let by_path: HashMap<&str, usize> = files.iter().enumerate().map(|(i, f)| (f.path.as_str(), i)).collect();
    let mut assigned = vec![false; files.len()];
    let mut order: Vec<String> = Vec::new();
    let mut buckets: HashMap<String, Vec<usize>> = HashMap::new();
    let mut current = String::new();
    for s in stops {
        if !s.part.trim().is_empty() {
            current = s.part.trim().to_string();
        }
        if current.is_empty() {
            continue;
        }
        let Some(&idx) = by_path.get(s.file.as_str()) else { continue };
        if !assigned[idx] {
            assigned[idx] = true;
            if !buckets.contains_key(&current) {
                order.push(current.clone());
            }
            buckets.entry(current.clone()).or_default().push(idx);
        }
    }
    let mut out: Vec<Part> = order
        .into_iter()
        .map(|name| Part { files: buckets.remove(&name).unwrap_or_default(), name, by_agent: true, ..Default::default() })
        .collect();
    let mut rest: Vec<usize> = (0..files.len()).filter(|&i| !assigned[i]).collect();
    if !rest.is_empty() {
        rest.sort_by_cached_key(|&i| filetree::order(&files[i].path));
        if let Some(existing) = out.iter_mut().find(|p| p.name == "The rest") {
            existing.files.extend(rest);
        } else {
            out.push(Part { name: "The rest".into(), files: rest, by_agent: true, ..Default::default() });
        }
    }
    out
}

fn folder_parts(files: &[File], stops: &[Stop], description: &str) -> Vec<Part> {
    let (mut regular, mut tests, mut deleted) = (Vec::new(), Vec::new(), Vec::new());
    for (i, f) in files.iter().enumerate() {
        if f.status == "D" {
            deleted.push(i);
        } else if is_test(&f.path) {
            tests.push(i);
        } else {
            regular.push(i);
        }
    }
    let shared = shared_dir(files, &regular);
    let rel: Vec<Vec<&str>> = regular.iter().map(|&i| dir_segments(&files[i].path)[shared.len()..].to_vec()).collect();
    let mut depth: Vec<usize> = rel.iter().map(|segs| usize::from(!segs.is_empty())).collect();
    // Split buckets larger than ~20 files one folder deeper when subfolders exist.
    loop {
        let mut count: HashMap<String, usize> = HashMap::new();
        for (k, segs) in rel.iter().enumerate() {
            *count.entry(segs[..depth[k]].join("/")).or_default() += 1;
        }
        let mut split = false;
        for (k, segs) in rel.iter().enumerate() {
            if count[&segs[..depth[k]].join("/")] > SPLIT_AT && depth[k] < segs.len() {
                depth[k] += 1;
                split = true;
            }
        }
        if !split {
            break;
        }
    }
    let mut buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (k, &idx) in regular.iter().enumerate() {
        let key = rel[k][..depth[k]].join("/");
        let name = if key.is_empty() {
            shared.last().cloned().unwrap_or_else(|| "The top level".into())
        } else {
            key
        };
        buckets.entry(name).or_default().push(idx);
    }
    let mut rest = Vec::new();
    let mut named = Vec::new();
    for (name, idxs) in buckets {
        if idxs.len() <= CRUMB {
            rest.extend(idxs);
        } else {
            named.push(Part { name, files: idxs, ..Default::default() });
        }
    }
    let words: HashSet<String> = description
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.len() >= 4)
        .map(String::from)
        .collect();
    let scores: HashMap<String, usize> = named.iter().map(|p| (p.name.clone(), desc_score(files, stops, p, &words))).collect();
    named.sort_by(|a, b| {
        scores[&b.name]
            .cmp(&scores[&a.name])
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    if !rest.is_empty() {
        if let Some(existing) = named.iter_mut().find(|p| p.name == "The rest") {
            existing.files.extend(rest);
        } else {
            named.push(Part { name: "The rest".into(), files: rest, ..Default::default() });
        }
    }
    if !tests.is_empty() {
        named.push(Part { name: "Tests".into(), files: tests, ..Default::default() });
    }
    if !deleted.is_empty() {
        named.push(Part { name: "Only deleted".into(), files: deleted, ..Default::default() });
    }
    named
}

fn cap_parts(parts: &mut Vec<Part>, files: &[File]) {
    while parts.len() > MAX_PARTS {
        let pick_smallest = |parts: &[Part]| {
            let pool = (0..parts.len()).filter(|&i| parts[i].name != "The rest");
            let regular = pool.clone().filter(|&i| !matches!(parts[i].name.as_str(), "Tests" | "Only deleted"));
            regular
                .min_by(|&a, &b| parts[a].files.len().cmp(&parts[b].files.len()).then_with(|| parts[a].name.cmp(&parts[b].name)))
                .or_else(|| pool.min_by(|&a, &b| parts[a].files.len().cmp(&parts[b].files.len()).then_with(|| parts[a].name.cmp(&parts[b].name))))
        };
        if let Some(ri) = parts.iter().position(|p| p.name == "The rest") {
            let Some(si) = pick_smallest(parts) else { break };
            let moved = parts.remove(si);
            let ri = if si < ri { ri - 1 } else { ri };
            parts[ri].files.extend(moved.files);
        } else {
            let Some(first) = pick_smallest(parts) else { break };
            let mut merged = parts.remove(first);
            merged.name = "The rest".into();
            if let Some(second) = pick_smallest(parts) {
                let moved = parts.remove(second);
                merged.files.extend(moved.files);
            }
            let at = parts
                .iter()
                .position(|p| matches!(p.name.as_str(), "Tests" | "Only deleted"))
                .unwrap_or(parts.len());
            parts.insert(at, merged);
        }
    }
    // Keep "The rest" sorted consistently if merged from multiple parts.
    if let Some(p) = parts.iter_mut().find(|p| p.name == "The rest") {
        p.files.sort_by_cached_key(|&i| filetree::order(&files[i].path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(path: &str, status: &str, added: u64, removed: u64, read: bool, open: u64) -> File {
        File { path: path.into(), status: status.into(), added, removed, read, open_findings: open }
    }

    fn shop_100() -> Vec<File> {
        let groups = [
            "src/cart/checkout/sections",
            "src/cart/checkout/summary",
            "src/catalog/products/cards",
            "src/catalog/products/filters",
            "src/catalog/categories/tree",
            "src/orders/history/details",
            "src/pricing/discounts/rules",
            "src/shipping/rates/calculators",
            "src/accounts/profile/forms",
            "src/search/queries/parsers",
        ];
        let mut out: Vec<File> = (0..90)
            .map(|i| f(&format!("{}/Item{i:02}.tsx", groups[i % groups.len()]), if i % 4 == 0 { "A" } else { "M" }, i as u64 + 1, (i % 5) as u64, i % 3 == 0, u64::from(i % 17 == 0)))
            .collect();
        for i in 0..6 {
            out.push(f(&format!("tests/shop_{i}.test.ts"), "M", 4, 1, false, 0));
        }
        for i in 0..4 {
            out.push(f(&format!("src/legacy/old_{i}.ts"), "D", 0, 10 + i as u64, false, 0));
        }
        out
    }

    #[test]
    fn every_file_in_one_part_sums_add_up_and_capped_at_nine() {
        let files = shop_100();
        let got = parts(&files, &[], false, "");
        assert!(got.len() <= MAX_PARTS, "expected <= 9 parts, got {}", got.len());
        let mut seen = vec![0usize; files.len()];
        for p in &got {
            for &i in &p.files {
                seen[i] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n == 1), "each file must appear in exactly one part");
        assert_eq!(got.iter().map(|p| p.added).sum::<u64>(), files.iter().map(|f| f.added).sum::<u64>());
        assert_eq!(got.iter().map(|p| p.removed).sum::<u64>(), files.iter().map(|f| f.removed).sum::<u64>());
        assert_eq!(got.iter().map(|p| p.read).sum::<usize>(), files.iter().filter(|f| f.read).count());
        assert_eq!(got.iter().map(|p| p.open_findings).sum::<u64>(), files.iter().map(|f| f.open_findings).sum::<u64>());
        assert_eq!(got.last().map(|p| p.name.as_str()), Some("Only deleted"));
        assert_eq!(got[got.len() - 2].name, "Tests");

        // Same invariants when an agent wrote stops for only 7 of the 100 files.
        let stops: Vec<Stop> = (0..7)
            .map(|i| Stop { file: files[i].path.clone(), part: if i < 4 { "Start here".into() } else { "Follow up".into() }, why: "changed".into() })
            .collect();
        let agent = parts(&files, &stops, true, "");
        assert!(agent.len() <= MAX_PARTS);
        assert_eq!(agent[0].name, "Start here");
        assert_eq!(agent[1].name, "Follow up");
        assert_eq!(agent[2].name, "The rest");
        assert!(agent.iter().all(|p| p.by_agent));
        assert_eq!(agent.iter().map(|p| p.files.len()).sum::<usize>(), 100);
        assert_eq!(agent.iter().map(|p| p.added).sum::<u64>(), files.iter().map(|f| f.added).sum::<u64>());
    }

    #[test]
    fn shuffled_input_gives_the_exact_same_parts() {
        let files = shop_100();
        let mut shuffled = files.clone();
        shuffled.reverse();
        let sig = |list: &[File]| -> Vec<(String, String, Vec<String>, u64, u64)> {
            parts(list, &[], false, "pricing discounts")
                .into_iter()
                .map(|p| (p.name, p.folder, p.files.iter().map(|&i| list[i].path.clone()).collect(), p.added, p.removed))
                .collect()
        };
        assert_eq!(sig(&files), sig(&shuffled));
    }

    #[test]
    fn agent_names_win_and_order_is_kept() {
        let files = vec![
            f("src/cart/a.ts", "M", 10, 2, false, 0),
            f("src/cart/b.ts", "M", 4, 0, true, 1),
            f("src/catalog/c.ts", "A", 8, 0, false, 0),
            f("src/catalog/d.ts", "A", 3, 0, false, 0),
        ];
        let stops = vec![
            Stop { file: "src/catalog/c.ts".into(), part: "Catalog first".into(), why: "types".into() },
            Stop { file: "src/cart/a.ts".into(), part: "Cart second".into(), why: "uses types".into() },
            Stop { file: "src/cart/b.ts".into(), part: "".into(), why: "continues cart".into() },
        ];
        let got = parts(&files, &stops, true, "cart");
        assert_eq!(got.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Catalog first", "Cart second", "The rest"]);
        assert_eq!(got[0].files, [2]);
        assert_eq!(got[1].files, [0, 1]);
        assert_eq!(got[2].files, [3]);
        assert!(got.iter().all(|p| p.by_agent));
    }

    #[test]
    fn deep_folders_split_above_twenty_and_crumbs_join_the_rest() {
        let mut files = Vec::new();
        for i in 0..24 {
            let sub = if i < 12 { "one" } else { "two" };
            files.push(f(&format!("src/catalog/{sub}/p{i:02}.ts"), "M", 1, 0, false, 0));
        }
        files.push(f("src/tiny/lone.ts", "M", 1, 0, false, 0));
        files.push(f("src/tiny/pair.ts", "M", 1, 0, false, 0));
        let got = parts(&files, &[], false, "");
        let names: Vec<&str> = got.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["catalog/one", "catalog/two", "The rest"]);
    }

    #[test]
    fn agent_parts_are_never_capped_at_nine_and_all_crumbs_hide_parts() {
        let files: Vec<File> = (0..12)
            .map(|i| f(&format!("src/m{i}/item.ts"), "M", 1, 0, false, 0))
            .collect();
        let stops: Vec<Stop> = (0..12)
            .map(|i| Stop { file: files[i].path.clone(), part: format!("Part {i}"), why: "step".into() })
            .collect();
        let agent = parts(&files, &stops, true, "");
        assert_eq!(agent.len(), 12);
        assert!(agent.iter().all(|p| p.name != "The rest" && p.by_agent));

        // Folder mode with only 1 file per folder would produce only "The rest", so return empty.
        assert!(parts(&files, &[], false, "").is_empty());
    }
}
