//! `mallee-preview http://localhost:PORT/ dark|light`: one window on one port. mallee-desktop writes `show`, `dark` and
//! `light` to its stdin, a line each, and the window closes when stdin does, so it never outlives the app.

use gtk::{
    Align, Button, HeaderBar, IconSize, Settings, WindowType,
    glib::{self, ControlFlow, IOCondition, Propagation},
    prelude::*,
};
use std::{fs::File, io::Read, os::fd::{AsFd, AsRawFd}, process::ExitCode};
use webkit2gtk::{
    NavigationPolicyDecision, NavigationPolicyDecisionExt, NavigationType, PolicyDecision, PolicyDecisionExt, PolicyDecisionType,
    ResponsePolicyDecision, ResponsePolicyDecisionExt, URIRequestExt, URIResponseExt, WebView, WebViewExt,
};

/// Where an address opens.
#[derive(Debug, PartialEq)]
enum Opens {
    Here,
    Browser,
    /// Any other scheme: the system would hand it to whichever app takes it.
    Nowhere,
}

/// The port of a page this computer serves over http, which is all the window shows.
fn local(url: &str) -> Option<u16> {
    let host = url.strip_prefix("http://")?.split(['/', '?', '#']).next()?;
    // WebKit leaves port 80 out of an address.
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    if matches!(name, "localhost" | "127.0.0.1") { port.parse().ok() } else { None }
}

fn opens(url: &str, port: u16) -> Opens {
    if local(url) == Some(port) {
        Opens::Here
    } else if url.starts_with("http://") || url.starts_with("https://") {
        Opens::Browser
    } else {
        Opens::Nowhere
    }
}

/// The address a page may not go to in this window, if this decision is about one.
fn away(decision: &PolicyDecision, kind: PolicyDecisionType, port: u16) -> Option<String> {
    let (url, page) = if kind == PolicyDecisionType::NavigationAction {
        let action = decision.downcast_ref::<NavigationPolicyDecision>()?.navigation_action()?;
        let url = action.request()?.uri()?;
        // A clicked link leaves before anything is asked of its server. Other moves can be a frame's, which goes where
        // it likes on the web and has these schemes of its own; the page's are caught by their response.
        let frame = opens(&url, port) == Opens::Browser || ["about:", "blob:", "data:"].iter().any(|own| url.starts_with(own));
        (url, action.navigation_type() == NavigationType::LinkClicked || !frame)
    } else {
        let response = decision.downcast_ref::<ResponsePolicyDecision>()?;
        (response.response()?.uri()?, response.is_main_frame_main_resource())
    };
    (page && opens(&url, port) != Opens::Here).then(|| url.into())
}

fn button(icon: &str, label: &str) -> Button {
    let button = Button::from_icon_name(Some(icon), IconSize::Button);
    button.set_tooltip_text(Some(label));
    button.set_valign(Align::Center);
    if let Some(named) = button.accessible() {
        named.set_name(label);
    }
    button
}

fn dark(on: bool) {
    // Pages see it too, as prefers-color-scheme.
    if let Some(settings) = Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(on);
    }
}

