//! The preview's window on Linux, a program of its own: gpui has no native views there, GTK needs the main loop to
//! itself, and only this program links WebKitGTK, so mallee-desktop runs without it and opens the browser instead.

#[cfg(target_os = "linux")]
mod window;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    window::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {}
