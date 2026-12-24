//! Build storage across linked worktrees. Existing output folders are read-only.
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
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

fn directory(common: &Path) -> io::Result<PathBuf> {
    let dir = common.join("mallee-builds");
    if dir.is_symlink() { return Err(io::Error::other("refusing linked build storage")); }
    Ok(dir)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Owner {
    cwd: PathBuf,
    profile: String,
    key: String,
    generation: String,
}

fn owner(slot: &Path) -> io::Result<Owner> {
    let file = slot.join("owner.json");
    if slot.is_symlink() || slot.join("active").is_symlink() || file.is_symlink() || slot.join("out").is_symlink() {
        return Err(io::Error::other(format!("refusing linked build storage at {}", slot.display())));
    }
    let record: Owner = serde_json::from_slice(&fs::read(file)?)?;
    if slot.file_name() != Some(OsStr::new(&record.key)) { return Err(io::Error::other("build record does not match its folder")); }
    Ok(record)
}

/// Reuse only for identical invocations in this checkout. Other build systems can use MALLEE_BUILD_DIR.
pub(crate) fn prepare(common: &Path, cwd: &Path, profile: &OsStr, argv: &[OsString], command: &mut Command) -> io::Result<File> {
    let profile = profile.to_str().filter(|s| !s.is_empty()).ok_or_else(|| io::Error::other("name a build profile"))?;
    let mut hash = Sha256::new();
    let mut add = |value: &OsStr| { hash.update(value.as_bytes()); hash.update([0]); };
    add(cwd.as_os_str());
    add(OsStr::new(profile));
    for arg in argv { add(arg); }
    for name in ["RUSTUP_TOOLCHAIN", "RUSTC", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET", "CC", "CXX", "CFLAGS", "CXXFLAGS"] {
        add(&std::env::var_os(name).unwrap_or_default());
    }
    let key = crate::hex(&hash.finalize()[..16]);
    let dir = directory(common)?;
    let slot = dir.join(&key);
    let _guard = crate::files::turn(&slot).map_err(io::Error::other)?;
    if slot.symlink_metadata().is_ok() {
        let old = owner(&slot)?;
        if old.cwd != cwd || old.profile != profile { return Err(io::Error::other("build profile mismatch")); }
    } else {
        fs::create_dir(&slot)?;
    }
    let lock = File::options().create(true).truncate(false).write(true).open(slot.join("active"))?;
    lock.try_lock().map_err(io::Error::other)?;
    let mut bytes = [0; 12];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let record = Owner { cwd: cwd.into(), profile: profile.into(), key, generation: crate::hex(&bytes) };
    crate::files::write(&slot.join("owner.json"), &serde_json::to_string(&record)?).map_err(io::Error::other)?;
    let out = slot.join("out");
    fs::create_dir_all(&out)?;
    command.env("MALLEE_BUILD_DIR", &out).env("CARGO_TARGET_DIR", &out).env("CARGO_BUILD_BUILD_DIR", &out);
    rustix::io::fcntl_setfd(&lock, rustix::io::FdFlags::empty())?;
    Ok(lock)
}
