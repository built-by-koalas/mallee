use super::{JobInfo, Jobs};
use gpui::{Context, Task};
use mallee::remote;
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, TcpListener},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub(super) struct Forward {
    pub run: String,
    pub ready: bool,
    _task: Task<()>,
}

// An independent ssh process keeps Stop forwarding scoped to this app, even with a shared master.
struct Tunnel(Child);

impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Tunnel {
    fn connect(machine: &str, port: u16) -> Result<Self, String> {
        let prefix = remote::prefix(machine).ok_or_else(|| format!("Check the SSH target for {machine}"))?;
        let address = (Ipv4Addr::LOCALHOST, port);
        TcpListener::bind(address).map_err(|e| format!("Local port {port}: {e}"))?;
        let mut tunnel = Self(
            Command::new(&prefix[0])
                .args([
                    "-N",
                    "-T",
                    "-S",
                    "none",
                    "-o",
                    "ControlMaster=no",
                    "-o",
                    "ControlPersist=no",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "-L",
                    &format!("127.0.0.1:{port}:127.0.0.1:{port}"),
                ])
                .args(&prefix[1..])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?,
        );
        // Wait for the actual listener without making an application request to the service.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(80));
            if !tunnel.live() {
                break;
            }
            if TcpListener::bind(address).is_err_and(|e| e.kind() == ErrorKind::AddrInUse) {
                return Ok(tunnel);
            }
        }
        Err(format!("Could not forward {machine}:{port} to {}", mallee::places::this_host()))
    }

    fn live(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Jobs {
    pub(super) fn forward(&mut self, row: &JobInfo, cx: &mut Context<Self>) {
        let (Some(machine), Some(port)) = (self.checkout.machine.clone(), row.port) else { return };
        if !self.rows.contains(row) || self.forwards.contains_key(&port) {
            return;
        }
        self.error = None;
        let task = cx.spawn(async move |this, cx| {
            let start = cx.background_executor().spawn(async move { Tunnel::connect(&machine, port) }).await;
            let error = match start {
                Ok(mut tunnel) => {
                    if this
                        .update(cx, |jobs, cx| {
                            if let Some(f) = jobs.forwards.get_mut(&port) {
                                f.ready = true;
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                    while tunnel.live() {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                    }
                    format!("Forwarding :{port} ended")
                }
                Err(e) => e,
            };
            this.update(cx, |jobs, cx| {
                jobs.forwards.remove(&port);
                jobs.error = Some(error);
                cx.notify();
            })
            .ok();
        });
        self.forwards.insert(port, Forward { run: row.job.run.id.clone(), ready: false, _task: task });
        cx.notify();
    }
}
