//! Inspect the executable that was actually invoked. Never run other copies found on PATH.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{env, fs, io::{self, Error, Write}, os::unix::fs::PermissionsExt, path::{Path, PathBuf}, process::Command};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn copies(path: &std::ffi::OsStr) -> Vec<PathBuf> {
    let mut found = vec![];
    for dir in env::split_paths(path) {
        if let Ok(file) = dir.join("mallee").canonicalize()
            && file.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            && !found.contains(&file)
        {
            found.push(file);
        }
    }
    found
}

#[derive(Deserialize)]
struct Release { tag_name: String, assets: Vec<Asset> }
#[derive(Deserialize)]
struct Asset { name: String, id: u64, digest: Option<String> }

fn github(endpoint: &str) -> io::Result<Vec<u8>> {
    let mut curl = Command::new("curl");
    curl.args(["-fsSL", &format!("https://api.github.com/repos/built-by-koalas/mallee/releases/{endpoint}")]);
    if endpoint != "latest" { curl.args(["-H", "Accept: application/octet-stream"]); }
    let out = curl.output().map_err(|e| Error::other(format!("curl is needed to check for releases ({e})")))?;
    if !out.status.success() { return Err(Error::other(String::from_utf8_lossy(&out.stderr).into_owned())); }
    Ok(out.stdout)
}

fn digest(bytes: &[u8]) -> String {
    let hex: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

fn version(s: &str) -> io::Result<[u32; 3]> {
    let invalid = || Error::other(format!("unexpected release version {s}"));
    let mut parts = s.split('.');
    let mut next = || parts.next().and_then(|v| v.parse().ok()).ok_or_else(invalid);
    let result = [next()?, next()?, next()?];
    if parts.next().is_some() { return Err(invalid()); }
    Ok(result)
}

pub fn run(args: &[String]) -> io::Result<()> {
    let check = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["version" | "--version" | "-V"] => None,
        ["update"] => Some(false),
        ["update", "--check"] => Some(true),
        _ => return Err(Error::other("usage: mallee version | mallee update [--check]")),
    };
    let exe = env::current_exe()?.canonicalize()?;
    println!("mallee {VERSION}");
    println!("Running  {}", exe.display());
    let found = copies(&env::var_os("PATH").unwrap_or_default());
    if found.iter().any(|p| p != &exe) {
        eprintln!("Multiple Mallee installations. PATH order (first wins):");
        for path in &found { eprintln!("  {}", path.display()); }
        if found.first() != Some(&exe) { eprintln!("A plain mallee command may launch a different copy."); }
    }
    let Some(check) = check else { return Ok(()); };
    let release: Release = serde_json::from_slice(&github("latest")?)?;
    let tag = release.tag_name;
    println!("Latest   {tag}");
    if version(tag.strip_prefix('v').unwrap_or(&tag))? <= version(VERSION)? {
        println!("No newer release.");
        return Ok(());
    }
    let (suffix, manager) = if exe == Path::new("/usr/bin/mallee") {
        if Path::new("/etc/debian_version").exists() { (".deb", Some("apt")) }
        else if Path::new("/etc/fedora-release").exists() { (".rpm", Some("dnf")) }
        else { return Err(Error::other("use your system package manager")); }
    } else { ("", None) };
    let cli = format!("mallee-{}-{}", env::consts::OS, env::consts::ARCH);
    let name = format!("{cli}{suffix}");
    let asset = release.assets.iter().find(|a| a.name == name)
        .ok_or_else(|| Error::other(format!("no {name} in {tag}")))?;
    println!("Update   {name} → {}", exe.display());
    if check { return Ok(()); }
    let bytes = github(&format!("assets/{}", asset.id))?;
    if bytes.is_empty() || asset.digest != Some(digest(&bytes)) {
        return Err(Error::other("missing or mismatched GitHub SHA-256 digest, update cancelled"));
    }
    if let Some(manager) = manager {
        let dir = tempfile::tempdir()?;
        let package = dir.path().join(name);
        fs::write(&package, bytes)?;
        if !Command::new("/usr/bin/sudo").args([manager, "install"]).arg(package).status()?.success() {
            return Err(Error::other("package installation failed"));
        }
        let installed = digest(&fs::read(&exe)?);
        if !release.assets.iter().any(|a| a.name == cli && a.digest.as_ref() == Some(&installed)) {
            return Err(Error::other("installed CLI does not match the release. Check mallee version"));
        }
    } else {
        let mut tmp = tempfile::NamedTempFile::new_in(exe.parent().unwrap())?;
        tmp.write_all(&bytes)?;
        tmp.as_file().set_permissions(fs::Permissions::from_mode(0o755))?;
        tmp.as_file().sync_all()?;
        tmp.persist(&exe)?;
    }
    println!("Restart Mallee to use {tag}. Open sessions keep their previous version.");
    Ok(())
}
