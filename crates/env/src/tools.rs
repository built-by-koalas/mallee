//! What of this computer's home goes into an environment: tools' files and logins (`[tools]`),
//! and a person's own setup (`[dotfiles]`): files, packages, setup commands, and the files that
//! belong on the machine the environment runs on.

use crate::{Env, Tools, Worktree, clean, shell_join};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MARKER: &str = ".placed-by-mallee";

impl Env {
    /// Tools' files carried into the running environment's home; with `with_credentials`, their
    /// logins placed too (0600, never over one mallee did not place). What it did is said to `out`.
    pub fn carry_tools(&self, wt: &Worktree, tools: &Tools, with_credentials: bool, out: &mut dyn Write) -> Result<(), String> {
        let name = self.running(wt)?;
        let home = self.engine.exec(&name, &["sh", "-c", "echo $HOME"])?.trim().to_string();
        for entry in &tools.copy {
            let source = match resolve_one_hop(entry) {
                Ok(s) => s,
                Err(e) => {
                    let _ = writeln!(out, "⚠ {e}");
                    continue;
                }
            };
            let target = crate::join(&home, &relative_to_home(entry));
            match self.copy_into(&name, &source, &target) {
                Ok(()) => drop(writeln!(out, "carried {entry}")),
                Err(e) => drop(writeln!(out, "⚠ {entry}: {e}")),
            }
        }
        if !with_credentials {
            if !tools.credentials.is_empty() {
                let _ = writeln!(out, "{} credential(s) left behind — `--credentials` moves them", tools.credentials.len());
            }
            return Ok(());
        }
        let _ = writeln!(out, "these files may hold tokens for services other than the tool — anything in them can act as you:");
        for entry in &tools.credentials {
            let _ = writeln!(out, "  {entry}");
        }
        for entry in &tools.credentials {
            match self.place_credential(&name, &home, entry) {
                Ok(()) => drop(writeln!(out, "placed {entry} (0600)")),
                Err(e) => drop(writeln!(out, "⚠ {entry}: {e}")),
            }
        }
        Ok(())
    }

    /// `source` (a file or folder here, its links followed) put at `target` in the container.
    fn copy_into(&self, container: &str, source: &Path, target: &str) -> Result<(), String> {
        let dir = parent(target);
        self.engine.exec(container, &["mkdir", "-p", &dir])?;
        let mut tar = Command::new("tar")
            .arg("-C")
            .arg(source.parent().unwrap_or(Path::new("/")))
            .args(["-c", "-h", "-f", "-"])
            .arg(source.file_name().unwrap_or_default())
            .env("COPYFILE_DISABLE", "1")
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let pipe = tar.stdout.take().map(Stdio::from).unwrap_or_else(Stdio::null);
        let done = self.engine.exec_stdin(container, &dir, &["tar".into(), "-x".into(), "-f".into(), "-".into()], pipe);
        let _ = tar.wait();
        done
    }

    fn place_credential(&self, container: &str, home: &str, entry: &str) -> Result<(), String> {
        let source = resolve_one_hop(entry)?;
        let target = crate::join(home, &relative_to_home(entry));
        let present = self.engine.exec(container, &["test", "-e", &target]).is_ok();
        let ours = self.engine.exec(container, &["test", "-e", &format!("{target}{MARKER}")]).is_ok();
        if present && !ours {
            return Err("there is already a login there that mallee did not place — remove it inside the environment first, or leave it alone".into());
        }
        let data = std::fs::read(&source).map_err(|e| e.to_string())?;
        let dir = parent(&target);
        self.engine.exec(container, &["mkdir", "-p", &dir])?;
        let (reader, mut writer) = std::io::pipe().map_err(|e| e.to_string())?;
        let feed = std::thread::spawn(move || writer.write_all(&data));
        let placed = self.engine.exec_stdin(container, &dir, &["sh".into(), "-c".into(), format!("umask 077 && cat > {}", shell_join(std::slice::from_ref(&target)))], Stdio::from(reader));
        let _ = feed.join();
        placed?;
        self.engine.exec(container, &["chmod", "600", &target])?;
        self.engine.exec(container, &["sh", "-c", &format!("date > {}", shell_join(&[format!("{target}{MARKER}")]))]).map(drop)
    }

