//! Before any test of a test binary runs, every way to a person's tmux is taken out of its environment: what starts tmux by
//! itself, and not through mallee-mux, then reaches only a socket the test named; with none named it fails. Each test binary of this crate takes this file in.

extern "C" fn own_tmux() {
    // (the test of mallee-mux's own guard wants nothing set)
    if std::env::var_os("MALLEE_TEST_NO_SOCKET").is_some() { return; }
    let persons = |socket: &str| !mallee_mux::tmux::private(std::path::Path::new(socket));
    // SAFETY: this runs before main, so no other thread reads or writes the environment meanwhile
    unsafe {
        if std::env::var("TMUX").is_ok_and(|t| persons(t.split(',').next().unwrap_or_default())) {
            std::env::remove_var("TMUX");
            std::env::remove_var("TMUX_PANE");
        }
        if std::env::var("MALLEE_MUX_TMUX_SOCKET").is_ok_and(|s| persons(&s)) { std::env::remove_var("MALLEE_MUX_TMUX_SOCKET"); }
        if std::env::var("TMUX_TMPDIR").map_or(true, |d| persons(&format!("{d}/tmux-0/default"))) {
            // (no folder: tmux can make no socket there and says so; a folder that isn't there would send it to /tmp)
            std::env::set_var("TMUX_TMPDIR", "/dev/null");
        }
    }
}

#[used]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(not(target_os = "macos"), unsafe(link_section = ".init_array"))]
static OWN_TMUX: extern "C" fn() = own_tmux;
