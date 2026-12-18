//! A connection to a port inside a container, as a process whose stdin is what is sent and whose
//! stdout is what comes back. On another machine's podman it joins the container's network
//! namespace with nsenter (about 80 ms, where a podman exec can take a second on a slow box);
//! else, and when that cannot be used, it relays through the first of socat, nc, bash or python3
//! the image has.

use crate::engine::{Engine, short};
use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

/// A container's process and id on its machine, looked up once: an inspect is itself slow on a
/// slow box. And the tool each container relays through, found once.
static NAMESPACES: Mutex<Option<HashMap<String, (String, String)>>> = Mutex::new(None);
static DIALERS: Mutex<Option<HashMap<String, Dialer>>> = Mutex::new(None);

/// What relays a connection inside a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialer {
    Socat,
    Nc,
    Bash,
    Python,
}

const PYTHON_RELAY: &str = r#"
import socket,sys,threading
s=socket.create_connection(("127.0.0.1",int(sys.argv[1])))
def pump(r,w):
    try:
        while True:
            b=r.read(65536)
            if not b: break
            w.write(b); w.flush()
    finally:
        try: s.shutdown(socket.SHUT_WR)
        except OSError: pass
threading.Thread(target=pump,args=(sys.stdin.buffer,s.makefile("wb")),daemon=True).start()
pump(s.makefile("rb"),sys.stdout.buffer)
"#;

impl Dialer {
    const ALL: [Dialer; 4] = [Dialer::Socat, Dialer::Nc, Dialer::Bash, Dialer::Python];

    fn program(self) -> &'static str {
        match self {
            Dialer::Socat => "socat",
            Dialer::Nc => "nc",
            Dialer::Bash => "bash",
            Dialer::Python => "python3",
        }
    }

    fn argv(self, port: u16) -> Vec<String> {
        match self {
            Dialer::Socat => vec!["socat".into(), "-".into(), format!("TCP:127.0.0.1:{port}")],
            Dialer::Nc => vec!["nc".into(), "127.0.0.1".into(), port.to_string()],
            Dialer::Bash => vec!["bash".into(), "-c".into(), format!("exec 3<>/dev/tcp/127.0.0.1/{port}; cat <&3 & cat >&3; wait")],
            Dialer::Python => vec!["python3".into(), "-c".into(), PYTHON_RELAY.into(), port.to_string()],
        }
    }
}

impl Engine {
    fn key(&self, name: &str) -> String {
        format!("{}/{name}", self.at.prefix.join(" "))
    }

    /// A connection to `port` inside container `name`: write to its stdin, read its stdout; kill
    /// it to close.
    pub fn dial(&self, name: &str, port: u16) -> Result<Child, String> {
        if !self.at.is_here()
            && short(&self.binary) == "podman"
            && let Ok(child) = self.dial_namespace(name, port)
        {
            return Ok(child);
        }
        let dialer = self.dialer(name)?;
        let mut args: Vec<String> = ["exec", "-i", "-w", "/", name].map(String::from).to_vec();
        args.extend(dialer.argv(port));
        self.command(&args.iter().map(String::as_str).collect::<Vec<_>>(), false)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())
    }

    fn dial_namespace(&self, name: &str, port: u16) -> Result<Child, String> {
        let key = self.key(name);
        let mut last = String::new();
        for _ in 0..2 {
            let known = NAMESPACES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(&key).cloned();
            let (pid, id) = match known {
                Some(t) => t,
                None => {
                    let out = self.command(&["inspect", "--format", "{{.State.Pid}} {{.Id}}", name], false).stdin(Stdio::null()).output();
                    let said = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
                    let fields: Vec<&str> = said.split_whitespace().collect();
                    let [pid, id] = fields[..] else { return Err(format!("{name} is not running")) };
                    if pid == "0" {
                        return Err(format!("{name} is not running"));
                    }
                    let t = (pid.to_string(), id.to_string());
                    NAMESPACES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(key.clone(), t.clone());
                    t
                }
            };
            match self.namespace_conn(&pid, &id, name, port) {
                Ok(child) => return Ok(child),
                Err(e) => last = e,
            }
            // a container started again has a new process: looked up again, once
            NAMESPACES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().remove(&key);
        }
        Err(last)
    }

    /// A relay through bash in the container's network namespace; the machine first checks the
    /// process is still this container's (its id in its cgroup) and says so with one byte.
    fn namespace_conn(&self, pid: &str, id: &str, name: &str, port: u16) -> Result<Child, String> {
        let script = format!(
            "grep -q {id} /proc/{pid}/cgroup 2>/dev/null || exit 97
printf M
exec nsenter -t {pid} -U -n --preserve-credentials bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port} || exit 1; cat <&3 & cat >&3; wait'"
        );
        let mut sh = Command::new("sh");
        sh.args(["-c", &script]);
        let mut child = self.at.command(&sh, false).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let mut mark = [0u8; 1];
        let read = child.stdout.as_mut().map(|o| o.read_exact(&mut mark));
        if !matches!(read, Some(Ok(()))) || mark[0] != b'M' {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{name}: its process is not the one mallee knew"));
        }
        Ok(child)
    }

    fn dialer(&self, name: &str) -> Result<Dialer, String> {
        let key = self.key(name);
        let mut dialers = DIALERS.lock().unwrap_or_else(|e| e.into_inner());
        let dialers = dialers.get_or_insert_default();
        if let Some(d) = dialers.get(&key) {
            return Ok(*d);
        }
        let found = Dialer::ALL
            .into_iter()
            .find(|d| self.exec(name, &["sh", "-c", &format!("command -v {}", d.program())]).is_ok())
            .ok_or_else(|| format!("nothing in this image can open a connection — mallee needs one of socat, nc, bash or python3 inside {name}"))?;
        dialers.insert(key, found);
        Ok(found)
    }
}