pub fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((url, port)) = args.first().and_then(|url| Some((url, local(url)?))) else {
        eprintln!("usage: mallee-preview http://localhost:PORT/ [dark|light]");
        return ExitCode::from(2);
    };
    // The desktop entry's name, so the window has Mallee's icon and sits with its window.
    glib::set_prgname(Some("mallee-desktop"));
    if let Err(e) = gtk::init() {
        eprintln!("mallee-preview: {e}");
        return ExitCode::FAILURE;
    }
    dark(args.get(1).is_some_and(|scheme| scheme == "dark"));

    let title = format!("localhost:{port}");
    let window = gtk::Window::new(WindowType::Toplevel);
    window.set_title(&title);
    window.set_default_size(1100, 760);
    let bar = HeaderBar::builder().title(&title).subtitle(url).show_close_button(true).build();
    let (back, forward) = (button("go-previous-symbolic", "Back"), button("go-next-symbolic", "Forward"));
    let (reload, browser) = (button("view-refresh-symbolic", "Reload"), button("web-browser-symbolic", "Open in browser"));
    back.set_sensitive(false);
    forward.set_sensitive(false);
    for button in [&back, &forward, &reload] {
        bar.pack_start(button);
    }
    bar.pack_end(&browser);
    window.set_titlebar(Some(&bar));
    let web = WebView::new();
    window.add(&web);

    let leave = {
        let window = window.clone();
        move |url: &str| {
            if opens(url, port) == Opens::Browser
                && let Err(e) = gtk::show_uri_on_window(Some(&window), url, gtk::current_event_time())
            {
                eprintln!("mallee-preview: {e}");
            }
        }
    };

    let page = web.clone();
    back.connect_clicked(move |_| page.go_back());
    let page = web.clone();
    forward.connect_clicked(move |_| page.go_forward());
    let page = web.clone();
    reload.connect_clicked(move |_| page.reload());
    // The bar only ever shows the port's own addresses, by a load or by the page's own script.
    let (shown, go) = (bar.clone(), window.clone());
    browser.connect_clicked(move |_| {
        let url = shown.subtitle().unwrap_or_default();
        if let Err(e) = gtk::show_uri_on_window(Some(&go), &url, gtk::current_event_time()) {
            eprintln!("mallee-preview: {e}");
        }
    });
    web.connect_uri_notify(move |web| {
        if let Some(url) = web.uri().filter(|url| opens(url, port) == Opens::Here) {
            bar.set_subtitle(Some(&url));
        }
    });
    if let Some(list) = web.back_forward_list() {
        let page = web.clone();
        list.connect_local("changed", false, move |_| {
            back.set_sensitive(page.can_go_back());
            forward.set_sensitive(page.can_go_forward());
            None
        });
    }

    let out = leave.clone();
    web.connect_decide_policy(move |_, decision, kind| match away(decision, kind, port) {
        Some(url) => {
            decision.ignore();
            out(&url);
            true
        }
        None => false,
    });
    web.connect_create(move |web, action| {
        if let Some(url) = action.request().and_then(|request| request.uri()) {
            match opens(&url, port) {
                Opens::Here => web.load_uri(&url),
                _ => leave(&url),
            }
        }
        None
    });

    window.connect_delete_event(|_, _| {
        gtk::main_quit();
        Propagation::Proceed
    });
    let mut asks = match std::io::stdin().as_fd().try_clone_to_owned() {
        Ok(stdin) => File::from(stdin),
        Err(e) => {
            eprintln!("mallee-preview: {e}");
            return ExitCode::FAILURE;
        }
    };
    web.load_uri(url);
    window.show_all();
    web.grab_focus();
    glib::unix_fd_add_local(asks.as_raw_fd(), IOCondition::IN | IOCondition::HUP, move |_, _| {
        let mut buf = [0; 256];
        let read = asks.read(&mut buf).unwrap_or(0);
        if read == 0 {
            gtk::main_quit();
            return ControlFlow::Break;
        }
        for ask in String::from_utf8_lossy(&buf[..read]).lines() {
            match ask {
                "show" => {
                    // Wayland raises only a window with a token from the app in front, which gpui can't hand over. A
                    // window that is shown anew does come up in front.
                    if !window.is_active() && window.display().type_().name() == "GdkWaylandDisplay" {
                        window.hide();
                    }
                    window.present();
                }
                scheme => dark(scheme == "dark"),
            }
        }
        ControlFlow::Continue
    });
    gtk::main();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_page_this_computer_serves_is_an_address() {
        for (url, port) in [
            ("http://localhost:5173/", 5173),
            ("http://localhost:5173", 5173),
            ("http://127.0.0.1:5173/a?b#c", 5173),
            ("http://localhost:5173?q", 5173),
            ("http://localhost/", 80),
        ] {
            assert_eq!(local(url), Some(port), "{url}");
        }
        for url in [
            "",
            "localhost:5173",
            "https://localhost:5173/",
            "file:///etc/hosts",
            "http://example.com:5173/",
            "http://localhost.example.com:5173/",
            "http://localhost:5173@example.com/",
            "http://localhost:5173\\@example.com/",
            "http://me@localhost:5173/",
            "http://0.0.0.0:5173/",
            "http://localhost:99999/",
            "http://localhost:/",
        ] {
            assert_eq!(local(url), None, "{url}");
        }
    }

    #[test]
    fn the_port_stays_the_web_leaves_and_other_schemes_go_nowhere() {
        for (url, to) in [
            ("http://localhost:5173/docs", Opens::Here),
            ("http://127.0.0.1:5173/docs", Opens::Here),
            // Another port whose number starts the same is another server.
            ("http://localhost:51730/", Opens::Browser),
            ("https://localhost:5173/", Opens::Browser),
            ("https://example.com/", Opens::Browser),
            ("file:///etc/hosts", Opens::Nowhere),
            ("mailto:koala@example.com", Opens::Nowhere),
            ("javascript:alert(1)", Opens::Nowhere),
            ("about:blank", Opens::Nowhere),
        ] {
            assert_eq!(opens(url, 5173), to, "{url}");
        }
    }
}
