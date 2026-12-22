//! `mallee-preview http://localhost:PORT/ dark|light`: one window on one port. mallee-desktop writes `show`, `dark` and
//! `light` to its stdin, a line each, and the program ends when stdin does, so it never outlives the app. It writes a
//! line to stdout once WebKit has begun to load the page.

use gtk::{
    Align, Button, HeaderBar, IconSize, Settings, WindowType,
    gio,
    glib::{self, Propagation, gobject_ffi, translate::ToGlibPtr},
    prelude::*,
};
use std::{cell::{Cell, RefCell}, fs::File, io::Write, os::fd::AsFd, process::{ExitCode, exit}, ptr::null_mut, rc::Rc};
use webkit2gtk::{
    LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt, NavigationType, PolicyDecisionExt, PolicyDecisionType,
    PolicyError, URIRequestExt, WebView, WebViewExt, ffi,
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

/// Lets nothing but the port's own pages load as the page itself, whatever a script, a form or a redirect asks: WebKit
/// drops the request before anything is sent. A frame in the page goes where it likes. `then` runs once that holds.
fn hold(web: &WebView, port: u16, then: impl FnOnce() + 'static) {
    type Then = Box<dyn FnOnce(*mut ffi::WebKitUserContentFilter)>;
    unsafe extern "C" fn saved(store: *mut gobject_ffi::GObject, result: *mut gio::ffi::GAsyncResult, then: glib::ffi::gpointer) {
        // SAFETY: GIO calls back once, with the store and the pointer given below. No filter is null.
        unsafe {
            let filter = ffi::webkit_user_content_filter_store_save_finish(store.cast(), result, null_mut());
            gobject_ffi::g_object_unref(store);
            Box::from_raw(then.cast::<Then>())(filter);
        }
    }
    let own = ["localhost", r"127\\.0\\.0\\.1"].map(|host| {
        // WebKit leaves port 80 out of an address.
        let port = if port == 80 { String::new() } else { format!(":{port}") };
        format!(r#"{{"trigger":{{"url-filter":"^http://{host}{port}/"}},"action":{{"type":"ignore-previous-rules"}}}}"#)
    });
    let rules = format!(r#"[{{"trigger":{{"url-filter":".*","resource-type":["top-document"]}},"action":{{"type":"block"}}}},{}]"#, own.join(","));
    let manager = web.user_content_manager();
    let then: Then = Box::new(move |filter| {
        let Some(manager) = manager.filter(|_| !filter.is_null()) else {
            eprintln!("mallee-preview: WebKitGTK did not take the page's rules");
            exit(1);
        };
        // SAFETY: both are live; the manager keeps its own reference.
        unsafe {
            ffi::webkit_user_content_manager_add_filter(manager.to_glib_none().0, filter);
            ffi::webkit_user_content_filter_unref(filter);
        }
        then();
    });
    let folder = glib::user_cache_dir().join("mallee-preview");
    let rules = glib::Bytes::from_owned(rules);
    // SAFETY: the store copies the strings and keeps itself and the rules until it calls back.
    unsafe {
        let store = ffi::webkit_user_content_filter_store_new(folder.to_glib_none().0);
        let (name, then) = (port.to_string(), Box::into_raw(Box::new(then)));
        ffi::webkit_user_content_filter_store_save(store, name.to_glib_none().0, rules.to_glib_none().0, null_mut(), Some(saved), then.cast());
    }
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
    // Asks are read off the main thread, which can be stuck, or inside a dialog's own loop, when the app goes.
    let (send, asks) = async_channel::unbounded();
    std::thread::spawn(move || {
        for ask in std::io::stdin().lines().map_while(Result::ok) {
            let _ = send.send_blocking(ask);
        }
        // SAFETY: ends the process at once; exit handlers could wait for the main thread.
        unsafe { libc::_exit(0) }
    });
    // Only this program holds the app's pipe: a browser it starts gets stderr as its stdout.
    let up = std::io::stdout().as_fd().try_clone_to_owned();
    // SAFETY: both descriptors are open, and nothing has been written to stdout.
    unsafe { libc::dup2(2, 1) };
    let Ok(up) = up else { return ExitCode::FAILURE };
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
    // Set while a load the person asked for from outside the page is under way.
    let asked = Rc::new(Cell::new(true));
    let (page, shown, by_person) = (web.clone(), bar.clone(), asked.clone());
    reload.connect_clicked(move |_| {
        by_person.set(true);
        // A page that left for about:blank, or that WebKit has no address for, comes back to its port.
        if page.uri().is_some_and(|url| opens(&url, port) == Opens::Here) {
            page.reload();
        } else {
            page.load_uri(&shown.subtitle().unwrap_or_default());
        }
    });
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

    // Where the page or a frame last asked to go outside the port, if a browser may be opened on it: the person clicked,
    // and it is no post, whose body the browser would not get.
    let going = Rc::new(RefCell::new(None));
    let (out, last) = (leave.clone(), going.clone());
    web.connect_decide_policy(move |_, decision, kind| {
        let action = (kind == PolicyDecisionType::NavigationAction)
            .then(|| decision.downcast_ref::<NavigationPolicyDecision>()?.navigation_action())
            .flatten();
        let Some((action, request)) = action.and_then(|action| action.request().map(|request| (action, request))) else {
            return false;
        };
        let url = request.uri().unwrap_or_default();
        let to = opens(&url, port);
        if to == Opens::Here {
            return false;
        }
        let may = action.is_user_gesture() && request.http_method().is_none_or(|method| method == "GET");
        let link = action.navigation_type() == NavigationType::LinkClicked;
        // Frames have these schemes of their own.
        if link || to == Opens::Nowhere && !["about:", "blob:", "data:"].iter().any(|own| url.starts_with(own)) {
            decision.ignore();
            if may {
                out(&url);
            }
            return true;
        }
        // It may be a frame's; if it is the page's, `hold` stops it and the load fails.
        last.replace(Some((url, may)));
        false
    });
    let (out, by_person) = (leave.clone(), asked.clone());
    web.connect_load_failed(move |_, _, _, error| {
        // WEBKIT_POLICY_ERROR_BLOCKED_BY_CONTENT_BLOCKER, which the bindings don't name.
        if !error.matches(PolicyError::__Unknown(104)) {
            return false;
        }
        if let Some((url, may)) = going.take()
            && (may || by_person.replace(false))
        {
            out(&url);
        }
        // No error page: the page that asked stays.
        true
    });
    // Kept open: the app takes its closing for the end of this program.
    let (up, said) = (File::from(up), Cell::new(false));
    web.connect_load_changed(move |_, event| {
        if !said.replace(true) {
            let _ = (&up).write_all(b"up\n");
        }
        if event == LoadEvent::Committed {
            asked.set(false);
        }
    });
    web.connect_web_process_terminated(|_, why| {
        eprintln!("mallee-preview: the page's process ended: {why:?}");
        exit(1);
    });
    web.connect_create(move |web, action| {
        if let Some(url) = action.request().and_then(|request| request.uri()) {
            match opens(&url, port) {
                Opens::Here => web.load_uri(&url),
                _ if action.is_user_gesture() => leave(&url),
                _ => {}
            }
        }
        None
    });

    window.connect_delete_event(|_, _| {
        gtk::main_quit();
        Propagation::Proceed
    });
    window.show_all();
    web.grab_focus();
    let (page, url) = (web.clone(), url.clone());
    hold(&web, port, move || page.load_uri(&url));
    glib::MainContext::default().spawn_local(async move {
        while let Ok(ask) = asks.recv().await {
            match ask.as_str() {
                "show" => {
                    // Wayland raises only a window with a token from the app in front, which gpui can't hand over. A
                    // window that is shown anew does come up in front.
                    if !window.is_active() && window.display().type_().name() == "GdkWaylandDisplay" {
                        window.hide();
                    }
                    window.present();
                }
                "dark" => dark(true),
                "light" => dark(false),
                _ => {}
            }
        }
    });
    gtk::main();
    // SAFETY: ends the process at once, with the app's pipe still open until then: exit handlers can hang in a driver.
    unsafe { libc::_exit(0) }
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
