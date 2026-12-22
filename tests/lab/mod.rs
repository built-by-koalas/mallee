//! A folder for one test, and the end of every tmux server under it when the test is over: passed, failed,
//! panicked, or killed by Ctrl-C, which runs no `Drop`.
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

pub struct Lab {
    dir: tempfile::TempDir,
    /// Waits on a pipe only this process holds, which closes however this process ends.
    watch: Child,
}

impl Lab {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // its own process group: a Ctrl-C at the terminal reaches the test, not this
        let mut watch = Command::new("sh")
            .args(["-c", r#"echo; read -r _; find "$1" -type s -exec tmux -S {} kill-server \; 2>/dev/null"#, "sh"])
            .arg(dir.path().canonicalize().unwrap())
            .stdin(Stdio::piped()).stdout(Stdio::piped()).process_group(0).spawn().unwrap();
        watch.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
        Self { dir, watch }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        drop(self.watch.stdin.take());
        let _ = self.watch.wait();
    }
}
