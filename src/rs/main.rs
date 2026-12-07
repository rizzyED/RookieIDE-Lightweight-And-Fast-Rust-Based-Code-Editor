mod config;
mod dialogs;
mod editor_view;
mod models;
mod runner;
mod snippets;
mod state;
mod themes;
mod window;

use std::path::PathBuf;

use adw::prelude::*;

fn main() -> glib::ExitCode {
    glib::set_application_name("RookieIDE");
    glib::set_prgname(Some("com.rizzyed.rookieide"));

    let app = adw::Application::builder()
        .application_id("com.rizzyed.rookieide")
        .flags(gio::ApplicationFlags::default())
        .build();

    app.connect_activate(|app| {
        sourceview5::init();

        if let Some(display) = gdk::Display::default() {
            let icon_theme = gtk::IconTheme::for_display(&display);
            if cfg!(windows) {
                if let Ok(prefix) = std::env::var("MSYSTEM_PREFIX")
                    && !prefix.is_empty()
                {
                    icon_theme.add_search_path(PathBuf::from(prefix).join("share").join("icons"));
                }
            } else {
                icon_theme.add_search_path("/usr/local/share/icons");
            }
            // Bundled icons: relative to the working directory, plus an absolute path
            // to the source tree so `cargo run` works from any directory.
            icon_theme.add_search_path("data/icons");
            icon_theme.add_search_path(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
        }

        let win_state = window::build_window(app, true);
        win_state.window.present();
    });

    app.run()
}
