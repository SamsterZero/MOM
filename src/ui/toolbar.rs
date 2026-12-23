use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, Label, Orientation, ProgressBar,
    WindowHandle,
};

use crate::core::lifecycle::RecordingState;
use crate::services::recording_service::RecordingService;
use crate::storage::settings::AppSettings;
use crate::ui::components::icons;
use crate::ui::history::open_history_window;
use crate::ui::settings::open_settings_window;
use crate::ui::theme::ThemeManager;
use crate::ui::tray;

fn format_duration(d: Duration) -> String {
    let total_secs = d.as_secs();
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

pub fn build_toolbar_window(
    app: &Application,
    config_path: PathBuf,
    settings: Rc<RefCell<AppSettings>>,
    service: Rc<RefCell<RecordingService>>,
    theme_manager: Rc<RefCell<ThemeManager>>,
) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Mom — WhisperBar")
        .decorated(false)
        .resizable(false)
        .build();
    window.add_css_class("mom-toolbar");

    // WindowHandle delegates drag gestures to the Wayland/KDE compositor's native move-drag.
    let handle = WindowHandle::new();
    let root = GtkBox::new(Orientation::Horizontal, 8);
    root.add_css_class("mom-toolbar-box");
    root.set_valign(Align::Center);
    handle.set_child(Some(&root));
    window.set_child(Some(&handle));

    let is_dark = theme_manager.borrow().is_dark();
    let fg = icons::theme_fg_color(is_dark);

    let grip = icons::action("grip-vertical", is_dark);
    grip.add_css_class("mom-grip");
    grip.set_tooltip_text(Some("Drag to move toolbar"));
    root.append(&grip);

    let primary_btn = Button::new();
    primary_btn.add_css_class("suggested-action");
    let primary_content = GtkBox::new(Orientation::Horizontal, 6);
    let primary_icon = icons::action_sized("circle-dot", 15, icons::COLOR_ON_ACCENT);
    let primary_label = Label::new(Some("Record"));
    primary_content.append(&primary_icon);
    primary_content.append(&primary_label);
    primary_btn.set_child(Some(&primary_content));
    root.append(&primary_btn);

    let stop_btn = Button::new();
    stop_btn.add_css_class("destructive-action");
    stop_btn.set_sensitive(false);
    let stop_content = GtkBox::new(Orientation::Horizontal, 6);
    let stop_icon = icons::action_sized("square", 14, icons::COLOR_ON_ACCENT);
    let stop_label = Label::new(Some("Stop"));
    stop_content.append(&stop_icon);
    stop_content.append(&stop_label);
    stop_btn.set_child(Some(&stop_content));
    root.append(&stop_btn);

    let timer_label = Label::new(Some("00:00"));
    timer_label.add_css_class("mom-timer");
    root.append(&timer_label);

    let status_label = Label::new(Some("Ready"));
    status_label.add_css_class("mom-status");
    root.append(&status_label);

    let retry_btn = icons::icon_button("rotate-cw", "Retry transcription", is_dark);
    retry_btn.set_visible(false);
    root.append(&retry_btn);

    // Compact Mic & System audio activity indicators
    let meters_box = GtkBox::new(Orientation::Vertical, 2);
    meters_box.set_valign(Align::Center);

    let mic_row = GtkBox::new(Orientation::Horizontal, 4);
    let mic_icon = icons::action_sized("mic", 12, fg);
    mic_icon.add_css_class("mom-meter-icon");
    mic_icon.set_tooltip_text(Some("Microphone activity"));
    let mic_bar = ProgressBar::new();
    mic_bar.add_css_class("mom-meter");
    mic_bar.set_valign(Align::Center);
    mic_row.append(&mic_icon);
    mic_row.append(&mic_bar);

    let sys_row = GtkBox::new(Orientation::Horizontal, 4);
    let sys_icon = icons::action_sized("volume-2", 12, fg);
    sys_icon.add_css_class("mom-meter-icon");
    sys_icon.set_tooltip_text(Some("System audio activity"));
    let sys_bar = ProgressBar::new();
    sys_bar.add_css_class("mom-meter");
    sys_bar.set_valign(Align::Center);
    sys_row.append(&sys_icon);
    sys_row.append(&sys_bar);

    meters_box.append(&mic_row);
    meters_box.append(&sys_row);
    root.append(&meters_box);

    let history_btn = icons::icon_button("history", "Recording history", is_dark);
    root.append(&history_btn);

    let settings_btn = icons::icon_button("settings", "Settings", is_dark);
    root.append(&settings_btn);

    let minimize_btn = icons::icon_button("minus", "Minimize to tray", is_dark);
    root.append(&minimize_btn);

    {
        let grip = grip.clone();
        let mic_icon = mic_icon.clone();
        let sys_icon = sys_icon.clone();
        let retry_btn = retry_btn.clone();
        let history_btn = history_btn.clone();
        let settings_btn = settings_btn.clone();
        let minimize_btn = minimize_btn.clone();
        theme_manager.borrow_mut().connect_changed(move |dark| {
            let color = icons::theme_fg_color(dark);
            icons::set_action_icon(&grip, "grip-vertical", color);
            icons::set_action_icon(&mic_icon, "mic", color);
            icons::set_action_icon(&sys_icon, "volume-2", color);
            if let Some(img) = retry_btn
                .child()
                .and_then(|w| w.downcast::<gtk4::Image>().ok())
            {
                icons::set_action_icon(&img, "rotate-cw", color);
            }
            if let Some(img) = history_btn
                .child()
                .and_then(|w| w.downcast::<gtk4::Image>().ok())
            {
                icons::set_action_icon(&img, "history", color);
            }
            if let Some(img) = settings_btn
                .child()
                .and_then(|w| w.downcast::<gtk4::Image>().ok())
            {
                icons::set_action_icon(&img, "settings", color);
            }
            if let Some(img) = minimize_btn
                .child()
                .and_then(|w| w.downcast::<gtk4::Image>().ok())
            {
                icons::set_action_icon(&img, "minus", color);
            }
        });
    }

    // Wire Primary button (Start / Pause / Resume)
    {
        let service = Rc::clone(&service);
        primary_btn.connect_clicked(move |_| {
            let now = Instant::now();
            let mut svc = service.borrow_mut();
            let state = svc.snapshot(now).state;
            let res = match state {
                RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_) => {
                    svc.start(now)
                }
                RecordingState::Recording => svc.pause(now),
                RecordingState::Paused => svc.resume(now),
                _ => Ok(()),
            };
            if let Err(e) = res {
                eprintln!("toolbar action ignored: {e}");
            }
        });
    }

    // Wire Stop button
    {
        let service = Rc::clone(&service);
        stop_btn.connect_clicked(move |_| {
            let now = Instant::now();
            if let Err(e) = service.borrow_mut().stop(now) {
                eprintln!("stop ignored: {e}");
            }
        });
    }

    // Wire Retry transcription button
    {
        let service = Rc::clone(&service);
        retry_btn.connect_clicked(move |_| {
            if let Err(e) = service.borrow_mut().retry_transcription() {
                eprintln!("retry ignored: {e}");
            }
        });
    }

    // Keep the GTK Application alive while minimized to the system tray.
    let app_hold = Rc::new(RefCell::new(Some(app.hold())));
    let tray_handle = {
        let win_ref = window.clone();
        tray::start_tray(move || {
            if win_ref.is_visible() {
                win_ref.set_visible(false);
            } else {
                win_ref.set_visible(true);
                win_ref.present();
            }
        })
    };

    // Wire Minimize-to-tray button (hides from screen & taskbar; tray icon restores it)
    {
        let win_ref = window.clone();
        minimize_btn.connect_clicked(move |_| {
            win_ref.set_visible(false);
        });
    }

    // Intercept window close requests (e.g. Alt+F4) to minimize to tray instead of quitting
    {
        let win_ref = window.clone();
        window.connect_close_request(move |_| {
            win_ref.set_visible(false);
            glib::Propagation::Stop
        });
    }

    // Wire History button
    {
        let parent = window.clone();
        let service = Rc::clone(&service);
        let theme_manager = Rc::clone(&theme_manager);
        history_btn.connect_clicked(move |_| {
            let dark = theme_manager.borrow().is_dark();
            open_history_window(&parent, Rc::clone(&service), dark);
        });
    }

    // Wire Settings button
    {
        let app = app.clone();
        let parent = window.clone();
        let settings = Rc::clone(&settings);
        let service = Rc::clone(&service);
        let theme_manager = Rc::clone(&theme_manager);
        let config_path = config_path.clone();
        let app_hold = Rc::clone(&app_hold);
        settings_btn.connect_clicked(move |_| {
            open_settings_window(
                &app,
                &parent,
                config_path.clone(),
                Rc::clone(&settings),
                Rc::clone(&service),
                Rc::clone(&theme_manager),
                Rc::clone(&app_hold),
            );
        });
    }

    // Periodic UI refresh from MockRecordingService (100ms)
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let _keep_tray_alive = &tray_handle;
        let now = Instant::now();
        let mut svc = service.borrow_mut();
        svc.tick(now);
        let snap = svc.snapshot(now);

        timer_label.set_text(&format_duration(snap.audio_elapsed));
        status_label.set_text(&snap.status_label);
        let tooltip = snap.warning.as_deref().or(snap.live_snippet.as_deref());
        status_label.set_tooltip_text(tooltip);
        retry_btn.set_visible(snap.can_retry);
        mic_bar.set_fraction(snap.mic_level);
        sys_bar.set_fraction(snap.system_level);

        status_label.remove_css_class("mom-status-recording");
        status_label.remove_css_class("mom-status-paused");
        status_label.remove_css_class("mom-status-completed");
        status_label.remove_css_class("mom-status-error");

        match snap.state {
            RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_) => {
                icons::set_action_icon(&primary_icon, "circle-dot", icons::COLOR_ON_ACCENT);
                primary_label.set_text("Record");
                primary_btn.set_sensitive(true);
                stop_btn.set_sensitive(false);
                if matches!(snap.state, RecordingState::Completed) {
                    status_label.add_css_class("mom-status-completed");
                } else if matches!(snap.state, RecordingState::Error(_)) {
                    status_label.add_css_class("mom-status-error");
                }
            }
            RecordingState::Initializing => {
                icons::set_action_icon(&primary_icon, "circle-dot", icons::COLOR_ON_ACCENT);
                primary_label.set_text("Starting…");
                primary_btn.set_sensitive(false);
                stop_btn.set_sensitive(false);
            }
            RecordingState::Recording => {
                icons::set_action_icon(&primary_icon, "pause", icons::COLOR_ON_ACCENT);
                primary_label.set_text("Pause");
                primary_btn.set_sensitive(true);
                stop_btn.set_sensitive(true);
                status_label.add_css_class("mom-status-recording");
            }
            RecordingState::Paused => {
                icons::set_action_icon(&primary_icon, "play", icons::COLOR_ON_ACCENT);
                primary_label.set_text("Resume");
                primary_btn.set_sensitive(true);
                stop_btn.set_sensitive(true);
                status_label.add_css_class("mom-status-paused");
            }
            RecordingState::Finalizing | RecordingState::Transcribing => {
                icons::set_action_icon(&primary_icon, "pause", icons::COLOR_ON_ACCENT);
                primary_label.set_text("Working…");
                primary_btn.set_sensitive(false);
                stop_btn.set_sensitive(false);
            }
        }

        glib::ControlFlow::Continue
    });

    window.present();
}
