//! xbrowse — the Crossbar OS browser. One dark search bar, then the page.
//! No tabs, no menus, no toolbar buttons.
//!
//! Hidden keys: Ctrl+L focus bar · Alt+Left/Right back/forward · F5 reload
//!              Ctrl+Q / Esc-twice quit · Ctrl +/- zoom

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib, Application, ApplicationWindow, Entry, Orientation};
use webkit6::prelude::*;
use webkit6::{LoadEvent, WebView};

const SEARCH: &str = "https://duckduckgo.com/?kae=d&q="; // kae=d = DDG dark theme
const CSS: &str = r#"
window, box { background: #000000; }
entry.xb-bar {
    background: #0d0d0d;
    color: #e6e6e6;
    caret-color: #ff3333;
    border: 1px solid #222;
    border-radius: 18px;
    padding: 6px 16px;
    margin: 8px 12px;
    font-family: "Hack", monospace;
    font-size: 14px;
    box-shadow: none;
    outline: none;
}
entry.xb-bar:focus-within { border-color: #ff3333; }
entry.xb-bar selection { background: #ff3333; color: #000; }
"#;

/// Turn bar text into a URL: real addresses load directly, everything else
/// is a search.
pub fn to_url(input: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return "about:blank".into();
    }
    let lower = t.to_ascii_lowercase();
    if ["http://", "https://", "file://", "about:"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return t.to_string();
    }
    let looks_like_host = !t.contains(' ')
        && (t.contains('.') || lower.starts_with("localhost"))
        && !t.ends_with('.');
    if looks_like_host {
        return format!("https://{t}");
    }
    format!("{SEARCH}{}", encode(t))
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn build(app: &Application) {
    if let Some(s) = gtk4::Settings::default() {
        s.set_gtk_application_prefer_dark_theme(true);
    }
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(CSS);
    gtk4::style_context_add_provider_for_display(
        &gdk::Display::default().expect("display"),
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let bar = Entry::builder()
        .placeholder_text("Search or type an address")
        .hexpand(true)
        .build();
    bar.add_css_class("xb-bar");

    let web = WebView::new();
    web.set_vexpand(true);
    web.set_hexpand(true);
    web.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 1.0));
    if let Some(st) = WebViewExt::settings(&web) {
        st.set_enable_developer_extras(false);
        st.set_enable_smooth_scrolling(true);
    }

    let col = gtk4::Box::new(Orientation::Vertical, 0);
    col.append(&bar);
    col.append(&web);

    let win = ApplicationWindow::builder()
        .application(app)
        .title("xbrowse")
        .default_width(1280)
        .default_height(720)
        .child(&col)
        .build();

    // Bar -> page
    {
        let web = web.clone();
        bar.connect_activate(move |e| {
            web.load_uri(&to_url(&e.text()));
            web.grab_focus();
        });
    }
    // Page -> bar (show where we are, unless the user is typing)
    {
        let bar = bar.clone();
        web.connect_load_changed(move |w, ev| {
            if matches!(ev, LoadEvent::Committed | LoadEvent::Finished) && !bar.has_focus() {
                let u = w.uri().map(|g| g.to_string()).unwrap_or_default();
                bar.set_text(if u == "about:blank" { "" } else { &u });
            }
        });
    }

    // Hidden shortcuts
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    {
        let (web, bar, win2) = (web.clone(), bar.clone(), win.clone());
        let last_esc = std::cell::Cell::new(std::time::Instant::now() - std::time::Duration::from_secs(9));
        keys.connect_key_pressed(move |_, key, _, m| {
            let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
            let alt = m.contains(gdk::ModifierType::ALT_MASK);
            use gdk::Key;
            match key {
                Key::l | Key::L if ctrl => {
                    bar.grab_focus();
                    bar.select_region(0, -1);
                }
                Key::q | Key::Q if ctrl => win2.close(),
                Key::Left if alt => web.go_back(),
                Key::Right if alt => web.go_forward(),
                Key::F5 => web.reload(),
                Key::plus | Key::equal if ctrl => web.set_zoom_level(web.zoom_level() + 0.1),
                Key::minus if ctrl => web.set_zoom_level((web.zoom_level() - 0.1).max(0.3)),
                Key::_0 if ctrl => web.set_zoom_level(1.0),
                Key::Escape => {
                    let now = std::time::Instant::now();
                    if now.duration_since(last_esc.get()).as_millis() < 600 {
                        win2.close();
                    }
                    last_esc.set(now);
                    return glib::Propagation::Proceed;
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
    }
    win.add_controller(keys);

    let start: Option<String> = std::env::args().nth(1);
    match start {
        Some(u) => {
            web.load_uri(&to_url(&u));
        }
        None => {
            web.load_html("<html style='background:#000'></html>", None);
            bar.grab_focus();
        }
    }
    win.present();
}

fn main() -> glib::ExitCode {
    let app = Application::builder()
        .application_id("os.crossbar.xbrowse")
        .flags(gio::ApplicationFlags::NON_UNIQUE | gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_activate(build);
    app.connect_open(|app, _, _| build(app));
    app.run_with_args(&std::env::args().take(1).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::to_url;
    #[test]
    fn urls() {
        assert_eq!(to_url("example.com"), "https://example.com");
        assert_eq!(to_url("https://a.b/c"), "https://a.b/c");
        assert_eq!(to_url("rust lang"), "https://duckduckgo.com/?kae=d&q=rust+lang");
        assert_eq!(to_url("c++"), "https://duckduckgo.com/?kae=d&q=c%2B%2B");
        assert_eq!(to_url("localhost:8080"), "https://localhost:8080");
        assert_eq!(to_url(""), "about:blank");
    }
}
