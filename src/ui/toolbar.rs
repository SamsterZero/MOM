use std::cell::RefCell;
use std::path::{Path, PathBuf};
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
    let glass_fg = icons::COLOR_ON_ACCENT;

    let grip = icons::action_sized("grip-vertical", 16, glass_fg);
    grip.add_css_class("mom-grip");
    grip.set_tooltip_text(Some("Drag to move toolbar"));
    root.append(&grip);

    let record_stop_btn = Button::new();
    record_stop_btn.add_css_class("mom-transport-btn");
    record_stop_btn.add_css_class("mom-record-btn");
    record_stop_btn.set_halign(Align::Center);
    record_stop_btn.set_valign(Align::Center);
    record_stop_btn.set_size_request(30, 30);
    let record_stop_icon = icons::action_sized("circle-dot", 16, icons::COLOR_RECORD_DOT);
    record_stop_btn.set_child(Some(&record_stop_icon));
    record_stop_btn.set_tooltip_text(Some("Record"));
    record_stop_btn.update_property(&[gtk4::accessible::Property::Label("Record")]);
    root.append(&record_stop_btn);

    let pause_resume_btn = Button::new();
    pause_resume_btn.add_css_class("mom-transport-btn");
    pause_resume_btn.set_halign(Align::Center);
    pause_resume_btn.set_valign(Align::Center);
    pause_resume_btn.set_size_request(30, 30);
    pause_resume_btn.set_sensitive(false);
    let pause_resume_icon = icons::action_sized("pause", 15, icons::COLOR_ON_ACCENT);
    pause_resume_btn.set_child(Some(&pause_resume_icon));
    pause_resume_btn.set_tooltip_text(Some("Pause recording"));
    pause_resume_btn.update_property(&[gtk4::accessible::Property::Label("Pause recording")]);
    root.append(&pause_resume_btn);

    let readout_box = GtkBox::new(Orientation::Horizontal, 6);
    readout_box.set_valign(Align::Center);

    let timer_label = Label::new(Some("00:00"));
    timer_label.add_css_class("mom-timer");
    timer_label.set_valign(Align::Center);
    readout_box.append(&timer_label);

    let status_label = Label::new(Some("Ready"));
    status_label.add_css_class("mom-status");
    status_label.set_valign(Align::Center);
    status_label.set_visible(false);
    readout_box.append(&status_label);

    let wave_box = GtkBox::new(Orientation::Horizontal, 3);
    wave_box.add_css_class("mom-wave-box");
    wave_box.set_halign(Align::Center);
    wave_box.set_valign(Align::Center);
    wave_box.set_visible(false);
    wave_box.set_tooltip_text(Some("Transcribing…"));
    for i in 1..=5 {
        let bar = GtkBox::new(Orientation::Vertical, 0);
        bar.add_css_class("mom-wave-bar");
        bar.add_css_class(&format!("mom-wave-bar-{i}"));
        wave_box.append(&bar);
    }
    readout_box.append(&wave_box);

    let saved_icon = icons::action_sized("save", 13, icons::COLOR_SAVED);
    saved_icon.set_halign(Align::Center);
    saved_icon.set_visible(false);
    saved_icon.set_tooltip_text(Some("Saved"));
    readout_box.append(&saved_icon);

    root.append(&readout_box);

    let retry_btn = icons::icon_button("rotate-cw", "Retry transcription", true);
    retry_btn.set_visible(false);
    root.append(&retry_btn);

    // Compact Mic & System audio toggle buttons + activity bars
    let meters_box = GtkBox::new(Orientation::Vertical, 2);
    meters_box.set_valign(Align::Center);
    meters_box.add_css_class("mom-meter-muted");

    let mic_row = GtkBox::new(Orientation::Horizontal, 4);
    mic_row.set_valign(Align::Center);
    let mic_btn = icons::icon_button("mic", "Microphone: On (click to turn off)", true);
    mic_btn.set_size_request(18, 18);
    mic_btn.set_child(Some(&icons::action_sized("mic", 11, glass_fg)));
    mic_btn.add_css_class("mom-meter-icon-btn");
    let mic_bar = ProgressBar::new();
    mic_bar.add_css_class("mom-meter");
    mic_bar.set_valign(Align::Center);
    mic_row.append(&mic_btn);
    mic_row.append(&mic_bar);

    let sys_row = GtkBox::new(Orientation::Horizontal, 4);
    sys_row.set_valign(Align::Center);
    let sys_btn = icons::icon_button("volume-2", "System audio: On (click to turn off)", true);
    sys_btn.set_size_request(18, 18);
    sys_btn.set_child(Some(&icons::action_sized("volume-2", 11, glass_fg)));
    sys_btn.add_css_class("mom-meter-icon-btn");
    let sys_bar = ProgressBar::new();
    sys_bar.add_css_class("mom-meter");
    sys_bar.set_valign(Align::Center);
    sys_row.append(&sys_btn);
    sys_row.append(&sys_bar);

    meters_box.append(&mic_row);
    meters_box.append(&sys_row);
    meters_box.set_visible(settings.borrow().show_audio_meters);
    root.append(&meters_box);

    let history_btn = icons::icon_button("history", "Recording history", true);
    root.append(&history_btn);

    let settings_btn = icons::icon_button("settings", "Settings", true);
    root.append(&settings_btn);

    let minimize_btn = icons::icon_button("minus", "Minimize to tray", true);
    root.append(&minimize_btn);

    let _ = is_dark;

    // Wire Record / Stop button
    {
        let service = Rc::clone(&service);
        record_stop_btn.connect_clicked(move |_| {
            let now = Instant::now();
            let mut svc = service.borrow_mut();
            let state = svc.snapshot(now).state;
            let res = match state {
                RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_) => {
                    svc.start(now)
                }
                RecordingState::Recording | RecordingState::Paused => svc.stop(now),
                _ => Ok(()),
            };
            if let Err(e) = res {
                eprintln!("record/stop action ignored: {e}");
            }
        });
    }

    // Wire Pause / Resume button
    {
        let service = Rc::clone(&service);
        pause_resume_btn.connect_clicked(move |_| {
            let now = Instant::now();
            let mut svc = service.borrow_mut();
            let state = svc.snapshot(now).state;
            let res = match state {
                RecordingState::Recording => svc.pause(now),
                RecordingState::Paused => svc.resume(now),
                _ => Ok(()),
            };
            if let Err(e) = res {
                eprintln!("pause/resume action ignored: {e}");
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

    let transient_notice: Rc<RefCell<Option<(String, Instant)>>> = Rc::new(RefCell::new(None));

    // Wire Mic & System meter toggle buttons
    {
        let settings = Rc::clone(&settings);
        let service = Rc::clone(&service);
        let config_path = config_path.clone();
        let notice = Rc::clone(&transient_notice);
        mic_btn.connect_clicked(move |_| {
            try_toggle_audio_source(true, &settings, &service, &config_path, &notice);
        });
    }
    {
        let settings = Rc::clone(&settings);
        let service = Rc::clone(&service);
        let config_path = config_path.clone();
        let notice = Rc::clone(&transient_notice);
        sys_btn.connect_clicked(move |_| {
            try_toggle_audio_source(false, &settings, &service, &config_path, &notice);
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

    // Periodic visual tick (100ms): diffs state/timer/meters so unchanged UI widgets are untouched.
    let mut prev_state: Option<RecordingState> = None;
    let mut prev_status = String::new();
    let mut prev_timer = String::from("00:00");
    let mut prev_tooltip: Option<String> = None;
    let mut prev_can_retry = false;
    let mut meters_cleared = true;
    let mut prev_mic_state: Option<(bool, bool)> = None;
    let mut prev_sys_state: Option<(bool, bool)> = None;
    let mut prev_notice_active = false;

    glib::timeout_add_local(Duration::from_millis(100), move || {
        let _keep_tray_alive = &tray_handle;
        let now = Instant::now();
        let mut svc = service.borrow_mut();
        svc.tick(now);
        let snap = svc.snapshot(now);
        drop(svc);

        let capture_active = is_capture_active(&snap.state);
        let (show_meters, mic_enabled, sys_enabled) = {
            let s = settings.borrow();
            (s.show_audio_meters, s.mic_enabled, s.system_audio_enabled)
        };
        if meters_box.is_visible() != show_meters {
            meters_box.set_visible(show_meters);
        }
        if prev_mic_state != Some((mic_enabled, capture_active)) {
            sync_source_button(
                &mic_btn,
                &mic_row,
                "Microphone",
                mic_enabled,
                capture_active,
            );
            prev_mic_state = Some((mic_enabled, capture_active));
        }
        if prev_sys_state != Some((sys_enabled, capture_active)) {
            sync_source_button(
                &sys_btn,
                &sys_row,
                "System audio",
                sys_enabled,
                capture_active,
            );
            prev_sys_state = Some((sys_enabled, capture_active));
        }

        let formatted_time = format_duration(snap.audio_elapsed);
        if formatted_time != prev_timer {
            timer_label.set_text(&formatted_time);
            prev_timer = formatted_time;
        }

        if snap.state == RecordingState::Recording {
            if show_meters {
                mic_bar.set_fraction(snap.mic_level);
                sys_bar.set_fraction(snap.system_level);
            }
            meters_cleared = false;
        } else if !meters_cleared {
            mic_bar.set_fraction(0.0);
            sys_bar.set_fraction(0.0);
            meters_cleared = true;
        }

        let active_notice = {
            let mut guard = transient_notice.borrow_mut();
            match guard.as_ref() {
                Some((msg, expires)) if now < *expires => Some(msg.clone()),
                Some(_) => {
                    *guard = None;
                    None
                }
                None => None,
            }
        };

        let tooltip = snap.warning.or(snap.live_snippet);
        if active_notice.is_none() && tooltip != prev_tooltip {
            status_label.set_tooltip_text(tooltip.as_deref());
            prev_tooltip = tooltip;
        }

        if snap.can_retry != prev_can_retry {
            retry_btn.set_visible(snap.can_retry);
            prev_can_retry = snap.can_retry;
        }

        if let Some(msg) = active_notice.as_ref() {
            if !prev_notice_active || prev_status != *msg {
                status_label.set_text(msg);
                status_label.set_tooltip_text(Some(
                    "At least one audio source must stay enabled; audio sources cannot be changed mid-recording.",
                ));
                status_label.set_visible(true);
                saved_icon.set_visible(false);
                prev_status = msg.clone();
            }
            prev_notice_active = true;
        } else {
            if prev_notice_active {
                let show_status_text = matches!(
                    snap.state,
                    RecordingState::Initializing
                        | RecordingState::Finalizing
                        | RecordingState::Error(_)
                );
                status_label.set_visible(show_status_text);
                saved_icon.set_visible(snap.state == RecordingState::Completed);
                status_label.set_tooltip_text(prev_tooltip.as_deref());
                prev_notice_active = false;
            }
            if snap.status_label != prev_status {
                status_label.set_text(&snap.status_label);
                if snap.state == RecordingState::Transcribing {
                    wave_box.set_tooltip_text(Some(&snap.status_label));
                }
                prev_status = snap.status_label;
            }
        }

        if prev_state.as_ref() != Some(&snap.state) {
            let is_transcribing = snap.state == RecordingState::Transcribing;
            let is_completed = snap.state == RecordingState::Completed;
            let show_status_text = matches!(
                snap.state,
                RecordingState::Initializing
                    | RecordingState::Finalizing
                    | RecordingState::Error(_)
            );
            status_label.set_visible(show_status_text);
            wave_box.set_visible(is_transcribing);
            saved_icon.set_visible(is_completed);
            timer_label.remove_css_class("mom-timer-paused");
            root.remove_css_class("mom-state-recording");
            root.remove_css_class("mom-state-paused");
            root.remove_css_class("mom-state-busy");
            root.remove_css_class("mom-state-error");
            status_label.remove_css_class("mom-status-recording");
            status_label.remove_css_class("mom-status-paused");
            status_label.remove_css_class("mom-status-busy");
            status_label.remove_css_class("mom-status-completed");
            status_label.remove_css_class("mom-status-error");
            record_stop_btn.remove_css_class("mom-stop-btn");
            record_stop_btn.remove_css_class("mom-record-btn");
            pause_resume_btn.remove_css_class("mom-recording-active");
            meters_box.add_css_class("mom-meter-muted");

            match &snap.state {
                RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_) => {
                    icons::set_action_icon(
                        &record_stop_icon,
                        "circle-dot",
                        icons::COLOR_RECORD_DOT,
                    );
                    record_stop_btn.add_css_class("mom-record-btn");
                    record_stop_btn.set_tooltip_text(Some("Record"));
                    record_stop_btn.update_property(&[gtk4::accessible::Property::Label("Record")]);
                    record_stop_btn.set_sensitive(true);

                    icons::set_action_icon(&pause_resume_icon, "pause", icons::COLOR_ON_ACCENT);
                    pause_resume_btn.set_tooltip_text(Some("Pause recording"));
                    pause_resume_btn
                        .update_property(&[gtk4::accessible::Property::Label("Pause recording")]);
                    pause_resume_btn.set_sensitive(false);

                    if matches!(snap.state, RecordingState::Completed) {
                        status_label.add_css_class("mom-status-completed");
                    } else if matches!(snap.state, RecordingState::Error(_)) {
                        root.add_css_class("mom-state-error");
                        status_label.add_css_class("mom-status-error");
                    }
                }
                RecordingState::Initializing => {
                    icons::set_action_icon(&record_stop_icon, "circle-dot", icons::COLOR_ON_ACCENT);
                    record_stop_btn.add_css_class("mom-record-btn");
                    root.add_css_class("mom-state-busy");
                    status_label.add_css_class("mom-status-busy");
                    record_stop_btn.set_tooltip_text(Some("Starting…"));
                    record_stop_btn.update_property(&[gtk4::accessible::Property::Label(
                        "Starting recording",
                    )]);
                    record_stop_btn.set_sensitive(false);
                    pause_resume_btn.set_sensitive(false);
                }
                RecordingState::Recording => {
                    icons::set_action_icon(&record_stop_icon, "square", icons::COLOR_ON_ACCENT);
                    record_stop_btn.add_css_class("mom-stop-btn");
                    record_stop_btn.set_tooltip_text(Some("Stop recording"));
                    record_stop_btn
                        .update_property(&[gtk4::accessible::Property::Label("Stop recording")]);
                    record_stop_btn.set_sensitive(true);

                    icons::set_action_icon(&pause_resume_icon, "pause", icons::COLOR_ON_ACCENT);
                    pause_resume_btn.add_css_class("mom-recording-active");
                    pause_resume_btn.set_tooltip_text(Some("Pause"));
                    pause_resume_btn
                        .update_property(&[gtk4::accessible::Property::Label("Pause recording")]);
                    pause_resume_btn.set_sensitive(true);

                    root.add_css_class("mom-state-recording");
                    meters_box.remove_css_class("mom-meter-muted");
                    status_label.add_css_class("mom-status-recording");
                }
                RecordingState::Paused => {
                    icons::set_action_icon(&record_stop_icon, "square", icons::COLOR_ON_ACCENT);
                    record_stop_btn.add_css_class("mom-stop-btn");
                    record_stop_btn.set_tooltip_text(Some("Stop recording"));
                    record_stop_btn
                        .update_property(&[gtk4::accessible::Property::Label("Stop recording")]);
                    record_stop_btn.set_sensitive(true);

                    icons::set_action_icon(&pause_resume_icon, "play", icons::COLOR_ON_ACCENT);
                    pause_resume_btn.set_tooltip_text(Some("Resume"));
                    pause_resume_btn
                        .update_property(&[gtk4::accessible::Property::Label("Resume recording")]);
                    pause_resume_btn.set_sensitive(true);

                    root.add_css_class("mom-state-paused");
                    timer_label.add_css_class("mom-timer-paused");
                }
                RecordingState::Finalizing | RecordingState::Transcribing => {
                    icons::set_action_icon(&record_stop_icon, "square", icons::COLOR_ON_ACCENT);
                    record_stop_btn.add_css_class("mom-record-btn");
                    root.add_css_class("mom-state-busy");
                    status_label.add_css_class("mom-status-busy");
                    record_stop_btn.set_tooltip_text(Some("Working…"));
                    record_stop_btn
                        .update_property(&[gtk4::accessible::Property::Label("Processing")]);
                    record_stop_btn.set_sensitive(false);
                    pause_resume_btn.set_sensitive(false);
                }
            }
            prev_state = Some(snap.state);
        }

        glib::ControlFlow::Continue
    });

    window.present();
}

fn is_capture_active(state: &RecordingState) -> bool {
    matches!(
        state,
        RecordingState::Initializing
            | RecordingState::Recording
            | RecordingState::Paused
            | RecordingState::Finalizing
    )
}

fn sync_source_button(btn: &Button, row: &GtkBox, name: &str, enabled: bool, locked: bool) {
    if enabled {
        row.remove_css_class("mom-meter-disabled");
    } else {
        row.add_css_class("mom-meter-disabled");
    }
    btn.set_sensitive(!locked);
    let label = match (enabled, locked) {
        (true, true) => format!("{name}: On (locked during recording)"),
        (false, true) => format!("{name}: Off (locked during recording)"),
        (true, false) => format!("{name}: On (click to turn off)"),
        (false, false) => format!("{name}: Off (click to turn on)"),
    };
    btn.set_tooltip_text(Some(&label));
    btn.update_property(&[gtk4::accessible::Property::Label(&label)]);
}

fn apply_audio_source_toggle(settings: &mut AppSettings, is_mic: bool) -> Result<(), &'static str> {
    let (next_mic, next_sys) = if is_mic {
        (!settings.mic_enabled, settings.system_audio_enabled)
    } else {
        (settings.mic_enabled, !settings.system_audio_enabled)
    };
    if !next_mic && !next_sys {
        return Err("Keep 1 input on");
    }
    settings.mic_enabled = next_mic;
    settings.system_audio_enabled = next_sys;
    Ok(())
}

fn try_toggle_audio_source(
    is_mic: bool,
    settings: &Rc<RefCell<AppSettings>>,
    service: &Rc<RefCell<RecordingService>>,
    config_path: &Path,
    transient_notice: &Rc<RefCell<Option<(String, Instant)>>>,
) {
    let capture_active = {
        let svc = service.borrow();
        is_capture_active(&svc.snapshot(Instant::now()).state)
    };
    if capture_active {
        *transient_notice.borrow_mut() = Some((
            "Locked while recording".to_string(),
            Instant::now() + Duration::from_secs(3),
        ));
        return;
    }

    let mut s = settings.borrow_mut();
    if let Err(msg) = apply_audio_source_toggle(&mut s, is_mic) {
        *transient_notice.borrow_mut() =
            Some((msg.to_string(), Instant::now() + Duration::from_secs(3)));
        return;
    }
    if let Err(err) = s.save(config_path) {
        eprintln!("failed to save audio source toggle: {err}");
    }
    service.borrow_mut().update_settings(&s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_toggle_rejects_disabling_last_enabled_source() {
        let mut s = AppSettings {
            mic_enabled: true,
            system_audio_enabled: false,
            ..Default::default()
        };
        assert!(apply_audio_source_toggle(&mut s, true).is_err());
        assert!(s.mic_enabled);
        assert!(!s.system_audio_enabled);

        assert!(apply_audio_source_toggle(&mut s, false).is_ok());
        assert!(s.mic_enabled);
        assert!(s.system_audio_enabled);

        assert!(apply_audio_source_toggle(&mut s, true).is_ok());
        assert!(!s.mic_enabled);
        assert!(s.system_audio_enabled);

        assert!(apply_audio_source_toggle(&mut s, false).is_err());
        assert!(!s.mic_enabled);
        assert!(s.system_audio_enabled);
    }
}