    /// The person's setup put in place for the running environment: the machine's files on the
    /// machine it runs on, missing packages installed, the environment's files carried in, and
    /// their setup commands run. What it did is said to `out`.
    pub fn apply_dotfiles(&self, wt: &Worktree, out: &mut dyn Write) -> Result<(), String> {
        let name = self.running(wt)?;
        let dotfiles = &self.config.dotfiles;
        if let Err(e) = self.copy_machine_dotfiles(out) {
            let _ = writeln!(out, "⚠ dotfiles: {e}");
        }
        if !dotfiles.packages.is_empty() {
            // the package, not a command of its name: ripgrep installs rg
            let missing: Vec<&str> = dotfiles
                .packages
                .iter()
                .filter(|p| self.engine.exec(&name, &["sh", "-c", &format!("dpkg -s {p} >/dev/null 2>&1 || command -v {p}")]).is_err())
                .map(String::as_str)
                .collect();
            if !missing.is_empty() {
                let _ = writeln!(out, "installing {}", missing.join(" "));
                let install = format!("command -v apt-get >/dev/null && [ \"$(id -u)\" = 0 ] && DEBIAN_FRONTEND=noninteractive apt-get update -qq >/dev/null && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends {} >/dev/null", missing.join(" "));
                if let Err(e) = self.engine.exec(&name, &["sh", "-c", &install]) {
                    let _ = writeln!(out, "⚠ packages: {e}");
                }
            }
        }
        // in the home, to the same place in the environment's; an absolute path outside it, to
        // that same path (a config that sources /opt/homebrew/share/… works unchanged)
        let mut in_home = vec![];
        for entry in &dotfiles.env {
            if !outside_home(entry) {
                in_home.push(entry.clone());
                continue;
            }
            // listed by the person themselves: its links followed wherever they go
            let carried = std::fs::canonicalize(entry).map_err(|e| e.to_string()).and_then(|source| self.copy_into(&name, &source, &clean(entry)));
            match carried {
                Ok(()) => drop(writeln!(out, "carried {entry}")),
                Err(e) => drop(writeln!(out, "⚠ {entry}: {e}")),
            }
        }
        if !in_home.is_empty() {
            self.carry_tools(wt, &Tools { copy: in_home, ..Tools::default() }, false, out)?;
        }
        for command in &dotfiles.setup {
            if let Err(e) = self.engine.exec(&name, &["sh", "-lc", command]) {
                let _ = writeln!(out, "⚠ dotfiles setup {command:?}: {e}");
            }
        }
        Ok(())
    }

    /// The machine's dotfiles copied into the home of the machine the environment runs on (a
    /// running tmux there rereads its config); nothing here, where they already are.
    pub fn copy_machine_dotfiles(&self, out: &mut dyn Write) -> Result<(), String> {
        let entries = &self.config.dotfiles.machine;
        if !self.remote() || entries.is_empty() {
            return Ok(());
        }
        self.copy_to_machine(entries).map_err(|e| format!("{}: {e}", self.machine_name()))?;
        let _ = writeln!(out, "dotfiles on {}: {}", self.machine_name(), entries.join(" "));
        Ok(())
    }

