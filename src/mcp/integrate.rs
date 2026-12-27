//! Review the current checkout or integrate a local branch. No remote or publication actions.
use serde_json::{Value, json};
use std::path::Path;

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stderr).trim(),
            text.trim()
        )
        .trim()
        .to_owned());
    }
    Ok(text.trim_end().to_owned())
}

fn tip(dir: &Path, branch: &str) -> Result<String, String> {
    let full = format!("refs/heads/{branch}");
    git(dir, &["check-ref-format", &full]).map_err(|_| "Choose a local branch name")?;
    git(
        dir,
        &["rev-parse", "--verify", &format!("{full}^{{commit}}")],
    )
}

pub(super) fn run(dir: &Path, name: &str, args: &Value) -> Result<String, String> {
    let branch = args["branch"].as_str();
    let status = || {
        git(
            dir,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "--untracked-files=normal",
            ],
        )
    };
    if name == "git_status" {
        return Ok(json!({"head":git(dir,&["rev-parse","HEAD"])?, "branch":git(dir,&["branch","--show-current"])?, "changes":status()?}).to_string());
    }
    let head = git(dir, &["rev-parse", "--verify", "HEAD"])?;
    let source = branch.map(|b| tip(dir, b)).transpose()?;
    let range = source
        .as_ref()
        .map_or_else(|| head.clone(), |id| format!("{head}...{id}"));
    if name == "git_diff" || name == "git_check" {
        let mut words = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
        if name == "git_check" {
            words.push("--check");
        }
        words.extend([&range, "--"]);
        if let Some(path) = args["file"].as_str() {
            words.push(path);
        }
        words.insert(0, "--literal-pathspecs");
        let diff = git(dir, &words)?;
        return Ok(if name == "git_check" {
            "Whitespace check passed".into()
        } else {
            diff
        });
    }
    let source = source.ok_or("Choose a source branch")?;
    let target = git(dir, &["symbolic-ref", "--short", "HEAD"])?;
    if !status()?.is_empty() {
        return Err("Commit or set aside changes in the destination checkout first".into());
    }
    let tree = git(dir, &["merge-tree", "--write-tree", &head, &source]).map_err(|e| {
        format!("Merge preview failed. Resolve conflicts on the source branch before retrying. {e}")
    })?;
    let mut plan = json!({"checkout":dir, "destination":target,"head":head,"branch":branch,"source":source,"tree":tree,
        "changes":git(dir,&["diff","--no-ext-diff","--no-textconv","--stat",&head,&tree,"--"])?});
    let stamp = crate::notes::hash(plan.to_string().as_bytes());
    if name == "git_merge_preview" {
        plan["stamp"] = json!(stamp);
        return Ok(plan.to_string());
    }
    if name != "git_merge" || args["stamp"] != stamp {
        return Err("Merge preview changed. Ask for approval of a fresh preview.".into());
    }
    let result = git(
        dir,
        &[
            "merge",
            "--no-edit",
            "--no-autostash",
            "--no-overwrite-ignore",
            &source,
        ],
    )?;
    Ok(json!({"result":result,"destination":target,"head":git(dir,&["rev-parse","HEAD"])?,"source":source,"decision":args["user_decision"]}).to_string())
}

#[test]
fn changed_source_invalidates_merge() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let g = |a: &[&str]| git(dir, a).unwrap();
    g(&["init", "-q", "-b", "main"]);
    let commit = || {
        g(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "change",
        ])
    };
    commit();
    g(&["branch", "topic"]);
    let before = run(dir, "git_merge_preview", &json!({"branch":"topic"})).unwrap();
    let stamp = serde_json::from_str::<Value>(&before).unwrap()["stamp"].clone();
    g(&["switch", "-q", "topic"]);
    commit();
    g(&["switch", "-q", "main"]);
    assert!(
        run(
            dir,
            "git_merge",
            &json!({"branch":"topic","stamp":stamp,"user_decision":"Yes"})
        )
        .unwrap_err()
        .contains("changed")
    );
    assert_ne!(tip(dir, "main").unwrap(), tip(dir, "topic").unwrap());
}
