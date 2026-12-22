//! Whether a change edits what checks it: the project's rules, or a file one of its named checks runs.
use super::{FILE, Gate, Workflow};
use std::collections::{HashMap, HashSet};

/// Files that decide what is checked, whatever the checks run.
const RULES: &[&str] = &[FILE, ".mallee/rules.md", ".mallee/gates.md"];

/// The files a test runner takes its orders from, by the runner's name. One ending in a dot has any extension.
fn configs(program: &str) -> Option<&'static [&'static str]> {
    Some(match program {
        "npm" | "npx" | "pnpm" | "yarn" | "bun" | "bunx" | "node" | "jest" | "vitest" | "mocha" | "playwright" => &["package.json", "jest.config.", "vitest.config.", "vite.config.", ".mocharc.", "playwright.config."],
        "deno" => &["deno.json", "deno.jsonc"],
        "make" | "gmake" => &["Makefile", "makefile", "GNUmakefile"],
        "just" => &["justfile", ".justfile"],
        "cargo" | "cargo-nextest" => &["Cargo.toml", "build.rs", "config.toml", "nextest.toml", "rust-toolchain", "rust-toolchain.toml"],
        "pytest" | "python" | "python3" | "tox" | "nox" | "uv" | "poetry" | "hatch" => &["conftest.py", "pytest.ini", "pyproject.toml", "setup.cfg", "tox.ini", "noxfile.py"],
        "rake" | "bundle" | "rspec" => &["Rakefile", "Gemfile", ".rspec", "spec_helper.rb"],
        "gradle" | "gradlew" => &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"],
        "mvn" | "mvnw" => &["pom.xml"],
        "phpunit" | "composer" => &["composer.json", "phpunit.xml", "phpunit.xml.dist"],
        "go" | "dotnet" | "swift" | "ctest" | "mix" => &[],
        _ => return None,
    })
}

fn name(path: &str) -> &str { path.rsplit('/').next().unwrap_or(path) }

/// `config.toml` is cargo's only in its own folder.
fn is_config(path: &str, of: &HashSet<&str>) -> bool {
    let n = name(path);
    of.iter().any(|c| if c.ends_with('.') { n.starts_with(c) } else if *c == "config.toml" { path.ends_with(".cargo/config.toml") } else { n == *c })
}

fn is_test(path: &str) -> bool { let p = path.to_lowercase(); p.contains("test") || p.contains("spec") }

/// `./a/../b` from the folder `at`, as git names it. None when it leaves the repository.
fn normal(at: &str, word: &str) -> Option<String> {
    let mut out: Vec<&str> = at.split('/').filter(|s| !s.is_empty()).collect();
    for part in word.split('/') {
        match part { "" | "." => {} ".." => { out.pop()?; } p => out.push(p) }
    }
    Some(out.join("/"))
}

/// What a command reaches in one commit's files.
#[derive(Default)]
struct Reach<'a> { files: HashSet<String>, folders: HashSet<String>, configs: HashSet<&'a str> }

// ponytail: words in scripts, not a shell. A path a script builds from pieces, or a file a program imports, is not
// seen. Sandboxed checks run from the base's own copy would close that.
fn reach(argv: &[String], files: &HashSet<String>, read: &dyn Fn(&str) -> String) -> Reach<'static> {
    let mut found = Reach::default();
    // text, the folder its paths may start from, and whether only scripts count in it
    let mut texts: Vec<(String, String, bool)> = vec![(argv.join("\n"), String::new(), false)];
    let mut followed = HashSet::new();
    while let Some((text, at, scripts)) = texts.pop() {
        for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || "_./@+-".contains(c))).filter(|w| !w.is_empty()) {
            if let Some(of) = configs(name(word)) {
                found.configs.extend(of);
                found.folders.insert(String::new());
                for f in files.iter().filter(|f| ["package.json", "Makefile", "makefile", "GNUmakefile", "justfile", ".justfile"].contains(&name(f)) && is_config(f, &of.iter().copied().collect())) {
                    if !followed.insert(f.clone()) { continue; }
                    let mut text = read(f);
                    if name(f) == "package.json" {
                        text = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| Some(v.get("scripts")?.as_object()?.values().filter_map(|s| s.as_str()).collect::<Vec<_>>().join("\n"))).unwrap_or_default();
                    }
                    texts.push((text, f.rsplit_once('/').map(|(d, _)| d.to_owned()).unwrap_or_default(), true));
                }
            }
            for path in [normal("", word), normal(&at, word)].into_iter().flatten().filter(|p| !p.is_empty()) {
                if files.contains(&path) {
                    let text = if followed.contains(&path) { String::new() } else { read(&path) };
                    let script = text.starts_with("#!") || ["sh", "bash", "zsh", "fish", "py", "js", "mjs", "cjs", "ts", "rb", "pl"].iter().any(|e| path.ends_with(&format!(".{e}")));
                    if scripts && !script && !followed.contains(&path) { continue; }
                    found.files.insert(path.clone());
                    if text.len() < 256 * 1024 && followed.insert(path.clone()) {
                        texts.push((text, path.rsplit_once('/').map(|(d, _)| d.to_owned()).unwrap_or_default(), true));
                    }
                } else if !scripts && files.iter().any(|f| f.strip_prefix(&path).is_some_and(|r| r.starts_with('/'))) {
                    found.folders.insert(path);
                }
            }
        }
    }
    found
}

