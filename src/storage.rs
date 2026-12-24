//! Build storage across linked worktrees. Existing output folders are read-only.
use std::io;
use std::path::Path;
use std::process::Command;

const GIB: u64 = 1 << 30;

pub(crate) fn space(path: &Path, show: bool) -> io::Result<()> {
    let disk = rustix::fs::statvfs(path)?;
    let free = disk.f_bavail.saturating_mul(disk.f_frsize);
    let minimum = std::env::var("MALLEE_MIN_FREE_GIB").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(5);
    if show { println!("{:.2} GiB free on the volume containing {}", free as f64 / GIB as f64, path.display()); }
    if free < minimum.saturating_mul(GIB) {
        eprintln!("Low disk space at {}: {:.2} GiB free (warning below {minimum} GiB). Check mallee storage.", path.display(), free as f64 / GIB as f64);
    }
    Ok(())
}

fn usage(path: &Path) -> io::Result<u64> {
    let out = Command::new("du").arg("-sk").arg(path).output()?;
    if !out.status.success() { return Err(io::Error::other(String::from_utf8_lossy(&out.stderr).into_owned())); }
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().and_then(|s| s.parse().ok())
        .ok_or_else(|| io::Error::other(format!("could not measure {}", path.display())))
}

pub fn run(args: &[String]) -> Result<(), String> {
    if !args.is_empty() { return Err("usage: mallee storage".into()); }
    let repo = mallee_branches::Repo::open(Path::new("."))?;
    space(&repo.common, true).map_err(|e| e.to_string())?;
    let mut total = 0;
    for tree in repo.worktrees()? {
        for name in ["target", "build", "dist"] {
            let path = tree.path.join(name);
            if !path.is_dir() || path.is_symlink() { continue; }
            let size = usage(&path).map_err(|e| e.to_string())?;
            println!("{size:>10} KiB  unmanaged  {}", path.display());
            total += size;
        }
    }
    println!("{total:>10} KiB  total");
    Ok(())
}
