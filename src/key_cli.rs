use mallee::keys::{PREFIX, WORKSPACE_PREFIX, file, source, effective};

/// "Edit keys…": the file, written with a guide first if there is none, opened in the text editor
/// (macOS's open -t, else xdg-open). What was done, said; saved, it is read again at once.
pub fn edit() -> String {
    let f = file();
    if !f.exists() {
        let guide = format!("# mallee's keys. Saved, they are read again at once.\n\
# [terminal]: the terminal mallee, a key = the key it stands for (\"none\" takes it away)\n\
\n\
# Run mallee keys to see the names and current bindings. Use \"none\" to disable.\n\
prefix = \"{PREFIX}\"\n\
workspace-prefix = \"{WORKSPACE_PREFIX}\"\n\n\
[terminal]\n# \"ctrl-y\" = \"ctrl-r\"\n\n\
[panes]\n# new-tab = \"t\"\n\n\
[workspace]\n# layout = \"i\"\n\n\
[sidebar]\n# close = \"x\"\n\n\
[worktrees]\n# new-worktree = \"c\"\n\n\
[layout]\n# save = [\"enter\", \"s\"]\n\n\
[questions]\n# up = [\"up\", \"k\"]\n# down = [\"down\", \"j\"]\n");
        if let Err(e) = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&f, guide)) {
            return format!("{}: {e}", f.display());
        }
    }
    let opener = if cfg!(target_os = "macos") { ("open", vec!["-t"]) } else { ("xdg-open", vec![]) };
    match std::process::Command::new(opener.0).args(&opener.1).arg(&f).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() {
        Ok(_) => format!("{} opened: saved, it is read again at once", f.display()),
        Err(_) => format!("keys are in {}", f.display()),
    }
}

pub fn run(args: &[String]) -> Result<(), String> {
    let usage = "mallee keys [show | check] · print terminal bindings or check keys.toml";
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["show"] => println!("# {}\n{}", file().display(), effective(&source()?)?),
        ["check"] => { effective(&source()?)?; println!("Valid shortcuts · {}", file().display()); }
        ["help" | "--help" | "-h"] => println!("{usage}\n{}", file().display()),
        _ => return Err(usage.into()),
    }
    Ok(())
}
