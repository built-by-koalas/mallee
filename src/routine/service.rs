use std::path::Path;

fn absolute(path: &Path) -> Result<&str, String> {
    path.to_str()
        .filter(|s| path.is_absolute() && !s.contains(char::is_control) && !s.contains(['\u{fffe}', '\u{ffff}']))
        .ok_or_else(|| "Expected an absolute UTF-8 path without control or invalid XML characters".into())
}

pub(super) fn render(kind: &str, exe: &Path, cwd: &Path, key: &str) -> Result<String, String> {
    let name = format!("mallee-routine-{key}");
    match kind {
        "launchd" | "systemd" => {}
        _ => return Err("Unknown routine service kind".into()),
    }

    let exe = absolute(exe)?;
    let cwd = absolute(cwd)?;
    let home = std::env::var_os("HOME").ok_or("HOME is missing")?;
    let home = absolute(Path::new(&home))?;
    // env treats arguments containing '=' as assignments and PATH splits on ':'.
    if exe.contains('=') || home.contains(':') {
        return Err("Unsupported '=' in executable or ':' in HOME".into());
    }
    let path = format!("{home}/.local/bin:{home}/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin");

    if kind == "launchd" {
        let xml = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        return Ok(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
<key>Label</key><string>{name}</string>
<key>WorkingDirectory</key><string>{}</string>
<key>ProgramArguments</key>
<array>
<string>/usr/bin/env</string><string>-i</string>
<string>HOME={}</string><string>PATH={}</string>
<string>{}</string><string>routine</string><string>watch</string>
</array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
</dict>
</plist>
"#,
            xml(cwd),
            xml(home),
            xml(&path),
            xml(exe)
        ));
    }

    // WorkingDirectory is a raw directive, not an ExecStart argument.
    if cwd.ends_with([' ', '\\']) || cwd.split('/').any(|part| part == "..") {
        return Err("Unsupported systemd working directory".into());
    }
    // The ':' prefix disables $ expansion. Specifiers still expand in both directives.
    let arg = |s: &str| s.replace('%', "%%").replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!(
        r#"[Unit]
Description=Mallee routine watch

[Service]
Type=simple
Restart=on-failure
RestartSec=30
WorkingDirectory={}
ExecStart=:/usr/bin/env -i "HOME={}" "PATH={}" "{}" routine watch

[Install]
WantedBy=default.target
"#,
        cwd.replace('%', "%%"),
        arg(home),
        arg(&path),
        arg(exe)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_paths_and_foreground_watch() {
        let exe = Path::new(r#"/a b/%i$HOME"\&<>"#);
        let cwd = Path::new("/work tree/%h & $x");
        let plist = render("launchd", exe, cwd, "abc").unwrap();
        assert!(plist.contains("<string>mallee-routine-abc</string>"));
        assert!(plist.contains(r#"<string>/a b/%i$HOME"\&amp;&lt;&gt;</string>"#));
        assert!(plist.contains(
            "<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>"
        ));
        let unit = render("systemd", exe, cwd, "abc").unwrap();
        assert!(unit.contains("WorkingDirectory=/work tree/%%h & $x\n"));
        assert!(unit.contains("ExecStart=:/usr/bin/env -i \"HOME="));
        assert!(unit.contains(r#""/a b/%%i$HOME\"\\&<>" routine watch"#));
        assert!(unit.contains("/.local/bin:") && unit.contains("/.cargo/bin:"));
    }

    #[test]
    fn rejects_ambiguous_paths_and_unknown_kinds() {
        let root = Path::new("/");
        for bad in ["relative", "/bad\nline", "/a=b"] {
            assert!(render("launchd", Path::new(bad), root, "abc").is_err());
        }
        for bad in ["/end ", "/end\\", "/a/../b"] {
            assert!(render("systemd", root, Path::new(bad), "abc").is_err());
        }
        assert!(render("other", root, root, "abc").is_err());
    }
}
