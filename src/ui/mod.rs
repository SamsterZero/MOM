pub mod components;
pub mod history;
pub mod settings;
pub mod theme;
pub mod toolbar;
pub mod tray;
pub mod wayland;

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::Application;
use gtk4::gdk::Display;
use gtk4::glib;
use gtk4::prelude::*;

use crate::services::recording_service::RecordingService;
use crate::storage::settings::{AppSettings, default_config_path};
use theme::ThemeManager;

const APP_ID: &str = "io.github.mom.WhisperBar";

pub fn run_app() -> glib::ExitCode {
    let app = Application::builder().application_id(APP_ID).build();

    app.connect_activate(|app| {
        if let Some(display) = Display::default() {
            components::icons::register_resources(&display);
        }

        let config_path = default_config_path();
        let report = AppSettings::load_or_default(&config_path);
        for w in &report.warnings {
            eprintln!("settings warning: {w}");
        }

        let theme_manager = ThemeManager::new_shared(report.settings.theme);
        wayland::apply_always_on_top(report.settings.always_on_top);

        let service = Rc::new(RefCell::new(RecordingService::from_settings(
            &report.settings,
        )));
        let settings = Rc::new(RefCell::new(report.settings));

        toolbar::build_toolbar_window(app, config_path, settings, service, theme_manager);
    });

    app.run_with_args(&Vec::<String>::new())
}
