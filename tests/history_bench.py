"""Run from the repo root with Python 3. Compare committed sources using synthetic data only."""
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess as sp
import sys
import tempfile

PROBE = r"""
use mallee_threads::{Conversation, thread::*};
use std::time::Instant;

fn time(name: &str, f: impl Fn()) {
    f();
    for _ in 0..5 {
        let start = Instant::now();
        f();
        println!("{name} {}", start.elapsed().as_nanos());
    }
}

fn main() {
    let plain = std::env::var_os("PLAIN").is_some();
    let paths: Vec<_> = (0..25).map(|i| format!("/project{i}")).collect();
    let c = Conversation { agent:"claude", id:"perf".into(),
        file:std::env::current_dir().unwrap().join("dialog.jsonl"), ..Default::default() };
    let query = ["board".to_string()];
    let conv = std::slice::from_ref(&c);
    time("first_match", || assert_eq!(search_limited(conv,&query,1)[0].1[0].n,1));
    time("latest_match", || assert_eq!(LATEST,30000));
    time("empty_checkout", || assert!(mallee_threads::list("codex",&["/unused".into()]).is_empty()));
    time("sidebar", || {
        let mut ids = std::collections::HashSet::new();
        for dirs in std::iter::once(&paths[..1]).chain(paths[1..].chunks(BATCH)) {
            for row in mallee_threads::list("codex",dirs) {
                let i: usize = row.id.parse().unwrap();
                assert_eq!(row.cwd,paths[i%25]);
                assert_eq!(row.asked,format!("QA project work {i}{}",if !plain && i%5==0 {" \"quoted\""} else {""}));
                assert!(i<500 && ids.insert(i));
            }
        }
        assert_eq!(ids.len(),500);
    });
}
"""

def fixture(root, plain):
    sessions = root / ".codex/sessions/2026/01/01"
    sessions.mkdir(parents=True)
    with (root / ".codex/session_index.jsonl").open("w") as index:
        for i in range(30000):
            title = f"QA project work {i}" + (' "quoted"' if not plain and i % 5 == 0 else "")
            row = dict(id=str(i), thread_name=title, updated_at="2026-12-27T00:00:00Z")
            if not plain and i % 7 == 0:
                row["extra"] = i
            print(json.dumps(row), file=index)
            if i < 500:
                meta = dict(type="session_meta", payload=dict(cwd=f"/project{i%25}"))
                msg = dict(type="message", role="user", content=[dict(type="input_text", text="hello")])
                with (sessions / f"rollout-2026-01-01T00-00-00-{i}.jsonl").open("w") as f:
                    print(json.dumps(meta), json.dumps(dict(type="response_item", timestamp="t1", payload=msg)), sep="\n", file=f)
    line = json.dumps(dict(type="user", message=dict(content="x"*512 + " board")))
    (root / "dialog.jsonl").write_text((line + "\n") * 30000)

def build(root, sha):
    checkout = root / sha
    checkout.mkdir()
    archive = sp.check_output(["git", "archive", sha, "crates/threads"])
    sp.run(["tar", "-xf", "-", "-C", checkout], input=archive, check=True)
    crate = checkout / "crates/threads"
    (crate / "Cargo.lock").write_bytes(sp.check_output(["git", "show", sha + ":Cargo.lock"]))
    example = crate / "examples/measure.rs"
    example.parent.mkdir(exist_ok=True)
    latest = "search_latest(conv,&query)[0].1.n" if "pub fn search_latest" in (crate/"src/thread.rs").read_text() else "search_limited(conv,&query,usize::MAX)[0].1.last().unwrap().n"
    batched = b"rest.chunks(4)" in sp.check_output(["git", "show", sha + ":src/session.rs"])
    example.write_text(PROBE.replace("LATEST", latest).replace("BATCH", "4" if batched else "1"))
    sp.run(["cargo", "build", "--offline", "--release", "--example", "measure",
            "--target-dir", checkout/"target"], cwd=crate, check=True)
    return checkout / "target/release/examples/measure"

def main():
    plain = "--plain" in sys.argv
    refs = [arg for arg in sys.argv[1:] if arg != "--plain"] or ["e62b39b7", "39d82bbf", "bf55980f"]
    shas = [sp.check_output(["git", "rev-parse", "--verify", ref+"^{commit}"], text=True).strip() for ref in refs]
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        fixture(root, plain)
        bins = {sha: build(root, sha) for sha in shas}
        env = dict(HOME=str(root), CODEX_HOME=str(root/".codex"), XDG_CONFIG_HOME=str(root/"config"),
                   XDG_CACHE_HOME=str(root/"cache"), TMUX_TMPDIR=str(root), PATH=os.environ["PATH"])
        if plain:
            env["PLAIN"] = "1"
        result = {}
        for sha in shas + shas[::-1]:
            for line in sp.check_output([bins[sha]], cwd=root, env=env, text=True).splitlines():
                key, ns = line.split()
                result.setdefault(sha, {}).setdefault(key, []).append(int(ns))
        print(json.dumps(dict(titles="plain" if plain else "mixed", platform=platform.platform(), rust=sp.check_output(["rustc","--version"],text=True).strip(),
                              samples_ns=result, median_ns={sha:{k:statistics.median(v) for k,v in rows.items()}
                                                           for sha,rows in result.items()}), indent=2))

if __name__ == "__main__":
    main()
