//! Project branch names, read from the common Git directory.
use mallee_branches::Repo;
pub use mallee_branches::check_branch;
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path, process::Command};

pub fn new_name(prefix: &str, name: &str) -> String {
    if name.starts_with(prefix) { name.to_owned() } else { format!("{prefix}{name}") }
}

/// Mirror Repo::create for previews without running Git on every keystroke.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub prefix: String,
    pub place: Option<String>,
    existing: std::collections::HashSet<String>,
}

impl Names {
    pub fn load(repo: &Repo) -> Result<Self, String> {
        let refs = Command::new("git").arg("-C").arg(&repo.root)
            .args(["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes/origin"])
            .output().map_err(|e| e.to_string())?;
        if !refs.status.success() { return Err(String::from_utf8_lossy(&refs.stderr).trim().into()); }
        let existing = String::from_utf8_lossy(&refs.stdout).lines()
            .filter_map(|r| r.strip_prefix("refs/heads/").or_else(|| r.strip_prefix("refs/remotes/origin/")))
            .map(str::to_owned).collect();
        Ok(Self { prefix: repo.config.prefix.clone().unwrap_or_default(), place: next_place(repo)?, existing })
    }

    pub fn worktree(&self, name: &str) -> String {
        if self.exists(name) { name.to_owned() } else { new_name(&self.prefix, name) }
    }

    pub fn exists(&self, name: &str) -> bool { self.existing.contains(name) }

    /// A new checkout's short branch, before the configured prefix. Preview and creation
    /// both check the local and origin names, including the prefix Git will see.
    pub(crate) fn for_words(&self, text: &str) -> String {
        const LIMIT: usize = 24;
        const SKIP: [&str; 10] = ["the", "a", "on", "each", "to", "of", "and", "for", "with", "in"];
        let mut base = crate::sub::names::slug_words(text, LIMIT, &SKIP);
        if base.is_empty() { base.push_str("thread"); }
        (1usize..).map(|n| {
            if n == 1 { return base.clone(); }
            let suffix = format!("-{n}");
            let end = base.len().min(LIMIT - suffix.len());
            format!("{}{suffix}", base[..end].trim_end_matches('-'))
        }).find(|b| !self.exists(b) && !self.exists(&self.worktree(b))).expect("a free branch name")
    }
}

/// Branches offered as "From" when creating a worktree, plus the index of `source`'s current branch.
pub fn from_branches(repo: &Repo, source: &Path) -> Result<(Vec<String>, Option<usize>), String> {
    let trees = repo.worktrees()?;
    let mut from = vec![repo.base()];
    if from[0].is_empty() {
        from[0] = trees.first().and_then(|w| w.branch.clone()).unwrap_or_else(|| "HEAD".into());
    }
    let source = mallee_branches::resolved(source);
    let current = trees.iter().find(|w| w.path == source).and_then(|w| w.branch.as_ref());
    for branch in current.into_iter().chain(trees.iter().filter_map(|w| w.branch.as_ref())) {
        if !branch.is_empty() && !from.contains(branch) {
            from.push(branch.clone());
        }
    }
    let current_i = current.and_then(|b| from.iter().position(|item| item == b));
    Ok((from, current_i))
}

/// Everything the new-worktree card needs for a checkout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewWorktreeContext {
    pub root: String,
    pub checkout: String,
    pub names: Names,
    pub from: Vec<String>,
    pub current_from: Option<usize>,
}

pub fn new_worktree_context(source: &Path) -> Result<NewWorktreeContext, String> {
    let repo = Repo::open(source).map_err(|_| "Open a Git repository to create a worktree".to_string())?;
    let (from, current_from) = from_branches(&repo, source)?;
    let names = Names::load(&repo)?;
    Ok(NewWorktreeContext {
        root: repo.root.to_string_lossy().into_owned(),
        checkout: source.to_string_lossy().into_owned(),
        names,
        from,
        current_from,
    })
}

/// Destination folder preview for a new sibling worktree.
pub fn destination_path(root: &str, branch: &str, place: Option<&str>) -> String {
    let name = place.map(str::to_owned).unwrap_or_else(|| crate::alone::worktree_name(branch));
    format!("{root}.{}", if name.is_empty() { "<branch>" } else { &name })
}

/// Parameters for creating a worktree locally or on a remote machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeSpec {
    pub checkout: String,
    pub branch: String,
    pub from: Option<String>,
    pub prefix: Option<String>,
    pub machine: Option<String>,
    pub with: Option<String>,
    pub say: String,
}

/// The place names worktrees are named from, as places.toml has them, checked; none without the file.
pub fn place_names() -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Places { names: Vec<String> }
    let file = crate::session::config_file("places.toml");
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let Places { mut names } = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    for name in &mut names {
        name.make_ascii_lowercase();
        if !name.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
            return Err(format!("{}: invalid place {name:?}. Use letters, numbers, - or _", file.display()));
        }
    }
    Ok(names)
}