    fn copy_to_machine(&self, entries: &[String]) -> Result<(), String> {
        let home = home()?;
        let rel: Vec<String> = entries.iter().map(|e| relative_to_home(e)).filter(|r| home.join(r).exists()).map(|r| clean(&r)).collect();
        if rel.is_empty() {
            return Ok(());
        }
        let mut create = Command::new("tar").arg("-C").arg(&home).arg("-chf").arg("-").args(&rel).env("COPYFILE_DISABLE", "1").stdout(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let mut extract = Command::new("sh");
        extract.args(["-c", "tar -C \"$HOME\" -xf - && { tmux source-file \"$HOME/.tmux.conf\" 2>/dev/null || true; }"]);
        let pipe = create.stdout.take().map(Stdio::from).unwrap_or_else(Stdio::null);
        let ran = self.engine.at.command(&extract, false).stdin(pipe).output();
        let created = create.wait();
        let out = ran.map_err(|e| e.to_string())?;
        let said = |status| format!("{}: {}", crate::engine::exit_text(status), String::from_utf8_lossy(&[out.stdout.as_slice(), out.stderr.as_slice()].concat()).trim());
        if !out.status.success() {
            return Err(said(out.status));
        }
        match created {
            Ok(s) if !s.success() => Err(said(s)),
            _ => Ok(()),
        }
    }
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).ok_or_else(|| "$HOME is not defined".into())
}

/// A slash path's folder.
fn parent(path: &str) -> String {
    match path.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => path[..i].into(),
        None => ".".into(),
    }
}

/// An entry of the config (`~/…` or a path) as a file here: a link followed once, and only to
/// somewhere in the home.
pub fn resolve_one_hop(entry: &str) -> Result<PathBuf, String> {
    let expanded = expand_home(entry)?;
    let meta = std::fs::symlink_metadata(&expanded).map_err(|_| format!("{entry} is not there"))?;
    if !meta.file_type().is_symlink() {
        return Ok(expanded);
    }
    let mut target = std::fs::read_link(&expanded).map_err(|e| e.to_string())?;
    if !target.is_absolute() {
        target = expanded.parent().unwrap_or(Path::new("/")).join(target);
    }
    if !target.to_string_lossy().starts_with(&*home()?.to_string_lossy()) {
        return Err(format!("{entry} points outside your home directory, at {} — mallee will not carry that", target.display()));
    }
    Ok(target)
}

fn expand_home(entry: &str) -> Result<PathBuf, String> {
    match entry.strip_prefix('~') {
        None => Ok(entry.into()),
        Some(rest) => Ok(home()?.join(rest.trim_start_matches('/'))),
    }
}

/// Where an entry goes under a home: its path under this one's, else its name.
fn relative_to_home(entry: &str) -> String {
    if let Some(rest) = entry.strip_prefix("~/") {
        return rest.into();
    }
    if let Ok(home) = home()
        && let Ok(rel) = Path::new(entry).strip_prefix(&home)
    {
        return rel.to_string_lossy().into_owned();
    }
    Path::new(entry).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| entry.into())
}

/// An absolute path outside the home.
fn outside_home(entry: &str) -> bool {
    if !Path::new(entry).is_absolute() {
        return false;
    }
    home().map_or(true, |h| Path::new(entry).strip_prefix(h).is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_followed_once_and_not_out_of_home() {
        let home = home().unwrap();
        let dir = std::env::temp_dir().join(format!("mallee-env-hop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", dir.join("out")).unwrap();
        let out = dir.join("out").to_string_lossy().into_owned();
        if !dir.starts_with(&home) {
            // a temp folder outside the home: the link out of it is refused as any would be
            assert!(resolve_one_hop(&out).unwrap_err().contains("points outside your home directory"));
        }
        assert!(resolve_one_hop("/no/such/file").unwrap_err().ends_with("is not there"));
        assert_eq!(relative_to_home("~/.config/gh/hosts.yml"), ".config/gh/hosts.yml");
        assert_eq!(relative_to_home(&home.join(".zshrc").to_string_lossy()), ".zshrc");
        assert_eq!(relative_to_home("/opt/x/tool"), "tool");
        assert!(outside_home("/opt/homebrew/share/x") && !outside_home("~/.zshrc") && !outside_home(&home.join("a").to_string_lossy()));
        assert_eq!((parent("/root/.config/gh"), parent("/x")), ("/root/.config".to_string(), "/".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