/// The files `base..head` changes that decide how it is checked. A test the first commit adds for the regression
/// check is not one: that check must fail with it and then pass, and it may not change after.
pub(super) fn touched(dir: &str, base: &str, head: &str, w: &Workflow) -> Result<Vec<String>, String> {
    let git = |args: &[&str]| super::carry::git(dir, args);
    let status = git(&["diff", "--no-renames", "--name-status", "-z", base, head])?;
    let words: Vec<&str> = status.split('\0').collect();
    let changed: HashMap<&str, &str> = words.chunks(2).filter_map(|c| if let [s, p] = c { Some((*p, *s)) } else { None }).collect();
    if changed.is_empty() { return Ok(vec![]); }
    let first = git(&["rev-list", "--reverse", "--first-parent", &format!("{base}..{head}")])?.lines().next().unwrap_or(head).to_owned();
    let in_first = git(&["diff", "--no-renames", "--name-only", "--diff-filter=A", "-z", base, &first])?;
    let own: HashSet<&str> = in_first.split('\0').filter(|p| changed.get(p) == Some(&"A")).collect();
    let mut out: HashSet<&str> = changed.keys().copied().filter(|p| RULES.contains(p)).collect();
    // As it was and as it is: a script can stop running a file, or start to.
    for rev in [base, head] {
        let files: HashSet<String> = git(&["ls-tree", "-r", "--name-only", "-z", rev])?.split('\0').filter(|p| !p.is_empty()).map(str::to_owned).collect();
        let read = |path: &str| git(&["show", &format!("{rev}:{path}")]).unwrap_or_default();
        for step in &w.steps {
            let Some(Gate::Tests { regression, checks }) = &step.gate else { continue };
            for (check, alone) in regression.iter().map(|r| (r, true)).chain(checks.iter().map(|c| (c, false))) {
                let Some(check) = w.checks.get(check) else { continue };
                let r = reach(&check.argv, &files, &read);
                out.extend(changed.iter().filter(|(p, s)| {
                    is_config(p, &r.configs)
                        || r.files.contains(**p) && !(alone && own.contains(**p))
                        // a new test in a suite's folder adds to it; one changed or taken out may weaken it
                        || **s != "A" && is_test(p) && r.folders.iter().any(|f| f.is_empty() || p.strip_prefix(f.as_str()).is_some_and(|r| r.starts_with('/')))
                }).map(|(p, _)| *p));
            }
        }
    }
    let mut out: Vec<String> = out.into_iter().map(str::to_owned).collect();
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_check_runs_is_followed_through_scripts_and_runners() {
        let tree: HashMap<&str, &str> = [
            ("check", "#!/bin/sh\nexec sh scripts/all.sh \"$@\"\n"), ("scripts/all.sh", ". ./lib.sh\nnpm test\n"), ("scripts/lib.sh", "x=1"),
            ("package.json", r#"{"main":"src/index.js","scripts":{"test":"node tools/run.js"}}"#), ("tools/run.js", "1"), ("src/index.js", "1"), ("src/a.c", "1"), ("README.md", "1"),
        ].into_iter().collect();
        let files = tree.keys().map(|k| k.to_string()).collect();
        let read = |p: &str| tree[p].to_owned();
        let r = reach(&["./check".into(), "all".into()], &files, &read);
        for f in ["check", "scripts/all.sh", "scripts/lib.sh", "tools/run.js"] { assert!(r.files.contains(f), "{f}"); }
        for f in ["src/index.js", "src/a.c", "README.md"] { assert!(!r.files.contains(f), "{f}"); }
        assert!(is_config("web/package.json", &r.configs) && is_config("jest.config.ts", &r.configs) && !is_config("Cargo.toml", &r.configs));
        let r = reach(&["pytest".into(), "tests/unit".into()], &["tests/unit/test_a.py".to_string()].into(), &|_| String::new());
        assert!(r.folders.contains("tests/unit") && is_config("tests/conftest.py", &r.configs));
        assert_eq!(normal("a/b", "../../../c"), None);
    }
}