/// Mallee chooses the folder. Repo::create claims that exact name under the registry lock.
pub fn next_place(repo: &Repo) -> Result<Option<String>, String> {
    let names = place_names()?;
    if names.is_empty() { return Ok(None); }
    let trees = repo.worktrees()?;
    let registry = mallee_branches::names::Names { path: &repo.home.join("names.json"), own: &[] };
    for round in 1..=1000 {
        for base in &names {
            let name = if round == 1 { base.clone() } else { format!("{base}-{round}") };
            if trees.iter().any(|w| w.name.eq_ignore_ascii_case(&name)) ||
                registry.owner(&name).is_some_and(|p| p.exists()) { continue; }
            let path = format!("{}.{name}", repo.root.display());
            match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(name)),
                Err(e) => return Err(format!("{path}: {e}")),
                Ok(_) => {}
            }
        }
    }
    Err("No available place names. Add more in places.toml".into())
}

pub fn validate(prefix: &str) -> Result<(), String> {
    let valid = Command::new("git").args(["check-ref-format", "--branch", &format!("{prefix}topic")])
        .output().map_err(|e| e.to_string())?.status.success();
    if valid { Ok(()) } else { Err("Invalid branch prefix. Try team/ or fix-".into()) }
}

pub fn set_prefix(dir: &Path, prefix: &str) -> Result<(), String> {
    validate(prefix)?;
    let store = Repo::open(dir)?.common.join("mallee");
    let path = store.join("config.toml");
    let lock = store.join("config.toml.lock");
    let error = |e: std::io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(&store).map_err(error)?;
    let mut file = fs::File::options().create_new(true).write(true).mode(0o600).open(&lock).map_err(error)?;
    let result = (|| {
        // Replace just the top-level value, preserving comments, tables and unrelated settings.
        #[derive(serde::Deserialize)]
        struct Local { prefix: Option<toml::Spanned<String>> }
        if path.is_symlink() { return Err("Cannot replace a linked Mallee config".into()); }
        let mut text = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(error(e)),
        };
        let local: Local = toml::from_str(&text).map_err(|e| e.to_string())?;
        let value = toml::Value::String(prefix.into()).to_string();
        match local.prefix {
            Some(old) => text.replace_range(old.span(), &value),
            None => text.insert_str(0, &format!("prefix = {value}\n")),
        }
        file.write_all(text.as_bytes()).map_err(error)?;
        fs::rename(&lock, &path).map_err(error)
    })();
    if result.is_err() { let _ = fs::remove_file(lock); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_words_skip_fillers_and_number_collisions_within_the_limit() {
        let mut names = Names { prefix: "feat/".into(), ..Names::default() };
        let text = "Show the discount on each line";
        assert_eq!(names.for_words(text), "show-discount-line");
        assert_eq!(names.for_words("Work on issue #43 in cart"), "issue-43");
        assert_eq!(crate::sub::names::slug(text), "show-the");
        assert_eq!(names.for_words("A fix TO the end of the queue and back"), "fix-end-queue");
        assert_eq!(names.for_words("in with each and for on the"), "thread");
        names.existing.insert("show-discount-line".into());
        names.existing.insert("feat/show-discount-line-2".into());
        assert_eq!(names.worktree("show-discount-line"), "show-discount-line");
        assert_eq!(names.worktree(&names.for_words(text)), "feat/show-discount-line-3");
        let long = "abcdefghijklmnopqrstuvwxyz";
        assert_eq!(names.for_words(long), &long[..24]);
        names.existing.insert(long[..24].to_owned());
        assert_eq!(names.for_words(long), "abcdefghijklmnopqrstuv-2");
    }

    #[test]
    fn destination_path_uses_place_or_branch_and_from_branches_lists_base_then_checkouts() {
        assert_eq!(destination_path("/src/mallee", "fix/login", None), "/src/mallee.fix-login");
        assert_eq!(destination_path("/src/mallee", "fix/login", Some("bondi")), "/src/mallee.bondi");
        assert_eq!(destination_path("/src/mallee", "", None), "/src/mallee.<branch>");

        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("app");
        let feat = dir.path().join("app.feat");
        fs::create_dir(&main).unwrap();
        let git = |at: &Path, args: &[&str]| {
            let out = Command::new("git")
                .current_dir(at)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git(&main, &["init", "-qb", "main"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "start"]);
        git(&main, &["worktree", "add", "-qb", "feat", feat.to_str().unwrap()]);
        let ctx = new_worktree_context(&feat).unwrap();
        assert_eq!(ctx.from, vec!["main", "feat"]);
        assert_eq!(ctx.current_from, Some(1));
    }
}
